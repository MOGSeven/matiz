//! Informacoes e metricas do PC, so leitura. Percentuais vao de 0 a 100.
use crate::barramento::{texto_limpo, Biblioteca};
use matiz_nucleo::{MetricasGpu, ResumoSistema};
use std::collections::BTreeSet;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CR_SUCCESS};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, GlobalMemoryStatusEx, MEMORYSTATUSEX, RSMB};
use windows_sys::Win32::System::Threading::GetSystemTimes;

/// Coletor com estado (uso de CPU e diferenca entre duas leituras).
#[derive(Default)]
pub struct Coletor {
    /// (ocioso, total) da leitura anterior, em unidades de 100 ns.
    tempos: Option<(u64, u64)>,
}

impl Coletor {
    pub fn novo() -> Self {
        Self::default()
    }

    /// O uso de CPU vem `None` na primeira leitura, porque e a diferenca entre duas.
    pub fn ler(&mut self) -> ResumoSistema {
        let fixo = smbios();
        let (ram_usada_mb, ram_total_mb) = memoria().unwrap_or_default();
        ResumoSistema {
            placa_mae: [fixo.placa_fabricante.as_str(), fixo.placa_modelo.as_str()].join(" ").trim().to_string(),
            bios: [fixo.bios_versao.as_str(), fixo.bios_data.as_str()].join(" ").trim().to_string(),
            cpu: cpu().to_string(),
            uso_cpu: self.uso_cpu(),
            ram_usada_mb,
            ram_total_mb,
            gpus: nvml().map(|n| n.todas()).unwrap_or_default(),
        }
    }

    /// Temperatura da GPU principal, leitura barata para o efeito Temperatura.
    pub fn temperatura_gpu(&mut self) -> Option<f32> {
        let n = nvml()?;
        n.temperatura(n.dispositivo(0)?)
    }

    fn uso_cpu(&mut self) -> Option<f32> {
        let agora = tempos_cpu()?;
        let antes = self.tempos.replace(agora)?;
        uso_entre(antes, agora)
    }
}

fn uso_entre(antes: (u64, u64), agora: (u64, u64)) -> Option<f32> {
    let total = agora.1.checked_sub(antes.1).filter(|t| *t > 0)?;
    let ocioso = agora.0.saturating_sub(antes.0).min(total);
    Some((total - ocioso) as f32 * 100.0 / total as f32)
}

fn tempos_cpu() -> Option<(u64, u64)> {
    let mut t = [FILETIME::default(); 3];
    let [ocioso, nucleo, usuario] = &mut t;
    // SAFETY: tres ponteiros de saida validos.
    if unsafe { GetSystemTimes(ocioso, nucleo, usuario) } == 0 {
        return None;
    }
    let n = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    // O tempo de nucleo ja inclui o ocioso.
    Some((n(ocioso), n(nucleo).wrapping_add(n(usuario))))
}

/// (usada, total) em MB.
fn memoria() -> Option<(u64, u64)> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: estrutura valida com o tamanho preenchido.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then(|| (m.ullTotalPhys.saturating_sub(m.ullAvailPhys) >> 20, m.ullTotalPhys >> 20))
}

fn cpu() -> &'static str {
    static NOME: OnceLock<String> = OnceLock::new();
    NOME.get_or_init(|| texto_do_registro(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default().trim().to_string())
}

/// Le um REG_SZ de HKLM.
pub(crate) fn texto_do_registro(chave: &str, valor: &str) -> Option<String> {
    let (chave, valor) = (utf16(chave), utf16(valor));
    let mut texto = [0u16; 1024];
    let mut bytes = size_of_val(&texto) as u32;
    // SAFETY: textos terminados em zero e buffer com o tamanho informado.
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, chave.as_ptr(), valor.as_ptr(), RRF_RT_REG_SZ, null_mut(), texto.as_mut_ptr().cast(), &mut bytes) };
    (r == 0).then(|| de_utf16(&texto)).filter(|t| !t.is_empty())
}

pub(crate) fn utf16(t: &str) -> Vec<u16> {
    t.encode_utf16().chain([0]).collect()
}

