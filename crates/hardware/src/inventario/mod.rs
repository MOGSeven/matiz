//! Lista o que parece ter luz neste PC, inclusive o que o Matiz nao controla. So leitura.
//!
//! Tudo vem do que o Windows ja guardou: Gerenciador de Dispositivos, descritores HID e tabela da BIOS. Nem os textos
//! USB sao pedidos de novo aos aparelhos.
mod catalogo;
pub(crate) mod pnp;

use crate::hid;
use crate::sistema::{modulos_memoria, texto_do_registro, ModuloMemoria};
use catalogo::{contem, Alcance};
use matiz_nucleo::{Encontrado, InfoDispositivo, Suporte, TipoDispositivo};
use pnp::No;
use std::collections::BTreeMap;

/// Pagina HID do padrao LampArray, o da Iluminacao Dinamica do Windows.
const PAGINA_LUZ: u16 = 0x59;
/// O Windows junta aqui tudo o que considera parte do proprio computador; nao separa um aparelho de outro.
const CONTAINER_DO_PC: u128 = 0x0000_0000_0000_0000_FFFF_FFFF_FFFF_FFFF;

const AUDIO: u8 = 0x01;
const HID: u8 = 0x03;
const IMPRESSORA: u8 = 0x07;
const ARMAZENAMENTO: u8 = 0x08;
const HUB: u8 = 0x09;
const VIDEO: u8 = 0x0E;
const SEM_FIO: u8 = 0xE0;

/// Tudo o que a lista usa; nos testes, inventado.
#[derive(Default)]
struct Fontes {
    usb: Vec<No>,
    video: Vec<No>,
    /// VID, PID e pagina de cada interface HID.
    hid: Vec<(u16, u16, u16)>,
    /// Fabricante e modelo.
    placa: (String, String),
    memorias: Vec<ModuloMemoria>,
}

impl Fontes {
    fn ler() -> Self {
        // `|_| false`: sem isto a enumeracao pediria o numero de serie aos aparelhos.
        let hid = hid::enumerar(|_| false).unwrap_or_default().into_iter().flatten().map(|i| (i.vid, i.pid, i.caps.usage_page)).collect();
        Self { usb: pnp::nos("USB", |id| id.starts_with("USB\\VID_")), video: pnp::nos("PCI", |id| ["VEN_10DE&", "VEN_1002&", "VEN_8086&"].iter().any(|v| id.contains(v))).into_iter().filter(|n| n.classe.eq_ignore_ascii_case("Display")).collect(), hid, placa: placa(), memorias: modulos_memoria() }
    }
}

fn placa() -> (String, String) {
    let ler = |v| limpo(&texto_do_registro(r"HARDWARE\DESCRIPTION\System\BIOS", v).unwrap_or_default());
    (ler("BaseBoardManufacturer"), ler("BaseBoardProduct"))
}

/// `controlados` sao os dispositivos que o servico ja abriu. Nada e enviado a nenhum dispositivo.
pub fn listar(controlados: &[InfoDispositivo]) -> Vec<Encontrado> {
    // No modo de demonstracao, o hardware de verdade so confundiria.
    let simulado = controlados.iter().any(|c| c.conexao == "Simulado");
    montar(&if simulado { Fontes::default() } else { Fontes::ler() }, controlados)
}

// ---------------------------------------------------------------- textos

/// Tira controles e espacos repetidos e limita o tamanho.
fn limpo(t: &str) -> String {
    let t: String = t.chars().map(|c| if c.is_control() || c == '\u{FFFD}' { ' ' } else { c }).collect();
    t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect()
}

/// Nome que diz alguma coisa; o resto ("USB Receiver", "???") e trocado por tipo e marca.
fn nome_util(t: &str) -> Option<String> {
    let t = limpo(t);
    let vazio = t.chars().filter(|c| c.is_alphanumeric()).count() < 3;
    let comum = ["usb", "hid", "device", "receiver", "composite", "input", "dongle", "dispositivo", "de", "entrada", "composto", "wireless", "2", "0", "4g"];
    let generico = t.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).all(|p| comum.contains(&p.to_lowercase().as_str()));
    (!vazio && !generico).then_some(t)
}

fn plural(tipo: TipoDispositivo) -> &'static str {
    match tipo {
        TipoDispositivo::Teclado => "teclados",
        TipoDispositivo::Mouse => "mouses",
        TipoDispositivo::Headset => "headsets",
        _ => "controladores",
    }
}

fn periferico(tipo: TipoDispositivo) -> bool {
    matches!(tipo, TipoDispositivo::Teclado | TipoDispositivo::Mouse | TipoDispositivo::Headset)
}

// ---------------------------------------------------------------- USB

/// VID, PID e numero da interface. `None` para nos que nao sao do proprio aparelho.
fn usb_id(id: &str) -> Option<(u16, u16, Option<u8>)> {
    let id = id.to_ascii_uppercase();
    let mut partes = id.split('\\').nth(1)?.split('&');
    let hex = |p: Option<&str>, prefixo: &str| u16::from_str_radix(p?.strip_prefix(prefixo)?, 16).ok();
    let (vid, pid) = (hex(partes.next(), "VID_")?, hex(partes.next(), "PID_")?);
    match partes.next() {
        None => Some((vid, pid, None)),
        Some(p) => Some((vid, pid, Some(u8::from_str_radix(p.strip_prefix("MI_")?, 16).ok()?))),
    }
}

