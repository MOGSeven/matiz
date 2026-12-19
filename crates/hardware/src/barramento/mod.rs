//! Controladores SMBus e I2C: memorias ENE e placas de video MSI.
//!
//! Camadas, de baixo para cima: transporte (`pawnio`, `nvapi`) -> trava de seguranca (`smbus::trava`, `nvapi::trava`)
//! -> dispositivo (`ene`, `msi_gpu`). Nada acima do transporte consegue pular a trava.
mod ene;
mod monitor;
mod msi_gpu;
mod nvapi;
mod pawnio;
mod smbus;

use crate::{sistema::utf16, Descoberta, ErroHw, Resultado};
use matiz_nucleo::{Cor, InfoDispositivo, Quadro};
use std::ffi::{c_void, CStr};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};

pub fn descobrir(d: &mut Descoberta) {
    ene::descobrir(d);
    msi_gpu::descobrir(d);
}

/// Todos os monitores ligados a placa NVIDIA foram desligados no botao? `None` = nao deu para saber. So consulta.
pub fn monitor_desligado() -> Option<bool> {
    monitor::desligados()
}

/// DLL carregada sem nunca procurar na pasta atual. Fica carregada ate o fim do processo, porque os ponteiros
/// de funcao sao copiados.
pub(crate) struct Biblioteca(HMODULE);

impl Biblioteca {
    pub(crate) fn do_system32(nome: &str) -> Option<Self> {
        Self::carregar(nome, LOAD_LIBRARY_SEARCH_SYSTEM32)
    }

    fn de_caminho(caminho: &Path) -> Option<Self> {
        // A opcao DLL_LOAD_DIR exige caminho absoluto; sem isso o Windows procuraria em outras pastas.
        caminho.is_absolute().then(|| caminho.to_str())?.and_then(|c| Self::carregar(c, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32))
    }

    fn carregar(nome: &str, opcoes: u32) -> Option<Self> {
        // SAFETY: nome terminado em zero; as opcoes limitam a busca as pastas confiaveis.
        let m = unsafe { LoadLibraryExW(utf16(nome).as_ptr(), null_mut(), opcoes) };
        (!m.is_null()).then_some(Self(m))
    }

    /// # Safety
    /// `F` tem de ser o tipo `extern` exato da funcao exportada.
    pub(crate) unsafe fn funcao<F: Copy>(&self, nome: &CStr) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        GetProcAddress(self.0, nome.as_ptr().cast()).map(|f| std::mem::transmute_copy(&f))
    }
}

/// Texto vindo de hardware ou da rede: para no primeiro zero, troca o que nao for imprimivel e limita o tamanho.
pub(crate) fn texto_limpo(bytes: &[u8], maximo: usize) -> String {
    let fim = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let t: String = String::from_utf8_lossy(&bytes[..fim]).chars().map(|c| if c.is_control() { ' ' } else { c }).take(maximo).collect();
    t.trim().to_string()
}

/// Cores do quadro em uma lista so, ou erro se o formato nao for o de `info`.
pub(crate) fn achatar(info: &InfoDispositivo, quadro: &Quadro) -> Resultado<Vec<Cor>> {
    let certo = quadro.zonas.len() == info.zonas.len() && quadro.zonas.iter().zip(&info.zonas).all(|(q, z)| q.len() == z.leds.len());
    if certo {
        Ok(quadro.zonas.concat())
    } else {
        Err(ErroHw::Falha("quadro com tamanho errado".into()))
    }
}

/// O que enviar: nada, tudo, ou so a diferenca em relacao aos bytes que o chip ja tem.
#[derive(PartialEq, Debug)]
pub(crate) enum Envio {
    Nada,
    Tudo,
    Diferenca(Vec<u8>),
}

/// Lembra o ultimo envio. Quadro igual nao gera trafego, exceto uma unica repeticao depois de 1 s (contra perda).
#[derive(Default)]
pub(crate) struct Historico {
    ultimo: Option<(Vec<u8>, Instant)>,
    repetido: bool,
}

