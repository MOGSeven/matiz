//! Camada HID do Windows: enumeracao sem privilegio, abertura compartilhada e E/S com prazo.
use crate::{ErroHw, Resultado};
use std::collections::BTreeMap;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{addr_of_mut, null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_BUFFER_SMALL, CR_SUCCESS};
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};

/// CTL_CODE(FILE_DEVICE_KEYBOARD, 100, METHOD_OUT_DIRECT, FILE_ANY_ACCESS). `HidD_GetFeature` faz o mesmo pedido,
/// mas esconde quantos bytes o dispositivo devolveu, e esse tamanho e a nossa principal conferencia.
const IOCTL_HID_GET_FEATURE: u32 = (0x0B << 16) | (100 << 2) | 2;
const PRAZO_FEATURE: Duration = Duration::from_secs(5);
const PRAZO_ESCRITA: Duration = Duration::from_secs(1);

/// Tamanhos em bytes ja incluem o byte do id do relatorio, como o Windows os informa. Zero = nao existe.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Caps {
    pub usage_page: u16,
    pub usage: u16,
    pub entrada: usize,
    pub saida: usize,
    pub feature: usize,
    /// Ids dos relatorios de saida declarados no descritor (0 = relatorios sem numero).
    pub ids_saida: Vec<u8>,
    /// Tamanho de cada relatorio de feature, por id. `feature` e so o maior deles; um relatorio pode ser bem menor.
    /// Zero = declarado, mas o Windows nao revela o tamanho.
    pub features: Vec<(u8, usize)>,
}

impl Caps {
    /// `None` quando o descritor nao tem um relatorio de feature com este id.
    pub fn tamanho_feature(&self, id: u8) -> Option<usize> {
        self.features.iter().find(|(i, _)| *i == id).map(|(_, n)| *n)
    }
}

/// Um elemento de um relatorio de feature: onde fica e o que significa.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Campo {
    pub relatorio: u8,
    /// Usage da colecao que contem o campo.
    pub colecao: u16,
    pub usage: u16,
    /// Posicao do bit menos significativo, contada do inicio do buffer (o id ocupa os bits 0 a 7).
    pub bit: usize,
    pub bits: usize,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct InterfaceHid {
    pub caminho: String,
    pub vid: u16,
    pub pid: u16,
    pub versao: u16,
    pub serie: String,
    pub produto: String,
    pub caps: Caps,
    /// Preenchido so para LampArray, o unico protocolo descrito campo a campo.
    pub campos: Vec<Campo>,
}

impl InterfaceHid {
    /// Numero da interface USB, tirado de "mi_02" no caminho; `None` quando o dispositivo tem uma so.
    pub fn interface_usb(&self) -> Option<u8> {
        let c = self.caminho.to_ascii_lowercase();
        let i = c.find("mi_")?;
        u8::from_str_radix(c.get(i + 3..i + 5)?, 16).ok()
    }

    /// Parte estavel para o id: o numero de serie ou, na falta dele, o caminho (fixo enquanto a porta nao muda).
    pub fn chave(&self) -> String {
        let s: String = self.serie.chars().filter(char::is_ascii_alphanumeric).take(64).collect();
        if s.is_empty() {
            format!("{:016x}", fnv(self.caminho.to_ascii_lowercase().bytes()))
        } else {
            s
        }
    }
}

/// Interface que nao pode ser consultada; o caminho permite decidir se ela interessa.
#[derive(Clone, PartialEq, Debug)]
pub struct FalhaHid {
    pub caminho: String,
    pub erro: ErroHw,
}

/// Acesso a uma interface HID. Os drivers so conhecem este trait, para que os testes confiram cada byte sem hardware.
pub trait Transporte: Send {
    fn caps(&self) -> &Caps;
    /// `dados[0]` e o id do relatorio e o tamanho tem de ser o declarado para esse id. O que falta ate a capability,
    /// que o Windows exige, e completado com zeros.
    fn enviar_feature(&mut self, dados: &[u8]) -> Resultado<()>;
    /// Devolve o que o dispositivo respondeu, com o id na frente. `tamanho` e so o espaco oferecido: quem chama deve
    /// conferir quantos bytes vieram.
    fn ler_feature(&mut self, id: u8, tamanho: usize) -> Resultado<Vec<u8>>;
    /// Relatorio de saida. Menor que a capability e completado com zeros; maior e erro.
    fn escrever(&mut self, dados: &[u8]) -> Resultado<()>;
    /// Proximo relatorio de entrada, ou `None` se o prazo vencer.
    fn ler(&mut self, prazo: Duration) -> Resultado<Option<Vec<u8>>>;
    /// Descarta relatorios de entrada antigos.
    fn limpar_entrada(&mut self) {}
    fn pausar(&mut self, tempo: Duration) {
        std::thread::sleep(tempo);
    }
    fn agora(&self) -> Instant {
        Instant::now()
    }
}

