//! Placas-mae MSI com controlador Mystic Light de 185 bytes.
//!
//! Um pacote errado pode inutilizar este controlador. Regras deste arquivo:
//! - nada e escrito antes de `iniciar` ler o relatorio 0x52 e conferir os 185 bytes;
//! - todo pacote 0x52 sai por `enviar_config`, e so `gravar_inicializacao` pede a gravacao em flash;
//! - so entram efeitos que o OpenRGB mantem ativos para estas placas;
//! - o comando 01 84 (modo "JARGB gen2" da saida) nao e usado: nao ha como saber se ele fica gravado, o OpenRGB
//!   controla as mesmas placas sem ele e o modo comum ja e o que os fans usam antes do Windows.
use super::{conferir_quadro, Achado, Repeticao};
use crate::hid::{Caps, InterfaceHid, Transporte};
use crate::simulado::linha;
use crate::{Controlador, ErroHw, Resultado};
use matiz_nucleo::{Capacidades, Cor, Estatistica, Iluminacao, InfoDispositivo, Quadro, TipoDispositivo, TipoEfeito, Zona};
use std::time::{Duration, Instant};

const TAM_CONFIG: usize = 185;
const TAM_QUADRO: usize = 725;
const ID_CONFIG: u8 = 0x52;
const ID_QUADRO: u8 = 0x53;
/// So existem nas placas do protocolo novo, que nao entende os nossos pacotes.
const IDS_PROTOCOLO_NOVO: [u8; 2] = [0x50, 0x51];
const POS_GRAVAR: usize = 184;
const LEDS_POR_PACOTE: usize = 240;
/// A partir deste total cada saida vai em um pacote proprio.
const LIMITE_PACOTE_UNICO: usize = 235;
const MAX_LEDS_SAIDA: u16 = 200;
const LEDS_PADRAO: u16 = 60;
const ENTRE_PACOTES: Duration = Duration::from_millis(12);
const ESPERA_FLASH: Duration = Duration::from_millis(500);
const ENTRE_GRAVACOES: Duration = Duration::from_secs(10);

const MODO_FIXO: u8 = 1;
/// Efeitos acima deste numero so funcionam nas saidas simples quando elas seguem a zona da placa.
const MODO_RELAMPAGO: u8 = 5;
const MODO_DIRETO: u8 = 0x25;

/// Efeitos que o chip executa, com o numero do modo e se ele aceita a cor do usuario (os outros usam cores proprias).
/// So entram modos que o OpenRGB mantem ativos nestas placas; ele desativou varios dos numeros que faltam aqui.
static MODOS: &[(TipoEfeito, u8, bool)] = &[
    (TipoEfeito::Fixo, MODO_FIXO, true),
    (TipoEfeito::Respiracao, 2, true),
    (TipoEfeito::Relampago, 5, true),
    (TipoEfeito::Cometa, 7, true),
    (TipoEfeito::RodaCores, 15, false),
    (TipoEfeito::Batimento, 21, true),
    (TipoEfeito::CicloCores, 22, false),
    (TipoEfeito::OndaCores, 23, true),
    (TipoEfeito::Perseguicao, 24, true),
    (TipoEfeito::OndaArcoIris, 26, false),
    (TipoEfeito::Varredura, 27, true),
    (TipoEfeito::Empilhar, 36, true),
    (TipoEfeito::Fogo, 38, false),
];

const COR_PROPRIA: u8 = 0x80;
const SINC_PLACA: u8 = 0x01;
const SINC_TUBOS: u8 = 0x30;
const SINC_FITAS: u8 = 0x80;
const BRILHO_MAXIMO: u8 = 10;

const FITA1: u16 = 1;
const FITA2: u16 = 2;
const ARCO1: u16 = 4;
const ARCO2: u16 = 8;
const ARCO3: u16 = 16;
const TUBO1: u16 = 32;
const TUBO2: u16 = 64;
const PLACA: u16 = 128;

// A saida JCORSAIR de algumas placas fica de fora: ela tem campos proprios, nunca conferidos.
const SET0: u16 = FITA1 | FITA2 | ARCO1 | ARCO2 | PLACA;
const SET1: u16 = SET11;
const SET2: u16 = FITA1 | ARCO1 | ARCO2 | PLACA;
const SET3: u16 = FITA1 | ARCO1 | ARCO2 | TUBO1 | PLACA;
const SET5: u16 = FITA1 | ARCO1;
const SET6: u16 = ARCO1;
const SET7: u16 = SET0 | TUBO1;
const SET8: u16 = SET9 | TUBO2;
const SET9: u16 = FITA1 | ARCO1 | ARCO2 | TUBO1;
const SET10: u16 = FITA1 | ARCO1 | ARCO2 | ARCO3;
const SET11: u16 = FITA1 | ARCO1 | ARCO2;
const SET12: u16 = SET18 | PLACA;
const SET13: u16 = FITA1 | FITA2 | ARCO1 | ARCO2;
const SET14: u16 = ARCO1 | ARCO2;
const SET15: u16 = SET16 | PLACA;
const SET16: u16 = SET18 | TUBO2;
const SET17: u16 = SET13 | TUBO1;
const SET18: u16 = SET10 | TUBO1;
const SET19: u16 = ARCO1 | ARCO2 | ARCO3;
const SET20: u16 = FITA1;
const SET21: u16 = SET0 | TUBO1 | TUBO2;

#[derive(Debug, PartialEq)]
pub struct Placa {
    modelo: u16,
    nome: &'static str,
    /// LEDs da placa, do tubo 1, do tubo 2 e saidas JRGB, na ordem em que ocupam o quadro 0x53.
    fixos: [u8; 4],
    saidas: u16,
    /// Aceita uma cor por LED; falso = so uma cor por saida.
    por_led: bool,
    firmware_minimo: u8,
}

const fn p(modelo: u16, nome: &'static str, fixos: [u8; 4], saidas: u16, por_led: bool, firmware_minimo: u8) -> Placa {
    Placa { modelo, nome, fixos, saidas, por_led, firmware_minimo }
}

