//! Quem fabrica o que. So fatos conferidos: os fornecedores USB pela lista publica de ids, e os de placa de video pelo
//! registro do PCI. Muitos perifericos usam o id de quem fez o chip; nesses, a marca so e dita pelo nome do aparelho.

/// Ate onde a marca, sozinha, sugere luz.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Alcance {
    /// Quase tudo o que ela liga por USB existe por causa das luzes ou as tem.
    Tudo,
    /// Tambem faz muita coisa comum: so contam teclado, mouse, headset e o que se diz de luz.
    Perifericos,
}
use Alcance::{Perifericos, Tudo};

static FORNECEDORES: &[(u16, &str, Alcance)] = &[
    (0x046D, "Logitech", Perifericos),
    (0x0738, "Mad Catz", Perifericos),
    (0x09DA, "A4Tech", Perifericos),
    (0x0B05, "ASUS", Perifericos),
    (0x0C70, "Aqua Computer", Tudo),
    (0x1038, "SteelSeries", Tudo),
    (0x10F5, "Turtle Beach", Perifericos),
    (0x1462, "MSI", Perifericos),
    (0x1532, "Razer", Tudo),
    (0x187C, "Alienware", Tudo),
    (0x1B1C, "Corsair", Tudo),
    (0x1E71, "NZXT", Tudo),
    (0x1E7D, "ROCCAT", Tudo),
    (0x1EA7, "Sharkoon", Perifericos),
    (0x2433, "Asetek", Tudo),
    (0x24F0, "Das Keyboard", Perifericos),
    (0x2516, "Cooler Master", Tudo),
    (0x264A, "Thermaltake", Tudo),
    (0x26CE, "ASRock", Perifericos),
    (0x28DA, "G.Skill", Tudo),
    (0x31E3, "Wooting", Tudo),
    (0x3233, "Ducky", Tudo),
    (0x3402, "HYTE", Tudo),
    (0x3434, "Keychron", Perifericos),
    (0x3633, "DeepCool", Tudo),
    (0x372E, "AULA", Perifericos),
];

/// Texto no nome do aparelho, em minusculas e separado por espacos, e a marca que ele prova.
static NOMES: &[(&str, &str)] = &[
    ("akko", "Akko"),
    ("alienware", "Alienware"),
    ("aorus", "Gigabyte"),
    ("aula", "AULA"),
    ("cooler master", "Cooler Master"),
    ("corsair", "Corsair"),
    ("deepcool", "DeepCool"),
    ("ducky", "Ducky"),
    ("epomaker", "Epomaker"),
    ("evga", "EVGA"),
    ("gamdias", "Gamdias"),
    ("glorious", "Glorious"),
    ("hyperx", "HyperX"),
    ("hyte", "HYTE"),
    ("keychron", "Keychron"),
    ("lian li", "Lian Li"),
    ("lianli", "Lian Li"),
    ("mchose", "MCHOSE"),
    ("monsgeek", "MonsGeek"),
    ("nuphy", "NuPhy"),
    ("nzxt", "NZXT"),
    ("omen", "HP"),
    ("razer", "Razer"),
    ("redragon", "Redragon"),
    ("roccat", "ROCCAT"),
    ("rog", "ASUS"),
    ("royal kludge", "Royal Kludge"),
    ("steelseries", "SteelSeries"),
    ("thermaltake", "Thermaltake"),
    ("turtle beach", "Turtle Beach"),
    ("wooting", "Wooting"),
    ("xpg", "ADATA"),
];

/// "ROG-Strix_Flare II" vira " rog strix flare ii ": assim `contem` compara palavras inteiras.
fn palavras(t: &str) -> String {
    let t: String = t.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect();
    format!(" {} ", t.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub fn contem(nome: &str, termos: &[&str]) -> bool {
    let n = palavras(nome);
    termos.iter().any(|t| n.contains(&format!(" {t} ")))
}

/// O nome vale mais que o id: varios fabricantes usam o id de outro.
pub fn marca(vid: u16, nome: &str) -> Option<(&'static str, Alcance)> {
    let por_id = FORNECEDORES.iter().find(|f| f.0 == vid).map(|f| (f.1, f.2));
    let n = palavras(nome);
    match NOMES.iter().find(|(t, _)| n.contains(&format!(" {t} "))) {
        Some((_, m)) if por_id.is_none_or(|p| p.0 != *m) => Some((m, Perifericos)),
        _ => por_id,
    }
}

/// Chips de luz soldados em placas-mae que a lista publica descreve como controladores de LED.
pub fn chip_de_luz(vid: u16, pid: u16) -> bool {
    matches!((vid, pid), (0x048D, 0x5702 | 0x8297))
}

static PLACAS_MAE: &[(&str, &str)] = &[("asrock", "ASRock"), ("asus", "ASUS"), ("biostar", "Biostar"), ("evga", "EVGA"), ("giga byte", "Gigabyte"), ("gigabyte", "Gigabyte"), ("micro star", "MSI"), ("msi", "MSI"), ("nzxt", "NZXT")];

/// So quem vende placas com luz ou com saidas para ela; computadores prontos de marca ficam de fora.
pub fn placa_mae(fabricante: &str) -> Option<&'static str> {
    let n = palavras(fabricante);
    PLACAS_MAE.iter().find(|(t, _)| n.contains(&format!(" {t}"))).map(|p| p.1)
}

/// Marcas que vendem memoria com luz. Algumas BIOS mostram o codigo JEDEC no lugar do nome.
static MEMORIAS: &[(&str, &str)] = &[
    ("029e", "Corsair"),
    ("corsair", "Corsair"),
    ("04cd", "G.Skill"),
    ("g skill", "G.Skill"),
    ("0198", "Kingston"),
    ("kingston", "Kingston"),
    ("04cb", "ADATA"),
    ("a data", "ADATA"),
    ("adata", "ADATA"),
    ("04ef", "TeamGroup"),
    ("team group", "TeamGroup"),
    ("teamgroup", "TeamGroup"),
    ("patriot", "Patriot"),
    ("geil", "GeIL"),
    ("thermaltake", "Thermaltake"),
    ("gigabyte", "Gigabyte"),
    ("pny", "PNY"),
    ("lexar", "Lexar"),
    ("klevv", "KLEVV"),
];

pub fn memoria(fabricante: &str) -> Option<&'static str> {
    let n = palavras(fabricante);
    MEMORIAS.iter().find(|(t, _)| n.contains(&format!(" {t}"))).map(|m| m.1)
}

static PLACAS_DE_VIDEO: &[(u16, &str)] = &[
    (0x1002, "AMD"),
    (0x1028, "Dell"),
    (0x103C, "HP"),
    (0x1043, "ASUS"),
    (0x10B0, "Gainward"),
    (0x10DE, "NVIDIA"),
    (0x1458, "Gigabyte"),
    (0x1462, "MSI"),
    (0x148C, "PowerColor"),
    (0x1569, "Palit"),
    (0x1682, "XFX"),
    (0x1849, "ASRock"),
    (0x196E, "PNY"),
    (0x19DA, "Zotac"),
    (0x1B4C, "Galax"),
    (0x1DA2, "Sapphire"),
    (0x1EAE, "XFX"),
    (0x3842, "EVGA"),
    (0x7377, "Colorful"),
    (0x8086, "Intel"),
];

/// Quem montou a placa de video, pelo fornecedor do subsistema PCI.
pub fn placa_de_video(subsistema: u16) -> Option<&'static str> {
    PLACAS_DE_VIDEO.iter().find(|p| p.0 == subsistema).map(|p| p.1)
}
