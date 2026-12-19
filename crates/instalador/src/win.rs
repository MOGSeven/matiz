//! Pequenas pontes com o Windows: textos, arquivos, processos e privilegios.
use crate::erro::{Contexto, Erro, Res};
use crate::pasta::dentro_de;
use std::ffi::OsStr;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, LUID, WAIT_OBJECT_0};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION, TOKEN_PRIVILEGES,
    TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE, SetConsoleOutputCP};
use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetWindowsDirectoryW};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, EnumWindows, GetWindowThreadProcessId, MB_ICONINFORMATION, MessageBoxW, PostMessageW, WM_CLOSE};

pub fn largo(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Converte um texto UTF-16 terminado em zero.
///
/// # Safety
/// `p` precisa ser nulo ou apontar para um texto valido terminado em zero.
pub unsafe fn de_largo(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    // SAFETY: garantido por quem chama; a leitura para no zero final.
    unsafe {
        let n = (0..).take_while(|i| *p.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

/// Assume a posse de um handle; nulo e INVALID_HANDLE_VALUE viram erro.
pub fn posse(h: HANDLE, texto: &str) -> Res<OwnedHandle> {
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return Err(Erro::windows(texto));
    }
    // SAFETY: o handle acabou de ser criado por quem chama e ninguem mais o fecha.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

pub fn pasta_do_windows() -> PathBuf {
    let mut b = [0u16; 260];
    // SAFETY: o tamanho informado e o do vetor.
    let n = unsafe { GetWindowsDirectoryW(b.as_mut_ptr(), b.len() as u32) } as usize;
    if n == 0 || n >= b.len() {
        return PathBuf::from(r"C:\Windows");
    }
    std::ffi::OsString::from_wide(&b[..n]).into()
}

/// `AAAA-MM-DD HH:MM:SS` no horario local.
pub fn agora() -> String {
    // SAFETY: estrutura simples preenchida pelo sistema.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Sufixo que nao se repete entre execucoes nem dentro da mesma.
pub fn unico() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    format!("{:x}-{:x}-{:x}", std::process::id(), t, N.fetch_add(1, Ordering::Relaxed))
}

pub fn e_desvio(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

pub fn token_elevado(token: HANDLE) -> bool {
    let (mut e, mut n) = (TOKEN_ELEVATION { TokenIsElevated: 1 }, 0);
    // SAFETY: estrutura do tamanho informado; em caso de falha fica o valor inicial (elevado), o lado cauteloso.
    unsafe { GetTokenInformation(token, TokenElevation, (&raw mut e).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut n) };
    e.TokenIsElevated != 0
}

fn token_proprio(acesso: u32) -> Res<OwnedHandle> {
    let mut h = null_mut();
    // SAFETY: GetCurrentProcess devolve um pseudo-handle valido; `h` recebe um handle novo.
    unsafe { OpenProcessToken(GetCurrentProcess(), acesso, &mut h) };
    posse(h, "Não foi possível consultar as permissões deste programa.")
}

pub fn elevado() -> bool {
    token_proprio(TOKEN_QUERY).is_ok_and(|t| token_elevado(t.as_raw_handle()))
}

/// Ativa privilegios que o administrador ja tem, mas que nascem desligados. Falhar aqui nao e fatal:
/// se um deles fizer falta, a operacao que depende dele falha com a propria mensagem.
pub fn ativar_privilegios(nomes: &[&str]) {
    let Ok(token) = token_proprio(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY) else { return };
    for nome in nomes {
        let mut luid = LUID { LowPart: 0, HighPart: 0 };
        // SAFETY: texto terminado em zero e estruturas locais validas durante as chamadas.
        unsafe {
            if LookupPrivilegeValueW(null(), largo(nome).as_ptr(), &mut luid) != 0 {
                let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }] };
                AdjustTokenPrivileges(token.as_raw_handle(), 0, &p, 0, null_mut(), null_mut());
            }
        }
    }
}

pub fn abrir_processo(pid: u32, acesso: u32) -> Option<OwnedHandle> {
    // SAFETY: devolve nulo em caso de falha, tratado por `posse`.
    posse(unsafe { OpenProcess(acesso, 0, pid) }, "").ok()
}

pub fn caminho_do_processo(p: &OwnedHandle) -> Option<PathBuf> {
    let mut b = vec![0u16; 1024];
    let mut n = b.len() as u32;
    // SAFETY: `n` informa o tamanho do vetor e recebe o usado.
    let ok = unsafe { QueryFullProcessImageNameW(p.as_raw_handle(), 0, b.as_mut_ptr(), &mut n) } != 0;
    ok.then(|| std::ffi::OsString::from_wide(&b[..n as usize]).into())
}

/// Todos os processos: (pid, nome do executavel).
pub fn processos() -> Vec<(u32, String)> {
    // SAFETY: a fotografia e fechada pelo OwnedHandle; dwSize e preenchido como a API exige.
    unsafe {
        let Ok(foto) = posse(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0), "") else { return vec![] };
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut lista = Vec::new();
        let mut tem = Process32FirstW(foto.as_raw_handle(), &mut p);
        while tem != 0 {
            let fim = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(p.szExeFile.len());
            lista.push((p.th32ProcessID, String::from_utf16_lossy(&p.szExeFile[..fim])));
            tem = Process32NextW(foto.as_raw_handle(), &mut p);
        }
        lista
    }
}

/// Um processo do Matiz aberto, com o bastante para reabri-lo depois.
#[derive(Clone, Debug, PartialEq)]
pub struct Aberto {
    pub caminho: PathBuf,
    pub sessao: u32,
    /// `None` quando o Windows nao deixou ler. Vem do usuario: serve so para escolher o que reabrir.
    pub comando: Option<String>,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(processo: HANDLE, classe: i32, dados: *mut core::ffi::c_void, tamanho: u32, usado: *mut u32) -> i32;
}

/// Linha de comando de outro processo. Funciona entre sessoes, onde nao da para reconhecer um programa pelas janelas.
fn linha_de_comando(p: &OwnedHandle) -> Option<String> {
    // ProcessCommandLineInformation (Windows 8.1+): um UNICODE_STRING seguido do texto, no mesmo bloco.
    const CLASSE: i32 = 60;
    let mut b = vec![0u64; 8192 + 8];
    let mut n = 0;
    // SAFETY: bloco alinhado do tamanho informado.
    let r = unsafe { NtQueryInformationProcess(p.as_raw_handle(), CLASSE, b.as_mut_ptr().cast(), (b.len() * 8) as u32, &mut n) };
    if r < 0 {
        return None;
    }
    // UNICODE_STRING em 64 bits: tamanho em bytes (u16), capacidade (u16), folga e ponteiro. O texto vem logo depois.
    let unidades = (b[0] & 0xFFFF) as usize / 2;
    let textos = b[2..].iter().flat_map(|v| [*v as u16, (v >> 16) as u16, (v >> 32) as u16, (v >> 48) as u16]);
    let texto: Vec<u16> = textos.take(unidades).collect();
    Some(String::from_utf16_lossy(&texto))
}

pub fn sessao_do_processo(pid: u32) -> Option<u32> {
    let mut s = 0;
    // SAFETY: saida local.
    (unsafe { ProcessIdToSessionId(pid, &mut s) } != 0).then_some(s)
}

/// O que esta aberto em `pasta`, sem fechar nada.
pub fn abertos_em(pasta: &Path) -> Vec<Aberto> {
    processos_em(pasta)
        .into_iter()
        .map(|(pid, caminho, h)| Aberto { caminho, sessao: sessao_do_processo(pid).unwrap_or(0), comando: linha_de_comando(&h) })
        .collect()
}

/// Processos cujo executavel esta dentro de `pasta`, menos este. O handle evita confundir um pid reaproveitado.
fn processos_em(pasta: &Path) -> Vec<(u32, PathBuf, OwnedHandle)> {
    processos()
        .into_iter()
        .filter(|(pid, _)| *pid != std::process::id() && *pid > 4)
        .filter_map(|(pid, _)| {
            let h = abrir_processo(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_TERMINATE)?;
            let caminho = caminho_do_processo(&h)?;
            dentro_de(&caminho, pasta).then_some((pid, caminho, h))
        })
        .collect()
}

fn terminou(h: &OwnedHandle, espera: Duration) -> bool {
    // SAFETY: handle valido com direito SYNCHRONIZE.
    unsafe { WaitForSingleObject(h.as_raw_handle(), espera.as_millis() as u32) == WAIT_OBJECT_0 }
}

/// Pede para fechar e, se nao fecharem em 3 s, encerra. Devolve os caminhos encerrados.
pub fn fechar_processos_em(pasta: &Path) -> Res<Vec<PathBuf>> {
    fechar_so(pasta, |_| true)
}

pub fn fechar_so(pasta: &Path, quais: impl Fn(&Path) -> bool) -> Res<Vec<PathBuf>> {
    let mut abertos = processos_em(pasta);
    abertos.retain(|p| quais(&p.1));
    if abertos.is_empty() {
        return Ok(vec![]);
    }
    let pids: Vec<u32> = abertos.iter().map(|p| p.0).collect();
    // SAFETY: a lista vive durante toda a enumeracao, que e sincrona.
    unsafe { EnumWindows(Some(fechar_janela), &raw const pids as LPARAM) };
    let limite = Instant::now() + Duration::from_secs(3);
    let minha = sessao_do_processo(std::process::id());
    let mut fechados = Vec::new();
    for (pid, caminho, h) in abertos {
        // O pedido de fechar nao atravessa sessoes: esperar por uma resposta de la seria so atraso.
        let espera = if sessao_do_processo(pid) == minha { limite.saturating_duration_since(Instant::now()) } else { Duration::ZERO };
        if !terminou(&h, espera) {
            // SAFETY: handle aberto com PROCESS_TERMINATE e ja conferido pelo caminho.
            unsafe { TerminateProcess(h.as_raw_handle(), 1) };
            if !terminou(&h, Duration::from_secs(5)) {
                return Err(Erro::com("O Matiz está aberto e não quis fechar. Feche-o pelo ícone perto do relógio e tente de novo.", caminho.display()));
            }
        }
        fechados.push(caminho);
    }
    Ok(fechados)
}

unsafe extern "system" fn fechar_janela(janela: HWND, pids: LPARAM) -> i32 {
    // SAFETY: `pids` e o ponteiro passado por `fechar_processos_em`, vivo durante a enumeracao.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(janela, &mut pid);
        if (*(pids as *const Vec<u32>)).contains(&pid) {
            PostMessageW(janela, WM_CLOSE, 0, 0);
        }
    }
    1
}

