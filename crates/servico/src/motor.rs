//! Centro do servico: configuracao, lista de dispositivos, busca de hardware, conflitos, energia e pedidos.
//!
//! Ordem dos cadeados: `comandos` > `canais` > `config` > `jogo` e `tela`. Os demais sao folhas.
use crate::armazem::{Armazem, Debounce};
use crate::atualizador::Atualizador;
use crate::baterias::{Baterias, Ritmo};
use crate::canal::{Canal, Comando};
use crate::consulta::Consulta;
use crate::dispositivo::Teste;
use crate::fonte::{id_manual, info_do_cadastro, Fonte, Hardware, Indisponivel};
use crate::jogo::Jogo;
use crate::luz::{self, Alvo};
use crate::memoria::Memoria;
use crate::metricas::{Coletora, RitmoTemperatura};
use crate::pedidos::{self, DESCONHECIDO};
use crate::registro::anotar;
use crate::tela::{Escuro, Tela};
use crate::win::trancar;
use matiz_hardware::{Controlador, Descoberta, ErroHw};
use matiz_nucleo::atualizacao::Atualizacao;
use matiz_nucleo::{AlivioJogo, Config, ConfigDispositivo, Cor, DispositivoManual, Encontrado, Estado, InfoDispositivo, Ligacao, ModoJogo, Pedido, Resposta, Situacao, VALIDADE_TESTE, VERSAO};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

const fn seg(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// No boot, o USB e o driver da GPU podem demorar: 7 buscas em 60 s.
const PARTIDA: &[Duration] = &[seg(1), seg(2), seg(4), seg(8), seg(15), seg(30)];
/// Depois de uma mudanca, o dispositivo pode aparecer antes de responder.
const APOS_MUDANCA: &[Duration] = &[seg(2), seg(5), seg(10)];
const FOLGA_GRAVACAO: Duration = seg(10);
const PRAZO_GRAVACAO: Duration = seg(5);

#[derive(Clone, Copy)]
pub struct Tempos {
    /// Intervalo entre checagens de programas concorrentes e da lista USB.
    pub verificacao: Duration,
    /// O mesmo, com o Modo de Jogo valendo e a interface fechada.
    pub verificacao_em_jogo: Duration,
    /// Intervalo entre perguntas ao monitor.
    pub monitor: Duration,
    pub debounce: Duration,
    pub debounce_max: Duration,
    /// Novo `iniciar` depois da volta da suspensao, quando o USB ja assentou.
    pub segunda_retomada: Duration,
    /// Entre o dispositivo aparecer na lista USB e aceitar conversa.
    pub assentar: Duration,
    /// Novas buscas do que nao avisa quando volta (GPU, SMBus, OpenRGB).
    pub insistir: Duration,
    pub suspender: Duration,
    pub encerrar: Duration,
    pub bateria: Ritmo,
    /// Teste de zona sem ninguem perguntando o estado: a interface fechou no meio.
    pub teste_abandonado: Duration,
    pub teste_validade: Duration,
    pub consulta: Duration,
}

impl Default for Tempos {
    fn default() -> Self {
        Self {
            verificacao: seg(3),
            verificacao_em_jogo: seg(10),
            monitor: seg(3),
            debounce: Duration::from_millis(700),
            debounce_max: seg(5),
            segunda_retomada: seg(3),
            assentar: Duration::from_millis(600),
            insistir: seg(60),
            suspender: Duration::from_millis(1400),
            encerrar: Duration::from_millis(1900),
            bateria: Ritmo::default(),
            teste_abandonado: seg(10),
            teste_validade: VALIDADE_TESTE,
            consulta: seg(3),
        }
    }
}

/// A interface pergunta o estado cerca de uma vez por segundo enquanto esta aberta.
const INTERFACE_ABERTA: Duration = seg(5);

/// Liga ou desliga o inicio junto com o Windows; so existe quando rodando como servico.
pub type InicioAutomatico = Box<dyn Fn(bool) -> Result<(), String> + Send + Sync>;

#[derive(Default)]
struct Plano {
    proxima: Option<Instant>,
    /// Esperas das proximas tentativas, enquanto faltar algo.
    restantes: &'static [Duration],
    /// Insistir tambem por dispositivos ja conhecidos que nao apareceram ou por uma busca vazia.
    exigente: bool,
    /// Conferir os dispositivos que a busca nao encontrou.
    verificar: bool,
    /// Pedido do usuario: reiniciar tambem os que estao bem.
    reiniciar: bool,
    em_curso: bool,
    iniciada: Option<Instant>,
}

/// Uma busca nativa travada nao segura a ponte para sempre.
const ESPERAR_NATIVAS: Duration = seg(10);

impl Agenda {
    /// A ponte OpenRGB precisa saber o que as fontes nativas ja controlam, entao espera por elas.
    fn ponte_espera(&self, agora: Instant) -> bool {
        self.planos.iter().any(|(f, p)| *f != Fonte::OpenRgb && p.em_curso && p.iniciada.is_some_and(|i| agora.saturating_duration_since(i) < ESPERAR_NATIVAS))
    }
}

#[derive(Default)]
struct Agenda {
    planos: BTreeMap<Fonte, Plano>,
    debounce: Debounce,
    segunda_retomada: Option<Instant>,
    verificar_ja: bool,
    /// O Modo de Jogo mudou: os prazos calculados antes disso nao valem.
    reavaliar: bool,
    encerrar: bool,
}

pub struct Motor {
    hw: Arc<dyn Hardware>,
    simulado: bool,
    tempos: Tempos,
    inicio: Instant,
    inicio_automatico: Option<InicioAutomatico>,

    comandos: Mutex<()>,
    canais: Mutex<Vec<Arc<Canal>>>,
    config: Mutex<Config>,

    armazem: Mutex<Armazem>,
    agenda: Mutex<Agenda>,
    acordar: Condvar,
    metricas: Arc<Coletora>,
    baterias: Arc<Baterias>,
    /// Ausente ate a sessao ligar: nos testes do motor, nunca.
    atualizador: OnceLock<Arc<Atualizador>>,
    avisos: Mutex<BTreeMap<Fonte, Vec<String>>>,
    aviso_config: Mutex<Option<String>>,
    conflitos: Mutex<Vec<String>>,
    jogo: Mutex<Jogo>,
    /// O que os dispositivos receberam por ultimo.
    alivio: Mutex<Option<AlivioJogo>>,
    tela: Mutex<Tela>,
    /// O que os dispositivos receberam por ultimo.
    escuro: Mutex<Escuro>,
    interface_em: Mutex<Option<Instant>>,
    /// Dispositivo em teste e quando o ultimo padrao foi pedido.
    teste: Mutex<Option<(String, Instant)>>,
    /// Cadastro com que cada dispositivo manual foi aberto.
    manuais: Mutex<HashMap<String, DispositivoManual>>,
    inventario: Arc<Consulta<Vec<Encontrado>>>,
    portas: Arc<Consulta<Vec<String>>>,
    gravacoes: Mutex<HashMap<String, Instant>>,
    // Escritos so com `canais` trancado, para um dispositivo novo nunca nascer com o valor velho.
    pausado: AtomicBool,
    suspenso: AtomicBool,
    encerrando: AtomicBool,
}

const SEM_ATUALIZADOR: &str = "As atualizações não estão disponíveis agora. Reinicie o PC e tente de novo.";
const MANUAL: &str = "manual:";

/// Panico em codigo de deteccao nao pode derrubar a thread que cuida de todo o resto.
fn seguro<T>(rotulo: &str, f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|_| anotar(format!("{rotulo}: falha interna"))).ok()
}

