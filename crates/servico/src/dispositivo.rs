//! Maquina de estados de um dispositivo, sem threads: recebe o instante e diz quando quer ser chamada de novo.
use crate::luz::{self, Alvo, Modo};
use crate::registro::anotar;
use crate::zona_chip::ZonaChip;
use matiz_hardware::{Controlador, ErroHw, Resultado};
use matiz_nucleo::efeitos::{self, Contexto, Ponto};
use matiz_nucleo::{AlivioJogo, Cor, Estatistica, Iluminacao, InfoDispositivo, Quadro, Situacao, TipoEfeito};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Folga sobre 1 s: os controladores so aceitam a repeticao contra perda depois desse tempo.
const REPETIR: Duration = Duration::from_millis(1100);
/// Piso para `intervalo_manter`: um valor absurdo do controlador nao pode fazer a thread girar.
const MANTER_MIN: Duration = Duration::from_millis(100);
const ESPERA_MIN: Duration = Duration::from_millis(500);
const ESPERA_MAX: Duration = Duration::from_secs(30);
const IDENTIFICAR: Duration = Duration::from_secs(2);
/// Intervalo minimo entre mudancas em quem pisca com envio continuo (ex.: usuario arrastando a cor).
const FOLGA_HUB: Duration = Duration::from_millis(120);
const TEMPERATURA_HUB: Duration = Duration::from_secs(5);
const OCUPADO_TOLERADO: u8 = 5;
const FPS_ALIVIO: u8 = 15;
/// Procura do instante aceso para parar a animacao: cobre o ciclo mais lento da Respiracao (10 s).
const AMOSTRAS: u32 = 40;
const ENTRE_AMOSTRAS: f64 = 0.3;

#[derive(PartialEq, Clone, Copy)]
enum Enviado {
    Nada,
    Quadro,
    Firmware,
}

/// Padrao LED a LED que o assistente mostra em uma saida.
#[derive(Clone, PartialEq, Debug)]
pub struct Teste {
    pub zona: String,
    pub leds: u16,
    pub cores: Vec<Cor>,
}

struct Falha {
    mensagem: String,
    espera: Duration,
    tentar_em: Instant,
}

struct Medidas {
    quadros: u32,
    desde: Instant,
    envios: u64,
    erros: u64,
    chamada: Duration,
    ultimo: Option<Duration>,
}

pub struct Dispositivo {
    ctl: Option<Box<dyn Controlador>>,
    info: InfoDispositivo,
    info_mudou: bool,
    /// Registrar o que o chip mostrava, na proxima vez que ele for iniciado.
    anotar_encontrado: bool,
    tamanhos_originais: Vec<u16>,
    alvo: Arc<Alvo>,
    inicio: Instant,
    /// Instante do passo atual.
    agora: Instant,

    pausado: bool,
    suspenso: bool,
    iniciado: bool,
    sujo: bool,
    /// Perdeu a conexao agora; o laco avisa o motor uma vez.
    perdido: bool,
    falha: Option<Falha>,
    ocupado: u8,
    ocupado_ate: Option<Instant>,
    identificar: Option<Instant>,
    teste: Option<Teste>,
    /// Perder a conexao e so mais uma falha: quem reconecta e o proprio controlador, em `iniciar`.
    reconecta_sozinho: bool,

    modo: Modo,
    cena: Vec<Iluminacao>,
    pontos: Vec<Vec<Ponto>>,
    firmware_recusado: bool,
    temperatura: Option<f32>,
    temperatura_usada: Option<f32>,
    temperatura_em: Option<Instant>,

    quadro: Quadro,
    ultimo: Quadro,
    ultimo_firmware: Vec<Iluminacao>,
    enviado: Enviado,
    enviado_em: Option<Instant>,
    repetir_em: Option<Instant>,
    passo: Option<u64>,
    /// Instante (s) do ultimo quadro animado desta cena.
    t_quadro: Option<f64>,
    /// Modo de Jogo: instante em que a animacao parou. Recompor com ele da sempre a mesma imagem.
    congelado: Option<f64>,
    /// Instante a partir do qual a imagem esta acesa o bastante para parar nela.
    congelar_de: Option<f64>,
    medidas: Medidas,

    manter_cada: Option<Duration>,
    /// Ultima vez que o dispositivo recebeu cores de verdade.
    trafego_em: Option<Instant>,
    zonas_chip: Vec<ZonaChip>,
    zonas_sujas: bool,
}

/// Um panico dentro de um controlador vira erro comum e fica contido no dispositivo.
fn protegido<T>(f: impl FnOnce() -> Resultado<T>) -> Resultado<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(ErroHw::Falha("falha interna no controlador".into())))
}

/// Intensidade media (0..=255), pelo canal mais forte de cada LED.
fn luz_media(q: &Quadro) -> f32 {
    let (soma, n) = q.zonas.iter().flatten().fold((0u32, 0u32), |(s, n), c| (s + u32::from(c.r.max(c.g).max(c.b)), n + 1));
    soma as f32 / n.max(1) as f32
}

/// Numero do quadro, instante (s) dele e quando vem o proximo. A grade parte do inicio comum: dispositivos com o
/// mesmo passo calculam exatamente o mesmo instante, e um atraso pula quadros em vez de acumular.
fn grade(inicio: Instant, agora: Instant, fps: u8) -> (u64, f64, Instant) {
    let fps = f64::from(fps.max(1));
    let k = ((agora.saturating_duration_since(inicio).as_secs_f64() + 0.0005) * fps).floor();
    (k as u64, k / fps, inicio + Duration::from_secs_f64((k + 1.0) / fps))
}

impl Dispositivo {
    pub fn novo(ctl: Box<dyn Controlador>, alvo: Arc<Alvo>, inicio: Instant) -> Self {
        let info = ctl.info().clone();
        let mut d = Self {
            tamanhos_originais: info.zonas.iter().map(|z| z.leds.len() as u16).collect(),
            ctl: Some(ctl),
            info,
            info_mudou: true,
            anotar_encontrado: true,
            alvo,
            inicio,
            agora: Instant::now(),
            pausado: false,
            suspenso: false,
            iniciado: false,
            sujo: true,
            perdido: false,
            falha: None,
            ocupado: 0,
            ocupado_ate: None,
            identificar: None,
            teste: None,
            reconecta_sozinho: false,
            modo: Modo::Parado,
            cena: Vec::new(),
            pontos: Vec::new(),
            firmware_recusado: false,
            temperatura: None,
            temperatura_usada: None,
            temperatura_em: None,
            quadro: Quadro::default(),
            ultimo: Quadro::default(),
            ultimo_firmware: Vec::new(),
            enviado: Enviado::Nada,
            enviado_em: None,
            repetir_em: None,
            passo: None,
            t_quadro: None,
            congelado: None,
            congelar_de: None,
            medidas: Medidas { quadros: 0, desde: Instant::now(), envios: 0, erros: 0, chamada: Duration::ZERO, ultimo: None },
            manter_cada: None,
            trafego_em: None,
            zonas_chip: Vec::new(),
            zonas_sujas: true,
        };
        d.zonas_chip = ZonaChip::das_zonas(&d.info.zonas);
        d.resolver();
        d
    }

    pub fn que_reconecta_sozinho(mut self) -> Self {
        self.reconecta_sozinho = true;
        self
    }

    // ---- mudancas vindas de fora ----

    pub fn definir_alvo(&mut self, alvo: Arc<Alvo>) {
        if *alvo == *self.alvo {
            return;
        }
        if (Alvo { fps: alvo.fps, alivio: alvo.alivio, ..(*self.alvo).clone() }) == *alvo {
            // So o ritmo mudou: a imagem atual continua valendo.
            self.alvo = alvo;
            return;
        }
        let antes = self.alvo.cfg.ativo && self.autorizado();
        self.alvo = alvo;
        let reativado = self.alvo.cfg.ativo && self.autorizado() && !antes;
        if reativado || self.redimensoes().next().is_some() {
            self.reiniciar();
        }
        self.resolver();
    }

    pub fn definir_temperatura(&mut self, t: Option<f32>) {
        if self.temperatura == t {
            return;
        }
        self.temperatura = t;
        self.zonas_sujas = true;
        if !luz::poupa_envios(&self.info, &self.alvo.cfg) && self.alvo.usa_temperatura(&self.info) {
            self.sujo = true;
        }
    }

    pub fn pausar(&mut self, pausado: bool) {
        if self.pausado != pausado {
            self.pausado = pausado;
            self.identificar = None;
            self.testar(None);
            self.falha = None;
            self.reiniciar();
        }
    }

    /// Refaz `iniciar` e reenvia tudo no proximo passo.
    pub fn reiniciar(&mut self) {
        self.iniciado = false;
        self.esquecer_envio();
        if let Some(f) = &mut self.falha {
            f.tentar_em = Instant::now();
        }
    }

    pub fn trocar(&mut self, ctl: Box<dyn Controlador>) {
        self.soltar();
        self.info = ctl.info().clone();
        self.info_mudou = true;
        self.tamanhos_originais = self.info.zonas.iter().map(|z| z.leds.len() as u16).collect();
        self.zonas_chip = ZonaChip::das_zonas(&self.info.zonas);
        self.ctl = Some(ctl);
        self.falha = None;
        self.perdido = false;
        self.firmware_recusado = false;
        self.reiniciar();
        self.resolver();
    }

    pub fn identificar(&mut self, agora: Instant) {
        self.identificar = Some(agora);
        self.passo = None;
    }

    /// `None` volta ao normal.
    pub fn testar(&mut self, teste: Option<Teste>) {
        if self.teste == teste {
            return;
        }
        self.teste = teste;
        self.identificar = None;
        (self.passo, self.sujo) = (None, true);
        if self.redimensoes().next().is_some() {
            self.reiniciar();
        }
    }

    pub fn suspender(&mut self, apagar: bool) {
        self.testar(None);
        if apagar && self.pode_escrever() {
            self.deixar_cor(Cor::PRETO);
        }
        self.suspenso = true;
    }

    pub fn retomar(&mut self) {
        self.suspenso = false;
        self.anotar_encontrado = true;
        self.reiniciar();
    }

    pub fn gravar_inicializacao(&mut self, cor: Cor) -> Result<(), String> {
        if !self.info.capacidades.grava_inicializacao {
            return Err("Este dispositivo não permite gravar a cor inicial.".into());
        }
        if !self.pode_escrever() || self.suspenso {
            return Err("O dispositivo não está disponível agora.".into());
        }
        if !self.iniciado {
            self.preparar().map_err(|e| format!("Não foi possível gravar: {e}."))?;
        }
        let r = self.chamar(|c| c.gravar_inicializacao(cor));
        self.reiniciar();
        match r {
            Ok(()) => anotar(format!("{}: cor inicial {} gravada no chip", self.info.id, cor.hex())),
            Err(e) => {
                anotar(format!("{}: falha ao gravar a cor inicial: {e}", self.info.id));
                let texto = format!("Não foi possível gravar: {e}.");
                self.falhar(e, Instant::now());
                return Err(texto);
            }
        }
        Ok(())
    }

