//! Pergunta demorada (inventario, portas seriais) feita em thread propria: quem pergunta espera pouco, o resultado vale
//! por um tempo e uma busca travada nao prende mais ninguem.
use crate::registro::anotar;
use crate::win::trancar;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub const VALIDADE: Duration = Duration::from_secs(30);
const DEMOROU: &str = "A busca está demorando. Tente de novo em instantes.";

struct Estado<T> {
    valor: Option<(Instant, T)>,
    em_curso: bool,
    /// Sobe a cada `invalidar`: uma busca iniciada antes disso nao conta como resultado novo.
    geracao: u64,
}

pub struct Consulta<T> {
    estado: Mutex<Estado<T>>,
    sinal: Condvar,
}

impl<T> Default for Consulta<T> {
    fn default() -> Self {
        Self { estado: Mutex::new(Estado { valor: None, em_curso: false, geracao: 0 }), sinal: Condvar::new() }
    }
}

impl<T: Clone + Send + 'static> Consulta<T> {
    /// Algo mudou no PC ou na configuracao: a proxima pergunta procura de novo.
    pub fn invalidar(&self) {
        let mut e = trancar(&self.estado);
        (e.valor, e.geracao) = (None, e.geracao.wrapping_add(1));
    }

    pub fn obter(self: &Arc<Self>, rotulo: &'static str, prazo: Duration, buscar: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
        let mut e = trancar(&self.estado);
        if let Some((_, v)) = e.valor.as_ref().filter(|(em, _)| em.elapsed() < VALIDADE) {
            return Ok(v.clone());
        }
        if !e.em_curso {
            let (eu, geracao) = (self.clone(), e.geracao);
            let criada = std::thread::Builder::new().name(rotulo.into()).spawn(move || {
                let r = catch_unwind(AssertUnwindSafe(buscar));
                if r.is_err() {
                    anotar(format!("{rotulo}: falha interna"));
                }
                let mut e = trancar(&eu.estado);
                e.em_curso = false;
                if e.geracao == geracao {
                    e.valor = r.ok().map(|v| (Instant::now(), v));
                }
                drop(e);
                eu.sinal.notify_all();
            });
            if criada.is_err() {
                return Err("Sem recursos para procurar agora.".into());
            }
            e.em_curso = true;
        }
        let e = self.sinal.wait_timeout_while(e, prazo, |e| e.em_curso).unwrap_or_else(PoisonError::into_inner).0;
        match &e.valor {
            Some((_, v)) => Ok(v.clone()),
            None if e.em_curso => Err(DEMOROU.into()),
            None => Err("Não foi possível terminar a busca. Tente de novo.".into()),
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn guarda_o_resultado_e_nao_espera_quem_trava() {
        let (c, n) = (Arc::new(Consulta::default()), Arc::new(AtomicU32::new(0)));
        let pedir = |demora: u64, prazo: u64| {
            let n = n.clone();
            c.obter("teste", Duration::from_millis(prazo), move || {
                std::thread::sleep(Duration::from_millis(demora));
                n.fetch_add(1, Ordering::SeqCst)
            })
        };
        assert_eq!((pedir(0, 1_000), pedir(0, 1_000)), (Ok(0), Ok(0)), "a segunda vem da memoria");
        c.invalidar();
        let t = Instant::now();
        assert!(pedir(300, 30).is_err() && pedir(0, 30).is_err(), "a mesma busca ainda esta em curso");
        assert!(t.elapsed() < Duration::from_millis(200));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!((pedir(0, 0), n.load(Ordering::SeqCst)), (Ok(1), 2), "o resultado atrasado serve para a proxima");
    }

    #[test]
    fn panico_e_mudanca_no_meio_nao_viram_resultado() {
        let c: Arc<Consulta<u8>> = Arc::default();
        assert!(c.obter("teste", Duration::from_secs(1), || panic!("de proposito")).is_err());
        assert_eq!(c.obter("teste", Duration::from_secs(1), || 7), Ok(7));
        c.invalidar();
        let outra = c.clone();
        let r = c.obter("teste", Duration::from_secs(1), move || {
            outra.invalidar();
            1
        });
        assert!(r.is_err(), "resultado de antes da mudanca");
        assert_eq!(c.obter("teste", Duration::from_secs(1), || 2), Ok(2));
    }
}
