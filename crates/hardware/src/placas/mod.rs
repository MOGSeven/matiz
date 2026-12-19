//! Controladores USB/HID: placas-mae MSI, teclados AULA e LampArray.
mod aula;
mod lamparray;
mod msi185;

use crate::hid::{self, DispositivoHid, FalhaHid, InterfaceHid, Transporte};
use crate::{Controlador, Descoberta, ErroHw, Resultado};
use matiz_nucleo::{InfoDispositivo, Quadro};
use std::time::{Duration, Instant};

/// Espera antes da unica repeticao de um quadro, que cobre a perda do primeiro envio.
const ESPERA_REPETICAO: Duration = Duration::from_secs(1);

/// O que um driver acha de uma interface HID.
#[derive(Debug, PartialEq)]
enum Achado<T> {
    Nao,
    /// E do fabricante, mas nao sera controlado; o texto explica por que.
    Aviso(String),
    Sim(T),
}

pub fn descobrir_usb(d: &mut Descoberta) {
    let lista = match hid::enumerar(interessa) {
        Ok(l) => l,
        Err(e) => return d.avisos.push(format!("Dispositivos USB não foram procurados: {e}")),
    };
    registrar(lista, d, |i| DispositivoHid::abrir(i).map(|t| Box::new(t) as Box<dyn Transporte>));
}

fn interessa(i: &InterfaceHid) -> bool {
    msi185::interessa(i) || aula::interessa(i) || lamparray::interessa(i)
}

/// Separado da enumeracao para ser testado com transporte falso. Os drivers especificos vem antes do LampArray:
/// um dispositivo que aceita os dois protocolos nao pode aparecer duas vezes.
fn registrar(lista: Vec<Result<InterfaceHid, FalhaHid>>, d: &mut Descoberta, abrir: impl Fn(&InterfaceHid) -> Resultado<Box<dyn Transporte>>) {
    let mut interfaces = Vec::new();
    for r in lista {
        match r {
            Ok(i) => interfaces.push(i),
            Err(f) => {
                let c = f.caminho.to_ascii_lowercase();
                if c.contains("vid_0db0&pid_0076") || c.contains("vid_372e&pid_103e") {
                    d.avisos.push(format!("Um dispositivo USB compatível não pôde ser consultado: {}", f.erro));
                }
            }
        }
    }
    let mut usados: Vec<(u16, u16, String)> = Vec::new();
    for i in &interfaces {
        let chave = (i.vid, i.pid, i.chave());
        if usados.contains(&chave) {
            continue;
        }
        let achado = match (msi185::identificar(i), aula::identificar(i)) {
            (Achado::Sim(p), _) => criar(i, &abrir, |t| Box::new(msi185::PlacaMsi::nova(t, p, i))),
            (_, Achado::Sim(m)) => criar(i, &abrir, |t| Box::new(aula::Teclado::novo(t, m, i))),
            (Achado::Aviso(a), _) | (_, Achado::Aviso(a)) => Achado::Aviso(a),
            _ => Achado::Nao,
        };
        match achado {
            Achado::Sim(c) => {
                usados.push(chave);
                d.controladores.push(c);
            }
            Achado::Aviso(a) if !d.avisos.contains(&a) => d.avisos.push(a),
            _ => {}
        }
    }
    for i in interfaces.iter().filter(|i| lamparray::interessa(i)) {
        let chave = (i.vid, i.pid, i.chave());
        if usados.contains(&chave) {
            continue;
        }
        // Sem aviso quando nao abre ou responde mal: outro programa pode estar usando, e nada deixa de funcionar.
        if let Some(l) = abrir(i).ok().and_then(|t| lamparray::Lampadas::consultar(t, i)) {
            usados.push(chave);
            d.controladores.push(Box::new(l));
        }
    }
}

fn criar(i: &InterfaceHid, abrir: &impl Fn(&InterfaceHid) -> Resultado<Box<dyn Transporte>>, montar: impl FnOnce(Box<dyn Transporte>) -> Box<dyn Controlador>) -> Achado<Box<dyn Controlador>> {
    match abrir(i) {
        Ok(t) => Achado::Sim(montar(t)),
        Err(e) => Achado::Aviso(format!("{} foi encontrado, mas não pôde ser aberto: {e}", if i.produto.is_empty() { "Um dispositivo USB" } else { &i.produto })),
    }
}