    /// Ultima chamada: deixa a cor final (se houver) e larga o handle.
    pub fn encerrar(&mut self, cor: Option<Cor>) {
        if let Some(cor) = cor.filter(|_| self.pode_escrever()) {
            self.deixar_cor(cor);
        }
        self.soltar();
    }

    // ---- consultas ----

    pub fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    pub fn tomar_info_mudou(&mut self) -> bool {
        // O tamanho durante um teste e passageiro: a interface continua vendo o configurado.
        self.teste.is_none() && std::mem::take(&mut self.info_mudou)
    }

    pub fn tomar_perdido(&mut self) -> bool {
        std::mem::take(&mut self.perdido)
    }

    pub fn situacao(&self) -> Situacao {
        if !self.autorizado() {
            Situacao::AguardandoConfirmacao
        } else if !self.alvo.cfg.ativo {
            Situacao::Desativado
        } else if self.pausado {
            Situacao::Pausado
        } else if let Some(f) = &self.falha {
            Situacao::Erro(f.mensagem.clone())
        } else if let Some(p) = self.zonas_chip.iter().find_map(ZonaChip::problema) {
            Situacao::Erro(p)
        } else {
            Situacao::Funcionando
        }
    }

    pub fn saudavel(&self) -> bool {
        self.ctl.is_some() && self.falha.is_none()
    }

    pub fn iniciado(&self) -> bool {
        self.iniciado
    }

    pub fn usando_firmware(&self) -> bool {
        self.enviado == Enviado::Firmware
    }

    pub fn estatisticas(&mut self, do_controlador: bool) -> Vec<Estatistica> {
        let decorrido = self.medidas.desde.elapsed().as_secs_f32();
        let por_segundo = if decorrido > 0.05 { self.medidas.quadros as f32 / decorrido } else { 0.0 };
        self.medidas.quadros = 0;
        self.medidas.desde = Instant::now();
        let virgula = |v: f32| format!("{v:.1}").replace('.', ",");
        let mut lista = vec![
            Estatistica::nova("Quadros/s", virgula(por_segundo)),
            Estatistica::nova("Envios", self.medidas.envios.to_string()),
            Estatistica::nova("Último envio", self.medidas.ultimo.map_or("-".into(), |d| format!("{} ms", virgula(d.as_secs_f32() * 1000.0)))),
            Estatistica::nova("Erros", self.medidas.erros.to_string()),
            Estatistica::nova("LEDs", self.info.total_leds().to_string()),
        ];
        if do_controlador && self.saudavel() && !self.suspenso {
            lista.extend(self.chamar(|c| Ok(c.estatisticas())).unwrap_or_default());
        }
        lista
    }

    // ---- funcionamento ----

    /// Faz o que estiver na hora e devolve quando precisa rodar de novo (`None` = so com novidade).
    pub fn passo(&mut self, agora: Instant) -> Option<Instant> {
        if !self.pode_escrever() || self.suspenso {
            return None;
        }
        if let Some(espera) = self.falha.as_ref().map(|f| f.tentar_em).or(self.ocupado_ate).filter(|&e| agora < e) {
            return Some(espera);
        }
        self.ocupado_ate = None;
        self.agora = agora;
        match self.avancar(agora) {
            Ok(proximo) => proximo,
            Err(e) => self.falhar(e, agora),
        }
    }

    fn avancar(&mut self, agora: Instant) -> Resultado<Option<Instant>> {
        if !self.iniciado {
            self.preparar()?;
        }
        if self.teste.is_some() {
            return self.mostrar_teste(agora);
        }
        if let Some(desde) = self.identificar {
            let decorrido = agora.saturating_duration_since(desde);
            if decorrido < IDENTIFICAR {
                return self.piscar(desde, decorrido, agora).map(Some);
            }
            self.identificar = None;
            self.passo = None;
            self.sujo = true;
        }

        let mut proximo = self.conferir_temperatura(agora);
        let pausar = self.pausa_animacao();
        if pausar {
            self.tentar_congelar();
        } else {
            (self.congelado, self.congelar_de) = (None, None);
        }
        let animado = self.modo == Modo::Animado && self.congelado.is_none();
        let (k, t, fim) = grade(self.inicio, agora, self.fps());
        let t = self.congelado.unwrap_or(t);
        // Animado respeita a grade mesmo com a configuracao mudando a cada instante.
        let na_hora = if animado { self.passo != Some(k) } else { self.sujo };
        if na_hora {
            if let Some(livre) = self.enviado_em.map(|e| e + self.folga()).filter(|&l| !animado && self.enviado != Enviado::Nada && agora < l) {
                return Ok(Some(livre));
            }
            let mudou = match &self.modo {
                Modo::Firmware(z) => self.enviado != Enviado::Firmware || *z != self.ultimo_firmware,
                _ => {
                    self.compor(t);
                    self.enviado != Enviado::Quadro || self.quadro != self.ultimo
                }
            };
            if mudou && !self.enviar()? {
                // O chip recusou os efeitos: ja resolvido de novo sem eles, vale outra volta agora.
                return self.avancar(agora);
            }
            if mudou {
                // Conta do fim do envio: os controladores fazem o mesmo, e um barramento lento comeria a folga.
                self.repetir_em = Some(self.fim() + REPETIR);
            }
            self.sujo = false;
            self.passo = Some(k);
            if self.modo == Modo::Animado {
                self.t_quadro = Some(t);
            }
            if pausar {
                self.tentar_congelar();
            }
        }
        if self.modo == Modo::Animado && self.congelado.is_none() {
            proximo = Some(fim);
        }
        let repetir = self.repetir_na_hora(agora)?;
        let manter = self.manter(agora)?;
        let zonas = self.cuidar_das_zonas(agora)?;
        Ok(proximo.into_iter().chain(repetir).chain(manter).chain(zonas).min())
    }

    fn repetir_na_hora(&mut self, agora: Instant) -> Resultado<Option<Instant>> {
        if let Some(r) = self.repetir_em.filter(|r| agora < *r) {
            return Ok(Some(r));
        }
        if self.repetir_em.take().is_some() {
            self.repetir()?;
        }
        Ok(None)
    }

    /// Sempre LED a LED, mesmo em quem prefere os efeitos do chip. As zonas do chip ficam como estao: apaga-las por
    /// alguns segundos gastaria memoria permanente.
    fn mostrar_teste(&mut self, agora: Instant) -> Resultado<Option<Instant>> {
        if self.sujo {
            if let Some(livre) = self.enviado_em.map(|e| e + self.folga()).filter(|&l| self.enviado != Enviado::Nada && agora < l) {
                return Ok(Some(livre));
            }
            self.quadro = Quadro::uniforme(&self.info, Cor::PRETO);
            if let Some(t) = &self.teste {
                let zona = self.info.zonas.iter().position(|z| z.id == t.zona).and_then(|i| self.quadro.zonas.get_mut(i));
                for (led, cor) in zona.into_iter().flatten().zip(&t.cores) {
                    *led = *cor;
                }
            }
            if self.enviado != Enviado::Quadro || self.quadro != self.ultimo {
                self.enviar_quadro()?;
                self.repetir_em = Some(self.fim() + REPETIR);
            }
            self.sujo = false;
        }
        let repetir = self.repetir_na_hora(agora)?;
        let manter = self.manter(agora)?;
        Ok(repetir.into_iter().chain(manter).min())
    }

    /// O Modo de Jogo para a animacao deste dispositivo? Efeitos do chip nao custam nada e seguem.
    fn pausa_animacao(&self) -> bool {
        let pausa = match self.alvo.alivio {
            None => false,
            Some(AlivioJogo::Leve) => self.info.capacidades.envio_custoso,
            Some(AlivioJogo::Maximo) => true,
        };
        pausa && self.modo == Modo::Animado
    }

    /// Para no ultimo quadro enviado. Se ele for um vale (Respiracao quase apagada), a animacao segue ate o proximo
    /// instante aceso, senao as luzes passariam o jogo inteiro escuras.
    fn tentar_congelar(&mut self) {
        let Some(t) = self.t_quadro.filter(|_| self.congelado.is_none()) else { return };
        let de = match self.congelar_de {
            Some(de) => de,
            None => {
                let instantes = (0..AMOSTRAS).map(|n| t + f64::from(n) * ENTRE_AMOSTRAS);
                let luzes: Vec<(f64, f32)> = instantes
                    .map(|t| {
                        self.compor(t);
                        (t, luz_media(&self.quadro))
                    })
                    .collect();
                let pico = luzes.iter().map(|(_, l)| *l).fold(0.0, f32::max);
                luzes.iter().find(|(_, l)| *l >= pico * 0.5).map_or(t, |(t, _)| *t)
            }
        };
        self.congelar_de = Some(de);
        if t >= de {
            self.congelado = Some(t);
        }
    }

    /// Reenvia o quadro parado a quem volta sozinho ao efeito salvo. Nao conta como quadro nem como envio.
    fn manter(&mut self, agora: Instant) -> Resultado<Option<Instant>> {
        let Some(cada) = self.manter_cada.filter(|_| self.enviado == Enviado::Quadro) else { return Ok(None) };
        let quando = self.trafego_em.map_or(agora, |t| t + cada);
        if agora < quando {
            return Ok(Some(quando));
        }
        self.chamar(|c| c.manter())?;
        let fim = self.fim();
        self.trafego_em = Some(fim);
        Ok(Some(fim + cada))
    }

    /// Uma falha aqui fica na zona: o resto do dispositivo segue. So a desconexao vale para todos.
    fn cuidar_das_zonas(&mut self, agora: Instant) -> Resultado<Option<Instant>> {
        let mut proximo = None;
        if std::mem::take(&mut self.zonas_sujas) {
            for z in &mut self.zonas_chip {
                let Some(zona) = self.info.zonas.get(z.indice) else { continue };
                let espera = z.resolver(&self.alvo, zona, self.temperatura, agora);
                self.zonas_sujas |= espera.is_some();
                proximo = proximo.into_iter().chain(espera).min();
            }
        }
        for k in 0..self.zonas_chip.len() {
            let quando = match self.zonas_chip[k].pendente(agora) {
                Ok(i) => {
                    self.enviar_zona(k, i)?;
                    self.zonas_chip[k].pendente(self.fim()).err().flatten()
                }
                Err(quando) => quando,
            };
            proximo = proximo.into_iter().chain(quando).min();
        }
        Ok(proximo)
    }

    fn enviar_zona(&mut self, k: usize, i: Iluminacao) -> Resultado<()> {
        let indice = self.zonas_chip[k].indice;
        match self.chamar(|c| c.aplicar_zona_firmware(indice, &i)) {
            Ok(foi) => {
                self.medidas.envios += u64::from(foi);
                self.zonas_chip[k].concluir(i);
                Ok(())
            }
            Err(ErroHw::Desconectado) => Err(ErroHw::Desconectado),
            Err(e) => {
                self.medidas.erros += 1;
                anotar(format!("{}: {}: {e}", self.info.id, self.zonas_chip[k].nome));
                let fim = self.fim();
                self.zonas_chip[k].falhar(e.to_string(), fim);
                Ok(())
            }
        }
    }

