//! Servico do Windows.
use crate::erro::{Erro, Res};
use crate::seguranca::Descritor;
use crate::win::{de_largo, largo};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE, ERROR_SERVICE_NOT_ACTIVE, GetLastError};
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
use windows_sys::Win32::Storage::FileSystem::{DELETE, WRITE_DAC};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QUERY_SERVICE_CONFIGW,
    QueryServiceConfigW, QueryServiceStatusEx, SC_ACTION, SC_ACTION_RESTART, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE, SC_STATUS_PROCESS_INFO, SERVICE_AUTO_START,
    SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_FAILURE_ACTIONS, SERVICE_CONFIG_FAILURE_ACTIONS_FLAG,
    SERVICE_CONFIG_PRESHUTDOWN_INFO, SERVICE_CONTROL_STOP, SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DEMAND_START, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL,
    SERVICE_FAILURE_ACTIONS_FLAG, SERVICE_FAILURE_ACTIONSW, SERVICE_PRESHUTDOWN_INFO, SERVICE_QUERY_CONFIG, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START, SERVICE_STATUS,
    SERVICE_STATUS_PROCESS, SERVICE_STOP, SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS, SetServiceObjectSecurity, StartServiceW,
};

pub const NOME: &str = "MatizServico";
pub const TITULO: &str = "Matiz - Controle de iluminação";
const DESCRICAO: &str = "Controla a iluminação RGB deste computador para o Matiz. Sem ele, as luzes deixam de obedecer ao aplicativo.";

/// SYSTEM e Administradores: total (o proprio servico, que e SYSTEM, muda o seu tipo de inicio).
/// Usuario interativo: consultar (CC LC SW LO), INICIAR (RP) e ler permissoes (RC). Nao pode parar (WP), pausar (DT),
/// reconfigurar (DC) nem mandar comandos proprios (CR). Servicos: so consultar.
pub const PERMISSOES: &str = "D:(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPLORC;;;IU)(A;;CCLCSWLORC;;;SU)";

struct Alca(SC_HANDLE);