/// Antivirus e indexador costumam segurar arquivo recem-criado por instantes: insiste por ate 5 s.
pub fn insistir<T>(mut f: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let limite = Instant::now() + Duration::from_secs(5);
    loop {
        match f() {
            // 5 = acesso negado, 32 = em uso, 33 = trecho travado, 145 = pasta ainda nao vazia.
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33 | 145)) && Instant::now() < limite => std::thread::sleep(Duration::from_millis(150)),
            r => return r,
        }
    }
}

pub fn renomear(de: &Path, para: &Path) -> Res<()> {
    insistir(|| std::fs::rename(de, para)).contexto(format!("Não foi possível mover {}. Feche programas ou janelas que estejam usando essa pasta.", de.display()))
}

/// DLLs so de System32, privilegios de administrador ligados e pasta de trabalho fora de qualquer lugar a apagar.
pub fn preparar_processo() {
    // SAFETY: sem ponteiros.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    // SeRestore e SeTakeOwnership permitem assumir uma pasta cujas permissoes excluam ate administradores.
    // Os tres ultimos so existem em SYSTEM e servem para abrir o Matiz na sessao do usuario.
    ativar_privilegios(&["SeRestorePrivilege", "SeTakeOwnershipPrivilege", "SeTcbPrivilege", "SeAssignPrimaryTokenPrivilege", "SeIncreaseQuotaPrivilege"]);
    let _ = std::env::set_current_dir(pasta_do_windows().join("System32"));
}