fn alvo_de(c: &Config, id: &str, alivio: Option<AlivioJogo>, escuro: Escuro) -> Alvo {
    Alvo { alivio, ligado: c.ligado && escuro == Escuro::Nao, manter_faixas: c.ligado && escuro == Escuro::Luzes, global: c.global.clone(), cfg: c.dispositivos.get(id).cloned().unwrap_or_default(), fps: c.preferencias.fps }
}

impl Motor {
    pub fn iniciar(hw: Arc<dyn Hardware>, simulado: bool, tempos: Tempos, mut armazem: Armazem, inicio_automatico: Option<InicioAutomatico>) -> io::Result<Arc<Self>> {
        let (config, aviso) = armazem.carregar();
        let pasta = armazem.pasta().to_path_buf();
        let motor = Arc::new(Self {
            hw: hw.clone(),
            simulado,
            tempos,
            inicio: Instant::now(),
            inicio_automatico,
            comandos: Mutex::default(),
            canais: Mutex::default(),
            config: Mutex::new(config),
            armazem: Mutex::new(armazem),
            agenda: Mutex::default(),
            acordar: Condvar::new(),
            metricas: Arc::default(),
            baterias: Baterias::nova(tempos.bateria, Memoria::abrir(&pasta.join("baterias.json"))),
            atualizador: OnceLock::new(),
            avisos: Mutex::default(),
            aviso_config: Mutex::new(aviso),
            conflitos: Mutex::default(),
            jogo: Mutex::default(),
            alivio: Mutex::default(),
            tela: Mutex::default(),
            escuro: Mutex::default(),
            interface_em: Mutex::default(),
            teste: Mutex::default(),
            manuais: Mutex::default(),
            inventario: Arc::default(),
            portas: Arc::default(),
            gravacoes: Mutex::default(),
            pausado: AtomicBool::new(false),
            suspenso: AtomicBool::new(false),
            encerrando: AtomicBool::new(false),
        });
        let m = Arc::downgrade(&motor);
        // Lidas antes de qualquer busca: o que for ligado durante elas aparece como mudanca.
        let assinatura = seguro("lista USB", || hw.assinatura_usb()).unwrap_or_default();
        let das_baterias = seguro("lista de perifericos", || hw.assinatura_baterias()).unwrap_or_default();
        motor.baterias.ativar(motor.config().preferencias.mostrar_baterias);
        motor.baterias.iniciar(hw.clone())?;
        motor.metricas.iniciar(hw, move |t| {
            if let Some(m) = m.upgrade() {
                trancar(&m.canais).iter().for_each(|c| c.definir_temperatura(t));
            }
        })?;
        let m = Arc::downgrade(&motor);
        std::thread::Builder::new().name("monitor".into()).stack_size(256 * 1024).spawn(move || vigiar_monitor(&m, tempos.monitor))?;
        let m = motor.clone();
        std::thread::Builder::new().name("supervisor".into()).stack_size(512 * 1024).spawn(move || m.supervisionar(assinatura, das_baterias))?;
        Ok(motor)
    }

    pub fn config(&self) -> Config {
        trancar(&self.config).clone()
    }

    pub fn usar_atualizador(&self, a: Arc<Atualizador>) {
        let _ = self.atualizador.set(a);
    }

    fn atualizacao(&self) -> Atualizacao {
        self.atualizador.get().map(|a| a.estado()).unwrap_or_default()
    }

    /// Ha um jogo aberto agora, segundo a bandeja. Nao depende do Modo de Jogo: quem o desligou tambem nao quer o
    /// Matiz reiniciando no meio da partida.
    pub fn em_jogo(&self) -> bool {
        trancar(&self.jogo).fim().is_some_and(|f| Instant::now() < f)
    }

    // ---- supervisor ----