/// O modelo e o numero "MS-xxxx" impresso na placa. So a 0x7E27 foi conferida de verdade.
const MODELO_TESTADO: u16 = 0x7E27;
#[rustfmt::skip]
static PLACAS: &[Placa] = &[    p(0x7B93, "MPG X570 GAMING PRO CARBON WIFI", [6, 1, 0, 1], SET3, false, 0),
    p(0x7C34, "MEG X570 GODLIKE", [0, 1, 1, 1], SET8, false, 0),
    p(0x7C35, "MEG X570 ACE", [0, 1, 0, 1], SET9, false, 0),
    p(0x7C36, "PRESTIGE X570 CREATION", [6, 1, 0, 1], SET3, false, 0),
    p(0x7C37, "MPG X570 GAMING PLUS", [6, 0, 0, 2], SET0, false, 0),
    p(0x7C56, "MPG B550 GAMING PLUS", [6, 0, 0, 1], SET2, true, 6),
    p(0x7C59, "CREATOR TRX40", [0, 8, 0, 1], SET9, false, 0),
    p(0x7C60, "TRX40-A PRO", [6, 0, 0, 1], SET1, true, 0),
    p(0x7C67, "MAG B365M MORTAR", [6, 0, 0, 1], SET5, true, 0),
    p(0x7C71, "MEG Z490 ACE", [6, 6, 0, 1], SET3, true, 0),
    p(0x7C73, "MPG Z490 GAMING CARBON WIFI", [6, 4, 0, 1], SET3, true, 0),
    p(0x7C75, "MPG Z490 GAMING PLUS", [6, 0, 0, 1], SET2, true, 0),
    p(0x7C76, "MPG Z490M GAMING EDGE", [6, 0, 0, 2], SET0, false, 0),
    p(0x7C77, "MEG Z490I UNIFY", [0, 0, 0, 0], SET14, true, 0),
    p(0x7C79, "MPG Z490 GAMING EDGE WIFI", [6, 0, 0, 2], SET0, true, 0),
    p(0x7C80, "MAG Z490 TOMAHAWK", [6, 0, 0, 2], SET0, true, 0),
    p(0x7C02, "MAG B450 TOMAHAWK MAX", [6, 0, 0, 2], SET0, true, 0),
    p(0x7C81, "MAG B460 TOMAHAWK", [6, 0, 0, 2], SET0, true, 0),
    p(0x7C82, "MAG B460M MORTAR WIFI", [6, 0, 0, 1], SET5, true, 0),
    p(0x7C83, "B460M PRO-VDH WIFI", [6, 0, 0, 1], SET5, false, 0),
    p(0x7C84, "MAG X570 TOMAHAWK WIFI", [6, 0, 0, 2], SET0, false, 0),
    p(0x7C86, "MPG B460I GAMING EDGE", [6, 0, 0, 1], SET5, false, 0),
    p(0x7C87, "B450M BAZOOKA MAX WIFI", [6, 0, 0, 2], SET13, true, 0),
    p(0x7C90, "MPG B550 GAMING CARBON WIFI", [6, 4, 0, 1], SET3, true, 0),
    p(0x7C91, "MAG B550 TOMAHAWK", [6, 0, 0, 2], SET0, true, 0),
    p(0x7C92, "MPG B550I GAMING EDGE WIFI", [6, 0, 0, 0], SET6, true, 0),
    p(0x7C94, "MAG B550M MORTAR", [6, 0, 0, 1], SET11, true, 0),
    p(0x7C95, "B550M PRO-VDH WIFI", [6, 0, 0, 2], SET0, true, 0),
    p(0x7C98, "Z490 PLUS", [6, 0, 0, 1], SET5, true, 0),
    p(0x7D03, "MPG Z590 GODLIKE", [0, 15, 18, 1], SET8, true, 0),
    p(0x7D06, "MPG Z590 GAMING FORCE", [4, 4, 0, 1], SET3, true, 0),
    p(0x7D07, "MPG Z590 GAMING EDGE WIFI", [4, 5, 0, 2], SET7, true, 0),
    p(0x7D08, "MAG Z590 TOMAHAWK", [6, 0, 0, 2], SET0, true, 0),
    p(0x7D09, "Z590-A PRO WIFI", [6, 0, 0, 2], SET11, true, 0),
    p(0x7D13, "MEG B550 UNIFY", [6, 0, 0, 1], SET1, true, 0),
    p(0x7D14, "A520M PRO", [6, 0, 0, 1], SET5, true, 0),
    p(0x7D15, "MAG B560 TOMAHAWK WIFI", [6, 0, 0, 2], SET0, true, 0),
    p(0x7D17, "MAG B560M MORTAR", [6, 0, 0, 2], SET11, true, 0),
    p(0x7D18, "MAG B560M PRO-VDH", [6, 0, 0, 2], SET5, true, 0),
    p(0x7D19, "MPG B560I GAMING EDGE WIFI", [6, 0, 0, 2], SET5, true, 0),
    p(0x7D20, "MAG B560M PRO", [6, 0, 0, 2], SET5, true, 0),
    p(0x7D25, "PRO Z690-A WIFI DDR4", [6, 0, 0, 2], SET11, true, 0),
    p(0x7D27, "MEG Z690 ACE", [6, 0, 0, 2], SET1, true, 0),
    p(0x7D28, "MEG Z690 UNIFY-X", [6, 0, 0, 1], SET1, true, 0),
    p(0x7D29, "MEG Z690I UNIFY", [6, 0, 0, 0], SET6, true, 0),
    p(0x7D30, "MPG Z690 CARBON WIFI", [6, 6, 0, 2], SET3, true, 0),
    p(0x7D31, "MPG EDGE WIFI DDR4", [4, 8, 0, 2], SET12, true, 0),
    p(0x7D32, "MAG Z690 TOMAHAWK WIFI DDR4", [1, 0, 0, 1], SET10, true, 0),
    p(0x7D33, "PRO Z790-VC WIFI", [6, 0, 0, 2], SET5, true, 0),
    p(0x7D36, "PRO Z690-P DDR4", [6, 0, 0, 2], SET5, true, 0),
    p(0x7D37, "PRO B760M-VC WIFI", [6, 0, 0, 2], SET11, true, 0),
    p(0x7D38, "MEG Z590 UNIFY-X", [0, 0, 0, 1], SET1, true, 0),
    p(0x7D40, "MPG B760i EDGE WIFI DDR4", [0, 0, 0, 1], SET5, true, 0),
    p(0x7D41, "MAG B660M TOMAHAWK WIFI DDR4", [6, 0, 0, 2], SET13, true, 0),
    p(0x7D42, "MAG B660 MORTAR WIFI DDR4", [6, 0, 0, 2], SET11, true, 0),
    p(0x7D43, "PRO B660M-A WIFI DDR4", [0, 0, 0, 2], SET11, true, 0),
    p(0x7D46, "PRO H610M-G DDR4", [0, 1, 1, 0], SET11, true, 0),
    p(0x7D50, "MEG X570S ACE MAX", [6, 12, 0, 1], SET3, true, 0),
    p(0x7D51, "MEG X570S UNIFY-X MAX", [6, 0, 0, 2], SET1, true, 0),
    p(0x7D52, "MPG X570S CARBON EK X", [6, 14, 0, 1], SET3, true, 0),
    p(0x7D53, "MPG X570S EDGE MAX WIFI", [6, 0, 0, 2], SET0, true, 0),
    p(0x7D54, "MAG X570S TOMAHAWK MAX WIFI", [6, 0, 0, 2], SET0, true, 0),
    p(0x7D59, "PRO B660-A DDR4", [0, 0, 0, 2], SET11, true, 0),
    p(0x7D67, "PRO X670-P WIFI", [0, 0, 0, 1], SET11, true, 0),
    p(0x7D69, "MEG X670E ACE", [9, 2, 4, 1], SET15, true, 0),
    p(0x7D70, "MPG X670E CARBON WIFI", [0, 6, 0, 1], SET9, true, 0),
    p(0x7D73, "MPG B650I EDGE WIFI", [1, 0, 0, 0], SET6, true, 0),
    p(0x7D74, "MPG B650 CARBON WIFI", [0, 6, 0, 1], SET18, true, 0),
    p(0x7D75, "MAG B650 TOMAHAWK WIFI", [0, 0, 0, 2], SET13, true, 0),
    p(0x7D76, "MAG B650M MORTAR WIFI", [0, 0, 0, 2], SET13, true, 0),
    p(0x7D77, "PRO B650M-A WIFI", [0, 0, 0, 2], SET13, true, 0),
    p(0x7D78, "PRO B650-P WIFI", [0, 0, 0, 2], SET13, true, 0),
    p(0x7D86, "MEG Z790 ACE", [0, 18, 4, 1], SET16, true, 0),
    p(0x7D88, "MPG Z790-S WIFI", [0, 0, 0, 1], SET20, true, 0),
    p(0x7D89, "MPG Z790 CARBON WIFI", [0, 6, 0, 1], SET18, true, 0),
    p(0x7D90, "B760M BOMBER DDR4", [0, 0, 0, 1], SET11, true, 0),
    p(0x7D91, "MAG Z790 TOMAHAWK WIFI", [1, 0, 0, 1], SET10, true, 0),
    p(0x7D93, "Z790 GAMING PRO WIFI", [6, 0, 0, 1], SET2, true, 0),
    p(0x7D96, "MAG B760 TOMAHAWK WIFI DDR5", [0, 0, 0, 2], SET13, true, 0),
    p(0x7D97, "MAG B660 MORTAR MAX WIFI DDR4", [6, 0, 0, 2], SET11, true, 0),
    p(0x7D98, "PRO B760-P WIFI DDR4", [0, 0, 0, 1], SET11, true, 0),
    p(0x7D99, "PRO B760M-A WIFI DDR4", [6, 0, 0, 1], SET11, true, 0),
    p(0x7E01, "MAG B760M MORTAR MAX", [0, 0, 0, 1], SET11, true, 0),
    p(0x7E03, "MPG Z790I EDGE WIFI", [6, 0, 0, 0], SET6, true, 0),
    p(0x7E06, "PRO Z790-P WIFI DDR4", [0, 0, 0, 2], SET11, true, 0),
    p(0x7E07, "PRO Z790-A WIFI DDR4", [0, 0, 0, 2], SET10, true, 0),
    p(0x7E09, "B650M PROJECT ZERO", [0, 0, 0, 0], SET19, true, 0),
    p(0x7E10, "MPG B650 EDGE WIFI", [0, 6, 0, 2], SET17, true, 0),
    p(0x7E12, "MAG X670E TOMAHAWK WIFI", [0, 0, 0, 2], SET13, true, 0),
    p(0x7E16, "X670E GAMING PLUS WIFI", [0, 0, 0, 2], SET13, true, 0),
    p(0x7E24, "B650M GAMING PLUS WIFI", [0, 0, 0, 2], SET13, true, 0),
    p(0x7E25, "MAG Z790 TOMAHAWK MAX WIFI", [1, 0, 0, 1], SET10, true, 0),
    p(0x7E26, "B650 GAMING PLUS WIFI", [0, 0, 0, 2], SET13, true, 0),
    p(0x7E27, "PRO B650M-P", [0, 0, 0, 2], SET13, true, 0),
    p(0x7E28, "PRO A620M-B", [6, 0, 0, 2], SET21, false, 0),
    p(0x7E30, "B650M GAMING WIFI", [0, 0, 0, 2], SET13, true, 0),
];

/// Saida fisica da placa, na ordem em que aparece para o usuario.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Saida {
    Arco1,
    Arco2,
    Arco3,
    Fita1,
    Fita2,
    Tubo1,
    Tubo2,
    Placa,
}

impl Saida {
    const TODAS: [(Self, u16); 8] =
        [(Self::Arco1, ARCO1), (Self::Arco2, ARCO2), (Self::Arco3, ARCO3), (Self::Fita1, FITA1), (Self::Fita2, FITA2), (Self::Tubo1, TUBO1), (Self::Tubo2, TUBO2), (Self::Placa, PLACA)];

    /// Inicio da saida no pacote 0x52. Da 0x7D03 em diante a JRGB2 ocupa o lugar do LED 6 da placa.
    fn posicao(self, modelo: u16) -> usize {
        match self {
            Self::Fita1 => 1,
            Self::Tubo1 => 11,
            Self::Tubo2 => 21,
            Self::Arco1 => 31,
            Self::Arco2 => 42,
            Self::Arco3 => 53,
            Self::Placa => 74,
            Self::Fita2 if placa_mista(modelo) => 134,
            Self::Fita2 => 174,
        }
    }

    fn nomes(self) -> (&'static str, &'static str) {
        match self {
            Self::Arco1 => ("jrainbow1", "Fans e fitas (JRAINBOW1)"),
            Self::Arco2 => ("jrainbow2", "JRAINBOW2"),
            Self::Arco3 => ("jrainbow3", "JRAINBOW3"),
            Self::Fita1 => ("jrgb1", "Fita 12 V (JRGB1)"),
            Self::Fita2 => ("jrgb2", "Fita 12 V (JRGB2)"),
            Self::Tubo1 => ("jpipe1", "Detalhe da placa (JPIPE1)"),
            Self::Tubo2 => ("jpipe2", "Detalhe da placa (JPIPE2)"),
            Self::Placa => ("placa", "LEDs da placa"),
        }
    }

