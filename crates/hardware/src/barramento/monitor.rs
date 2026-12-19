//! Pergunta aos monitores se eles estao ligados. Muitos continuam na lista do Windows depois de desligados no botao.
//!
//! E a consulta padrao "Get VCP Feature" do DDC/CI (codigo D6, modo de energia), enviada pela NvAPI porque o caminho comum
//! do Windows nao funciona com o monitor desativado no Gerenciador de Dispositivos. O pedido e uma constante: nada aqui
//! consegue mudar um ajuste do monitor.
use super::nvapi::{obter, Alca, FnConsultar, FnEnumerar, FnIniciar, InfoI2c};
use super::Biblioteca;
use std::ptr::null_mut;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

const ESCREVER: u8 = 0x6E;
const LER: u8 = 0x6F;
const ORIGEM: u8 = 0x51;
/// Tamanho, "consultar", codigo D6 e conferencia.
const PEDIDO: [u8; 4] = [0x82, 0x01, 0xD6, ESCREVER ^ ORIGEM ^ 0x82 ^ 0x01 ^ 0xD6];
const TAM_RESPOSTA: usize = 11;
/// O padrao pede 40 ms entre o pedido e a leitura.
const ESPERA: Duration = Duration::from_millis(50);
const MAX_TELAS: usize = 16;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Energia {
    Ligado,
    Desligado,
    /// Nao respondeu, ou nao entende a pergunta.
    NaoSei,
}

fn interpretar(r: &[u8; TAM_RESPOSTA]) -> Energia {
    let soma = r[..TAM_RESPOSTA - 1].iter().fold(0x50, |s, b| s ^ b);
    if r[..5] != [ESCREVER, 0x88, 0x02, 0x00, 0xD6] || soma != r[TAM_RESPOSTA - 1] {
        return Energia::NaoSei;
    }
    match u16::from_be_bytes([r[8], r[9]]) {
        1 => Energia::Ligado,
        // 4 = desligado, 5 = desligado no botao. 2 e 3 sao economias que alguns monitores informam acesos.
        4 | 5 => Energia::Desligado,
        _ => Energia::NaoSei,
    }
}

/// Todos desligados? Um aceso basta para dizer que nao; um mudo impede de dizer que sim.
fn juntar(telas: &[Energia]) -> Option<bool> {
    if telas.contains(&Energia::Ligado) {
        Some(false)
    } else if telas.is_empty() || telas.contains(&Energia::NaoSei) {
        None
    } else {
        Some(true)
    }
}

/// NV_GPU_DISPLAYIDS (versao 3 da estrutura).
#[repr(C)]
#[derive(Clone, Copy)]
struct IdTela {
    versao: u32,
    conector: u32,
    id: u32,
    sinais: u32,
}

type FnTelas = unsafe extern "C" fn(Alca, *mut IdTela, *mut u32, u32) -> i32;
type FnSaida = unsafe extern "C" fn(u32, *mut Alca, *mut u32) -> i32;
type FnTransferir = unsafe extern "C" fn(Alca, *mut InfoI2c) -> i32;

#[derive(Clone, Copy)]
struct Api {
    listar: FnEnumerar,
    telas: FnTelas,
    saida: FnSaida,
    escrever: FnTransferir,
    ler: FnTransferir,
}

impl Api {
    fn abrir() -> Option<Self> {
        let b = Biblioteca::do_system32("nvapi64.dll")?;
        // SAFETY: ids publicos da NvAPI com as assinaturas correspondentes.
        unsafe {
            let consultar: FnConsultar = b.funcao(c"nvapi_QueryInterface")?;
            let iniciar: FnIniciar = obter(consultar, 0x0150_E828)?;
            let api = Self { listar: obter(consultar, 0xE5AC_921F)?, telas: obter(consultar, 0x0078_DBA2)?, saida: obter(consultar, 0x112B_A1A5)?, escrever: obter(consultar, 0xE812_EB07)?, ler: obter(consultar, 0x2FDE_12C5)? };
            (iniciar() == 0).then_some(api)
        }
    }