    fn supervisionar(self: Arc<Self>, mut assinatura: u64, mut das_baterias: u64) {
        // Antes de qualquer busca: nenhum dispositivo nasce escrevendo por cima de outro programa.
        self.verificar_conflitos();
        {
            let _ordem = trancar(&self.comandos);
            self.sincronizar_manuais();
        }
        for f in self.fontes_ativas() {
            self.planejar(f, Duration::ZERO, PARTIDA, |p| p.exigente = true);
        }
        let mut verificado_em = Instant::now();
        let mut portas = None;
        loop {
            // Aviso da bandeja vencido: volta ao normal sozinho.
            self.atualizar_jogo();
            self.atualizar_tela();
            if self.fim_do_teste().is_some_and(|f| Instant::now() >= f) {
                self.encerrar_teste();
            }
            let agora = Instant::now();
            let verificar_em = verificado_em + self.intervalo_de_verificacao();
            let (mut gravar, mut retomar, mut verificar, mut buscas) = (false, false, false, Vec::new());
            {
                let mut a = trancar(&self.agenda);
                if a.encerrar {
                    return;
                }
                if a.debounce.prazo(self.tempos.debounce, self.tempos.debounce_max).is_some_and(|p| agora >= p) {
                    a.debounce.limpar();
                    gravar = true;
                }
                if !self.suspenso.load(Ordering::Relaxed) {
                    retomar = a.segunda_retomada.take_if(|s| agora >= *s).is_some();
                    verificar = std::mem::take(&mut a.verificar_ja) || agora >= verificar_em;
                    // A ponte por ultimo: as nativas iniciadas neste mesmo turno ja contam.
                    for f in [Fonte::Usb, Fonte::Barramento, Fonte::Simulado, Fonte::OpenRgb] {
                        let espera = f == Fonte::OpenRgb && a.ponte_espera(agora);
                        let Some(p) = a.planos.get_mut(&f).filter(|p| !p.em_curso && !espera) else { continue };
                        if p.proxima.take_if(|t| agora >= *t).is_some() {
                            p.em_curso = true;
                            p.iniciada = Some(agora);
                            buscas.push((f, std::mem::take(&mut p.verificar), std::mem::take(&mut p.reiniciar)));
                        }
                    }
                }
            }
            if gravar {
                self.gravar_config();
            }
            if retomar {
                self.para_todos(|c| c.enviar(Comando::Reiniciar));
            }
            for (f, verificar, reiniciar) in buscas {
                self.clone().buscar(f, verificar, reiniciar);
            }
            if verificar {
                self.verificar_conflitos();
                let monitores = seguro("monitores", || self.hw.monitores()).flatten();
                trancar(&self.tela).contar(monitores, Instant::now());
                self.atualizar_tela();
                let nova = seguro("lista de perifericos", || self.hw.assinatura_baterias()).unwrap_or(das_baterias);
                if nova != das_baterias {
                    das_baterias = nova;
                    self.baterias.redescobrir(self.tempos.assentar);
                }
                let nova = seguro("lista USB", || self.hw.assinatura_usb()).unwrap_or(assinatura);
                if nova != assinatura {
                    assinatura = nova;
                    self.inventario.invalidar();
                    self.portas.invalidar();
                    self.planejar(Fonte::Usb, self.tempos.assentar, APOS_MUDANCA, |p| (p.verificar, p.exigente) = (true, true));
                }
                self.conferir_portas(&mut portas);
                verificado_em = Instant::now();
            }
            let verificar_em = verificado_em + self.intervalo_de_verificacao();
            let automatico = trancar(&self.config).preferencias.modo_jogo == ModoJogo::Automatico;
            let em_jogo = trancar(&self.alivio).is_some();
            let fim_do_jogo = trancar(&self.jogo).fim().filter(|_| automatico && em_jogo);
            let fim_do_teste = self.fim_do_teste();

            let mut a = trancar(&self.agenda);
            let suspenso = self.suspenso.load(Ordering::Relaxed);
            if std::mem::take(&mut a.reavaliar) || a.encerrar || (a.verificar_ja && !suspenso) {
                continue;
            }
            let espera = a.ponte_espera(Instant::now());
            let buscas = a.planos.iter().filter(|(f, p)| !p.em_curso && !(espera && **f == Fonte::OpenRgb)).filter_map(|(_, p)| p.proxima);
            let proximo = buscas.chain(a.segunda_retomada).chain([verificar_em]).min().filter(|_| !suspenso);
            let proximo = proximo.into_iter().chain(fim_do_jogo).chain(fim_do_teste).chain(a.debounce.prazo(self.tempos.debounce, self.tempos.debounce_max)).min();
            match proximo {
                Some(p) => drop(self.acordar.wait_timeout(a, p.saturating_duration_since(Instant::now())).unwrap_or_else(PoisonError::into_inner)),
                None => drop(self.acordar.wait(a).unwrap_or_else(PoisonError::into_inner)),
            }
        }
    }

    fn agendar(&self, f: impl FnOnce(&mut Agenda)) {
        f(&mut trancar(&self.agenda));
        self.acordar.notify_all();
    }

    fn planejar(&self, fonte: Fonte, atraso: Duration, restantes: &'static [Duration], marcar: impl FnOnce(&mut Plano)) {
        if !self.fontes_ativas().contains(&fonte) {
            return;
        }
        self.agendar(|a| {
            let p = a.planos.entry(fonte).or_default();
            let quando = Instant::now() + atraso;
            p.proxima = Some(p.proxima.map_or(quando, |x| x.min(quando)));
            if restantes.len() > p.restantes.len() {
                p.restantes = restantes;
            }
            marcar(p);
        });
    }

    fn fontes_ativas(&self) -> Vec<Fonte> {
        let ponte = trancar(&self.config).preferencias.ponte_openrgb;
        self.hw.fontes().into_iter().filter(|f| *f != Fonte::OpenRgb || ponte).collect()
    }

    // ---- busca de hardware ----

    /// Cada busca tem a propria thread: uma que trave nao impede as outras nem o supervisor.
    fn buscar(self: Arc<Self>, fonte: Fonte, verificar: bool, reiniciar: bool) {
        let m = self.clone();
        let r = std::thread::Builder::new().name("busca".into()).spawn(move || {
            let existentes = m.nativos();
            let antes = existentes.len();
            let d = seguro("busca de dispositivos", || m.hw.descobrir(fonte, existentes)).unwrap_or_else(|| Descoberta { controladores: Vec::new(), avisos: vec!["Falha interna ao procurar dispositivos.".into()] });
            if fonte == Fonte::OpenRgb && m.nativos().len() != antes {
                // Surgiu um dispositivo nativo durante a busca: o resultado pode conter o mesmo hardware.
                seguro("fechamento da ponte", move || drop(d));
                m.planejar(fonte, Duration::ZERO, APOS_MUDANCA, |_| ());
                return m.concluir_busca(fonte, true);
            }
            let incompleta = seguro("registro de dispositivos", || m.integrar(fonte, d, verificar, reiniciar)).unwrap_or(true);
            m.concluir_busca(fonte, incompleta);
        });
        if r.is_err() {
            self.concluir_busca(fonte, true);
        }
    }