    fn enderecavel(self) -> bool {
        matches!(self, Self::Arco1 | Self::Arco2 | Self::Arco3)
    }
}

fn placa_mista(modelo: u16) -> bool {
    modelo >= 0x7D03
}

/// Inicio do LED avulso `n` (1 a 9) da placa no pacote 0x52.
fn posicao_led_placa(n: u8, modelo: u16) -> usize {
    if n == 6 && placa_mista(modelo) {
        64
    } else {
        74 + 10 * usize::from(n)
    }
}

type Config = [u8; TAM_CONFIG];

/// Pacote 0x52 que entrega as cores ao relatorio 0x53. `leds` sao as contagens das tres saidas enderecaveis.
fn config_direta(leds: [u8; 3], separado: bool, tubo2: bool) -> Config {
    let mut c = [0u8; TAM_CONFIG];
    c[0] = ID_CONFIG;
    let mut zona = |pos: usize, efeito: u8, brilho: u8, cores: u8| {
        c[pos] = efeito;
        c[pos + 4] = brilho;
        c[pos + 8] = cores;
    };
    let (simples, arco, brilho_arco) = if separado { (0, MODO_DIRETO, 0x29) } else { (MODO_FIXO, 0, 0x28) };
    zona(1, simples, 0x08, COR_PROPRIA);
    zona(11, simples, 0x2A, COR_PROPRIA);
    zona(21, simples, 0x2A, COR_PROPRIA);
    zona(31, arco, brilho_arco, COR_PROPRIA);
    zona(42, arco, brilho_arco, COR_PROPRIA);
    zona(53, if separado { MODO_DIRETO } else { MODO_FIXO }, brilho_arco, COR_PROPRIA | 0x02);
    // A zona da placa manda: os bits dizem quais saidas recebem as cores do mesmo quadro.
    zona(74, MODO_DIRETO, 0xA9, if separado { 0xB1 } else { 0x9F | if tubo2 { 0x20 } else { 0 } });
    for pos in std::iter::once(64).chain((84..174).step_by(10)) {
        zona(pos, MODO_FIXO, 0x28, COR_PROPRIA);
    }
    zona(174, MODO_FIXO, 0x2A, COR_PROPRIA);
    for (pos, n) in [41, 52, 63].into_iter().zip(leds) {
        c[pos] = n.max(1);
    }
    c
}

struct Ajuste {
    efeito: u8,
    cor: Cor,
    cor2: Cor,
    velocidade_brilho: u8,
    cor_propria: bool,
}

/// Com cor propria o brilho sai na cor, com 256 niveis em vez de 11; os outros modos so obedecem ao nivel do chip.
fn ajuste(i: &Iluminacao) -> Option<Ajuste> {
    let brilho = if i.brilho.is_finite() { i.brilho.clamp(0.0, 1.0) } else { 1.0 };
    let velocidade = match i.velocidade {
        v if v < 1.0 / 3.0 => 0,
        v if v > 2.0 / 3.0 => 2,
        _ => 1,
    };
    let &(_, efeito, cor_propria) = MODOS.iter().find(|m| m.0 == i.efeito)?;
    let velocidade = if efeito == MODO_FIXO { 0 } else { velocidade };
    let nivel = match (cor_propria, (brilho * f32::from(BRILHO_MAXIMO)).round() as u8) {
        (true, _) => BRILHO_MAXIMO,
        (false, 0) if brilho > 0.0 => 1,
        (false, n) => n,
    };
    let cor = i.cor_principal();
    // Entre os modos do chip, so a onda de cores corre entre duas cores escolhidas.
    let cor2 = if i.efeito == TipoEfeito::OndaCores { i.cores.get(1).copied().unwrap_or(cor) } else { cor };
    let [cor, cor2] = [cor, cor2].map(|c| if cor_propria { c.escalar(brilho) } else { c });
    Some(Ajuste { efeito, cor, cor2, velocidade_brilho: nivel << 2 | velocidade, cor_propria })
}

/// Troca efeito, cores e brilho de uma zona; os bits de `cores` que nao conhecemos ficam como estavam.
fn por_zona(c: &mut Config, pos: usize, a: &Ajuste) {
    c[pos] = a.efeito;
    c[pos + 1..pos + 4].copy_from_slice(&[a.cor.r, a.cor.g, a.cor.b]);
    c[pos + 4] = a.velocidade_brilho;
    c[pos + 5..pos + 8].copy_from_slice(&[a.cor2.r, a.cor2.g, a.cor2.b]);
    c[pos + 8] = c[pos + 8] & !COR_PROPRIA | if a.cor_propria { COR_PROPRIA } else { 0 };
    c[pos + 9] = 0;
}

/// Parte do conteudo atual da placa e altera so as saidas que ela tem, mais a zona da placa, que comanda as simples.
fn config_firmware(atual: &Config, placa: &Placa, saidas: &[(Saida, u16)], zonas: &[Iluminacao]) -> Option<Config> {
    let mut c = *atual;
    let mut comando: Option<Ajuste> = None;
    let mut sincronizar = false;
    let mut tem_placa = false;
    for (&(saida, leds), i) in saidas.iter().zip(zonas) {
        let a = ajuste(i)?;
        let pos = saida.posicao(placa.modelo);
        por_zona(&mut c, pos, &a);
        match saida {
            Saida::Arco1 | Saida::Arco2 | Saida::Arco3 => {
                if saida == Saida::Arco3 {
                    c[pos + 9] = 4;
                }
                if placa.por_led {
                    c[pos + 10] = leds.clamp(1, MAX_LEDS_SAIDA) as u8;
                }
            }
            Saida::Placa => {
                tem_placa = true;
                if a.efeito <= MODO_RELAMPAGO {
                    for n in 1..=placa.fixos[0].min(9) {
                        por_zona(&mut c, posicao_led_placa(n, placa.modelo), &a);
                    }
                }
            }
            _ => {
                // A primeira saida que pede efeito sincronizado e quem define o que a placa executa.
                if !sincronizar {
                    sincronizar = a.efeito > MODO_RELAMPAGO;
                    comando = Some(a);
                }
            }
        }
    }
    let pos = Saida::Placa.posicao(placa.modelo);
    if !tem_placa {
        match &comando {
            Some(a) => por_zona(&mut c, pos, a),
            // Sem saida simples para copiar, basta tirar a zona do modo direto.
            None if c[pos] == MODO_DIRETO => por_zona(&mut c, pos, &Ajuste { efeito: MODO_FIXO, cor: Cor::PRETO, cor2: Cor::PRETO, velocidade_brilho: BRILHO_MAXIMO << 2, cor_propria: true }),
            None => {}
        }
    }
    // O modo direto deixa as saidas enderecaveis seguindo a placa (bits 1 a 3); aqui cada uma tem o proprio efeito.
    c[pos + 8] = c[pos + 8] & !0x3E | SINC_PLACA;
    c[pos + 4] &= !SINC_FITAS;
    if sincronizar {
        c[pos + 8] |= SINC_TUBOS;
        c[pos + 4] |= SINC_FITAS;
    }
    c[POS_GRAVAR] = 0;
    Some(c)
}

/// Quadro 0x53. `destino` escolhe a saida no modo separado: (4,0), (4,1), (5,0) ou (6,0) para todo o resto.
fn pacote_quadro(destino: [u8; 2], cores: &[Cor]) -> Vec<u8> {
    let mut v = vec![0u8; TAM_QUADRO];
    v[..5].copy_from_slice(&[ID_QUADRO, MODO_DIRETO, destino[0], destino[1], 0]);
    for (d, c) in v[5..].as_chunks_mut::<3>().0.iter_mut().zip(cores) {
        *d = [c.r, c.g, c.b];
    }
    v
}

#[derive(PartialEq)]
enum Modo {
    /// O conteudo do chip nao e conhecido: o proximo envio comeca pela configuracao.
    Indefinido,
    Direto,
    Firmware(Vec<Iluminacao>),
}

pub struct PlacaMsi {
    t: Box<dyn Transporte>,
    placa: &'static Placa,
    info: InfoDispositivo,
    saidas: Vec<Saida>,
    /// So `iniciar` liga, depois de conferir o relatorio atual; sem isso nada e escrito.
    validada: bool,
    modo: Modo,
    ultimos: Vec<Vec<u8>>,
    repeticao: Repeticao,
    gravada_em: Option<Instant>,
    consultada: bool,
    versao: Option<u8>,
    leds_na_bios: Option<bool>,
    encontrado: Option<String>,
}

/// Modelo da placa: o proprio PID ou, no PID compartilhado, os 4 primeiros digitos do numero de serie.
fn modelo(i: &InterfaceHid) -> Option<u16> {
    match (i.vid, i.pid) {
        (0x0DB0, 0x0076) => i.serie.get(..4).filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|s| u16::from_str_radix(s, 16).ok()),
        _ => Some(i.pid),
    }
}

pub fn interessa(i: &InterfaceHid) -> bool {
    let placa = (i.vid, i.pid) == (0x0DB0, 0x0076) || i.vid == 0x1462 && i.pid >> 12 == 7;
    placa && i.caps.usage_page == 1 && i.caps.usage == 0
}

fn protocolo_novo(c: &Caps) -> bool {
    IDS_PROTOCOLO_NOVO.iter().any(|id| c.tamanho_feature(*id).is_some())
}

