//! Inicio junto com o Windows: tipo de partida do proprio servico e entrada `Run` do icone da bandeja.
use crate::win::utf16;
use matiz_nucleo::caminhos;
use std::ffi::c_void;
use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, OpenSCManagerW, OpenServiceW, SC_HANDLE, SC_MANAGER_CONNECT, SERVICE_AUTO_START, SERVICE_CHANGE_CONFIG, SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
    SERVICE_DELAYED_AUTO_START_INFO, SERVICE_DEMAND_START, SERVICE_NO_CHANGE,
};

const CHAVE: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const VALOR: &str = "Matiz";

pub fn aplicar(ligar: bool) -> Result<(), String> {
    let erro = |e: io::Error| format!("Não foi possível mudar o início com o Windows: {e}");
    mudar_servico(ligar).map_err(erro)?;
    mudar_bandeja(ligar).map_err(|e| {
        // Meio caminho seria pior: a interface mostraria um estado que nao existe.
        let _ = mudar_servico(!ligar);
        erro(e)
    })
}

struct Servico(SC_HANDLE);

impl Drop for Servico {
    fn drop(&mut self) {
        // SAFETY: handle valido e de posse exclusiva.
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn conferir(h: SC_HANDLE) -> io::Result<Servico> {
    if h.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Servico(h))
}

fn mudar_servico(automatico: bool) -> io::Result<()> {
    let (nome, nulo) = (utf16(crate::scm::NOME), std::ptr::null());
    // SAFETY: textos terminados em zero; nulos significam "maquina local" e "nao mudar".
    unsafe {
        let gerente = conferir(OpenSCManagerW(nulo, nulo, SC_MANAGER_CONNECT))?;
        let servico = conferir(OpenServiceW(gerente.0, nome.as_ptr(), SERVICE_CHANGE_CONFIG))?;
        let partida = if automatico { SERVICE_AUTO_START } else { SERVICE_DEMAND_START };
        if ChangeServiceConfigW(servico.0, SERVICE_NO_CHANGE, partida, SERVICE_NO_CHANGE, nulo, nulo, std::ptr::null_mut(), nulo, nulo, nulo, nulo) == 0 {
            return Err(io::Error::last_os_error());
        }
        if automatico {
            // As luzes devem subir antes do login; "inicio atrasado" levaria minutos. Sem efeito se ja estiver desligado.
            let sem_atraso = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: 0 };
            ChangeServiceConfig2W(servico.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, (&raw const sem_atraso).cast());
        }
    }
    Ok(())
}

// Declaradas aqui porque o Cargo.toml do servico nao liga Win32_System_Registry.
#[link(name = "advapi32")]
extern "system" {
    fn RegSetKeyValueW(chave: *mut c_void, subchave: *const u16, valor: *const u16, tipo: u32, dados: *const c_void, tamanho: u32) -> u32;
    fn RegDeleteKeyValueW(chave: *mut c_void, subchave: *const u16, valor: *const u16) -> u32;
}

const HKEY_LOCAL_MACHINE: *mut c_void = 0x8000_0002_u32 as i32 as isize as *mut c_void;
const REG_SZ: u32 = 1;

fn mudar_bandeja(ligar: bool) -> io::Result<()> {
    let (chave, valor) = (utf16(CHAVE), utf16(VALOR));
    let r = if ligar {
        let comando = utf16(&format!("\"{}\" --bandeja", caminhos::programa().join("Matiz.exe").display()));
        // SAFETY: textos terminados em zero; o tamanho em bytes inclui o terminador.
        unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, chave.as_ptr(), valor.as_ptr(), REG_SZ, comando.as_ptr().cast(), size_of_val(comando.as_slice()) as u32) }
    } else {
        // SAFETY: textos terminados em zero.
        match unsafe { RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, chave.as_ptr(), valor.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
            r => r,
        }
    };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(r as i32))
    }
}
