//! MCHOSE V9 PRO pelo receptor USB.
//!
//! O headset aceita outros comandos no mesmo canal (som e atualizacao de firmware). Daqui so sai `PEDIDO`.
use super::{guardar, recordar, Leitura, Medidor};
use crate::hid::{InterfaceHid, Transporte};
use crate::Resultado;
use matiz_nucleo::{EstadoBateria, TipoDispositivo};
use std::time::Duration;

const PRAZO: Duration = Duration::from_millis(800);

/// Consulta de bateria. Constante inteira, e nao montada, para que nenhum outro comando possa ser formado.
const PEDIDO: [u8; 64] = {
    let mut p = [0u8; 64];
    p[0] = 0x55;
    p[1] = 0x65;
    p[2] = 0x01;
    p
};

pub struct V9Pro {
    t: Box<dyn Transporte>,
    id: String,
    ultimo: Option<u8>,
}

pub fn interessa(i: &InterfaceHid) -> bool {
    // O descritor do headset declara esta colecao sem campos, e assim o Windows nao informa o id 0x55 do relatorio.
    let id = i.caps.ids_saida.is_empty() || i.caps.ids_saida.contains(&PEDIDO[0]);
    id && (i.vid, i.pid, i.caps.usage_page, i.caps.usage) == (0x291D, 0x385D, 0xFF90, 0x0001) && (i.caps.entrada, i.caps.saida) == (64, 64)
}

/// `None` para mensagens de outro assunto ou com estado que nao conhecemos.
fn interpretar(m: &[u8], ultimo: Option<u8>) -> Option<Leitura> {
    let &[0x55, 0x65, n, estado, ..] = m else { return None };
    let (nivel, estado) = match (estado, n) {
        (_, 101..) => return None,
        (0x02, _) => (Some(n), EstadoBateria::Descarregando),
        (0x03, _) => (Some(n), EstadoBateria::Carregando),
        (0x04, _) | (0x00, 100) => (Some(n), EstadoBateria::Completa),
        // No cabo o nivel pode vir congelado ou zerado.
        (0x00, 0) => (ultimo, EstadoBateria::Carregando),
        (0x00, _) => (Some(n), EstadoBateria::Carregando),
        (0x1A, 0) => (ultimo, EstadoBateria::SemResposta),
        _ => return None,
    };
    Some(Leitura { nivel, estado })
}

impl V9Pro {
    pub fn novo(t: Box<dyn Transporte>, i: &InterfaceHid) -> Self {
        let id = format!("mchose-v9:{}", i.chave());
        Self { t, ultimo: recordar(&id).nivel, id }
    }
}

impl Medidor for V9Pro {
    fn id(&self) -> &str {
        &self.id
    }
    fn nome(&self) -> &str {
        "MCHOSE V9 PRO"
    }
    fn tipo(&self) -> TipoDispositivo {
        TipoDispositivo::Headset
    }

