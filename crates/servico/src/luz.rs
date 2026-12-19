//! Decide o que cada zona mostra. Funcoes puras: nada aqui toca em hardware ou em threads.
use matiz_nucleo::efeitos::{self, Contexto, Ponto};
use matiz_nucleo::{montagem, AlivioJogo, Camada, ConfigDispositivo, ConfigZona, Cor, Iluminacao, InfoDispositivo, Mistura, Montagem, Posicao, TipoDispositivo, TipoEfeito, Zona};

/// Diferenca por canal (0..=255) a partir da qual a troca de cor compensa um envio.
pub const COR_PERCEPTIVEL: u8 = 10;

/// Tudo que um dispositivo precisa saber da configuracao.
#[derive(Clone, PartialEq, Debug)]
pub struct Alvo {
    pub ligado: bool,
    /// Com `ligado` falso, as zonas do chip seguem como estao (a tela apagou faz pouco tempo).
    pub manter_faixas: bool,
    pub global: Iluminacao,
    pub cfg: ConfigDispositivo,
    pub fps: u8,
    /// Modo de Jogo valendo agora.
    pub alivio: Option<AlivioJogo>,
}

impl Alvo {
    /// Zona > dispositivo (se nao sincronizado) > global.
    pub fn iluminacao(&self, zona: &str) -> &Iluminacao {
        let propria = self.cfg.zonas.get(zona).and_then(|z| z.iluminacao.as_ref());
        propria.unwrap_or(if self.cfg.sincronizado { &self.global } else { &self.cfg.iluminacao })
    }

    /// Nada ligado nesta saida: fica preta e fora da conta de animacao.
    pub fn vazia(&self, zona: &str) -> bool {
        self.cfg.zonas.get(zona).is_some_and(|z| z.vazia)
    }

    pub fn usa_temperatura(&self, info: &InfoDispositivo) -> bool {
        self.ligado && self.cfg.ativo && info.zonas.iter().any(|z| !self.vazia(&z.id) && mostra_temperatura(self.iluminacao(&z.id)))
    }
}

/// Como o dispositivo sera alimentado.
#[derive(Clone, PartialEq, Debug)]
pub enum Modo {
    /// Um envio e a thread dorme.
    Parado,
    /// Um quadro a cada passo do relogio comum.
    Animado,
    /// A animacao roda no chip.
    Firmware(Vec<Iluminacao>),
}

/// O efeito principal e os das camadas que aparecem.
fn efeitos_visiveis(i: &Iluminacao) -> impl Iterator<Item = TipoEfeito> + '_ {
    [i.efeito].into_iter().chain(i.camadas.iter().filter(|c| c.ativa && c.opacidade > 0.0).map(|c| c.efeito))
}

/// Muda sozinho com o tempo. Temperatura so muda quando chega uma leitura nova.
pub fn movel(i: &Iluminacao) -> bool {
    efeitos::animado(i) && efeitos_visiveis(i).any(efeito_movel)
}

pub fn mostra_temperatura(i: &Iluminacao) -> bool {
    efeitos_visiveis(i).any(|e| e == TipoEfeito::Temperatura)
}

/// Abaixo disto em todos os canais, a cor some nos LEDs.
const QUASE_PRETO: u8 = 48;

/// O chip executa um efeito so: o principal. Se ele for um fundo apagado, quem acende a peca e a camada animada mais
/// alta, e ela vai no lugar. Multiplicar e Mascara ficam de fora: sobre preto, continuam pretas.
fn para_o_chip(i: &Iluminacao) -> Iluminacao {
    let apagado = matches!(i.efeito, TipoEfeito::Fixo | TipoEfeito::Gradiente) && i.cores.iter().all(|c| c.r.max(c.g).max(c.b) < QUASE_PRETO);
    let acende = |c: &&Camada| c.ativa && c.opacidade > 0.0 && !matches!(c.mistura, Mistura::Multiplicar | Mistura::Mascara) && efeito_movel(c.efeito);
    match i.camadas.iter().rev().find(acende).filter(|_| apagado) {
        Some(c) => Iluminacao { efeito: c.efeito, cores: c.cores.clone(), velocidade: c.velocidade, brilho: i.brilho * c.opacidade, tamanho: c.tamanho, direcao: c.direcao, camadas: Vec::new() },
        None => sem_camadas(i),
    }
}