/// Classe, subclasse e protocolo, dos ids compativeis do Windows.
fn classe_usb(compativeis: &[String]) -> Option<[u8; 3]> {
    compativeis.iter().find_map(|c| {
        let c = c.to_ascii_uppercase();
        if c.ends_with("_HUB") || c.starts_with("USB\\DEVCLASS_09") {
            return Some([HUB, 0, 0]);
        }
        let mut p = c.strip_prefix("USB\\CLASS_")?.split('&');
        let hex = |t: Option<&str>| u8::from_str_radix(t?.rsplit('_').next()?, 16).ok();
        Some([hex(p.next())?, hex(p.next()).unwrap_or(0), hex(p.next()).unwrap_or(0)])
    })
}

#[derive(Default)]
struct Aparelho {
    nomes: Vec<String>,
    /// Por numero de interface.
    classes: BTreeMap<u8, [u8; 3]>,
    luz_do_windows: bool,
}

impl Aparelho {
    fn tem(&self, classe: u8) -> bool {
        self.classes.values().any(|c| c[0] == classe)
    }

    fn nome(&self) -> Option<String> {
        self.nomes.iter().find_map(|n| nome_util(n))
    }

    /// Primeiro o que o nome diz; depois a primeira interface, que nos perifericos e a de uso basico da BIOS.
    fn tipo(&self) -> TipoDispositivo {
        let nome = self.nomes.join(" ");
        if contem(&nome, &["keyboard", "teclado"]) {
            return TipoDispositivo::Teclado;
        }
        if contem(&nome, &["mouse"]) {
            return TipoDispositivo::Mouse;
        }
        if contem(&nome, &["headset", "headphone", "headphones", "earbuds"]) {
            return TipoDispositivo::Headset;
        }
        match self.classes.values().next() {
            Some([HID, 1, 1]) => TipoDispositivo::Teclado,
            Some([HID, 1, 2]) => TipoDispositivo::Mouse,
            _ if self.tem(AUDIO) && !contem(&nome, &["mic", "microphone", "quadcast", "speaker", "speakers"]) => TipoDispositivo::Headset,
            _ => TipoDispositivo::Outro,
        }
    }
}

struct Candidato {
    vid: u16,
    pid: u16,
    container: Option<u128>,
    item: Encontrado,
}

fn avaliar(vid: u16, pid: u16, container: Option<u128>, a: &Aparelho) -> Option<Candidato> {
    let nomes = a.nomes.join(" ");
    let comum = a.tem(HUB) || a.tem(VIDEO) || a.tem(SEM_FIO) || a.tem(IMPRESSORA) || a.tem(ARMAZENAMENTO) && !a.tem(HID);
    if comum || contem(&nomes, &["power supply", "psu", "webcam", "camera", "bluetooth", "wi fi", "wifi", "wlan", "network", "ethernet"]) {
        return None;
    }
    let tipo = a.tipo();
    let chip = catalogo::chip_de_luz(vid, pid);
    let marca = catalogo::marca(vid, &nomes);
    let se_diz_de_luz = contem(&nomes, &["led", "rgb", "argb", "aura", "light", "lighting", "mystic light"]);
    let pelo_fabricante = marca.is_some_and(|(_, alcance)| alcance == Alcance::Tudo || periferico(tipo) || se_diz_de_luz);
    if !pelo_fabricante && !a.luz_do_windows && !chip {
        return None;
    }
    let fabricante = marca.map_or("", |m| m.0);
    let receptor = vid == 0x046D && pid >> 8 == 0xC5;
    let (nome, tipo, motivo) = if receptor {
        ("Receptor sem fio Logitech".to_string(), TipoDispositivo::Outro, "O mouse ou teclado ligado a este receptor pode ter luz, mas o Matiz ainda não fala com ele. Se ele tiver luz LIGHTSYNC, pode funcionar ligando a Iluminação Dinâmica do Windows no G HUB.".to_string())
    } else {
        let nome = a.nome().unwrap_or_else(|| match (tipo, fabricante) {
            (TipoDispositivo::Outro, "") => "Dispositivo com Iluminação Dinâmica".into(),
            (TipoDispositivo::Outro, m) => format!("Dispositivo {m}"),
            (t, m) => format!("{} {m}", t.nome()).trim_end().to_string(),
        });
        (nome, tipo, motivo_usb(vid, tipo, fabricante, a.luz_do_windows, chip || se_diz_de_luz))
    };
    let luz = if a.luz_do_windows { ", LampArray" } else { "" };
    let item = Encontrado { nome, fabricante: fabricante.into(), tipo, conexao: "USB".into(), tecnico: format!("USB {vid:04X}:{pid:04X}{luz}"), suporte: Suporte::SemSuporte(motivo) };
    Some(Candidato { vid, pid, container, item })
}

fn motivo_usb(vid: u16, tipo: TipoDispositivo, marca: &str, luz_do_windows: bool, tem_luz: bool) -> String {
    if luz_do_windows {
        return "Aceita a Iluminação Dinâmica do Windows, mas não mostrou ao Matiz nenhuma luz que dê para controlar agora.".into();
    }
    if vid == 0x372E {
        return "O Matiz controla os teclados AULA Hero 68 HE e Hero 84 HE ligados pelo cabo, mas não conseguiu usar este.".into();
    }
    let quem = format!("{} {marca}", plural(tipo));
    let base = if tem_luz && !periferico(tipo) { format!("O Matiz ainda não fala com {}.", quem.trim_end()) } else { format!("Pode ter luz, mas o Matiz ainda não fala com {}.", quem.trim_end()) };
    match marca {
        "Logitech" => format!("{base} Se ele tiver luz LIGHTSYNC, pode funcionar ligando a Iluminação Dinâmica do Windows no G HUB."),
        "Razer" => format!("{base} Alguns modelos da Razer aceitam a Iluminação Dinâmica do Windows: se o programa dela tiver essa opção, ligue e procure de novo."),
        _ => base,
    }
}