    /// Ultima cor antes de dormir ou sair: as zonas do chip recebem na hora, sem esperar assentar.
    fn deixar_cor(&mut self, cor: Cor) {
        if self.reconecta_sozinho && !self.iniciado {
            // Conectar so para apagar levaria segundos (Arduino reiniciando, WLED mudo) e atrasaria o desligamento.
            return;
        }
        if self.enviar_cor_final(cor) == Err(ErroHw::Desconectado) {
            return;
        }
        for k in 0..self.zonas_chip.len() {
            let i = Iluminacao::fixa(cor);
            let tem_fixo = self.info.zonas.get(self.zonas_chip[k].indice).is_some_and(|z| z.efeitos_firmware.contains(&TipoEfeito::Fixo));
            if tem_fixo && self.zonas_chip[k].aplicada() != Some(&i) && self.enviar_zona(k, i).is_err() {
                return;
            }
        }
    }

    /// No modo direto, o chip da placa-mae fica mudo ate receber cores. Se ele continuar com energia de espera, os fans
    /// acendem por um instante ao ligar o PC. Um efeito fixo do proprio chip segue mandando a cor sozinho. Nao grava nada.
    fn enviar_cor_final(&mut self, cor: Cor) -> Resultado<()> {
        let c = &self.info.capacidades;
        if c.evita_quadro_a_quadro && c.efeitos_firmware.contains(&TipoEfeito::Fixo) {
            if !self.iniciado {
                self.preparar()?;
            }
            let zonas = vec![Iluminacao::fixa(cor); self.info.zonas.len()];
            match self.chamar(|c| c.aplicar_firmware(&zonas)) {
                Ok(foi) => {
                    self.concluir_envio(foi, Enviado::Firmware);
                    self.ultimo_firmware = zonas;
                    return Ok(());
                }
                Err(ErroHw::Desconectado) => return Err(ErroHw::Desconectado),
                Err(e) => anotar(format!("{}: cor final pelo chip falhou ({e})", self.info.id)),
            }
        }
        self.enviar_cor(cor)
    }

    /// Fim da operacao que acabou de rodar.
    fn fim(&self) -> Instant {
        self.agora.max(Instant::now())
    }

    /// Nos hubs sensiveis, so adota uma leitura nova quando a cor muda de forma visivel e com folga entre envios.
    fn conferir_temperatura(&mut self, agora: Instant) -> Option<Instant> {
        if self.temperatura == self.temperatura_usada || !luz::poupa_envios(&self.info, &self.alvo.cfg) || !self.alvo.usa_temperatura(&self.info) {
            return None;
        }
        let visivel = self.temperatura_usada.is_none()
            || self.info.zonas.iter().map(|z| self.alvo.iluminacao(&z.id)).filter(|i| luz::mostra_temperatura(i)).any(|i| luz::temperatura_visivel(i, self.temperatura, self.temperatura_usada));
        if !visivel {
            return None;
        }
        if let Some(livre) = self.temperatura_em.map(|e| e + TEMPERATURA_HUB).filter(|&l| agora < l) {
            return Some(livre);
        }
        self.temperatura_em = Some(agora);
        self.temperatura_usada = self.temperatura;
        self.resolver();
        None
    }

    fn piscar(&mut self, desde: Instant, decorrido: Duration, agora: Instant) -> Resultado<Instant> {
        let (cor, proximo) = if luz::poupa_envios(&self.info, &self.alvo.cfg) {
            // Degraus de meio segundo: quatro envios no total.
            let degrau = decorrido.as_millis() as u32 / 500;
            (if degrau.is_multiple_of(2) { Cor::BRANCO } else { Cor::PRETO }, desde + Duration::from_millis(500) * (degrau + 1))
        } else {
            let luz = 0.5 + 0.5 * (decorrido.as_secs_f32() * std::f32::consts::TAU).cos();
            (Cor::BRANCO.escalar(luz), grade(desde, agora, self.fps()).2)
        };
        self.quadro = Quadro::uniforme(&self.info, cor);
        if self.enviado != Enviado::Quadro || self.quadro != self.ultimo {
            self.enviar_quadro()?;
        }
        Ok(proximo.min(desde + IDENTIFICAR))
    }

    /// Falhou: espera crescente, sempre com `iniciar` antes de tentar de novo.
    fn falhar(&mut self, e: ErroHw, agora: Instant) -> Option<Instant> {
        self.medidas.erros += 1;
        self.esquecer_envio();
        if e == ErroHw::Desconectado && !self.reconecta_sozinho {
            anotar(format!("{}: {e}", self.info.id));
            self.soltar();
            self.perdido = true;
            self.falha = Some(Falha { mensagem: e.to_string(), espera: ESPERA_MIN, tentar_em: agora });
            return None;
        }
        if e == ErroHw::Ocupado && self.falha.is_none() && self.ocupado < OCUPADO_TOLERADO {
            // Outro programa usando o barramento por um instante nao e defeito.
            self.ocupado += 1;
            self.ocupado_ate = Some(agora + Duration::from_millis(100));
            return self.ocupado_ate;
        }
        self.iniciado = false;
        let espera = self.falha.as_ref().map_or(ESPERA_MIN, |f| (f.espera * 2).min(ESPERA_MAX));
        anotar(format!("{}: {e}", self.info.id));
        self.falha = Some(Falha { mensagem: e.to_string(), espera, tentar_em: agora + espera });
        Some(agora + espera)
    }

    /// Erro vindo de fora do controlador (panico no proprio passo).
    pub fn falhar_interno(&mut self, agora: Instant) -> Option<Instant> {
        self.falhar(ErroHw::Falha("falha interna".into()), agora)
    }

    /// Regra 5 da arquitetura: modelo nunca conferido nao recebe nada ate o usuario aceitar.
    fn autorizado(&self) -> bool {
        self.alvo.cfg.confirmado || !self.info.capacidades.exige_confirmacao
    }

    fn pode_escrever(&self) -> bool {
        self.ctl.is_some() && self.alvo.cfg.ativo && !self.pausado && self.autorizado()
    }

    fn soltar(&mut self) {
        if let Some(ctl) = self.ctl.take() {
            let _ = protegido(move || {
                drop(ctl);
                Ok(())
            });
        }
        self.iniciado = false;
    }

    fn esquecer_envio(&mut self) {
        self.enviado = Enviado::Nada;
        self.repetir_em = None;
        self.passo = None;
        self.sujo = true;
    }

    fn fps(&self) -> u8 {
        let limite = match self.info.capacidades.fps_max {
            0 => 30,
            n => n,
        };
        let pedido = if self.alvo.alivio == Some(AlivioJogo::Leve) { self.alvo.fps.min(FPS_ALIVIO) } else { self.alvo.fps };
        pedido.clamp(1, limite)
    }

    fn folga(&self) -> Duration {
        if luz::poupa_envios(&self.info, &self.alvo.cfg) {
            FOLGA_HUB
        } else {
            Duration::from_secs(1) / u32::from(self.info.capacidades.fps_max.max(20))
        }
    }

    fn resolver(&mut self) {
        let t = if luz::poupa_envios(&self.info, &self.alvo.cfg) { self.temperatura_usada } else { self.temperatura };
        let (modo, cena) = luz::resolver(&self.alvo, &self.info, t, self.firmware_recusado);
        let pontos = luz::pontos(&self.info, &self.alvo.cfg);
        if (&modo, &cena, &pontos) != (&self.modo, &self.cena, &self.pontos) {
            // Cena nova: nem a imagem parada nem a busca pelo instante aceso servem mais.
            (self.t_quadro, self.congelado, self.congelar_de) = (None, None, None);
        }
        (self.modo, self.cena, self.pontos) = (modo, cena, pontos);
        self.sujo = true;
        self.zonas_sujas = true;
    }