fn erro_win(codigo: u32) -> ErroHw {
    match codigo {
        ERROR_ACCESS_DENIED => ErroHw::AcessoNegado,
        ERROR_SHARING_VIOLATION => ErroHw::Ocupado,
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_DEVICE_NOT_CONNECTED | ERROR_NO_SUCH_DEVICE | ERROR_DEVICE_REMOVED | ERROR_DEV_NOT_EXIST | ERROR_OPERATION_ABORTED => ErroHw::Desconectado,
        WAIT_TIMEOUT => ErroHw::Falha("o dispositivo USB não respondeu a tempo".into()),
        c => ErroHw::Falha(format!("falha na comunicação USB (código {c})")),
    }
}

fn ultimo_erro() -> u32 {
    // SAFETY: funcao sem argumentos nem efeitos.
    unsafe { GetLastError() }
}

/// O Windows recusa buffer menor que a capability e corta em silencio o maior.
fn ajustar(dados: &[u8], tamanho: usize) -> Resultado<Vec<u8>> {
    if tamanho == 0 || dados.is_empty() {
        return Err(ErroHw::NaoSuportado);
    }
    if dados.len() > tamanho {
        return Err(ErroHw::Recusado(format!("pacote de {} bytes não cabe no relatório de {tamanho}", dados.len())));
    }
    let mut v = dados.to_vec();
    v.resize(tamanho, 0);
    Ok(v)
}

/// Pacote de feature pronto para o Windows, desde que tenha o tamanho que o descritor declara para o id.
fn preparar_feature(dados: &[u8], c: &Caps) -> Resultado<Vec<u8>> {
    if let (Some(&id), false) = (dados.first(), c.features.is_empty()) {
        match c.tamanho_feature(id) {
            None => return Err(ErroHw::Recusado(format!("o dispositivo não tem o relatório {id:#04x}"))),
            Some(n) if n != 0 && n != dados.len() => return Err(ErroHw::Recusado(format!("o relatório {id:#04x} tem {n} bytes e o pacote, {}", dados.len()))),
            _ => {}
        }
    }
    ajustar(dados, c.feature)
}

/// Se o Windows contar o buffer inteiro em vez do relatorio, sobra uma cauda de zeros depois do tamanho declarado; so
/// ela e removida. Resposta curta, ou com dados alem do declarado, fica como veio para ser recusada por quem a pediu.
fn recortar(mut v: Vec<u8>, declarado: Option<usize>) -> Vec<u8> {
    if let Some(n) = declarado.filter(|n| (1..v.len()).contains(n)) {
        if v[n..].iter().all(|b| *b == 0) {
            v.truncate(n);
        }
    }
    v
}

fn guid_hid() -> GUID {
    let mut g = GUID::from_u128(0);
    // SAFETY: `g` e um GUID valido para escrita.
    unsafe { HidD_GetHidGuid(&mut g) };
    g
}

/// Lista bruta de interfaces HID presentes, separadas por zero. Nao abre nenhum dispositivo.
fn lista_bruta() -> Option<Vec<u16>> {
    let guid = guid_hid();
    // Um dispositivo pode chegar entre as duas chamadas; nesse caso o tamanho muda e tentamos de novo.
    for _ in 0..4 {
        let mut n = 0u32;
        // SAFETY: ponteiros validos; id nulo significa "todos".
        if unsafe { CM_Get_Device_Interface_List_SizeW(&mut n, &guid, null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } != CR_SUCCESS {
            return None;
        }
        let mut v = vec![0u16; n as usize + 64];
        // SAFETY: `v` tem o tamanho informado.
        match unsafe { CM_Get_Device_Interface_ListW(&guid, null(), v.as_mut_ptr(), v.len() as u32, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) } {
            CR_SUCCESS => return Some(v),
            CR_BUFFER_SMALL => continue,
            _ => return None,
        }
    }
    None
}

fn fnv(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Independe da ordem em que o Windows devolve a lista.
fn resumir(lista: &[u16]) -> u64 {
    lista.split(|&c| c == 0).filter(|p| !p.is_empty()).fold(0, |s, p| s.wrapping_add(fnv(p.iter().flat_map(|c| c.to_le_bytes()))))
}

/// Impressao digital da lista de interfaces HID. Nao abre nenhum dispositivo.
pub fn assinatura() -> u64 {
    lista_bruta().map_or(0, |l| resumir(&l))
}

/// Le atributos e capacidades de todas as interfaces, abertas sem direito de leitura nem escrita. Textos e campos
/// custam trafego USB, entao so sao pedidos para as interfaces aceitas por `detalhar`.
pub fn enumerar(detalhar: impl Fn(&InterfaceHid) -> bool) -> Resultado<Vec<Result<InterfaceHid, FalhaHid>>> {
    let lista = lista_bruta().ok_or_else(|| ErroHw::Falha("o Windows não informou a lista de dispositivos USB".into()))?;
    Ok(lista
        .split(|&c| c == 0)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let caminho = String::from_utf16_lossy(p);
            consultar(&caminho, &detalhar).map_err(|erro| FalhaHid { caminho, erro })
        })
        .collect())
}

