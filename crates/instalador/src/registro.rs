//! Registro do Windows (visao de 64 bits).
use crate::erro::{Erro, Res};
use crate::win::largo;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, KEY_READ, KEY_WOW64_64KEY, KEY_WRITE, REG_CREATED_NEW_KEY, REG_DWORD, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW,
    RegQueryValueExW, RegSetValueExW,
};

pub use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, HKEY_USERS};

pub const INICIAR: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const DESINSTALAR: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Matiz";
pub const PAWNIO: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO";

/// Valor bruto: guardar e devolver sem interpretar preserva tipos como REG_EXPAND_SZ.
#[derive(Clone, PartialEq)]
pub struct Valor {
    pub tipo: u32,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Valor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.texto() {
            Some(t) => write!(f, "{t:?}"),
            None => write!(f, "{:?}", self.bytes),
        }
    }
}

impl Valor {
    pub fn de_texto(t: &str) -> Self {
        Self { tipo: REG_SZ, bytes: largo(t).iter().flat_map(|c| c.to_le_bytes()).collect() }
    }

    pub fn de_numero(n: u32) -> Self {
        Self { tipo: REG_DWORD, bytes: n.to_le_bytes().to_vec() }
    }

    /// So para os tipos de texto (REG_SZ e REG_EXPAND_SZ).
    pub fn texto(&self) -> Option<String> {
        let u: Vec<u16> = self.bytes.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect();
        (self.tipo == 1 || self.tipo == 2).then(|| String::from_utf16_lossy(&u).trim_end_matches('\0').to_string())
    }
}

pub struct Chave(HKEY);

impl Drop for Chave {
    fn drop(&mut self) {
        // SAFETY: aberta por esta estrutura e fechada uma unica vez.
        unsafe { RegCloseKey(self.0) };
    }
}

impl Chave {
    pub fn abrir(raiz: HKEY, caminho: &str, escrita: bool) -> Option<Self> {
        let acesso = KEY_WOW64_64KEY | KEY_READ | if escrita { KEY_WRITE } else { 0 };
        let mut h = null_mut();
        // SAFETY: texto terminado em zero e saida local.
        (unsafe { RegOpenKeyExW(raiz, largo(caminho).as_ptr(), 0, acesso, &mut h) } == ERROR_SUCCESS).then(|| Self(h))
    }

    /// Devolve tambem se a chave acabou de ser criada.
    pub fn criar(raiz: HKEY, caminho: &str) -> Res<(Self, bool)> {
        let (mut h, mut situacao) = (null_mut(), 0);
        // SAFETY: textos terminados em zero e saidas locais.
        let r = unsafe { RegCreateKeyExW(raiz, largo(caminho).as_ptr(), 0, null(), 0, KEY_WOW64_64KEY | KEY_READ | KEY_WRITE, null(), &mut h, &mut situacao) };
        match r {
            ERROR_SUCCESS => Ok((Self(h), situacao == REG_CREATED_NEW_KEY)),
            e => Err(Erro::codigo(format!("Não foi possível escrever no registro do Windows ({caminho})."), e)),
        }
    }

    pub fn ler(&self, nome: &str) -> Option<Valor> {
        let nome = largo(nome);
        let (mut tipo, mut n) = (0, 0);
        // SAFETY: a primeira chamada so mede; a segunda recebe um vetor do tamanho informado em `n`.
        unsafe {
            if RegQueryValueExW(self.0, nome.as_ptr(), null(), &mut tipo, null_mut(), &mut n) != ERROR_SUCCESS {
                return None;
            }
            let mut bytes = vec![0u8; n as usize];
            if RegQueryValueExW(self.0, nome.as_ptr(), null(), &mut tipo, bytes.as_mut_ptr(), &mut n) != ERROR_SUCCESS {
                return None;
            }
            bytes.truncate(n as usize);
            Some(Valor { tipo, bytes })
        }
    }

    pub fn texto(&self, nome: &str) -> Option<String> {
        self.ler(nome)?.texto()
    }

    pub fn gravar(&self, nome: &str, v: &Valor) -> Res<()> {
        // SAFETY: ponteiro e tamanho do mesmo vetor.
        match unsafe { RegSetValueExW(self.0, largo(nome).as_ptr(), 0, v.tipo, v.bytes.as_ptr(), v.bytes.len() as u32) } {
            ERROR_SUCCESS => Ok(()),
            e => Err(Erro::codigo(format!("Não foi possível gravar {nome} no registro do Windows."), e)),
        }
    }

    /// Apagar o que nao existe e sucesso.
    pub fn apagar(&self, nome: &str) -> Res<()> {
        // SAFETY: texto terminado em zero.
        match unsafe { RegDeleteValueW(self.0, largo(nome).as_ptr()) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            e => Err(Erro::codigo(format!("Não foi possível remover {nome} do registro do Windows."), e)),
        }
    }

    pub fn nomes(&self) -> Vec<String> {
        let mut lista = Vec::new();
        // O limite do Windows para nome de valor e 16383 caracteres.
        let mut b = vec![0u16; 16384];
        for i in 0.. {
            let mut n = b.len() as u32;
            // SAFETY: `n` informa o tamanho do vetor e recebe o usado; demais saidas nulas sao permitidas.
            if unsafe { RegEnumValueW(self.0, i, b.as_mut_ptr(), &mut n, null(), null_mut(), null_mut(), null_mut()) } != ERROR_SUCCESS {
                break;
            }
            lista.push(String::from_utf16_lossy(&b[..n as usize]));
        }
        lista
    }
}

pub fn apagar_arvore(raiz: HKEY, caminho: &str) -> Res<()> {
    // SAFETY: texto terminado em zero.
    match unsafe { RegDeleteTreeW(raiz, largo(caminho).as_ptr()) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        e => Err(Erro::codigo(format!("Não foi possível remover {caminho} do registro do Windows."), e)),
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use windows_sys::Win32::System::Registry::HKEY_CURRENT_USER;

    #[test]
    fn ida_e_volta_na_area_do_usuario() {
        let caminho = format!(r"Software\MatizTeste-{}", crate::win::unico());
        {
            let (k, nova) = Chave::criar(HKEY_CURRENT_USER, &caminho).unwrap();
            assert!(nova);
            let expansivel = Valor { tipo: 2, ..Valor::de_texto(r"%TEMP%\é.exe") };
            k.gravar("a", &expansivel).unwrap();
            k.gravar("n", &Valor::de_numero(7)).unwrap();
            assert_eq!(k.ler("a"), Some(expansivel));
            assert_eq!(k.texto("a").unwrap(), r"%TEMP%\é.exe");
            assert_eq!(k.texto("n"), None);
            assert_eq!(k.nomes(), ["a", "n"]);
            k.apagar("a").unwrap();
            k.apagar("a").unwrap();
            assert!(k.ler("a").is_none());
            assert!(!Chave::criar(HKEY_CURRENT_USER, &caminho).unwrap().1);
        }
        apagar_arvore(HKEY_CURRENT_USER, &caminho).unwrap();
        assert!(Chave::abrir(HKEY_CURRENT_USER, &caminho, false).is_none());
        apagar_arvore(HKEY_CURRENT_USER, &caminho).unwrap();
    }
}