/// Confere, no descritor, os tamanhos dos relatorios que usamos. A capability nao serve para isso: e o maior de todos
/// os relatorios, e a placa pode ter outros maiores. Devolve o que veio quando algo nao bate.
fn formato_inesperado(c: &Caps, por_led: bool) -> Option<String> {
    let (config, quadro) = (c.tamanho_feature(ID_CONFIG), c.tamanho_feature(ID_QUADRO));
    let certo = config == Some(TAM_CONFIG) && (!por_led || quadro == Some(TAM_QUADRO));
    let texto = |n: Option<usize>| n.map_or("ausente".into(), |n| format!("{n} bytes"));
    (!certo).then(|| format!("0x52: {}, 0x53: {}", texto(config), texto(quadro)))
}

pub fn identificar(i: &InterfaceHid) -> Achado<&'static Placa> {
    if !interessa(i) {
        return Achado::Nao;
    }
    let Some(m) = modelo(i) else {
        return Achado::Aviso("Placa-mãe MSI sem identificação de modelo no controlador de LEDs. Por segurança, o Matiz não vai controlá-la.".into());
    };
    if protocolo_novo(&i.caps) {
        return Achado::Aviso(format!("Placa-mãe MSI (MS-{m:04X}) usa o protocolo novo de iluminação, ainda não suportado. Nada foi enviado a ela."));
    }
    let Some(p) = PLACAS.iter().find(|p| p.modelo == m) else {
        return Achado::Aviso(format!("Placa-mãe MSI (MS-{m:04X}) não está na lista de modelos compatíveis. Por segurança, o Matiz não vai controlá-la."));
    };
    match formato_inesperado(&i.caps, p.por_led) {
        None => Achado::Sim(p),
        Some(f) => Achado::Aviso(format!("Placa-mãe MSI {} (MS-{m:04X}) tem um formato de comunicação inesperado ({f}). Nada foi enviado a ela.", p.nome)),
    }
}

impl PlacaMsi {
    pub fn nova(t: Box<dyn Transporte>, placa: &'static Placa, i: &InterfaceHid) -> Self {
        let saidas: Vec<Saida> = Saida::TODAS.iter().filter(|(_, bit)| placa.saidas & bit != 0).map(|(s, _)| *s).collect();
        let zonas = saidas
            .iter()
            .map(|s| {
                let (id, nome) = s.nomes();
                let redimensionavel = (s.enderecavel() && placa.por_led).then_some((1, MAX_LEDS_SAIDA));
                let leds = match s {
                    _ if !placa.por_led => 1,
                    _ if s.enderecavel() => LEDS_PADRAO,
                    Saida::Placa => placa.fixos[0].into(),
                    Saida::Tubo1 => placa.fixos[1].into(),
                    Saida::Tubo2 => placa.fixos[2].into(),
                    _ => 1,
                };
                Zona { id: id.into(), nome: nome.into(), leds: linha(leds.max(1)), redimensionavel, ..Default::default() }
            })
            .collect();
        let chave = if i.serie.is_empty() { format!("{:04X}", placa.modelo) } else { i.chave() };
        let info = InfoDispositivo {
            id: format!("msi-placa:{chave}"),
            nome: format!("MSI {}", placa.nome),
            fabricante: "MSI".into(),
            modelo: format!("{} (MS-{:04X})", placa.nome, placa.modelo),
            tipo: TipoDispositivo::PlacaMae,
            conexao: "USB".into(),
            firmware: None,
            zonas,
            capacidades: Capacidades {
                fps_max: 20,
                envio_custoso: false,
                exige_confirmacao: placa.modelo != MODELO_TESTADO,
                efeitos_firmware: MODOS.iter().map(|m| m.0).collect(),
                evita_quadro_a_quadro: true,
                grava_inicializacao: true,
                testado: placa.modelo == MODELO_TESTADO,
            },
        };
        Self {
            t,
            placa,
            info,
            saidas,
            validada: false,
            modo: Modo::Indefinido,
            ultimos: Vec::new(),
            repeticao: Repeticao::default(),
            gravada_em: None,
            consultada: false,
            versao: None,
            leds_na_bios: None,
            encontrado: None,
        }
    }

    fn esquecer(&mut self) {
        self.modo = Modo::Indefinido;
        self.ultimos.clear();
        self.repeticao.concluir();
    }

    fn exigir_validacao(&self) -> Resultado<()> {
        if self.validada {
            Ok(())
        } else {
            Err(ErroHw::Recusado("a placa-mãe ainda não foi conferida".into()))
        }
    }

    /// Conteudo atual do chip. Qualquer tamanho ou cabecalho diferente do esperado impede a escrita.
    fn ler_config(&mut self) -> Resultado<Config> {
        // 200 bytes: folga para perceber um relatorio maior do que o esperado.
        let v = self.t.ler_feature(ID_CONFIG, 200)?;
        match <Config>::try_from(v.as_slice()) {
            Ok(c) if c[0] == ID_CONFIG => Ok(c),
            _ => Err(ErroHw::Recusado(format!("a placa-mãe respondeu com um formato inesperado ({} bytes)", v.len()))),
        }
    }

    /// Unica saida de pacotes 0x52.
    fn enviar_config(&mut self, mut c: Config, gravar: bool) -> Resultado<()> {
        self.exigir_validacao()?;
        c[0] = ID_CONFIG;
        c[POS_GRAVAR] = u8::from(gravar);
        self.t.enviar_feature(&c)
    }

    fn descrever(&self, c: &Config) -> String {
        if c[Saida::Placa.posicao(self.placa.modelo)] == MODO_DIRETO {
            return "modo direto, esperando cores".into();
        }
        let zona = |s: &Saida| {
            let p = s.posicao(self.placa.modelo);
            format!("{}: efeito {} {}", s.nomes().0, c[p], Cor::nova(c[p + 1], c[p + 2], c[p + 3]).hex())
        };
        self.saidas.iter().map(zona).collect::<Vec<_>>().join(", ")
    }

    fn leds(&self, saida: Saida) -> usize {
        self.saidas.iter().position(|s| *s == saida).map_or(0, |i| self.info.zonas[i].leds.len())
    }

    fn contagens(&self) -> [usize; 3] {
        [Saida::Arco1, Saida::Arco2, Saida::Arco3].map(|s| self.leds(s))
    }

    /// Verdadeiro quando o total nao cabe com folga em um pacote so.
    fn separado(&self) -> bool {
        let fixos: usize = self.placa.fixos.iter().map(|n| usize::from(*n)).sum();
        fixos + self.contagens().iter().sum::<usize>() >= LIMITE_PACOTE_UNICO
    }

    fn pacotes(&self, q: &Quadro) -> Vec<Vec<u8>> {
        let [placa, tubo1, tubo2, fitas] = self.placa.fixos.map(usize::from);
        let (fita, arcos) = (placa + tubo1 + tubo2, placa + tubo1 + tubo2 + fitas);
        let n = self.contagens().map(|n| n.max(1));
        let separado = self.separado();
        let mut juntos = [Cor::PRETO; LEDS_POR_PACOTE];
        let mut usados = 0;
        let mut pacotes = Vec::new();
        // As enderecaveis por ultimo: em placas sem posicao reservada para a JRGB, sao elas que valem.
        for arco in [false, true] {
            for (s, cores) in self.saidas.iter().zip(&q.zonas).filter(|(s, _)| s.enderecavel() == arco) {
                let (inicio, destino) = match s {
                    Saida::Placa => (0, [6, 0]),
                    Saida::Tubo1 => (placa, [6, 0]),
                    Saida::Tubo2 => (placa + tubo1, [6, 0]),
                    Saida::Fita1 => (fita, [6, 0]),
                    Saida::Fita2 => (fita + 1, [6, 0]),
                    Saida::Arco1 => (arcos, [4, 0]),
                    Saida::Arco2 => (arcos + n[0], [4, 1]),
                    Saida::Arco3 => (arcos + n[0] + n[1], [5, 0]),
                };
                if arco && separado {
                    pacotes.push(pacote_quadro(destino, cores));
                    continue;
                }
                for (d, c) in juntos.iter_mut().skip(inicio).zip(cores) {
                    *d = *c;
                }
                usados = usados.max((inicio + cores.len()).min(LEDS_POR_PACOTE));
            }
        }
        if usados > 0 {
            pacotes.push(pacote_quadro([6, 0], &juntos[..usados]));
        }
        pacotes
    }

    fn enviar_direto(&mut self, q: &Quadro) -> Resultado<bool> {
        let pacotes = self.pacotes(q);
        if self.modo != Modo::Direto {
            let c = config_direta(self.contagens().map(|n| n.min(usize::from(MAX_LEDS_SAIDA)) as u8), self.separado(), self.placa.fixos[2] > 0);
            self.ultimos.clear();
            self.enviar_config(c, false)?;
            self.modo = Modo::Direto;
            self.t.pausar(ENTRE_PACOTES);
        }
        let agora = self.t.agora();
        let igual = pacotes == self.ultimos;
        if igual && !self.repeticao.vencida(agora) {
            return Ok(false);
        }
        let mut primeiro = true;
        for (i, p) in pacotes.iter().enumerate() {
            if igual || self.ultimos.get(i) != Some(p) {
                if !std::mem::take(&mut primeiro) {
                    self.t.pausar(ENTRE_PACOTES);
                }
                self.t.enviar_feature(p)?;
            }
        }
        if igual {
            self.repeticao.concluir();
        } else {
            self.ultimos = pacotes;
            self.repeticao.armar(agora);
        }
        Ok(true)
    }

    fn montar_firmware(&mut self, zonas: &[Iluminacao]) -> Resultado<Config> {
        self.exigir_validacao()?;
        if zonas.len() != self.saidas.len() {
            return Err(ErroHw::Falha("quantidade de zonas errada".into()));
        }
        let saidas: Vec<(Saida, u16)> = self.saidas.iter().zip(&self.info.zonas).map(|(s, z)| (*s, z.leds.len() as u16)).collect();
        let atual = self.ler_config()?;
        config_firmware(&atual, self.placa, &saidas, zonas).ok_or(ErroHw::NaoSuportado)
    }