fn efeito_movel(e: TipoEfeito) -> bool {
    e != TipoEfeito::Temperatura && efeitos::animado(&Iluminacao { efeito: e, ..Iluminacao::fixa(Cor::BRANCO) })
}

fn sem_camadas(i: &Iluminacao) -> Iluminacao {
    Iluminacao { camadas: Vec::new(), ..i.clone() }
}

/// O hub de fans pisca com envio continuo, entao a animacao fica por conta do chip.
pub fn poupa_envios(info: &InfoDispositivo, cfg: &ConfigDispositivo) -> bool {
    info.capacidades.evita_quadro_a_quadro && !cfg.quadro_a_quadro
}

/// Cor unica do efeito Temperatura para esta leitura.
pub fn cor_da_temperatura(i: &Iluminacao, temperatura_c: Option<f32>) -> Cor {
    cor_com(&sem_camadas(i), temperatura_c)
}

fn cor_com(i: &Iluminacao, temperatura_c: Option<f32>) -> Cor {
    let mut cor = Vec::with_capacity(1);
    efeitos::calcular(i, 0.0, &[Ponto::default()], &Contexto { temperatura_c }, &mut cor);
    cor.first().copied().unwrap_or_default()
}

/// A zona e controlada por `aplicar_zona_firmware`; as cores dela no quadro sao ignoradas.
pub fn no_chip(zona: &Zona) -> bool {
    !zona.efeitos_firmware.is_empty()
}

/// A leitura nova muda a cor a ponto de valer um envio?
pub fn temperatura_visivel(i: &Iluminacao, a: Option<f32>, b: Option<f32>) -> bool {
    diferenca(cor_com(i, a), cor_com(i, b)) >= COR_PERCEPTIVEL
}

/// O que uma zona do chip deve executar, com brilho e correcao do dispositivo. `None` = ela nao tem nem cor fixa.
/// Ajustes que o efeito ignora saem padronizados, para mexer neles nao gastar uma escrita.
pub fn para_zona(alvo: &Alvo, zona: &Zona, temperatura_c: Option<f32>) -> Option<Iluminacao> {
    let pedida = alvo.iluminacao(&zona.id);
    let pedida = match pedida.efeito {
        _ if alvo.vazia(&zona.id) || !alvo.ligado && !alvo.manter_faixas => Iluminacao::fixa(Cor::PRETO),
        TipoEfeito::Temperatura => Iluminacao::fixa(cor_da_temperatura(pedida, temperatura_c)),
        _ => para_o_chip(pedida),
    };
    let mut i = ajustar_firmware(efeitos::para_firmware(&pedida, &zona.efeitos_firmware), &alvo.cfg);
    if !zona.efeitos_firmware.contains(&i.efeito) {
        return None;
    }
    let (p, padrao) = (efeitos::parametros(i.efeito), Iluminacao::default());
    match p.cores_max {
        0 => i.cores = padrao.cores,
        n => i.cores.truncate(n),
    }
    if !p.velocidade {
        i.velocidade = padrao.velocidade;
    }
    if !p.tamanho {
        i.tamanho = padrao.tamanho;
    }
    if !p.direcao {
        i.direcao = padrao.direcao;
    }
    Some(i)
}