impl Historico {
    const ESPERA: Duration = Duration::from_secs(1);

    pub(crate) fn decidir(&self, bytes: &[u8]) -> Envio {
        match &self.ultimo {
            None => Envio::Tudo,
            Some((antes, _)) if antes != bytes => Envio::Diferenca(antes.clone()),
            Some((_, quando)) if !self.repetido && quando.elapsed() >= Self::ESPERA => Envio::Tudo,
            Some(_) => Envio::Nada,
        }
    }

    pub(crate) fn enviado(&mut self, bytes: Vec<u8>) {
        self.repetido = self.ultimo.as_ref().is_some_and(|(antes, _)| *antes == bytes);
        self.ultimo = Some((bytes, Instant::now()));
    }

    /// O estado do chip ficou desconhecido: o proximo envio e completo.
    pub(crate) fn esquecer(&mut self) {
        *self = Self::default();
    }

    #[cfg(test)]
    pub(crate) fn envelhecer(&mut self, tempo: Duration) {
        if let Some((_, quando)) = &mut self.ultimo {
            *quando = quando.checked_sub(tempo).unwrap();
        }
    }
}

/// Intervalo minimo entre gravacoes permanentes no mesmo chip, porque a memoria dele aceita poucas escritas.
/// Vive em uma `static`, para valer tambem depois de uma nova descoberta.
pub(crate) struct Limite(Mutex<Vec<(u32, Instant)>>);

impl Limite {
    const INTERVALO: Duration = Duration::from_secs(10);

    pub(crate) const fn novo() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// Falha se a ultima gravacao foi ha pouco tempo.
    pub(crate) fn conferir(&self, chave: u32) -> Resultado<()> {
        Self::livre(&self.0.lock().unwrap_or_else(PoisonError::into_inner), chave)
    }

    /// Confere e ja marca a gravacao, mesmo que ela falhe depois.
    pub(crate) fn reservar(&self, chave: u32) -> Resultado<()> {
        let mut v = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Self::livre(&v, chave)?;
        v.retain(|(c, _)| *c != chave);
        v.push((chave, Instant::now()));
        Ok(())
    }

    fn livre(v: &[(u32, Instant)], chave: u32) -> Resultado<()> {
        if v.iter().any(|(c, quando)| *c == chave && quando.elapsed() < Self::INTERVALO) {
            return Err(ErroHw::Recusado("aguarde 10 segundos entre gravações no chip".into()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn repete_uma_vez_so() {
        let mut h = Historico::default();
        assert_eq!(h.decidir(&[1]), Envio::Tudo);
        h.enviado(vec![1]);
        assert_eq!(h.decidir(&[1]), Envio::Nada);
        h.envelhecer(Duration::from_secs(2));
        assert_eq!(h.decidir(&[1]), Envio::Tudo);
        h.enviado(vec![1]);
        h.envelhecer(Duration::from_secs(60));
        assert_eq!(h.decidir(&[1]), Envio::Nada);
        assert_eq!(h.decidir(&[2]), Envio::Diferenca(vec![1]));
        h.enviado(vec![2]);
        h.envelhecer(Duration::from_secs(2));
        assert_eq!(h.decidir(&[2]), Envio::Tudo, "quadro novo ganha a propria repeticao");
    }

    #[test]
    fn dll_fora_de_caminho_absoluto_e_recusada() {
        assert!(Biblioteca::de_caminho(Path::new("PawnIOLib.dll")).is_none());
        assert!(Biblioteca::do_system32("matiz_nao_existe.dll").is_none());
    }

    #[test]
    fn texto_de_fora_e_limpo() {
        assert_eq!(texto_limpo(b" ab\x07c\0lixo", 80), "ab c");
        assert_eq!(texto_limpo(&[0xFF, b'a'], 80), "\u{FFFD}a");
        assert_eq!(texto_limpo(b"abcdef", 3), "abc");
    }
}
