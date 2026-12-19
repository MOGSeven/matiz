//! Bateria dos perifericos. Uma thread procura os medidores; cada medidor vive na propria thread, que dorme entre
//! leituras, para um travado nao segurar os outros. Quem pergunta recebe o que ja se sabe, sem esperar o hardware.
use crate::fonte::Hardware;
use crate::memoria::{Lembranca, Memoria};
use crate::registro::anotar;
use crate::win::trancar;
use matiz_hardware::bateria::{Leitura, Medidor};
use matiz_hardware::{ErroHw, Resultado};
use matiz_nucleo::{Bateria, EstadoBateria, TipoDispositivo};
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

const PILHA: usize = 256 * 1024;
const MAX_PERIFERICOS: usize = 16;
/// Leitura que nao volta neste tempo aparece como sem resposta.
const TRAVADA: Duration = Duration::from_secs(10);
/// Quanto a busca espera os medidores antigos largarem os handles.
const SOLTAR: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
pub struct Ritmo {
    pub normal: Duration,
    pub carregando: Duration,
    /// Idade a partir da qual uma pergunta da interface provoca leitura nova.
    pub velha: Duration,
    /// Novas buscas enquanto faltar alguem; depois da ultima, quem nao voltou sai da lista.
    pub insistir: &'static [Duration],
    /// Buscas depois de iniciar ou acordar, achando algo ou nao: receptores sem fio demoram a responder.
    pub rondas: &'static [Duration],
    /// Depois delas, para pegar quem apareceu sem mudar a lista USB.
    pub ronda_leve: Duration,
    /// Leitura de quem ainda nao respondeu desde que apareceu: assim no comeco, e mais devagar depois.
    pub novato: Duration,
    pub novato_por: Duration,
    pub mudo: Duration,
}

impl Default for Ritmo {
    fn default() -> Self {
        let s = Duration::from_secs;
        const INSISTIR: &[Duration] = &[Duration::from_secs(2), Duration::from_secs(5)];
        const RONDAS: &[Duration] = &[Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(40), Duration::from_secs(90)];
        Self { normal: s(60), carregando: s(30), velha: s(20), insistir: INSISTIR, rondas: RONDAS, ronda_leve: s(600), novato: s(10), novato_por: s(300), mudo: s(30) }
    }
}

struct Item {
    id: String,
    nome: String,
    tipo: TipoDispositivo,
    nivel: Option<u8>,
    estado: EstadoBateria,
    /// Ultima leitura com nivel valido.
    valida_em: Option<SystemTime>,
    /// Ja deu nivel desde que apareceu nesta execucao.
    confirmado: bool,
    /// Quando ganhou um medidor; `None` = so a lembranca de outra execucao.
    apareceu_em: Option<Instant>,
    tentada_em: Option<Instant>,
    lendo_desde: Option<Instant>,
    /// Thread dona do medidor atual; uma antiga percebe a troca e termina.
    dona: Option<u64>,
}

#[derive(Default)]
struct Estado {
    ativo: bool,
    suspenso: bool,
    encerrar: bool,
    itens: Vec<Item>,
    /// Ultimo nivel de cada um, para quem sai e volta e para a proxima execucao.
    memoria: Memoria,
    /// A lembranca so entra na lista na partida; depois, quem saiu fica de fora ate ser achado.
    lembrou: bool,
    ronda_desde: Option<Instant>,
    ronda_em: Option<Instant>,
    ronda: usize,
    pergunta_em: Option<Instant>,
    /// Proxima busca, e se ela deve soltar tambem os medidores que funcionam.
    busca_em: Option<Instant>,
    soltar: bool,
    tentativa: usize,
    proxima_dona: u64,
    /// Threads que ainda seguram um medidor.
    vivas: usize,
}

impl Estado {
    fn ligado(&self) -> bool {
        self.ativo && !self.suspenso && !self.encerrar
    }