/// Escolhe o modo e, por zona, a iluminacao efetiva (antes de brilho e correcao do dispositivo).
pub fn resolver(alvo: &Alvo, info: &InfoDispositivo, temperatura_c: Option<f32>, firmware_recusado: bool) -> (Modo, Vec<Iluminacao>) {
    if !alvo.ligado {
        return (Modo::Parado, vec![Iluminacao::fixa(Cor::PRETO); info.zonas.len()]);
    }
    // Cor constante nas zonas do chip: a animacao delas nao pode por as outras para rodar.
    let mut zonas: Vec<Iluminacao> = info.zonas.iter().map(|z| if no_chip(z) || alvo.vazia(&z.id) { Iluminacao::fixa(Cor::PRETO) } else { alvo.iluminacao(&z.id).clone() }).collect();
    let anima = zonas.iter().any(movel);
    if !poupa_envios(info, &alvo.cfg) {
        return (if anima { Modo::Animado } else { Modo::Parado }, zonas);
    }
    for z in &mut zonas {
        // `para_firmware` nao recebe a leitura, entao a cor ja vai pronta.
        if z.efeito == TipoEfeito::Temperatura {
            *z = Iluminacao::fixa(cor_da_temperatura(z, temperatura_c));
        }
    }
    if !anima {
        return (Modo::Parado, zonas);
    }
    if !firmware_recusado {
        let suportados = &info.capacidades.efeitos_firmware;
        let no_chip: Vec<Iluminacao> = zonas.iter().map(|z| ajustar_firmware(efeitos::para_firmware(&para_o_chip(z), suportados), &alvo.cfg)).collect();
        if no_chip.iter().all(|z| suportados.contains(&z.efeito)) {
            return (Modo::Firmware(no_chip), zonas);
        }
    }
    for z in zonas.iter_mut().filter(|z| movel(z)) {
        *z = parada(&para_o_chip(z));
    }
    (Modo::Parado, zonas)
}

/// O chip nao conhece brilho e correcao do dispositivo: vao embutidos nos campos.
fn ajustar_firmware(mut i: Iluminacao, cfg: &ConfigDispositivo) -> Iluminacao {
    i.brilho *= cfg.brilho;
    efeitos::ajustar(&mut i.cores, &ConfigDispositivo { brilho: 1.0, correcao: cfg.correcao, ..Default::default() });
    i
}

/// Versao sem movimento de um efeito que nem o chip nem o envio continuo podem mostrar.
fn parada(i: &Iluminacao) -> Iluminacao {
    let efeito = match i.efeito {
        TipoEfeito::OndaCores | TipoEfeito::Aurora | TipoEfeito::Alternar | TipoEfeito::Plasma | TipoEfeito::Mare | TipoEfeito::RodaCores | TipoEfeito::Espiral => TipoEfeito::Gradiente,
        _ => TipoEfeito::Fixo,
    };
    Iluminacao { efeito, ..sem_camadas(i) }
}

/// Sincronizado: posicao no mapa comum. Independente: 0..1 do proprio dispositivo.
pub fn pontos(info: &InfoDispositivo, cfg: &ConfigDispositivo) -> Vec<Vec<Ponto>> {
    let p = if cfg.sincronizado { cfg.posicao } else { Posicao::default() };
    info.zonas.iter().map(|z| montagem::posicoes(z, cfg.zonas.get(&z.id)).into_iter().map(|(x, y)| Ponto { x: p.x + x * p.largura, y: p.y + y * p.altura }).collect()).collect()
}

/// Quantos LEDs o usuario quer na saida; `None` = o que o driver escolheu. O limite da zona e aplicado por quem chama.
pub fn tamanho_pedido(cfg: Option<&ConfigZona>, minimo: u16) -> Option<u16> {
    let c = cfg?;
    if c.vazia {
        return Some(minimo);
    }
    c.montagem.as_ref().map(Montagem::total).or(c.leds)
}

/// Maior diferenca entre canais: medida simples de "da para perceber?".
pub fn diferenca(a: Cor, b: Cor) -> u8 {
    a.r.abs_diff(b.r).max(a.g.abs_diff(b.g)).max(a.b.abs_diff(b.b))
}