    fn nativos(&self) -> Vec<InfoDispositivo> {
        trancar(&self.canais).iter().filter(|c| c.fonte != Fonte::OpenRgb).map(|c| c.info()).collect()
    }

    fn concluir_busca(&self, fonte: Fonte, incompleta: bool) {
        let insistir = fonte != Fonte::Usb && fonte != Fonte::Simulado;
        self.agendar(|a| {
            let p = a.planos.entry(fonte).or_default();
            p.em_curso = false;
            if !incompleta {
                p.restantes = &[];
            } else if let Some((espera, resto)) = p.restantes.split_first() {
                p.restantes = resto;
                p.proxima.get_or_insert(Instant::now() + *espera);
            } else if insistir && (fonte == Fonte::OpenRgb || !p.exigente) {
                p.proxima.get_or_insert(Instant::now() + self.tempos.insistir);
            }
            p.exigente &= !p.restantes.is_empty();
        });
    }

    /// Entrega os controladores encontrados as threads. Devolve `true` se ainda falta alguma coisa.
    fn integrar(self: &Arc<Self>, fonte: Fonte, d: Descoberta, verificar: bool, reiniciar: bool) -> bool {
        let exigente = trancar(&self.agenda).planos.get(&fonte).is_some_and(|p| p.exigente);
        let vazia = d.controladores.is_empty() || !d.avisos.is_empty();
        if trancar(&self.avisos).insert(fonte, d.avisos.clone()).unwrap_or_default() != d.avisos {
            d.avisos.iter().for_each(|a| anotar(a.as_str()));
        }

        let mut vistos = HashSet::new();
        let mut sobras: Vec<Box<dyn Controlador>> = Vec::new();
        for ctl in d.controladores {
            let Some(info) = seguro("identificação de dispositivo", || ctl.info().clone()) else { continue };
            if !vistos.insert(info.id.clone()) {
                sobras.push(ctl);
                continue;
            }
            let _ordem = trancar(&self.comandos);
            let mut canais = trancar(&self.canais);
            if self.encerrando.load(Ordering::Relaxed) || !self.fontes_ativas().contains(&fonte) {
                return false;
            }
            if let Some(c) = canais.iter().find(|c| c.id == info.id) {
                if !c.saudavel() {
                    anotar(format!("{}: reconectado", info.id));
                    c.enviar(Comando::Trocar(ctl));
                    continue;
                }
                if reiniciar {
                    c.enviar(Comando::Reiniciar);
                }
                sobras.push(ctl);
                continue;
            }
            self.abrir_canal(&mut canais, fonte, ctl, info);
        }
        // Fechar pode demorar; so depois de soltar os cadeados.
        seguro("fechamento de repetidos", move || drop(sobras));
        self.distribuir();

        let mut canais = trancar(&self.canais);
        if verificar || reiniciar {
            // Quem espera confirmacao nao pode ser testado com uma chamada: se a busca nao o viu, ele foi retirado.
            canais.retain(|c| {
                let sai = c.fonte == fonte && !vistos.contains(&c.id) && c.aguardando();
                if sai {
                    c.encerrar(None, channel().0);
                }
                !sai
            });
        }
        let ausentes: Vec<_> = canais.iter().filter(|c| c.fonte == fonte && !vistos.contains(&c.id)).collect();
        if verificar || reiniciar {
            // Quem sumiu da busca prova que esta vivo reenviando; se nao estiver, cai no tratamento de erro comum.
            ausentes.iter().for_each(|c| c.enviar(Comando::Reiniciar));
        }
        let perdidos = ausentes.iter().any(|c| !c.saudavel());
        let faltam_conhecidos = trancar(&self.config).dispositivos.keys().any(|id| !id.starts_with(MANUAL) && !canais.iter().any(|c| c.id == *id));
        match fonte {
            Fonte::Simulado | Fonte::Manual => false,
            Fonte::OpenRgb => vazia || perdidos,
            _ => perdidos || (exigente && (vazia || faltam_conhecidos)),
        }
    }

    /// Cria a thread dona do controlador, com a configuracao ja conhecida ou a inicial. Exige `comandos` trancado.
    fn abrir_canal(self: &Arc<Self>, canais: &mut Vec<Arc<Canal>>, fonte: Fonte, ctl: Box<dyn Controlador>, info: InfoDispositivo) {
        let alvo = {
            let mut config = trancar(&self.config);
            if !config.dispositivos.contains_key(&info.id) {
                let iguais = canais.iter().filter(|c| c.info().tipo == info.tipo).count();
                // Em sincronia com o resto, como o usuario espera. Se os fans piscarem, ele desliga e o chip assume.
                let quadro_a_quadro = info.capacidades.evita_quadro_a_quadro;
                let novo = ConfigDispositivo { posicao: luz::posicao_padrao(info.tipo, iguais), quadro_a_quadro, ..Default::default() };
                config.dispositivos.insert(info.id.clone(), novo);
                self.agendar(|a| a.debounce.marcar(Instant::now()));
            }
            alvo_de(&config, &info.id, self.alivio_agora(&config), self.escuro_agora(&config))
        };
        let eu = Arc::downgrade(self);
        let ao_perder = move |f| {
            if let Some(m) = eu.upgrade() {
                m.planejar(f, m.tempos.assentar, APOS_MUDANCA, |_| ());
            }
        };
        match Canal::abrir(fonte, ctl, Arc::new(alvo), self.pausado.load(Ordering::Relaxed), self.metricas.temperatura(), self.inicio, ao_perder) {
            Ok(c) => {
                anotar(format!("{}: {} ({} LEDs)", info.id, info.nome, info.total_leds()));
                if self.suspenso.load(Ordering::Relaxed) {
                    c.enviar(Comando::Suspender { apagar: false, pronto: channel().0 });
                }
                canais.push(c);
                self.inventario.invalidar();
                if !matches!(fonte, Fonte::OpenRgb | Fonte::Manual) && canais.iter().any(|c| c.fonte == Fonte::OpenRgb) {
                    // A ponte pode estar com este mesmo hardware: larga tudo e procura de novo, ja sabendo dele.
                    fechar_ponte(canais);
                    self.planejar(Fonte::OpenRgb, Duration::ZERO, APOS_MUDANCA, |_| ());
                }
            }
            Err(e) => anotar(format!("{}: sem recursos para controlar ({e})", info.id)),
        }
    }