    fn recomecar_rondas(&mut self, r: &Ritmo, agora: Instant) {
        (self.ronda, self.ronda_desde) = (0, Some(agora));
        self.agendar_ronda(r, agora);
    }

    fn agendar_ronda(&mut self, r: &Ritmo, agora: Instant) {
        let proxima = r.rondas.get(self.ronda).zip(self.ronda_desde).map(|(d, b)| b + *d);
        self.ronda_em = Some(proxima.unwrap_or(agora + r.ronda_leve));
    }

    fn intervalo(&self, r: &Ritmo) -> Duration {
        if self.itens.iter().any(|i| i.dona.is_some() && i.estado == EstadoBateria::Carregando) {
            r.carregando
        } else {
            r.normal
        }
    }

    fn buscar(&mut self, quando: Instant, soltar: bool) {
        self.busca_em = Some(self.busca_em.map_or(quando, |b| b.min(quando)));
        self.soltar |= soltar;
        self.tentativa = 0;
    }
}

/// Quem ainda nao respondeu e lido mais vezes: mouse sem fio so fala quando acorda.
fn intervalo_de(i: &Item, geral: Duration, r: &Ritmo, agora: Instant) -> Duration {
    let novo = i.apareceu_em.is_some_and(|a| agora.saturating_duration_since(a) < r.novato_por);
    match (i.confirmado, novo) {
        (true, _) => geral,
        (false, true) => r.novato.min(geral),
        (false, false) => r.mudo.min(geral),
    }
}

impl Item {
    /// Sem medidor ainda: aparece como sem resposta, com a idade real da ultima leitura.
    fn da_memoria(l: &Lembranca) -> Self {
        Self {
            id: l.id.clone(),
            nome: l.nome.clone(),
            tipo: l.tipo,
            nivel: l.nivel,
            estado: EstadoBateria::SemResposta,
            valida_em: l.nivel.map(|_| l.quando),
            confirmado: false,
            apareceu_em: None,
            tentada_em: None,
            lendo_desde: None,
            dona: None,
        }
    }
}

/// Instante da proxima leitura (`None` = agora, nunca leu).
fn proxima_leitura(tentada_em: Option<Instant>, pergunta_em: Option<Instant>, intervalo: Duration, velha: Duration) -> Option<Instant> {
    let t = tentada_em?;
    let normal = t + intervalo;
    Some(pergunta_em.filter(|&p| p >= t + velha).map_or(normal, |p| p.min(normal)))
}

fn anotar_leitura(i: &mut Item, r: Resultado<Leitura>, agora: SystemTime) {
    match r {
        Ok(l) => {
            i.estado = l.estado;
            if let Some(n) = l.nivel.filter(|_| l.estado != EstadoBateria::SemResposta) {
                i.nivel = Some(n.min(100));
                i.valida_em = Some(agora);
                i.confirmado = true;
            }
        }
        // Outro programa usando o receptor por um instante: o ultimo estado continua valendo.
        Err(ErroHw::Ocupado) => (),
        Err(_) => i.estado = EstadoBateria::SemResposta,
    }
}

pub struct Baterias {
    ritmo: Ritmo,
    estado: Mutex<Estado>,
    sinal: Condvar,
}

impl Baterias {
    pub fn nova(ritmo: Ritmo, memoria: Memoria) -> Arc<Self> {
        Arc::new(Self { ritmo, estado: Mutex::new(Estado { memoria, ..Default::default() }), sinal: Condvar::new() })
    }

    pub fn iniciar(self: &Arc<Self>, hw: Arc<dyn Hardware>) -> io::Result<()> {
        let eu = self.clone();
        std::thread::Builder::new().name("baterias".into()).stack_size(PILHA).spawn(move || eu.coordenar(&*hw)).map(|_| ())
    }

    fn mudar(&self, f: impl FnOnce(&mut Estado)) {
        f(&mut trancar(&self.estado));
        self.sinal.notify_all();
    }

