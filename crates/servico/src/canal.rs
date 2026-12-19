//! Thread de cada dispositivo e a caixa de entrada dela. So vale o alvo mais recente: arrastar um controle na
//! interface nao forma fila.
use crate::dispositivo::{Dispositivo, Teste};
use crate::fonte::Fonte;
use crate::luz::Alvo;
use crate::win::{trancar, Evento, Temporizador};
use matiz_hardware::Controlador;
use matiz_nucleo::{Cor, EstadoDispositivo, Estatistica, InfoDispositivo, Situacao};
use std::collections::VecDeque;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PILHA: usize = 256 * 1024;

pub enum Comando {
    Identificar,
    Gravar { cor: Cor, validade: Instant, resposta: SyncSender<Result<(), String>> },
    Testar(Option<Teste>),
    Reiniciar,
    Trocar(Box<dyn Controlador>),
    Suspender { apagar: bool, pronto: Sender<()> },
    Retomar,
    Encerrar { cor: Option<Cor>, pronto: Sender<()> },
}

struct Fila {
    alvo: Arc<Alvo>,
    pausado: bool,
    temperatura: Option<f32>,
    quer_estatisticas: bool,
    comandos: VecDeque<Comando>,
    fechada: bool,
}

struct Publico {
    info: InfoDispositivo,
    situacao: Situacao,
    saudavel: bool,
    iniciado: bool,
    usando_firmware: bool,
    estatisticas: Vec<Estatistica>,
    estatisticas_em: Option<Instant>,
}

pub struct Canal {
    pub id: String,
    pub fonte: Fonte,
    fila: Mutex<Fila>,
    sinal: Evento,
    publico: Mutex<Publico>,
}

impl Canal {
    /// Cria a thread dona do controlador. `ao_perder` roda nela quando o dispositivo desconecta.
    pub fn abrir(fonte: Fonte, ctl: Box<dyn Controlador>, alvo: Arc<Alvo>, pausado: bool, temperatura: Option<f32>, inicio: Instant, ao_perder: impl Fn(Fonte) + Send + 'static) -> io::Result<Arc<Self>> {
        let mut d = Dispositivo::novo(ctl, alvo.clone(), inicio);
        if fonte == Fonte::Manual {
            d = d.que_reconecta_sozinho();
        }
        // Antes da thread existir: ela nunca chega a escrever com outro programa aberto.
        d.pausar(pausado);
        d.definir_temperatura(temperatura);
        let publico = Publico { info: d.info().clone(), situacao: d.situacao(), saudavel: true, iniciado: false, usando_firmware: false, estatisticas: d.estatisticas(false), estatisticas_em: None };
        let canal = Arc::new(Self {
            id: d.info().id.clone(),
            fonte,
            fila: Mutex::new(Fila { alvo, pausado, temperatura, quer_estatisticas: false, comandos: VecDeque::new(), fechada: false }),
            sinal: Evento::novo(false)?,
            publico: Mutex::new(publico),
        });
        let c = canal.clone();
        std::thread::Builder::new().name("dispositivo".into()).stack_size(PILHA).spawn(move || laco(&c, d, ao_perder))?;
        Ok(canal)
    }

    fn mudar(&self, f: impl FnOnce(&mut Fila) -> bool) {
        if f(&mut trancar(&self.fila)) {
            self.sinal.sinalizar();
        }
    }

    pub fn enviar(&self, c: Comando) {
        // Depois de fechada, o comando cai e quem espera por ele recebe o canal fechado, sem travar.
        self.mudar(|f| {
            let aberta = !f.fechada;
            if aberta {
                f.comandos.push_back(c);
            }
            aberta
        });
    }

    /// Passa na frente de tudo; nada mais e aceito depois.
    pub fn encerrar(&self, cor: Option<Cor>, pronto: Sender<()>) {
        self.mudar(|f| {
            f.comandos.clear();
            f.comandos.push_back(Comando::Encerrar { cor, pronto });
            !std::mem::replace(&mut f.fechada, true)
        });
    }

    pub fn definir_alvo(&self, alvo: Alvo) {
        self.mudar(|f| {
            let mudou = *f.alvo != alvo;
            if mudou {
                f.alvo = Arc::new(alvo);
            }
            mudou
        });
    }

    pub fn pausar(&self, pausado: bool) {
        self.mudar(|f| std::mem::replace(&mut f.pausado, pausado) != pausado);
    }