    fn enviar_firmware(&mut self, zonas: &[Iluminacao]) -> Resultado<bool> {
        if matches!(&self.modo, Modo::Firmware(z) if z == zonas) {
            return Ok(false);
        }
        let c = self.montar_firmware(zonas)?;
        self.esquecer();
        self.enviar_config(c, false)?;
        self.modo = Modo::Firmware(zonas.to_vec());
        Ok(true)
    }

    /// Consulta so de leitura (01 `comando` CC...). Sem resposta ou com resposta estranha, devolve `None`.
    fn consultar(&mut self, comando: u8) -> Option<Vec<u8>> {
        let c = self.t.caps();
        if c.saida != 64 || c.entrada != 64 {
            return None;
        }
        let mut pedido = [0xCC; 64];
        pedido[..2].copy_from_slice(&[0x01, comando]);
        self.t.limpar_entrada();
        self.t.escrever(&pedido).ok()?;
        for _ in 0..3 {
            let r = self.t.ler(Duration::from_millis(200)).ok()??;
            if r.len() > 6 && r[0] == 0x01 {
                return Some(r);
            }
        }
        None
    }

    fn gravar_cor(&mut self, cor: Cor) -> Resultado<()> {
        let c = self.montar_firmware(&vec![Iluminacao::fixa(cor); self.saidas.len()])?;
        self.esquecer();
        self.enviar_config(c, false)?;
        self.t.pausar(ENTRE_PACOTES);
        // Conta a partir da tentativa: uma falha no meio tambem pode ter gasto flash.
        self.gravada_em = Some(self.t.agora());
        self.enviar_config(c, true)?;
        self.t.pausar(ESPERA_FLASH);
        let lido = self.ler_config()?;
        let confere = self.saidas.iter().map(|s| s.posicao(self.placa.modelo)).all(|p| lido[p..p + 4] == c[p..p + 4]);
        if confere {
            Ok(())
        } else {
            Err(ErroHw::Falha("a placa-mãe não confirmou a cor gravada".into()))
        }
    }
}

impl Controlador for PlacaMsi {
    fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    /// Confere a placa sem mudar a iluminacao. O modo direto so e ligado no primeiro `aplicar`, para nao apagar os
    /// fans quando o proximo pedido for um efeito do proprio chip.
    fn iniciar(&mut self) -> Resultado<()> {
        self.validada = false;
        self.esquecer();
        if protocolo_novo(self.t.caps()) {
            return Err(ErroHw::Recusado("esta placa-mãe usa o protocolo novo de iluminação".into()));
        }
        if let Some(f) = formato_inesperado(self.t.caps(), self.placa.por_led) {
            return Err(ErroHw::Recusado(format!("a placa-mãe tem um formato de comunicação inesperado ({f})")));
        }
        let atual = self.ler_config()?;
        self.encontrado = Some(self.descrever(&atual));
        let minimo = self.placa.firmware_minimo;
        if !self.consultada || minimo > 0 && self.versao.is_none() {
            self.consultada = true;
            if let Some(r) = self.consultar(0xB0) {
                self.versao = Some(r[2]).filter(|v| ![0x00, 0xCC, 0xFF].contains(v));
                self.info.firmware = self.versao.map(|v| format!("{}.{}", v >> 4, v & 0x0F));
                // Sem resposta a primeira, uma resposta atrasada seria confundida com a desta.
                self.leds_na_bios = self.consultar(0xBA).map(|r| r[6] == 1);
            }
        }
        if minimo > 0 && self.versao.is_none_or(|v| v < minimo) {
            return Err(ErroHw::Recusado("o firmware do controlador de LEDs é antigo demais ou não foi identificado".into()));
        }
        self.validada = true;
        Ok(())
    }

    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool> {
        conferir_quadro(&self.info, quadro)?;
        self.exigir_validacao()?;
        let r = if self.placa.por_led {
            self.enviar_direto(quadro)
        } else {
            let zonas: Vec<Iluminacao> = quadro.zonas.iter().map(|z| Iluminacao::fixa(z.first().copied().unwrap_or_default())).collect();
            self.enviar_firmware(&zonas)
        };
        if r.is_err() {
            self.esquecer();
        }
        r
    }

    fn aplicar_firmware(&mut self, zonas: &[Iluminacao]) -> Resultado<bool> {
        let r = self.enviar_firmware(zonas);
        if r.is_err() {
            self.esquecer();
        }
        r
    }

    fn encontrado(&self) -> Option<String> {
        self.encontrado.clone()
    }

    fn gravar_inicializacao(&mut self, cor: Cor) -> Resultado<()> {
        self.exigir_validacao()?;
        let agora = self.t.agora();
        if self.gravada_em.is_some_and(|t| agora.saturating_duration_since(t) < ENTRE_GRAVACOES) {
            return Err(ErroHw::Recusado("a cor acabou de ser gravada; espere alguns segundos para gravar de novo".into()));
        }
        let r = self.gravar_cor(cor);
        self.esquecer();
        r
    }

    fn redimensionar(&mut self, zona: &str, leds: u16) -> Resultado<()> {
        let z = self.info.zonas.iter_mut().find(|z| z.id == zona).ok_or(ErroHw::NaoSuportado)?;
        let (min, max) = z.redimensionavel.ok_or(ErroHw::NaoSuportado)?;
        z.leds = linha(leds.clamp(min, max));
        self.esquecer();
        Ok(())
    }

    fn estatisticas(&mut self) -> Vec<Estatistica> {
        let mut v = Vec::new();
        if let Some(l) = self.leds_na_bios {
            v.push(Estatistica::nova("LEDs na BIOS", if l { "ligados" } else { "desligados" }));
        }
        let modo = match self.modo {
            Modo::Indefinido => return v,
            Modo::Direto => "cores enviadas pelo Matiz",
            Modo::Firmware(_) => "efeito no próprio chip",
        };
        v.push(Estatistica::nova("Modo", modo));
        v
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::hid::falso::{Falso, Op, FEATURES_7E27};

    /// Pacotes extraidos por script do plugin que hoje funciona nesta maquina, com 60/60 e 200/200 LEDs.
    const PLUGIN_60: &str = "5201000000080000008000010000002a0000008000010000002a0000008000000000002800000080003c000000002800000080003c01000000280000008200010100000028000000800025000000a90000009f00010000002800000080000100000028000000800001000000280000008000010000002800000080000100000028000000800001000000280000008000010000002800000080000100000028000000800001000000280000008000010000002a000000800000";
    const PLUGIN_200: &str = "5200000000080000008000000000002a0000008000000000002a000000800025000000290000008000c825000000290000008000c825000000290000008200010100000028000000800025000000a9000000b100010000002800000080000100000028000000800001000000280000008000010000002800000080000100000028000000800001000000280000008000010000002800000080000100000028000000800001000000280000008000010000002a000000800000";

    const VERMELHO: Cor = Cor::nova(255, 0, 0);
    const AZUL: Cor = Cor::nova(1, 2, 250);

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
    }

    fn interface(vid: u16, pid: u16, serie: &str, features: &[(u8, usize)]) -> InterfaceHid {
        let feature = features.iter().map(|(_, n)| *n).max().unwrap_or(0);
        let caps = Caps { usage_page: 1, usage: 0, entrada: 64, saida: 64, feature, ids_saida: vec![1], features: features.to_vec() };
        InterfaceHid { vid, pid, serie: serie.into(), caps, ..Default::default() }
    }

    /// Descritores que nao podem ser aceitos, e se a causa e o protocolo novo.
    fn descritores_ruins() -> Vec<(Vec<(u8, usize)>, bool)> {
        let trocar = |id: u8, n: usize| FEATURES_7E27.map(|(i, t)| if i == id { (i, n) } else { (i, t) }).to_vec();
        let sem = |id: u8| FEATURES_7E27.into_iter().filter(|(i, _)| *i != id).collect::<Vec<_>>();
        let com = |id: u8, n: usize| FEATURES_7E27.into_iter().chain([(id, n)]).collect::<Vec<_>>();
        let mut v: Vec<_> = [0, 184, 186, 761].into_iter().map(|n| (trocar(0x52, n), false)).collect();
        v.extend([0, 724, 726, 761].into_iter().map(|n| (trocar(0x53, n), false)));
        v.extend([(sem(0x52), false), (sem(0x53), false), (Vec::new(), false), (com(0x50, 290), true), (com(0x51, 761), true), (com(0x51, 0), true)]);
        v
    }

    fn criar(vid: u16, pid: u16, serie: &str) -> (PlacaMsi, Falso) {
        let i = interface(vid, pid, serie, &FEATURES_7E27);
        let f = Falso::novo(i.caps.clone());
        f.estado().features.insert(ID_CONFIG, bytes(PLUGIN_60));
        // Como o chip: guarda o ultimo 0x52 recebido, com o byte de gravacao zerado.
        f.estado().reacao = Some(Box::new(|d| {
            (d[0] == ID_CONFIG).then(|| {
                let mut v = d.to_vec();
                v[POS_GRAVAR] = 0;
                (ID_CONFIG, v)
            })
        }));
        let Achado::Sim(p) = identificar(&i) else { panic!("placa nao reconhecida") };
        (PlacaMsi::nova(Box::new(f.clone()), p, &i), f)
    }

    /// A placa do usuario, ja iniciada e com o registro limpo.
    fn placa() -> (PlacaMsi, Falso) {
        let (mut p, f) = criar(0x0DB0, 0x0076, "7E2700000001");
        p.iniciar().unwrap();
        f.tomar();
        (p, f)
    }