    /// Segue a preferencia `mostrar_baterias`. Desligada, larga os handles e esvazia a lista.
    pub fn ativar(&self, ativo: bool) {
        self.mudar(|e| {
            if std::mem::replace(&mut e.ativo, ativo) == ativo {
                return;
            }
            e.busca_em = None;
            let ja_lembrou = std::mem::replace(&mut e.lembrou, true);
            if ativo {
                if !ja_lembrou {
                    e.itens = e.memoria.todas().iter().map(Item::da_memoria).collect();
                }
                e.buscar(Instant::now(), true);
                e.recomecar_rondas(&self.ritmo, Instant::now());
            } else {
                e.itens.clear();
            }
        });
    }

    /// A lista USB mudou ou o usuario pediu: solta tudo e procura de novo, mantendo as entradas.
    pub fn redescobrir(&self, atraso: Duration) {
        self.mudar(|e| {
            if e.ativo {
                e.buscar(Instant::now() + atraso, true);
            }
        });
    }

    pub fn suspender(&self) {
        self.mudar(|e| e.suspenso = true);
    }

    pub fn retomar(&self, atraso: Duration) {
        self.mudar(|e| {
            e.suspenso = false;
            e.recomecar_rondas(&self.ritmo, Instant::now());
        });
        self.redescobrir(atraso);
    }

    /// Para as leituras e guarda o que mudou desde a ultima gravacao.
    pub fn encerrar(&self) {
        let mut memoria = None;
        self.mudar(|e| {
            e.encerrar = true;
            memoria = e.memoria.para_gravar(true);
        });
        if let Some(m) = memoria {
            m.gravar();
        }
    }

    /// O que se sabe agora. Se estiver velho, acorda os medidores para a proxima pergunta.
    pub fn lista(&self) -> Vec<Bateria> {
        let agora = Instant::now();
        let mut e = trancar(&self.estado);
        if e.itens.iter().any(|i| i.dona.is_some() && i.lendo_desde.is_none() && i.tentada_em.is_some_and(|t| agora >= t + self.ritmo.velha)) {
            e.pergunta_em = Some(agora);
            self.sinal.notify_all();
        }
        let mut lista: Vec<Bateria> = e
            .itens
            .iter()
            // Receptor com algo que ainda nao se identificou nem informou carga.
            .filter(|i| i.nivel.is_some() || i.tipo != TipoDispositivo::Outro)
            .map(|i| Bateria {
                id: i.id.clone(),
                nome: i.nome.clone(),
                tipo: i.tipo,
                nivel: i.nivel,
                estado: if i.lendo_desde.is_some_and(|l| agora.saturating_duration_since(l) > TRAVADA) { EstadoBateria::SemResposta } else { i.estado },
                // Relogio de parede: a lembranca vem de antes do ultimo boot.
                idade_s: i.valida_em.map(|v| v.elapsed().unwrap_or_default().as_secs().min(u32::MAX.into()) as u32),
            })
            .collect();
        drop(e);
        lista.sort_by(|a, b| (a.tipo as u8, &a.id).cmp(&(b.tipo as u8, &b.id)));
        lista
    }

