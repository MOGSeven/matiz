//! Servidor do pipe. O outro lado e um usuario comum e este processo e SYSTEM: nada que chega aqui e confiavel.
use crate::registro::anotar;
use crate::win::{esperar_qualquer, sid_do_usuario, trancar, utf16, Alca, Evento};
use matiz_nucleo::{Pedido, Resposta, MAX_MENSAGEM};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientSessionId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

pub const MAX_CLIENTES: usize = 8;
const AREA: usize = 16 * 1024;
/// So vale com todas as vagas ocupadas: quem esta calado ha mais tempo cede a vez.
const CALADO: Duration = Duration::from_secs(30);
const PRAZO_ESCRITA: Duration = Duration::from_secs(5);

/// Rede negada; SYSTEM e administradores com tudo; usuario interativo le e escreve.
/// 0x12019b e leitura e escrita sem FILE_CREATE_PIPE_INSTANCE (0x4): ele nao consegue se passar pelo servico.
const DACL_SERVICO: &str = "D:P(D;;GA;;;NU)(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12019b;;;IU)";

/// Recebe o pedido e a sessao do Windows de quem esta do outro lado, se deu para saber.
pub type Tratador = Arc<dyn Fn(Pedido, Option<u32>) -> Resposta + Send + Sync>;

/// DACL do servico; no modo console, tambem com acesso total para o proprio usuario, que e quem cria o pipe.
pub fn dacl(console: bool) -> String {
    match sid_do_usuario().ok().filter(|_| console) {
        Some(sid) => format!("{DACL_SERVICO}(A;;GA;;;{sid})"),
        None => DACL_SERVICO.into(),
    }
}

struct Descritor(*mut core::ffi::c_void);

// SAFETY: bloco de memoria somente leitura depois de criado.
unsafe impl Send for Descritor {}

impl Descritor {
    fn novo(sddl: &str) -> io::Result<Self> {
        let mut d = std::ptr::null_mut();
        // SAFETY: texto terminado em zero; `d` recebe memoria que passa a ser deste objeto.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(utf16(sddl).as_ptr(), SDDL_REVISION_1, &mut d, std::ptr::null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(d))
    }
}

impl Drop for Descritor {
    fn drop(&mut self) {
        // SAFETY: alocado com LocalAlloc pelo sistema e liberado uma unica vez.
        unsafe { LocalFree(self.0) };
    }
}

/// Uma ponta do pipe, reaproveitada entre clientes. Nunca e fechada com o servidor vivo: se todas fechassem por um
/// instante, outro processo poderia criar um pipe com o mesmo nome.
struct Instancia {
    pipe: Alca,
    concluido: Evento,
    /// Sinalizado pelo servidor para tomar a vaga de um cliente calado.
    ceder: Evento,
    ultimo_uso: Mutex<Instant>,
    parar: Arc<Evento>,
}

struct Comum {
    parar: Arc<Evento>,
    devolvida: Evento,
    livres: Mutex<Vec<Arc<Instancia>>>,
    tratador: Tratador,
}

pub struct Servidor {
    comum: Arc<Comum>,
    thread: Option<JoinHandle<()>>,
}

impl Servidor {
    /// Falha se o nome ja estiver em uso (outra copia do servico aberta).
    pub fn iniciar(nome: &str, sddl: &str, tratador: Tratador) -> io::Result<Self> {
        let descritor = Descritor::novo(sddl)?;
        let nome = utf16(nome);
        let parar = Arc::new(Evento::novo(true)?);
        let primeira = Instancia::criar(&nome, &descritor, true, &parar)?;
        let comum = Arc::new(Comum { parar, devolvida: Evento::novo(false)?, livres: Mutex::new(vec![primeira]), tratador });
        let c = comum.clone();
        let thread = std::thread::Builder::new().name("pipe".into()).stack_size(256 * 1024).spawn(move || receber(&c, &nome, &descritor))?;
        Ok(Self { comum, thread: Some(thread) })
    }