fn de_utf16(t: &[u16]) -> String {
    String::from_utf16_lossy(&t[..t.iter().position(|c| *c == 0).unwrap_or(t.len())])
}

// ---------------------------------------------------------------- SMBIOS

/// Pente instalado, como a BIOS descreve.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ModuloMemoria {
    /// Nome do encaixe na placa (ex.: "DIMMA2").
    pub slot: String,
    pub banco: String,
    pub fabricante: String,
    pub part_number: String,
    pub capacidade_mb: u64,
    /// Velocidade configurada em MT/s; zero quando a BIOS nao informa.
    pub velocidade_mts: u32,
    /// "DDR4", "DDR5" ou vazio.
    pub tipo: &'static str,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Smbios {
    bios_versao: String,
    bios_data: String,
    placa_fabricante: String,
    placa_modelo: String,
    modulos: Vec<ModuloMemoria>,
}

/// Pentes instalados, na ordem da BIOS (encaixes vazios ficam de fora).
pub fn modulos_memoria() -> Vec<ModuloMemoria> {
    smbios().modulos.clone()
}

/// A tabela nao muda com o Windows ligado, entao basta ler uma vez.
fn smbios() -> &'static Smbios {
    static TABELA: OnceLock<Smbios> = OnceLock::new();
    TABELA.get_or_init(|| interpretar_smbios(&tabela_bruta()))
}

fn tabela_bruta() -> Vec<u8> {
    const MAXIMO: u32 = 1 << 20;
    // SAFETY: com tamanho zero a funcao so devolve quantos bytes sao necessarios.
    let n = unsafe { GetSystemFirmwareTable(RSMB, 0, null_mut(), 0) };
    if n == 0 || n > MAXIMO {
        return Vec::new();
    }
    let mut dados = vec![0u8; n as usize];
    // SAFETY: buffer com o tamanho informado.
    let lidos = unsafe { GetSystemFirmwareTable(RSMB, 0, dados.as_mut_ptr(), n) };
    if lidos == 0 || lidos > n {
        return Vec::new();
    }
    dados.truncate(lidos as usize);
    dados
}

/// Cada estrutura: tipo, tamanho, identificador (u16), campos; depois textos terminados em zero e um zero final.
fn interpretar_smbios(bruto: &[u8]) -> Smbios {
    let mut s = Smbios::default();
    // Cabecalho do Windows: 4 bytes de versao e o tamanho da tabela.
    let Some(tamanho) = bruto.get(4..8).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize) else { return s };
    let corpo = &bruto[8..];
    let mut resto = &corpo[..tamanho.min(corpo.len())];
    while let [tipo, n, ..] = *resto {
        let n = n as usize;
        if n < 4 || n > resto.len() || tipo == 127 {
            break;
        }
        let (campos, depois) = resto.split_at(n);
        let Some(fim) = depois.windows(2).position(|p| p == [0, 0]) else { break };
        let textos: Vec<&[u8]> = depois[..fim].split(|b| *b == 0).collect();
        let e = Estrutura { campos, textos };
        match tipo {
            0 if s.bios_versao.is_empty() => (s.bios_versao, s.bios_data) = (e.texto(5), e.texto(8)),
            2 if s.placa_modelo.is_empty() => (s.placa_fabricante, s.placa_modelo) = (fabricante_placa(&e.texto(4)), e.texto(5)),
            17 if s.modulos.len() < 64 => s.modulos.extend(modulo(&e)),
            _ => {}
        }
        resto = &depois[fim + 2..];
    }
    s
}

fn fabricante_placa(t: &str) -> String {
    if t.to_ascii_lowercase().starts_with("micro-star") { "MSI".into() } else { t.into() }
}

struct Estrutura<'a> {
    campos: &'a [u8],
    textos: Vec<&'a [u8]>,
}

impl Estrutura<'_> {
    fn u8(&self, i: usize) -> Option<u8> {
        self.campos.get(i).copied()
    }

    fn u16(&self, i: usize) -> Option<u16> {
        self.campos.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&self, i: usize) -> Option<u32> {
        self.campos.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Texto cujo numero (a partir de 1) esta no campo `i`.
    fn texto(&self, i: usize) -> String {
        let n = self.u8(i).unwrap_or(0) as usize;
        n.checked_sub(1).and_then(|n| self.textos.get(n)).map(|t| texto_limpo(t, 80)).unwrap_or_default()
    }
}