    /// Abre, fecha e recria os dispositivos cadastrados conforme a configuracao. Exige `comandos` trancado.
    fn sincronizar_manuais(self: &Arc<Self>) {
        let cadastros = trancar(&self.config).manuais.clone();
        let mut canais = trancar(&self.canais);
        if self.encerrando.load(Ordering::Relaxed) {
            return;
        }
        let mut abertos = trancar(&self.manuais);
        canais.retain(|c| {
            let fica = c.fonte != Fonte::Manual || cadastros.iter().any(|m| id_manual(&m.chave) == c.id && abertos.get(&c.id) == Some(m));
            if !fica {
                abertos.remove(&c.id);
                c.encerrar(None, channel().0);
            }
            fica
        });
        for m in cadastros {
            let id = id_manual(&m.chave);
            if canais.iter().any(|c| c.id == id) {
                continue;
            }
            // Um cadastro que nao vira controlador aparece na lista com o motivo.
            let r = seguro("dispositivo cadastrado", || self.hw.criar_manual(&m)).unwrap_or(Err(ErroHw::Falha("falha interna".into())));
            let ctl = r.unwrap_or_else(|e| Box::new(Indisponivel(info_do_cadastro(&m), e)));
            let Some(info) = seguro("identificação de dispositivo", || ctl.info().clone()).filter(|i| i.id == id) else {
                anotar(format!("{id}: o controlador não reconheceu o cadastro"));
                continue;
            };
            self.abrir_canal(&mut canais, Fonte::Manual, ctl, info);
            abertos.insert(id, m);
        }
    }

    /// A lista USB nao mostra portas seriais. Quando a de um cadastro volta, ele tenta de novo ja, em vez de esperar o
    /// fim da espera crescente.
    fn conferir_portas(&self, vistas: &mut Option<Vec<String>>) {
        let usadas: Vec<(String, String)> = trancar(&self.config)
            .manuais
            .iter()
            .filter_map(|m| match &m.ligacao {
                Ligacao::Serial { porta, .. } => Some((id_manual(&m.chave), porta.clone())),
                Ligacao::Wled { .. } => None,
            })
            .collect();
        if usadas.is_empty() {
            *vistas = None;
            return;
        }
        let Some(agora) = seguro("portas seriais", || self.hw.portas_seriais()) else { return };
        let Some(antes) = vistas.replace(agora.clone()).filter(|a| *a != agora) else { return };
        self.portas.invalidar();
        for (id, porta) in usadas {
            if agora.contains(&porta) && !antes.contains(&porta) {
                if let Some(c) = self.canal(&id).filter(|c| !c.saudavel()) {
                    anotar(format!("{id}: a porta {porta} voltou"));
                    c.enviar(Comando::Reiniciar);
                }
            }
        }
    }

    // ---- teste de zona ----

    fn fim_do_teste(&self) -> Option<Instant> {
        let (_, pedido_em) = (*trancar(&self.teste)).clone()?;
        let visto_em = trancar(&self.interface_em).map_or(pedido_em, |i| i.max(pedido_em));
        Some((pedido_em + self.tempos.teste_validade).min(visto_em + self.tempos.teste_abandonado))
    }

    fn encerrar_teste(&self) {
        let antes = trancar(&self.teste).take();
        if let Some(c) = antes.and_then(|(id, _)| self.canal(&id)) {
            c.enviar(Comando::Testar(None));
        }
    }

    fn testar_zona(&self, id: &str, zona: &str, leds: u16, mut cores: Vec<Cor>) -> Result<(), String> {
        let c = self.disponivel(id)?;
        let info = c.info();
        let z = info.zonas.iter().find(|z| z.id == zona).ok_or("Saída não encontrada.")?;
        if luz::no_chip(z) {
            return Err("Esta parte só aceita efeitos prontos do próprio dispositivo.".into());
        }
        let fixo = z.leds.len() as u16;
        let (min, max) = z.redimensionavel.unwrap_or((fixo, fixo));
        let mut leds = leds.clamp(min, max.max(min));
        cores.truncate(leds.into());
        // Alguns controladores repetem a ultima cor nos LEDs alem da contagem: um preto no fim deixa claro onde ela acaba.
        if leds < max && cores.len() == usize::from(leds) && cores.last().is_some_and(|c| *c != Cor::PRETO) {
            leds += 1;
        }
        // O usuario esta olhando para as luzes: um aviso perdido de tela apagada nao pode esconder o teste.
        trancar(&self.tela).acender();
        self.atualizar_tela();
        let antes = trancar(&self.teste).replace((id.into(), Instant::now()));
        if let Some(outro) = antes.filter(|(o, _)| o != id).and_then(|(o, _)| self.canal(&o)) {
            outro.enviar(Comando::Testar(None));
        }
        c.enviar(Comando::Testar(Some(Teste { zona: zona.into(), leds, cores })));
        self.agendar(|a| a.reavaliar = true);
        Ok(())
    }

    // ---- inventario ----

