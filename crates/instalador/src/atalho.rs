//! Atalhos (.lnk) pela interface COM do Windows. O windows-sys nao traz as interfaces, entao as poucas funcoes usadas
//! sao chamadas pela posicao na tabela, que e fixa por contrato (shobjidl_core.h e objidl.h).
use crate::erro::{Erro, Res};
use crate::win::{de_largo, largo};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows_sys::Win32::UI::Shell::{FOLDERID_CommonPrograms, FOLDERID_PublicDesktop, SHGetKnownFolderPath};
use windows_sys::core::{GUID, HRESULT};

const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const IID_SHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

// Posicoes em IShellLinkW e IPersistFile, contando as tres de IUnknown.
const CONSULTAR: usize = 0;
const SOLTAR: usize = 2;
const DESCRICAO: usize = 7;
const PASTA: usize = 9;
const CAMINHO: usize = 20;
const SALVAR: usize = 6;

type Soltar = unsafe extern "system" fn(*mut c_void) -> u32;
type Definir = unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT;
type Consultar = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
type Salvar = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT;

/// Atalhos para todos os usuarios: essas pastas so administradores alteram, e nao dependem de quem autorizou o UAC.
pub fn area_de_trabalho() -> Res<PathBuf> {
    pasta_conhecida(&FOLDERID_PublicDesktop).map(|p| p.join("Matiz.lnk"))
}

pub fn menu_iniciar() -> Res<PathBuf> {
    pasta_conhecida(&FOLDERID_CommonPrograms).map(|p| p.join("Matiz.lnk"))
}

fn pasta_conhecida(id: &GUID) -> Res<PathBuf> {
    let mut p = null_mut();
    // SAFETY: `p` recebe um texto alocado pelo sistema, copiado e liberado aqui (liberar nulo e permitido).
    unsafe {
        let r = SHGetKnownFolderPath(id, 0, null_mut(), &mut p);
        let caminho = de_largo(p);
        CoTaskMemFree(p.cast());
        if r < 0 { Err(Erro::codigo("Não foi possível localizar a pasta dos atalhos.", r as u32)) } else { Ok(caminho.into()) }
    }
}

struct Objeto(*mut c_void);

impl Drop for Objeto {
    fn drop(&mut self) {
        // SAFETY: interface viva, da qual esta estrutura tem uma referencia.
        unsafe { std::mem::transmute::<*const c_void, Soltar>(self.metodo(SOLTAR))(self.0) };
    }
}

impl Objeto {
    /// # Safety
    /// `self.0` e uma interface COM viva e `n` existe na tabela dela.
    unsafe fn metodo(&self, n: usize) -> *const c_void {
        // SAFETY: garantido por quem chama.
        unsafe { *(*self.0.cast::<*const *const c_void>()).add(n) }
    }

    fn definir(&self, n: usize, texto: &str) -> Res<()> {
        let t = largo(texto);
        // SAFETY: as posicoes usadas (DESCRICAO, PASTA, CAMINHO) tem a assinatura de `Definir`.
        conferir(unsafe { std::mem::transmute::<*const c_void, Definir>(self.metodo(n))(self.0, t.as_ptr()) })
    }
}

fn conferir(r: HRESULT) -> Res<()> {
    if r < 0 { Err(Erro::codigo("Não foi possível criar o atalho.", r as u32)) } else { Ok(()) }
}

pub fn criar(lnk: &Path, alvo: &Path, pasta: &Path, descricao: &str) -> Res<()> {
    // SAFETY: cada CoInitializeEx bem-sucedido (inclusive S_FALSE) tem o seu CoUninitialize, depois de soltar os objetos.
    unsafe {
        let iniciado = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let r = criar_com(lnk, alvo, pasta, descricao);
        if iniciado {
            CoUninitialize();
        }
        r
    }
}

fn criar_com(lnk: &Path, alvo: &Path, pasta: &Path, descricao: &str) -> Res<()> {
    // SAFETY: os ponteiros devolvidos sao interfaces com uma referencia, entregue ao `Objeto`; as posicoes e
    // assinaturas seguem a ordem publicada das interfaces.
    unsafe {
        let mut p = null_mut();
        conferir(CoCreateInstance(&CLSID_SHELL_LINK, null_mut(), CLSCTX_INPROC_SERVER, &IID_SHELL_LINK_W, &mut p))?;
        let link = Objeto(p);
        link.definir(CAMINHO, &alvo.to_string_lossy())?;
        link.definir(PASTA, &pasta.to_string_lossy())?;
        link.definir(DESCRICAO, descricao)?;
        let mut p = null_mut();
        conferir(std::mem::transmute::<*const c_void, Consultar>(link.metodo(CONSULTAR))(link.0, &IID_PERSIST_FILE, &mut p))?;
        let arquivo = Objeto(p);
        conferir(std::mem::transmute::<*const c_void, Salvar>(arquivo.metodo(SALVAR))(arquivo.0, largo(lnk).as_ptr(), 1))
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::seguranca::testes::Temporaria;

    /// Le o atalho de volta com o WScript.Shell, um leitor independente.
    #[test]
    fn atalho_aponta_para_o_programa() {
        let t = Temporaria::nova();
        let lnk = t.0.join("Matiz.lnk");
        let alvo = crate::win::pasta_do_windows().join("notepad.exe");
        criar(&lnk, &alvo, &t.0, "Iluminação do computador").unwrap();
        let roteiro = format!("$a=(New-Object -ComObject WScript.Shell).CreateShortcut('{}'); $a.TargetPath; $a.WorkingDirectory", lnk.display());
        let s = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &roteiro]).output().unwrap();
        let texto = String::from_utf8_lossy(&s.stdout).to_lowercase();
        assert_eq!(texto.lines().collect::<Vec<_>>(), [alvo.to_string_lossy().to_lowercase(), t.0.to_string_lossy().to_lowercase()]);
    }

    #[test]
    fn pastas_dos_atalhos() {
        assert!(area_de_trabalho().unwrap().parent().unwrap().is_dir());
        assert!(menu_iniciar().unwrap().parent().unwrap().is_dir());
    }
}
