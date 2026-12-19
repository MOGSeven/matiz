//! Previa viva: as mesmas cores que o servico manda para o hardware, calculadas com o mesmo motor e o mesmo relogio.
use matiz_nucleo::efeitos::{self, Contexto, Ponto};
use matiz_nucleo::{montagem, AlivioJogo, Camada, Config, ConfigDispositivo, Cor, Estado, EstadoDispositivo, Iluminacao, InfoDispositivo, Mistura, Montagem, Posicao, TipoDispositivo, TipoEfeito};

/// Prioridade usada pelo servico: zona, depois dispositivo, depois global.
pub fn iluminacao_da_zona<'a>(config: &'a Config, dispositivo: &'a ConfigDispositivo, zona: &str) -> &'a Iluminacao {
    match dispositivo.zonas.get(zona).and_then(|z| z.iluminacao.as_ref()) {
        Some(propria) => propria,
        None if dispositivo.sincronizado => &config.global,
        None => &dispositivo.iluminacao,
    }
}

/// LED da zona (0..=1) levado para o mapa comum.
pub fn no_mapa(posicao: &Posicao, x: f32, y: f32) -> Ponto {
    Ponto { x: posicao.x + x.clamp(0.0, 1.0) * posicao.largura, y: posicao.y + y.clamp(0.0, 1.0) * posicao.altura }
}

/// Sincronizado segue o mapa comum; com efeito proprio, o desenho ocupa o dispositivo inteiro. Igual ao servico.
fn pontos(cfg: &ConfigDispositivo, zona: &matiz_nucleo::Zona) -> Vec<Ponto> {
    let posicao = &if cfg.sincronizado { cfg.posicao } else { Posicao::default() };
    montagem::posicoes(zona, cfg.zonas.get(&zona.id)).into_iter().map(|(x, y)| no_mapa(posicao, x, y)).collect()
}

/// O que se sabe de cada saida, para desenhar as pecas como elas sao.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Saida {
    pub vazia: bool,
    pub montagem: Option<Montagem>,
}

/// Uma por zona de `info`.
pub fn saidas(config: &Config, info: &InfoDispositivo) -> Vec<Saida> {
    let cfg = config.dispositivos.get(&info.id);
    let manual = config.manuais.iter().find(|m| crate::modelo::id_manual(&m.chave) == info.id);
    let saida = |z: &matiz_nucleo::Zona| {
        let c = cfg.and_then(|c| c.zonas.get(&z.id));
        let montagem = c.and_then(|c| c.montagem.as_ref()).or(manual.map(|m| &m.montagem)).filter(|m| usize::from(m.total()) == z.leds.len()).cloned();
        // Uma saida que aceita qualquer quantidade, no minimo de 1 LED: e como se dizia "vazia" antes de existir a opcao.
        let vazia = c.is_some_and(|c| c.vazia) || montagem.is_none() && z.redimensionavel.is_some() && z.leds.len() <= 1;
        Saida { vazia, montagem }
    };
    info.zonas.iter().map(saida).collect()
}

pub fn contexto(estado: &Estado) -> Contexto {
    Contexto { temperatura_c: estado.sistema.gpus.iter().find_map(|g| g.temperatura_c) }
}

/// O efeito principal e os das camadas que aparecem.
fn efeitos_visiveis(i: &Iluminacao) -> impl Iterator<Item = TipoEfeito> + '_ {
    [i.efeito].into_iter().chain(i.camadas.iter().filter(|c| c.ativa && c.opacidade > 0.0).map(|c| c.efeito))
}

/// Muda sozinho com o tempo. Temperatura so muda quando chega uma leitura nova.
pub fn movel(i: &Iluminacao) -> bool {
    efeitos::animado(i) && efeitos_visiveis(i).any(efeito_movel)
}

fn efeito_movel(e: TipoEfeito) -> bool {
    e != TipoEfeito::Temperatura && efeitos::animado(&Iluminacao { efeito: e, ..Iluminacao::fixa(Cor::BRANCO) })
}

/// Abaixo disto em todos os canais, a cor some nos LEDs.
const QUASE_PRETO: u8 = 48;