    /// Cores diferentes em cada LED.
    fn variado(p: &PlacaMsi) -> Quadro {
        let mut n = 0u32;
        let mut cor = || {
            n += 1;
            Cor::nova(n as u8, (n >> 8) as u8, 0xA5)
        };
        Quadro { zonas: p.info.zonas.iter().map(|z| z.leds.iter().map(|_| cor()).collect()).collect() }
    }

    fn rgb(cores: &[Cor]) -> Vec<u8> {
        cores.iter().flat_map(|c| [c.r, c.g, c.b]).collect()
    }

    #[test]
    fn config_direta_igual_ao_plugin() {
        assert_eq!(config_direta([60, 60, 0], false, false).to_vec(), bytes(PLUGIN_60));
        assert_eq!(config_direta([200, 200, 0], true, false).to_vec(), bytes(PLUGIN_200));
    }

    #[test]
    fn identifica_a_placa_do_usuario() {
        let (p, _) = criar(0x0DB0, 0x0076, "7E2700000001");
        let i = p.info();
        assert_eq!((i.id.as_str(), i.nome.as_str(), i.modelo.as_str()), ("msi-placa:7E2700000001", "MSI PRO B650M-P", "PRO B650M-P (MS-7E27)"));
        let z: Vec<_> = i.zonas.iter().map(|z| (z.id.as_str(), z.leds.len(), z.redimensionavel)).collect();
        assert_eq!(z, [("jrainbow1", 60, Some((1, 200))), ("jrainbow2", 60, Some((1, 200))), ("jrgb1", 1, None), ("jrgb2", 1, None)]);
        assert_eq!(i.zonas[0].nome, "Fans e fitas (JRAINBOW1)");
        let c = &i.capacidades;
        assert!(c.testado && c.evita_quadro_a_quadro && c.grava_inicializacao && c.fps_max == 20);
    }

    #[test]
    fn recusa_o_que_nao_conhece() {
        assert!(matches!(identificar(&interface(0x0DB0, 0x0076, "7FFF23013001", &FEATURES_7E27)), Achado::Aviso(_)));
        assert!(matches!(identificar(&interface(0x0DB0, 0x0076, "7é", &FEATURES_7E27)), Achado::Aviso(_)));
        assert!(matches!(identificar(&interface(0x1462, 0x7F01, "", &FEATURES_7E27)), Achado::Aviso(_)));
        // Mouse ou teclado MSI, e outra colecao da propria placa.
        assert_eq!(identificar(&interface(0x1462, 0x3FA4, "", &FEATURES_7E27)), Achado::Nao);
        let mut outra = interface(0x0DB0, 0x0076, "7E2700000001", &FEATURES_7E27);
        outra.caps.usage = 2;
        assert_eq!(identificar(&outra), Achado::Nao);
        assert!(matches!(identificar(&interface(0x1462, 0x7C91, "", &FEATURES_7E27)), Achado::Sim(p) if p.nome == "MAG B550 TOMAHAWK"));
    }

    #[test]
    fn so_a_placa_conferida_aparece_como_testada() {
        for p in PLACAS {
            let t = Box::new(Falso::novo(Caps::default()));
            let i = PlacaMsi::nova(t, p, &InterfaceHid::default());
            assert_eq!(i.info.capacidades.testado, p.modelo == 0x7E27, "{}", p.nome);
            assert!(i.info.zonas.iter().all(|z| !z.leds.is_empty()));
        }
        assert_eq!(PLACAS.len(), 96);
        let mut m: Vec<_> = PLACAS.iter().map(|p| p.modelo).collect();
        m.sort_unstable();
        m.dedup();
        assert_eq!(m.len(), PLACAS.len());
    }

    #[test]
    fn iniciar_le_e_nao_muda_a_iluminacao() {
        let (mut p, f) = criar(0x0DB0, 0x0076, "7E2700000001");
        let mut versao = vec![0u8; 64];
        versao[..3].copy_from_slice(&[0x01, 0x5A, 0x12]);
        let mut bios = vec![0u8; 64];
        bios[0] = 1;
        bios[6] = 1;
        f.estado().resposta = Some(Box::new(move |p| vec![if p[1] == 0xB0 { versao.clone() } else { bios.clone() }]));
        p.iniciar().unwrap();
        let pedido = |c: u8| {
            let mut v = vec![0xCC; 64];
            v[0] = 1;
            v[1] = c;
            Op::Saida(v)
        };
        assert_eq!(f.tomar(), [Op::Leitura(ID_CONFIG), pedido(0xB0), pedido(0xBA)]);
        assert_eq!(p.info.firmware.as_deref(), Some("1.2"));
        assert_eq!(p.estatisticas(), [Estatistica::nova("LEDs na BIOS", "ligados")]);
        // As consultas sao feitas uma vez so.
        p.iniciar().unwrap();
        assert_eq!(f.tomar(), [Op::Leitura(ID_CONFIG)]);
    }

    #[test]
    fn consultas_sem_resposta_sao_toleradas() {
        let (mut p, f) = criar(0x0DB0, 0x0076, "7E2700000001");
        p.iniciar().unwrap();
        assert_eq!(f.escritas().len(), 1);
        assert!(p.info.firmware.is_none() && p.estatisticas().is_empty());
    }

    #[test]
    fn relatorio_errado_impede_qualquer_escrita() {
        for ruim in [vec![0x52; 184], vec![0x52; 186], vec![0x51; 185], vec![], vec![0x52; 200]] {
            let (mut p, f) = criar(0x0DB0, 0x0076, "7E2700000001");
            f.estado().features.insert(ID_CONFIG, ruim);
            assert!(matches!(p.iniciar(), Err(ErroHw::Recusado(_))));
            let q = variado(&p);
            assert!(p.aplicar(&q).is_err());
            assert!(p.aplicar_firmware(&vec![Iluminacao::fixa(VERMELHO); 4]).is_err());
            assert!(p.gravar_inicializacao(VERMELHO).is_err());
            assert!(f.escritas().is_empty());
        }
    }

    #[test]
    fn descritor_real_da_placa_e_aceito() {
        // A capability e 761 por causa dos relatorios 0xA0 a 0xA2, que nao tem a ver com o protocolo novo.
        let i = interface(0x0DB0, 0x0076, "7E2700000001", &FEATURES_7E27);
        assert_eq!(i.caps.feature, 761);
        assert!(matches!(identificar(&i), Achado::Sim(p) if p.modelo == 0x7E27));
        let (mut p, f) = criar(0x0DB0, 0x0076, "7E2700000001");
        p.iniciar().unwrap();
        // O Windows pode contar o buffer todo; a cauda de zeros nao muda o resultado.
        for total in [200, 761] {
            f.estado().features.get_mut(&ID_CONFIG).unwrap().resize(total, 0);
            p.iniciar().unwrap();
        }
        let q = variado(&p);
        p.aplicar(&q).unwrap();
        p.gravar_inicializacao(AZUL).unwrap();
        assert!(f.escritas().iter().all(|e| matches!((e[0], e.len()), (0x52, 185) | (0x53, 725) | (0x01, 64))));
    }

    #[test]
    fn descritor_diferente_impede_qualquer_acesso() {
        for (features, novo) in descritores_ruins() {
            let i = interface(0x0DB0, 0x0076, "7E2700000001", &features);
            let Achado::Aviso(a) = identificar(&i) else { panic!("{features:x?}") };
            assert_eq!((a.contains("protocolo novo"), a.contains("formato de comunicação inesperado")), (novo, !novo), "{a}");
            let f = Falso::novo(i.caps.clone());
            let mut p = PlacaMsi::nova(Box::new(f.clone()), PLACAS.iter().find(|p| p.modelo == 0x7E27).unwrap(), &i);
            let Err(ErroHw::Recusado(e)) = p.iniciar() else { panic!("{features:x?}") };
            assert_eq!(e.contains("protocolo novo"), novo, "{e}");
            let q = variado(&p);
            assert!(p.aplicar(&q).is_err() && p.gravar_inicializacao(AZUL).is_err());
            assert!(f.tomar().is_empty());
        }
        // Placa de uma cor por saida nao usa o 0x53.
        assert!(matches!(identificar(&interface(0x1462, 0x7C37, "", &[(0x52, 185)])), Achado::Sim(_)));
        assert!(matches!(identificar(&interface(0x1462, 0x7C91, "", &[(0x52, 185)])), Achado::Aviso(_)));
    }

    #[test]
    fn antes_de_iniciar_nada_e_escrito() {
        let (mut p, f) = criar(0x0DB0, 0x0076, "7E2700000001");
        let q = variado(&p);
        assert!(matches!(p.aplicar(&q), Err(ErroHw::Recusado(_))));
        assert!(matches!(p.aplicar_firmware(&vec![Iluminacao::fixa(AZUL); 4]), Err(ErroHw::Recusado(_))));
        assert!(matches!(p.gravar_inicializacao(AZUL), Err(ErroHw::Recusado(_))));
        assert!(f.tomar().is_empty());
    }

