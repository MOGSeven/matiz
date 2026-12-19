//! Bateria que o proprio Windows ja leu dos dispositivos Bluetooth. Nada e enviado a eles.
use super::{guardar, recordar, Leitura, Medidor};
use crate::inventario::pnp::{listar, localizar, propriedade, texto};
use crate::{ErroHw, Resultado};
use matiz_nucleo::{EstadoBateria, TipoDispositivo};
use std::collections::BTreeMap;
use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Properties::*;
use windows_sys::Win32::Foundation::DEVPROPKEY;

const NIVEL: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };
/// Nao documentada, mas e o que o painel do Windows mostra como "Conectado". So serve para negar a conexao.
const CONECTADO: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x83da6326_97a6_4088_9453_a1923f573b29), pid: 15 };
const CLASSE: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x2bd67d8b_8beb_48d5_87e0_6cda3428040a), pid: 10 };

/// Fim do UUID base do Bluetooth: tem 12 digitos como um endereco, e aparece em todo no de servico.
const FIM_UUID_BASE: &str = "00805F9B34FB";

/// Um no do Gerenciador de Dispositivos. O mesmo aparelho costuma ter varios: ele mesmo e cada servico.
#[derive(Clone, PartialEq, Debug)]
struct No {
    id: String,
    nome: String,
    nivel: Option<u8>,
    conectado: bool,
    classe: Option<u32>,
}

/// `None` quando o no nao esta mais presente.
fn consultar(id: &str) -> Option<No> {
    let no = localizar(id)?;
    let (mut estado, mut problema) = (0, 0);
    // SAFETY: variaveis locais de saida.
    let ok = unsafe { CM_Get_DevNode_Status(&mut estado, &mut problema, no, 0) } == CR_SUCCESS;
    let negado = propriedade(no, &CONECTADO, DEVPROP_TYPE_BOOLEAN).is_some_and(|b| b[0] == 0);
    Some(No {
        id: id.into(),
        nome: texto(no, &DEVPKEY_Device_FriendlyName).unwrap_or_default(),
        nivel: propriedade(no, &NIVEL, DEVPROP_TYPE_BYTE).map(|b| b[0]).filter(|n| *n <= 100),
        conectado: ok && estado & DN_DEVICE_DISCONNECTED == 0 && !negado,
        classe: propriedade(no, &CLASSE, DEVPROP_TYPE_UINT32).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes),
    })
}

/// O endereco do aparelho e o ultimo trecho de 12 digitos hexadecimais do id.
fn endereco(id: &str) -> Option<String> {
    let id = id.to_ascii_uppercase();
    let e = id.split(|c: char| !c.is_ascii_alphanumeric()).rfind(|p| p.len() == 12 && p.bytes().all(|b| b.is_ascii_hexdigit()) && *p != FIM_UUID_BASE)?;
    (e != "000000000000").then(|| e.to_string())
}

fn do_aparelho(id: &str) -> bool {
    id.to_ascii_uppercase().contains("\\DEV_")
}

fn tipo(nos: &[No]) -> TipoDispositivo {
    // Servicos de fone com microfone: Headset (1108) e Hands-Free (111E).
    if nos.iter().any(|n| ["{00001108-", "{0000111E-"].iter().any(|s| n.id.to_ascii_uppercase().contains(s))) {
        return TipoDispositivo::Headset;
    }
    // Classe do Bluetooth: grupo nos bits 8 a 12, subtipo a partir do bit 2.
    match nos.iter().find_map(|n| n.classe).map(|c| (c >> 8 & 0x1F, c >> 2 & 0x3F)) {
        Some((4, 1 | 2 | 6)) => TipoDispositivo::Headset,
        Some((5, s)) if s >> 4 == 1 => TipoDispositivo::Teclado,
        Some((5, s)) if s >> 4 == 2 => TipoDispositivo::Mouse,
        _ => TipoDispositivo::Outro,
    }
}

/// Resumo dos nos de um aparelho: nivel, se houver, e se ele esta conectado agora.
fn resumir(nos: &[No]) -> (Option<u8>, bool) {
    let fonte = nos.iter().filter(|n| n.nivel.is_some()).max_by_key(|n| n.conectado);
    let mut aparelho = nos.iter().filter(|n| do_aparelho(&n.id)).peekable();
    let ligado = aparelho.peek().is_none() || aparelho.any(|n| n.conectado);
    (fonte.and_then(|n| n.nivel), ligado && fonte.is_none_or(|n| n.conectado))
}

type Fonte = Box<dyn Fn(&str) -> Option<No> + Send>;

struct Aparelho {
    id: String,
    nome: String,
    tipo: TipoDispositivo,
    nos: Vec<String>,
    ultimo: Option<u8>,
    fonte: Fonte,
}

impl Medidor for Aparelho {
    fn id(&self) -> &str {
        &self.id
    }
    fn nome(&self) -> &str {
        &self.nome
    }
    fn tipo(&self) -> TipoDispositivo {
        self.tipo
    }

    /// O Windows nao informa se o aparelho esta carregando, entao conectado aparece como `Descarregando`.
    fn ler(&mut self) -> Resultado<Leitura> {
        let nos: Vec<No> = self.nos.iter().filter_map(|id| (self.fonte)(id)).collect();
        if nos.is_empty() {
            return Err(ErroHw::Desconectado);
        }
        Ok(match resumir(&nos) {
            // Desconectado, o Windows continua mostrando o nivel antigo.
            (Some(n), true) => {
                self.ultimo = Some(n);
                guardar(&self.id, |m| m.nivel = Some(n));
                Leitura { nivel: Some(n), estado: EstadoBateria::Descarregando }
            }
            _ => Leitura { nivel: self.ultimo, estado: EstadoBateria::SemResposta },
        })
    }
}