    /// Para de atender. Nao espera clientes no meio de um pedido; a espera deles tambem e interrompida.
    pub fn parar(&mut self) {
        self.comum.parar.sinalizar();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Servidor {
    fn drop(&mut self) {
        self.parar();
    }
}

fn receber(comum: &Arc<Comum>, nome: &[u16], descritor: &Descritor) {
    let mut todas: Vec<Arc<Instancia>> = trancar(&comum.livres).clone();
    loop {
        let livre = trancar(&comum.livres).pop();
        let inst = match livre {
            Some(i) => i,
            None if todas.len() < MAX_CLIENTES => match Instancia::criar(nome, descritor, false, &comum.parar) {
                Ok(i) => {
                    todas.push(i.clone());
                    i
                }
                Err(e) => {
                    anotar(format!("pipe: não foi possível abrir outra conexão: {e}"));
                    if esperar_qualquer(&[comum.parar.valor(), comum.devolvida.valor()], Some(Duration::from_secs(1))) == Some(0) {
                        return;
                    }
                    continue;
                }
            },
            None => {
                let calado = todas.iter().map(|i| (trancar(&i.ultimo_uso).elapsed(), i)).max_by_key(|(t, _)| *t);
                if let Some((_, i)) = calado.filter(|(t, _)| *t > CALADO) {
                    i.ceder.sinalizar();
                }
                if esperar_qualquer(&[comum.parar.valor(), comum.devolvida.valor()], Some(Duration::from_secs(1))) == Some(0) {
                    return;
                }
                continue;
            }
        };
        if let Err(e) = inst.conectar() {
            inst.desconectar();
            trancar(&comum.livres).push(inst);
            if e.kind() == io::ErrorKind::Interrupted {
                return;
            }
            // Cliente que abriu e fechou na hora; a pausa evita girar se algo estiver errado de vez.
            if comum.parar.esperar(Some(Duration::from_millis(10))) {
                return;
            }
            continue;
        }
        *trancar(&inst.ultimo_uso) = Instant::now();
        let (c, i) = (comum.clone(), inst.clone());
        let criada = std::thread::Builder::new().name("cliente".into()).stack_size(512 * 1024).spawn(move || {
            let _ = catch_unwind(AssertUnwindSafe(|| i.atender(&*c.tratador)));
            i.devolver(&c);
        });
        if criada.is_err() {
            inst.devolver(comum);
        }
    }
}

impl Instancia {
    fn criar(nome: &[u16], descritor: &Descritor, primeira: bool, parar: &Arc<Evento>) -> io::Result<Arc<Self>> {
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: descritor.0, bInheritHandle: 0 };
        let modo = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | if primeira { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
        let tipo = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        // SAFETY: nome terminado em zero; `sa` e o descritor vivem durante a chamada.
        let h = unsafe { CreateNamedPipeW(nome.as_ptr(), modo, tipo, MAX_CLIENTES as u32, AREA as u32, AREA as u32, 0, &sa) };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let pipe = Alca::nova(h);
        Ok(Arc::new(Self { pipe, concluido: Evento::novo(true)?, ceder: Evento::novo(false)?, ultimo_uso: Mutex::new(Instant::now()), parar: parar.clone() }))
    }

    /// Inicia uma operacao assincrona e espera o fim dela, o encerramento, a perda da vaga ou o prazo.
    fn operar(&self, prazo: Option<Duration>, iniciar: impl FnOnce(*mut OVERLAPPED) -> BOOL) -> io::Result<usize> {
        let mut ov = OVERLAPPED { hEvent: self.concluido.valor(), ..Default::default() };
        let mut feito = 0;
        if iniciar(&mut ov) == 0 {
            // SAFETY: sem parametros.
            match unsafe { GetLastError() } {
                ERROR_IO_PENDING => (),
                ERROR_PIPE_CONNECTED => return Ok(0),
                e => return Err(io::Error::from_raw_os_error(e as i32)),
            }
            let motivo = match esperar_qualquer(&[self.concluido.valor(), self.parar.valor(), self.ceder.valor()], prazo) {
                Some(0) => None,
                Some(1) => Some(io::ErrorKind::Interrupted),
                Some(_) => Some(io::ErrorKind::ConnectionAborted),
                None => Some(io::ErrorKind::TimedOut),
            };
            if let Some(m) = motivo {
                // SAFETY: cancela e espera de verdade o fim; so entao `ov` e os dados de quem chamou saem da pilha.
                unsafe {
                    CancelIoEx(self.pipe.valor(), &ov);
                    GetOverlappedResult(self.pipe.valor(), &ov, &mut feito, 1);
                }
                return Err(m.into());
            }
        }
        // SAFETY: operacao ja concluida; `ov` continua vivo.
        if unsafe { GetOverlappedResult(self.pipe.valor(), &ov, &mut feito, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(feito as usize)
    }

    fn conectar(&self) -> io::Result<()> {
        // SAFETY: handle valido; `ov` vive ate o fim da operacao (garantido por `operar`).
        self.operar(None, |ov| unsafe { ConnectNamedPipe(self.pipe.valor(), ov) }).map(|_| ())
    }

    /// Zero = o cliente fechou.
    fn ler(&self, area: &mut [u8], prazo: Option<Duration>) -> io::Result<usize> {
        let (p, n) = (area.as_mut_ptr(), area.len() as u32);
        // SAFETY: `area` fica emprestada ate `operar` voltar, e ele so volta com a operacao terminada.
        match self.operar(prazo, |ov| unsafe { ReadFile(self.pipe.valor(), p, n, std::ptr::null_mut(), ov) }) {
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => Ok(0),
            r => r,
        }
    }

    fn escrever(&self, mut dados: &[u8]) -> io::Result<()> {
        let limite = Instant::now() + PRAZO_ESCRITA;
        while !dados.is_empty() {
            let (p, n) = (dados.as_ptr(), dados.len().min(AREA) as u32);
            let resta = limite.saturating_duration_since(Instant::now());
            // SAFETY: como em `ler`.
            let n = self.operar(Some(resta), |ov| unsafe { WriteFile(self.pipe.valor(), p, n, std::ptr::null_mut(), ov) })?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            dados = &dados[n..];
        }
        Ok(())
    }

    fn responder(&self, r: &Resposta) -> io::Result<()> {
        let mut linha = serde_json::to_vec(r)?;
        if linha.len() > MAX_MENSAGEM {
            linha = serde_json::to_vec(&Resposta::Erro("Resposta grande demais.".into()))?;
        }
        linha.push(b'\n');
        self.escrever(&linha)
    }

    /// Informada pelo Windows, nao pelo cliente.
    fn sessao(&self) -> Option<u32> {
        let mut s = 0;
        // SAFETY: pipe conectado; saida local.
        (unsafe { GetNamedPipeClientSessionId(self.pipe.valor(), &mut s) } != 0).then_some(s)
    }

    fn atender(&self, tratador: &(dyn Fn(Pedido, Option<u32>) -> Resposta + Send + Sync)) -> io::Result<()> {
        let sessao = self.sessao();
        let mut area = vec![0u8; AREA];
        let mut acumulado: Vec<u8> = Vec::new();
        let mut varrido = 0;
        loop {
            let fim = acumulado[varrido..].iter().position(|&b| b == b'\n').map(|p| varrido + p);
            if fim.unwrap_or(acumulado.len()) > MAX_MENSAGEM {
                self.responder(&Resposta::Erro("Mensagem grande demais.".into()))?;
                return self.escoar(&mut area);
            }
            if let Some(fim) = fim {
                let resposta = match serde_json::from_slice::<Pedido>(&acumulado[..fim]) {
                    Ok(p) => catch_unwind(AssertUnwindSafe(|| tratador(p, sessao))).unwrap_or_else(|_| Resposta::Erro("Falha interna do serviço.".into())),
                    Err(_) => Resposta::Erro("Pedido inválido.".into()),
                };
                acumulado.drain(..=fim);
                acumulado.shrink_to(AREA);
                varrido = 0;
                self.responder(&resposta)?;
                *trancar(&self.ultimo_uso) = Instant::now();
                continue;
            }
            varrido = acumulado.len();
            match self.ler(&mut area, None)? {
                0 => return Ok(()),
                n => acumulado.extend_from_slice(&area[..n]),
            }
        }
    }

    /// Descarta o resto da mensagem gigante por um instante: desconectar ja apagaria a resposta antes de ser lida.
    fn escoar(&self, area: &mut [u8]) -> io::Result<()> {
        let limite = Instant::now() + Duration::from_secs(1);
        loop {
            let resta = limite.saturating_duration_since(Instant::now());
            if resta.is_zero() || self.ler(area, Some(resta))? == 0 {
                return Ok(());
            }
        }
    }

    fn desconectar(&self) {
        // SAFETY: handle valido e sem operacoes pendentes.
        unsafe { DisconnectNamedPipe(self.pipe.valor()) };
        // Um pedido para ceder que chegou tarde nao pode derrubar o proximo cliente.
        self.ceder.esperar(Some(Duration::ZERO));
    }

    fn devolver(self: &Arc<Self>, comum: &Comum) {
        self.desconectar();
        trancar(&comum.livres).push(self.clone());
        comum.devolvida.sinalizar();
    }
}

/// O que um programa mal-intencionado faria para receber clientes no lugar do servico.
#[cfg(test)]
pub fn criar_outra_ponta(nome: &str) -> io::Result<()> {
    Instancia::criar(&utf16(nome), &Descritor::novo("D:(A;;GA;;;WD)")?, false, &Arc::new(Evento::novo(true)?)).map(|_| ())
}