/// Mostra a saida dos modos sem janela no terminal de onde o programa foi chamado, se houver.
pub fn ligar_console() {
    // SAFETY: sem ponteiros; falha quando nao ha console, o que e normal.
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
            AttachConsole(ATTACH_PARENT_PROCESS);
        }
        SetConsoleOutputCP(65001);
    }
}

/// Verdadeiro se outro instalador ja esta aberto. Senao, reserva a vez ate este processo acabar.
pub fn outro_instalador() -> bool {
    static RESERVA: std::sync::OnceLock<OwnedHandle> = std::sync::OnceLock::new();
    // SAFETY: texto terminado em zero; GetLastError e lido logo depois.
    let (h, existia) = unsafe { (CreateMutexW(null(), 0, largo(r"Global\InstalarMatiz").as_ptr()), GetLastError() == ERROR_ALREADY_EXISTS) };
    // Um programa comum pode criar um mutex com este nome so para impedir atualizacoes: nesse caso o dono nao e
    // administrador (ou nem deixa abrir), e a reserva dele nao vale.
    let Ok(h) = posse(h, "") else { return false };
    let de_instalador = || crate::seguranca::Descritor::ler(h.as_raw_handle()).is_ok_and(|d| [crate::seguranca::SYSTEM, crate::seguranca::ADMINISTRADORES].contains(&d.dono().as_str()));
    if existia && de_instalador() {
        return true;
    }
    let _ = RESERVA.set(h);
    false
}

pub fn mensagem(texto: &str) {
    // SAFETY: textos terminados em zero, vivos durante a chamada.
    unsafe { MessageBoxW(null_mut(), largo(texto).as_ptr(), largo("Matiz").as_ptr(), MB_ICONINFORMATION) };
}