fn modulo(e: &Estrutura) -> Option<ModuloMemoria> {
    let capacidade_mb = match e.u16(0x0C)? {
        0 | 0xFFFF => return None,
        0x7FFF => (e.u32(0x1C)? & 0x7FFF_FFFF) as u64,
        kb if kb & 0x8000 != 0 => (kb & 0x7FFF) as u64 / 1024,
        mb => mb as u64,
    };
    let velocidade = [0x20, 0x15].iter().filter_map(|i| e.u16(*i)).find(|v| !matches!(v, 0 | 0xFFFF)).unwrap_or(0);
    Some(ModuloMemoria {
        slot: e.texto(0x10),
        banco: e.texto(0x11),
        fabricante: e.texto(0x17),
        part_number: e.texto(0x1A),
        capacidade_mb,
        velocidade_mts: velocidade as u32,
        tipo: match e.u8(0x12) {
            Some(0x1A) => "DDR4",
            Some(0x22) => "DDR5",
            _ => "",
        },
    })
}

// ---------------------------------------------------------------- NVML

type Dispositivo = *mut c_void;
type FnSimples = unsafe extern "C" fn() -> i32;
type FnContar = unsafe extern "C" fn(*mut u32) -> i32;
type FnPorIndice = unsafe extern "C" fn(u32, *mut Dispositivo) -> i32;
type FnNome = unsafe extern "C" fn(Dispositivo, *mut u8, u32) -> i32;
type FnTemperatura = unsafe extern "C" fn(Dispositivo, u32, *mut u32) -> i32;
type FnUso = unsafe extern "C" fn(Dispositivo, *mut [u32; 2]) -> i32;
type FnU32 = unsafe extern "C" fn(Dispositivo, *mut u32) -> i32;
type FnMemoria = unsafe extern "C" fn(Dispositivo, *mut [u64; 3]) -> i32;
type FnPci = unsafe extern "C" fn(Dispositivo, *mut PciNvml) -> i32;

/// nvmlPciInfo_t.
#[repr(C)]
struct PciNvml {
    id_antigo: [u8; 16],
    dominio: u32,
    barramento: u32,
    dispositivo: u32,
    /// Dispositivo nos 16 bits altos, fabricante nos baixos.
    pci: u32,
    subsistema: u32,
    id: [u8; 32],
}

pub(crate) struct Nvml {
    contar: FnContar,
    por_indice: FnPorIndice,
    nome: Option<FnNome>,
    temperatura: Option<FnTemperatura>,
    uso: Option<FnUso>,
    fan: Option<FnU32>,
    potencia: Option<FnU32>,
    memoria: Option<FnMemoria>,
    pci: Option<FnPci>,
}

/// Biblioteca da NVIDIA carregada sob demanda. Se faltar (ou o driver ainda estiver subindo), tenta de novo a cada 30 s.
pub(crate) fn nvml() -> Option<Arc<Nvml>> {
    static ESTADO: Mutex<(Option<Arc<Nvml>>, Option<Instant>)> = Mutex::new((None, None));
    let mut e = ESTADO.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(n) = &e.0 {
        if n.quantidade().is_some() {
            return Some(n.clone());
        }
        // O driver foi reiniciado ou atualizado: a sessao antiga nao serve mais.
        *e = (None, None);
    }
    if e.1.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
        return None;
    }
    *e = (Nvml::abrir().map(Arc::new), Some(Instant::now()));
    e.0.clone()
}

impl Nvml {
    fn abrir() -> Option<Self> {
        let b = Biblioteca::do_system32("nvml.dll")?;
        // SAFETY: cada tipo segue a assinatura publica da funcao no nvml.h.
        unsafe {
            let n = Self {
                contar: b.funcao(c"nvmlDeviceGetCount_v2")?,
                por_indice: b.funcao(c"nvmlDeviceGetHandleByIndex_v2")?,
                nome: b.funcao(c"nvmlDeviceGetName"),
                temperatura: b.funcao(c"nvmlDeviceGetTemperature"),
                uso: b.funcao(c"nvmlDeviceGetUtilizationRates"),
                fan: b.funcao(c"nvmlDeviceGetFanSpeed"),
                potencia: b.funcao(c"nvmlDeviceGetPowerUsage"),
                memoria: b.funcao(c"nvmlDeviceGetMemoryInfo"),
                pci: b.funcao(c"nvmlDeviceGetPciInfo_v3"),
            };
            let iniciar: FnSimples = b.funcao(c"nvmlInit_v2")?;
            (iniciar() == 0).then_some(n)
        }
    }