    fn dormir<'a>(&self, e: MutexGuard<'a, Estado>, ate: Option<Instant>) -> MutexGuard<'a, Estado> {
        match ate {
            Some(a) => self.sinal.wait_timeout(e, a.saturating_duration_since(Instant::now())).unwrap_or_else(PoisonError::into_inner).0,
            None => self.sinal.wait(e).unwrap_or_else(PoisonError::into_inner),
        }
    }

    // ---- busca ----

    fn coordenar(self: Arc<Self>, hw: &dyn Hardware) {
        let mut e = trancar(&self.estado);
        loop {
            if e.encerrar {
                return;
            }
            if let Some(m) = e.memoria.para_gravar(false) {
                drop(e);
                m.gravar();
                e = trancar(&self.estado);
                continue;
            }
            let prazo = e.busca_em.into_iter().chain(e.ronda_em).min().filter(|_| e.ligado());
            let agora = Instant::now();
            if prazo.is_none_or(|p| agora < p) {
                e = self.dormir(e, prazo);
                continue;
            }
            if e.ronda_em.is_some_and(|r| agora >= r) {
                e.ronda = (e.ronda + 1).min(self.ritmo.rondas.len());
                e.agendar_ronda(&self.ritmo, agora);
            }
            let pedida = e.busca_em.take_if(|b| agora >= *b).is_some();
            if pedida && std::mem::take(&mut e.soltar) {
                e.itens.iter_mut().for_each(|i| i.dona = None);
                self.sinal.notify_all();
                // Dois handles no mesmo receptor trocariam respostas; um travado, porem, nao segura a busca.
                e = self.sinal.wait_timeout_while(e, SOLTAR, |e| e.vivas > 0 && !e.encerrar).unwrap_or_else(PoisonError::into_inner).0;
            }
            drop(e);
            let achados = catch_unwind(AssertUnwindSafe(|| hw.baterias())).unwrap_or_else(|_| {
                anotar("baterias: falha interna na busca");
                Vec::new()
            });
            e = trancar(&self.estado);
            if e.ligado() {
                self.integrar(&mut e, achados, pedida);
            } else {
                // Desligado ou dormindo no meio da busca; a volta agenda outra.
                drop(e);
                descartar(achados);
                e = trancar(&self.estado);
            }
        }
    }

    /// `pedida`: partida, mudanca no USB ou perda. As rondas so acrescentam.
    fn integrar(self: &Arc<Self>, e: &mut Estado, achados: Vec<Box<dyn Medidor>>, pedida: bool) {
        for m in achados {
            let Ok((id, nome, tipo)) = catch_unwind(AssertUnwindSafe(|| (m.id().to_string(), m.nome().to_string(), m.tipo()))) else { continue };
            let posicao = e.itens.iter().position(|i| i.id == id);
            if posicao.is_some_and(|p| e.itens[p].dona.is_some()) || (posicao.is_none() && e.itens.len() >= MAX_PERIFERICOS) {
                descartar(vec![m]);
                continue;
            }
            let p = posicao.unwrap_or_else(|| {
                let lembranca = e.memoria.de(&id).cloned().unwrap_or_else(|| Lembranca { id: id.clone(), nome: nome.clone(), tipo, nivel: None, quando: SystemTime::UNIX_EPOCH });
                e.itens.push(Item::da_memoria(&lembranca));
                e.itens.len() - 1
            });
            e.proxima_dona += 1;
            let dona = e.proxima_dona;
            let eu = self.clone();
            let criada = std::thread::Builder::new().name("bateria".into()).stack_size(PILHA).spawn(move || eu.medir(m, dona));
            if let Err(erro) = criada {
                anotar(format!("bateria: {id}: sem recursos ({erro})"));
                continue;
            }
            e.vivas += 1;
            let i = &mut e.itens[p];
            if i.apareceu_em.is_none() {
                anotar(format!("bateria: {} ({nome})", i.id));
                i.apareceu_em = Some(Instant::now());
            }
            if i.valida_em.is_none() {
                (i.nome, i.tipo) = (nome, tipo);
            }
            (i.dona, i.tentada_em, i.lendo_desde) = (Some(dona), None, None);
        }
        let falta = e.itens.is_empty() || e.itens.iter().any(|i| i.dona.is_none());
        match self.ritmo.insistir.get(e.tentativa).filter(|_| falta && pedida) {
            Some(&espera) => {
                // So os que faltam: os que ja respondem nao sao soltos.
                let quando = Instant::now() + espera;
                e.busca_em = Some(e.busca_em.map_or(quando, |b| b.min(quando)));
                e.tentativa += 1;
            }
            // Um pedido novo na fila ou uma ronda da partida ainda pode achar quem falta.
            None if e.busca_em.is_none() && e.ronda >= self.ritmo.rondas.len() => e.itens.retain(|i| i.dona.is_some()),
            None => (),
        }
        for i in e.itens.iter_mut().filter(|i| i.dona.is_none()) {
            (i.estado, i.lendo_desde) = (EstadoBateria::SemResposta, None);
        }
    }

    // ---- leitura ----

    fn medir(&self, mut m: Box<dyn Medidor>, dona: u64) {
        let mut e = trancar(&self.estado);
        loop {
            let geral = e.intervalo(&self.ritmo);
            let (ligado, pergunta) = (e.ligado(), e.pergunta_em);
            let Some(i) = e.itens.iter_mut().find(|i| i.dona == Some(dona)).filter(|_| ligado) else { break };
            let agora = Instant::now();
            let intervalo = intervalo_de(i, geral, &self.ritmo, agora);
            let quando = proxima_leitura(i.tentada_em, pergunta, intervalo, self.ritmo.velha);
            if quando.is_some_and(|q| agora < q) {
                e = self.dormir(e, quando);
                continue;
            }
            i.lendo_desde = Some(agora);
            drop(e);
            let r = catch_unwind(AssertUnwindSafe(|| m.ler())).unwrap_or_else(|_| Err(ErroHw::Falha("falha interna".into())));
            let identidade = catch_unwind(AssertUnwindSafe(|| (m.nome().to_string(), m.tipo()))).ok();
            e = trancar(&self.estado);
            let Some(i) = e.itens.iter_mut().find(|i| i.dona == Some(dona)) else { break };
            let fim = Instant::now();
            i.lendo_desde = None;
            let ja_respondeu = i.tentada_em.replace(fim).is_some();
            if let Some(erro) = r.as_ref().err().filter(|e| **e != ErroHw::Ocupado) {
                anotar(format!("bateria: {}: {erro}", i.id));
            }
            if r == Err(ErroHw::NaoSuportado) {
                // Respondeu, mas nao informa bateria: nao ha o que mostrar.
                e.itens.retain(|i| i.dona != Some(dona));
                break;
            }
            // Quem estava dormindo na busca so diz nome e tipo depois de acordar; ate la, vale o nome ja conhecido.
            let acordado = r.as_ref().is_ok_and(|l| l.estado != EstadoBateria::SemResposta);
            if let Some((nome, tipo)) = identidade.filter(|_| acordado || i.valida_em.is_none()) {
                (i.nome, i.tipo) = (nome, tipo);
            }
            let sumiu = r == Err(ErroHw::Desconectado);
            anotar_leitura(i, r, SystemTime::now());
            if sumiu {
                i.dona = None;
            }
            let lembrar = i.valida_em.filter(|_| i.confirmado).map(|quando| Lembranca { id: i.id.clone(), nome: i.nome.clone(), tipo: i.tipo, nivel: i.nivel, quando });
            if let Some(l) = lembrar {
                e.memoria.lembrar(l);
            }
            if sumiu {
                // Achado pela busca, mas mudo desde a primeira leitura: procurar na hora de novo giraria sem fim.
                let espera = if ja_respondeu { Duration::ZERO } else { self.ritmo.normal };
                e.buscar(Instant::now() + espera, false);
                break;
            }
            // Os outros recalculam o intervalo: ele depende de haver alguem carregando.
            self.sinal.notify_all();
        }
        drop(e);
        descartar(vec![m]);
        // Depois de soltar o handle de verdade: e isto que a busca espera.
        trancar(&self.estado).vivas -= 1;
        self.sinal.notify_all();
    }
}

