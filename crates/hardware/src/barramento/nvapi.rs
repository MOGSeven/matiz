//! Escrita no I2C interno das placas NVIDIA por nvapi64.dll. A escrita de luz nao escolhe endereco:
//! o unico destino possivel e o controlador da MSI, em 0x68. `monitor` usa as mesmas estruturas para outra conversa.
//!
//! NvAPI_I2CWriteEx com NV_I2C_INFO_V3: endereco deslocado 1 bit, registrador de 1 byte, porta 1 (onde ficam os
//! controladores RGB), velocidade 0xFFFF/0 = padrao do driver. Conferido em nvapi.h e i2c_smbus_nvapi.cpp do OpenRGB.
use super::{Biblioteca, Limite};
use crate::{ErroHw, Resultado};
use std::ffi::c_void;
use std::ptr::null_mut;

/// Endereco I2C do controlador de luz.
const ENDERECO: u8 = 0x68;

pub(super) type Alca = *mut c_void;
pub(super) type FnConsultar = unsafe extern "C" fn(u32) -> *const c_void;
pub(super) type FnIniciar = unsafe extern "C" fn() -> i32;
pub(super) type FnEnumerar = unsafe extern "C" fn(*mut [Alca; 64], *mut i32) -> i32;
type FnIdsPci = unsafe extern "C" fn(Alca, *mut u32, *mut u32, *mut u32, *mut u32) -> i32;
type FnI2c = unsafe extern "C" fn(Alca, *mut InfoI2c, *mut u32) -> i32;

/// NV_I2C_INFO_V3.
#[repr(C)]
pub(super) struct InfoI2c {
    versao: u32,
    mascara_monitor: u32,
    porta_ddc: u8,
    /// Endereco de 7 bits deslocado 1 bit para a esquerda.
    endereco: u8,
    registrador: *mut u8,
    tamanho_registrador: u32,
    dados: *mut u8,
    tamanho: u32,
    /// Campo antigo; 0xFFFF manda usar o seguinte.
    velocidade: u32,
    /// Zero = velocidade padrao do driver.
    velocidade_khz: u32,
    porta: u8,
    porta_definida: u32,
}

impl InfoI2c {
    /// Canal de dados (DDC) de uma saida de video. `dados` precisa continuar vivo durante a chamada.
    pub(super) fn para_monitor(saida: u32, endereco: u8, registrador: &mut u8, tamanho_registrador: u32, dados: &mut [u8]) -> Self {
        Self {
            versao: 3 << 16 | size_of::<Self>() as u32,
            mascara_monitor: saida,
            porta_ddc: 1,
            endereco,
            registrador,
            tamanho_registrador,
            dados: dados.as_mut_ptr(),
            tamanho: dados.len() as u32,
            velocidade: 0xFFFF,
            velocidade_khz: 0,
            porta: 0,
            porta_definida: 0,
        }
    }
}

pub(super) trait TransporteGpu: Send {
    fn enviar(&mut self, registrador: u8, dados: &[u8]) -> Resultado<()>;
}

/// Trava da camada mais baixa: so registradores e valores que o protocolo MSI usa.
pub(super) fn trava(registrador: u8, dados: &[u8]) -> Resultado<()> {
    let pode = match (registrador, dados) {
        // Controle por software, zona unica, efeito, velocidade e brilho.
        (0x46, [1]) | (0x06, [0 | 1]) | (0x20 | 0x2E | 0x38, [0]) | (0x22, [0x13 | 0x1C]) | (0x36, [0x64]) => true,
        (0x30..=0x32, [_]) => true,
        (0x3F, [0]) => true,
        (0x04, [1, leds @ ..]) => !leds.is_empty() && leds.len() % 5 == 0 && leds.chunks(5).enumerate().all(|(i, l)| i < MAX_LEDS && l[0] as usize == i && l[4] == 1),
        _ => false,
    };
    if pode {
        Ok(())
    } else {
        Err(ErroHw::Recusado("escrita na placa de vídeo fora da lista permitida".into()))
    }
}

/// Maior placa da tabela (Vanguard).
pub(super) const MAX_LEDS: usize = 23;

const REG_GRAVAR: u8 = 0x3F;

pub(super) struct I2cGpu {
    transporte: Box<dyn TransporteGpu>,
    gravacoes: &'static Limite,
    chave: u32,
}

impl I2cGpu {
    pub(super) fn novo(transporte: Box<dyn TransporteGpu>, gravacoes: &'static Limite, chave: u32) -> Self {
        Self { transporte, gravacoes, chave }
    }

    pub(super) fn escrever(&mut self, registrador: u8, dados: &[u8]) -> Resultado<()> {
        if registrador == REG_GRAVAR {
            return Err(ErroHw::Recusado("gravação permanente fora do fluxo próprio".into()));
        }
        trava(registrador, dados)?;
        // Uma nova tentativa imediata cobre a disputa com outro programa pelo I2C.
        self.transporte.enviar(registrador, dados).or_else(|_| self.transporte.enviar(registrador, dados))
    }

    pub(super) fn pode_gravar(&self) -> Resultado<()> {
        self.gravacoes.conferir(self.chave)
    }

    /// Grava a configuracao atual na placa. Sem nova tentativa, para nunca gravar duas vezes.
    pub(super) fn gravar_permanente(&mut self) -> Resultado<()> {
        trava(REG_GRAVAR, &[0])?;
        self.gravacoes.reservar(self.chave)?;
        self.transporte.enviar(REG_GRAVAR, &[0])
    }
}