    fn quantidade(&self) -> Option<u32> {
        let mut n = 0;
        // SAFETY: ponteiro de saida valido.
        (unsafe { (self.contar)(&mut n) } == 0).then_some(n.min(16))
    }

    fn dispositivo(&self, indice: u32) -> Option<Dispositivo> {
        let mut d = null_mut();
        // SAFETY: ponteiro de saida valido.
        (unsafe { (self.por_indice)(indice, &mut d) } == 0 && !d.is_null()).then_some(d)
    }

    fn temperatura(&self, d: Dispositivo) -> Option<f32> {
        let mut t = 0;
        // SAFETY: `d` veio do NVML; sensor 0 = chip da GPU.
        (unsafe { self.temperatura?(d, 0, &mut t) } == 0).then_some(t as f32)
    }

    fn metricas(&self, d: Dispositivo) -> MetricasGpu {
        let mut nome = [0u8; 96];
        let (mut uso, mut memoria) = ([0u32; 2], [0u64; 3]);
        let simples = |f: Option<FnU32>| {
            let mut v = 0;
            // SAFETY: `d` veio do NVML e `v` e um ponteiro de saida valido.
            f.filter(|f| unsafe { f(d, &mut v) } == 0).map(|_| v)
        };
        // SAFETY: `d` veio do NVML; as saidas tem o tamanho que cada funcao espera.
        let (nome_ok, uso_ok, memoria_ok) = unsafe {
            (
                self.nome.is_some_and(|f| f(d, nome.as_mut_ptr(), nome.len() as u32) == 0),
                self.uso.is_some_and(|f| f(d, &mut uso) == 0),
                self.memoria.is_some_and(|f| f(d, &mut memoria) == 0),
            )
        };
        MetricasGpu {
            nome: if nome_ok { texto_limpo(&nome, 80) } else { String::new() },
            temperatura_c: self.temperatura(d),
            uso: uso_ok.then_some(uso[0] as f32),
            fan: simples(self.fan).map(|v| v as f32),
            potencia_w: simples(self.potencia).map(|mw| mw as f32 / 1000.0),
            vram_usada_mb: memoria_ok.then_some((memoria[2] >> 20) as u32),
            vram_total_mb: memoria_ok.then_some((memoria[0] >> 20) as u32),
        }
    }

    fn todas(&self) -> Vec<MetricasGpu> {
        (0..self.quantidade().unwrap_or(0)).filter_map(|i| self.dispositivo(i)).map(|d| self.metricas(d)).collect()
    }

    /// Metricas da GPU com estes ids PCI (dispositivo << 16 | fabricante, e o mesmo para o subsistema).
    pub(crate) fn por_pci(&self, pci: u32, subsistema: u32) -> Option<MetricasGpu> {
        (0..self.quantidade()?).filter_map(|i| self.dispositivo(i)).find(|d| self.ids(*d) == Some((pci, subsistema))).map(|d| self.metricas(d))
    }

    fn ids(&self, d: Dispositivo) -> Option<(u32, u32)> {
        let mut p = PciNvml { id_antigo: [0; 16], dominio: 0, barramento: 0, dispositivo: 0, pci: 0, subsistema: 0, id: [0; 32] };
        // SAFETY: `d` veio do NVML e `p` tem o formato de nvmlPciInfo_t.
        (unsafe { self.pci?(d, &mut p) } == 0).then_some((p.pci, p.subsistema))
    }
}

// ---------------------------------------------------------------- conflitos

