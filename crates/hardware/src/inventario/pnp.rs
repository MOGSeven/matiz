//! O que o Gerenciador de Dispositivos ja sabe. Nenhuma funcao daqui abre ou consulta um dispositivo.
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Properties::*;
use windows_sys::Win32::Foundation::DEVPROPKEY;

/// Nome que o proprio aparelho informou ao barramento quando foi ligado.
const NOME_NO_BARRAMENTO: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x540b947e_8b40_45bc_a8a2_6a0b894cbda2), pid: 4 };

#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct No {
    pub id: String,
    /// Nome que o Windows mostra.
    pub nome: String,
    pub nome_no_barramento: String,
    /// Igual em todos os nos do mesmo aparelho fisico.
    pub container: Option<u128>,
    /// Ids compativeis: dizem a classe USB de cada interface.
    pub compativeis: Vec<String>,
    pub classe: String,
}

fn largo(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Ids dos nos presentes de um enumerador ("USB", "PCI", "BTHENUM"...).
pub(crate) fn listar(enumerador: &str) -> Vec<String> {
    let filtro = largo(enumerador);
    let sinais = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut n = 0u32;
    // SAFETY: ponteiros validos e filtro terminado em zero.
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut n, filtro.as_ptr(), sinais) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut v = vec![0u16; n as usize + 256];
    // SAFETY: `v` tem o tamanho informado.
    if unsafe { CM_Get_Device_ID_ListW(filtro.as_ptr(), v.as_mut_ptr(), v.len() as u32, sinais) } != CR_SUCCESS {
        return Vec::new();
    }
    v.split(|c| *c == 0).filter(|p| !p.is_empty()).map(String::from_utf16_lossy).collect()
}

/// `None` quando o no nao esta mais presente.
pub(crate) fn localizar(id: &str) -> Option<u32> {
    let mut no = 0u32;
    // SAFETY: id terminado em zero e variavel local de saida.
    (unsafe { CM_Locate_DevNodeW(&mut no, largo(id).as_ptr(), CM_LOCATE_DEVNODE_NORMAL) } == CR_SUCCESS).then_some(no)
}

pub(crate) fn propriedade(no: u32, chave: &DEVPROPKEY, tipo: DEVPROPTYPE) -> Option<Vec<u8>> {
    let mut b = vec![0u8; 1024];
    let (mut t, mut n) = (0, b.len() as u32);
    // SAFETY: `b` tem `n` bytes; os demais ponteiros sao de variaveis locais.
    let mut r = unsafe { CM_Get_DevNode_PropertyW(no, chave, &mut t, b.as_mut_ptr(), &mut n, 0) };
    if r == CR_BUFFER_SMALL && n <= 1 << 16 {
        b = vec![0; n as usize];
        // SAFETY: idem, com o tamanho que o Windows pediu.
        r = unsafe { CM_Get_DevNode_PropertyW(no, chave, &mut t, b.as_mut_ptr(), &mut n, 0) };
    }
    b.truncate(n as usize);
    (r == CR_SUCCESS && t == tipo && !b.is_empty()).then_some(b)
}

fn textos(b: &[u8]) -> Vec<String> {
    let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    u.split(|c| *c == 0).map(|p| String::from_utf16_lossy(p).trim().to_string()).filter(|s| !s.is_empty()).collect()
}

pub(crate) fn texto(no: u32, chave: &DEVPROPKEY) -> Option<String> {
    textos(&propriedade(no, chave, DEVPROP_TYPE_STRING)?).into_iter().next()
}

fn consultar(id: String) -> Option<No> {
    let no = localizar(&id)?;
    let guid = |b: Vec<u8>| <[u8; 16]>::try_from(b).ok().map(|b| {
        // Os tres primeiros campos de um GUID ficam invertidos na memoria.
        let (a, resto) = b.split_at(8);
        let inicio = [a[3], a[2], a[1], a[0], a[5], a[4], a[7], a[6]];
        u128::from(u64::from_be_bytes(inicio)) << 64 | resto.iter().fold(0, |s, b| s << 8 | u128::from(*b))
    });
    Some(No {
        nome: texto(no, &DEVPKEY_Device_FriendlyName).or_else(|| texto(no, &DEVPKEY_Device_DeviceDesc)).unwrap_or_default(),
        nome_no_barramento: texto(no, &NOME_NO_BARRAMENTO).unwrap_or_default(),
        container: propriedade(no, &DEVPKEY_Device_ContainerId, DEVPROP_TYPE_GUID).and_then(guid),
        compativeis: propriedade(no, &DEVPKEY_Device_CompatibleIds, DEVPROP_TYPE_STRING | DEVPROP_TYPEMOD_LIST).map(|b| textos(&b)).unwrap_or_default(),
        classe: texto(no, &DEVPKEY_Device_Class).unwrap_or_default(),
        id,
    })
}

pub(crate) fn nos(enumerador: &str, filtro: impl Fn(&str) -> bool) -> Vec<No> {
    listar(enumerador).into_iter().filter(|id| filtro(&id.to_ascii_uppercase())).filter_map(consultar).collect()
}