fn candidatos_usb(f: &Fontes) -> Vec<Candidato> {
    let mut grupos: BTreeMap<(Option<u128>, u16, u16), Aparelho> = BTreeMap::new();
    for n in &f.usb {
        let Some((vid, pid, interface)) = usb_id(&n.id) else { continue };
        let container = n.container.filter(|c| *c != 0 && *c != CONTAINER_DO_PC);
        let a = grupos.entry((container, vid, pid)).or_default();
        // O nome do aparelho inteiro vem antes do de cada interface.
        let posicao = if interface.is_none() { 0 } else { a.nomes.len() };
        a.nomes.insert(posicao, n.nome_no_barramento.clone());
        if let Some(c) = classe_usb(&n.compativeis) {
            a.classes.insert(interface.unwrap_or(0), c);
        }
    }
    for (vid, pid, pagina) in &f.hid {
        if *pagina != PAGINA_LUZ {
            continue;
        }
        let mut achou = false;
        for (_, a) in grupos.iter_mut().filter(|((_, v, p), _)| (v, p) == (vid, pid)) {
            (a.luz_do_windows, achou) = (true, true);
        }
        if !achou {
            // Fora do USB: teclado de notebook, por exemplo.
            grupos.insert((None, *vid, *pid), Aparelho { luz_do_windows: true, ..Default::default() });
        }
    }
    let mut v: Vec<Candidato> = Vec::new();
    for ((container, vid, pid), a) in &grupos {
        let Some(c) = avaliar(*vid, *pid, *container, a) else { continue };
        // Um aparelho fisico com mais de um chip USB e uma linha so; a do periferico diz mais.
        match v.iter_mut().find(|o| container.is_some() && o.container == *container) {
            Some(o) if periferico(c.item.tipo) && !periferico(o.item.tipo) => *o = c,
            Some(_) => {}
            None => v.push(c),
        }
    }
    v
}

// ---------------------------------------------------------------- placa-mae, video e memoria

/// O controlador de luz soldado na placa aparece como um aparelho USB a parte.
fn da_placa(marca: &str, c: &Candidato) -> bool {
    match marca {
        "MSI" => c.vid == 0x0DB0 || c.vid == 0x1462 && c.pid >> 12 == 7,
        "ASUS" => c.vid == 0x0B05 && contem(&c.item.nome, &["aura"]),
        "ASRock" => c.vid == 0x26CE && !periferico(c.item.tipo),
        "Gigabyte" => catalogo::chip_de_luz(c.vid, c.pid),
        _ => false,
    }
}

fn motivo_placa(marca: &str, tem_controlador: bool) -> String {
    match (marca, tem_controlador) {
        ("MSI", true) => "O Matiz controla muitas placas-mãe MSI, mas não reconheceu o controlador de luz desta. Por segurança, não envia nada a ela.".into(),
        ("MSI", false) => "O Matiz controla muitas placas-mãe MSI, mas não achou nesta um controlador de luz que ele conheça.".into(),
        (_, true) => format!("O Matiz ainda não fala com o controlador de luz das placas-mãe {marca}."),
        (_, false) => format!("Pode ter luz ou saídas para fans e fitas, mas o Matiz ainda não fala com placas-mãe {marca}."),
    }
}

/// Fornecedor, modelo, fornecedor e modelo do subsistema.
fn pci_id(id: &str) -> Option<[u16; 4]> {
    let id = id.to_ascii_uppercase();
    let campo = |nome: &str, n: usize| id.split_once(nome).and_then(|(_, r)| r.get(..n)).and_then(|h| u32::from_str_radix(h, 16).ok());
    let sub = campo("SUBSYS_", 8).unwrap_or(0);
    Some([campo("VEN_", 4)? as u16, campo("DEV_", 4)? as u16, sub as u16, (sub >> 16) as u16])
}

/// Video do proprio processador ou de notebook: nao existe placa para ter luz.
fn sem_placa(fornecedor: u16, nome: &str) -> bool {
    let n = nome.to_lowercase().replace("(tm)", "").replace("(r)", "");
    let n = n.trim();
    let arc_de_placa = || n.split_whitespace().any(|p| p.len() >= 4 && matches!(p.as_bytes()[0], b'a' | b'b') && p.bytes().skip(1).take(3).all(|b| b.is_ascii_digit()));
    contem(n, &["laptop", "mobile", "max q"])
        || match fornecedor {
            0x8086 => !(n.contains("arc") && arc_de_placa()),
            0x1002 => n.ends_with("graphics") && !contem(n, &["rx"]),
            _ => false,
        }
}

fn placas_de_video(f: &Fontes) -> Vec<(Encontrado, [u16; 4])> {
    let mut v = Vec::new();
    for n in &f.video {
        let Some(ids @ [fornecedor, modelo, sub_fornecedor, sub_modelo]) = pci_id(&n.id) else { continue };
        if sem_placa(fornecedor, &n.nome) {
            continue;
        }
        let marca = catalogo::placa_de_video(sub_fornecedor);
        let quem = marca.unwrap_or("deste fabricante");
        let nome = nome_util(&n.nome).unwrap_or_else(|| format!("Placa de vídeo {}", catalogo::placa_de_video(fornecedor).unwrap_or_default()));
        let motivo = if marca == Some("MSI") { "Pode ter luz. O Matiz controla algumas placas de vídeo MSI, mas ainda não esta.".into() } else { format!("Pode ter luz, mas o Matiz ainda não fala com placas de vídeo {quem}.") };
        let tecnico = format!("PCI {fornecedor:04X}:{modelo:04X}, placa {sub_fornecedor:04X}:{sub_modelo:04X}");
        v.push((Encontrado { nome, fabricante: marca.unwrap_or_default().into(), tipo: TipoDispositivo::PlacaVideo, conexao: "PCI Express".into(), tecnico, suporte: Suporte::SemSuporte(motivo) }, ids));
    }
    v
}