/// Lugar inicial no mapa comum (y cresce para baixo): gabinete a esquerda, mesa a direita, nada por cima de nada.
/// `indice` separa pecas iguais; alem das vagas de cada tipo, elas se repetem.
pub fn posicao_padrao(tipo: TipoDispositivo, indice: usize) -> Posicao {
    const ESQUERDA: f32 = 0.24;
    const DIREITA: f32 = 0.6;
    const PONTA: f32 = 0.89;
    let (largura, altura, vagas): (f32, f32, &[(f32, f32)]) = match tipo {
        TipoDispositivo::PlacaMae => (0.18, 0.88, &[(0.02, 0.06)]),
        TipoDispositivo::Memoria => (0.15, 0.12, &[(ESQUERDA, 0.06), (ESQUERDA + 0.16, 0.06), (ESQUERDA, 0.2), (ESQUERDA + 0.16, 0.2)]),
        TipoDispositivo::PlacaVideo => (0.31, 0.14, &[(ESQUERDA, 0.4), (ESQUERDA, 0.6)]),
        TipoDispositivo::Fita => (0.15, 0.06, &[(ESQUERDA, 0.8), (ESQUERDA + 0.16, 0.8), (ESQUERDA, 0.88), (ESQUERDA + 0.16, 0.88)]),
        TipoDispositivo::Teclado => (0.26, 0.26, &[(DIREITA, 0.68), (DIREITA, 0.38)]),
        TipoDispositivo::Outro => (0.12, 0.12, &[(DIREITA, 0.06), (DIREITA + 0.14, 0.06), (DIREITA, 0.2), (DIREITA + 0.14, 0.2)]),
        TipoDispositivo::Mouse => (0.09, 0.2, &[(PONTA, 0.74), (PONTA, 0.28)]),
        TipoDispositivo::Headset => (0.09, 0.2, &[(PONTA, 0.51), (PONTA, 0.05)]),
    };
    let (x, y) = vagas[indice % vagas.len()];
    Posicao { x, y, largura, altura }
}

#[cfg(test)]
pub mod testes {
    use super::*;
    use matiz_hardware::simulado;
    use matiz_nucleo::{Forma, TipoPeca};

    const AZUL: Cor = Cor::nova(0, 0, 255);
    const VERDE: Cor = Cor::nova(0, 255, 0);

    pub fn alvo(global: Iluminacao) -> Alvo {
        Alvo { ligado: true, manter_faixas: false, global, cfg: ConfigDispositivo::default(), fps: 30, alivio: None }
    }

    pub fn luz(efeito: TipoEfeito, cores: &[Cor]) -> Iluminacao {
        Iluminacao { efeito, cores: cores.to_vec(), ..Default::default() }
    }

    fn info(id: &str) -> InfoDispositivo {
        simulado::criar().iter().find(|c| c.info().id == id).unwrap().info().clone()
    }

    fn zona(i: Iluminacao) -> ConfigZona {
        ConfigZona { iluminacao: Some(i), ..Default::default() }
    }

    #[test]
    fn montagem_manda_no_tamanho_e_no_desenho() {
        let anel = |quantidade| Montagem { peca: TipoPeca::Fan, forma: Forma::Anel, leds_por_peca: 16, quantidade, ..Default::default() };
        let com = |c| tamanho_pedido(Some(&c), 1);
        assert_eq!(tamanho_pedido(None, 1), None);
        assert_eq!(com(ConfigZona { leds: Some(9), ..Default::default() }), Some(9));
        assert_eq!(com(ConfigZona { leds: Some(9), montagem: Some(anel(3)), ..Default::default() }), Some(48));
        assert_eq!(com(ConfigZona { leds: Some(9), montagem: Some(anel(3)), vazia: true, ..Default::default() }), Some(1));

        let mut placa = info("simulado:placa");
        placa.zonas[0].leds = simulado::linha(16);
        let mut cfg = ConfigDispositivo { sincronizado: false, ..Default::default() };
        cfg.zonas.insert("jrainbow1".into(), ConfigZona { montagem: Some(anel(1)), ..Default::default() });
        let p = &pontos(&placa, &cfg)[0];
        assert!((p[0].x - 0.5).abs() < 1e-4 && p[0].y.abs() < 1e-4 && (p[8].y - 1.0).abs() < 1e-4, "topo e base do anel: {p:?}");
    }