fn conferir_quadro(info: &InfoDispositivo, q: &Quadro) -> Resultado<()> {
    if q.zonas.len() == info.zonas.len() && q.zonas.iter().zip(&info.zonas).all(|(c, z)| c.len() == z.leds.len()) {
        Ok(())
    } else {
        Err(ErroHw::Falha("quadro com tamanho errado".into()))
    }
}

/// Controla a unica repeticao permitida de um quadro igual.
#[derive(Default)]
struct Repeticao(Option<Instant>);

impl Repeticao {
    fn armar(&mut self, agora: Instant) {
        self.0 = Some(agora);
    }

    fn vencida(&self, agora: Instant) -> bool {
        self.0.is_some_and(|t| agora.saturating_duration_since(t) >= ESPERA_REPETICAO)
    }

    fn concluir(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::hid::falso::{Falso, FEATURES_7E27};
    use crate::hid::Caps;

    fn msi(serie: &str) -> InterfaceHid {
        let caps = Caps { usage_page: 1, usage: 0, entrada: 64, saida: 64, feature: 761, ids_saida: vec![1], features: FEATURES_7E27.to_vec() };
        InterfaceHid { vid: 0x0DB0, pid: 0x0076, serie: serie.into(), caminho: "a".into(), caps, ..Default::default() }
    }

    fn teclado() -> InterfaceHid {
        let caps = Caps { usage_page: 0xFF60, usage: 0x61, entrada: 64, saida: 64, ids_saida: vec![9], ..Default::default() };
        InterfaceHid { vid: 0x372E, pid: 0x103E, serie: "T1".into(), produto: "HERO 68 HE".into(), caminho: "b&mi_02&col01".into(), caps, ..Default::default() }
    }

    fn rodar(lista: Vec<Result<InterfaceHid, FalhaHid>>, erro: Option<ErroHw>) -> Descoberta {
        let mut d = Descoberta::default();
        registrar(lista, &mut d, |i| match &erro {
            Some(e) => Err(e.clone()),
            None => Ok(Box::new(Falso::novo(i.caps.clone()))),
        });
        d
    }

    #[test]
    fn registra_placa_e_teclado_uma_vez() {
        let d = rodar(vec![Ok(msi("7E2700000001")), Ok(msi("7E2700000001")), Ok(teclado()), Ok(InterfaceHid::default())], None);
        let ids: Vec<_> = d.controladores.iter().map(|c| c.info().id.clone()).collect();
        assert_eq!(ids, ["msi-placa:7E2700000001", "aula:T1"]);
        assert!(d.avisos.is_empty(), "{:?}", d.avisos);
    }

    #[test]
    fn falhas_viram_aviso_sem_interromper() {
        let falha = |c: &str| Err(FalhaHid { caminho: c.into(), erro: ErroHw::AcessoNegado });
        let d = rodar(vec![falha(r"\\?\hid#vid_0db0&pid_0076#x"), falha(r"\\?\hid#vid_1234&pid_0001#x"), Ok(teclado())], None);
        assert_eq!((d.controladores.len(), d.avisos.len()), (1, 1));
        let d = rodar(vec![Ok(teclado()), Ok(msi("7E2700000001"))], Some(ErroHw::AcessoNegado));
        assert_eq!((d.controladores.len(), d.avisos.len()), (0, 2));
        assert!(d.avisos[0].contains("HERO 68 HE"));
    }

    #[test]
    fn placa_desconhecida_ou_de_protocolo_novo_so_gera_aviso() {
        let mut novo = msi("7E2700000001");
        novo.caps.features.push((0x51, 761));
        for i in ["7FFF23013001", "", "zzzz", "+7E2"].map(msi).into_iter().chain([novo]) {
            let d = rodar(vec![Ok(i.clone())], None);
            assert_eq!((d.controladores.len(), d.avisos.len()), (0, 1), "{i:?}");
        }
    }
}