/// Ids PCI no formato (dispositivo << 16 | fabricante), tambem para o subsistema.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct IdsPci {
    pub dispositivo: u32,
    pub subsistema: u32,
}

pub(super) struct Placa {
    pub ids: IdsPci,
    alca: Alca,
    escrever: FnI2c,
}

// SAFETY: a alca e so um identificador do driver, aceito em qualquer thread; `&mut self` evita chamadas simultaneas.
unsafe impl Send for Placa {}

/// Placas NVIDIA presentes. Sem driver NVIDIA, devolve lista vazia. So leitura.
pub(super) fn placas() -> Vec<Placa> {
    let Some(b) = Biblioteca::do_system32("nvapi64.dll") else { return Vec::new() };
    enumerar(&b).unwrap_or_default()
}

fn enumerar(b: &Biblioteca) -> Option<Vec<Placa>> {
    // SAFETY: ids publicos da NvAPI com as assinaturas correspondentes; ponteiros de saida validos e do tamanho pedido.
    unsafe {
        let consultar: FnConsultar = b.funcao(c"nvapi_QueryInterface")?;
        let iniciar: FnIniciar = obter(consultar, 0x0150_E828)?;
        let listar: FnEnumerar = obter(consultar, 0xE5AC_921F)?;
        let ler_ids: FnIdsPci = obter(consultar, 0x2DDF_B66E)?;
        let escrever: FnI2c = obter(consultar, 0x283A_C65A)?;
        let mut alcas = [null_mut(); 64];
        let mut n = 0;
        if iniciar() != 0 || listar(&mut alcas, &mut n) != 0 {
            return None;
        }
        let placa = |alca: Alca| {
            let (mut dispositivo, mut subsistema, mut revisao, mut extra) = (0, 0, 0, 0);
            (ler_ids(alca, &mut dispositivo, &mut subsistema, &mut revisao, &mut extra) == 0).then_some(Placa { ids: IdsPci { dispositivo, subsistema }, alca, escrever })
        };
        Some(alcas.into_iter().take(n.clamp(0, 64) as usize).filter(|a| !a.is_null()).filter_map(placa).collect())
    }
}

/// # Safety
/// `F` tem de ser a assinatura da funcao identificada por `id`.
pub(super) unsafe fn obter<F: Copy>(consultar: FnConsultar, id: u32) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
    let f = consultar(id);
    (!f.is_null()).then(|| std::mem::transmute_copy(&f))
}

impl TransporteGpu for Placa {
    fn enviar(&mut self, registrador: u8, dados: &[u8]) -> Resultado<()> {
        // Segunda conferencia de proposito: nada chega ao driver sem passar pela trava.
        trava(registrador, dados)?;
        let mut registrador = registrador;
        let mut dados = dados.to_vec();
        let mut info = InfoI2c {
            versao: 3 << 16 | size_of::<InfoI2c>() as u32,
            mascara_monitor: 0,
            porta_ddc: 0,
            endereco: ENDERECO << 1,
            registrador: &mut registrador,
            tamanho_registrador: 1,
            dados: dados.as_mut_ptr(),
            tamanho: dados.len() as u32,
            velocidade: 0xFFFF,
            velocidade_khz: 0,
            porta: 1,
            porta_definida: 1,
        };
        let mut reservado = 0;
        // SAFETY: `info` e os buffers que ela aponta vivem durante a chamada.
        match unsafe { (self.escrever)(self.alca, &mut info, &mut reservado) } {
            0 => Ok(()),
            erro => Err(ErroHw::Falha(format!("a placa de vídeo recusou o comando de luz (NvAPI {erro})"))),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn formato_da_estrutura() {
        assert_eq!(size_of::<InfoI2c>(), 64);
        let campos = [offset_of!(InfoI2c, endereco), offset_of!(InfoI2c, registrador), offset_of!(InfoI2c, dados), offset_of!(InfoI2c, velocidade), offset_of!(InfoI2c, porta), offset_of!(InfoI2c, porta_definida)];
        assert_eq!(campos, [9, 16, 32, 44, 52, 56]);
    }

    #[test]
    fn trava_recusa_o_que_nao_conhece() {
        for r in 0..=255u8 {
            for v in 0..=255u8 {
                let esperado = match r {
                    0x46 => v == 1,
                    0x06 => v <= 1,
                    0x20 | 0x2E | 0x38 | 0x3F => v == 0,
                    0x22 => v == 0x13 || v == 0x1C,
                    0x36 => v == 0x64,
                    0x30..=0x32 => true,
                    _ => false,
                };
                assert_eq!(trava(r, &[v]).is_ok(), esperado, "0x{r:X}={v}");
            }
            assert!(trava(r, &[]).is_err() && trava(r, &[0, 0]).is_err());
        }
        assert!(trava(0x04, &[1, 0, 9, 9, 9, 1]).is_ok());
        assert!(trava(0x04, &[1, 1, 9, 9, 9, 1]).is_err(), "indice fora de ordem");
        assert!(trava(0x04, &[1, 0, 9, 9, 9]).is_err());
        assert!(trava(0x04, &[0, 0, 9, 9, 9, 1]).is_err());
        let bloco = |n: u8| [1].into_iter().chain((0..n).flat_map(|i| [i, 0, 0, 0, 1])).collect::<Vec<u8>>();
        assert!(trava(0x04, &bloco(23)).is_ok() && trava(0x04, &bloco(24)).is_err());
    }
}