/// O chip executa um efeito so: o principal ou, se ele for um fundo apagado, a camada animada mais alta que acende.
fn para_o_chip(i: &Iluminacao) -> Iluminacao {
    let apagado = matches!(i.efeito, TipoEfeito::Fixo | TipoEfeito::Gradiente) && i.cores.iter().all(|c| c.r.max(c.g).max(c.b) < QUASE_PRETO);
    let acende = |c: &&Camada| c.ativa && c.opacidade > 0.0 && !matches!(c.mistura, Mistura::Multiplicar | Mistura::Mascara) && efeito_movel(c.efeito);
    match i.camadas.iter().rev().find(acende).filter(|_| apagado) {
        Some(c) => Iluminacao { brilho: i.brilho * c.opacidade, ..crate::estudio::como_efeito(c) },
        None => sem_camadas(i),
    }
}

fn sem_camadas(i: &Iluminacao) -> Iluminacao {
    Iluminacao { camadas: Vec::new(), ..i.clone() }
}

/// O hub de fans pisca com envio continuo, entao a animacao fica por conta do chip.
pub fn poupa_envios(info: &InfoDispositivo, cfg: &ConfigDispositivo) -> bool {
    info.capacidades.evita_quadro_a_quadro && !cfg.quadro_a_quadro
}

/// O que o chip do dispositivo vai mostrar, quando nao for tudo que foi pedido.
pub fn no_chip(info: &InfoDispositivo, cfg: &ConfigDispositivo, i: &Iluminacao) -> Option<Iluminacao> {
    if !poupa_envios(info, cfg) || !movel(i) {
        return None;
    }
    diferente(i, &info.capacidades.efeitos_firmware)
}

fn diferente(i: &Iluminacao, suportados: &[TipoEfeito]) -> Option<Iluminacao> {
    let c = efeitos::para_firmware(&para_o_chip(i), suportados);
    (c.efeito != i.efeito || efeitos_visiveis(i).count() > 1).then_some(c)
}

/// Zona que so executa efeitos do proprio chip (ex.: faixa superior dos teclados AULA): o que ela mostra no lugar do
/// pedido. `None` quando a zona e normal ou mostra tudo.
pub fn na_zona(zona: &matiz_nucleo::Zona, i: &Iluminacao) -> Option<Iluminacao> {
    // Temperatura nao e aproximada: a cor da leitura vai pronta, como cor fixa.
    if zona.efeitos_firmware.is_empty() || i.efeito == TipoEfeito::Temperatura {
        return None;
    }
    diferente(i, &zona.efeitos_firmware)
}

/// A iluminacao efetiva de cada zona, com as mesmas decisoes de `luz.rs` do servico.
fn resolver(config: &Config, cfg: &ConfigDispositivo, info: &InfoDispositivo) -> Vec<Iluminacao> {
    let pedida = |z: &matiz_nucleo::Zona| iluminacao_da_zona(config, cfg, &z.id).clone();
    // Cor constante nas zonas do chip: a animacao delas nao pode por as outras para rodar.
    let comuns = info.zonas.iter().map(|z| if z.efeitos_firmware.is_empty() { pedida(z) } else { Iluminacao::fixa(Cor::PRETO) }).collect();
    let mut zonas = do_dispositivo(cfg, info, comuns);
    for (z, efetiva) in info.zonas.iter().zip(&mut zonas).filter(|(z, _)| !z.efeitos_firmware.is_empty()) {
        let i = pedida(z);
        *efetiva = na_zona(z, &i).unwrap_or_else(|| sem_camadas(&i));
    }
    zonas
}

/// Zonas comuns: quadro a quadro, ou o chip do dispositivo quando o envio continuo faz mal a ele.
fn do_dispositivo(cfg: &ConfigDispositivo, info: &InfoDispositivo, mut zonas: Vec<Iluminacao>) -> Vec<Iluminacao> {
    if !poupa_envios(info, cfg) || !zonas.iter().any(movel) {
        return zonas;
    }
    let suportados = &info.capacidades.efeitos_firmware;
    // A cor da temperatura vai pronta para o chip; aqui basta manter o efeito, que ja e uma cor so.
    let temperatura = |z: &Iluminacao| z.efeito == TipoEfeito::Temperatura;
    let chip: Vec<Iluminacao> = zonas.iter().map(|z| if temperatura(z) { sem_camadas(z) } else { efeitos::para_firmware(&para_o_chip(z), suportados) }).collect();
    if chip.iter().all(|z| suportados.contains(if temperatura(z) { &TipoEfeito::Fixo } else { &z.efeito })) {
        return chip;
    }
    for z in zonas.iter_mut().filter(|z| movel(z)) {
        *z = parada(&para_o_chip(z));
    }
    zonas
}

