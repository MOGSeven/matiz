//! Camada fina sobre o Win32: handles com RAII, eventos, espera precisa e utilidades comuns.
use std::io;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, SYSTEMTIME, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateWaitableTimerExW, GetCurrentProcess, OpenProcessToken, SetEvent, SetWaitableTimer, WaitForMultipleObjects, WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE,
    TIMER_ALL_ACCESS,
};

/// Um panico em outra thread nao invalida os dados guardados aqui; seguir e melhor que derrubar o servico.
pub fn trancar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn utf16(texto: &str) -> Vec<u16> {
    texto.encode_utf16().chain([0]).collect()
}

/// Sem passar por UTF-8: um caminho do Windows pode nao ser texto valido.
pub fn utf16_do_caminho(p: &std::path::Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

/// "C:\Windows\System32", perguntado ao Windows: uma variavel de ambiente poderia ter sido trocada.
pub fn pasta_do_sistema() -> io::Result<std::path::PathBuf> {
    let mut area = [0u16; 260];
    // SAFETY: area do tamanho informado.
    let n = unsafe { GetSystemDirectoryW(area.as_mut_ptr(), area.len() as u32) } as usize;
    if n == 0 || n >= area.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(String::from_utf16_lossy(&area[..n]).into())
}

pub struct Alca(HANDLE);

// SAFETY: um HANDLE do kernel pode ser usado e fechado de qualquer thread.
unsafe impl Send for Alca {}
unsafe impl Sync for Alca {}

impl Alca {
    /// Assume a posse de `h`.
    pub fn nova(h: HANDLE) -> Self {
        Self(h)
    }

    pub fn valor(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Alca {
    fn drop(&mut self) {
        // SAFETY: handle valido e de posse exclusiva deste objeto.
        unsafe { CloseHandle(self.0) };
    }
}

pub struct Evento(Alca);

impl Evento {
    /// `manual`: continua sinalizado ate o fim (encerramento); senao acorda uma espera por sinal.
    pub fn novo(manual: bool) -> io::Result<Self> {
        // SAFETY: ponteiros nulos sao permitidos (sem nome, seguranca padrao).
        let h = unsafe { CreateEventW(std::ptr::null(), manual as i32, 0, std::ptr::null()) };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(Alca::nova(h)))
    }

    pub fn sinalizar(&self) {
        // SAFETY: handle valido enquanto `self` existir.
        unsafe { SetEvent(self.valor()) };
    }

    pub fn valor(&self) -> HANDLE {
        self.0.valor()
    }

    /// Verdadeiro se foi sinalizado dentro do prazo. `None` espera para sempre.
    pub fn esperar(&self, prazo: Option<Duration>) -> bool {
        // SAFETY: handle valido enquanto `self` existir.
        unsafe { WaitForSingleObject(self.valor(), milissegundos(prazo)) == WAIT_OBJECT_0 }
    }
}

/// Arredonda para cima: acordar antes da hora faria a thread girar ate o prazo.
pub fn milissegundos(prazo: Option<Duration>) -> u32 {
    prazo.map_or(INFINITE, |d| d.as_micros().div_ceil(1000).min(u128::from(INFINITE - 1)) as u32)
}

/// Espera por qualquer um dos handles; devolve o indice ou `None` no fim do prazo.
pub fn esperar_qualquer(handles: &[HANDLE], prazo: Option<Duration>) -> Option<usize> {
    // SAFETY: o vetor e valido durante a chamada e os donos dos handles estao vivos em quem chama.
    let r = unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, milissegundos(prazo)) };
    let i = r.wrapping_sub(WAIT_OBJECT_0) as usize;
    (i < handles.len()).then_some(i)
}

/// Temporizador de alta resolucao: precisao de ~0,5 ms sem mudar o relogio global do Windows.
pub struct Temporizador(Option<Alca>);

impl Temporizador {
    /// Acima disto a precisao comum do sistema (~15 ms) basta e o temporizador so custaria energia.
    const FINO: Duration = Duration::from_millis(80);