    /// Zonas cujo tamanho difere do configurado (ou do original, se o usuario desfez a escolha).
    fn redimensoes(&self) -> impl Iterator<Item = (String, u16)> + '_ {
        self.info.zonas.iter().enumerate().filter_map(|(i, z)| {
            let (min, max) = z.redimensionavel?;
            let pedido = match &self.teste {
                Some(t) if t.zona == z.id => Some(t.leds),
                _ => luz::tamanho_pedido(self.alvo.cfg.zonas.get(&z.id), min),
            };
            let leds = pedido.map_or_else(|| self.tamanhos_originais.get(i).copied(), |l| Some(l.clamp(min, max.max(min))))?;
            (usize::from(leds) != z.leds.len()).then(|| (z.id.clone(), leds))
        })
    }

    fn preparar(&mut self) -> Resultado<()> {
        for (zona, leds) in self.redimensoes().collect::<Vec<_>>() {
            match self.chamar(|c| c.redimensionar(&zona, leds)) {
                Ok(()) => (),
                Err(ErroHw::NaoSuportado) => anotar(format!("{}: a zona {zona} não aceitou {leds} LEDs", self.info.id)),
                Err(e) => return Err(e),
            }
            self.info = self.chamar(|c| Ok(c.info().clone()))?;
            self.info_mudou = true;
        }
        self.resolver();
        self.chamar(|c| c.iniciar())?;
        // Alguns so descobrem a versao do firmware ao conversar com o dispositivo.
        let info = self.chamar(|c| Ok(c.info().clone()))?;
        if info != self.info {
            (self.info, self.info_mudou) = (info, true);
        }
        if std::mem::take(&mut self.anotar_encontrado) {
            if let Some(e) = self.chamar(|c| Ok(c.encontrado()))? {
                anotar(format!("{}: no chip, {e}", self.info.id));
            }
        }
        self.iniciado = true;
        self.esquecer_envio();
        self.manter_cada = self.chamar(|c| Ok(c.intervalo_manter()))?.map(|d| d.max(MANTER_MIN));
        self.trafego_em = None;
        self.zonas_chip.iter_mut().for_each(ZonaChip::esquecer);
        Ok(())
    }

    fn compor(&mut self, t: f64) {
        let ctx = Contexto { temperatura_c: self.temperatura };
        self.quadro.zonas.resize_with(self.cena.len(), Vec::new);
        for ((saida, i), pontos) in self.quadro.zonas.iter_mut().zip(&self.cena).zip(&self.pontos) {
            efeitos::calcular(i, t, pontos, &ctx, saida);
            efeitos::ajustar(saida, &self.alvo.cfg);
        }
    }

    /// Envia o que o modo atual pede. `false` = o chip nao suporta e o modo foi trocado.
    fn enviar(&mut self) -> Resultado<bool> {
        let Modo::Firmware(zonas) = &self.modo else {
            self.enviar_quadro()?;
            return Ok(true);
        };
        let zonas = zonas.clone();
        match self.chamar(|c| c.aplicar_firmware(&zonas)) {
            Ok(foi) => {
                self.concluir_envio(foi, Enviado::Firmware);
                self.ultimo_firmware = zonas;
                Ok(true)
            }
            Err(ErroHw::NaoSuportado) => {
                anotar(format!("{}: o chip não aceitou o efeito; usando cor parada", self.info.id));
                self.firmware_recusado = true;
                self.resolver();
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    fn enviar_quadro(&mut self) -> Resultado<()> {
        let quadro = std::mem::take(&mut self.quadro);
        let r = self.chamar(|c| c.aplicar(&quadro));
        self.quadro = quadro;
        let foi = r?;
        // O quadro antigo vira a area de trabalho do proximo: sem alocacao por quadro.
        std::mem::swap(&mut self.quadro, &mut self.ultimo);
        self.concluir_envio(foi, Enviado::Quadro);
        Ok(())
    }

    /// Mesma chamada outra vez: o controlador manda uma unica repeticao, contra perda.
    fn repetir(&mut self) -> Resultado<()> {
        let foi = match self.enviado {
            Enviado::Nada => return Ok(()),
            Enviado::Quadro => {
                let quadro = std::mem::take(&mut self.ultimo);
                let r = self.chamar(|c| c.aplicar(&quadro));
                self.ultimo = quadro;
                r?
            }
            Enviado::Firmware => {
                let zonas = std::mem::take(&mut self.ultimo_firmware);
                let r = self.chamar(|c| c.aplicar_firmware(&zonas));
                self.ultimo_firmware = zonas;
                r?
            }
        };
        self.concluir_envio(foi, self.enviado);
        Ok(())
    }

    fn concluir_envio(&mut self, foi: bool, tipo: Enviado) {
        self.enviado = tipo;
        self.enviado_em = Some(self.fim());
        if foi || self.trafego_em.is_none() {
            self.trafego_em = self.enviado_em;
        }
        self.medidas.ultimo = Some(self.medidas.chamada);
        self.falha = None;
        self.ocupado = 0;
        self.medidas.quadros += 1;
        self.medidas.envios += u64::from(foi);
    }

    fn enviar_cor(&mut self, cor: Cor) -> Resultado<()> {
        if !self.iniciado {
            self.preparar()?;
        }
        self.quadro = Quadro::uniforme(&self.info, cor);
        self.enviar_quadro()
    }

    /// Unica porta para o controlador (fora `info`, na chegada, e o fechamento). A trava da confirmacao mora aqui, para
    /// valer mesmo que algum caminho acima esqueca de perguntar.
    fn chamar<T>(&mut self, f: impl FnOnce(&mut dyn Controlador) -> Resultado<T>) -> Resultado<T> {
        if !self.autorizado() {
            return Err(ErroHw::Recusado("aguardando a confirmação do usuário".into()));
        }
        let Some(ctl) = self.ctl.as_deref_mut() else { return Err(ErroHw::Desconectado) };
        let antes = Instant::now();
        let r = protegido(move || f(ctl));
        self.medidas.chamada = antes.elapsed();
        r
    }
}

#[cfg(test)]
pub mod testes {
    use super::*;
    use crate::luz::testes::{alvo, luz as efeito};
    use matiz_hardware::simulado;
    use matiz_nucleo::{ConfigZona, Forma, Montagem, TipoEfeito};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    #[derive(Clone, PartialEq, Debug)]
    pub enum Chamada {
        Iniciar,
        Quadro(Cor),
        Firmware(TipoEfeito),
        Redimensionar(String, u16),
        Gravar(Cor),
        Faixa(TipoEfeito, Cor),
        Manter,
        Soltar,
    }

    /// Controlador que anota as chamadas e falha sob encomenda.
    pub struct Falso {
        pub interno: Box<dyn Controlador>,
        pub diario: Arc<Mutex<Vec<Chamada>>>,
        pub defeito: Arc<Mutex<Option<Defeito>>>,
        /// So para `aplicar_zona_firmware`.
        pub defeito_faixa: Arc<Mutex<Option<Defeito>>>,
        pub manter: Option<Duration>,
        /// Chamadas a qualquer metodo, menos `info`.
        pub toques: Arc<AtomicU32>,
        pub visto: Arc<Mutex<Quadro>>,
        info: Option<InfoDispositivo>,
    }

    #[derive(Clone, PartialEq, Debug)]
    pub enum Defeito {
        Erro(ErroHw),
        Panico,
        Lento(Duration),
        SemFirmware,
    }

    impl Falso {
        pub fn novo(id: &str) -> Self {
            let interno = simulado::criar().into_iter().find(|c| c.info().id == id).unwrap();
            Self { interno, diario: Arc::default(), defeito: Arc::default(), defeito_faixa: Arc::default(), manter: None, toques: Arc::default(), visto: Arc::default(), info: None }
        }

        pub fn com_info(mut self, mudar: impl FnOnce(&mut InfoDispositivo)) -> Self {
            let mut i = self.info().clone();
            mudar(&mut i);
            self.info = Some(i);
            self
        }

        pub fn exigente(self) -> Self {
            self.com_info(|i| i.capacidades.exige_confirmacao = true)
        }

        pub fn sem_gravacao(self) -> Self {
            self.com_info(|i| i.capacidades.grava_inicializacao = false)
        }

        fn anotar(&self, c: Chamada) -> Resultado<()> {
            self.toques.fetch_add(1, Ordering::SeqCst);
            self.diario.lock().unwrap().push(c);
            Self::sofrer(&self.defeito)
        }

        fn sofrer(defeito: &Mutex<Option<Defeito>>) -> Resultado<()> {
            let d = defeito.lock().unwrap().clone();
            match d {
                Some(Defeito::Erro(e)) => Err(e),
                Some(Defeito::Panico) => panic!("panico de proposito"),
                Some(Defeito::Lento(t)) => {
                    std::thread::sleep(t);
                    Ok(())
                }
                _ => Ok(()),
            }
        }
    }

    impl Drop for Falso {
        fn drop(&mut self) {
            self.diario.lock().unwrap().push(Chamada::Soltar);
        }
    }

    impl Controlador for Falso {
        fn info(&self) -> &InfoDispositivo {
            self.info.as_ref().unwrap_or_else(|| self.interno.info())
        }
        fn aplicar_zona_firmware(&mut self, zona: usize, i: &Iluminacao) -> Resultado<bool> {
            self.anotar(Chamada::Faixa(i.efeito, i.cor_principal()))?;
            Self::sofrer(&self.defeito_faixa)?;
            self.interno.aplicar_zona_firmware(zona, i)
        }
        fn estatisticas(&mut self) -> Vec<Estatistica> {
            self.toques.fetch_add(1, Ordering::SeqCst);
            self.interno.estatisticas()
        }
        fn encontrado(&self) -> Option<String> {
            self.toques.fetch_add(1, Ordering::SeqCst);
            None
        }
        fn intervalo_manter(&self) -> Option<Duration> {
            self.toques.fetch_add(1, Ordering::SeqCst);
            self.manter
        }
        fn manter(&mut self) -> Resultado<()> {
            self.anotar(Chamada::Manter)
        }
        fn iniciar(&mut self) -> Resultado<()> {
            self.anotar(Chamada::Iniciar)?;
            self.interno.iniciar()
        }
        fn aplicar(&mut self, q: &Quadro) -> Resultado<bool> {
            self.anotar(Chamada::Quadro(q.zonas[0][0]))?;
            *self.visto.lock().unwrap() = q.clone();
            self.interno.aplicar(q)
        }
        fn aplicar_firmware(&mut self, z: &[Iluminacao]) -> Resultado<bool> {
            self.anotar(Chamada::Firmware(z[0].efeito))?;
            if *self.defeito.lock().unwrap() == Some(Defeito::SemFirmware) {
                return Err(ErroHw::NaoSuportado);
            }
            self.interno.aplicar_firmware(z)
        }
        fn gravar_inicializacao(&mut self, cor: Cor) -> Resultado<()> {
            self.anotar(Chamada::Gravar(cor))?;
            self.interno.gravar_inicializacao(cor)
        }
        fn redimensionar(&mut self, zona: &str, leds: u16) -> Resultado<()> {
            self.anotar(Chamada::Redimensionar(zona.into(), leds))?;
            self.interno.redimensionar(zona, leds)?;
            if let Some(i) = &mut self.info {
                i.zonas = self.interno.info().zonas.clone();
            }
            Ok(())
        }
    }

    struct Banca {
        d: Dispositivo,
        diario: Arc<Mutex<Vec<Chamada>>>,
        defeito: Arc<Mutex<Option<Defeito>>>,
        t0: Instant,
    }

    impl Banca {
        fn nova(id: &str, a: Alvo) -> Self {
            Self::com(Falso::novo(id), a)
        }
        fn com(f: Falso, a: Alvo) -> Self {
            let (diario, defeito, t0) = (f.diario.clone(), f.defeito.clone(), Instant::now());
            Self { d: Dispositivo::novo(Box::new(f), Arc::new(a), t0), diario, defeito, t0 }
        }
        fn defeito(&self, d: Option<Defeito>) {
            *self.defeito.lock().unwrap() = d;
        }
        fn tomar(&self) -> Vec<Chamada> {
            std::mem::take(&mut *self.diario.lock().unwrap())
        }
        /// Roda ate `fim` (ms), pulando direto para cada prazo pedido; devolve a contagem de passos.
        fn rodar(&mut self, de: u64, fim: u64) -> usize {
            let mut agora = self.t0 + Duration::from_millis(de);
            let fim = self.t0 + Duration::from_millis(fim);
            let mut passos = 1;
            while let Some(p) = self.d.passo(agora) {
                if p > fim {
                    break;
                }
                assert!(p > agora, "prazo no passado faria a thread girar");
                agora = p;
                passos += 1;
            }
            passos
        }
    }

    const AZUL: Cor = Cor::nova(0, 0, 255);
    const VERDE: Cor = Cor::nova(0, 255, 0);

    #[test]
    fn cor_fixa_envia_uma_vez_repete_uma_e_dorme() {
        for id in ["simulado:gpu", "simulado:placa"] {
            let mut b = Banca::nova(id, alvo(Iluminacao::fixa(AZUL)));
            assert!(b.rodar(0, 60_000) <= 3);
            assert_eq!(b.tomar(), [Chamada::Iniciar, Chamada::Quadro(AZUL), Chamada::Quadro(AZUL)]);
            assert_eq!(b.d.passo(b.t0 + Duration::from_secs(90)), None);
            // Mesma configuracao de novo, ou mudanca que nao altera a cena: nada sai.
            b.d.definir_alvo(Arc::new(Alvo { fps: 20, ..alvo(Iluminacao::fixa(AZUL)) }));
            b.rodar(100_000, 110_000);
            assert_eq!(b.tomar(), []);
            assert_eq!(b.d.situacao(), Situacao::Funcionando);
        }
    }

    #[test]
    fn animacao_segue_a_grade_sem_acumular_atraso() {
        // 60 pedidos, mas a GPU simulada aceita 30.
        let mut b = Banca::nova("simulado:gpu", Alvo { fps: 60, ..alvo(efeito(TipoEfeito::OndaArcoIris, &[AZUL])) });
        let passos = b.rodar(0, 2_000);
        assert!((59..=64).contains(&passos), "{passos}");
        let envios = b.tomar().len();
        assert!((55..=63).contains(&envios), "{envios}");

        let t0 = Instant::now();
        let em = |ms| grade(t0, t0 + Duration::from_millis(ms), 30);
        assert_eq!((em(0).0, em(32).0, em(34).0, em(1000).0), (0, 0, 1, 30));
        // Um atraso de 400 ms vira quadros pulados, e o proximo continua na grade.
        assert_eq!((em(400).2 - t0).as_millis(), 433);
    }

    #[test]
    fn animacao_com_imagem_parada_nao_gera_envio() {
        let mut a = alvo(efeito(TipoEfeito::Alternar, &[AZUL, AZUL]));
        a.cfg.brilho = 0.5;
        let mut b = Banca::nova("simulado:gpu", a);
        b.rodar(0, 5_000);
        assert_eq!(b.tomar().len(), 3);
    }

    #[test]
    fn placa_anima_no_chip_com_um_envio() {
        let mut b = Banca::nova("simulado:placa", alvo(efeito(TipoEfeito::OndaArcoIris, &[AZUL])));
        assert!(b.rodar(0, 60_000) <= 3);
        assert_eq!(b.tomar(), [Chamada::Iniciar, Chamada::Firmware(TipoEfeito::OndaArcoIris), Chamada::Firmware(TipoEfeito::OndaArcoIris)]);
        assert!(b.d.usando_firmware());

        let mut b = Banca::nova("simulado:placa", alvo(efeito(TipoEfeito::Respiracao, &[VERDE])));
        b.defeito(Some(Defeito::SemFirmware));
        b.rodar(0, 60_000);
        assert_eq!(b.tomar(), [Chamada::Iniciar, Chamada::Firmware(TipoEfeito::Respiracao), Chamada::Quadro(VERDE), Chamada::Quadro(VERDE)]);
        assert!(!b.d.usando_firmware() && b.d.situacao() == Situacao::Funcionando);
    }

    #[test]
    fn inativo_e_pausado_nao_escrevem_e_voltam_com_iniciar() {
        let mut b = Banca::nova("simulado:gpu", alvo(Iluminacao::fixa(AZUL)));
        b.d.pausar(true);
        assert_eq!(b.rodar(0, 60_000), 1);
        assert_eq!((b.tomar(), b.d.situacao()), (vec![], Situacao::Pausado));
        b.d.pausar(false);
        b.rodar(60_000, 70_000);
        assert_eq!(b.tomar(), [Chamada::Iniciar, Chamada::Quadro(AZUL), Chamada::Quadro(AZUL)]);

        let mut a = alvo(Iluminacao::fixa(AZUL));
        a.cfg.ativo = false;
        b.d.definir_alvo(Arc::new(a));
        b.rodar(70_000, 80_000);
        b.d.suspender(true);
        b.d.encerrar(Some(Cor::PRETO));
        assert_eq!((b.tomar(), b.d.situacao()), (vec![Chamada::Soltar], Situacao::Desativado));
    }

    #[test]
    fn erro_tenta_de_novo_com_espera_crescente() {
        let mut b = Banca::nova("simulado:gpu", alvo(Iluminacao::fixa(AZUL)));
        b.defeito(Some(Defeito::Erro(ErroHw::Falha("x".into()))));
        let (mut agora, mut esperas) = (b.t0, vec![]);
        for _ in 0..8 {
            let p = b.d.passo(agora).unwrap();
            esperas.push((p - agora).as_millis());
            agora = p;
        }
        assert_eq!(esperas, [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000]);
        assert!(b.tomar().iter().all(|c| *c == Chamada::Iniciar));
        assert_eq!(b.d.situacao(), Situacao::Erro("x".into()));
        b.defeito(None);
        b.d.passo(agora);
        assert_eq!((b.tomar(), b.d.situacao()), (vec![Chamada::Iniciar, Chamada::Quadro(AZUL)], Situacao::Funcionando));
    }

    #[test]
    fn panico_vira_erro_e_ocupado_passageiro_nao_aparece() {
        let mut b = Banca::nova("simulado:gpu", alvo(Iluminacao::fixa(AZUL)));
        b.defeito(Some(Defeito::Panico));
        assert!(b.d.passo(b.t0).is_some());
        assert!(matches!(b.d.situacao(), Situacao::Erro(_)));

        let mut b = Banca::nova("simulado:gpu", alvo(Iluminacao::fixa(AZUL)));
        b.d.passo(b.t0);
        b.tomar();
        b.defeito(Some(Defeito::Erro(ErroHw::Ocupado)));
        b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(VERDE))));
        let p = b.d.passo(b.t0 + Duration::from_secs(1)).unwrap();
        assert_eq!(b.d.situacao(), Situacao::Funcionando);
        b.defeito(None);
        b.d.passo(p);
        assert_eq!(b.tomar(), [Chamada::Quadro(VERDE), Chamada::Quadro(VERDE)]);
    }

    #[test]
    fn desconectado_larga_o_handle_e_aceita_outro() {
        let mut b = Banca::nova("simulado:gpu", alvo(Iluminacao::fixa(AZUL)));
        b.defeito(Some(Defeito::Erro(ErroHw::Desconectado)));
        assert_eq!(b.d.passo(b.t0), None);
        assert_eq!(b.tomar(), [Chamada::Iniciar, Chamada::Soltar]);
        assert!(b.d.tomar_perdido() && !b.d.tomar_perdido() && !b.d.saudavel());
        let f = Falso::novo("simulado:gpu");
        b.diario = f.diario.clone();
        b.d.trocar(Box::new(f));
        b.rodar(0, 5_000);
        assert_eq!(b.tomar(), [Chamada::Iniciar, Chamada::Quadro(AZUL), Chamada::Quadro(AZUL)]);
        assert!(b.d.saudavel());
    }

    #[test]
    fn identificar_pisca_e_volta() {
        let mut b = Banca::nova("simulado:gpu", alvo(Iluminacao::fixa(AZUL)));
        b.rodar(0, 2_000);
        b.tomar();
        b.d.identificar(b.t0 + Duration::from_secs(10));
        b.rodar(10_000, 20_000);
        let c = b.tomar();
        assert!(c.len() > 40 && c[0] == Chamada::Quadro(Cor::BRANCO) && c.contains(&Chamada::Quadro(Cor::PRETO)));
        assert_eq!(c[c.len() - 2..], [Chamada::Quadro(AZUL), Chamada::Quadro(AZUL)]);

        let mut b = Banca::nova("simulado:placa", alvo(efeito(TipoEfeito::Respiracao, &[AZUL])));
        b.rodar(0, 2_000);
        b.tomar();
        b.d.identificar(b.t0 + Duration::from_secs(10));
        b.rodar(10_000, 20_000);
        let [br, pr, fw] = [Chamada::Quadro(Cor::BRANCO), Chamada::Quadro(Cor::PRETO), Chamada::Firmware(TipoEfeito::Respiracao)];
        assert_eq!(b.tomar(), [br.clone(), pr.clone(), br, pr, fw.clone(), fw]);
    }

    #[test]
    fn tamanho_da_zona_vem_antes_de_iniciar_e_volta_ao_original() {
        let mut a = alvo(Iluminacao::fixa(AZUL));
        a.cfg.zonas.insert("jrainbow1".into(), ConfigZona { leds: Some(999), ..Default::default() });
        let mut b = Banca::nova("simulado:placa", a);
        b.d.passo(b.t0);
        assert_eq!(b.tomar()[..2], [Chamada::Redimensionar("jrainbow1".into(), 200), Chamada::Iniciar]);
        assert_eq!(b.d.info().zonas[0].leds.len(), 200);
        b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(AZUL))));
        b.d.passo(b.t0 + Duration::from_secs(1));
        assert_eq!(b.tomar()[..2], [Chamada::Redimensionar("jrainbow1".into(), 60), Chamada::Iniciar]);
    }

    #[test]
    fn arrastar_a_cor_nao_inunda_o_hub_e_termina_na_ultima() {
        let mut b = Banca::nova("simulado:placa", alvo(Iluminacao::fixa(AZUL)));
        b.d.passo(b.t0);
        b.tomar();
        for i in 0..100u8 {
            b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(Cor::nova(i, 0, 0)))));
            // O instante real quase nao anda durante o teste, entao tudo cai dentro da folga.
            b.d.passo(Instant::now());
        }
        assert!(b.tomar().len() <= 3);
        std::thread::sleep(FOLGA_HUB + Duration::from_millis(5));
        b.d.passo(Instant::now());
        assert_eq!(b.tomar(), [Chamada::Quadro(Cor::nova(99, 0, 0))]);
    }

    #[test]
    fn temperatura_no_hub_e_quantizada_e_espacada() {
        let mut b = Banca::nova("simulado:placa", alvo(efeito(TipoEfeito::Temperatura, &[AZUL, Cor::nova(255, 0, 0)])));
        b.d.definir_temperatura(Some(35.0));
        b.rodar(0, 2_000);
        b.tomar();
        // 1 grau: 5/255, imperceptivel.
        b.d.definir_temperatura(Some(36.0));
        b.rodar(6_000, 7_000);
        assert_eq!(b.tomar(), []);
        b.d.definir_temperatura(Some(60.0));
        b.d.passo(b.t0 + Duration::from_secs(8));
        assert_eq!(b.tomar().len(), 1);
        // Outra mudanca grande logo depois espera completar 5 s.
        b.d.definir_temperatura(Some(85.0));
        let mut agora = b.t0 + Duration::from_secs(9);
        for _ in 0..4 {
            agora = b.d.passo(agora).unwrap();
            if agora >= b.t0 + Duration::from_secs(13) {
                break;
            }
        }
        assert_eq!(agora, b.t0 + Duration::from_secs(13));
        b.tomar();
        b.d.passo(agora);
        assert_eq!(b.tomar(), [Chamada::Quadro(Cor::nova(255, 0, 0))]);

        // Nos demais dispositivos acompanha cada leitura, sem quadro a quadro.
        let mut b = Banca::nova("simulado:gpu", alvo(efeito(TipoEfeito::Temperatura, &[AZUL, VERDE])));
        b.rodar(0, 3_000);
        b.tomar();
        b.d.definir_temperatura(Some(85.0));
        b.rodar(5_000, 60_000);
        assert_eq!(b.tomar(), [Chamada::Quadro(VERDE), Chamada::Quadro(VERDE)]);
    }

    #[test]
    fn grava_so_quem_pode_e_reenvia_depois() {
        let mut b = Banca::nova("simulado:gpu", alvo(Iluminacao::fixa(AZUL)));
        b.rodar(0, 2_000);
        b.tomar();
        b.d.gravar_inicializacao(VERDE).unwrap();
        b.rodar(3_000, 9_000);
        assert_eq!(b.tomar(), [Chamada::Gravar(VERDE), Chamada::Iniciar, Chamada::Quadro(AZUL), Chamada::Quadro(AZUL)]);
        let mut b = Banca::com(Falso::novo("simulado:gpu").sem_gravacao(), alvo(Iluminacao::fixa(AZUL)));
        assert!(b.d.gravar_inicializacao(VERDE).is_err());
        assert_eq!(b.tomar(), []);
    }

    const S: fn(u64) -> Duration = Duration::from_secs;
    const PRETO: Cor = Cor::PRETO;

    fn fixa(c: Cor) -> Chamada {
        Chamada::Faixa(TipoEfeito::Fixo, c)
    }

    fn teclado(a: Alvo, manter: Option<Duration>) -> (Banca, Arc<Mutex<Option<Defeito>>>) {
        let mut f = Falso::novo("simulado:teclado");
        f.manter = manter;
        let faixa = f.defeito_faixa.clone();
        (Banca::com(f, a), faixa)
    }

    impl Banca {
        /// Como `rodar`, mas devolve o instante (ms) de cada chamada igual a `qual`.
        fn quando(&mut self, de: u64, fim: u64, qual: &Chamada) -> Vec<u128> {
            let (mut agora, mut lista) = (self.t0 + Duration::from_millis(de), vec![]);
            loop {
                let p = self.d.passo(agora);
                let n = self.tomar().iter().filter(|c| *c == qual).count();
                lista.extend(std::iter::repeat_n((agora - self.t0).as_millis(), n));
                match p.filter(|&p| p <= self.t0 + Duration::from_millis(fim)) {
                    Some(p) => {
                        assert!(p > agora, "prazo no passado faria a thread girar");
                        agora = p;
                    }
                    None => return lista,
                }
            }
        }
    }

    /// Quase igual: o fim de cada envio usa o relogio real, que anda alguns ms durante o teste.
    fn perto(lista: &[u128], esperado: &[u128]) {
        assert!(lista.len() == esperado.len() && lista.iter().zip(esperado).all(|(a, b)| a.abs_diff(*b) <= 25), "{lista:?} != {esperado:?}");
    }

    #[test]
    fn manter_vivo_conta_do_ultimo_envio() {
        // Cor fixa: envio em 0; a repeticao em 1,1 s nao gera trafego no simulado, entao o prazo conta do primeiro.
        let (mut b, _) = teclado(alvo(Iluminacao::fixa(AZUL)), Some(S(2)));
        perto(&b.quando(0, 9_000, &Chamada::Manter), &[2000, 4000, 6000, 8000]);
        assert_eq!(b.d.situacao(), Situacao::Funcionando);
        assert_eq!((b.d.medidas.quadros, b.d.medidas.envios), (2, 2), "quadro + repeticao; quadro + faixa");
        // Mudou a cor em 9 s: a contagem recomeca.
        b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(VERDE))));
        perto(&b.quando(9_000, 14_000, &Chamada::Manter), &[11_000, 13_000]);
        // Luzes desligadas tambem precisam do preto vivo.
        b.d.definir_alvo(Arc::new(Alvo { ligado: false, ..alvo(Iluminacao::fixa(VERDE)) }));
        perto(&b.quando(14_000, 19_000, &Chamada::Manter), &[16_000, 18_000]);
    }

    #[test]
    fn manter_so_com_imagem_parada() {
        let (mut b, _) = teclado(alvo(efeito(TipoEfeito::OndaArcoIris, &[AZUL])), Some(Duration::from_millis(500)));
        assert_eq!(b.quando(0, 5_000, &Chamada::Manter), []);
        // Animacao cuja imagem nao muda.
        let (mut b, _) = teclado(alvo(efeito(TipoEfeito::Alternar, &[AZUL, AZUL])), Some(S(2)));
        let n = b.quando(0, 9_000, &Chamada::Manter).len();
        assert!((3..=4).contains(&n), "{n}");
        // Quem nao pede continua dormindo para sempre.
        for id in ["simulado:gpu", "simulado:placa", "simulado:ram0", "simulado:teclado"] {
            let mut b = Banca::nova(id, alvo(Iluminacao::fixa(AZUL)));
            assert!(b.rodar(0, 600_000) <= 4, "{id}");
            assert!(!b.tomar().contains(&Chamada::Manter));
            assert_eq!(b.d.passo(b.t0 + S(700)), None);
        }
    }

    #[test]
    fn manter_para_quando_nao_deve_escrever_e_erro_e_tratado() {
        let a = || alvo(Iluminacao::fixa(AZUL));
        let inativo = || {
            let mut i = a();
            i.cfg.ativo = false;
            i
        };
        let casos: [fn(&mut Dispositivo, Alvo); 3] = [|d, _| d.pausar(true), |d, _| d.suspender(false), |d, i| d.definir_alvo(Arc::new(i))];
        for parar in casos {
            let (mut b, _) = teclado(a(), Some(S(2)));
            b.rodar(0, 3_000);
            parar(&mut b.d, inativo());
            b.tomar();
            assert_eq!((b.d.passo(b.t0 + S(10)), b.tomar()), (None, vec![]));
        }
        let (mut b, _) = teclado(a(), Some(S(2)));
        b.rodar(0, 3_000);
        b.defeito(Some(Defeito::Erro(ErroHw::Falha("x".into()))));
        let p = b.d.passo(b.t0 + S(10)).unwrap();
        assert_eq!((p - b.t0 - S(10), b.d.situacao()), (ESPERA_MIN, Situacao::Erro("x".into())));
        b.tomar();
        b.defeito(None);
        b.d.passo(p);
        assert_eq!(b.tomar()[..2], [Chamada::Iniciar, Chamada::Quadro(AZUL)]);
    }

    #[test]
    fn faixa_espera_a_escolha_assentar() {
        let (mut b, _) = teclado(alvo(Iluminacao::fixa(AZUL)), None);
        perto(&b.quando(0, 5_000, &fixa(AZUL)), &[400]);
        // Arrastando: 100 cores em 5 s, uma escrita no fim.
        for i in 0..100u8 {
            b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(Cor::nova(i, 0, 0)))));
            b.d.passo(b.t0 + Duration::from_millis(5_000 + 50 * u64::from(i)));
        }
        let faixas = |c: Vec<Chamada>| c.into_iter().filter(|c| matches!(c, Chamada::Faixa(..))).collect::<Vec<_>>();
        assert_eq!(faixas(b.tomar()), []);
        perto(&b.quando(9_951, 20_000, &fixa(Cor::nova(99, 0, 0))), &[10_350]);
        // Voltar a cor que ja esta la, ou mexer no que a cor fixa ignora, nao escreve.
        b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(VERDE))));
        b.d.passo(b.t0 + S(30));
        b.d.definir_alvo(Arc::new(alvo(Iluminacao { velocidade: 0.9, tamanho: 0.1, ..Iluminacao::fixa(Cor::nova(99, 0, 0)) })));
        b.rodar(30_100, 40_000);
        assert_eq!(faixas(b.tomar()), []);
        // Desligar e religar.
        b.d.definir_alvo(Arc::new(Alvo { ligado: false, ..alvo(Iluminacao::fixa(VERDE)) }));
        b.rodar(50_000, 55_000);
        assert_eq!(faixas(b.tomar()), [fixa(PRETO)]);
        b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(VERDE))));
        b.rodar(60_000, 65_000);
        assert_eq!(faixas(b.tomar()), [fixa(VERDE)]);
        // Gravar a cor inicial e retomar reenviam a faixa, sem nova espera.
        b.d.gravar_inicializacao(AZUL).unwrap();
        b.d.passo(b.t0 + S(70));
        assert_eq!(faixas(b.tomar()), [fixa(VERDE)]);
        b.d.suspender(true);
        assert_eq!(b.tomar(), [Chamada::Quadro(PRETO), fixa(PRETO)]);
        b.d.retomar();
        b.d.passo(b.t0 + S(80));
        assert_eq!(b.tomar(), [Chamada::Iniciar, Chamada::Quadro(VERDE), fixa(VERDE)]);
        b.d.encerrar(Some(AZUL));
        assert_eq!(b.tomar(), [Chamada::Quadro(AZUL), fixa(AZUL), Chamada::Soltar]);
    }

    #[test]
    fn faixa_animada_nao_acorda_as_teclas() {
        let mut a = alvo(Iluminacao::fixa(AZUL));
        a.cfg.brilho = 0.5;
        a.cfg.zonas.insert("faixa".into(), ConfigZona { iluminacao: Some(efeito(TipoEfeito::OndaArcoIris, &[VERDE])), ..Default::default() });
        let (mut b, _) = teclado(a, None);
        assert!(b.rodar(0, 60_000) <= 4);
        assert_eq!(b.tomar().iter().filter(|c| matches!(c, Chamada::Faixa(TipoEfeito::OndaArcoIris, _))).count(), 1);
    }

    #[test]
    fn erro_da_faixa_nao_derruba_as_teclas() {
        let (mut b, faixa) = teclado(alvo(efeito(TipoEfeito::OndaArcoIris, &[AZUL])), None);
        *faixa.lock().unwrap() = Some(Defeito::Erro(ErroHw::Recusado("cota".into())));
        let tentativas = b.quando(0, 5_000, &Chamada::Faixa(TipoEfeito::OndaArcoIris, Cor::nova(255, 0, 0)));
        assert_eq!(tentativas.len(), 3, "0,4 s e depois esperas de 1 e 2 s: {tentativas:?}");
        assert_eq!(b.d.situacao(), Situacao::Funcionando, "ainda pode ser passageiro");
        b.rodar(5_000, 9_000);
        assert!(matches!(b.d.situacao(), Situacao::Erro(m) if m.starts_with("Faixa superior: ")));
        assert!(b.d.saudavel());
        let c = b.tomar();
        assert!(c.iter().filter(|c| matches!(c, Chamada::Quadro(_))).count() > 100 && !c.contains(&Chamada::Iniciar));
        // Panico conta como erro da faixa; depois ela se recupera sozinha.
        *faixa.lock().unwrap() = Some(Defeito::Panico);
        b.rodar(9_000, 20_000);
        *faixa.lock().unwrap() = None;
        b.rodar(20_000, 60_000);
        assert_eq!(b.d.situacao(), Situacao::Funcionando);
        // Desconexao e do dispositivo inteiro.
        *faixa.lock().unwrap() = Some(Defeito::Erro(ErroHw::Desconectado));
        b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(VERDE))));
        b.rodar(61_000, 63_000);
        assert!(!b.d.saudavel() && b.d.tomar_perdido());
    }

    #[test]
    fn temperatura_na_faixa_muda_no_maximo_a_cada_30_s() {
        let mut a = alvo(Iluminacao::fixa(AZUL));
        a.cfg.zonas.insert("faixa".into(), ConfigZona { iluminacao: Some(efeito(TipoEfeito::Temperatura, &[PRETO, VERDE])), ..Default::default() });
        let (mut b, _) = teclado(a, None);
        b.d.definir_temperatura(Some(60.0));
        b.rodar(0, 5_000);
        assert!(b.tomar().contains(&fixa(Cor::nova(0, 128, 0))));
        b.d.definir_temperatura(Some(61.0));
        b.rodar(40_000, 45_000);
        assert_eq!(b.tomar(), [], "imperceptivel");
        b.d.definir_temperatura(Some(85.0));
        b.rodar(50_000, 55_000);
        assert_eq!(b.tomar(), [fixa(VERDE)]);
        b.d.definir_temperatura(Some(35.0));
        perto(&b.quando(56_000, 120_000, &fixa(PRETO)), &[80_400]);
    }

    #[test]
    fn placa_dorme_e_desliga_com_efeito_do_proprio_chip() {
        let mut a = alvo(efeito(TipoEfeito::OndaArcoIris, &[AZUL]));
        a.cfg.quadro_a_quadro = true;
        let mut b = Banca::nova("simulado:placa", a);
        b.d.passo(b.t0);
        assert!(!b.d.usando_firmware());
        b.tomar();
        b.d.suspender(true);
        assert_eq!(b.tomar(), [Chamada::Firmware(TipoEfeito::Fixo)]);
        assert_eq!(b.d.ultimo_firmware, vec![Iluminacao::fixa(Cor::PRETO); 4]);
        b.d.retomar();
        b.d.passo(b.t0 + Duration::from_secs(2));
        assert!(!b.d.usando_firmware(), "volta ao quadro a quadro");
        b.tomar();
        b.d.encerrar(Some(Cor::PRETO));
        assert_eq!(b.tomar(), [Chamada::Firmware(TipoEfeito::Fixo), Chamada::Soltar]);

        // Se o chip recusar, ainda apaga do jeito comum.
        let mut b = Banca::nova("simulado:placa", alvo(Iluminacao::fixa(AZUL)));
        b.d.passo(b.t0);
        b.tomar();
        b.defeito(Some(Defeito::SemFirmware));
        b.d.encerrar(Some(Cor::PRETO));
        assert_eq!(b.tomar(), [Chamada::Firmware(TipoEfeito::Fixo), Chamada::Quadro(Cor::PRETO), Chamada::Soltar]);
    }

    #[test]
    fn suspensao_apaga_e_volta() {
        let mut b = Banca::nova("simulado:gpu", alvo(efeito(TipoEfeito::OndaArcoIris, &[AZUL])));
        b.d.passo(b.t0);
        b.tomar();
        b.d.suspender(true);
        assert_eq!((b.d.passo(b.t0 + Duration::from_secs(1)), b.tomar()), (None, vec![Chamada::Quadro(Cor::PRETO)]));
        b.d.retomar();
        b.d.passo(b.t0 + Duration::from_secs(2));
        assert_eq!(b.tomar()[0], Chamada::Iniciar);
        b.d.encerrar(Some(VERDE));
        assert_eq!(b.tomar(), [Chamada::Quadro(VERDE), Chamada::Soltar]);
    }

    // ---- Modo de Jogo ----

    const LEVE: Option<AlivioJogo> = Some(AlivioJogo::Leve);
    const MAXIMO: Option<AlivioJogo> = Some(AlivioJogo::Maximo);

    fn onda() -> Iluminacao {
        efeito(TipoEfeito::OndaArcoIris, &[AZUL])
    }

    impl Banca {
        fn aliviar(&mut self, i: Iluminacao, alivio: Option<AlivioJogo>) {
            self.d.definir_alvo(Arc::new(Alvo { alivio, ..alvo(i) }));
        }
        /// Quadros enviados no intervalo.
        fn quadros(&mut self, de: u64, fim: u64) -> Vec<Cor> {
            self.rodar(de, fim);
            self.tomar().into_iter().filter_map(|c| if let Chamada::Quadro(c) = c { Some(c) } else { None }).collect()
        }
    }

    #[test]
    fn jogo_maximo_para_no_ultimo_quadro_e_dorme() {
        let mut b = Banca::nova("simulado:gpu", alvo(onda()));
        let ultimo = *b.quadros(0, 3_000).last().unwrap();
        b.aliviar(onda(), MAXIMO);
        // So a repeticao contra perda do quadro que ja estava la; depois, sono sem prazo.
        assert!(b.quadros(3_010, 600_000).iter().all(|c| *c == ultimo));
        assert_eq!((b.d.passo(b.t0 + S(700)), b.tomar()), (None, vec![]));
        assert_eq!(b.d.situacao(), Situacao::Funcionando);

        // Saiu do jogo: de volta ao relogio comum, igual a quem nunca parou.
        b.aliviar(onda(), None);
        b.d.passo(b.t0 + S(701));
        let mut outro = Banca::nova("simulado:gpu", alvo(onda()));
        outro.d.passo(outro.t0 + S(701));
        assert_eq!(b.tomar().last(), outro.tomar().last());
        assert!(b.quadros(701_034, 703_000).len() > 40);
    }

    #[test]
    fn jogo_leve_para_so_os_caros_e_limita_os_outros() {
        let contar = |id: &str, alivio| {
            let mut b = Banca::nova(id, alvo(onda()));
            b.rodar(0, 2_000);
            b.tomar();
            b.aliviar(onda(), alivio);
            b.quadros(2_010, 12_010).len()
        };
        assert!(contar("simulado:ram0", None) > 100);
        assert!(contar("simulado:ram0", LEVE) <= 1);
        let n = contar("simulado:gpu", LEVE);
        assert!((140..=152).contains(&n), "15 fps: {n}");
        assert!(contar("simulado:gpu", MAXIMO) <= 1);
        // No chip a animacao nao custa nada: ninguem mexe nela.
        for alivio in [LEVE, MAXIMO] {
            let mut b = Banca::nova("simulado:placa", alvo(onda()));
            b.rodar(0, 3_000);
            b.tomar();
            b.aliviar(onda(), alivio);
            b.rodar(3_010, 60_000);
            assert!(b.tomar().is_empty() && b.d.usando_firmware());
        }
    }

    #[test]
    fn troca_de_efeito_no_jogo_mostra_um_quadro_e_para() {
        let mut b = Banca::nova("simulado:gpu", Alvo { alivio: MAXIMO, ..alvo(onda()) });
        let iniciais = b.quadros(0, 20_000);
        assert!(iniciais.len() == 2 && iniciais[0] == iniciais[1], "primeiro quadro e a repeticao: {iniciais:?}");
        b.aliviar(efeito(TipoEfeito::OndaCores, &[VERDE, AZUL]), MAXIMO);
        let novos = b.quadros(20_010, 60_000);
        assert!(novos.len() == 2 && novos[0] == novos[1], "{novos:?}");
        // Cor fixa, apagar e acender obedecem na hora.
        b.aliviar(Iluminacao::fixa(VERDE), MAXIMO);
        assert_eq!(b.quadros(61_000, 70_000), [VERDE, VERDE]);
        b.aliviar(onda(), MAXIMO);
        b.rodar(71_000, 80_000);
        b.tomar();
        b.d.definir_alvo(Arc::new(Alvo { alivio: MAXIMO, ligado: false, ..alvo(onda()) }));
        assert_eq!(b.quadros(81_000, 90_000), [PRETO, PRETO]);
        b.aliviar(onda(), MAXIMO);
        let acesos = b.quadros(91_000, 99_000);
        assert!(acesos.len() == 2 && acesos[0] != PRETO);
        // Identificar pisca e volta exatamente para a mesma imagem; reiniciar tambem.
        b.d.identificar(b.t0 + S(100));
        let c = b.quadros(100_000, 110_000);
        assert!(c.len() > 40 && c.contains(&PRETO) && c[c.len() - 2..] == acesos[..], "{c:?}");
        b.d.suspender(true);
        b.d.retomar();
        b.tomar();
        assert_eq!(b.quadros(111_000, 120_000), acesos);
    }

    #[test]
    fn brilho_no_jogo_muda_a_mesma_imagem() {
        let mut b = Banca::nova("simulado:gpu", Alvo { alivio: MAXIMO, ..alvo(onda()) });
        let antes = b.quadros(0, 10_000)[0];
        let mut a = Alvo { alivio: MAXIMO, ..alvo(onda()) };
        a.cfg.brilho = 0.5;
        b.d.definir_alvo(Arc::new(a));
        let depois = b.quadros(11_000, 20_000)[0];
        assert!(luz::diferenca(depois, antes.escalar(0.5)) <= 1, "{antes:?} {depois:?}");
    }

    #[test]
    fn jogo_nao_para_com_as_luzes_no_escuro() {
        // Respiracao no meio do controle: ciclo de ~3,9 s, apagada no inicio de cada um.
        let i = efeito(TipoEfeito::Respiracao, &[VERDE]);
        for inicio in (0..4_000).step_by(250) {
            let mut b = Banca::nova("simulado:gpu", alvo(i.clone()));
            b.rodar(0, inicio);
            b.tomar();
            b.aliviar(i.clone(), MAXIMO);
            b.rodar(inicio + 10, 60_000);
            assert!(b.d.ultimo.zonas[0][0].g >= 100, "parou em {:?}, jogo aos {inicio} ms", b.d.ultimo.zonas[0][0]);
            assert_eq!(b.d.passo(b.t0 + S(90)), None);
            // Esperou no maximo um ciclo para parar.
            assert!(b.d.congelado.unwrap() <= inicio as f64 / 1000.0 + 4.0);
        }
    }

    #[test]
    fn teclado_segue_vivo_no_jogo() {
        let (mut b, _) = teclado(alvo(onda()), Some(S(2)));
        b.rodar(0, 3_000);
        b.tomar();
        b.aliviar(onda(), MAXIMO);
        let mut c = b.quando(3_010, 13_000, &Chamada::Manter);
        assert!(c.len() >= 4 && c.windows(2).all(|p| p[1] - p[0] <= 2_050), "{c:?}");
        // Trocar a cor da faixa durante o jogo ainda gera uma escrita so.
        b.aliviar(Iluminacao::fixa(VERDE), MAXIMO);
        c = b.quando(14_000, 20_000, &fixa(VERDE));
        perto(&c, &[14_400]);
    }

    // ---- confirmacao, montagem e teste de zona ----

    type Fazer = Box<dyn FnMut(&mut Dispositivo)>;

    /// Todo caminho que chega ao controlador, um por um, em um modelo que ninguem confirmou.
    #[test]
    fn sem_confirmacao_nada_chega_ao_dispositivo() {
        for id in ["simulado:placa", "simulado:teclado", "simulado:ram0"] {
            let mut f = Falso::novo(id).exigente();
            f.manter = Some(S(2));
            let toques = f.toques.clone();
            let mut b = Banca::com(f, alvo(Iluminacao::fixa(AZUL)));
            let zona = b.d.info().zonas[0].id.clone();
            let mut medida = alvo(onda());
            medida.cfg.zonas.insert(zona.clone(), ConfigZona { montagem: Some(Montagem { leds_por_peca: 7, ..Default::default() }), ..Default::default() });
            let mut comandos: Vec<(&str, Fazer)> = vec![
                ("nada", Box::new(|_| ())),
                ("cor", Box::new(|d| d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(VERDE)))))),
                ("animacao e tamanho", Box::new(move |d| d.definir_alvo(Arc::new(medida.clone())))),
                ("desligar", Box::new(|d| d.definir_alvo(Arc::new(Alvo { ligado: false, ..alvo(onda()) })))),
                ("temperatura", Box::new(|d| d.definir_temperatura(Some(70.0)))),
                ("identificar", Box::new(|d| d.identificar(Instant::now()))),
                ("testar", Box::new(move |d| d.testar(Some(Teste { zona: zona.clone(), leds: 9, cores: vec![VERDE; 9] })))),
                ("gravar", Box::new(|d| assert!(d.gravar_inicializacao(VERDE).is_err()))),
                ("reiniciar", Box::new(|d| d.reiniciar())),
                ("estatisticas", Box::new(|d| assert_eq!(d.estatisticas(true).len(), 5))),
                ("pausar", Box::new(|d| d.pausar(true))),
                ("despausar", Box::new(|d| d.pausar(false))),
                ("suspender", Box::new(|d| d.suspender(true))),
                ("retomar", Box::new(|d| d.retomar())),
                ("trava", Box::new(|d| assert!(matches!(d.chamar(|c| c.iniciar()), Err(ErroHw::Recusado(_)))))),
                ("encerrar", Box::new(|d| d.encerrar(Some(VERDE)))),
            ];
            for (n, (nome, fazer)) in comandos.iter_mut().enumerate() {
                fazer(&mut b.d);
                for s in 0..4 {
                    assert_eq!(b.d.passo(b.t0 + S(n as u64 * 10 + s)), None, "{nome}: a thread dorme");
                }
                assert_eq!((toques.load(Ordering::SeqCst), b.d.situacao()), (0, Situacao::AguardandoConfirmacao), "{id}: {nome}");
            }
            assert_eq!(b.tomar(), [Chamada::Soltar]);
        }
    }

    #[test]
    fn confirmar_libera_e_retirar_a_confirmacao_trava_de_novo() {
        let f = Falso::novo("simulado:gpu").exigente();
        let toques = f.toques.clone();
        let mut b = Banca::com(f, alvo(Iluminacao::fixa(AZUL)));
        b.rodar(0, 5_000);
        let mut a = alvo(Iluminacao::fixa(AZUL));
        a.cfg.confirmado = true;
        b.d.definir_alvo(Arc::new(a));
        b.rodar(6_000, 9_000);
        assert_eq!((b.tomar(), b.d.situacao()), (vec![Chamada::Iniciar, Chamada::Quadro(AZUL), Chamada::Quadro(AZUL)], Situacao::Funcionando));
        b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(VERDE))));
        let antes = toques.load(Ordering::SeqCst);
        b.rodar(10_000, 20_000);
        b.d.encerrar(Some(VERDE));
        assert_eq!((toques.load(Ordering::SeqCst), b.tomar()), (antes, vec![Chamada::Soltar]));
    }

    #[test]
    fn montagem_define_o_tamanho_e_so_a_forma_nao_reinicia() {
        let com = |m: Montagem, vazia| {
            let mut a = alvo(onda());
            (a.cfg.quadro_a_quadro, a.cfg.sincronizado, a.cfg.iluminacao) = (true, false, onda());
            a.cfg.zonas.insert("jrainbow1".into(), ConfigZona { leds: Some(5), montagem: Some(m), vazia, ..Default::default() });
            Arc::new(a)
        };
        let anel = Montagem { forma: Forma::Anel, leds_por_peca: 16, quantidade: 3, ..Default::default() };
        let mut b = Banca::com(Falso::novo("simulado:placa"), (*com(anel.clone(), false)).clone());
        b.d.passo(b.t0);
        assert_eq!(b.tomar()[..2], [Chamada::Redimensionar("jrainbow1".into(), 48), Chamada::Iniciar]);
        for m in [Montagem { giro: 0.25, ..anel.clone() }, Montagem { invertida: true, ..anel.clone() }, Montagem { forma: Forma::Linha, ..anel.clone() }, Montagem { leds_por_peca: 24, quantidade: 2, ..anel.clone() }] {
            let pontos = b.d.pontos.clone();
            b.d.definir_alvo(com(m, false));
            b.rodar(1_000, 1_500);
            assert!(b.d.pontos != pontos && b.tomar().iter().all(|c| matches!(c, Chamada::Quadro(_))));
        }
        b.d.definir_alvo(com(Montagem { quantidade: 2, ..anel.clone() }, false));
        b.d.passo(b.t0 + S(3));
        assert_eq!(b.tomar()[..2], [Chamada::Redimensionar("jrainbow1".into(), 32), Chamada::Iniciar]);
        b.d.definir_alvo(com(anel, true));
        b.d.passo(b.t0 + S(4));
        assert_eq!(b.tomar()[..3], [Chamada::Redimensionar("jrainbow1".into(), 1), Chamada::Iniciar, Chamada::Quadro(PRETO)]);
    }

    #[test]
    fn teste_de_zona_vai_led_a_led_e_volta_como_estava() {
        // Placa animando no chip: o pior caso para um teste LED a LED.
        let f = Falso::novo("simulado:placa");
        let visto = f.visto.clone();
        let mut b = Banca::com(f, alvo(onda()));
        b.rodar(0, 3_000);
        b.d.tomar_info_mudou();
        b.tomar();
        let teste = |leds, cores: &[Cor]| Some(Teste { zona: "jrainbow2".into(), leds, cores: cores.to_vec() });
        b.d.testar(teste(5, &[VERDE, AZUL, VERDE]));
        assert!(b.rodar(10_000, 60_000) <= 3);
        assert_eq!(b.tomar(), [Chamada::Redimensionar("jrainbow2".into(), 5), Chamada::Iniciar, Chamada::Quadro(PRETO), Chamada::Quadro(PRETO)]);
        let q = visto.lock().unwrap().clone();
        assert_eq!(q.zonas[1], [VERDE, AZUL, VERDE, PRETO, PRETO]);
        assert!([0, 2, 3].iter().all(|&z| q.zonas[z].iter().all(|c| *c == PRETO)));
        // Passo seguinte com o mesmo tamanho: so as cores mudam. Mexer na configuracao nao atrapalha.
        b.d.testar(teste(5, &[AZUL]));
        b.d.definir_alvo(Arc::new(alvo(Iluminacao::fixa(VERDE))));
        b.rodar(61_000, 70_000);
        assert_eq!(b.tomar(), [Chamada::Quadro(PRETO), Chamada::Quadro(PRETO)]);
        assert_eq!(visto.lock().unwrap().zonas[1][..2], [AZUL, PRETO]);
        assert!(!b.d.tomar_info_mudou(), "o tamanho passageiro nao aparece na interface");
        b.d.definir_alvo(Arc::new(alvo(onda())));
        b.d.testar(None);
        b.rodar(71_000, 80_000);
        assert_eq!(b.tomar(), [Chamada::Redimensionar("jrainbow2".into(), 60), Chamada::Iniciar, Chamada::Firmware(TipoEfeito::OndaArcoIris), Chamada::Firmware(TipoEfeito::OndaArcoIris)]);
        assert_eq!(b.d.info().zonas[1].leds.len(), 60);
        // Conflito ou suspensao encerram o teste; o teclado em teste continua vivo.
        for parar in [|d: &mut Dispositivo| d.pausar(true), |d: &mut Dispositivo| d.suspender(false)] {
            b.d.testar(teste(5, &[AZUL]));
            parar(&mut b.d);
            assert!(b.d.teste.is_none());
        }
        let (mut b, _) = teclado(alvo(onda()), Some(S(2)));
        b.d.testar(Some(Teste { zona: "teclas".into(), leds: 68, cores: vec![VERDE] }));
        let m = b.quando(0, 9_000, &Chamada::Manter);
        assert_eq!(m.len(), 4, "{m:?}");
        assert_eq!(b.tomar(), [], "a faixa nao gasta escrita no teste");
    }

    #[test]
    fn cadastrado_insiste_com_o_mesmo_controlador() {
        let f = Falso::novo("simulado:gpu");
        let (diario, defeito) = (f.diario.clone(), f.defeito.clone());
        let mut b = Banca::com(f, alvo(Iluminacao::fixa(AZUL)));
        b.d = std::mem::replace(&mut b.d, Dispositivo::novo(Box::new(Falso::novo("simulado:ram0")), Arc::new(alvo(onda())), b.t0)).que_reconecta_sozinho();
        (b.diario, b.defeito) = (diario, defeito);
        b.defeito(Some(Defeito::Erro(ErroHw::Desconectado)));
        let (mut agora, mut esperas) = (b.t0, vec![]);
        for _ in 0..8 {
            let p = b.d.passo(agora).unwrap();
            esperas.push((p - agora).as_millis());
            agora = p;
        }
        assert_eq!(esperas, [500, 1000, 2000, 4000, 8000, 16000, 30000, 30000]);
        assert!(!b.d.tomar_perdido() && !b.tomar().contains(&Chamada::Soltar));
        // Sem conexao, dormir ou sair nao espera por ela.
        b.tomar();
        b.d.suspender(true);
        b.d.retomar();
        assert_eq!(b.tomar(), []);
        b.defeito(None);
        b.d.passo(agora);
        assert_eq!((b.tomar(), b.d.situacao()), (vec![Chamada::Iniciar, Chamada::Quadro(AZUL)], Situacao::Funcionando));
        b.d.suspender(true);
        assert_eq!(b.tomar(), [Chamada::Quadro(PRETO)]);
        b.d.reiniciar();
        b.d.encerrar(Some(VERDE));
        assert_eq!(b.tomar(), [Chamada::Soltar]);
    }

    #[test]
    fn firmware_descoberto_ao_iniciar_chega_a_interface() {
        struct Tardio(InfoDispositivo);
        impl Controlador for Tardio {
            fn info(&self) -> &InfoDispositivo {
                &self.0
            }
            fn iniciar(&mut self) -> Resultado<()> {
                self.0.firmware = Some("WLED 0.15".into());
                Ok(())
            }
            fn aplicar(&mut self, _: &Quadro) -> Resultado<bool> {
                Ok(true)
            }
        }
        let info = simulado::criar()[1].info().clone();
        let mut d = Dispositivo::novo(Box::new(Tardio(info)), Arc::new(alvo(Iluminacao::fixa(AZUL))), Instant::now());
        d.tomar_info_mudou();
        d.passo(Instant::now());
        assert!(d.tomar_info_mudou() && d.info().firmware.as_deref() == Some("WLED 0.15"));
    }
}