/// Versao sem movimento de um efeito que nem o chip nem o envio continuo podem mostrar.
fn parada(i: &Iluminacao) -> Iluminacao {
    use TipoEfeito::*;
    let efeito = match i.efeito {
        OndaCores | Aurora | Alternar | Plasma | Mare | RodaCores | Espiral => Gradiente,
        _ => Fixo,
    };
    Iluminacao { efeito, ..i.clone() }
}

#[derive(PartialEq)]
struct Zona {
    iluminacao: Iluminacao,
    pontos: Vec<Ponto>,
    /// A animacao roda no chip: o Modo de Jogo nao mexe com ela.
    no_chip: bool,
}

impl Zona {
    fn move_se(&self) -> bool {
        !self.pontos.is_empty() && efeitos::animado(&self.iluminacao)
    }
}

pub struct Dispositivo {
    pub id: String,
    /// `cores[zona][led]`, na ordem de `InfoDispositivo::zonas`.
    pub cores: Vec<Vec<Cor>>,
    zonas: Vec<Zona>,
    config: ConfigDispositivo,
    aceso: bool,
    /// O Modo de Jogo pausa as zonas que dependem de envio.
    pausar: bool,
    /// A partir de quando pode parar, e o instante em que parou.
    congelar_de: Option<f64>,
    congelado: Option<f64>,
}

/// Procura do instante aceso para parar, como no servico: cobre o ciclo mais lento da Respiracao (10 s).
const AMOSTRAS: u32 = 40;
const ENTRE_AMOSTRAS: f64 = 0.3;

impl Dispositivo {
    fn anima(&self) -> bool {
        self.aceso && self.zonas.iter().any(|z| z.move_se() && (z.no_chip || self.congelado.is_none()))
    }

    /// Instante das zonas pausaveis. Se a cena de agora for um vale (Respiracao quase apagada), segue ate a proxima acesa.
    fn instante(&mut self, agora: f64, contexto: &Contexto) -> f64 {
        if !self.pausar {
            return agora;
        }
        if let Some(t) = self.congelado {
            return t;
        }
        let de = self.congelar_de.unwrap_or_else(|| {
            let luzes: Vec<(f64, f32)> = (0..AMOSTRAS).map(|n| agora + f64::from(n) * ENTRE_AMOSTRAS).map(|t| (t, self.luz_media(t, contexto))).collect();
            let pico = luzes.iter().map(|(_, l)| *l).fold(0.0, f32::max);
            luzes.iter().find(|(_, l)| *l >= pico * 0.5).map_or(agora, |(t, _)| *t)
        });
        self.congelar_de = Some(de);
        if agora >= de {
            self.congelado = Some(agora);
        }
        agora
    }

    fn luz_media(&self, t: f64, contexto: &Contexto) -> f32 {
        let (mut soma, mut n, mut cores) = (0.0, 0, Vec::new());
        for z in self.zonas.iter().filter(|z| !z.no_chip) {
            efeitos::calcular(&z.iluminacao, t, &z.pontos, contexto, &mut cores);
            soma += cores.iter().map(|c| f32::from(c.r.max(c.g).max(c.b))).sum::<f32>();
            n += cores.len();
        }
        soma / n.max(1) as f32
    }
}

#[derive(Default)]
pub struct Previa {
    pub dispositivos: Vec<Dispositivo>,
    /// Alguma luz muda com o tempo; sem isso a interface nao precisa repintar.
    pub animada: bool,
    contexto: Contexto,
    jogo: bool,
    revisao: Option<u64>,
    calculada: f64,
    suja: bool,
}

/// A previa nao passa de 30 quadros por segundo, mesmo que o mouse force mais repinturas.
pub const QUADRO: f64 = 1.0 / 30.0;

impl Previa {
    pub fn atualizar(&mut self, estado: &Estado, revisao: u64) {
        if self.revisao == Some(revisao) {
            return;
        }
        self.revisao = Some(revisao);
        self.suja = true;
        self.contexto = contexto(estado);
        self.jogo = estado.modo_jogo_ativo;
        let antes = std::mem::take(&mut self.dispositivos);
        self.dispositivos = estado.dispositivos.iter().map(|d| montar(estado, d)).collect();
        // Mesma cena, mesma imagem parada: brilho e ajustes mudam sem a animacao andar.
        for d in self.dispositivos.iter_mut().filter(|d| d.pausar) {
            if let Some(a) = antes.iter().find(|a| a.id == d.id && a.pausar && a.zonas == d.zonas) {
                (d.congelar_de, d.congelado) = (a.congelar_de, a.congelado);
            }
        }
        self.animada = self.dispositivos.iter().any(Dispositivo::anima);
    }