fn abrir_alca(caminho: &str, acesso: u32, sinalizadores: u32) -> Resultado<OwnedHandle> {
    let w: Vec<u16> = caminho.encode_utf16().chain([0]).collect();
    // SAFETY: caminho terminado em zero; demais ponteiros opcionais nulos.
    let h = unsafe { CreateFileW(w.as_ptr(), acesso, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, sinalizadores, null_mut()) };
    if h == INVALID_HANDLE_VALUE {
        return Err(erro_win(ultimo_erro()));
    }
    // SAFETY: handle valido, recem-criado e de posse exclusiva.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}

/// Descritor ja analisado pelo Windows.
struct Analise(PHIDP_PREPARSED_DATA);

impl Drop for Analise {
    fn drop(&mut self) {
        // SAFETY: obtido de HidD_GetPreparsedData e liberado uma unica vez.
        unsafe { HidD_FreePreparsedData(self.0) };
    }
}

fn consultar(caminho: &str, detalhar: &impl Fn(&InterfaceHid) -> bool) -> Resultado<InterfaceHid> {
    let alca = abrir_alca(caminho, 0, 0)?;
    let h = alca.as_raw_handle();
    let mut a = HIDD_ATTRIBUTES { Size: size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
    // SAFETY: handle HID aberto e estrutura com tamanho preenchido.
    if !unsafe { HidD_GetAttributes(h, &mut a) } {
        return Err(erro_win(ultimo_erro()));
    }
    let mut p: PHIDP_PREPARSED_DATA = 0;
    // SAFETY: handle HID aberto; `p` recebe o ponteiro a liberar.
    if !unsafe { HidD_GetPreparsedData(h, &mut p) } {
        return Err(erro_win(ultimo_erro()));
    }
    let analise = Analise(p);
    let mut c = HIDP_CAPS::default();
    // SAFETY: dados analisados validos enquanto `analise` existir.
    if unsafe { HidP_GetCaps(analise.0, &mut c) } != HIDP_STATUS_SUCCESS {
        return Err(ErroHw::Falha("descritor USB inválido".into()));
    }
    let features = tamanhos(&caps_valor(&analise, HidP_Feature, c.NumberFeatureValueCaps), &caps_botao(&analise, HidP_Feature, c.NumberFeatureButtonCaps));
    let mut i = InterfaceHid {
        caminho: caminho.into(),
        vid: a.VendorID,
        pid: a.ProductID,
        versao: a.VersionNumber,
        caps: Caps {
            usage_page: c.UsagePage,
            usage: c.Usage,
            entrada: c.InputReportByteLength.into(),
            saida: c.OutputReportByteLength.into(),
            feature: c.FeatureReportByteLength.into(),
            ids_saida: ids(&analise, HidP_Output, c.NumberOutputValueCaps, c.NumberOutputButtonCaps),
            features,
        },
        ..Default::default()
    };
    if detalhar(&i) {
        // SAFETY: `texto` passa um buffer valido e o seu tamanho em bytes.
        i.serie = texto(|b, n| unsafe { HidD_GetSerialNumberString(h, b, n) });
        // SAFETY: idem.
        i.produto = texto(|b, n| unsafe { HidD_GetProductString(h, b, n) });
        if i.caps.usage_page == HID_USAGE_PAGE_LIGHTING_ILLUMINATION {
            i.campos = mapear(&analise, &c);
            contar_vaos(&mut i.caps.features, &i.campos);
        }
    }
    Ok(i)
}

/// Le um texto do descritor; `ler` recebe buffer e tamanho em bytes. Falha vira texto vazio.
fn texto(ler: impl FnOnce(*mut core::ffi::c_void, u32) -> bool) -> String {
    let mut b = [0u16; 256];
    if !ler(b.as_mut_ptr().cast(), size_of_val(&b) as u32) {
        return String::new();
    }
    let fim = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf16_lossy(&b[..fim]).trim().to_string()
}

fn caps_valor(a: &Analise, tipo: HIDP_REPORT_TYPE, mut n: u16) -> Vec<HIDP_VALUE_CAPS> {
    let mut v = vec![HIDP_VALUE_CAPS::default(); n.into()];
    // SAFETY: `v` tem `n` posicoes; com n = 0 nada e chamado.
    if n == 0 || unsafe { HidP_GetValueCaps(tipo, v.as_mut_ptr(), &mut n, a.0) } != HIDP_STATUS_SUCCESS {
        return Vec::new();
    }
    v.truncate(n.into());
    v
}

fn caps_botao(a: &Analise, tipo: HIDP_REPORT_TYPE, mut n: u16) -> Vec<HIDP_BUTTON_CAPS> {
    let mut v = vec![HIDP_BUTTON_CAPS::default(); n.into()];
    // SAFETY: `v` tem `n` posicoes; com n = 0 nada e chamado.
    if n == 0 || unsafe { HidP_GetButtonCaps(tipo, v.as_mut_ptr(), &mut n, a.0) } != HIDP_STATUS_SUCCESS {
        return Vec::new();
    }
    v.truncate(n.into());
    v
}

fn ids(a: &Analise, tipo: HIDP_REPORT_TYPE, valores: u16, botoes: u16) -> Vec<u8> {
    let mut v: Vec<u8> = caps_valor(a, tipo, valores).iter().map(|c| c.ReportID).chain(caps_botao(a, tipo, botoes).iter().map(|c| c.ReportID)).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Soma os bits de cada relatorio e acrescenta o byte do id. Bits de enchimento nao aparecem nas capacidades, entao
/// um relatorio que os tenha sai menor do que e.
fn tamanhos(valores: &[HIDP_VALUE_CAPS], botoes: &[HIDP_BUTTON_CAPS]) -> Vec<(u8, usize)> {
    let quantos = |faixa: bool, min: u16, max: u16, repeticoes: u16| usize::from(repeticoes).max(if faixa { usize::from(max.saturating_sub(min)) + 1 } else { 1 });
    let valores = valores.iter().map(|v| {
        // SAFETY: a uniao e so de inteiros de 16 bits.
        let f = unsafe { v.Anonymous.Range };
        // Usages alternativos descrevem os mesmos bits: somar contaria em dobro.
        (v.ReportID, (!v.IsAlias).then(|| usize::from(v.BitSize) * quantos(v.IsRange, f.UsageMin, f.UsageMax, v.ReportCount)))
    });
    let botoes = botoes.iter().map(|b| {
        // SAFETY: a uniao e so de inteiros de 16 bits.
        let f = unsafe { b.Anonymous.Range };
        // Sem o bit 1 (Variable) e uma lista de botoes, e o Windows nao diz quantos bits cada posicao ocupa.
        (b.ReportID, (!b.IsAlias && b.BitField & 2 != 0).then(|| quantos(b.IsRange, f.UsageMin, f.UsageMax, b.ReportCount)))
    });
    let mut soma: BTreeMap<u8, Option<usize>> = BTreeMap::new();
    for (id, bits) in valores.chain(botoes) {
        let s = soma.entry(id).or_insert(Some(0));
        *s = s.zip(bits).map(|(a, b)| a + b);
    }
    soma.into_iter().map(|(id, bits)| (id, bits.map_or(0, |b| b.div_ceil(8) + 1))).collect()
}

/// Onde a posicao dos campos e conhecida, inclui o enchimento que fica entre eles.
fn contar_vaos(features: &mut [(u8, usize)], campos: &[Campo]) {
    for (id, n) in features.iter_mut().filter(|(_, n)| *n > 0) {
        let fim = campos.iter().filter(|c| c.relatorio == *id).map(|c| (c.bit + c.bits).div_ceil(8)).max();
        *n = (*n).max(fim.unwrap_or(0));
    }
}

/// Primeiro bit aceso depois do byte do id.
fn primeiro_bit(relatorio: &[u8]) -> Option<usize> {
    (8..relatorio.len() * 8).find(|b| relatorio[b / 8] >> (b % 8) & 1 == 1)
}

/// O Windows nao informa a posicao dos campos. Para descobri-la, preenchemos cada campo com uns em um relatorio
/// vazio, so na memoria, e olhamos onde os bits apareceram. Nada e enviado ao dispositivo.
fn mapear(a: &Analise, c: &HIDP_CAPS) -> Vec<Campo> {
    let tamanho = usize::from(c.FeatureReportByteLength);
    let mut campos = Vec::new();
    if tamanho == 0 {
        return campos;
    }
    let dado = |id: u8, indice: u16, botao: bool| {
        let mut r = vec![0u8; tamanho];
        r[0] = id;
        let mut d = HIDP_DATA { DataIndex: indice, ..Default::default() };
        if botao {
            d.Anonymous.On = true;
        } else {
            d.Anonymous.RawValue = u32::MAX;
        }
        let mut n = 1u32;
        // SAFETY: um item valido em `d` e relatorio mutavel com o tamanho da capability.
        let s = unsafe { HidP_SetData(HidP_Feature, &mut d, &mut n, a.0, r.as_mut_ptr(), tamanho as u32) };
        (s == HIDP_STATUS_SUCCESS).then(|| primeiro_bit(&r)).flatten()
    };
    for v in caps_valor(a, HidP_Feature, c.NumberFeatureValueCaps).iter().filter(|v| !v.IsAlias) {
        let bits = usize::from(v.BitSize);
        // SAFETY: as duas faces da uniao sao so inteiros de 16 bits.
        let (faixa, unico) = unsafe { (v.Anonymous.Range, v.Anonymous.NotRange) };
        if !v.IsRange && v.ReportCount > 1 {
            let n = usize::from(v.ReportCount);
            let uns = vec![0xFFu8; (bits * n).div_ceil(8)];
            let mut r = vec![0u8; tamanho];
            r[0] = v.ReportID;
            // SAFETY: `uns` tem o tamanho exigido e `r`, o tamanho da capability.
            let s = unsafe { HidP_SetUsageValueArray(HidP_Feature, v.UsagePage, v.LinkCollection, unico.Usage, uns.as_ptr(), uns.len() as u16, a.0, r.as_mut_ptr(), tamanho as u32) };
            if let Some(b) = (s == HIDP_STATUS_SUCCESS).then(|| primeiro_bit(&r)).flatten() {
                campos.extend((0..n).map(|k| Campo { relatorio: v.ReportID, colecao: v.LinkUsage, usage: unico.Usage, bit: b + k * bits, bits }));
            }
            continue;
        }
        let (usage, indice, n) = if v.IsRange { (faixa.UsageMin, faixa.DataIndexMin, faixa.UsageMax.saturating_sub(faixa.UsageMin)) } else { (unico.Usage, unico.DataIndex, 0) };
        for k in 0..=n {
            if let Some(bit) = dado(v.ReportID, indice.saturating_add(k), false) {
                campos.push(Campo { relatorio: v.ReportID, colecao: v.LinkUsage, usage: usage.saturating_add(k), bit, bits });
            }
        }
    }
    for b in caps_botao(a, HidP_Feature, c.NumberFeatureButtonCaps).iter().filter(|b| !b.IsAlias && !b.IsRange) {
        // SAFETY: a uniao e so de inteiros de 16 bits.
        let unico = unsafe { b.Anonymous.NotRange };
        if let Some(bit) = dado(b.ReportID, unico.DataIndex, true) {
            campos.push(Campo { relatorio: b.ReportID, colecao: b.LinkUsage, usage: unico.Usage, bit, bits: 1 });
        }
    }
    campos.sort_by_key(|c| (c.relatorio, c.bit));
    campos
}

/// Interface aberta para leitura e escrita, sem impedir outros programas de usa-la.
pub struct DispositivoHid {
    alca: OwnedHandle,
    evento: OwnedHandle,
    caps: Caps,
}

impl DispositivoHid {
    pub fn abrir(i: &InterfaceHid) -> Resultado<Self> {
        let alca = abrir_alca(&i.caminho, GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED)?;
        // SAFETY: evento anonimo, de reinicio manual, como GetOverlappedResult exige.
        let e = unsafe { CreateEventW(null(), 1, 0, null()) };
        if e.is_null() {
            return Err(erro_win(ultimo_erro()));
        }
        // SAFETY: handle valido, recem-criado e de posse exclusiva.
        Ok(Self { alca, evento: unsafe { OwnedHandle::from_raw_handle(e) }, caps: i.caps.clone() })
    }

    /// Dispara uma operacao assincrona e so retorna quando o Windows terminou de usar o buffer, mesmo no estouro do
    /// prazo. Por isso `disparar` pode usar ponteiros para buffers do chamador.
    fn executar(&mut self, prazo: Duration, disparar: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32) -> Result<usize, u32> {
        let (h, e) = (self.alca.as_raw_handle(), self.evento.as_raw_handle());
        let mut ov = OVERLAPPED { hEvent: e, ..Default::default() };
        let pov = addr_of_mut!(ov);
        let mut cancelado = false;
        if disparar(h, pov) == 0 {
            let erro = ultimo_erro();
            if erro != ERROR_IO_PENDING {
                return Err(erro);
            }
            // SAFETY: evento e OVERLAPPED vivos ate o fim desta funcao.
            unsafe {
                if WaitForSingleObject(e, prazo.as_millis().min(60_000) as u32) != WAIT_OBJECT_0 {
                    cancelado = true;
                    CancelIoEx(h, pov);
                }
            }
        }
        let mut n = 0u32;
        // SAFETY: espera o fim real (inclusive do cancelamento) antes de devolver buffer e OVERLAPPED ao chamador.
        if unsafe { GetOverlappedResult(h, pov, &mut n, 1) } == 0 {
            let erro = ultimo_erro();
            return Err(if cancelado && erro == ERROR_OPERATION_ABORTED { WAIT_TIMEOUT } else { erro });
        }
        Ok(n as usize)
    }

    fn obter_feature(&mut self, id: u8, tamanho: usize) -> Result<Vec<u8>, u32> {
        let mut b = vec![0u8; tamanho];
        b[0] = id;
        let p = b.as_mut_ptr();
        // SAFETY: `b` vive ate o fim de `executar`, que espera o termino da operacao.
        let n = self.executar(PRAZO_FEATURE, |h, ov| unsafe { DeviceIoControl(h, IOCTL_HID_GET_FEATURE, p.cast(), tamanho as u32, p.cast(), tamanho as u32, null_mut(), ov) })?;
        // Sem id numerado, o byte zero da frente nao entra na contagem do Windows.
        b.truncate(if id == 0 { (n + 1).min(tamanho) } else { n });
        Ok(b)
    }
}

impl Transporte for DispositivoHid {
    fn caps(&self) -> &Caps {
        &self.caps
    }

    fn enviar_feature(&mut self, dados: &[u8]) -> Resultado<()> {
        let b = preparar_feature(dados, &self.caps)?;
        // SAFETY: buffer com o tamanho exato da capability; a chamada so retorna ao terminar.
        if unsafe { HidD_SetFeature(self.alca.as_raw_handle(), b.as_ptr().cast(), b.len() as u32) } {
            Ok(())
        } else {
            Err(erro_win(ultimo_erro()))
        }
    }

    fn ler_feature(&mut self, id: u8, tamanho: usize) -> Resultado<Vec<u8>> {
        if self.caps.feature == 0 || tamanho == 0 {
            return Err(ErroHw::NaoSuportado);
        }
        let r = match self.obter_feature(id, tamanho) {
            // So leitura: se o Windows exigir o tamanho da capability, repete com ele.
            Err(ERROR_INVALID_PARAMETER | ERROR_INSUFFICIENT_BUFFER | ERROR_BAD_LENGTH | ERROR_INVALID_USER_BUFFER) if tamanho < self.caps.feature => self.obter_feature(id, self.caps.feature),
            r => r,
        };
        r.map(|v| recortar(v, self.caps.tamanho_feature(id))).map_err(erro_win)
    }

    fn escrever(&mut self, dados: &[u8]) -> Resultado<()> {
        let b = ajustar(dados, self.caps.saida)?;
        // SAFETY: `b` vive ate o fim de `executar`, que espera o termino da operacao.
        let n = self.executar(PRAZO_ESCRITA, |h, ov| unsafe { WriteFile(h, b.as_ptr(), b.len() as u32, null_mut(), ov) }).map_err(erro_win)?;
        if n == b.len() {
            Ok(())
        } else {
            Err(ErroHw::Falha(format!("o dispositivo aceitou só {n} de {} bytes", b.len())))
        }
    }

    fn ler(&mut self, prazo: Duration) -> Resultado<Option<Vec<u8>>> {
        if self.caps.entrada == 0 {
            return Err(ErroHw::NaoSuportado);
        }
        let mut b = vec![0u8; self.caps.entrada];
        let (p, t) = (b.as_mut_ptr(), b.len() as u32);
        // SAFETY: `b` vive ate o fim de `executar`, que espera o termino da operacao.
        match self.executar(prazo, |h, ov| unsafe { ReadFile(h, p, t, null_mut(), ov) }) {
            Ok(n) => {
                b.truncate(n);
                Ok(Some(b))
            }
            Err(WAIT_TIMEOUT) => Ok(None),
            Err(e) => Err(erro_win(e)),
        }
    }

    fn limpar_entrada(&mut self) {
        // SAFETY: handle HID aberto; falha aqui so deixa relatorios antigos na fila.
        unsafe { HidD_FlushQueue(self.alca.as_raw_handle()) };
    }
}

#[cfg(test)]
pub mod falso {
    use super::*;
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex, MutexGuard};

    /// Relatorios de feature da MSI PRO B650M-P (0DB0:0076, pagina 1, usage 0), lidos do descritor da placa real.
    pub const FEATURES_7E27: [(u8, usize); 8] = [(0x52, 185), (0x53, 725), (0x80, 242), (0x81, 242), (0x82, 242), (0xA0, 761), (0xA1, 761), (0xA2, 761)];

    #[derive(Clone, PartialEq, Debug)]
    pub enum Op {
        Feature(Vec<u8>),
        Leitura(u8),
        Saida(Vec<u8>),
        Pausa(u64),
    }

    /// Recebe o pacote escrito e devolve o relatorio de feature que passa a valer.
    type Reacao = Box<dyn FnMut(&[u8]) -> Option<(u8, Vec<u8>)> + Send>;

    /// Recebe o relatorio de saida e devolve os de entrada que o dispositivo manda em seguida.
    type Resposta = Box<dyn FnMut(&[u8]) -> Vec<Vec<u8>> + Send>;

    pub struct Estado {
        pub ops: Vec<Op>,
        pub features: HashMap<u8, Vec<u8>>,
        pub entradas: VecDeque<Vec<u8>>,
        /// Quando presente, a proxima escrita falha com este erro.
        pub falha: Option<ErroHw>,
        pub reacao: Option<Reacao>,
        pub resposta: Option<Resposta>,
        pub relogio: Instant,
    }

    /// Guarda cada operacao e devolve respostas prontas. O relogio so anda quando o teste ou uma pausa manda.
    #[derive(Clone)]
    pub struct Falso {
        caps: Caps,
        estado: Arc<Mutex<Estado>>,
    }

    impl Falso {
        pub fn novo(caps: Caps) -> Self {
            let estado = Estado { ops: Vec::new(), features: HashMap::new(), entradas: VecDeque::new(), falha: None, reacao: None, resposta: None, relogio: Instant::now() };
            Self { caps, estado: Arc::new(Mutex::new(estado)) }
        }

        pub fn estado(&self) -> MutexGuard<'_, Estado> {
            self.estado.lock().unwrap()
        }

        pub fn avancar(&self, ms: u64) {
            self.estado().relogio += Duration::from_millis(ms);
        }

        /// Entrega as operacoes registradas e limpa o registro.
        pub fn tomar(&self) -> Vec<Op> {
            std::mem::take(&mut self.estado().ops)
        }

        /// So o que foi escrito no dispositivo, na ordem.
        pub fn escritas(&self) -> Vec<Vec<u8>> {
            self.tomar()
                .into_iter()
                .filter_map(|o| match o {
                    Op::Feature(d) | Op::Saida(d) => Some(d),
                    _ => None,
                })
                .collect()
        }
    }

    impl Transporte for Falso {
        fn caps(&self) -> &Caps {
            &self.caps
        }
        fn enviar_feature(&mut self, dados: &[u8]) -> Resultado<()> {
            preparar_feature(dados, &self.caps)?;
            let mut e = self.estado();
            if let Some(f) = e.falha.take() {
                return Err(f);
            }
            e.ops.push(Op::Feature(dados.to_vec()));
            if let Some(mut r) = e.reacao.take() {
                if let Some((id, v)) = r(dados) {
                    e.features.insert(id, v);
                }
                e.reacao = Some(r);
            }
            Ok(())
        }
        fn ler_feature(&mut self, id: u8, tamanho: usize) -> Resultado<Vec<u8>> {
            let mut e = self.estado();
            e.ops.push(Op::Leitura(id));
            let mut v = e.features.get(&id).cloned().ok_or(ErroHw::Falha("sem resposta".into()))?;
            v.truncate(tamanho);
            Ok(recortar(v, self.caps.tamanho_feature(id)))
        }
        fn escrever(&mut self, dados: &[u8]) -> Resultado<()> {
            ajustar(dados, self.caps.saida)?;
            let mut e = self.estado();
            if let Some(f) = e.falha.take() {
                return Err(f);
            }
            e.ops.push(Op::Saida(dados.to_vec()));
            if let Some(mut r) = e.resposta.take() {
                // Sem segurar o estado: a resposta pode chegar tambem a outros transportes falsos.
                drop(e);
                let novas = r(dados);
                let mut e = self.estado();
                e.entradas.extend(novas);
                e.resposta = Some(r);
            }
            Ok(())
        }
        /// Sem nada na fila, o prazo inteiro passa.
        fn ler(&mut self, prazo: Duration) -> Resultado<Option<Vec<u8>>> {
            let mut e = self.estado();
            let r = e.entradas.pop_front();
            if r.is_none() {
                e.relogio += prazo;
            }
            Ok(r)
        }
        fn limpar_entrada(&mut self) {
            self.estado().entradas.clear();
        }
        fn pausar(&mut self, tempo: Duration) {
            let mut e = self.estado();
            e.relogio += tempo;
            e.ops.push(Op::Pausa(tempo.as_millis() as u64));
        }
        fn agora(&self) -> Instant {
            self.estado().relogio
        }
    }
}

#[cfg(test)]
mod testes {
    use super::falso::FEATURES_7E27;
    use super::*;

    #[test]
    fn ajuste_completa_com_zeros_e_recusa_excesso() {
        assert_eq!(ajustar(&[0x52, 1], 4), Ok(vec![0x52, 1, 0, 0]));
        assert_eq!(ajustar(&[1, 2], 2), Ok(vec![1, 2]));
        assert!(matches!(ajustar(&[0; 5], 4), Err(ErroHw::Recusado(_))));
        assert_eq!(ajustar(&[1], 0), Err(ErroHw::NaoSuportado));
        assert_eq!(ajustar(&[], 8), Err(ErroHw::NaoSuportado));
    }

    fn valor(id: u8, bits: u16, repeticoes: u16) -> HIDP_VALUE_CAPS {
        HIDP_VALUE_CAPS { ReportID: id, BitSize: bits, ReportCount: repeticoes, ..Default::default() }
    }

    #[test]
    fn tamanho_de_cada_relatorio_da_placa_real() {
        let v: Vec<_> = FEATURES_7E27.iter().rev().map(|&(id, n)| valor(id, 8, n as u16 - 1)).collect();
        assert_eq!(tamanhos(&v, &[]), FEATURES_7E27);
    }

    #[test]
    fn tamanho_soma_valores_e_botoes() {
        let mut faixa = valor(1, 16, 1);
        faixa.IsRange = true;
        faixa.Anonymous.Range = HIDP_VALUE_CAPS_0_0 { UsageMin: 10, UsageMax: 12, ..Default::default() };
        let mut botoes = HIDP_BUTTON_CAPS { ReportID: 1, IsRange: true, BitField: 2, ..Default::default() };
        botoes.Anonymous.Range = HIDP_BUTTON_CAPS_0_0 { UsageMin: 1, UsageMax: 3, ..Default::default() };
        // 3 valores de 16 bits + 3 botoes = 51 bits = 7 bytes, mais o id.
        assert_eq!(tamanhos(&[faixa, valor(2, 4, 1)], &[botoes]), [(1, 8), (2, 2)]);
        // Lista de botoes e usages alternativos: o relatorio aparece, mas sem tamanho.
        let lista = HIDP_BUTTON_CAPS { ReportID: 3, ReportCount: 6, ..Default::default() };
        let alternativo = HIDP_VALUE_CAPS { IsAlias: true, ..valor(4, 8, 1) };
        assert_eq!(tamanhos(&[valor(3, 8, 1), alternativo, valor(4, 8, 1)], &[lista]), [(3, 0), (4, 0)]);
        let mut f = vec![(5, 3), (6, 0)];
        contar_vaos(&mut f, &[Campo { relatorio: 5, colecao: 0, usage: 1, bit: 32, bits: 8 }, Campo { relatorio: 6, colecao: 0, usage: 1, bit: 8, bits: 8 }]);
        assert_eq!(f, [(5, 5), (6, 0)]);
    }

    #[test]
    fn feature_exige_o_tamanho_declarado_e_completa_ate_a_capability() {
        let c = Caps { feature: 761, features: FEATURES_7E27.to_vec(), ..Default::default() };
        let pacote = |id: u8, n: usize| {
            let mut v = vec![0xEE; n];
            v[0] = id;
            v
        };
        for (id, n) in FEATURES_7E27 {
            let p = preparar_feature(&pacote(id, n), &c).unwrap();
            assert_eq!((p.len(), &p[..n]), (761, pacote(id, n).as_slice()));
            assert!(p[n..].iter().all(|b| *b == 0));
            for errado in [1, n - 1, n + 1, 762] {
                assert!(matches!(preparar_feature(&pacote(id, errado), &c), Err(ErroHw::Recusado(_))), "{id:#x} {errado}");
            }
        }
        assert!(matches!(preparar_feature(&pacote(0x51, 761), &c), Err(ErroHw::Recusado(_))));
        // Sem informacao do descritor vale so a capability.
        let c = Caps { feature: 8, ..Default::default() };
        assert_eq!(preparar_feature(&[1, 2], &c).unwrap().len(), 8);
        let c = Caps { feature: 8, features: vec![(1, 0)], ..Default::default() };
        assert_eq!(preparar_feature(&[1, 2], &c).unwrap().len(), 8);
    }

    #[test]
    fn resposta_so_perde_a_cauda_de_zeros() {
        let resposta = |n: usize, total: usize| {
            let mut v = vec![0x52; n];
            v.resize(total, 0);
            v
        };
        for total in [185, 200, 761] {
            assert_eq!(recortar(resposta(185, total), Some(185)), resposta(185, 185));
        }
        // Dados alem do declarado, resposta curta e tamanho desconhecido ficam como vieram.
        for (v, d) in [(resposta(186, 761), Some(185)), (resposta(184, 184), Some(185)), (resposta(185, 761), None), (resposta(185, 761), Some(0))] {
            assert_eq!(recortar(v.clone(), d), v);
        }
    }

    #[test]
    fn assinatura_nao_depende_da_ordem() {
        let l = |t: &str| t.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(resumir(&l("abc\0def\0\0")), resumir(&l("def\0abc\0\0\0\0")));
        assert_ne!(resumir(&l("abc\0def\0\0")), resumir(&l("abc\0\0")));
        assert_ne!(resumir(&l("abc\0\0")), resumir(&l("abd\0\0")));
    }

    #[test]
    fn interface_usb_e_chave() {
        let mut i = InterfaceHid { caminho: r"\\?\HID#VID_372E&PID_103E&MI_02&Col01#8&1#{guid}".into(), ..Default::default() };
        assert_eq!(i.interface_usb(), Some(2));
        assert_eq!(i.chave().len(), 16);
        i.serie = " 1A2B3C-0D ".into();
        assert_eq!(i.chave(), "1A2B3C0D");
        i.caminho = r"\\?\hid#vid_0db0&pid_0076#7&2#{guid}".into();
        assert_eq!(i.interface_usb(), None);
        i.caminho = "mi_é".into();
        assert_eq!(i.interface_usb(), None);
    }

    #[test]
    fn erros_do_windows() {
        assert_eq!(erro_win(ERROR_ACCESS_DENIED), ErroHw::AcessoNegado);
        assert_eq!(erro_win(ERROR_DEVICE_NOT_CONNECTED), ErroHw::Desconectado);
        assert_eq!(erro_win(ERROR_SHARING_VIOLATION), ErroHw::Ocupado);
        assert!(matches!(erro_win(31), ErroHw::Falha(_)));
        assert_eq!(IOCTL_HID_GET_FEATURE, 0xB0192);
    }
}