impl Drop for Alca {
    fn drop(&mut self) {
        // SAFETY: aberta por esta estrutura e fechada uma unica vez.
        unsafe { CloseServiceHandle(self.0) };
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Linha de comando completa, com aspas.
    pub comando: String,
    pub automatico: bool,
}

pub fn linha_de_comando(exe: &Path) -> String {
    format!("\"{}\"", exe.display())
}

impl Config {
    pub fn executavel(&self) -> PathBuf {
        let c = self.comando.trim();
        match c.strip_prefix('"').and_then(|r| r.split_once('"')) {
            Some((exe, _)) => exe.into(),
            None => c.into(),
        }
    }
}

fn gerente(acesso: u32) -> Res<Alca> {
    // SAFETY: nulos significam este computador e o banco padrao.
    let h = unsafe { OpenSCManagerW(null(), null(), acesso) };
    if h.is_null() { Err(Erro::windows("Não foi possível acessar os serviços do Windows.")) } else { Ok(Alca(h)) }
}

/// `None` = o servico nao existe.
fn abrir(nome: &str, acesso: u32) -> Res<Option<Alca>> {
    let g = gerente(SC_MANAGER_CONNECT)?;
    // SAFETY: gerente aberto e texto terminado em zero; GetLastError e lido logo depois da falha.
    unsafe {
        let h = OpenServiceW(g.0, largo(nome).as_ptr(), acesso);
        if !h.is_null() {
            return Ok(Some(Alca(h)));
        }
        match GetLastError() {
            ERROR_SERVICE_DOES_NOT_EXIST => Ok(None),
            e => Err(Erro::codigo(format!("Não foi possível abrir o serviço {nome}."), e)),
        }
    }
}

pub fn consultar(nome: &str) -> Res<Option<Config>> {
    let Some(s) = abrir(nome, SERVICE_QUERY_CONFIG)? else { return Ok(None) };
    // Alinhado como a estrutura exige; 8 KiB e o maximo documentado.
    let mut b = vec![0u64; 1024];
    let mut n = 0;
    // SAFETY: o tamanho informado e o do vetor, e os textos apontam para dentro dele.
    unsafe {
        if QueryServiceConfigW(s.0, b.as_mut_ptr().cast(), (b.len() * 8) as u32, &mut n) == 0 {
            return Err(Erro::windows(format!("Não foi possível consultar o serviço {nome}.")));
        }
        let c = &*b.as_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        Ok(Some(Config { comando: de_largo(c.lpBinaryPathName), automatico: c.dwStartType == SERVICE_AUTO_START }))
    }
}

fn situacao(s: &Alca) -> Res<SERVICE_STATUS_PROCESS> {
    let mut n = 0;
    // SAFETY: estrutura simples do tamanho informado.
    unsafe {
        let mut p: SERVICE_STATUS_PROCESS = std::mem::zeroed();
        match QueryServiceStatusEx(s.0, SC_STATUS_PROCESS_INFO, (&raw mut p).cast(), size_of::<SERVICE_STATUS_PROCESS>() as u32, &mut n) {
            0 => Err(Erro::windows("Não foi possível consultar o serviço.")),
            _ => Ok(p),
        }
    }
}

pub fn rodando(nome: &str) -> bool {
    abrir(nome, SERVICE_QUERY_STATUS).ok().flatten().and_then(|s| situacao(&s).ok()).is_some_and(|p| p.dwCurrentState != SERVICE_STOPPED)
}

/// Para e espera. Devolve se estava ligado.
pub fn parar() -> Res<bool> {
    let Some(s) = abrir(NOME, SERVICE_STOP | SERVICE_QUERY_STATUS)? else { return Ok(false) };
    if situacao(&s)?.dwCurrentState == SERVICE_STOPPED {
        return Ok(false);
    }
    let limite = Instant::now() + Duration::from_secs(25);
    loop {
        let estado = situacao(&s)?.dwCurrentState;
        if estado == SERVICE_STOPPED {
            return Ok(true);
        }
        if Instant::now() > limite {
            return Err(Erro::com("O serviço do Matiz não parou a tempo. Reinicie o computador e tente de novo.", format!("estado {estado}")));
        }
        if estado != SERVICE_STOP_PENDING {
            // SAFETY: servico aberto com SERVICE_STOP. Enquanto ele ainda liga, recusa o pedido: por isso repete.
            unsafe {
                let mut st: SERVICE_STATUS = std::mem::zeroed();
                if ControlService(s.0, SERVICE_CONTROL_STOP, &mut st) == 0 && GetLastError() == ERROR_SERVICE_NOT_ACTIVE {
                    return Ok(true);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// Cria ou atualiza o servico com todas as configuracoes.
pub fn instalar(config: &Config) -> Res<()> {
    let inicio = if config.automatico { SERVICE_AUTO_START } else { SERVICE_DEMAND_START };
    // SERVICE_START e exigido pelo Windows para gravar acoes de falha que reiniciam o servico.
    let acesso = SERVICE_CHANGE_CONFIG | SERVICE_QUERY_CONFIG | SERVICE_START | WRITE_DAC;
    let (comando, titulo, conta) = (largo(&config.comando), largo(TITULO), largo("LocalSystem"));
    let s = match abrir(NOME, acesso)? {
        Some(s) => {
            // SAFETY: servico aberto com SERVICE_CHANGE_CONFIG; nulos mantem o valor atual.
            let ok = unsafe {
                ChangeServiceConfigW(
                    s.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    inicio,
                    SERVICE_ERROR_NORMAL,
                    comando.as_ptr(),
                    null(),
                    null_mut(),
                    null(),
                    conta.as_ptr(),
                    null(),
                    titulo.as_ptr(),
                )
            };
            if ok == 0 {
                return Err(falha_de_criacao("Não foi possível atualizar o serviço do Matiz."));
            }
            s
        }
        None => {
            let g = gerente(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
            // SAFETY: textos terminados em zero; nulos significam sem grupo, dependencia nem senha.
            let h = unsafe {
                CreateServiceW(
                    g.0,
                    largo(NOME).as_ptr(),
                    titulo.as_ptr(),
                    acesso,
                    SERVICE_WIN32_OWN_PROCESS,
                    inicio,
                    SERVICE_ERROR_NORMAL,
                    comando.as_ptr(),
                    null(),
                    null_mut(),
                    null(),
                    conta.as_ptr(),
                    null(),
                )
            };
            if h.is_null() {
                return Err(falha_de_criacao("Não foi possível criar o serviço do Matiz."));
            }
            Alca(h)
        }
    };
    ajustar(&s)
}

fn falha_de_criacao(texto: &str) -> Erro {
    // SAFETY: so le o codigo do ultimo erro desta thread.
    match unsafe { GetLastError() } {
        e @ ERROR_SERVICE_MARKED_FOR_DELETE => Erro::codigo("O Windows ainda está removendo o serviço antigo do Matiz. Reinicie o computador e instale de novo.", e),
        e => Erro::codigo(texto, e),
    }
}

fn ajustar(s: &Alca) -> Res<()> {
    let mut texto = largo(DESCRICAO);
    let mut acoes = [5_000, 30_000, 30_000].map(|atraso| SC_ACTION { Type: SC_ACTION_RESTART, Delay: atraso });
    let descricao = SERVICE_DESCRIPTIONW { lpDescription: texto.as_mut_ptr() };
    let falhas = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 24 * 60 * 60,
        lpRebootMsg: null_mut(),
        lpCommand: null_mut(),
        cActions: acoes.len() as u32,
        lpsaActions: acoes.as_mut_ptr(),
    };
    // So reinicia quando o processo cai; uma parada normal com codigo de erro nao conta.
    let so_queda = SERVICE_FAILURE_ACTIONS_FLAG { fFailureActionsOnNonCrashFailures: 0 };
    let desligamento = SERVICE_PRESHUTDOWN_INFO { dwPreshutdownTimeout: 4_000 };
    let sem_atraso = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: 0 };
    let itens: [(u32, *const core::ffi::c_void); 5] = [
        (SERVICE_CONFIG_DESCRIPTION, (&raw const descricao).cast()),
        (SERVICE_CONFIG_FAILURE_ACTIONS, (&raw const falhas).cast()),
        (SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, (&raw const so_queda).cast()),
        (SERVICE_CONFIG_PRESHUTDOWN_INFO, (&raw const desligamento).cast()),
        (SERVICE_CONFIG_DELAYED_AUTO_START_INFO, (&raw const sem_atraso).cast()),
    ];
    for (nivel, dados) in itens {
        // SAFETY: cada ponteiro aponta para a estrutura que o nivel pede, viva ate o fim da funcao.
        if unsafe { ChangeServiceConfig2W(s.0, nivel, dados) } == 0 {
            return Err(Erro::com("Não foi possível configurar o serviço do Matiz.", format!("item {nivel}: {}", std::io::Error::last_os_error())));
        }
    }
    let d = Descritor::de_sddl(PERMISSOES)?;
    // SAFETY: servico aberto com WRITE_DAC e descritor vivo durante a chamada.
    match unsafe { SetServiceObjectSecurity(s.0, DACL_SECURITY_INFORMATION, d.ponteiro()) } {
        0 => Err(Erro::windows("Não foi possível proteger o serviço do Matiz.")),
        _ => Ok(()),
    }
}

/// Liga e espera ele responder que esta rodando.
pub fn iniciar() -> Res<()> {
    let Some(s) = abrir(NOME, SERVICE_START | SERVICE_QUERY_STATUS)? else { return Err(Erro::novo("O serviço do Matiz não existe.")) };
    if situacao(&s)?.dwCurrentState == SERVICE_RUNNING {
        return Ok(());
    }
    // SAFETY: servico aberto com SERVICE_START, sem argumentos.
    if unsafe { StartServiceW(s.0, 0, null()) } == 0 {
        return Err(Erro::windows("O serviço do Matiz não ligou."));
    }
    let limite = Instant::now() + Duration::from_secs(30);
    let mut estavel: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_millis(150));
        let p = situacao(&s)?;
        match p.dwCurrentState {
            // O servico se declara ligado antes de carregar tudo: so vale se continuar de pe.
            SERVICE_RUNNING if estavel.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(1500) => return Ok(()),
            SERVICE_RUNNING => {}
            SERVICE_STOPPED => {
                let codigo = format!("código {} / {}", p.dwWin32ExitCode, p.dwServiceSpecificExitCode);
                return Err(Erro::com("O serviço do Matiz ligou e fechou logo em seguida.", codigo));
            }
            e if Instant::now() > limite => return Err(Erro::com("O serviço do Matiz demorou demais para ligar.", format!("estado {e}"))),
            _ => {}
        }
    }
}

/// Remover o que nao existe e sucesso.
pub fn remover() -> Res<()> {
    let Some(s) = abrir(NOME, DELETE)? else { return Ok(()) };
    // SAFETY: servico aberto com DELETE.
    unsafe {
        if DeleteService(s.0) == 0 && GetLastError() != ERROR_SERVICE_MARKED_FOR_DELETE {
            return Err(Erro::windows("Não foi possível remover o serviço do Matiz."));
        }
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn caminho_com_aspas() {
        let exe = Path::new(r"D:\Meus Programas\Matiz\programa\MatizServico.exe");
        let c = Config { comando: linha_de_comando(exe), automatico: true };
        assert_eq!(c.comando, r#""D:\Meus Programas\Matiz\programa\MatizServico.exe""#);
        assert_eq!(c.executavel(), exe);
        assert_eq!(Config { comando: r"C:\x\y.exe".into(), automatico: false }.executavel(), Path::new(r"C:\x\y.exe"));
    }

    #[test]
    fn usuario_comum_so_consulta_e_inicia() {
        let lista = Descritor::de_sddl(PERMISSOES).unwrap().permissoes().unwrap();
        let de = |sid: &str| lista.iter().filter(|p| p.sid == sid).fold(0, |a, p| a | p.mascara);
        let interativo = de("S-1-5-4");
        assert_ne!(interativo & SERVICE_START, 0);
        assert_ne!(interativo & SERVICE_QUERY_STATUS, 0);
        // Parar, pausar 0x40, reconfigurar, comando proprio 0x100, apagar, trocar permissoes ou dono 0x80000.
        for proibido in [SERVICE_STOP, 0x40, SERVICE_CHANGE_CONFIG, 0x100, DELETE, WRITE_DAC, 0x80000] {
            assert_eq!(interativo & proibido, 0, "{proibido:#x}");
            assert_eq!(de("S-1-5-6") & proibido, 0, "{proibido:#x}");
        }
        assert_eq!(de("S-1-5-18"), 0xF01FF);
        assert_eq!(de("S-1-5-32-544"), 0xF01FF);
        assert_eq!(lista.len(), 4, "ninguem alem dos quatro");
    }

    #[test]
    fn consulta_servicos_reais_sem_alterar() {
        assert_eq!(consultar("MatizServicoQueNaoExiste").unwrap(), None);
        assert!(!rodando("MatizServicoQueNaoExiste"));
        let log = consultar("EventLog").unwrap().unwrap();
        assert!(log.automatico && log.comando.to_lowercase().contains("svchost"), "{log:?}");
        assert!(rodando("EventLog"));
    }
}