/// Quantos monitores o Windows enxerga agora, mesmo os desativados no Gerenciador de Dispositivos. Muitos somem da lista
/// quando sao desligados no botao. `None` = nao deu para saber. Nao conversa com nenhum monitor.
pub fn monitores() -> Option<usize> {
    let filtro = utf16("DISPLAY");
    let opcoes = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut n = 0;
    // SAFETY: texto terminado em zero e saida local.
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut n, filtro.as_ptr(), opcoes) } != CR_SUCCESS {
        return None;
    }
    // Folga para um monitor que apareca entre as duas chamadas.
    let mut lista = vec![0u16; n as usize + 256];
    // SAFETY: o tamanho informado e o do vetor.
    if unsafe { CM_Get_Device_ID_ListW(filtro.as_ptr(), lista.as_mut_ptr(), lista.len() as u32, opcoes) } != CR_SUCCESS {
        return None;
    }
    Some(contar_monitores(&lista))
}

/// O Windows cria um `Default_Monitor` quando nao ha nenhum de verdade.
fn contar_monitores(lista: &[u16]) -> usize {
    lista.split(|c| *c == 0).filter(|p| !p.is_empty()).filter(|p| !String::from_utf16_lossy(p).to_ascii_uppercase().contains("\\DEFAULT_MONITOR\\")).count()
}

/// Programas de RGB conhecidos que estao abertos agora (nomes de processo, sem repetir).
///
/// A lista e crua: `OpenRGB.exe` aparece mesmo com a ponte ligada, e quem chama decide o que fazer.
pub fn conflitos() -> Vec<String> {
    processos().into_iter().filter(|p| escreve_rgb(p)).collect()
}

/// So processos que escrevem no mesmo hardware. "MSI.CentralServer.exe" fica de fora: e a base do MSI Center (sensores,
/// atualizacoes) e quem escreve as luzes e o LEDKeeper2, que ja esta na lista. MSI Afterburner, RTSS e G HUB nao disputam.
fn escreve_rgb(processo: &str) -> bool {
    const EXATOS: [&str; 7] = ["signalrgb.exe", "ledkeeper2.exe", "ledkeeper.exe", "openrgb.exe", "lightingservice.exe", "rgbfusion.exe", "xpg-prime.exe"];
    const COMECAM_COM: [&str; 3] = ["lightkeeperservice", "mysticlight", "aura"];
    let p = processo.to_ascii_lowercase();
    EXATOS.contains(&p.as_str()) || p.ends_with(".exe") && COMECAM_COM.iter().any(|c| p.starts_with(c))
}

fn processos() -> BTreeSet<String> {
    let mut nomes = BTreeSet::new();
    // SAFETY: fotografia da lista de processos; o handle e fechado no fim.
    unsafe {
        let foto = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if foto == INVALID_HANDLE_VALUE {
            return nomes;
        }
        let mut p = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ha = Process32FirstW(foto, &mut p);
        while ha != 0 {
            nomes.insert(de_utf16(&p.szExeFile));
            ha = Process32NextW(foto, &mut p);
        }
        CloseHandle(foto);
    }
    nomes
}

#[cfg(test)]
mod testes {
    use super::*;

    fn estrutura(tipo: u8, campos: &[u8], textos: &[&str]) -> Vec<u8> {
        let mut e = vec![tipo, campos.len() as u8 + 4, 1, 0];
        e.extend(campos);
        for t in textos {
            e.extend(t.bytes().chain([0]));
        }
        e.extend(if textos.is_empty() { &[0, 0][..] } else { &[0][..] });
        e
    }

    fn pente(tamanho: u16) -> Vec<u8> {
        let mut c = vec![0u8; 0x24];
        let mut por = |i: usize, b: &[u8]| c[i - 4..i - 4 + b.len()].copy_from_slice(b);
        por(0x0C, &tamanho.to_le_bytes());
        por(0x10, &[1, 2, 0x22]);
        por(0x15, &4800u16.to_le_bytes());
        por(0x17, &[3]);
        por(0x1A, &[4]);
        por(0x1C, &65536u32.to_le_bytes());
        por(0x20, &6000u16.to_le_bytes());
        estrutura(17, &c, &["DIMMA2", "P0 CHANNEL A", "A-DATA Technology", "AX5U6000C3016G-DCLARBK        "])
    }

