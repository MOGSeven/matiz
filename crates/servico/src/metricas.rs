//! Coleta sob demanda: sem interface aberta e sem efeito Temperatura, a thread so dorme.
use crate::fonte::{Hardware, Metricas};
use crate::registro::anotar;
use crate::win::trancar;
use matiz_nucleo::ResumoSistema;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

const VALIDADE: Duration = Duration::from_millis(900);
/// Resumo mais velho que isto e de quando a interface estava fechada.
const VELHO: Duration = Duration::from_secs(5);
/// Com que frequencia o efeito Temperatura precisa de leitura.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RitmoTemperatura {
    Normal,
    /// Modo de Jogo leve.
    Lento,
    /// Modo de Jogo maximo: uma leitura para o efeito ter cor, e nada mais.
    Unica,
}

impl RitmoTemperatura {
    fn intervalo(self) -> Option<Duration> {
        match self {
            Self::Normal => Some(Duration::from_secs(2)),
            Self::Lento => Some(Duration::from_secs(10)),
            Self::Unica => None,
        }
    }
}
/// Depois deste tempo sem uso, o coletor e as bibliotecas que ele segura sao liberados.
const OCIOSO: Duration = Duration::from_secs(30);
/// O sensor oscila 1 grau o tempo todo; menos que isto nao vale acordar os dispositivos.
const VARIACAO_MIN: f32 = 1.5;

#[derive(Default)]
struct Estado {
    pedido: bool,
    resumo: Option<(Instant, ResumoSistema)>,
    ritmo: Option<RitmoTemperatura>,
    temperatura: Option<f32>,
    encerrar: bool,
}

#[derive(Default)]
pub struct Coletora {
    estado: Mutex<Estado>,
    sinal: Condvar,
}

impl Coletora {
    pub fn iniciar(self: &Arc<Self>, hw: Arc<dyn Hardware>, ao_mudar: impl Fn(Option<f32>) + Send + 'static) -> io::Result<()> {
        let eu = self.clone();
        std::thread::Builder::new().name("metricas".into()).stack_size(512 * 1024).spawn(move || eu.laco(&*hw, ao_mudar))?;
        Ok(())
    }

    pub fn encerrar(&self) {
        trancar(&self.estado).encerrar = true;
        self.sinal.notify_all();
    }

    /// `None` = nenhum efeito usa a temperatura agora.
    pub fn usar_temperatura(&self, ritmo: Option<RitmoTemperatura>) {
        let mut e = trancar(&self.estado);
        if e.ritmo != ritmo {
            e.ritmo = ritmo;
            self.sinal.notify_all();
        }
    }

    pub fn temperatura(&self) -> Option<f32> {
        trancar(&self.estado).temperatura
    }

    /// Ultimo resumo. So espera (pouco) quando nao ha nenhum recente para mostrar.
    pub fn resumo(&self) -> ResumoSistema {
        let mut e = trancar(&self.estado);
        let idade = |e: &Estado| e.resumo.as_ref().map(|(t, _)| t.elapsed());
        if idade(&e).is_none_or(|i| i > VALIDADE) {
            e.pedido = true;
            self.sinal.notify_all();
        }
        if idade(&e).is_none_or(|i| i > VELHO) {
            e = self.sinal.wait_timeout_while(e, Duration::from_millis(400), |e| e.pedido && !e.encerrar).unwrap_or_else(PoisonError::into_inner).0;
        }
        e.resumo.as_ref().map(|(_, r)| r.clone()).unwrap_or_default()
    }

