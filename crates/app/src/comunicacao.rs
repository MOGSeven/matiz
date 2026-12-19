//! Thread que conversa com o servico. A interface manda ordens por canal e nunca espera o pipe.
use crate::modelo::{chave, enfileirar, Chave};
use crate::win;
use matiz_nucleo::atualizacao::Atualizacao;
use matiz_nucleo::cliente::Cliente;
use matiz_nucleo::{Estado, Pedido, Resposta};
use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Intervalo entre envios do mesmo controle durante um arrasto: 25 por segundo.
const INTERVALO_ENVIO: Duration = Duration::from_millis(40);
const INTERVALO_ESTADO: Duration = Duration::from_millis(1000);
/// Com a janela escondida so mantem a conexao viva.
const INTERVALO_OCULTA: Duration = Duration::from_secs(30);
const ESPERA_CURTA: Duration = Duration::from_millis(400);
const ESPERA_SERVICO: Duration = Duration::from_secs(8);

pub enum Ordem {
    Pedir { seq: u64, pedido: Pedido },
    /// Botao da tela sem conexao: inicia o servico e reconecta.
    Iniciar,
    /// Leia o estado agora (a janela voltou a aparecer).
    Atualizar,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Conexao {
    Conectando,
    IniciandoServico,
    Conectado,
    Indisponivel(String),
}

pub enum Aviso {
    Estado { estado: Box<Estado>, ate: u64 },
    /// Resposta de um pedido. `erro` traz a mensagem pronta do servico.
    Respondido { seq: u64, pedido: Pedido, erro: Option<String>, dados: Option<Box<Resposta>> },
    Conexao(Conexao),
}

pub trait Servico: Send {
    fn pedir(&mut self, pedido: &Pedido) -> io::Result<Resposta>;
}

impl Servico for Cliente {
    fn pedir(&mut self, pedido: &Pedido) -> io::Result<Resposta> {
        self.enviar(pedido)
    }
}

type Conectar = Box<dyn FnMut(Duration) -> io::Result<Box<dyn Servico>> + Send>;

pub struct Canal {
    ordens: Option<Sender<Ordem>>,
    pub avisos: Receiver<Aviso>,
    pub visivel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Canal {
    /// `repintar` acorda a interface quando chega algo novo.
    pub fn abrir(mut conectar: Conectar, iniciar_servico: fn() -> Result<(), String>, repintar: impl Fn() + Send + 'static) -> Self {
        let (ordens, receber) = mpsc::channel();
        let (enviar, avisos) = mpsc::channel();
        let visivel = Arc::new(AtomicBool::new(true));
        let v = visivel.clone();
        let thread = std::thread::Builder::new().name("servico".into()).stack_size(256 * 1024).spawn(move || {
            let mut t = Trabalho { ordens: receber, avisos: enviar, repintar: Box::new(repintar), visivel: v, fila: Fila::default(), ultimo_seq: 0, instalando: None };
            t.executar(&mut conectar, iniciar_servico);
        });
        Self { ordens: Some(ordens), avisos, visivel, thread: thread.ok() }
    }

    pub fn real(repintar: impl Fn() + Send + 'static) -> Self {
        Self::abrir(Box::new(|prazo| Cliente::conectar(prazo).map(|c| Box::new(c) as Box<dyn Servico>)), win::iniciar_servico, repintar)
    }

    pub fn ordenar(&self, ordem: Ordem) {
        if let Some(o) = &self.ordens {
            let _ = o.send(ordem);
        }
    }

    /// Fecha o canal e espera pouco: o bastante para o ultimo ajuste chegar ao servico, sem travar o fechamento.
    pub fn encerrar(&mut self) {
        self.ordens = None;
        let limite = Instant::now() + Duration::from_millis(800);
        if let Some(t) = self.thread.take() {
            while !t.is_finished() && Instant::now() < limite {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// Fila com limite de ritmo por controle.
#[derive(Default)]
struct Fila {
    itens: VecDeque<(u64, Pedido)>,
    ultimos: Vec<(Chave, Instant)>,
}

impl Fila {
    fn por(&mut self, seq: u64, pedido: Pedido) {
        enfileirar(&mut self.itens, seq, pedido);
    }

    /// Quanto falta para o primeiro da fila poder sair. A ordem entre pedidos e sempre mantida.
    fn espera(&self, agora: Instant) -> Option<Duration> {
        let (_, pedido) = self.itens.front()?;
        let ultimo = chave(pedido).and_then(|c| self.ultimos.iter().find(|(k, _)| *k == c));
        Some(ultimo.map_or(Duration::ZERO, |(_, quando)| (*quando + INTERVALO_ENVIO).saturating_duration_since(agora)))
    }

    fn tirar(&mut self, agora: Instant) -> Option<(u64, Pedido)> {
        if !self.espera(agora)?.is_zero() {
            return None;
        }
        let item = self.itens.pop_front()?;
        if let Some(c) = chave(&item.1) {
            self.ultimos.retain(|(k, quando)| *k != c && agora.saturating_duration_since(*quando) < INTERVALO_ENVIO);
            self.ultimos.push((c, agora));
        }
        Some(item)
    }
}

struct Trabalho {
    ordens: Receiver<Ordem>,
    avisos: Sender<Aviso>,
    repintar: Box<dyn Fn() + Send>,
    visivel: Arc<AtomicBool>,
    fila: Fila,
    ultimo_seq: u64,
    /// Quando o servico disse que o instalador ia agir. A queda que vem depois e parte da troca.
    instalando: Option<Instant>,
}

/// Depois disto, um servico calado volta a ser um problema a mostrar.
const INSTALACAO: Duration = Duration::from_secs(180);

/// A interface fechou.
struct Fim;

impl Trabalho {
    fn avisar(&self, aviso: Aviso) {
        let _ = self.avisos.send(aviso);
        (self.repintar)();
    }

    fn executar(&mut self, conectar: &mut Conectar, iniciar_servico: fn() -> Result<(), String>) {
        let mut pode_iniciar = true;
        loop {
            match self.estabelecer(conectar, iniciar_servico, pode_iniciar) {
                Ok(mut servico) => {
                    self.avisar(Aviso::Conexao(Conexao::Conectado));
                    if self.atender(&mut *servico).is_err() {
                        return;
                    }
                    // Caiu no meio do uso: reconecta, mas so o usuario decide iniciar um servico que foi parado.
                    pode_iniciar = false;
                    if !self.na_instalacao() {
                        self.avisar(Aviso::Conexao(Conexao::Conectando));
                    }
                }
                Err(Fim) => return,
            }
        }
    }

    fn na_instalacao(&self) -> bool {
        self.instalando.is_some_and(|i| i.elapsed() < INSTALACAO)
    }

    fn estabelecer(&mut self, conectar: &mut Conectar, iniciar_servico: fn() -> Result<(), String>, mut pode_iniciar: bool) -> Result<Box<dyn Servico>, Fim> {
        let mut prazo = if pode_iniciar { ESPERA_CURTA } else { Duration::from_secs(3) };
        let mut avisou = false;
        loop {
            if let Ok(s) = conectar(prazo) {
                return Ok(s);
            }
            prazo = Duration::ZERO;
            if self.na_instalacao() {
                // Religar o servico agora atrapalharia o instalador, e nao ha erro nenhum para mostrar.
                pode_iniciar = false;
            } else if pode_iniciar {
                pode_iniciar = false;
                self.avisar(Aviso::Conexao(Conexao::IniciandoServico));
                let motivo = match iniciar_servico() {
                    Ok(()) => match conectar(ESPERA_SERVICO) {
                        Ok(s) => return Ok(s),
                        Err(_) => "O serviço foi iniciado, mas ainda não respondeu.".to_string(),
                    },
                    Err(m) => m,
                };
                self.avisar(Aviso::Conexao(Conexao::Indisponivel(motivo)));
                avisou = true;
            } else if !avisou {
                self.avisar(Aviso::Conexao(Conexao::Indisponivel("O serviço do Matiz parou de responder.".into())));
                avisou = true;
            }
            // Continua tentando sem incomodar: o servico pode voltar sozinho.
            match self.ordens.recv_timeout(Duration::from_secs(2)) {
                Ok(Ordem::Iniciar) => pode_iniciar = true,
                Ok(Ordem::Pedir { seq, .. }) => self.ultimo_seq = seq,
                Ok(Ordem::Atualizar) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Fim),
            }
        }
    }

    /// Atende ate a conexao cair (`Ok`) ou a interface fechar (`Err`).
    fn atender(&mut self, servico: &mut dyn Servico) -> Result<(), Fim> {
        let mut proximo_estado = Instant::now();
        let mut fechando = false;
        loop {
            loop {
                match self.ordens.try_recv() {
                    Ok(o) => self.receber(o, &mut proximo_estado),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        fechando = true;
                        break;
                    }
                }
            }
            let agora = Instant::now();
            if let Some((seq, pedido)) = self.fila.tirar(agora) {
                let (erro, dados) = match servico.pedir(&pedido) {
                    Ok(Resposta::Erro(m)) => (Some(m), None),
                    Ok(r) => (None, Some(Box::new(r))),
                    Err(_) => {
                        self.largar_fila();
                        return if fechando { Err(Fim) } else { Ok(()) };
                    }
                };
                if erro.is_some() || chave(&pedido).is_none() {
                    proximo_estado = agora;
                    self.avisar(Aviso::Respondido { seq, pedido, erro, dados });
                } else {
                    // Depois de um ajuste, confirma logo, sem perguntar a cada passo do arrasto.
                    proximo_estado = proximo_estado.min(agora + Duration::from_millis(200));
                }
                continue;
            }
            if fechando && self.fila.itens.is_empty() {
                return Err(Fim);
            }
            if agora >= proximo_estado && !fechando {
                match servico.pedir(&Pedido::Estado) {
                    Ok(Resposta::Estado(estado)) => {
                        self.instalando = matches!(estado.atualizacao, Atualizacao::Instalando { .. }).then(|| self.instalando.unwrap_or_else(Instant::now));
                        let ate = self.fila.itens.iter().map(|i| i.0).min().map_or(self.ultimo_seq, |s| s - 1);
                        self.avisar(Aviso::Estado { estado, ate });
                    }
                    Ok(_) => {}
                    Err(_) => {
                        self.largar_fila();
                        return Ok(());
                    }
                }
                proximo_estado = Instant::now() + if self.visivel.load(Ordering::Relaxed) { INTERVALO_ESTADO } else { INTERVALO_OCULTA };
            }
            let mut espera = proximo_estado.saturating_duration_since(Instant::now());
            if let Some(e) = self.fila.espera(Instant::now()) {
                espera = espera.min(e);
            }
            if fechando {
                std::thread::sleep(espera.min(INTERVALO_ENVIO));
                continue;
            }
            match self.ordens.recv_timeout(espera) {
                Ok(o) => self.receber(o, &mut proximo_estado),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => fechando = true,
            }
        }
    }

    fn receber(&mut self, ordem: Ordem, proximo_estado: &mut Instant) {
        match ordem {
            Ordem::Pedir { seq, pedido } => {
                self.ultimo_seq = seq;
                self.fila.por(seq, pedido);
            }
            Ordem::Atualizar => *proximo_estado = Instant::now(),
            Ordem::Iniciar => {}
        }
    }

    /// Sem conexao nao ha o que confirmar; o proximo estado recebido volta a ser a verdade.
    fn largar_fila(&mut self) {
        self.fila = Fila::default();
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::simulacao::Simulacao;
    use matiz_nucleo::{Cor, Iluminacao};
    use std::sync::Mutex;

    fn global(brilho: f32) -> Pedido {
        Pedido::DefinirGlobal(Iluminacao { brilho, ..Iluminacao::fixa(Cor::BRANCO) })
    }

    #[test]
    fn ritmo_limita_o_mesmo_controle_e_guarda_o_ultimo() {
        let mut f = Fila::default();
        let t0 = Instant::now();
        f.por(1, global(0.1));
        assert_eq!(f.tirar(t0).unwrap().0, 1);
        f.por(2, global(0.2));
        f.por(3, global(0.3));
        assert!(f.tirar(t0 + Duration::from_millis(10)).is_none());
        let (seq, pedido) = f.tirar(t0 + INTERVALO_ENVIO).unwrap();
        assert_eq!((seq, pedido), (3, global(0.3)));
        assert!(f.itens.is_empty());
        f.por(4, Pedido::Ligar(false));
        assert!(f.tirar(t0 + INTERVALO_ENVIO).is_some(), "outro controle nao espera");
    }

    struct Gravador(Simulacao, Arc<Mutex<Vec<Pedido>>>);
    impl Servico for Gravador {
        fn pedir(&mut self, pedido: &Pedido) -> io::Result<Resposta> {
            if *pedido != Pedido::Estado {
                self.1.lock().unwrap().push(pedido.clone());
            }
            self.0.pedir(pedido)
        }
    }

    #[test]
    fn arrasto_rapido_chega_resumido_e_com_o_ultimo_valor_mesmo_fechando() {
        let vistos = Arc::new(Mutex::new(Vec::new()));
        let v = vistos.clone();
        let mut canal = Canal::abrir(Box::new(move |_| Ok(Box::new(Gravador(Simulacao::nova(Default::default()), v.clone())))), || Ok(()), || {});
        for i in 1..=100u64 {
            canal.ordenar(Ordem::Pedir { seq: i, pedido: global(i as f32 / 100.0) });
            std::thread::sleep(Duration::from_millis(1));
        }
        canal.encerrar();
        let vistos = vistos.lock().unwrap();
        assert!(vistos.len() < 20, "enviou demais: {}", vistos.len());
        assert_eq!(vistos.last(), Some(&global(1.0)));
    }

    /// Responde uma vez que esta instalando e cai, como o servico de verdade durante a troca.
    struct Trocado(bool);
    impl Servico for Trocado {
        fn pedir(&mut self, _: &Pedido) -> io::Result<Resposta> {
            if std::mem::replace(&mut self.0, true) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            let mut e = crate::simulacao::estado_inicial();
            e.atualizacao = Atualizacao::Instalando { versao: "1.5.1".into() };
            Ok(Resposta::Estado(Box::new(e)))
        }
    }

    #[test]
    fn na_instalacao_nao_religa_o_servico_nem_mostra_erro() {
        let mut ja = false;
        let conectar = move |_| if std::mem::replace(&mut ja, true) { Err(io::ErrorKind::NotFound.into()) } else { Ok(Box::new(Trocado(false)) as Box<dyn Servico>) };
        let mut canal = Canal::abrir(Box::new(conectar), || panic!("nao pode iniciar o servico"), || {});
        let mut fases = Vec::new();
        let fim = Instant::now() + Duration::from_millis(1800);
        while let Ok(a) = canal.avisos.recv_timeout(fim.saturating_duration_since(Instant::now())) {
            match a {
                // Nem o botao de iniciar, que ainda poderia estar na tela, religa.
                Aviso::Estado { .. } => canal.ordenar(Ordem::Iniciar),
                Aviso::Conexao(c) => fases.push(c),
                _ => {}
            }
        }
        assert_eq!(fases, [Conexao::Conectado]);
        assert!(canal.thread.as_ref().is_some_and(|t| !t.is_finished()), "continua esperando");
        canal.encerrar();
    }

    #[test]
    fn servico_ausente_tenta_iniciar_uma_vez_e_avisa() {
        let mut canal = Canal::abrir(Box::new(|_| Err(io::ErrorKind::NotFound.into())), || Err("nao instalado".into()), || {});
        let mut fases = Vec::new();
        while let Ok(a) = canal.avisos.recv_timeout(Duration::from_millis(500)) {
            if let Aviso::Conexao(c) = a {
                fases.push(c);
            }
        }
        assert_eq!(fases, [Conexao::IniciandoServico, Conexao::Indisponivel("nao instalado".into())]);
        canal.encerrar();
    }
}