    fn tabela(partes: &[Vec<u8>]) -> Vec<u8> {
        let corpo = partes.concat();
        let mut t = vec![0, 3, 6, 0];
        t.extend((corpo.len() as u32).to_le_bytes());
        t.extend(corpo);
        t
    }

    fn exemplo() -> Vec<u8> {
        let placa = estrutura(2, &[1, 2], &["Micro-Star International Co., Ltd.", "PRO B650M-P (MS-7E27)"]);
        let bios = estrutura(0, &[0, 1, 0, 0, 2], &["1.H0", "01/02/2026"]);
        tabela(&[bios, placa, pente(16384), pente(0), pente(0x7FFF), estrutura(127, &[], &[])])
    }

    #[test]
    fn smbios_le_bios_placa_e_pentes() {
        let s = interpretar_smbios(&exemplo());
        assert_eq!((s.bios_versao.as_str(), s.bios_data.as_str()), ("1.H0", "01/02/2026"));
        assert_eq!((s.placa_fabricante.as_str(), s.placa_modelo.as_str()), ("MSI", "PRO B650M-P (MS-7E27)"));
        assert_eq!(s.modulos.len(), 2, "encaixe vazio nao conta");
        let m = &s.modulos[0];
        assert_eq!((m.slot.as_str(), m.part_number.as_str(), m.capacidade_mb, m.velocidade_mts, m.tipo), ("DIMMA2", "AX5U6000C3016G-DCLARBK", 16384, 6000, "DDR5"));
        assert_eq!(s.modulos[1].capacidade_mb, 65536);
    }

    #[test]
    fn smbios_corrompido_nao_derruba() {
        let bom = exemplo();
        for corte in 0..bom.len() {
            interpretar_smbios(&bom[..corte]);
        }
        for i in 0..bom.len() {
            for v in [0, 1, 3, 0x7F, 0xFF] {
                let mut ruim = bom.clone();
                ruim[i] = v;
                interpretar_smbios(&ruim);
            }
        }
    }

    #[test]
    fn uso_de_cpu_e_percentual() {
        assert_eq!(uso_entre((0, 0), (75, 100)), Some(25.0));
        assert_eq!(uso_entre((0, 0), (500, 100)), Some(0.0));
        assert_eq!(uso_entre((0, 100), (0, 100)), None);
        assert_eq!(uso_entre((0, 100), (0, 50)), None);
    }

    #[test]
    fn so_quem_escreve_rgb_e_conflito() {
        for sim in ["SignalRgb.exe", "LEDKeeper2.exe", "LightKeeperService2.exe", "MysticLight3.exe", "OpenRGB.exe", "AuraService.exe", "XPG-Prime.exe"] {
            assert!(escreve_rgb(sim), "{sim}");
        }
        for nao in ["MSIAfterburner.exe", "RTSS.exe", "lghub.exe", "SignalRgbService.exe", "MSI.CentralServer.exe", "explorer.exe", "aurora"] {
            assert!(!escreve_rgb(nao), "{nao}");
        }
    }

    #[test]
    fn conta_so_monitores_de_verdade() {
        let l = |t: &str| contar_monitores(&t.encode_utf16().collect::<Vec<_>>());
        assert_eq!(l("DISPLAY\\AOC2702\\5&1&0&UID4353\0\0\0"), 1);
        assert_eq!(l("DISPLAY\\Default_Monitor\\1&8&0&UID0\0\0"), 0);
        assert_eq!((l("\0\0"), l("DISPLAY\\A\\1\0DISPLAY\\B\\2\0\0")), (0, 2));
        assert!(monitores().is_some());
    }

    #[test]
    fn estrutura_pci_do_nvml() {
        assert_eq!(size_of::<PciNvml>(), 68);
    }

    /// Leituras inofensivas deste PC; `cargo test -- --ignored --nocapture sistema` mostra o resultado.
    #[test]
    #[ignore]
    fn leitura_real() {
        let mut c = Coletor::novo();
        c.ler();
        std::thread::sleep(Duration::from_millis(300));
        println!("{:#?}\n{:#?}\n{:?}\n{:?}", c.ler(), modulos_memoria(), c.temperatura_gpu(), conflitos());
    }
}