    #[test]
    fn saida_vazia_e_preta_e_nao_anima() {
        let placa = info("simulado:placa");
        let mut a = alvo(Iluminacao::fixa(VERDE));
        a.cfg.quadro_a_quadro = true;
        let onda = luz(TipoEfeito::OndaArcoIris, &[AZUL]);
        a.cfg.zonas.insert("jrainbow2".into(), ConfigZona { iluminacao: Some(onda), vazia: true, ..Default::default() });
        let (modo, zonas) = resolver(&a, &placa, None, false);
        assert_eq!((modo, zonas[0].cor_principal(), zonas[1].cor_principal()), (Modo::Parado, VERDE, Cor::PRETO));
        if let Some(z) = a.cfg.zonas.get_mut("jrainbow2") {
            z.iluminacao = Some(luz(TipoEfeito::Temperatura, &[AZUL, VERDE]));
        }
        assert!(!a.usa_temperatura(&placa));
    }

    #[test]
    fn zona_vence_dispositivo_que_vence_global() {
        let mut a = alvo(Iluminacao::fixa(VERDE));
        a.cfg.iluminacao = Iluminacao::fixa(AZUL);
        assert_eq!(a.iluminacao("logo").cor_principal(), VERDE);
        a.cfg.sincronizado = false;
        assert_eq!(a.iluminacao("logo").cor_principal(), AZUL);
        a.cfg.zonas.insert("logo".into(), zona(Iluminacao::fixa(Cor::BRANCO)));
        for sincronizado in [false, true] {
            a.cfg.sincronizado = sincronizado;
            assert_eq!(a.iluminacao("logo").cor_principal(), Cor::BRANCO);
        }
        assert_eq!(a.iluminacao("fans").cor_principal(), VERDE);
    }

    #[test]
    fn mapa_comum_so_quando_sincronizado() {
        let i = info("simulado:gpu");
        let mut cfg = ConfigDispositivo { posicao: Posicao { x: 0.5, y: 0.2, largura: 0.4, altura: 0.1 }, ..Default::default() };
        let p = pontos(&i, &cfg);
        assert_eq!((p.len(), p[0].len()), (2, 3));
        assert!((p[0][0].x - 0.5).abs() < 1e-6 && (p[0][2].x - 0.9).abs() < 1e-6 && (p[0][0].y - 0.25).abs() < 1e-6);
        cfg.sincronizado = false;
        let p = pontos(&i, &cfg);
        assert_eq!((p[0][0].x, p[0][2].x, p[0][0].y), (0.0, 1.0, 0.5));
    }

    #[test]
    fn desligado_e_preto_e_parado() {
        let mut a = alvo(luz(TipoEfeito::OndaArcoIris, &[AZUL]));
        a.ligado = false;
        let (modo, zonas) = resolver(&a, &info("simulado:placa"), None, false);
        assert_eq!(modo, Modo::Parado);
        assert!(zonas.iter().all(|z| *z == Iluminacao::fixa(Cor::PRETO)));
    }

    #[test]
    fn placa_usa_o_chip_com_brilho_e_correcao_embutidos() {
        let placa = info("simulado:placa");
        let mut a = alvo(luz(TipoEfeito::Respiracao, &[Cor::nova(200, 100, 50)]));
        a.global.brilho = 0.8;
        a.cfg.brilho = 0.5;
        a.cfg.correcao = [1.0, 0.5, 1.0];
        a.cfg.zonas.insert("jrgb1".into(), zona(Iluminacao::fixa(AZUL)));
        let (modo, _) = resolver(&a, &placa, None, false);
        let Modo::Firmware(z) = modo else { panic!("{modo:?}") };
        assert_eq!((z.len(), z[0].efeito, z[2].efeito), (4, TipoEfeito::Respiracao, TipoEfeito::Fixo));
        assert!((z[0].brilho - 0.4).abs() < 1e-6 && (z[2].brilho - 0.5).abs() < 1e-6);
        assert_eq!(z[0].cores, [Cor::nova(200, 50, 50)]);

        // Recusado pelo chip: quadro parado. Liberado pelo usuario ou em outro dispositivo: quadro a quadro.
        let (modo, zonas) = resolver(&a, &placa, None, true);
        assert!(modo == Modo::Parado && !zonas.iter().any(movel));
        a.cfg.quadro_a_quadro = true;
        assert_eq!(resolver(&a, &placa, None, false).0, Modo::Animado);
        a.cfg.quadro_a_quadro = false;
        assert_eq!(resolver(&a, &info("simulado:gpu"), None, false).0, Modo::Animado);
        // Cor fixa vai pelo envio normal.
        assert_eq!(resolver(&alvo(Iluminacao::fixa(AZUL)), &placa, None, false).0, Modo::Parado);
    }