    fn conectadas(&self) -> Vec<u32> {
        let (mut placas, mut n) = ([null_mut(); 64], 0);
        // SAFETY: vetor do tamanho que a funcao exige.
        if unsafe { (self.listar)(&mut placas, &mut n) } != 0 {
            return Vec::new();
        }
        let mut ids = Vec::new();
        for placa in placas.into_iter().take(n.clamp(0, 64) as usize) {
            let mut telas = [IdTela { versao: 3 << 16 | size_of::<IdTela>() as u32, conector: 0, id: 0, sinais: 0 }; MAX_TELAS];
            let mut quantas = MAX_TELAS as u32;
            // SAFETY: `quantas` informa o tamanho do vetor; cada item leva a versao da estrutura.
            if unsafe { (self.telas)(placa, telas.as_mut_ptr(), &mut quantas, 0) } == 0 {
                ids.extend(telas.iter().take(quantas as usize).map(|t| t.id));
            }
        }
        ids
    }

    fn energia(&self, tela: u32) -> Energia {
        let (mut placa, mut saida) = (null_mut(), 0);
        // SAFETY: saidas locais validas.
        if unsafe { (self.saida)(tela, &mut placa, &mut saida) } != 0 {
            return Energia::NaoSei;
        }
        let (mut origem, mut pedido, mut resposta) = (ORIGEM, PEDIDO, [0u8; TAM_RESPOSTA]);
        let mut info = InfoI2c::para_monitor(saida, ESCREVER, &mut origem, 1, &mut pedido);
        // SAFETY: `info` e os buffers que ela aponta vivem durante a chamada.
        if unsafe { (self.escrever)(placa, &mut info) } != 0 {
            return Energia::NaoSei;
        }
        std::thread::sleep(ESPERA);
        let mut info = InfoI2c::para_monitor(saida, LER, &mut origem, 0, &mut resposta);
        // SAFETY: idem.
        if unsafe { (self.ler)(placa, &mut info) } != 0 {
            return Energia::NaoSei;
        }
        interpretar(&resposta)
    }
}

/// `Some(true)` quando todos os monitores dizem que estao desligados. Leva cerca de 50 ms por monitor.
pub(super) fn desligados() -> Option<bool> {
    // So o sucesso fica guardado: no boot, o driver da placa de video pode ainda nao ter subido.
    static API: Mutex<Option<Api>> = Mutex::new(None);
    let mut guardada = API.lock().unwrap_or_else(PoisonError::into_inner);
    if guardada.is_none() {
        *guardada = Api::abrir();
    }
    let api = (*guardada)?;
    juntar(&api.conectadas().into_iter().map(|t| api.energia(t)).collect::<Vec<_>>())
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Respostas reais do AOC 27G2G8.
    const ACESO: [u8; 11] = [0x6E, 0x88, 0x02, 0x00, 0xD6, 0x00, 0x00, 0x05, 0x00, 0x01, 0x66];
    const APAGADO: [u8; 11] = [0x6E, 0x88, 0x02, 0x00, 0xD6, 0x00, 0x00, 0x05, 0x00, 0x04, 0x63];
    const ACORDANDO: [u8; 11] = [0x01, 0xD6, 0x6A, 0, 0, 0, 0, 0, 0, 0, 0];

    #[test]
    fn entende_as_respostas_reais_e_ignora_lixo() {
        assert_eq!(PEDIDO, [0x82, 0x01, 0xD6, 0x6A]);
        assert_eq!((interpretar(&ACESO), interpretar(&APAGADO)), (Energia::Ligado, Energia::Desligado));
        assert_eq!((interpretar(&ACORDANDO), interpretar(&[0; 11])), (Energia::NaoSei, Energia::NaoSei));
        for i in 0..11 {
            let mut r = APAGADO;
            r[i] ^= 0x10;
            assert_eq!(interpretar(&r), Energia::NaoSei, "byte {i} corrompido");
        }
    }

    #[test]
    fn so_diz_apagado_com_todos_apagados() {
        use Energia::*;
        assert_eq!((juntar(&[]), juntar(&[NaoSei])), (None, None));
        assert_eq!((juntar(&[Desligado]), juntar(&[Ligado])), (Some(true), Some(false)));
        assert_eq!((juntar(&[Desligado, Ligado]), juntar(&[Desligado, NaoSei]), juntar(&[NaoSei, Ligado])), (Some(false), None, Some(false)));
    }

    /// So a consulta de energia, nos monitores deste PC.
    #[test]
    #[ignore]
    fn consulta_real() {
        for _ in 0..3 {
            let t = std::time::Instant::now();
            println!("{:?} em {:?}", desligados(), t.elapsed());
        }
    }
}