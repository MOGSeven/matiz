//! Acesso ao driver PawnIO pela PawnIOLib.dll (API C descrita em PawnIOLib.h) e aos modulos assinados de SMBus.
use super::smbus::{self, Transporte};
use super::{texto_limpo, Biblioteca};
use crate::sistema::texto_do_registro;
use crate::{ErroHw, Resultado};
use std::ffi::{c_void, CStr};
use std::path::PathBuf;
use std::ptr::null_mut;

type Alca = *mut c_void;
type FnAbrir = unsafe extern "system" fn(*mut Alca) -> i32;
type FnCarregar = unsafe extern "system" fn(Alca, *const u8, usize) -> i32;
type FnExecutar = unsafe extern "system" fn(Alca, *const u8, *const u64, usize, *mut u64, usize, *mut usize) -> i32;
type FnFechar = unsafe extern "system" fn(Alca) -> i32;

/// Modulos conhecidos: arquivo, nome que o modulo informa e se ele tem mais de uma porta.
const MODULOS: [(&str, &str, bool); 2] = [("SmbusPIIX4.bin", "PIIX4", true), ("SmbusI801.bin", "i801", false)];

pub(super) struct PawnIo {
    alca: Alca,
    executar: FnExecutar,
    fechar: FnFechar,
}

// SAFETY: a alca pode ser usada por qualquer thread, e o `&mut self` garante uma chamada por vez.
unsafe impl Send for PawnIo {}

impl Drop for PawnIo {
    fn drop(&mut self) {
        // SAFETY: alca aberta por pawnio_open e fechada so aqui.
        unsafe { (self.fechar)(self.alca) };
    }
}

/// Abre o SMBus deste PC. Devolve tambem se o controlador tem varias portas (AMD).
pub(super) fn abrir() -> Resultado<(PawnIo, bool)> {
    let b = biblioteca().ok_or(ErroHw::Falha("o driver PawnIO não está instalado".into()))?;
    let mut ultimo = ErroHw::NaoSuportado;
    for (arquivo, nome, portas) in MODULOS {
        match abrir_modulo(&b, arquivo, nome) {
            Ok(p) => return Ok((p, portas)),
            Err(ErroHw::AcessoNegado) => return Err(ErroHw::AcessoNegado),
            // O modulo do outro fabricante responde "nao suportado"; qualquer outro motivo interessa mais.
            Err(ErroHw::NaoSuportado) => {}
            Err(e) => ultimo = e,
        }
    }
    Err(ultimo)
}

fn biblioteca() -> Option<Biblioteca> {
    let instalado = texto_do_registro(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO", "InstallLocation").map(PathBuf::from);
    let reserva = std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("PawnIO"));
    [instalado, reserva].into_iter().flatten().find_map(|p| Biblioteca::de_caminho(&p.join("PawnIOLib.dll")))
}

fn abrir_modulo(b: &Biblioteca, arquivo: &str, nome: &str) -> Resultado<PawnIo> {
    // SAFETY: tipos iguais aos de PawnIOLib.h.
    let funcoes: Option<(FnAbrir, FnCarregar, FnExecutar, FnFechar)> =
        unsafe { (|| Some((b.funcao(c"pawnio_open")?, b.funcao(c"pawnio_load")?, b.funcao(c"pawnio_execute")?, b.funcao(c"pawnio_close")?)))() };
    let (abrir, carregar, executar, fechar) = funcoes.ok_or(ErroHw::Falha("versão do PawnIO incompatível".into()))?;
    let mut alca = null_mut();
    // SAFETY: ponteiro de saida valido.
    conferir(unsafe { abrir(&mut alca) })?;
    let mut p = PawnIo { alca, executar, fechar };

    let caminho = matiz_nucleo::caminhos::modulos().join(arquivo);
    let modulo = std::fs::read(&caminho).map_err(|_| ErroHw::Falha(format!("falta o arquivo {arquivo}")))?;
    // SAFETY: alca valida e buffer com o tamanho informado; o driver confere a assinatura do modulo.
    conferir(unsafe { carregar(p.alca, modulo.as_ptr(), modulo.len()) })?;

    let mut id = [0u64; 3];
    let lidas = p.executar(smbus::IDENTIDADE, &[], &mut id)?;
    if lidas != 3 || texto_limpo(&id[0].to_le_bytes(), 8) != nome {
        return Err(ErroHw::Falha(format!("{arquivo} respondeu com outra identidade")));
    }
    Ok(p)
}

impl Transporte for PawnIo {
    fn executar(&mut self, funcao: &CStr, entrada: &[u64], saida: &mut [u64]) -> Resultado<usize> {
        // Segunda conferencia de proposito: nenhuma chamada chega ao driver sem passar pela trava.
        smbus::trava(funcao, entrada)?;
        let mut lidas = 0;
        // SAFETY: alca valida, ponteiros e tamanhos vem de fatias Rust, e a trava ja aceitou o conteudo.
        conferir(unsafe { (self.executar)(self.alca, funcao.as_ptr().cast(), entrada.as_ptr(), entrada.len(), saida.as_mut_ptr(), saida.len(), &mut lidas) })?;
        Ok(lidas)
    }
}

/// Traduz HRESULT, tanto na forma Win32 (0x8007xxxx) quanto na forma NTSTATUS (0xD000xxxx).
fn conferir(hr: i32) -> Resultado<()> {
    if hr >= 0 {
        return Ok(());
    }
    Err(match hr as u32 {
        0x8007_0005 | 0xD000_0022 => ErroHw::AcessoNegado,
        // Ninguem respondeu no endereco (STATUS_NO_SUCH_DEVICE).
        0x8007_0002 | 0x8007_0037 | 0x8007_01B1 | 0xD000_000E => ErroHw::Desconectado,
        0x8007_00AA | 0xD000_00A3 | 0x8000_0011 => ErroHw::Ocupado,
        0x8007_0032 | 0xD000_00BB => ErroHw::NaoSuportado,
        outro => ErroHw::Falha(format!("falha no SMBus (0x{outro:08X})")),
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn traduz_hresult() {
        assert_eq!(conferir(0), Ok(()));
        assert_eq!(conferir(0x8007_0005u32 as i32), Err(ErroHw::AcessoNegado));
        assert_eq!(conferir(0xD000_000Eu32 as i32), Err(ErroHw::Desconectado));
        assert_eq!(conferir(0x8007_00AAu32 as i32), Err(ErroHw::Ocupado));
        assert_eq!(conferir(0x8007_0032u32 as i32), Err(ErroHw::NaoSuportado));
        assert!(matches!(conferir(0x8007_0079u32 as i32), Err(ErroHw::Falha(_))));
    }
}