fn aparelhos(nos: Vec<No>, fonte: impl Fn() -> Fonte) -> Vec<Aparelho> {
    let mut grupos: BTreeMap<String, Vec<No>> = BTreeMap::new();
    for n in nos {
        if let Some(e) = endereco(&n.id) {
            grupos.entry(e).or_default().push(n);
        }
    }
    grupos
        .into_iter()
        .filter(|(_, nos)| matches!(resumir(nos), (Some(_), true)))
        .map(|(e, nos)| {
            let nome = nos.iter().filter(|n| !n.nome.is_empty()).max_by_key(|n| do_aparelho(&n.id)).map_or("Dispositivo Bluetooth", |n| &n.nome).to_string();
            let id = format!("bluetooth:{e}");
            Aparelho { ultimo: recordar(&id).nivel, id, nome, tipo: tipo(&nos), nos: nos.into_iter().map(|n| n.id).collect(), fonte: fonte() }
        })
        .collect()
}

fn presentes() -> Vec<No> {
    ["BTHENUM", "BTHLE"].into_iter().flat_map(listar).filter_map(|id| consultar(&id)).collect()
}

pub fn descobrir() -> Vec<Box<dyn Medidor>> {
    aparelhos(presentes(), || Box::new(consultar)).into_iter().map(|a| Box::new(a) as Box<dyn Medidor>).collect()
}

/// Enderecos dos aparelhos conectados que informam bateria.
pub fn conectados() -> Vec<String> {
    aparelhos(presentes(), || Box::new(|_| None)).into_iter().map(|a| a.id).collect()
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::sync::{Arc, Mutex};

    const FONE: &str = r"BTHENUM\DEV_A1B2C3D4E5F6\7&1234ABCD&0&BLUETOOTHDEVICE_A1B2C3D4E5F6";
    const FONE_MAOS_LIVRES: &str = r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_VID&0001004C_PID&200E\7&1234ABCD&0&A1B2C3D4E5F6_C00000000";
    const MOUSE: &str = r"BTHLE\DEV_0A0B0C0D0E0F\8&11112222&0&0A0B0C0D0E0F";

    fn no(id: &str, nome: &str, nivel: Option<u8>) -> No {
        No { id: id.into(), nome: nome.into(), nivel, conectado: true, classe: None }
    }

    fn criar(nos: Vec<No>) -> (Vec<Aparelho>, Arc<Mutex<Vec<No>>>) {
        let m = Arc::new(Mutex::new(nos.clone()));
        let a = aparelhos(nos, || {
            let m = m.clone();
            Box::new(move |id| m.lock().unwrap().iter().find(|n| n.id == id).cloned())
        });
        (a, m)
    }

    #[test]
    fn endereco_ignora_uuid_e_servico_local() {
        for id in [FONE, FONE_MAOS_LIVRES] {
            assert_eq!(endereco(id).as_deref(), Some("A1B2C3D4E5F6"));
        }
        assert_eq!(endereco(r"BTHENUM\{0000110A-0000-1000-8000-00805F9B34FB}_LOCALMFG&0000\7&1&0&000000000000_00000000"), None);
        assert_eq!(endereco(r"BTHENUM\{0000110A-0000-1000-8000-00805F9B34FB}\7&1"), None);
    }

    #[test]
    fn junta_os_nos_do_mesmo_aparelho() {
        let mut mouse = no(MOUSE, "MX Master 3", Some(70));
        // Classe 0x0580: periferico apontador.
        mouse.classe = Some(0x0580);
        let (a, _) = criar(vec![no(FONE_MAOS_LIVRES, "Fone Hands-Free AG", Some(55)), no(FONE, "Fone", None), mouse, no(r"BTHLE\DEV_111111111111\1", "Sem bateria", None)]);
        let v: Vec<_> = a.iter().map(|a| (a.id(), a.nome(), a.tipo())).collect();
        assert_eq!(v, [("bluetooth:0A0B0C0D0E0F", "MX Master 3", TipoDispositivo::Mouse), ("bluetooth:A1B2C3D4E5F6", "Fone", TipoDispositivo::Headset)]);
    }

    #[test]
    fn tipo_pela_classe() {
        for (classe, esperado) in [(0x240404, TipoDispositivo::Headset), (0x240418, TipoDispositivo::Headset), (0x2540, TipoDispositivo::Teclado), (0x2580, TipoDispositivo::Mouse), (0x5A020C, TipoDispositivo::Outro), (0x240414, TipoDispositivo::Outro)] {
            assert_eq!(tipo(&[No { classe: Some(classe), ..no(MOUSE, "", None) }]), esperado, "{classe:#x}");
        }
        assert_eq!(tipo(&[no(MOUSE, "", None)]), TipoDispositivo::Outro);
    }

    #[test]
    fn desconectado_nao_aparece_e_depois_mantem_o_nivel() {
        let off = |n: No| No { conectado: false, ..n };
        assert!(criar(vec![off(no(MOUSE, "x", Some(70)))]).0.is_empty());
        assert!(criar(vec![no(FONE_MAOS_LIVRES, "x", Some(70)), off(no(FONE, "x", None))]).0.is_empty());
        let (mut a, m) = criar(vec![no(MOUSE, "x", Some(70))]);
        assert_eq!(a[0].ler(), Ok(Leitura { nivel: Some(70), estado: EstadoBateria::Descarregando }));
        m.lock().unwrap()[0] = off(no(MOUSE, "x", Some(71)));
        assert_eq!(a[0].ler(), Ok(Leitura { nivel: Some(70), estado: EstadoBateria::SemResposta }));
        m.lock().unwrap().clear();
        assert_eq!(a[0].ler(), Err(ErroHw::Desconectado));
    }
}