    fn laco(&self, hw: &dyn Hardware, ao_mudar: impl Fn(Option<f32>)) {
        let mut leitor: Option<Box<dyn Metricas>> = None;
        let mut usado_em = Instant::now();
        // Fim da ultima leitura desde que alguem passou a usar.
        let mut lida_em: Option<Instant> = None;
        loop {
            let (pedido, ritmo) = {
                let e = trancar(&self.estado);
                if e.encerrar {
                    return;
                }
                (e.pedido, e.ritmo)
            };
            let agora = Instant::now();
            if ritmo.is_none() {
                lida_em = None;
            }
            let proxima_temperatura = ritmo.and_then(|r| lida_em.map_or(Some(agora), |l| Some(l + r.intervalo()?)));
            let medir_temperatura = proxima_temperatura.is_some_and(|p| agora >= p);
            if pedido || medir_temperatura {
                usado_em = agora;
                let r = catch_unwind(AssertUnwindSafe(|| {
                    let l = leitor.get_or_insert_with(|| hw.metricas());
                    (medir_temperatura.then(|| l.temperatura_gpu()), pedido.then(|| l.ler()))
                }));
                let (temperatura, resumo) = r.unwrap_or_else(|_| {
                    anotar("métricas: falha interna do coletor");
                    leitor = None;
                    (medir_temperatura.then_some(None), pedido.then(ResumoSistema::default))
                });
                if let Some(t) = temperatura {
                    lida_em = Some(agora);
                    self.publicar_temperatura(t, &ao_mudar);
                }
                if let Some(r) = resumo {
                    let mut e = trancar(&self.estado);
                    e.resumo = Some((Instant::now(), r));
                    e.pedido = false;
                    self.sinal.notify_all();
                }
                continue;
            }
            let ate = proxima_temperatura.or(leitor.is_some().then_some(usado_em + OCIOSO));
            if proxima_temperatura.is_none() && ate.is_some_and(|a| agora >= a) {
                leitor = None;
                continue;
            }
            let e = trancar(&self.estado);
            if e.encerrar || e.pedido || e.ritmo != ritmo {
                continue;
            }
            match ate {
                Some(a) => drop(self.sinal.wait_timeout(e, a.saturating_duration_since(agora)).unwrap_or_else(PoisonError::into_inner)),
                None => drop(self.sinal.wait(e).unwrap_or_else(PoisonError::into_inner)),
            }
        }
    }

    fn publicar_temperatura(&self, t: Option<f32>, ao_mudar: &impl Fn(Option<f32>)) {
        let mudou = {
            let mut e = trancar(&self.estado);
            let mudou = match (e.temperatura, t) {
                (Some(a), Some(b)) => (a - b).abs() >= VARIACAO_MIN,
                (a, b) => a.is_some() != b.is_some(),
            };
            if mudou {
                e.temperatura = t;
            }
            mudou
        };
        if mudou {
            ao_mudar(t);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::fonte::{Fonte, Simulado};
    use matiz_hardware::bateria::Medidor;
    use matiz_hardware::Descoberta;
    use matiz_nucleo::InfoDispositivo;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[derive(Default)]
    struct Contador(Arc<AtomicU32>);

    impl Metricas for Contador {
        fn ler(&mut self) -> ResumoSistema {
            ResumoSistema::default()
        }
        fn temperatura_gpu(&mut self) -> Option<f32> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Some(50.0)
        }
    }

    impl Hardware for Contador {
        fn fontes(&self) -> Vec<Fonte> {
            Vec::new()
        }
        fn descobrir(&self, f: Fonte, e: Vec<InfoDispositivo>) -> Descoberta {
            Simulado.descobrir(f, e)
        }
        fn assinatura_usb(&self) -> u64 {
            0
        }
        fn conflitos(&self) -> Vec<String> {
            Vec::new()
        }
        fn baterias(&self) -> Vec<Box<dyn Medidor>> {
            Vec::new()
        }
        fn metricas(&self) -> Box<dyn Metricas> {
            Box::new(Contador(self.0.clone()))
        }
    }

    #[test]
    fn jogo_maximo_le_a_temperatura_uma_vez_so() {
        assert_eq!(RitmoTemperatura::Lento.intervalo(), Some(Duration::from_secs(10)));
        let hw = Arc::new(Contador::default());
        let c = Arc::new(Coletora::default());
        c.iniciar(hw.clone(), |_| ()).unwrap();
        let leituras = |espera| {
            std::thread::sleep(Duration::from_millis(espera));
            hw.0.load(Ordering::SeqCst)
        };
        assert_eq!(leituras(50), 0, "ninguem usa");
        c.usar_temperatura(Some(RitmoTemperatura::Unica));
        assert_eq!(leituras(2_300), 1, "efeito escolhido durante o jogo ganha uma leitura");
        assert_eq!(c.temperatura(), Some(50.0));
        c.usar_temperatura(Some(RitmoTemperatura::Lento));
        assert_eq!(leituras(200), 1);
        // Fora do jogo, a leitura de mais de 2 s atras ja venceu.
        c.usar_temperatura(Some(RitmoTemperatura::Normal));
        assert_eq!(leituras(200), 2);
        c.encerrar();
    }
}