    #[test]
    fn camadas_contam_para_movimento_e_temperatura() {
        let com = |base: TipoEfeito, capa: TipoEfeito, ativa, opacidade| Iluminacao { camadas: vec![Camada { ativa, opacidade, efeito: capa, ..Default::default() }], ..luz(base, &[AZUL, VERDE]) };
        use TipoEfeito::*;
        let casos = [
            (com(Fixo, Faiscas, true, 1.0), true, false),
            (com(Fixo, Faiscas, false, 1.0), false, false),
            (com(Fixo, Faiscas, true, 0.0), false, false),
            (com(Fixo, Temperatura, true, 1.0), false, true),
            (com(Temperatura, Gradiente, true, 1.0), false, true),
            (com(Temperatura, Faiscas, true, 1.0), true, true),
            (com(OndaCores, Temperatura, false, 1.0), true, false),
        ];
        for (i, move_se, temperatura) in &casos {
            assert_eq!((movel(i), mostra_temperatura(i)), (*move_se, *temperatura), "{i:?}");
        }
        // No chip vai so o principal; mexer nas camadas nao muda o pedido.
        let teclado = info("simulado:teclado");
        let faixa = teclado.zonas.iter().find(|z| no_chip(z)).unwrap();
        for (i, ..) in &casos {
            assert_eq!(para_zona(&alvo(i.clone()), faixa, Some(50.0)), para_zona(&alvo(sem_camadas(i)), faixa, Some(50.0)));
            let (modo, zonas) = resolver(&alvo(i.clone()), &info("simulado:placa"), Some(50.0), true);
            assert!(modo == Modo::Parado && !zonas.iter().any(movel));
        }
    }

    #[test]
    fn fundo_apagado_com_camada_animada_nao_deixa_as_fans_no_escuro() {
        use TipoEfeito::*;
        let camada = |efeito, cor, mistura| Camada { efeito, cores: vec![cor], mistura, opacidade: 0.5, ..Default::default() };
        let placa = info("simulado:placa");
        let no_chip = |i: &Iluminacao| match resolver(&alvo(i.clone()), &placa, Some(50.0), false).0 {
            Modo::Firmware(z) => (z[0].efeito, z[0].cor_principal(), z[0].brilho),
            m => panic!("{m:?}"),
        };
        let mut i = luz(Fixo, &[Cor::nova(20, 0, 10)]);
        i.camadas = vec![camada(Cometa, AZUL, Mistura::Somar), camada(Respiracao, VERDE, Mistura::Normal), camada(Temperatura, AZUL, Mistura::Normal), camada(Cometa, AZUL, Mistura::Mascara)];
        assert_eq!(no_chip(&i), (Respiracao, VERDE, 0.5), "a animada mais alta que de fato acende");
        i.camadas[1].ativa = false;
        assert_eq!(no_chip(&i), (Cometa, AZUL, 0.5));
        // Sem o chip, a cor parada tambem vem da camada.
        let (modo, zonas) = resolver(&alvo(i.clone()), &placa, None, true);
        assert_eq!((modo, zonas[0].cor_principal()), (Modo::Parado, AZUL));
        // A faixa do teclado segue a mesma regra.
        let teclado = info("simulado:teclado");
        let faixa = teclado.zonas.iter().find(|z| super::no_chip(z)).unwrap();
        assert_ne!(para_zona(&alvo(i.clone()), faixa, None).unwrap().efeito, Fixo);
        // Fundo visivel: o principal continua mandando.
        i.cores = vec![Cor::nova(90, 0, 0)];
        assert_eq!(no_chip(&i).0, Fixo);
        // Desligada, continua preta.
        assert!(resolver(&Alvo { ligado: false, ..alvo(i) }, &placa, None, false).1.iter().all(|z| *z == Iluminacao::fixa(Cor::PRETO)));
    }

