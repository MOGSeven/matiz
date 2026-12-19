//! Integracao com o gerenciador de servicos do Windows.
use crate::fonte::Real;
use crate::motor::Motor;
use crate::registro::anotar;
use crate::win::{trancar, utf16, Evento};
use crate::{inicio, sessao};
use std::ffi::c_void;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use windows_sys::core::{GUID, PWSTR};
use windows_sys::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_FAILED_SERVICE_CONTROLLER_CONNECT, ERROR_SERVICE_SPECIFIC_ERROR, NO_ERROR};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW, SERVICE_ACCEPT_POWEREVENT, SERVICE_ACCEPT_PRESHUTDOWN, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE,
    SERVICE_CONTROL_POWEREVENT, SERVICE_CONTROL_PRESHUTDOWN, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STOPPED, SERVICE_STOP_PENDING,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
};
use windows_sys::Win32::System::Power::{RegisterPowerSettingNotification, UnregisterPowerSettingNotification, HPOWERNOTIFY, POWERBROADCAST_SETTING};
use windows_sys::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_SERVICE_HANDLE, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMECRITICAL, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE};

pub const NOME: &str = "MatizServico";

static PARAR: OnceLock<Evento> = OnceLock::new();
static MOTOR: OnceLock<Arc<Motor>> = OnceLock::new();
/// SERVICE_STATUS_HANDLE; zero ate o registro do controle.
static ALCA: AtomicUsize = AtomicUsize::new(0);
/// Registro do aviso de tela; zero = nenhum.
static AVISO_DE_TELA: Mutex<HPOWERNOTIFY> = Mutex::new(0);
/// GUID_CONSOLE_DISPLAY_STATE: 0 apagada, 1 acesa, 2 escurecida.
const ESTADO_DA_TELA: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
static ATUAL: Mutex<SERVICE_STATUS_CURRENT_STATE> = Mutex::new(SERVICE_RUNNING);

/// `Ok(false)` = nao foi o gerenciador de servicos que abriu este processo.
pub fn executar() -> io::Result<bool> {
    let mut nome = utf16(NOME);
    let tabela = [SERVICE_TABLE_ENTRYW { lpServiceName: nome.as_mut_ptr(), lpServiceProc: Some(principal) }, SERVICE_TABLE_ENTRYW::default()];
    // SAFETY: tabela terminada por entrada nula e viva ate o servico acabar.
    if unsafe { StartServiceCtrlDispatcherW(tabela.as_ptr()) } != 0 {
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(ERROR_FAILED_SERVICE_CONTROLLER_CONNECT as i32) {
        return Ok(false);
    }
    Err(e)
}

/// `None` repete o estado atual.
fn informar(novo: Option<SERVICE_STATUS_CURRENT_STATE>, falhou: bool) {
    // O cadeado evita que uma consulta do Windows reescreva "rodando" por cima de "parado".
    let mut atual = trancar(&ATUAL);
    let estado = novo.unwrap_or(*atual);
    *atual = estado;
    let s = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: estado,
        dwControlsAccepted: if estado == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_PRESHUTDOWN | SERVICE_ACCEPT_POWEREVENT } else { 0 },
        dwWin32ExitCode: if falhou { ERROR_SERVICE_SPECIFIC_ERROR } else { NO_ERROR },
        dwServiceSpecificExitCode: falhou.into(),
        dwCheckPoint: 0,
        dwWaitHint: if estado == SERVICE_STOP_PENDING { 5_000 } else { 0 },
    };
    // SAFETY: alca devolvida pelo sistema e valida ate o processo terminar.
    unsafe { SetServiceStatus(ALCA.load(Ordering::Acquire) as *mut c_void, &s) };
}