fn descartar(medidores: Vec<Box<dyn Medidor>>) {
    if catch_unwind(AssertUnwindSafe(|| drop(medidores))).is_err() {
        anotar("baterias: falha interna ao fechar");
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn item(estado: EstadoBateria, dona: Option<u64>) -> Item {
        let l = Lembranca { id: "a".into(), nome: "a".into(), tipo: TipoDispositivo::Mouse, nivel: None, quando: SystemTime::now() };
        Item { estado, dona, ..Item::da_memoria(&l) }
    }

    #[test]
    fn intervalos_de_leitura() {
        let s = Duration::from_secs;
        let r = Ritmo::default();
        assert_eq!((r.normal, r.carregando, r.velha), (s(60), s(30), s(20)));
        let t = Instant::now();
        let quando = |pergunta: Option<u64>| proxima_leitura(Some(t), pergunta.map(|p| t + s(p)), r.normal, r.velha).unwrap() - t;
        assert_eq!(proxima_leitura(None, None, r.normal, r.velha), None, "a primeira e imediata");
        assert_eq!(quando(None), s(60));
        assert_eq!(quando(Some(5)), s(60), "leitura recente serve");
        assert_eq!(quando(Some(25)), s(25), "velha: le na hora da pergunta");
        assert_eq!(quando(Some(90)), s(60));

        let com = |itens| Estado { itens, ..Default::default() }.intervalo(&r);
        assert_eq!(com(vec![item(EstadoBateria::Descarregando, Some(1)), item(EstadoBateria::Completa, Some(2))]), s(60));
        assert_eq!(com(vec![item(EstadoBateria::Descarregando, Some(1)), item(EstadoBateria::Carregando, Some(2))]), s(30));

        // Mudo desde que apareceu: 10 s por 5 min, depois 30 s, ate responder.
        let mut i = item(EstadoBateria::SemResposta, Some(1));
        i.apareceu_em = Some(t);
        let em = |i: &Item, d| intervalo_de(i, s(60), &r, t + s(d));
        assert_eq!((em(&i, 0), em(&i, 299), em(&i, 300), em(&i, 9_000)), (s(10), s(10), s(30), s(30)));
        anotar_leitura(&mut i, Ok(Leitura { nivel: Some(9), estado: EstadoBateria::Descarregando }), SystemTime::now());
        assert_eq!(em(&i, 20), s(60));
    }

    #[test]
    fn rondas_da_partida_e_leve() {
        let (r, t) = (Ritmo::default(), Instant::now());
        let mut e = Estado::default();
        e.recomecar_rondas(&r, t);
        let mut horas = vec![];
        for _ in 0..6 {
            let q = e.ronda_em.unwrap();
            horas.push((q - t).as_secs());
            e.ronda = (e.ronda + 1).min(r.rondas.len());
            e.agendar_ronda(&r, q);
        }
        assert_eq!(horas, [5, 15, 40, 90, 690, 1290]);
    }

    #[test]
    fn ultimo_nivel_valido_permanece() {
        let t = SystemTime::now();
        let mut i = item(EstadoBateria::SemResposta, Some(1));
        anotar_leitura(&mut i, Ok(Leitura { nivel: Some(140), estado: EstadoBateria::Carregando }), t);
        assert_eq!((i.nivel, i.estado, i.valida_em), (Some(100), EstadoBateria::Carregando, Some(t)));
        let depois = t + Duration::from_secs(60);
        anotar_leitura(&mut i, Err(ErroHw::Ocupado), depois);
        assert_eq!(i.estado, EstadoBateria::Carregando);
        for r in [Ok(Leitura { nivel: None, estado: EstadoBateria::SemResposta }), Ok(Leitura { nivel: Some(0), estado: EstadoBateria::SemResposta }), Err(ErroHw::Falha("x".into()))] {
            anotar_leitura(&mut i, r, depois);
            assert_eq!((i.nivel, i.estado, i.valida_em), (Some(100), EstadoBateria::SemResposta, Some(t)));
        }
    }
}