    #[test]
    fn efeitos_de_varias_cores_parados_viram_gradiente() {
        use TipoEfeito::*;
        for e in [OndaCores, Aurora, Alternar, Plasma, Mare, RodaCores, Espiral] {
            let (modo, z) = resolver(&alvo(luz(e, &[AZUL, VERDE])), &info("simulado:placa"), None, true);
            assert_eq!((modo, z[0].efeito), (Modo::Parado, Gradiente), "{e:?}");
        }
    }

    #[test]
    fn temperatura_na_placa_vira_cor_fixa_calculada() {
        let placa = info("simulado:placa");
        let mut a = alvo(luz(TipoEfeito::Temperatura, &[AZUL, Cor::nova(255, 0, 0)]));
        let (modo, zonas) = resolver(&a, &placa, Some(85.0), false);
        assert_eq!((modo, &zonas[0]), (Modo::Parado, &Iluminacao::fixa(Cor::nova(255, 0, 0))));
        // Junto de uma zona animada, segue no pacote do chip como Fixo.
        a.cfg.zonas.insert("jrgb1".into(), zona(luz(TipoEfeito::Respiracao, &[VERDE])));
        let (Modo::Firmware(z), _) = resolver(&a, &placa, Some(35.0), false) else { panic!() };
        assert_eq!((z[0].efeito, z[0].cor_principal(), z[2].efeito), (TipoEfeito::Fixo, AZUL, TipoEfeito::Respiracao));
        // Nos demais, e um efeito parado, recalculado a cada leitura.
        assert_eq!(resolver(&alvo(a.global.clone()), &info("simulado:gpu"), None, false).0, Modo::Parado);
    }

    #[test]
    fn posicoes_padrao_cabem_no_mapa_e_nao_se_sobrepoem() {
        use TipoDispositivo::*;
        let sobrepoe = |a: &Posicao, b: &Posicao| a.x < b.x + b.largura && b.x < a.x + a.largura && a.y < b.y + b.altura && b.y < a.y + a.altura;
        let conferir = |pecas: &[(TipoDispositivo, usize)]| {
            for (k, &(ta, ia)) in pecas.iter().enumerate() {
                let a = posicao_padrao(ta, ia);
                let mut n = a;
                n.normalizar();
                assert_eq!(n, a, "{ta:?} {ia} fora do mapa");
                for &(tb, ib) in &pecas[k + 1..] {
                    assert!(!sobrepoe(&a, &posicao_padrao(tb, ib)), "{ta:?} {ia} sobre {tb:?} {ib}");
                }
            }
        };
        conferir(&[(PlacaMae, 0), (PlacaVideo, 0), (Memoria, 0), (Memoria, 1), (Teclado, 0)]);
        let mut todas = vec![(PlacaMae, 0)];
        for (tipo, vagas) in [(Memoria, 4), (PlacaVideo, 2), (Teclado, 2), (Mouse, 2), (Headset, 2), (Fita, 4), (Outro, 4)] {
            todas.extend((0..vagas).map(|i| (tipo, i)));
        }
        conferir(&todas);
        assert_eq!(posicao_padrao(PlacaVideo, 7), posicao_padrao(PlacaVideo, 1));
        // Os dois pentes do PC de referencia, lado a lado.
        assert_eq!(posicao_padrao(Memoria, 0).y, posicao_padrao(Memoria, 1).y);
    }
}
