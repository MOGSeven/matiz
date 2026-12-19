//! Bateria dos perifericos sem fio. So leitura: nenhuma funcao daqui muda ajuste algum.
mod bluetooth;
mod logitech;
mod mchose;

use crate::hid::{self, DispositivoHid, InterfaceHid, Transporte};
use crate::Resultado;
use matiz_nucleo::{Bateria, EstadoBateria, TipoDispositivo};
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Leitura {
    pub nivel: Option<u8>,
    pub estado: EstadoBateria,
}

/// Um periferico com bateria. O servico chama `ler` de tempos em tempos, sempre na mesma thread.
pub trait Medidor: Send {
    fn id(&self) -> &str;
    fn nome(&self) -> &str;
    fn tipo(&self) -> TipoDispositivo;
    /// Bloqueia por no maximo 1,5 s. `Ok` com `SemResposta` quando o periferico dorme ou esta desligado; `Desconectado` quando o receptor sumiu.
    fn ler(&mut self) -> Resultado<Leitura>;
}

/// Procura perifericos com bateria: Logitech (HID++), MCHOSE V9 PRO e Bluetooth pelo Windows.
/// Leva ate cerca de 1 s por receptor Logitech, e pode ser repetida com os medidores anteriores ainda em uso.
/// Um periferico que dorme, ou um receptor que nao abriu, aparece sem nome nem nivel; `ler` volta a tentar e, se o
/// receptor continuar sem abrir, devolve o erro.
pub fn descobrir() -> Vec<Box<dyn Medidor>> {
    let lista: Vec<InterfaceHid> = hid::enumerar(|i| logitech::interessa(i) || mchose::interessa(i)).unwrap_or_default().into_iter().flatten().collect();
    let abrir: logitech::Abrir = Arc::new(|i| DispositivoHid::abrir(i).map(|t| Box::new(t) as Box<dyn Transporte>));
    let mut v: Vec<Box<dyn Medidor>> = logitech::descobrir(&lista, &abrir).into_iter().map(|p| Box::new(p) as Box<dyn Medidor>).collect();
    for i in lista.iter().filter(|i| mchose::interessa(i)) {
        if let Ok(t) = abrir(i) {
            v.push(Box::new(mchose::V9Pro::novo(t, i)));
        }
    }
    v.extend(bluetooth::descobrir());
    v
}

/// Muda quando um periferico USB ou Bluetooth com bateria conecta ou sai; nesse caso vale chamar `descobrir` de novo.
/// Nao envia nada a nenhum dispositivo.
pub fn assinatura() -> u64 {
    let mut h = DefaultHasher::new();
    (hid::assinatura(), bluetooth::conectados()).hash(&mut h);
    h.finish()
}

/// O que se sabe de um periferico que agora nao responde. Sobrevive a uma nova descoberta, nao ao fim do processo.
#[derive(Clone, Default)]
struct Lembranca {
    identidade: Option<(String, TipoDispositivo)>,
    nivel: Option<u8>,
}

static MEMORIA: Mutex<BTreeMap<String, Lembranca>> = Mutex::new(BTreeMap::new());

fn recordar(id: &str) -> Lembranca {
    MEMORIA.lock().unwrap_or_else(PoisonError::into_inner).get(id).cloned().unwrap_or_default()
}

fn guardar(id: &str, mudar: impl FnOnce(&mut Lembranca)) {
    mudar(MEMORIA.lock().unwrap_or_else(PoisonError::into_inner).entry(id.into()).or_default());
}

struct Simulado {
    b: Bateria,
}

impl Medidor for Simulado {
    fn id(&self) -> &str {
        &self.b.id
    }
    fn nome(&self) -> &str {
        &self.b.nome
    }
    fn tipo(&self) -> TipoDispositivo {
        self.b.tipo
    }
    fn ler(&mut self) -> Resultado<Leitura> {
        Ok(Leitura { nivel: self.b.nivel, estado: self.b.estado })
    }
}

/// Os dois perifericos do PC de referencia, sem hardware.
pub fn simulados() -> Vec<Box<dyn Medidor>> {
    [("simulado:mouse", "PRO X 2", TipoDispositivo::Mouse, 89, EstadoBateria::Descarregando), ("simulado:headset", "MCHOSE V9 PRO", TipoDispositivo::Headset, 60, EstadoBateria::Carregando)]
        .into_iter()
        .map(|(id, nome, tipo, nivel, estado)| Box::new(Simulado { b: Bateria { id: id.into(), nome: nome.into(), tipo, nivel: Some(nivel), estado, idade_s: Some(0) } }) as Box<dyn Medidor>)
        .collect()
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::time::Instant;

    /// So consultas de leitura, nos perifericos ligados a este PC:
    /// `cargo test -p matiz-hardware bateria::testes::leitura_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn leitura_real() {
        let t = Instant::now();
        println!("assinatura {:x} em {:?}", assinatura(), t.elapsed());
        let t = Instant::now();
        let mut v = descobrir();
        println!("descobrir: {} em {:?}", v.len(), t.elapsed());
        for m in &mut v {
            for _ in 0..3 {
                let t = Instant::now();
                let r = m.ler();
                println!("{} | {} | {:?} | {r:?} | {:?}", m.id(), m.nome(), m.tipo(), t.elapsed());
                assert!(t.elapsed().as_millis() < 1500);
            }
        }
    }
}