    fn ler(&mut self) -> Resultado<Leitura> {
        self.t.limpar_entrada();
        self.t.escrever(&PEDIDO)?;
        let fim = self.t.agora() + PRAZO;
        loop {
            let falta = fim.saturating_duration_since(self.t.agora());
            if falta.is_zero() {
                return Ok(Leitura { nivel: self.ultimo, estado: EstadoBateria::SemResposta });
            }
            if let Some(l) = self.t.ler(falta)?.and_then(|m| interpretar(&m, self.ultimo)) {
                self.ultimo = l.nivel;
                guardar(&self.id, |m| m.nivel = l.nivel);
                return Ok(l);
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::hid::falso::Falso;
    use crate::hid::Caps;
    use crate::ErroHw;
    use EstadoBateria::*;

    fn interface(serie: &str) -> InterfaceHid {
        let caps = Caps { usage_page: 0xFF90, usage: 1, entrada: 64, saida: 64, ..Default::default() };
        InterfaceHid { vid: 0x291D, pid: 0x385D, serie: serie.into(), caps, ..Default::default() }
    }

    fn criar(serie: &str) -> (V9Pro, Falso) {
        let i = interface(serie);
        let f = Falso::novo(i.caps.clone());
        (V9Pro::novo(Box::new(f.clone()), &i), f)
    }

    fn msg(b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        v.resize(64, 0);
        v
    }

    fn responder(f: &Falso, lista: &[&[u8]]) {
        let lista: Vec<_> = lista.iter().map(|b| msg(b)).collect();
        f.estado().resposta = Some(Box::new(move |_| lista.clone()));
    }

    fn l(nivel: impl Into<Option<u8>>, estado: EstadoBateria) -> Resultado<Leitura> {
        Ok(Leitura { nivel: nivel.into(), estado })
    }

    #[test]
    fn reconhece_so_a_colecao_certa() {
        assert!(interessa(&interface("a")));
        let mudancas: [fn(&mut InterfaceHid); 5] = [|i| i.pid = 1, |i| i.caps.usage_page = 0xFF00, |i| i.caps.usage = 2, |i| i.caps.saida = 65, |i| i.caps.ids_saida = vec![0xAA]];
        for mudar in mudancas {
            let mut i = interface("a");
            mudar(&mut i);
            assert!(!interessa(&i));
        }
        let (v, f) = criar("0123456789AB");
        assert_eq!((v.id(), v.nome(), v.tipo()), ("mchose-v9:0123456789AB", "MCHOSE V9 PRO", TipoDispositivo::Headset));
        assert!(f.tomar().is_empty());
    }

    #[test]
    fn resposta_real_com_mensagens_intercaladas() {
        let (mut v, f) = criar("intercaladas");
        // Uma leitura velha na fila nao vale.
        f.estado().entradas.push_back(msg(&[0x55, 0x65, 0x10, 0x02]));
        responder(&f, &[&[0x55, 0x00, 0x01], &[0x55, 0x11, 0x02], &[0x55, 0x65, 0x37, 0x05], &[0x55, 0x65, 0x3C, 0x02]]);
        assert_eq!(v.ler(), l(60, Descarregando));
        assert_eq!(f.escritas(), [msg(&[0x55, 0x65, 0x01])]);
    }

    #[test]
    fn estados() {
        let (mut v, f) = criar("estados");
        for (b, esperado) in [
            ([0x55, 0x65, 60, 2], l(60, Descarregando)),
            ([0x55, 0x65, 61, 3], l(61, Carregando)),
            ([0x55, 0x65, 62, 0], l(62, Carregando)),
            ([0x55, 0x65, 0, 0], l(62, Carregando)),
            ([0x55, 0x65, 100, 0], l(100, Completa)),
            ([0x55, 0x65, 100, 4], l(100, Completa)),
            ([0x55, 0x65, 0, 0x1A], l(100, SemResposta)),
            ([0x55, 0x65, 101, 2], l(100, SemResposta)),
            ([0x55, 0x65, 40, 5], l(100, SemResposta)),
        ] {
            responder(&f, &[&b]);
            assert_eq!(v.ler(), esperado, "{b:x?}");
        }
    }

    #[test]
    fn desligado_mantem_o_ultimo_nivel_e_respeita_o_prazo() {
        let (mut v, f) = criar("desligado");
        let inicio = f.agora();
        assert_eq!(v.ler(), l(None, SemResposta));
        assert_eq!(f.agora() - inicio, PRAZO);
        responder(&f, &[&[0x55, 0x65, 33, 2]]);
        v.ler().unwrap();
        f.estado().resposta = None;
        assert_eq!(v.ler(), l(33, SemResposta));
        // Uma nova descoberta com o headset desligado nao perde o nivel.
        assert_eq!(criar("desligado").0.ler(), l(33, SemResposta));
        f.estado().falha = Some(ErroHw::Desconectado);
        assert_eq!(v.ler(), Err(ErroHw::Desconectado));
    }

    #[test]
    fn so_a_consulta_de_bateria_sai_para_o_headset() {
        let (mut v, f) = criar("trava");
        for b in 0..=255u8 {
            responder(&f, &[&[0x55, b, b, b], &[0xAA, b], &[b], &[]]);
            v.ler().unwrap();
        }
        let e = f.escritas();
        assert_eq!(e.len(), 256);
        assert!(e.iter().all(|p| *p == msg(&[0x55, 0x65, 0x01])));
    }
}