    pub fn novo() -> Self {
        let criar = |opcoes| {
            // SAFETY: ponteiros nulos sao permitidos.
            let h = unsafe { CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), opcoes, TIMER_ALL_ACCESS) };
            (!h.is_null()).then(|| Alca::nova(h))
        };
        // Windows anterior ao 10 1803 nao conhece a opcao de alta resolucao.
        Self(criar(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION).or_else(|| criar(0)))
    }

    /// Dorme ate `ate` ou ate o evento ser sinalizado. `None` = so o evento acorda.
    pub fn esperar(&self, evento: &Evento, ate: Option<Instant>) {
        let Some(ate) = ate else {
            evento.esperar(None);
            return;
        };
        let falta = ate.saturating_duration_since(Instant::now());
        if falta.is_zero() {
            return;
        }
        if let Some(t) = self.0.as_ref().filter(|_| falta < Self::FINO) {
            let relativo = -(falta.as_nanos().div_ceil(100) as i64);
            // SAFETY: handle valido; `relativo` vive durante a chamada; sem rotina de conclusao.
            if unsafe { SetWaitableTimer(t.valor(), &relativo, 0, None, std::ptr::null(), 0) } != 0 {
                esperar_qualquer(&[evento.valor(), t.valor()], Some(falta + Duration::from_millis(50)));
                return;
            }
        }
        evento.esperar(Some(falta));
    }
}

/// SID do usuario deste processo, em texto ("S-1-5-...").
pub fn sid_do_usuario() -> io::Result<String> {
    let mut h: HANDLE = std::ptr::null_mut();
    // SAFETY: `h` recebe o handle, que passa a ser de `token`.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut h) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = Alca::nova(h);
    // u64 garante o alinhamento de TOKEN_USER; 256 bytes cobrem o maior SID possivel (68) com folga.
    let mut area = [0u64; 32];
    let mut usado = 0;
    // SAFETY: a area e gravavel e o tamanho informado e o real.
    if unsafe { GetTokenInformation(token.valor(), TokenUser, area.as_mut_ptr().cast(), size_of_val(&area) as u32, &mut usado) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut texto = std::ptr::null_mut();
    // SAFETY: GetTokenInformation preencheu um TOKEN_USER cujo SID aponta para dentro de `area`.
    if unsafe { ConvertSidToStringSidW((*area.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut texto) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `texto` e UTF-16 terminado em zero, alocado pelo sistema e liberado uma unica vez.
    unsafe {
        let tamanho = (0..).take_while(|&i| *texto.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(texto, tamanho));
        LocalFree(texto.cast());
        Ok(s)
    }
}

// Declarada aqui porque o Cargo.toml do servico nao liga Win32_System_SystemInformation.
#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(saida: *mut SYSTEMTIME);
    fn GetSystemDirectoryW(saida: *mut u16, tamanho: u32) -> u32;
}

fn agora_local() -> SYSTEMTIME {
    let mut t = SYSTEMTIME::default();
    // SAFETY: ponteiro valido para escrita.
    unsafe { GetLocalTime(&mut t) };
    t
}

/// "2026-01-31 08:05:09"
pub fn data_hora() -> String {
    let t = agora_local();
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// "20260131-080509-123", para nomes de arquivo.
pub fn carimbo() -> String {
    let t = agora_local();
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds)
}

#[cfg(test)]
pub mod testes {
    use super::*;

    /// Pasta temporaria apagada no fim do teste.
    pub struct Pasta(pub std::path::PathBuf);

    impl Pasta {
        pub fn nova(nome: &str) -> Self {
            let p = std::env::temp_dir().join(format!("matiz-teste-{}-{nome}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }

    impl Drop for Pasta {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn temporizador_acorda_no_prazo_ou_no_sinal() {
        let (t, e) = (Temporizador::novo(), Evento::novo(false).unwrap());
        let inicio = Instant::now();
        t.esperar(&e, Some(inicio + Duration::from_millis(20)));
        let d = inicio.elapsed();
        assert!(d >= Duration::from_millis(19) && d < Duration::from_millis(60), "{d:?}");
        e.sinalizar();
        let inicio = Instant::now();
        t.esperar(&e, None);
        t.esperar(&e, Some(inicio));
        assert!(inicio.elapsed() < Duration::from_millis(20));
    }

    #[test]
    fn sid_e_datas() {
        assert!(sid_do_usuario().unwrap().starts_with("S-1-"));
        assert_eq!(data_hora().len(), 19);
        assert_eq!(carimbo().len(), 19);
    }
}