    fn inventariar(&self) -> Result<Vec<Encontrado>, String> {
        let config = self.config();
        let mut controlados: Vec<InfoDispositivo> = trancar(&self.canais).iter().map(|c| c.info()).collect();
        for i in &mut controlados {
            // Quem lista nao conhece a configuracao: o que o usuario ja confirmou vai como controlado.
            i.capacidades.exige_confirmacao &= !config.dispositivos.get(&i.id).is_some_and(|d| d.confirmado);
        }
        let hw = self.hw.clone();
        self.inventario.obter("inventario", self.tempos.consulta, move || hw.inventario(&controlados))
    }

    // ---- conflitos ----

    fn verificar_conflitos(&self) {
        let Some(mut lista) = seguro("programas abertos", || self.hw.conflitos()) else { return };
        let p = trancar(&self.config).preferencias.clone();
        if p.ponte_openrgb {
            lista.retain(|n| !["openrgb.exe", "openrgb"].contains(&n.to_ascii_lowercase().as_str()));
        }
        let pausar = p.pausar_em_conflito && !lista.is_empty();
        let canais = trancar(&self.canais);
        {
            let mut atuais = trancar(&self.conflitos);
            if *atuais != lista {
                let efeito = if pausar { "controle pausado" } else { "controle ativo" };
                anotar(if lista.is_empty() { "outros programas de RGB: nenhum".into() } else { format!("outros programas de RGB: {} ({efeito})", lista.join(", ")) });
                *atuais = lista;
            }
        }
        self.pausado.store(pausar, Ordering::Relaxed);
        canais.iter().for_each(|c| c.pausar(pausar));
    }

    // ---- energia ----

    /// O Windows apagou ou acendeu a tela.
    pub fn avisar_tela(&self, apagada: bool) {
        trancar(&self.tela).avisar(apagada, Instant::now());
        self.atualizar_tela();
    }

    /// Em jogo ninguem desliga o monitor, e o canal dele fica livre de perguntas.
    fn pergunta_ao_monitor(&self) -> bool {
        let p = trancar(&self.config).preferencias.clone();
        let agora = Instant::now();
        p.apagar_com_tela && !self.em_jogo() && !self.suspenso.load(Ordering::Relaxed) && trancar(&self.tela).perguntar(agora)
    }

    fn escuro_agora(&self, c: &Config) -> Escuro {
        if c.preferencias.apagar_com_tela {
            trancar(&self.tela).escuro(Instant::now())
        } else {
            Escuro::Nao
        }
    }

    fn atualizar_tela(&self) {
        let novo = self.escuro_agora(&trancar(&self.config));
        let antes = *trancar(&self.escuro);
        if antes != novo {
            if antes == Escuro::Nao || novo == Escuro::Nao {
                anotar(if novo == Escuro::Nao { "tela acesa: luzes de volta" } else { "tela apagada: luzes apagadas" });
            }
            self.distribuir();
        }
    }

    pub fn suspender(&self) {
        self.encerrar_teste();
        self.baterias.suspender();
        if let Some(a) = self.atualizador.get() {
            a.suspender();
        }
        let apagar = trancar(&self.config).preferencias.apagar_na_suspensao;
        let (pronto, recibos) = channel();
        let quantos = {
            let canais = trancar(&self.canais);
            self.suspenso.store(true, Ordering::Relaxed);
            let (demorados, prontos): (Vec<_>, Vec<_>) = canais.iter().partition(|c| c.conectando());
            demorados.iter().for_each(|c| c.enviar(Comando::Suspender { apagar, pronto: channel().0 }));
            prontos.iter().for_each(|c| c.enviar(Comando::Suspender { apagar, pronto: pronto.clone() }));
            prontos.len()
        };
        drop(pronto);
        aguardar(&recibos, quantos, Instant::now() + self.tempos.suspender);
    }

    /// O Windows avisa a volta ate duas vezes; a segunda nao repete o trabalho.
    pub fn retomar(&self) {
        {
            let canais = trancar(&self.canais);
            if !self.suspenso.swap(false, Ordering::Relaxed) {
                return;
            }
            canais.iter().for_each(|c| c.enviar(Comando::Retomar));
        }
        self.baterias.retomar(self.tempos.assentar);
        if let Some(a) = self.atualizador.get() {
            a.retomar();
        }
        self.agendar(|a| {
            a.verificar_ja = true;
            a.segunda_retomada = Some(Instant::now() + self.tempos.segunda_retomada);
        });
    }

    /// Deixa a cor final, grava a configuracao e larga os dispositivos, com tempo total limitado.
    pub fn encerrar(&self) {
        let limite = Instant::now() + self.tempos.encerrar;
        let cor = {
            let c = trancar(&self.config);
            // Quem apagou tudo no interruptor geral nao quer ver as luzes acenderem no fim.
            if c.ligado { c.preferencias.cor_ao_desligar } else { Cor::PRETO }
        };
        let (pronto, recibos) = channel();
        let quantos = {
            let mut canais = trancar(&self.canais);
            if self.encerrando.swap(true, Ordering::Relaxed) {
                return;
            }
            let (demorados, prontos): (Vec<_>, Vec<_>) = std::mem::take(&mut *canais).into_iter().partition(|c| c.conectando());
            demorados.iter().for_each(|c| c.encerrar(None, channel().0));
            prontos.iter().for_each(|c| c.encerrar(Some(cor), pronto.clone()));
            prontos.len()
        };
        drop(pronto);
        self.agendar(|a| a.encerrar = true);
        self.metricas.encerrar();
        self.baterias.encerrar();
        if let Some(a) = self.atualizador.get() {
            a.encerrar();
        }
        self.gravar_config();
        if aguardar(&recibos, quantos, limite) < quantos {
            anotar("encerramento: um dispositivo não respondeu a tempo");
        }
    }

    // ---- configuracao ----