    /// Intervalo entre quadros: metade do ritmo durante um jogo, como no hardware.
    pub fn quadro(&self) -> f64 {
        if self.jogo { 2.0 * QUADRO } else { QUADRO }
    }

    pub fn calcular(&mut self, agora: f64) {
        if !self.suja && (!self.animada || (agora - self.calculada).abs() < self.quadro() * 0.8) {
            return;
        }
        let refazer_tudo = std::mem::take(&mut self.suja);
        self.calculada = agora;
        for d in self.dispositivos.iter_mut().filter(|d| refazer_tudo || d.anima()) {
            let parou = if d.aceso { d.instante(agora, &self.contexto) } else { agora };
            for (z, cores) in d.zonas.iter().zip(&mut d.cores) {
                if d.aceso {
                    efeitos::calcular(&z.iluminacao, if z.no_chip { agora } else { parou }, &z.pontos, &self.contexto, cores);
                    efeitos::ajustar(cores, &d.config);
                } else {
                    cores.clear();
                    cores.resize(z.pontos.len(), Cor::PRETO);
                }
            }
        }
        self.animada = self.dispositivos.iter().any(Dispositivo::anima);
    }

    pub fn cores(&self, id: &str) -> Option<&[Vec<Cor>]> {
        self.dispositivos.iter().find(|d| d.id == id).map(|d| d.cores.as_slice())
    }
}

fn montar(estado: &Estado, d: &EstadoDispositivo) -> Dispositivo {
    let config = &estado.config;
    let cfg = config.dispositivos.get(&d.info.id).cloned().unwrap_or_default();
    let chip = poupa_envios(&d.info, &cfg);
    let montar = |((z, iluminacao), saida): ((&matiz_nucleo::Zona, Iluminacao), Saida)| Zona {
        iluminacao,
        // Saida vazia nao aparece, nem faz a tela repintar.
        pontos: if saida.vazia { Vec::new() } else { pontos(&cfg, z) },
        no_chip: chip || !z.efeitos_firmware.is_empty(),
    };
    let zonas: Vec<Zona> = d.info.zonas.iter().zip(resolver(config, &cfg, &d.info)).zip(saidas(config, &d.info)).map(montar).collect();
    let pausar = pausado(estado, d) && zonas.iter().any(|z| !z.no_chip && z.move_se());
    Dispositivo { id: d.info.id.clone(), cores: vec![Vec::new(); zonas.len()], zonas, aceso: config.ligado && cfg.ativo && !crate::modelo::espera_confirmacao(&d.info, &cfg), config: cfg, pausar, congelar_de: None, congelado: None }
}

/// Leve pausa so quem custa processador; Maximo pausa todos.
fn pausado(estado: &Estado, d: &EstadoDispositivo) -> bool {
    estado.modo_jogo_ativo && (estado.config.preferencias.alivio_jogo == AlivioJogo::Maximo || d.info.capacidades.envio_custoso)
}

pub fn posicoes(estado: &Estado) -> Vec<Posicao> {
    estado.dispositivos.iter().map(|d| estado.config.dispositivos.get(&d.info.id).map(|c| c.posicao).unwrap_or_default()).collect()
}

/// Onde desenhar cada dispositivo no palco. No mapa, uma peca pode ficar por cima da outra (a memoria esta em cima da placa);
/// no palco isso esconderia luzes, entao a arrumacao automatica assume so o desenho.
pub fn posicoes_de_desenho(estado: &Estado) -> Vec<Posicao> {
    let p = posicoes(estado);
    if sobrepoe(&p) || ocupa_pouco(&p) { organizar(&estado.dispositivos) } else { p }
}

/// Pecas pequenas e espalhadas servem para a onda, mas deixariam o palco quase vazio.
fn ocupa_pouco(p: &[Posicao]) -> bool {
    p.iter().map(|p| p.largura * p.altura).sum::<f32>() < 0.4
}

fn sobrepoe(p: &[Posicao]) -> bool {
    let comum = |a0: f32, a: f32, b0: f32, b: f32| ((a0 + a).min(b0 + b) - a0.max(b0)).max(0.0);
    p.iter().enumerate().any(|(i, a)| {
        p[i + 1..].iter().any(|b| {
            let area = comum(a.x, a.largura, b.x, b.largura) * comum(a.y, a.altura, b.y, b.altura);
            area > 0.08 * (a.largura * a.altura).min(b.largura * b.altura)
        })
    })
}