fn memoria(m: &ModuloMemoria) -> Option<Encontrado> {
    let marca = catalogo::memoria(&m.fabricante)?;
    let (codigo, slot) = (limpo(&m.part_number), limpo(&m.slot));
    let slot = if slot.is_empty() { String::new() } else { format!(" ({slot})") };
    let tecnico = [m.tipo, &codigo].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ");
    Some(Encontrado {
        nome: format!("Memória {marca}{slot}"),
        fabricante: marca.into(),
        tipo: TipoDispositivo::Memoria,
        conexao: "SMBus".into(),
        tecnico,
        suporte: Suporte::SemSuporte("Esta memória pode ter luz, mas o Matiz não achou nela um controlador que ele conheça.".into()),
    })
}

// ---------------------------------------------------------------- lista final

/// Dispositivos que o servico controla e ainda nao foram ligados a nada do que a busca achou.
struct Controlados<'a> {
    info: &'a [InfoDispositivo],
    tecnico: Vec<Option<String>>,
}

impl Controlados<'_> {
    /// Liga o achado ao primeiro controlado livre que combine. Cada um so vale uma vez.
    fn casar(&mut self, tecnico: &str, combina: impl Fn(&InfoDispositivo) -> bool) -> bool {
        match (0..self.info.len()).find(|n| self.tecnico[*n].is_none() && combina(&self.info[*n])) {
            Some(n) => {
                self.tecnico[n] = Some(tecnico.into());
                true
            }
            None => false,
        }
    }
}

/// Pelo OpenRGB nao ha ids para comparar: valem o tipo e a marca.
fn pelo_openrgb(c: &InfoDispositivo, e: &Encontrado) -> bool {
    c.conexao == "OpenRGB" && c.tipo == e.tipo && (e.tipo == TipoDispositivo::PlacaMae || format!("{} {}", c.fabricante, c.nome).to_lowercase().contains(&e.fabricante.to_lowercase()))
}

fn usb_do_controlado(c: &InfoDispositivo) -> Option<(u16, u16)> {
    let mut p = c.id.split(':');
    match p.next()? {
        "aula" => Some((0x372E, 0x103E)),
        "lamparray" => Some((u16::from_str_radix(p.next()?, 16).ok()?, u16::from_str_radix(p.next()?, 16).ok()?)),
        _ => None,
    }
}

fn montar(f: &Fontes, controlados: &[InfoDispositivo]) -> Vec<Encontrado> {
    let mut c = Controlados { info: controlados, tecnico: vec![None; controlados.len()] };
    let mut soltos: Vec<Encontrado> = Vec::new();
    let mut usb = candidatos_usb(f);

    if let Some(marca) = catalogo::placa_mae(&f.placa.0) {
        let (dela, resto): (Vec<_>, Vec<_>) = usb.into_iter().partition(|u| da_placa(marca, u));
        usb = resto;
        let modelo = &f.placa.1;
        // O controlador da MSI nao traz marca nem nome que o catalogo aceite sozinho; por isso vem direto da lista USB.
        let chip = dela.first().map(|d| d.item.tecnico.clone()).or_else(|| f.usb.iter().filter_map(|n| usb_id(&n.id)).find(|(v, p, _)| marca == "MSI" && (*v == 0x0DB0 || *v == 0x1462 && p >> 12 == 7)).map(|(v, p, _)| format!("USB {v:04X}:{p:04X}")));
        let item = Encontrado {
            nome: if modelo.is_empty() { format!("Placa-mãe {marca}") } else { format!("{marca} {modelo}") },
            fabricante: marca.into(),
            tipo: TipoDispositivo::PlacaMae,
            conexao: if chip.is_some() { "USB".into() } else { "Placa-mãe".into() },
            suporte: Suporte::SemSuporte(motivo_placa(marca, chip.is_some())),
            tecnico: chip.unwrap_or_else(|| "sem controlador de luz USB conhecido".into()),
        };
        if !c.casar(&item.tecnico, |i| i.tipo == TipoDispositivo::PlacaMae) {
            soltos.push(item);
        }
    }
    for u in usb {
        if !c.casar(&u.item.tecnico, |i| usb_do_controlado(i) == Some((u.vid, u.pid)) || pelo_openrgb(i, &u.item)) {
            soltos.push(u.item);
        }
    }
    for (v, [_, modelo, sub_fornecedor, sub_modelo]) in placas_de_video(f) {
        let fim = format!(":{modelo:04x}{sub_modelo:04x}");
        if !c.casar(&v.tecnico, |i| i.id.starts_with("msi-gpu:") && sub_fornecedor == 0x1462 && i.id.ends_with(&fim) || pelo_openrgb(i, &v)) {
            soltos.push(v);
        }
    }
    let mut pentes: Vec<(&ModuloMemoria, Encontrado)> = f.memorias.iter().filter_map(|m| Some((m, memoria(m)?))).collect();
    // Primeiro os que dizem o encaixe; os que sobrarem valem por qualquer pente, porque ai nao da para saber qual e qual.
    pentes.retain(|(m, e)| !c.casar(&e.tecnico, |i| i.tipo == TipoDispositivo::Memoria && !m.slot.is_empty() && i.nome.ends_with(&format!("({})", m.slot))));
    pentes.retain(|(_, e)| !c.casar(&e.tecnico, |i| i.tipo == TipoDispositivo::Memoria));
    soltos.extend(pentes.into_iter().map(|p| p.1));

    let mut v: Vec<Encontrado> = controlados
        .iter()
        .zip(c.tecnico)
        .map(|(i, tecnico)| Encontrado {
            nome: limpo(&i.nome),
            fabricante: limpo(&i.fabricante),
            tipo: i.tipo,
            conexao: i.conexao.clone(),
            tecnico: [tecnico, i.firmware.as_deref().map(limpo).filter(|f| !f.is_empty()).map(|f| format!("firmware {f}"))].into_iter().flatten().collect::<Vec<_>>().join(", "),
            suporte: if i.capacidades.exige_confirmacao { Suporte::AguardandoConfirmacao } else { Suporte::Controlado },
        })
        .collect();
    soltos.sort_by(|a, b| (a.tipo as u8, &a.nome).cmp(&(b.tipo as u8, &b.nome)));
    v.extend(soltos);
    v.sort_by_key(|e| match e.suporte {
        Suporte::Controlado => 0,
        Suporte::AguardandoConfirmacao => 1,
        Suporte::SemSuporte(_) => 2,
    });
    v
}