/// Pinta a barra de titulo da cor da janela (Windows 11; no 10 fica so o modo escuro).
pub fn escurecer_barra_de_titulo([r, g, b, _]: [u8; 4]) {
    unsafe extern "system" fn pintar(janela: HWND, cor: LPARAM) -> i32 {
        let (cor, escuro) = (cor as u32, 1i32);
        // SAFETY: janela desta thread; cada ponteiro tem o tamanho informado.
        unsafe {
            DwmSetWindowAttribute(janela, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const escuro).cast(), 4);
            DwmSetWindowAttribute(janela, DWMWA_CAPTION_COLOR as u32, (&raw const cor).cast(), 4);
        }
        1
    }
    let cor = u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16;
    // SAFETY: enumeracao sincrona das janelas desta thread.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(pintar), cor as LPARAM) };
}

pub fn apagar_ao_reiniciar(caminho: &Path) -> Res<()> {
    // SAFETY: texto terminado em zero; destino nulo significa apagar.
    match unsafe { MoveFileExW(largo(caminho).as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) } {
        0 => Err(Erro::windows(format!("Não foi possível agendar a remoção de {}.", caminho.display()))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn so_fecha_processo_da_pasta_indicada() {
        let pasta = std::env::temp_dir().join(format!("matiz-proc-{}", unico()));
        let (dentro, fora) = (pasta.join("programa"), pasta.join("programa2"));
        let ping = pasta_do_windows().join(r"System32\PING.EXE");
        let abrir = |onde: &Path| {
            std::fs::create_dir_all(onde).unwrap();
            std::fs::copy(&ping, onde.join("ping.exe")).unwrap();
            std::process::Command::new(onde.join("ping.exe")).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap()
        };
        let (mut a, mut b) = (abrir(&dentro), abrir(&fora));
        std::thread::sleep(Duration::from_millis(300));
        let fechados = fechar_processos_em(&dentro).unwrap();
        assert_eq!(fechados.len(), 1);
        assert!(a.try_wait().unwrap().is_some());
        assert!(b.try_wait().unwrap().is_none(), "processo de outra pasta continua aberto");
        b.kill().unwrap();
        b.wait().unwrap();
        // O desinstalador depende disto: um executavel em uso pode ser movido dentro do mesmo disco.
        insistir(|| std::fs::remove_dir_all(&pasta)).unwrap();
    }

    #[test]
    fn sabe_o_que_esta_aberto_e_com_que_argumentos() {
        let pasta = std::env::temp_dir().join(format!("matiz-aberto-{}", unico()));
        std::fs::create_dir_all(&pasta).unwrap();
        std::fs::copy(pasta_do_windows().join(r"System32\PING.EXE"), pasta.join("Matiz.exe")).unwrap();
        let mut p = std::process::Command::new(pasta.join("Matiz.exe")).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let a = abertos_em(&pasta);
        assert!(fechar_so(&pasta, |c| !c.ends_with("Matiz.exe")).unwrap().is_empty());
        assert!(p.try_wait().unwrap().is_none());
        p.kill().unwrap();
        p.wait().unwrap();
        insistir(|| std::fs::remove_dir_all(&pasta)).unwrap();
        assert_eq!(a.len(), 1);
        assert!(a[0].comando.as_ref().unwrap().ends_with("-n 60 127.0.0.1"), "{:?}", a[0]);
        assert_eq!(Some(a[0].sessao), sessao_do_processo(std::process::id()));
    }

    #[test]
    fn executavel_em_uso_pode_ser_movido_e_a_pasta_apagada() {
        let pasta = std::env::temp_dir().join(format!("matiz-mover-{}", unico()));
        let programa = pasta.join("programa");
        std::fs::create_dir_all(&programa).unwrap();
        let exe = programa.join("Desinstalar.exe");
        std::fs::copy(pasta_do_windows().join(r"System32\PING.EXE"), &exe).unwrap();
        let mut p = std::process::Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(std::fs::remove_file(&exe).is_err(), "em uso, nao da para apagar direto");
        std::fs::rename(&exe, pasta.join("fora.tmp")).unwrap();
        std::fs::remove_dir(&programa).unwrap();
        assert!(p.try_wait().unwrap().is_none());
        p.kill().unwrap();
        p.wait().unwrap();
        insistir(|| std::fs::remove_dir_all(&pasta)).unwrap();
    }

    #[test]
    fn este_processo_de_teste_nao_esta_elevado_ou_sabe_disso() {
        // Os testes rodam como usuario comum; se alguem os rodar elevado, a consulta precisa concordar com a API.
        assert_eq!(elevado(), token_proprio(TOKEN_QUERY).map(|t| token_elevado(t.as_raw_handle())).unwrap());
        assert_eq!(agora().len(), 19);
        assert_ne!(unico(), unico());
    }
}