    pub fn definir_temperatura(&self, t: Option<f32>) {
        self.mudar(|f| std::mem::replace(&mut f.temperatura, t) != t);
    }

    pub fn info(&self) -> InfoDispositivo {
        trancar(&self.publico).info.clone()
    }

    pub fn saudavel(&self) -> bool {
        trancar(&self.publico).saudavel
    }

    /// Cadastrado ainda tentando conectar: pode estar preso nisso por segundos e nao tem cor nenhuma para apagar.
    pub fn conectando(&self) -> bool {
        self.fonte == Fonte::Manual && !trancar(&self.publico).iniciado
    }

    pub fn aguardando(&self) -> bool {
        trancar(&self.publico).situacao == Situacao::AguardandoConfirmacao
    }

    /// Responde com o que ja se sabe e pede a thread numeros novos: um dispositivo travado nao trava a interface.
    pub fn estado(&self) -> EstadoDispositivo {
        let p = trancar(&self.publico);
        let e = EstadoDispositivo { info: p.info.clone(), situacao: p.situacao.clone(), usando_firmware: p.usando_firmware, estatisticas: p.estatisticas.clone() };
        let velhas = p.estatisticas_em.is_none_or(|t| t.elapsed() > Duration::from_millis(900));
        drop(p);
        if velhas {
            self.mudar(|f| !std::mem::replace(&mut f.quer_estatisticas, true));
        }
        e
    }
}

fn laco(canal: &Canal, mut d: Dispositivo, ao_perder: impl Fn(Fonte)) {
    let temporizador = Temporizador::novo();
    loop {
        let (alvo, pausado, temperatura, quer_estatisticas, comandos) = {
            let mut f = trancar(&canal.fila);
            (f.alvo.clone(), f.pausado, f.temperatura, std::mem::take(&mut f.quer_estatisticas), std::mem::take(&mut f.comandos))
        };
        // Rede de seguranca: os controladores ja sao protegidos um a um dentro de `Dispositivo`.
        let r = catch_unwind(AssertUnwindSafe(|| {
            d.definir_alvo(alvo);
            d.pausar(pausado);
            d.definir_temperatura(temperatura);
            for c in comandos {
                if executar(&mut d, c) {
                    return None;
                }
            }
            let proximo = d.passo(Instant::now());
            Some((proximo, quer_estatisticas.then(|| d.estatisticas(true))))
        }));
        let (proximo, estatisticas) = match r {
            Ok(None) => return,
            Ok(Some(v)) => v,
            Err(_) => (d.falhar_interno(Instant::now()), None),
        };
        publicar(canal, &mut d, estatisticas);
        if d.tomar_perdido() {
            ao_perder(canal.fonte);
        }
        temporizador.esperar(&canal.sinal, proximo);
    }
}

/// Verdadeiro quando a thread deve terminar.
fn executar(d: &mut Dispositivo, c: Comando) -> bool {
    match c {
        Comando::Identificar => d.identificar(Instant::now()),
        Comando::Gravar { cor, validade, resposta } => {
            // Quem pediu ja desistiu: gravar agora gastaria flash sem ninguem saber.
            if Instant::now() < validade {
                let _ = resposta.send(d.gravar_inicializacao(cor));
            }
        }
        Comando::Testar(t) => d.testar(t),
        Comando::Reiniciar => d.reiniciar(),
        Comando::Trocar(ctl) => d.trocar(ctl),
        Comando::Suspender { apagar, pronto } => {
            d.suspender(apagar);
            let _ = pronto.send(());
        }
        Comando::Retomar => d.retomar(),
        Comando::Encerrar { cor, pronto } => {
            d.encerrar(cor);
            let _ = pronto.send(());
            return true;
        }
    }
    false
}

fn publicar(canal: &Canal, d: &mut Dispositivo, estatisticas: Option<Vec<Estatistica>>) {
    let mut p = trancar(&canal.publico);
    if d.tomar_info_mudou() {
        p.info = d.info().clone();
    }
    p.situacao = d.situacao();
    p.saudavel = d.saudavel();
    p.iniciado = d.iniciado();
    p.usando_firmware = d.usando_firmware();
    if let Some(e) = estatisticas {
        p.estatisticas = e;
        p.estatisticas_em = Some(Instant::now());
    }
}