    #[test]
    fn quadro_unico_com_60_mais_60() {
        let (mut p, f) = placa();
        let q = variado(&p);
        assert_eq!(p.aplicar(&q), Ok(true));
        let e = f.escritas();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0], bytes(PLUGIN_60));
        let mut esperado = vec![0x53, 0x25, 0x06, 0x00, 0x00];
        for z in [2, 3, 0, 1] {
            esperado.extend(rgb(&q.zonas[z]));
        }
        esperado.resize(725, 0);
        assert_eq!(e[1], esperado);
    }

    #[test]
    fn quadro_igual_repete_uma_vez_so() {
        let (mut p, f) = placa();
        let q = variado(&p);
        p.aplicar(&q).unwrap();
        let primeiro = f.escritas().pop().unwrap();
        f.avancar(999);
        assert_eq!(p.aplicar(&q), Ok(false));
        f.avancar(1);
        assert_eq!(p.aplicar(&q), Ok(true));
        assert_eq!(f.escritas(), [primeiro]);
        f.avancar(60_000);
        assert_eq!(p.aplicar(&q), Ok(false));
        assert!(f.tomar().is_empty());
        // Cor nova: so o quadro, sem refazer a configuracao.
        let outro = Quadro::uniforme(p.info(), AZUL);
        assert_eq!(p.aplicar(&outro), Ok(true));
        assert_eq!(f.escritas().iter().map(|e| e[0]).collect::<Vec<_>>(), [0x53]);
    }

    #[test]
    fn limites_de_leds() {
        for (a, b, separado) in [(1, 1, false), (60, 60, false), (116, 116, false), (117, 116, true), (200, 1, false), (200, 60, true), (200, 200, true)] {
            let (mut p, f) = placa();
            p.redimensionar("jrainbow1", a).unwrap();
            p.redimensionar("jrainbow2", b).unwrap();
            let q = variado(&p);
            p.aplicar(&q).unwrap();
            let ops = f.tomar();
            let e: Vec<&Vec<u8>> = ops.iter().filter_map(|o| if let Op::Feature(d) = o { Some(d) } else { None }).collect();
            assert_eq!((e[0].len(), e[0][41], e[0][52]), (185, a as u8, b as u8));
            assert!(e[1..].iter().all(|x| x.len() == 725));
            if separado {
                assert_eq!(e.len(), 4, "{a}+{b}");
                assert_eq!((e[0][1], e[0][31], e[0][42], e[0][82]), (0, 0x25, 0x25, 0xB1));
                for (pacote, (cabeca, cores)) in e[1..].iter().zip([([0x53, 0x25, 4, 0, 0], rgb(&q.zonas[0])), ([0x53, 0x25, 4, 1, 0], rgb(&q.zonas[1])), ([0x53, 0x25, 6, 0, 0], rgb(&[q.zonas[2][0], q.zonas[3][0]]))]) {
                    let mut esperado = cabeca.to_vec();
                    esperado.extend(cores);
                    esperado.resize(725, 0);
                    assert_eq!(**pacote, esperado);
                }
                // Sempre ha uma pausa entre dois pacotes.
                assert!(ops.windows(2).all(|w| !matches!(w, [Op::Feature(_), Op::Feature(_)])));
                assert!(ops.iter().all(|o| !matches!(o, Op::Pausa(ms) if !(10..=13).contains(ms))));
            } else {
                assert_eq!(e.len(), 2, "{a}+{b}");
                let fim = 5 + 3 * (2 + usize::from(a) + usize::from(b));
                assert_eq!(e[1][5 + 6..fim], [rgb(&q.zonas[0]), rgb(&q.zonas[1])].concat());
                assert!(e[1][fim..].iter().all(|b| *b == 0));
            }
        }
        let (mut p, _) = placa();
        p.redimensionar("jrainbow1", 0).unwrap();
        p.redimensionar("jrainbow2", 999).unwrap();
        assert_eq!((p.info.zonas[0].leds.len(), p.info.zonas[1].leds.len()), (1, 200));
        assert_eq!(p.redimensionar("jrgb1", 2), Err(ErroHw::NaoSuportado));
        assert_eq!(p.redimensionar("x", 2), Err(ErroHw::NaoSuportado));
    }

    #[test]
    fn modo_separado_envia_so_a_saida_que_mudou() {
        let (mut p, f) = placa();
        p.redimensionar("jrainbow1", 200).unwrap();
        p.redimensionar("jrainbow2", 200).unwrap();
        let mut q = variado(&p);
        p.aplicar(&q).unwrap();
        f.tomar();
        q.zonas[1][199] = VERMELHO;
        p.aplicar(&q).unwrap();
        assert_eq!(f.escritas().iter().map(|e| e[..5].to_vec()).collect::<Vec<_>>(), [[0x53, 0x25, 4, 1, 0]]);
        f.avancar(1000);
        assert_eq!(p.aplicar(&q), Ok(true));
        assert_eq!(f.escritas().len(), 3);
    }

    #[test]
    fn cor_fixa_no_chip_partindo_do_modo_direto() {
        let (mut p, f) = placa();
        assert_eq!(p.aplicar_firmware(&vec![Iluminacao::fixa(AZUL); 4]), Ok(true));
        let e = f.escritas();
        assert_eq!(e.len(), 1);
        let mut esperado = bytes(PLUGIN_60);
        let zona = [1, 1, 2, 250, 0x28, 1, 2, 250, 0x80, 0];
        // JRGB1, JRAINBOW1, JRAINBOW2 e JRGB2 (que nesta placa mora em 134).
        for pos in [1, 31, 42, 134] {
            esperado[pos..pos + 10].copy_from_slice(&zona);
        }
        // Placa sem LEDs proprios: a zona copia a JRGB e deixa de mandar nas saidas enderecaveis.
        esperado[74..84].copy_from_slice(&[1, 1, 2, 250, 0x28, 1, 2, 250, 0x81, 0]);
        esperado[41] = 60;
        esperado[52] = 60;
        assert_eq!(e[0], esperado);
        assert_eq!(p.aplicar_firmware(&vec![Iluminacao::fixa(AZUL); 4]), Ok(false));
        assert!(f.escritas().is_empty());
    }

    #[test]
    fn preto_fixo_mantem_brilho_normal() {
        let (mut p, f) = placa();
        p.aplicar_firmware(&vec![Iluminacao::fixa(Cor::PRETO); 4]).unwrap();
        let e = f.escritas();
        assert_eq!(e[0][31..41], [1, 0, 0, 0, 0x28, 0, 0, 0, 0x80, 0]);
    }

    #[test]
    fn efeitos_do_chip() {
        let (mut p, f) = placa();
        let z = |efeito, velocidade, brilho| Iluminacao { efeito, velocidade, brilho, ..Iluminacao::fixa(Cor::nova(200, 100, 0)) };
        let zonas = [z(TipoEfeito::OndaArcoIris, 1.0, 0.5), z(TipoEfeito::Respiracao, 0.0, 0.5), z(TipoEfeito::Cometa, 0.5, 1.0), z(TipoEfeito::Fixo, 0.5, 1.0)];
        p.aplicar_firmware(&zonas).unwrap();
        let e = f.escritas().remove(0);
        // Onda: velocidade alta (2), brilho 5 de 10, cores do chip (bit 0x80 apagado), 60 LEDs.
        assert_eq!(e[31..42], [26, 200, 100, 0, 5 << 2 | 2, 200, 100, 0, 0x00, 0, 60]);
        assert_eq!(e[42..53], [2, 100, 50, 0, 10 << 2, 100, 50, 0, 0x80, 0, 60]);
        assert_eq!(e[1..11], [7, 200, 100, 0, 10 << 2 | 1, 200, 100, 0, 0x80, 0]);
        assert_eq!(e[134..144], [1, 200, 100, 0, 10 << 2, 200, 100, 0, 0x80, 0]);
        // Efeito acima de 5 na JRGB1: a placa executa o mesmo efeito e sincroniza JRGB e JPIPE.
        assert_eq!(e[74..84], [7, 200, 100, 0, 0x80 | 10 << 2 | 1, 200, 100, 0, 0xB1, 0]);
        // Na volta a efeitos simples a sincronizacao some.
        p.aplicar_firmware(&vec![Iluminacao::fixa(VERMELHO); 4]).unwrap();
        let e = f.escritas().remove(0);
        assert_eq!((e[74], e[78], e[82]), (1, 0x28, 0x81));
        assert_eq!(p.aplicar_firmware(&vec![z(TipoEfeito::Aurora, 0.5, 1.0); 4]), Err(ErroHw::NaoSuportado));
        assert!(p.aplicar_firmware(&[]).is_err());
        assert!(f.escritas().is_empty());
    }

    #[test]
    fn cada_modo_do_chip_byte_a_byte() {
        // Modos que SetupModes do OpenRGB deixa ativos; os demais nunca podem sair.
        const ATIVOS: [u8; 22] = [1, 2, 3, 4, 5, 7, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 26, 27, 29, 35, 36, 38];
        let esperados: &[(TipoEfeito, u8, bool)] = &[
            (TipoEfeito::Fixo, 1, true),
            (TipoEfeito::Respiracao, 2, true),
            (TipoEfeito::Relampago, 5, true),
            (TipoEfeito::Cometa, 7, true),
            (TipoEfeito::RodaCores, 15, false),
            (TipoEfeito::Batimento, 21, true),
            (TipoEfeito::CicloCores, 22, false),
            (TipoEfeito::OndaCores, 23, true),
            (TipoEfeito::Perseguicao, 24, true),
            (TipoEfeito::OndaArcoIris, 26, false),
            (TipoEfeito::Varredura, 27, true),
            (TipoEfeito::Empilhar, 36, true),
            (TipoEfeito::Fogo, 38, false),
        ];
        let (mut p, f) = placa();
        assert_eq!(p.info.capacidades.efeitos_firmware, esperados.iter().map(|e| e.0).collect::<Vec<_>>());
        for &(efeito, modo, propria) in esperados {
            assert!(ATIVOS.contains(&modo));
            let i = Iluminacao { efeito, cores: vec![Cor::nova(200, 100, 0), Cor::nova(0, 20, 240)], velocidade: 1.0, brilho: 0.5, ..Iluminacao::fixa(AZUL) };
            p.aplicar_firmware(&vec![i; 4]).unwrap();
            let e = f.escritas().remove(0);
            let velocidade = if modo == 1 { 0 } else { 2 };
            let zona = match (propria, efeito) {
                (true, TipoEfeito::OndaCores) => [modo, 100, 50, 0, 10 << 2 | 2, 0, 10, 120, 0x80, 0],
                (true, _) => [modo, 100, 50, 0, 10 << 2 | velocidade, 100, 50, 0, 0x80, 0],
                (false, _) => [modo, 200, 100, 0, 5 << 2 | 2, 200, 100, 0, 0x00, 0],
            };
            for pos in [1, 31, 42, 134] {
                assert_eq!(e[pos..pos + 10], zona, "{efeito:?} em {pos}");
            }
            assert_eq!((e[41], e[52], e[POS_GRAVAR]), (60, 60, 0));
            // A zona da placa executa o mesmo e, acima do modo 5, puxa JRGB e JPIPE.
            let mut comando = zona;
            comando[8] |= 0x01;
            if modo > 5 {
                comando[4] |= 0x80;
                comando[8] |= 0x30;
            }
            assert_eq!(e[74..84], comando, "{efeito:?}");
        }
    }

    #[test]
    fn onda_de_cores_com_uma_cor_so_repete_a_cor() {
        let i = Iluminacao { efeito: TipoEfeito::OndaCores, ..Iluminacao::fixa(AZUL) };
        let a = ajuste(&i).unwrap();
        assert_eq!((a.cor, a.cor2), (AZUL, AZUL));
    }

    #[test]
    fn sincronizacao_usa_a_saida_que_precisa_dela() {
        let (mut p, f) = placa();
        let mut zonas = vec![Iluminacao::fixa(AZUL); 4];
        zonas[3] = Iluminacao { efeito: TipoEfeito::Cometa, ..Iluminacao::fixa(VERMELHO) };
        p.aplicar_firmware(&zonas).unwrap();
        let e = f.escritas().remove(0);
        assert_eq!((e[74], e[75], e[78] & 0x80, e[82] & 0x30), (7, 255, 0x80, 0x30));
        assert_eq!((e[31], e[42]), (1, 1));
    }

    #[test]
    fn troca_entre_direto_e_firmware_refaz_a_configuracao() {
        let (mut p, f) = placa();
        let q = variado(&p);
        let z = vec![Iluminacao::fixa(AZUL); 4];
        let ids = |f: &Falso| f.escritas().iter().map(|e| (e[0], e[74])).collect::<Vec<_>>();
        p.aplicar(&q).unwrap();
        assert_eq!(ids(&f)[0], (0x52, 0x25));
        p.aplicar_firmware(&z).unwrap();
        assert_eq!(ids(&f), [(0x52, 1)]);
        p.aplicar(&q).unwrap();
        let e = f.escritas();
        assert_eq!((e.len(), &e[0], e[1][0]), (2, &bytes(PLUGIN_60), 0x53));
        // Redimensionar e reiniciar tambem, mesmo com o quadro igual.
        p.redimensionar("jrainbow2", 60).unwrap();
        p.aplicar(&q).unwrap();
        assert_eq!(f.escritas().len(), 2);
        p.iniciar().unwrap();
        f.tomar();
        p.aplicar(&q).unwrap();
        assert_eq!(f.escritas().len(), 2);
    }

    #[test]
    fn erro_no_envio_recomeca_pela_configuracao() {
        let (mut p, f) = placa();
        let q = variado(&p);
        p.aplicar(&q).unwrap();
        f.tomar();
        f.estado().falha = Some(ErroHw::Desconectado);
        let outro = Quadro::uniforme(p.info(), AZUL);
        assert_eq!(p.aplicar(&outro), Err(ErroHw::Desconectado));
        p.aplicar(&outro).unwrap();
        assert_eq!(f.escritas().iter().map(|e| e[0]).collect::<Vec<_>>(), [0x52, 0x53]);
    }

    #[test]
    fn gravacao_permanente_so_por_gravar_inicializacao() {
        let (mut p, f) = placa();
        let q = variado(&p);
        let z = |e| vec![Iluminacao { efeito: e, ..Iluminacao::fixa(AZUL) }; 4];
        let mut todas = Vec::new();
        for _ in 0..3 {
            p.iniciar().unwrap();
            p.aplicar(&q).unwrap();
            f.avancar(1500);
            p.aplicar(&q).unwrap();
            for (e, ..) in MODOS {
                p.aplicar_firmware(&z(*e)).unwrap();
            }
            p.redimensionar("jrainbow1", 200).unwrap();
            p.redimensionar("jrainbow2", 200).unwrap();
            let q2 = variado(&p);
            p.aplicar(&q2).unwrap();
            p.redimensionar("jrainbow1", 60).unwrap();
            p.redimensionar("jrainbow2", 60).unwrap();
            p.estatisticas();
            todas.extend(f.escritas());
            // Mesmo que o chip devolva o byte de gravacao aceso, ele nao e repetido.
            f.estado().features.get_mut(&ID_CONFIG).unwrap()[POS_GRAVAR] = 1;
        }
        let configs: Vec<_> = todas.iter().filter(|e| e[0] == ID_CONFIG).collect();
        assert!(configs.len() > 15);
        assert!(configs.iter().all(|e| e.len() == 185 && e[POS_GRAVAR] == 0));
        assert!(todas.iter().all(|e| matches!((e[0], e.len()), (0x52, 185) | (0x53, 725) | (0x01, 64))));

        p.gravar_inicializacao(VERMELHO).unwrap();
        let ops = f.tomar();
        let [Op::Leitura(0x52), Op::Feature(a), Op::Pausa(_), Op::Feature(b), Op::Pausa(_), Op::Leitura(0x52)] = ops.as_slice() else { panic!("{ops:?}") };
        assert_eq!((a[POS_GRAVAR], b[POS_GRAVAR]), (0, 1));
        assert_eq!(a[..POS_GRAVAR], b[..POS_GRAVAR]);
        for pos in [1, 31, 42, 74, 134] {
            assert_eq!(b[pos..pos + 8], [1, 255, 0, 0, 0x28, 255, 0, 0]);
        }
        // Repetir logo em seguida e recusado; depois do prazo, aceito.
        assert!(matches!(p.gravar_inicializacao(VERMELHO), Err(ErroHw::Recusado(_))));
        assert!(f.escritas().is_empty());
        f.avancar(10_000);
        p.gravar_inicializacao(VERMELHO).unwrap();
        // Depois de gravar, o proximo quadro refaz o modo direto, sem gravar.
        f.tomar();
        p.aplicar(&q).unwrap();
        let e = f.escritas();
        assert_eq!((e[0][0], e[0][POS_GRAVAR], e[1][0]), (0x52, 0, 0x53));
    }

    #[test]
    fn gravacao_nao_confirmada_vira_erro() {
        let (mut p, f) = placa();
        f.estado().reacao = None;
        assert!(matches!(p.gravar_inicializacao(VERMELHO), Err(ErroHw::Falha(_))));
        assert!(matches!(p.gravar_inicializacao(VERMELHO), Err(ErroHw::Recusado(_))));
    }

    #[test]
    fn placa_com_leds_proprios_e_jrgb2_antiga() {
        let (mut p, f) = criar(0x1462, 0x7C91, "");
        assert_eq!(p.info.id, "msi-placa:7C91");
        p.iniciar().unwrap();
        f.tomar();
        p.aplicar_firmware(&vec![Iluminacao::fixa(VERMELHO); 5]).unwrap();
        let e = f.escritas().remove(0);
        for pos in [1, 31, 42, 74, 84, 94, 104, 114, 124, 134, 174] {
            assert_eq!(e[pos..pos + 4], [1, 255, 0, 0], "{pos}");
        }
        assert_eq!((e[64], e[65], e[144], e[145]), (1, 0, 1, 0));
        // No quadro direto os 6 LEDs da placa e as 2 JRGB vem antes das enderecaveis.
        let q = variado(&p);
        p.aplicar(&q).unwrap();
        let e = f.escritas().pop().unwrap();
        let [arco1, arco2, fita1, fita2, placa] = q.zonas.as_slice() else { panic!() };
        assert_eq!(e[5..5 + 3 * 128], rgb(&[placa.clone(), fita1.clone(), fita2.clone(), arco1.clone(), arco2.clone()].concat()));
    }

    #[test]
    fn placa_sem_cor_por_led_usa_o_chip() {
        let (mut p, f) = criar(0x1462, 0x7C37, "");
        assert!(p.info.zonas.iter().all(|z| z.leds.len() == 1 && z.redimensionavel.is_none()));
        p.iniciar().unwrap();
        f.tomar();
        let q = Quadro::uniforme(p.info(), AZUL);
        assert_eq!(p.aplicar(&q), Ok(true));
        assert_eq!(p.aplicar(&q), Ok(false));
        let e = f.escritas();
        assert_eq!(e.len(), 1);
        assert_eq!((e[0][0], e[0][31], e[0][32], e[0][41], e[0][POS_GRAVAR]), (0x52, 1, 1, 60, 0));
    }

    #[test]
    fn firmware_antigo_demais_e_recusado() {
        for (versao, aceita) in [(0x05, false), (0x06, true), (0x10, true)] {
            let (mut p, f) = criar(0x1462, 0x7C56, "");
            let mut r = vec![0u8; 64];
            r[0] = 1;
            r[2] = versao;
            f.estado().resposta = Some(Box::new(move |_| vec![r.clone()]));
            assert_eq!(p.iniciar().is_ok(), aceita, "{versao:#x}");
        }
        let (mut p, _) = criar(0x1462, 0x7C56, "");
        assert!(p.iniciar().is_err());
    }
}