    fn gravar_config(&self) {
        let mut armazem = trancar(&self.armazem);
        let config = self.config();
        match armazem.gravar(&config) {
            Ok(_) => (),
            Err(e) => {
                anotar(format!("config.json não pôde ser gravado: {e}"));
                *trancar(&self.aviso_config) = Some("Não foi possível salvar as configurações no disco.".into());
                self.agendar(|a| a.debounce.marcar(Instant::now() + seg(30)));
                return;
            }
        }
        let mut aviso = trancar(&self.aviso_config);
        if aviso.as_deref().is_some_and(|a| a.starts_with("Não foi possível salvar")) {
            *aviso = None;
        }
    }

    fn para_todos(&self, f: impl Fn(&Canal)) {
        trancar(&self.canais).iter().for_each(|c| f(c));
    }

    fn alivio_agora(&self, c: &Config) -> Option<AlivioJogo> {
        trancar(&self.jogo).alivio(&c.preferencias, Instant::now())
    }

    /// Leva aos dispositivos a entrada ou a saida do Modo de Jogo, se houve.
    fn atualizar_jogo(&self) {
        let novo = self.alivio_agora(&trancar(&self.config));
        if *trancar(&self.alivio) != novo {
            anotar(match novo {
                None => "modo de jogo: desligado",
                Some(AlivioJogo::Leve) => "modo de jogo: leve",
                Some(AlivioJogo::Maximo) => "modo de jogo: máximo",
            });
            self.distribuir();
        }
    }

    fn intervalo_de_verificacao(&self) -> Duration {
        let aberta = trancar(&self.interface_em).is_some_and(|i| i.elapsed() < INTERFACE_ABERTA);
        if trancar(&self.alivio).is_some() && !aberta {
            self.tempos.verificacao_em_jogo
        } else {
            self.tempos.verificacao
        }
    }

    fn distribuir(&self) {
        let canais = trancar(&self.canais);
        let config = trancar(&self.config);
        let alivio = self.alivio_agora(&config);
        *trancar(&self.alivio) = alivio;
        let escuro = self.escuro_agora(&config);
        *trancar(&self.escuro) = escuro;
        let mut usa_temperatura = false;
        for c in canais.iter() {
            let alvo = alvo_de(&config, &c.id, alivio, escuro);
            usa_temperatura |= alvo.usa_temperatura(&c.info());
            c.definir_alvo(alvo);
        }
        let ritmo = match alivio {
            None => RitmoTemperatura::Normal,
            Some(AlivioJogo::Leve) => RitmoTemperatura::Lento,
            Some(AlivioJogo::Maximo) => RitmoTemperatura::Unica,
        };
        self.metricas.usar_temperatura(usa_temperatura.then_some(ritmo));
    }

    fn mudar(self: &Arc<Self>, pedido: Pedido) -> Result<(), String> {
        let _ordem = trancar(&self.comandos);
        let antes = self.config();
        let nova = pedidos::aplicar(&antes, pedido, |id| self.canal(id).map(|c| c.info().zonas.into_iter().map(|z| z.id).collect()))?;
        if nova == antes {
            return Ok(());
        }
        let (p, q) = (&antes.preferencias, &nova.preferencias);
        let (mudou_inicio, mudou_ponte, mudou_pausa) = (p.iniciar_com_windows != q.iniciar_com_windows, p.ponte_openrgb != q.ponte_openrgb, p.pausar_em_conflito != q.pausar_em_conflito);
        let (inicio, ponte, baterias, atualizacoes) = (q.iniciar_com_windows, q.ponte_openrgb, q.mostrar_baterias, q.atualizacoes);
        if let Some(f) = self.inicio_automatico.as_ref().filter(|_| mudou_inicio) {
            f(inicio)?;
        }
        let mudou_manuais = antes.manuais != nova.manuais;
        *trancar(&self.config) = nova;
        // Confirmar ou cadastrar muda o que o inventario diz.
        self.inventario.invalidar();
        if mudou_manuais {
            self.sincronizar_manuais();
        }
        // Quem mexe nas luzes esta vendo a tela: se um aviso do Windows se perdeu, elas voltam aqui.
        trancar(&self.tela).acender();
        self.baterias.ativar(baterias);
        if let Some(a) = self.atualizador.get() {
            a.definir_modo(atualizacoes);
        }
        self.distribuir();
        self.agendar(|a| {
            a.debounce.marcar(Instant::now());
            a.reavaliar = true;
            a.verificar_ja |= mudou_ponte || mudou_pausa;
        });
        if mudou_ponte && ponte {
            self.planejar(Fonte::OpenRgb, Duration::ZERO, APOS_MUDANCA, |_| ());
        } else if mudou_ponte {
            fechar_ponte(&mut trancar(&self.canais));
            trancar(&self.avisos).remove(&Fonte::OpenRgb);
        }
        Ok(())
    }

    // ---- pedidos da interface ----

    #[cfg(test)]
    pub fn tratar(self: &Arc<Self>, pedido: Pedido) -> Resposta {
        self.tratar_de(pedido, None)
    }