/// Arrumacao parecida com um PC visto de lado: gabinete em cima (placa e fans a esquerda, memorias e GPU a direita), mesa embaixo.
pub fn organizar(dispositivos: &[EstadoDispositivo]) -> Vec<Posicao> {
    use TipoDispositivo::*;
    const MARGEM: f32 = 0.03;
    let mut saida = vec![Posicao::default(); dispositivos.len()];
    let dos_tipos = |tipos: &[TipoDispositivo]| -> Vec<usize> { (0..dispositivos.len()).filter(|&i| tipos.contains(&dispositivos[i].info.tipo)).collect() };
    let (placas, memorias, videos) = (dos_tipos(&[PlacaMae]), dos_tipos(&[Memoria]), dos_tipos(&[PlacaVideo]));
    let mesa = dos_tipos(&[Teclado, Mouse, Headset, Fita, Outro]);
    let gabinete = placas.len() + memorias.len() + videos.len();
    let (altura_gabinete, altura_mesa) = match (gabinete, mesa.len()) {
        (0, _) => (0.0, 1.0),
        (_, 0) => (1.0, 0.0),
        _ => (0.61, 0.39),
    };
    let mut por = |i: usize, x: f32, y: f32, largura: f32, altura: f32| {
        let m = MARGEM / 2.0;
        saida[i] = Posicao { x: x + m, y: y + m, largura: largura - 2.0 * m, altura: altura - 2.0 * m };
        saida[i].normalizar();
    };
    let direita = memorias.len() + videos.len();
    let largura_placas = match (placas.len(), direita) {
        (0, _) => 0.0,
        (_, 0) => 1.0,
        _ => 0.46,
    };
    for (n, &i) in placas.iter().enumerate() {
        let h = altura_gabinete / placas.len() as f32;
        por(i, 0.0, n as f32 * h, largura_placas, h);
    }
    if direita > 0 {
        let (largura, linhas_ram) = (1.0 - largura_placas, memorias.len().div_ceil(2));
        let peso = linhas_ram as f32 + 1.6 * videos.len() as f32;
        let passo = altura_gabinete / peso;
        for (n, &i) in memorias.iter().enumerate() {
            let na_linha = if memorias.len() == 1 { 1 } else { 2 };
            let w = largura / na_linha as f32;
            por(i, largura_placas + (n % na_linha) as f32 * w, (n / na_linha) as f32 * passo, w, passo);
        }
        for (n, &i) in videos.iter().enumerate() {
            por(i, largura_placas, (linhas_ram as f32 + 1.6 * n as f32) * passo, largura, 1.6 * passo);
        }
    }
    let peso = |i: usize| match dispositivos[i].info.tipo {
        Teclado => 3.0,
        Mouse => 0.8,
        Fita => 2.2,
        _ => 1.2,
    };
    let total: f32 = mesa.iter().map(|&i| peso(i)).sum::<f32>();
    // Um teclado sozinho nao precisa da largura toda.
    let escala = 1.0 / total.max(4.2);
    let mut x = (1.0 - total * escala) / 2.0;
    for &i in &mesa {
        let w = peso(i) * escala;
        por(i, x, altura_gabinete, w, altura_mesa);
        x += w;
    }
    saida
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::simulacao::estado_inicial;
    use matiz_nucleo::ConfigZona;

    #[test]
    fn zona_vence_dispositivo_que_vence_global() {
        let c = Config { global: Iluminacao::fixa(Cor::nova(1, 0, 0)), ..Default::default() };
        let mut d = ConfigDispositivo { iluminacao: Iluminacao::fixa(Cor::nova(0, 2, 0)), ..Default::default() };
        assert_eq!(iluminacao_da_zona(&c, &d, "a").cor_principal(), Cor::nova(1, 0, 0));
        d.sincronizado = false;
        assert_eq!(iluminacao_da_zona(&c, &d, "a").cor_principal(), Cor::nova(0, 2, 0));
        d.zonas.insert("a".into(), ConfigZona { iluminacao: Some(Iluminacao::fixa(Cor::nova(0, 0, 3))), ..Default::default() });
        assert_eq!(iluminacao_da_zona(&c, &d, "a").cor_principal(), Cor::nova(0, 0, 3));
        assert_eq!(iluminacao_da_zona(&c, &d, "b").cor_principal(), Cor::nova(0, 2, 0));
        d.sincronizado = true;
        assert_eq!(iluminacao_da_zona(&c, &d, "a").cor_principal(), Cor::nova(0, 0, 3), "efeito de zona vale mesmo sincronizado");
    }

    #[test]
    fn pontos_seguem_a_posicao() {
        let p = Posicao { x: 0.5, y: 0.2, largura: 0.4, altura: 0.1 };
        let a = no_mapa(&p, 1.0, 0.5);
        assert!((a.x - 0.9).abs() < 1e-6 && (a.y - 0.25).abs() < 1e-6);
    }

    #[test]
    fn apagado_ou_inativo_fica_preto_e_parado() {
        let mut e = estado_inicial();
        let mut p = Previa::default();
        e.config.ligado = false;
        p.atualizar(&e, 1);
        p.calcular(0.0);
        assert!(!p.animada);
        assert!(p.dispositivos.iter().flat_map(|d| &d.cores).flatten().all(|c| *c == Cor::PRETO));
        for (d, i) in p.dispositivos.iter().zip(&e.dispositivos) {
            let vazias = saidas(&e.config, &i.info);
            assert_eq!(d.cores.iter().map(Vec::len).collect::<Vec<_>>(), i.info.zonas.iter().zip(vazias).map(|(z, s)| if s.vazia { 0 } else { z.leds.len() }).collect::<Vec<_>>());
        }
    }

    #[test]
    fn cor_fixa_usa_brilho_e_correcao_do_dispositivo() {
        let mut e = estado_inicial();
        e.config.global = Iluminacao::fixa(Cor::nova(200, 100, 50));
        let id = e.dispositivos[1].info.id.clone();
        let c = e.config.dispositivos.entry(id.clone()).or_default();
        *c = ConfigDispositivo { brilho: 0.0, ..Default::default() };
        let mut p = Previa::default();
        p.atualizar(&e, 1);
        p.calcular(3.0);
        assert!(p.cores(&id).unwrap().iter().flatten().all(|c| *c == Cor::PRETO));
        let outro = &e.dispositivos[2].info.id;
        assert!(p.cores(outro).unwrap().iter().flatten().all(|c| *c == Cor::nova(200, 100, 50)));
    }

    #[test]
    fn palco_nao_esconde_uma_peca_com_a_outra() {
        let mut e = estado_inicial();
        assert!(!sobrepoe(&posicoes(&e)) && ocupa_pouco(&posicoes(&e)), "as posicoes iniciais do servico sao pequenas");
        assert_eq!(posicoes_de_desenho(&e), organizar(&e.dispositivos));
        let ram = e.dispositivos[2].info.id.clone();
        e.config.dispositivos.get_mut(&ram).unwrap().posicao = e.config.dispositivos[&e.dispositivos[0].info.id].posicao;
        assert!(sobrepoe(&posicoes(&e)) && !sobrepoe(&posicoes_de_desenho(&e)));
        let minhas = organizar(&e.dispositivos);
        for (d, p) in e.dispositivos.iter().zip(&minhas) {
            e.config.dispositivos.get_mut(&d.info.id).unwrap().posicao = *p;
        }
        assert_eq!(posicoes_de_desenho(&e), posicoes(&e), "arrumadas, valem as do usuario");
    }

    #[test]
    fn efeito_proprio_ocupa_o_dispositivo_inteiro() {
        let mut c = ConfigDispositivo { posicao: Posicao { x: 0.5, y: 0.2, largura: 0.4, altura: 0.1 }, ..Default::default() };
        let zona = matiz_nucleo::Zona { id: "a".into(), leds: crate::modelo::linha_de_leds(3), ..Default::default() };
        assert!((pontos(&c, &zona)[0].x - 0.5).abs() < 1e-6);
        c.sincronizado = false;
        assert_eq!(pontos(&c, &zona)[0].x, 0.0);
    }

    #[test]
    fn montagem_manda_na_posicao_e_saida_vazia_some() {
        let mut e = estado_inicial();
        e.config.global = Iluminacao { efeito: TipoEfeito::OndaArcoIris, ..Default::default() };
        let placa = e.dispositivos[0].info.id.clone();
        let c = e.config.dispositivos.get_mut(&placa).unwrap();
        (c.sincronizado, c.iluminacao) = (false, Iluminacao { efeito: TipoEfeito::OndaArcoIris, ..Default::default() });
        let mut p = Previa::default();
        p.atualizar(&e, 1);
        p.calcular(1.0);
        let anel = p.cores(&placa).unwrap()[1].clone();
        assert!(p.cores(&placa).unwrap()[0].is_empty(), "nada ligado, nada desenhado");
        // No anel, os dois lados da mesma altura horizontal tem a mesma cor de uma onda que anda para o lado.
        assert_eq!(anel[3], anel[5]);
        assert_ne!(anel[0], anel[4]);
        let s = saidas(&e.config, &e.dispositivos[0].info);
        assert!(s[0].vazia && !s[1].vazia && s[1].montagem.is_some() && !s[2].vazia);
        // Montagem de outro tamanho ainda nao chegou ao dispositivo: nao vale para o desenho.
        let z = e.config.dispositivos.get_mut(&placa).unwrap().zonas.get_mut("jrainbow2").unwrap();
        z.montagem.as_mut().unwrap().leds_por_peca = 9;
        assert!(saidas(&e.config, &e.dispositivos[0].info)[1].montagem.is_none());
    }

    #[test]
    fn modelo_sem_confirmacao_fica_apagado() {
        let mut e = estado_inicial();
        e.dispositivos[1].info.capacidades.exige_confirmacao = true;
        let id = e.dispositivos[1].info.id.clone();
        let acesos = |e: &Estado| {
            let mut p = Previa::default();
            p.atualizar(e, 1);
            p.calcular(1.0);
            p.cores(&id).unwrap().iter().flatten().any(|c| *c != Cor::PRETO)
        };
        assert!(!acesos(&e), "nada foi enviado a ele");
        e.config.dispositivos.get_mut(&id).unwrap().confirmado = true;
        assert!(acesos(&e));
    }

    #[test]
    fn chip_da_placa_recebe_equivalente() {
        let mut e = estado_inicial();
        e.config.global = Iluminacao { efeito: TipoEfeito::Aurora, cores: vec![Cor::nova(0, 0, 255), Cor::nova(0, 255, 0)], ..Default::default() };
        let cfg = ConfigDispositivo::default();
        let placa = &e.dispositivos[0].info;
        assert!(resolver(&e.config, &cfg, placa).iter().all(|i| placa.capacidades.efeitos_firmware.contains(&i.efeito)));
        assert!(no_chip(placa, &cfg, &e.config.global).is_some());
        assert!(no_chip(placa, &ConfigDispositivo { quadro_a_quadro: true, ..cfg.clone() }, &e.config.global).is_none());
    }

    #[test]
    fn chip_com_camadas_mostra_a_base_ou_a_camada_que_acende() {
        use TipoEfeito::*;
        let e = estado_inicial();
        let (placa, cfg) = (&e.dispositivos[0].info, ConfigDispositivo::default());
        let cometa = Camada { efeito: Cometa, ..Default::default() };
        let com = |base: Iluminacao, camadas: Vec<Camada>| Iluminacao { camadas, ..base };
        let onda = Iluminacao { efeito: OndaCores, cores: vec![Cor::nova(0, 0, 255), Cor::nova(0, 255, 0)], ..Default::default() };
        let mostra = |i: &Iluminacao| no_chip(placa, &cfg, i).map(|c| (c.efeito, c.camadas.len()));
        assert_eq!(mostra(&onda), None, "a placa tem Onda de cores");
        assert_eq!(mostra(&com(onda.clone(), vec![cometa.clone()])), Some((OndaCores, 0)), "so a base, e isso merece nota");
        assert_eq!(mostra(&com(Iluminacao::fixa(Cor::PRETO), vec![Camada { efeito: Fogo, ..Default::default() }, cometa.clone()])), Some((Cometa, 0)), "fundo apagado: vale a camada mais alta");
        assert_eq!(mostra(&com(Iluminacao::fixa(Cor::PRETO), vec![Camada { mistura: Mistura::Mascara, ..cometa.clone() }])), Some((Fixo, 0)));
        assert_eq!(mostra(&com(onda.clone(), vec![Camada { ativa: false, ..cometa.clone() }])), None, "camada desligada nao conta");
        let parado = com(Iluminacao::fixa(Cor::BRANCO), vec![Camada { efeito: Gradiente, ..Default::default() }]);
        assert_eq!(mostra(&parado), None, "parado, vai um quadro com tudo");
    }
    #[test]
    fn modo_de_jogo_congela_os_mesmos_que_o_servico() {
        let mut e = estado_inicial();
        e.config.global = Iluminacao { efeito: TipoEfeito::OndaArcoIris, ..Default::default() };
        let cores = |p: &Previa, id: &str| p.cores(&format!("simulado:{id}")).unwrap().to_vec();
        let mut p = Previa::default();
        e.modo_jogo_ativo = true;
        p.atualizar(&e, 1);
        p.calcular(10.0);
        let (r0, g0) = (cores(&p, "ram0"), cores(&p, "gpu"));
        assert!(p.animada, "no Leve o resto continua");
        p.calcular(10.04);
        assert_eq!(cores(&p, "gpu"), g0, "no maximo 15 quadros por segundo");
        p.calcular(12.3);
        assert!(cores(&p, "ram0") == r0 && cores(&p, "gpu") != g0);
        // Um estado novo, ou outro brilho, nao faz a cena parada saltar.
        e.config.dispositivos.entry("simulado:ram1".into()).or_default().brilho = 0.5;
        p.atualizar(&e, 2);
        p.calcular(15.1);
        assert_eq!(cores(&p, "ram0"), r0);

        e.config.preferencias.alivio_jogo = AlivioJogo::Maximo;
        p.atualizar(&e, 3);
        p.calcular(16.0);
        let antes = cores(&p, "gpu");
        p.calcular(17.3);
        assert_eq!(cores(&p, "gpu"), antes, "no Maximo param todos que dependem de envio");
        let no_chip = e.dispositivos.iter().any(|d| d.info.capacidades.evita_quadro_a_quadro || d.info.zonas.iter().any(|z| !z.efeitos_firmware.is_empty()));
        assert_eq!(p.animada, no_chip, "o que roda no chip segue; sem isso a tela para de repintar");

        e.modo_jogo_ativo = false;
        p.atualizar(&e, 4);
        p.calcular(20.7);
        assert!(p.animada && cores(&p, "ram0") != r0);
    }

    #[test]
    fn jogo_nao_congela_a_previa_no_escuro() {
        let mut e = estado_inicial();
        e.config.global = Iluminacao { efeito: TipoEfeito::Respiracao, ..Iluminacao::fixa(Cor::nova(0, 255, 0)) };
        e.modo_jogo_ativo = true;
        for inicio in 0..16 {
            let mut p = Previa::default();
            p.atualizar(&e, 1);
            for k in 0..200 {
                p.calcular(f64::from(inicio) * 0.25 + f64::from(k) * 0.1);
            }
            let verde = p.cores("simulado:ram0").unwrap()[0][0].g;
            assert!(verde >= 100, "parou em {verde} comecando em {inicio}");
        }
    }
    #[test]
    fn faixa_do_teclado_mostra_o_que_o_chip_dela_executa() {
        let mut e = estado_inicial();
        let cfg = ConfigDispositivo::default();
        let teclado = e.dispositivos.iter().find(|d| d.info.tipo == TipoDispositivo::Teclado).unwrap().info.clone();
        let (teclas, faixa) = (&teclado.zonas[0], &teclado.zonas[1]);
        for efeito in efeitos::TODOS {
            let i = Iluminacao { efeito, cores: vec![Cor::nova(0, 0, 255), Cor::nova(0, 255, 0)], ..Default::default() };
            e.config.global = i.clone();
            let z = resolver(&e.config, &cfg, &teclado);
            assert_eq!(z[0], i, "as teclas seguem quadro a quadro");
            assert!(na_zona(teclas, &i).is_none());
            assert_eq!(na_zona(faixa, &i).is_some(), z[1].efeito != efeito, "{efeito:?}: nota e previa concordam");
            assert!(faixa.efeitos_firmware.contains(&z[1].efeito) || efeito == TipoEfeito::Temperatura, "{efeito:?}");
            if faixa.efeitos_firmware.contains(&efeito) {
                assert!(na_zona(faixa, &i).is_none(), "{efeito:?} existe na faixa, sem nota");
            }
        }
    }

    #[test]
    fn arrumacao_automatica_cabe_e_nao_sobrepoe() {
        let e = estado_inicial();
        for n in 1..=e.dispositivos.len() {
            let p = organizar(&e.dispositivos[..n]);
            for (i, a) in p.iter().enumerate() {
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.largura <= 1.001 && a.y + a.altura <= 1.001);
                for b in &p[i + 1..] {
                    let separados = a.x + a.largura <= b.x + 1e-4 || b.x + b.largura <= a.x + 1e-4 || a.y + a.altura <= b.y + 1e-4 || b.y + b.altura <= a.y + 1e-4;
                    assert!(separados, "{a:?} {b:?}");
                }
            }
        }
    }
}