// ---------------------------------------------------------------- relatorio

/// Texto para o usuario copiar e mandar a quem mantem o Matiz. Sem nada que identifique a pessoa ou o PC.
pub fn relatorio(itens: &[Encontrado], avisos: &[String]) -> String {
    let windows = |v| texto_do_registro(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", v).unwrap_or_default();
    let sistema = format!("{} (compilação {})", windows("DisplayVersion"), windows("CurrentBuildNumber"));
    let (fabricante, modelo) = placa();
    let pessoais: Vec<String> = ["USERNAME", "COMPUTERNAME"].iter().filter_map(|v| std::env::var(v).ok()).collect();
    escrever(itens, avisos, &sistema, &format!("{fabricante} {modelo}"), &pessoais)
}

fn escrever(itens: &[Encontrado], avisos: &[String], windows: &str, placa: &str, pessoais: &[String]) -> String {
    let mut t = format!("Relatório de dispositivos do Matiz\nVersão do Matiz: {}\nWindows: {}\nPlaca-mãe: {}\n\nDispositivos: {}\n", matiz_nucleo::VERSAO, windows.trim(), placa.trim(), itens.len());
    for i in itens {
        let situacao = match &i.suporte {
            Suporte::Controlado => "controlado",
            Suporte::AguardandoConfirmacao => "compatível, esperando confirmação",
            Suporte::SemSuporte(m) => m,
        };
        let fabricante = if i.fabricante.is_empty() { "fabricante desconhecido" } else { &i.fabricante };
        t += &format!("- {} | {fabricante} | {} | {}\n  Situação: {situacao}\n", i.nome, i.tipo.nome(), i.conexao);
        if !i.tecnico.is_empty() {
            t += &format!("  Técnico: {}\n", i.tecnico);
        }
    }
    if !avisos.is_empty() {
        t += "\nAvisos:\n";
        for a in avisos {
            t += &format!("- {a}\n");
        }
    }
    t.lines().map(|l| sem_dados_pessoais(l, pessoais)).collect::<Vec<_>>().join("\n") + "\n"
}

/// Ultima barreira: nomes e avisos podem vir de outros programas.
fn sem_dados_pessoais(linha: &str, pessoais: &[String]) -> String {
    let recuo = linha.len() - linha.trim_start().len();
    let mut linha = linha.to_string();
    // Um caminho pode ter espacos, entao cai tudo dali ate o fim.
    let caminho = linha.char_indices().find(|(i, c)| linha[*i..].starts_with(r"\\") || c.is_ascii_alphabetic() && linha[i + 1..].starts_with(r":\")).map(|(i, _)| i);
    if let Some(i) = caminho {
        linha.truncate(i);
        linha.push_str("(caminho omitido)");
    }
    let palavras = linha.split_whitespace().map(|p| {
        let nua = p.trim_matches(|c: char| !c.is_alphanumeric());
        let sem_porta = nua.split(':').next().unwrap_or(nua);
        let ip = sem_porta.split('.').count() == 4 && sem_porta.split('.').all(|n| n.parse::<u8>().is_ok());
        let pessoal = nua.len() >= 3 && pessoais.iter().any(|x| x.eq_ignore_ascii_case(nua));
        if ip || pessoal { p.replace(nua, "(omitido)") } else { p.to_string() }
    });
    " ".repeat(recuo) + &palavras.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::Capacidades;
    use TipoDispositivo::*;

    fn usb(id: &str, nome: &str, container: u128, classe: &str) -> No {
        No { id: format!("USB\\{id}\\SERIE-SECRETA-123"), nome_no_barramento: nome.into(), container: Some(container), compativeis: vec![format!("USB\\COMPAT_{id}&{classe}"), format!("USB\\{classe}")], ..Default::default() }
    }

    const TECLADO: &str = "Class_03&SubClass_01&Prot_01";
    const MOUSE: &str = "Class_03&SubClass_01&Prot_02";
    const SO_HID: &str = "Class_03&SubClass_00&Prot_00";
    const SOM: &str = "Class_01&SubClass_01&Prot_00";
    const COMPOSTO: &str = "DevClass_00&SubClass_00&Prot_00";

    fn video(id: &str, nome: &str) -> No {
        No { id: format!("PCI\\{id}&REV_A1\\4&1"), nome: nome.into(), classe: "Display".into(), ..Default::default() }
    }

    fn info(id: &str, nome: &str, tipo: TipoDispositivo, conexao: &str) -> InfoDispositivo {
        InfoDispositivo { id: id.into(), nome: nome.into(), fabricante: String::new(), modelo: String::new(), tipo, conexao: conexao.into(), firmware: None, zonas: vec![], capacidades: Capacidades::default() }
    }

    fn pente(fabricante: &str, slot: &str) -> ModuloMemoria {
        ModuloMemoria { slot: slot.into(), fabricante: fabricante.into(), part_number: "CMH32GX5M2B6000C30".into(), tipo: "DDR5", ..Default::default() }
    }

    fn motivo(e: &Encontrado) -> &str {
        match &e.suporte {
            Suporte::SemSuporte(m) => m,
            outro => panic!("{outro:?}"),
        }
    }

    fn resumo(v: &[Encontrado]) -> Vec<(&str, &str, TipoDispositivo)> {
        v.iter().map(|e| (e.nome.as_str(), e.fabricante.as_str(), e.tipo)).collect()
    }

    #[test]
    fn junta_interfaces_do_mesmo_aparelho() {
        let f = Fontes {
            usb: vec![
                usb("VID_1B1C&PID_1BC4&MI_00", "K70 PRO RGB", 1, TECLADO),
                usb("VID_1B1C&PID_1BC4&MI_01", "K70 PRO RGB", 1, SO_HID),
                usb("VID_1B1C&PID_1BC4", "CORSAIR K70 PRO", 1, COMPOSTO),
                // Outro igual, em outra porta.
                usb("VID_1B1C&PID_1BC4", "CORSAIR K70 PRO", 2, COMPOSTO),
                // O controlador de som do mesmo headset e um chip a parte.
                usb("VID_1038&PID_1290", "Arctis", 3, SO_HID),
                usb("VID_1038&PID_1294&MI_00", "Arctis Headset", 3, SOM),
                usb("VID_1B1C&PID_0C1C", "Commander CORE", 4, SO_HID),
            ],
            ..Default::default()
        };
        let v = montar(&f, &[]);
        assert_eq!(resumo(&v), [("CORSAIR K70 PRO", "Corsair", Teclado), ("Arctis Headset", "SteelSeries", Headset), ("CORSAIR K70 PRO", "Corsair", Outro), ("Commander CORE", "Corsair", Outro)]);
        assert_eq!(motivo(&v[0]), "Pode ter luz, mas o Matiz ainda não fala com teclados Corsair.");
        assert_eq!(v[3].tecnico, "USB 1B1C:0C1C");
        assert!(v.iter().all(|e| !format!("{e:?}").contains("SECRETA")));
    }

    #[test]
    fn dispositivo_comum_nao_entra() {
        let f = Fontes {
            usb: vec![
                usb("VID_0951&PID_1666", "DataTraveler 3.0", 1, "Class_08&SubClass_06&Prot_50"),
                usb("VID_1B1C&PID_1A0E", "Voyager GTX", 2, "Class_08&SubClass_06&Prot_50"),
                usb("VID_1B1C&PID_1C1E", "HX1000i Power Supply", 3, SO_HID),
                usb("VID_046D&PID_085C&MI_00", "C922 Pro Stream Webcam", 4, "Class_0E&SubClass_01&Prot_00"),
                usb("VID_046D&PID_0893&MI_00", "StreamCam", 5, "Class_0E&SubClass_01&Prot_00"),
                usb("VID_2109&PID_2817", "USB2.0 Hub", 6, "USB20_HUB"),
                usb("VID_0B05&PID_190E", "ASUS USB-BT500", 7, "Class_E0&SubClass_01&Prot_01"),
                usb("VID_0B05&PID_1234", "Adaptador", 8, "Class_FF&SubClass_00&Prot_00"),
                usb("VID_3537&PID_2106", "", 9, SO_HID),
                usb("VID_1A2C&PID_0E24&MI_00", "USB Keyboard", 10, TECLADO),
                usb("VID_046D&PID_C54D&LAMPARRAY", "LIGHTSPEED Receiver", 11, SO_HID),
                usb("LIXO", "Corsair", 12, SO_HID),
                No { id: "USB\\VID_ZZZZ&PID_0001\\1".into(), ..Default::default() },
                No::default(),
            ],
            ..Default::default()
        };
        assert_eq!(montar(&f, &[]), []);
    }

    #[test]
    fn nomes_vazios_ou_com_lixo() {
        let f = Fontes {
            usb: vec![
                usb("VID_1532&PID_0084&MI_00", "", 1, MOUSE),
                usb("VID_1532&PID_0257&MI_00", "\u{FFFD}\u{1}?", 2, TECLADO),
                usb("VID_1E71&PID_2021", "USB Input Device", 3, SO_HID),
                usb("VID_0951&PID_16B7&MI_00", "  HyperX \0\t Alloy   FPS RGB ", 4, TECLADO),
                usb("VID_046D&PID_C547&MI_00", "USB Receiver", 5, MOUSE),
                usb("VID_0CF2&PID_A101", "LianLi-UNI FAN-SL-v1.8", 6, SO_HID),
                usb("VID_291D&PID_385D&MI_01", "MCHOSE V9 PRO", 7, SOM),
                usb("VID_046D&PID_C33C&MI_00", &"G".repeat(500), 8, TECLADO),
            ],
            ..Default::default()
        };
        let v = montar(&f, &[]);
        let longo = "G".repeat(60);
        let nomes: Vec<_> = resumo(&v);
        for esperado in [("Mouse Razer", "Razer", Mouse), ("Teclado Razer", "Razer", Teclado), ("Dispositivo NZXT", "NZXT", Outro), ("HyperX Alloy FPS RGB", "HyperX", Teclado), ("Receptor sem fio Logitech", "Logitech", Outro), ("MCHOSE V9 PRO", "MCHOSE", Headset), (&longo, "Logitech", Teclado)] {
            assert!(nomes.contains(&esperado), "{esperado:?} em {nomes:?}");
        }
        // Sem teclado, mouse, headset nem palavra de luz, a marca pelo nome nao basta.
        assert_eq!(v.len(), 7);
        assert!(v.iter().filter(|e| ["Razer", "Logitech"].contains(&e.fabricante.as_str())).all(|e| motivo(e).contains("Iluminação Dinâmica")));
        assert!(v.iter().filter(|e| e.fabricante == "HyperX").all(|e| !motivo(e).contains("Dinâmica")));
    }

    #[test]
    fn parte_do_pc_nao_junta_aparelhos_diferentes() {
        let f = Fontes { usb: vec![usb("VID_1E71&PID_2021", "NZXT RGB Controller", CONTAINER_DO_PC, SO_HID), usb("VID_1B1C&PID_0C1C", "Commander CORE", CONTAINER_DO_PC, SO_HID), usb("VID_1B1C&PID_0C0B", "Lighting Node PRO", 0, SO_HID)], ..Default::default() };
        let v = montar(&f, &[]);
        assert_eq!(v.len(), 3);
        assert!(v.iter().any(|e| motivo(e) == "O Matiz ainda não fala com controladores NZXT."));
    }

    #[test]
    fn padrao_do_windows_vale_para_qualquer_marca() {
        let f = Fontes { usb: vec![usb("VID_1209&PID_0001", "Fita caseira", 1, SO_HID)], hid: vec![(0x1209, 0x0001, PAGINA_LUZ), (0x1209, 0x0001, 1), (0x04F3, 0x3254, PAGINA_LUZ), (0x04F3, 0x3255, 1)], ..Default::default() };
        let v = montar(&f, &[]);
        assert_eq!(resumo(&v), [("Dispositivo com Iluminação Dinâmica", "", Outro), ("Fita caseira", "", Outro)]);
        assert!(motivo(&v[1]).starts_with("Aceita a Iluminação Dinâmica"));
        let v = montar(&f, &[info("lamparray:1209:0001:abc", "Fita caseira", Fita, "USB (LampArray)")]);
        assert_eq!((v.len(), &v[0].suporte, v[0].tecnico.as_str()), (2, &Suporte::Controlado, "USB 1209:0001, LampArray"));
    }

    #[test]
    fn placa_mae_com_e_sem_controlador() {
        let placa = |fabricante: &str, modelo: &str, usb| Fontes { placa: (fabricante.into(), modelo.into()), usb, ..Default::default() };
        let f = placa("ASUSTeK COMPUTER INC.", "ROG STRIX B650E-F", vec![usb("VID_0B05&PID_19AF", "AURA LED Controller", CONTAINER_DO_PC, SO_HID)]);
        let v = montar(&f, &[]);
        assert_eq!(resumo(&v), [("ASUS ROG STRIX B650E-F", "ASUS", PlacaMae)]);
        assert_eq!((v[0].tecnico.as_str(), motivo(&v[0])), ("USB 0B05:19AF", "O Matiz ainda não fala com o controlador de luz das placas-mãe ASUS."));
        let v = montar(&placa("Gigabyte Technology Co., Ltd.", "B550 AORUS", vec![usb("VID_048D&PID_8297", "", 5, SO_HID)]), &[]);
        assert_eq!((v.len(), v[0].tecnico.as_str()), (1, "USB 048D:8297"));
        let v = montar(&placa("ASRock", "", vec![]), &[]);
        assert_eq!(v[0].nome, "Placa-mãe ASRock");
        assert!(motivo(&v[0]).starts_with("Pode ter luz"));
        assert!(motivo(&montar(&placa("Micro-Star International Co., Ltd.", "X", vec![usb("VID_0DB0&PID_0076", "MYSTIC LIGHT", 1, SO_HID)]), &[])[0]).contains("não envia nada"));
        assert!(montar(&placa("Dell Inc.", "0K240Y", vec![]), &[]).is_empty());
        assert!(montar(&Fontes::default(), &[]).is_empty());
    }

    #[test]
    fn placas_de_video_de_verdade() {
        let f = Fontes {
            video: vec![
                video("VEN_10DE&DEV_2C05&SUBSYS_53151462", "NVIDIA GeForce RTX 5070 Ti"),
                video("VEN_1002&DEV_164E&SUBSYS_7E271462", "AMD Radeon(TM) Graphics"),
                video("VEN_1002&DEV_15BF&SUBSYS_00000000", "AMD Radeon 780M Graphics"),
                video("VEN_1002&DEV_744C&SUBSYS_471E1DA2", "AMD Radeon RX 7900 XTX"),
                video("VEN_8086&DEV_A780&SUBSYS_00001458", "Intel(R) UHD Graphics 770"),
                video("VEN_8086&DEV_7D55&SUBSYS_00001458", "Intel(R) Arc(TM) Graphics"),
                video("VEN_8086&DEV_56A0&SUBSYS_10208086", "Intel(R) Arc(TM) A770 Graphics"),
                video("VEN_10DE&DEV_2860&SUBSYS_00001043", "NVIDIA GeForce RTX 4070 Laptop GPU"),
                video("VEN_10DE&DEV_2684&SUBSYS_88E11043", ""),
                video("VEN_10DE", "quebrado"),
            ],
            ..Default::default()
        };
        let v = montar(&f, &[]);
        assert_eq!(resumo(&v), [("AMD Radeon RX 7900 XTX", "Sapphire", PlacaVideo), ("Intel(R) Arc(TM) A770 Graphics", "Intel", PlacaVideo), ("NVIDIA GeForce RTX 5070 Ti", "MSI", PlacaVideo), ("Placa de vídeo NVIDIA", "ASUS", PlacaVideo)]);
        assert_eq!(motivo(&v[0]), "Pode ter luz, mas o Matiz ainda não fala com placas de vídeo Sapphire.");
        let v = montar(&f, &[info("msi-gpu:0:2c055315", "MSI RTX 5070 Ti Gaming Trio", PlacaVideo, "I2C da GPU")]);
        assert_eq!((v.len(), v[0].tecnico.as_str()), (4, "PCI 10DE:2C05, placa 1462:5315"));
    }

    #[test]
    fn memorias() {
        let f = Fontes { memorias: vec![pente("Corsair", "DIMMA2"), pente("04CD", "DIMMB2"), pente("Samsung", "DIMMA1"), pente("", "")], ..Default::default() };
        let v = montar(&f, &[]);
        assert_eq!(resumo(&v), [("Memória Corsair (DIMMA2)", "Corsair", Memoria), ("Memória G.Skill (DIMMB2)", "G.Skill", Memoria)]);
        assert_eq!(v[0].tecnico, "DDR5, CMH32GX5M2B6000C30");
        // Com o encaixe no nome, sai o pente certo; sem ele, sai um qualquer.
        let v = montar(&f, &[info("ene-ram:0:71", "Memória (DIMMB2)", Memoria, "SMBus")]);
        assert_eq!(resumo(&v)[1..], [("Memória Corsair (DIMMA2)", "Corsair", Memoria)]);
        assert_eq!(montar(&f, &[info("ene-ram:0:71", "Memória RAM RGB (0x71)", Memoria, "SMBus")]).len(), 2);
    }

    #[test]
    fn controlados_sempre_aparecem_e_uma_vez_so() {
        let f = Fontes {
            usb: vec![usb("VID_0DB0&PID_0076", "MYSTIC LIGHT ", 1, SO_HID), usb("VID_372E&PID_103E", "HERO 68 HE", 2, COMPOSTO), usb("VID_372E&PID_103E&MI_00", "HERO 68 HE", 2, TECLADO), usb("VID_372E&PID_103E&MI_00", "HERO 99", 3, TECLADO), usb("VID_1B1C&PID_1BC4&MI_00", "K70", 4, TECLADO)],
            placa: ("Micro-Star International Co., Ltd.".into(), "PRO B650M-P (MS-7E27)".into()),
            ..Default::default()
        };
        let mut gpu = info("msi-gpu:0:2c025314", "MSI RTX 5080 Vanguard SOC", PlacaVideo, "I2C da GPU");
        gpu.capacidades.exige_confirmacao = true;
        let mut aula = info("aula:AULASERIE00000001", "AULA Hero 68 HE", Teclado, "USB");
        aula.firmware = Some("3.20".into());
        let mut k70 = info("openrgb:K70", "Corsair K70", Teclado, "OpenRGB");
        k70.fabricante = "Corsair".into();
        let v = montar(&f, &[gpu, info("msi-placa:7E2700000001", "MSI PRO B650M-P", PlacaMae, "USB"), aula, k70]);
        let nomes: Vec<_> = v.iter().map(|e| e.nome.as_str()).collect();
        assert_eq!(nomes, ["MSI PRO B650M-P", "AULA Hero 68 HE", "Corsair K70", "MSI RTX 5080 Vanguard SOC", "HERO 99"]);
        assert_eq!((v[0].tecnico.as_str(), v[1].tecnico.as_str()), ("USB 0DB0:0076", "USB 372E:103E, firmware 3.20"));
        assert_eq!(v[3].suporte, Suporte::AguardandoConfirmacao);
        assert!(motivo(&v[4]).contains("Hero 84 HE"));
        assert!(!format!("{v:?}").contains("AULASERIE") && !format!("{v:?}").contains("7E2700000001"));
    }

    #[test]
    fn modo_de_demonstracao_nao_olha_o_hardware() {
        let v = listar(&[info("simulado:placa", "Placa", PlacaMae, "Simulado")]);
        assert_eq!(resumo(&v), [("Placa", "", PlacaMae)]);
    }

    #[test]
    fn relatorio_sem_dados_pessoais() {
        let itens = [
            Encontrado { nome: "K70".into(), fabricante: "Corsair".into(), tipo: Teclado, conexao: "USB".into(), tecnico: "USB 1B1C:1BC4".into(), suporte: Suporte::SemSuporte("Pode ter luz.".into()) },
            Encontrado { nome: "Fita do Fulano".into(), fabricante: String::new(), tipo: Outro, conexao: "Wi-Fi 192.168.0.12:38899".into(), tecnico: String::new(), suporte: Suporte::Controlado },
        ];
        let avisos = [r"Falha em C:\Users\Fulano da Silva\x.txt".to_string(), "OpenRGB em 127.0.0.1:6742 (PC-DO-FULANO)".into(), r"Sem acesso a \\servidor\pasta".into()];
        let t = escrever(&itens, &avisos, "25H2 (compilação 26300)", "MSI PRO B650M-P", &["fulano".into(), "PC-DO-FULANO".into()]);
        let esperado = format!(
            "Relatório de dispositivos do Matiz\nVersão do Matiz: {}\nWindows: 25H2 (compilação 26300)\nPlaca-mãe: MSI PRO B650M-P\n\nDispositivos: 2\n- K70 | Corsair | Teclado | USB\n  Situação: Pode ter luz.\n  Técnico: USB 1B1C:1BC4\n- Fita do (omitido) | fabricante desconhecido | Outro | Wi-Fi (omitido)\n  Situação: controlado\n\nAvisos:\n- Falha em (caminho omitido)\n- OpenRGB em (omitido) ((omitido))\n- Sem acesso a (caminho omitido)\n",
            matiz_nucleo::VERSAO
        );
        assert_eq!(t, esperado);
    }

    /// So leitura: `cargo test -p matiz-hardware inventario::testes::leitura_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn leitura_real() {
        let t = std::time::Instant::now();
        let v = listar(&[]);
        println!("{:?}\n{}", t.elapsed(), relatorio(&v, &[]));
    }
}