    /// `sessao`: a sessao do Windows de quem pediu, informada pelo pipe.
    pub fn tratar_de(self: &Arc<Self>, pedido: Pedido, sessao: Option<u32>) -> Resposta {
        let r = match pedido {
            Pedido::Estado => return Resposta::Estado(Box::new(self.estado())),
            Pedido::Baterias => {
                let (preferencias, ligado) = {
                    let c = trancar(&self.config);
                    (c.preferencias.clone(), c.ligado)
                };
                return Resposta::Baterias { lista: self.baterias.lista(), preferencias, ligado, atualizacao: self.atualizacao() };
            }
            Pedido::EmJogo(sim) => {
                trancar(&self.jogo).avisar(sim, Instant::now());
                self.atualizar_jogo();
                self.agendar(|a| a.reavaliar = true);
                Ok(())
            }
            Pedido::ProcurarAtualizacao => self.atualizador.get().ok_or(SEM_ATUALIZADOR.into()).and_then(|a| a.pedir_busca()),
            Pedido::InstalarAtualizacao => self.atualizador.get().ok_or(SEM_ATUALIZADOR.into()).and_then(|a| a.pedir_instalacao(sessao)),
            Pedido::Inventario => {
                return match self.inventariar() {
                    Ok(l) => Resposta::Inventario(l),
                    Err(e) => Resposta::Erro(e),
                }
            }
            Pedido::PortasSeriais => {
                let hw = self.hw.clone();
                return match self.portas.obter("portas", self.tempos.consulta, move || hw.portas_seriais()) {
                    Ok(l) => Resposta::PortasSeriais(l),
                    Err(e) => Resposta::Erro(e),
                };
            }
            Pedido::TestarZona { id, zona, leds, cores } => self.testar_zona(&id, &zona, leds, cores),
            Pedido::EncerrarTeste => {
                self.encerrar_teste();
                Ok(())
            }
            Pedido::Identificar { id } => self.disponivel(&id).map(|c| c.enviar(Comando::Identificar)),
            Pedido::GravarInicializacao { id, cor } => self.gravar_inicializacao(&id, cor),
            Pedido::Redetectar => {
                for f in self.fontes_ativas() {
                    self.planejar(f, Duration::ZERO, APOS_MUDANCA, |p| p.reiniciar = true);
                }
                // Cadastrados nao passam por busca: tentam de novo ja, sem esperar o proximo prazo.
                self.para_todos(|c| {
                    if c.fonte == Fonte::Manual {
                        c.enviar(Comando::Reiniciar);
                    }
                });
                self.inventario.invalidar();
                self.portas.invalidar();
                self.baterias.redescobrir(Duration::ZERO);
                Ok(())
            }
            outro => self.mudar(outro),
        };
        match r {
            Ok(()) => Resposta::Ok,
            Err(e) => Resposta::Erro(e),
        }
    }

    fn canal(&self, id: &str) -> Option<Arc<Canal>> {
        trancar(&self.canais).iter().find(|c| c.id == id).cloned()
    }

    fn disponivel(&self, id: &str) -> Result<Arc<Canal>, String> {
        let c = self.canal(id).ok_or(DESCONHECIDO)?;
        match c.estado().situacao {
            Situacao::Funcionando => Ok(c),
            // So uma zona do chip falhou; o resto do dispositivo responde.
            Situacao::Erro(_) if c.saudavel() => Ok(c),
            Situacao::AguardandoConfirmacao => Err("Este modelo ainda não foi confirmado. Confirme-o antes de usar.".into()),
            Situacao::Desativado => Err("O controle deste dispositivo está desativado.".into()),
            Situacao::Pausado => Err("Há outro programa de RGB aberto. Feche-o e tente de novo.".into()),
            Situacao::Erro(e) => Err(format!("O dispositivo não está respondendo: {e}.")),
        }
    }

    fn gravar_inicializacao(&self, id: &str, cor: Cor) -> Result<(), String> {
        let c = self.disponivel(id)?;
        if !c.info().capacidades.grava_inicializacao {
            return Err("Este dispositivo não permite gravar a cor inicial.".into());
        }
        {
            let mut g = trancar(&self.gravacoes);
            g.retain(|_, t| t.elapsed() < FOLGA_GRAVACAO);
            if let Some(t) = g.get(id) {
                let falta = FOLGA_GRAVACAO.saturating_sub(t.elapsed()).as_secs() + 1;
                return Err(format!("Espere {falta} s antes de gravar de novo, para poupar a memória do dispositivo."));
            }
            g.insert(id.into(), Instant::now());
        }
        let (resposta, recibo) = sync_channel(1);
        c.enviar(Comando::Gravar { cor, validade: Instant::now() + PRAZO_GRAVACAO, resposta });
        match recibo.recv_timeout(PRAZO_GRAVACAO) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => Err("O dispositivo não respondeu a tempo.".into()),
            Err(RecvTimeoutError::Disconnected) => Err("O dispositivo não está disponível agora.".into()),
        }
    }

    pub fn estado(&self) -> Estado {
        *trancar(&self.interface_em) = Some(Instant::now());
        let mut dispositivos: Vec<_> = trancar(&self.canais).iter().map(|c| c.estado()).collect();
        dispositivos.sort_by(|a, b| (a.info.tipo as u8, &a.info.id).cmp(&(b.info.tipo as u8, &b.info.id)));
        let mut avisos: Vec<String> = trancar(&self.aviso_config).iter().cloned().collect();
        avisos.extend(trancar(&self.avisos).values().flatten().cloned());
        let (conflitos, config, sistema) = (trancar(&self.conflitos).clone(), self.config(), self.metricas.resumo());
        Estado { versao: VERSAO.into(), config, dispositivos, conflitos, avisos, sistema, baterias: self.baterias.lista(), relogio: self.inicio.elapsed().as_secs_f64(), modo_jogo_ativo: trancar(&self.alivio).is_some(), atualizacao: self.atualizacao(), simulado: self.simulado }
    }
}

/// Thread propria: a conversa com o monitor e lenta e nao pode atrasar o supervisor.
fn vigiar_monitor(motor: &Weak<Motor>, intervalo: Duration) {
    loop {
        std::thread::sleep(intervalo);
        let Some(m) = motor.upgrade().filter(|m| !m.encerrando.load(Ordering::Relaxed)) else { return };
        if m.pergunta_ao_monitor() {
            let r = seguro("monitor", || m.hw.monitor_desligado()).flatten();
            trancar(&m.tela).responder(r, Instant::now());
            m.atualizar_tela();
        }
    }
}

/// Larga os dispositivos da ponte sem mudar a cor deles.
fn fechar_ponte(canais: &mut Vec<Arc<Canal>>) {
    canais.retain(|c| {
        let fica = c.fonte != Fonte::OpenRgb;
        if !fica {
            c.encerrar(None, channel().0);
        }
        fica
    });
}

/// Espera os recibos ate o limite; devolve quantos chegaram.
fn aguardar(recibos: &Receiver<()>, quantos: usize, limite: Instant) -> usize {
    (0..quantos).take_while(|_| recibos.recv_timeout(limite.saturating_duration_since(Instant::now())).is_ok()).count()
}