unsafe extern "system" fn principal(_: u32, _: *mut PWSTR) {
    let Ok(parar) = Evento::novo(true) else { return };
    let parar = PARAR.get_or_init(|| parar);
    // SAFETY: nome terminado em zero; `controlar` vale durante todo o processo.
    let alca = unsafe { RegisterServiceCtrlHandlerExW(utf16(NOME).as_ptr(), Some(controlar), std::ptr::null()) };
    if alca.is_null() {
        return;
    }
    ALCA.store(alca as usize, Ordering::Release);
    // Antes de tocar em disco ou hardware: o boot nao espera pelas luzes.
    informar(Some(SERVICE_RUNNING), false);

    let r = catch_unwind(AssertUnwindSafe(|| {
        sessao::rodar(Arc::new(Real), false, Some(Box::new(inicio::aplicar)), parar, |m| {
            let _ = MOTOR.set(m.clone());
            let ligar = m.config().preferencias.iniciar_com_windows;
            if let Err(e) = inicio::aplicar(ligar) {
                anotar(e);
            }
            acompanhar_tela();
        })
    }));
    let falhou = match r {
        Ok(Ok(())) => false,
        Ok(Err(e)) => {
            anotar(format!("o serviço não pôde iniciar: {e}"));
            true
        }
        Err(_) => true,
    };
    informar(Some(SERVICE_STOPPED), falhou);
}

/// Pede ao Windows os avisos de tela. Ao registrar, ele manda na hora o estado atual; por isso a volta da suspensao
/// registra de novo: um aviso perdido no caminho deixaria as luzes apagadas.
fn acompanhar_tela() {
    let mut aviso = trancar(&AVISO_DE_TELA);
    // SAFETY: registro anterior devolvido pelo sistema; alca do servico valida ate o processo terminar.
    unsafe {
        if *aviso != 0 {
            UnregisterPowerSettingNotification(*aviso);
        }
        *aviso = RegisterPowerSettingNotification(ALCA.load(Ordering::Acquire) as *mut c_void, &ESTADO_DA_TELA, DEVICE_NOTIFY_SERVICE_HANDLE);
    }
    if *aviso == 0 {
        anotar(format!("sem aviso de tela: {}", io::Error::last_os_error()));
    }
}

/// Estado da tela contido no aviso, se for este o assunto dele.
///
/// # Safety
/// `dados` precisa ser nulo ou o POWERBROADCAST_SETTING de um PBT_POWERSETTINGCHANGE.
unsafe fn tela_apagada(dados: *const c_void) -> Option<bool> {
    let p = dados.cast::<POWERBROADCAST_SETTING>();
    if p.is_null() {
        return None;
    }
    let (g, e) = ((*p).PowerSetting, ESTADO_DA_TELA);
    if (g.data1, g.data2, g.data3, g.data4) != (e.data1, e.data2, e.data3, e.data4) || (*p).DataLength < 4 {
        return None;
    }
    Some((&raw const (*p).Data).cast::<u32>().read_unaligned() == 0)
}

unsafe extern "system" fn controlar(codigo: u32, evento: u32, dados: *mut c_void, _: *mut c_void) -> u32 {
    match codigo {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN | SERVICE_CONTROL_PRESHUTDOWN => {
            informar(Some(SERVICE_STOP_PENDING), false);
            if let Some(p) = PARAR.get() {
                p.sinalizar();
            }
            NO_ERROR
        }
        SERVICE_CONTROL_POWEREVENT => {
            if let Some(m) = MOTOR.get() {
                // O panico nao pode atravessar a fronteira com o Windows.
                let _ = catch_unwind(AssertUnwindSafe(|| match evento {
                    // O Windows espera esta funcao voltar antes de dormir, por isso `suspender` tem prazo.
                    PBT_APMSUSPEND => m.suspender(),
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL => {
                        m.retomar();
                        // Fora daqui: registrar dentro do proprio aviso faria o Windows esperar por si mesmo.
                        let _ = std::thread::Builder::new().name("tela".into()).spawn(acompanhar_tela);
                    }
                    // SAFETY: e o formato documentado para este evento.
                    PBT_POWERSETTINGCHANGE => {
                        if let Some(apagada) = unsafe { tela_apagada(dados) } {
                            m.avisar_tela(apagada);
                        }
                    }
                    _ => (),
                }));
            }
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => {
            informar(None, false);
            NO_ERROR
        }
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}
