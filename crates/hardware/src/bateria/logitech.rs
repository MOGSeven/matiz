//! Perifericos Logitech com HID++ 2.0, pelo receptor ou pelo cabo.
//!
//! Pelo mesmo canal passam ajustes gravados no periferico. Por isso todo pacote sai de `Canal::pedir`, que so aceita
//! as leituras de `PERMITIDAS`. O G HUB e outros programas usam o canal ao mesmo tempo; o que nao repete o
//! numero do nosso pedido nao e resposta nossa.
use super::{guardar, recordar, Leitura, Medidor};
use crate::hid::{InterfaceHid, Transporte};
use crate::{ErroHw, Resultado};
use matiz_nucleo::{EstadoBateria, TipoDispositivo};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::time::{Duration, Instant};

/// Numeros que identificam os nossos pedidos (4 bits; zero e reservado para avisos espontaneos). Giram a cada pedido:
/// a resposta diz so "achar recurso", sem dizer qual, e uma atrasada passaria pela do pedido seguinte.
const QUEM: RangeInclusive<u8> = 0x0A..=0x0D;
const CURTO: u8 = 0x10;
const LONGO: u8 = 0x11;
const TAM_LONGO: usize = 20;
const CABO: u8 = 0xFF;
const ERRO_ANTIGO: u8 = 0x8F;
const ERRO: u8 = 0xFF;

const RAIZ: u16 = 0x0000;
const NOME: u16 = 0x0005;
const BATERIA: u16 = 0x1000;
const BATERIA_UNIFICADA: u16 = 0x1004;

/// Recurso e funcao. Todas so leem: achar recurso; tamanho do nome, nome e tipo; estado da bateria.
const PERMITIDAS: [(u16, u8); 6] = [(RAIZ, 0), (NOME, 0), (NOME, 1), (NOME, 2), (BATERIA, 0), (BATERIA_UNIFICADA, 1)];

/// De quanto em quanto tempo a colecao curta e olhada enquanto se espera pela longa.
const PASSO: Duration = Duration::from_millis(15);
const ESPERA: Duration = Duration::from_millis(600);
const ESPERA_POSICAO_VAZIA: Duration = Duration::from_millis(150);
const PRAZO_LEITURA: Duration = Duration::from_millis(1200);

/// Motivo para uma consulta parar.
#[derive(Debug, PartialEq)]
enum Parada {
    Silencio,
    /// O receptor conhece o periferico, mas nao consegue falar com ele agora.
    ForaDeAlcance,
    /// Nao ha periferico nesta posicao do receptor.
    Vazio,
    /// Recusou o pedido como um periferico HID++ 1.0. Logo depois de ligar, isso nem sempre e verdade.
    Antigo,
    /// Ele mesmo respondeu que nao tem nenhum dos recursos de bateria.
    SemBateria,
    Erro(ErroHw),
}

impl From<ErroHw> for Parada {
    fn from(e: ErroHw) -> Self {
        Self::Erro(e)
    }
}

/// Prazo de cada pedido e do conjunto deles.
#[derive(Clone, Copy)]
struct Prazo {
    cada: Duration,
    fim: Instant,
}

type Conversa = Arc<Mutex<u8>>;

/// Uma por periferico, comum a todos os handles deste processo: uma nova busca pode acontecer enquanto outra thread le
/// o mesmo mouse. Guarda o numero do ultimo pedido.
fn conversa(id: &str) -> Conversa {
    static TODAS: Mutex<BTreeMap<String, Conversa>> = Mutex::new(BTreeMap::new());
    TODAS.lock().unwrap_or_else(PoisonError::into_inner).entry(id.into()).or_insert_with(|| Arc::new(Mutex::new(*QUEM.end()))).clone()
}

pub type Abrir = Arc<dyn Fn(&InterfaceHid) -> Resultado<Box<dyn Transporte>> + Send + Sync>;

/// Abre a interface no primeiro uso e de novo depois de qualquer erro.
struct Religavel {
    i: InterfaceHid,
    abrir: Abrir,
    aberto: Option<Box<dyn Transporte>>,
}

impl Religavel {
    fn novo(i: &InterfaceHid, abrir: &Abrir) -> Self {
        Self { i: i.clone(), abrir: abrir.clone(), aberto: None }
    }

    fn usar<R>(&mut self, f: impl FnOnce(&mut dyn Transporte) -> Resultado<R>) -> Resultado<R> {
        let mut t = match self.aberto.take() {
            Some(t) => t,
            None => (self.abrir)(&self.i)?,
        };
        let r = f(t.as_mut());
        if r.is_ok() {
            self.aberto = Some(t);
        }
        r
    }

    fn escrever(&mut self, dados: &[u8]) -> Resultado<()> {
        self.usar(|t| t.escrever(dados))
    }

    fn ler(&mut self, prazo: Duration) -> Resultado<Option<Vec<u8>>> {
        self.usar(|t| t.ler(prazo))
    }

    fn agora(&self) -> Instant {
        self.aberto.as_ref().map_or_else(Instant::now, |t| t.agora())
    }

    fn pausar(&mut self, tempo: Duration) {
        match &mut self.aberto {
            Some(t) => t.pausar(tempo),
            None => std::thread::sleep(tempo),
        }
    }
}

fn montar(quem: u8, dispositivo: u8, indice: u8, recurso: u16, funcao: u8, p: [u8; 2]) -> Resultado<[u8; TAM_LONGO]> {
    if !PERMITIDAS.contains(&(recurso, funcao)) || (recurso == RAIZ) != (indice == 0) {
        return Err(ErroHw::Recusado(format!("a função {funcao} do recurso {recurso:#06x} não é uma leitura conhecida")));
    }
    let mut v = [0u8; TAM_LONGO];
    v[..6].copy_from_slice(&[LONGO, dispositivo, indice, funcao << 4 | quem, p[0], p[1]]);
    Ok(v)
}

/// Resposta ao pedido, erro que ele causou, ou `None` se a mensagem for de outro assunto.
fn casar(pedido: &[u8; TAM_LONGO], m: &[u8]) -> Option<Result<[u8; 16], Parada>> {
    if m.len() < 6 || m[1] != pedido[1] {
        return None;
    }
    if m[0] == LONGO && m[2..4] == pedido[2..4] {
        return m.get(4..TAM_LONGO)?.try_into().ok().map(Ok);
    }
    if !matches!(m[0], CURTO | LONGO) || m[3..5] != pedido[2..4] {
        return None;
    }
    match (m[2], m[5]) {
        (ERRO_ANTIGO, 0x01) => Some(Err(Parada::Antigo)),
        (ERRO_ANTIGO, 0x08) => Some(Err(Parada::Vazio)),
        (ERRO_ANTIGO | ERRO, _) => Some(Err(Parada::ForaDeAlcance)),
        _ => None,
    }
}

/// `None` quando os dados nao fazem sentido para o recurso.
fn interpretar(recurso: u16, d: &[u8]) -> Option<Leitura> {
    let &[carga, faixa, estado, ..] = d else { return None };
    if carga > 100 {
        return None;
    }
    let medida = Some(carga).filter(|n| *n > 0);
    let (nivel, completa, carregando) = match recurso {
        BATERIA_UNIFICADA if estado <= 4 => {
            // Quem nao mede porcentagem informa so a faixa: critica, baixa, boa ou cheia.
            let aproximada = match faixa {
                1 => 5,
                2 => 20,
                4 => 50,
                8 => 90,
                _ => return None,
            };
            (medida.or(Some(aproximada)), estado == 3, matches!(estado, 1 | 2))
        }
        // No cabo, muitos deixam de medir e respondem zero.
        BATERIA if estado <= 7 => (if estado == 3 { Some(100) } else { medida }, estado == 3, matches!(estado, 1 | 2 | 4)),
        _ => return None,
    };
    let estado = match (completa, carregando) {
        (true, _) => EstadoBateria::Completa,
        (_, true) => EstadoBateria::Carregando,
        _ => EstadoBateria::Descarregando,
    };
    Some(Leitura { nivel, estado })
}

/// Conversa com um periferico: uma posicao do receptor, ou ele mesmo pelo cabo.
struct Canal {
    longa: Religavel,
    /// Por aqui o receptor manda os erros. Sem ela, um erro so parece silencio.
    curta: Option<Religavel>,
    conversa: Conversa,
    dispositivo: u8,
    /// Onde a bateria estava na ultima leitura. Serve so para reconhecer avisos espontaneos; os pedidos sempre
    /// perguntam de novo, porque outro periferico pode ter sido pareado nesta posicao.
    bateria: Option<(u16, u8)>,
    aviso: Option<Leitura>,
}

impl Canal {
    fn anotar(&mut self, m: &[u8]) {
        let Some((recurso, indice)) = self.bateria else { return };
        if m.len() >= 7 && m[..4] == [LONGO, self.dispositivo, indice, 0] {
            self.aviso = interpretar(recurso, &m[4..]).or(self.aviso);
        }
    }

    /// Tira da fila o que chegou antes do pedido, inclusive respostas a outro handle nosso.
    fn esvaziar(&mut self) -> Resultado<()> {
        for _ in 0..64 {
            let Some(m) = self.longa.ler(Duration::ZERO)? else { break };
            self.anotar(&m);
        }
        if let Some(c) = &mut self.curta {
            for _ in 0..64 {
                if !matches!(c.ler(Duration::ZERO), Ok(Some(_))) {
                    break;
                }
            }
        }
        Ok(())
    }

    /// Unica saida de pacotes.
    fn pedir(&mut self, indice: u8, recurso: u16, funcao: u8, p: [u8; 2], prazo: Prazo) -> Result<[u8; 16], Parada> {
        let conversa = self.conversa.clone();
        let mut quem = loop {
            match conversa.try_lock() {
                Ok(q) => break q,
                Err(TryLockError::Poisoned(q)) => break q.into_inner(),
                Err(TryLockError::WouldBlock) if self.longa.agora() >= prazo.fim => return Err(Parada::Silencio),
                Err(TryLockError::WouldBlock) => self.longa.pausar(PASSO),
            }
        };
        *quem = if *quem < *QUEM.end() { *quem + 1 } else { *QUEM.start() };
        let pedido = montar(*quem, self.dispositivo, indice, recurso, funcao, p)?;
        self.esvaziar()?;
        let fim = prazo.fim.min(self.longa.agora() + prazo.cada);
        if self.longa.agora() >= fim {
            return Err(Parada::Silencio);
        }
        self.longa.escrever(&pedido)?;
        loop {
            let falta = fim.saturating_duration_since(self.longa.agora());
            let mut m = self.longa.ler(falta.min(PASSO))?;
            if let (None, Some(c)) = (&m, &mut self.curta) {
                m = c.ler(Duration::ZERO).unwrap_or_default();
            }
            if let Some(m) = m {
                if let Some(r) = casar(&pedido, &m) {
                    return r;
                }
                self.anotar(&m);
            }
            if falta.is_zero() {
                return Err(Parada::Silencio);
            }
        }
    }

    /// Posicao do recurso na tabela do periferico, ou `None` se ele nao o tiver.
    fn indice(&mut self, recurso: u16, prazo: Prazo) -> Result<Option<u8>, Parada> {
        let r = self.pedir(0, RAIZ, 0, recurso.to_be_bytes(), prazo)?;
        Ok(Some(r[0]).filter(|i| *i != 0))
    }

    fn ler(&mut self, prazo: Prazo) -> Result<Leitura, Parada> {
        for (recurso, funcao) in [(BATERIA_UNIFICADA, 1), (BATERIA, 0)] {
            if let Some(i) = self.indice(recurso, prazo)? {
                self.bateria = Some((recurso, i));
                let d = self.pedir(i, recurso, funcao, [0; 2], prazo)?;
                return interpretar(recurso, &d).ok_or(Parada::ForaDeAlcance);
            }
        }
        self.bateria = None;
        Err(Parada::SemBateria)
    }

    fn identidade(&mut self, prazo: Prazo) -> Result<(String, TipoDispositivo), Parada> {
        let i = self.indice(NOME, prazo)?.ok_or(Parada::SemBateria)?;
        let total = usize::from(self.pedir(i, NOME, 0, [0; 2], prazo)?[0]).min(64);
        let mut nome = Vec::new();
        while nome.len() < total {
            nome.extend(self.pedir(i, NOME, 1, [nome.len() as u8, 0], prazo)?);
        }
        nome.truncate(total);
        let tipo = match self.pedir(i, NOME, 2, [0; 2], prazo)?[0] {
            0 | 2 => TipoDispositivo::Teclado,
            3 | 5 => TipoDispositivo::Mouse,
            8 => TipoDispositivo::Headset,
            _ => TipoDispositivo::Outro,
        };
        Ok((limpar(&String::from_utf8_lossy(&nome), tipo), tipo))
    }
}

/// "G502 LIGHTSPEED Wireless Gaming Mouse" vira "G502 LIGHTSPEED": o tipo ja aparece no desenho.
fn limpar(nome: &str, tipo: TipoDispositivo) -> String {
    let sobra = ["logitech", "wireless", "gaming", "mouse", "keyboard", "headset"];
    let palavras: Vec<&str> = nome.split(|c: char| c.is_whitespace() || c.is_control()).filter(|p| !p.is_empty()).collect();
    let curtas: Vec<&str> = palavras.iter().copied().filter(|p| !sobra.contains(&p.to_ascii_lowercase().as_str())).collect();
    match (curtas.is_empty(), palavras.is_empty()) {
        (false, _) => curtas.join(" "),
        (_, false) => palavras.join(" "),
        _ => generico(tipo),
    }
}

fn generico(tipo: TipoDispositivo) -> String {
    match tipo {
        TipoDispositivo::Outro => "Dispositivo Logitech".into(),
        t => format!("{} Logitech", t.nome()),
    }
}

pub struct Periferico {
    id: String,
    nome: String,
    tipo: TipoDispositivo,
    identificado: bool,
    /// Mais de um quando o periferico do receptor tambem esta no cabo; o cabo vem primeiro.
    canais: Vec<Canal>,
    ultimo: Option<u8>,
    /// Respondeu na descoberta.
    acordado: bool,
}

impl Periferico {
    fn novo(id: String, canal: Canal) -> Self {
        let m = recordar(&id);
        let (nome, tipo) = m.identidade.clone().unwrap_or((generico(TipoDispositivo::Outro), TipoDispositivo::Outro));
        Self { id, nome, tipo, identificado: m.identidade.is_some(), canais: vec![canal], ultimo: m.nivel, acordado: false }
    }

    fn identificar(&mut self, canal: usize, prazo: Prazo) {
        if let Ok((nome, tipo)) = self.canais[canal].identidade(prazo) {
            guardar(&self.id, |m| m.identidade = Some((nome.clone(), tipo)));
            (self.nome, self.tipo, self.identificado) = (nome, tipo, true);
        }
    }

    fn lido(&mut self, l: Leitura) -> Leitura {
        self.ultimo = l.nivel.or(self.ultimo);
        guardar(&self.id, |m| m.nivel = self.ultimo);
        Leitura { nivel: self.ultimo, ..l }
    }
}

impl Medidor for Periferico {
    fn id(&self) -> &str {
        &self.id
    }
    /// Generico ate o periferico responder pela primeira vez.
    fn nome(&self) -> &str {
        &self.nome
    }
    fn tipo(&self) -> TipoDispositivo {
        self.tipo
    }

    /// Faz uma tentativa so: insistir manteria o periferico acordado.
    fn ler(&mut self) -> Resultado<Leitura> {
        let prazo = Prazo { cada: ESPERA / self.canais.len().max(1) as u32, fim: self.canais[0].longa.agora() + PRAZO_LEITURA };
        let (mut erro, mut calado) = (ErroHw::NaoSuportado, false);
        for n in 0..self.canais.len() {
            let c = &mut self.canais[n];
            c.aviso = None;
            let r = c.ler(prazo);
            match (r, c.aviso) {
                (Ok(l), _) => {
                    if !self.identificado {
                        self.identificar(n, prazo);
                    }
                    return Ok(self.lido(l));
                }
                (Err(Parada::Erro(e)), _) => erro = e,
                (Err(Parada::SemBateria), _) => {}
                // Nao respondeu agora, mas avisou a bateria depois da ultima leitura.
                (Err(_), Some(l)) => return Ok(self.lido(l)),
                (Err(_), None) => calado = true,
            }
        }
        if calado {
            Ok(Leitura { nivel: self.ultimo, estado: EstadoBateria::SemResposta })
        } else {
            Err(erro)
        }
    }
}

fn logitech_usb(i: &InterfaceHid) -> bool {
    // Pelo Bluetooth o caminho nao tem este trecho; la o proprio Windows informa a bateria.
    i.vid == 0x046D && i.caminho.to_ascii_lowercase().contains("vid_046d")
}

fn longa(i: &InterfaceHid) -> bool {
    logitech_usb(i) && matches!((i.caps.usage_page, i.caps.usage), (0xFF00, 0x0002) | (0xFF43, 0x0202)) && (i.caps.entrada, i.caps.saida) == (TAM_LONGO, TAM_LONGO) && i.caps.ids_saida.contains(&LONGO)
}

fn curta(i: &InterfaceHid) -> bool {
    logitech_usb(i) && (i.caps.usage_page, i.caps.usage, i.caps.entrada) == (0xFF00, 0x0001, 7)
}

pub fn interessa(i: &InterfaceHid) -> bool {
    longa(i) || curta(i)
}

/// Trecho do caminho comum a todas as colecoes da mesma interface USB.
fn interface_fisica(i: &InterfaceHid) -> Option<String> {
    let c = i.caminho.to_ascii_lowercase();
    c.split('#').nth(2)?.rsplit_once('&').map(|(s, _)| s.to_string())
}

/// Posicoes a consultar. Todo receptor Logitech tem PID 0xC5xx; o resto e o proprio periferico, no cabo.
fn posicoes(pid: u16) -> RangeInclusive<u8> {
    match pid {
        // Unifying e Bolt.
        0xC52B | 0xC532 | 0xC548 => 1..=6,
        0xC500..=0xC5FF => 1..=2,
        _ => CABO..=CABO,
    }
}

/// Pode ser chamada com os perifericos de uma busca anterior ainda em uso. A primeira posicao de um receptor aparece
/// mesmo muda ou com erro, que `ler` volta a tentar: logo depois de o PC ligar, o receptor ja existe, mas ainda nao
/// achou o mouse. As outras so aparecem quando ha sinal de um periferico nelas, entao dependem de uma nova busca.
pub fn descobrir(lista: &[InterfaceHid], abrir: &Abrir) -> Vec<Periferico> {
    let mut achados: Vec<Periferico> = Vec::new();
    for i in lista.iter().filter(|i| longa(i)) {
        let par = lista.iter().find(|c| curta(c) && interface_fisica(c).is_some() && interface_fisica(c) == interface_fisica(i));
        for d in posicoes(i.pid) {
            let id = format!("logitech:{}:{d}", i.chave());
            if achados.iter().any(|p| p.id == id) {
                continue;
            }
            let canal = Canal { longa: Religavel::novo(i, abrir), curta: par.map(|c| Religavel::novo(c, abrir)), conversa: conversa(&id), dispositivo: d, bateria: None, aviso: None };
            let mut p = Periferico::novo(id, canal);
            let agora = p.canais[0].longa.agora();
            let prazo = Prazo { cada: if d > 1 && d != CABO { ESPERA_POSICAO_VAZIA } else { ESPERA }, fim: agora + PRAZO_LEITURA };
            match p.canais[0].ler(prazo) {
                Ok(l) => {
                    p.acordado = true;
                    p.identificar(0, Prazo { cada: ESPERA, fim: agora + 2 * PRAZO_LEITURA });
                    p.lido(l);
                }
                Err(Parada::SemBateria) => continue,
                Err(_) if d == 1 => {}
                // Ja respondeu antes: esta so dormindo.
                Err(Parada::Silencio) if d != CABO && p.identificado => {}
                Err(Parada::ForaDeAlcance) if d != CABO => {}
                Err(_) => continue,
            }
            achados.push(p);
        }
    }
    juntar_cabo(achados)
}

/// No cabo, o periferico vira outro dispositivo USB e some do receptor. Para quem usa, continua sendo o mesmo.
fn juntar_cabo(achados: Vec<Periferico>) -> Vec<Periferico> {
    let (cabo, mut lista): (Vec<_>, Vec<_>) = achados.into_iter().partition(|p| p.canais[0].dispositivo == CABO);
    for mut c in cabo {
        match lista.iter_mut().find(|p| p.canais.len() == 1 && !p.acordado && p.identificado && c.identificado && p.nome == c.nome && p.canais[0].dispositivo != CABO) {
            Some(p) => {
                p.canais.insert(0, c.canais.remove(0));
                p.ultimo = c.ultimo.or(p.ultimo);
            }
            None => lista.push(c),
        }
    }
    lista
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::hid::falso::Falso;
    use crate::hid::Caps;
    use std::collections::HashMap;
    use EstadoBateria::*;

    const RECEPTOR: u16 = 0xC54D;

    fn interface(pid: u16, serie: &str, usage: u16) -> InterfaceHid {
        let tam = if usage == 1 { 7 } else { TAM_LONGO };
        let caps = Caps { usage_page: 0xFF00, usage, entrada: tam, saida: tam, ids_saida: vec![if usage == 1 { CURTO } else { LONGO }], ..Default::default() };
        InterfaceHid { caminho: format!(r"\\?\hid#vid_046d&pid_{pid:04x}&mi_02&col0{usage}#a&1234abcd&0&000{usage}#{{g}}"), vid: 0x046D, pid, serie: serie.into(), caps, ..Default::default() }
    }

    fn msg(b: &[u8]) -> Vec<u8> {
        let mut v = b.to_vec();
        v.resize(if b[0] == CURTO { 7 } else { TAM_LONGO }, 0);
        v
    }

    /// Perifericos por posicao. Quem nao esta no mapa fica em silencio.
    #[derive(Clone)]
    enum Papel {
        /// Nome, tipo, recursos (posicao, recurso) e dados da bateria.
        Vivo(&'static str, u8, Vec<(u8, u16)>, [u8; 4]),
        Erro(u8),
    }
    type Mapa = Arc<Mutex<HashMap<u8, Papel>>>;

    fn mouse() -> Papel {
        Papel::Vivo("PRO X 2", 3, vec![(6, BATERIA_UNIFICADA), (3, NOME)], [0x59, 8, 0, 0])
    }

    fn responder(mapa: &HashMap<u8, Papel>, p: &[u8]) -> Vec<Vec<u8>> {
        let (d, i, f) = (p[1], p[2], p[3]);
        let r = |dados: &[u8]| vec![msg(&[&[LONGO, d, i, f], dados].concat())];
        match mapa.get(&d) {
            None => Vec::new(),
            Some(Papel::Erro(e)) => vec![msg(&[CURTO, d, ERRO_ANTIGO, i, f, *e])],
            Some(Papel::Vivo(nome, tipo, recursos, carga)) => {
                if i == 0 {
                    let pedido = u16::from_be_bytes([p[4], p[5]]);
                    return r(&[recursos.iter().find(|(_, q)| *q == pedido).map_or(0, |(i, _)| *i)]);
                }
                match (recursos.iter().find(|(q, _)| *q == i).map(|(_, r)| *r), f >> 4) {
                    (Some(NOME), 0) => r(&[nome.len() as u8]),
                    (Some(NOME), 1) => r(&nome.as_bytes()[usize::from(p[4])..][..16.min(nome.len() - usize::from(p[4]))]),
                    (Some(NOME), 2) => r(&[*tipo]),
                    (Some(BATERIA_UNIFICADA), 1) | (Some(BATERIA), 0) => r(carga),
                    _ => vec![msg(&[LONGO, d, ERRO, i, f, 7])],
                }
            }
        }
    }

    /// Como um PID se comporta ao ser aberto.
    #[derive(Clone)]
    enum Defeito {
        NaoAbre(ErroHw),
        /// Abre, mas a primeira escrita falha.
        Falha(ErroHw),
    }

    /// Abre colecoes ligadas a `mapa`; guarda cada transporte aberto. Como no Windows, toda mensagem do dispositivo
    /// chega a todos os handles abertos nele.
    #[derive(Clone)]
    struct Banca {
        mapa: Mapa,
        abertos: Arc<Mutex<Vec<Falso>>>,
        defeitos: Arc<Mutex<HashMap<u16, Defeito>>>,
    }

    impl Banca {
        fn nova(papeis: impl IntoIterator<Item = (u8, Papel)>) -> Self {
            Self { mapa: Arc::new(Mutex::new(papeis.into_iter().collect())), abertos: Arc::default(), defeitos: Arc::default() }
        }

        fn abrir(&self, i: &InterfaceHid) -> Resultado<Box<dyn Transporte>> {
            let f = Falso::novo(i.caps.clone());
            match self.defeitos.lock().unwrap().get(&i.pid) {
                Some(Defeito::NaoAbre(e)) => return Err(e.clone()),
                Some(Defeito::Falha(e)) => f.estado().falha = Some(e.clone()),
                None => {}
            }
            let (mapa, outros) = (self.mapa.clone(), self.abertos.clone());
            let eu = outros.lock().unwrap().len();
            f.estado().resposta = Some(Box::new(move |p| {
                let r = responder(&mapa.lock().unwrap(), p);
                let outros: Vec<Falso> = outros.lock().unwrap().iter().enumerate().filter(|(n, _)| *n != eu).map(|(_, f)| f.clone()).collect();
                outros.iter().for_each(|f| f.estado().entradas.extend(r.clone()));
                r
            }));
            self.abertos.lock().unwrap().push(f.clone());
            Ok(Box::new(f))
        }

        fn descobrir(&self, lista: &[InterfaceHid]) -> Vec<Periferico> {
            let b = self.clone();
            let abrir: Abrir = Arc::new(move |i| b.abrir(i));
            descobrir(lista, &abrir)
        }

        fn escritas(&self) -> Vec<Vec<u8>> {
            self.abertos.lock().unwrap().iter().flat_map(|f| f.escritas()).collect()
        }

        fn longo(&self, n: usize) -> Falso {
            self.abertos.lock().unwrap()[n].clone()
        }
    }

    fn l(nivel: impl Into<Option<u8>>, estado: EstadoBateria) -> Resultado<Leitura> {
        Ok(Leitura { nivel: nivel.into(), estado })
    }

    #[test]
    fn le_o_mouse_real_byte_a_byte() {
        let b = Banca::nova([(1, mouse())]);
        let mut v = b.descobrir(&[interface(RECEPTOR, "0000000000A1", 2)]);
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].id(), v[0].nome(), v[0].tipo()), ("logitech:0000000000A1:1", "PRO X 2", TipoDispositivo::Mouse));
        b.escritas();
        assert_eq!(v[0].ler(), l(89, Descarregando));
        assert_eq!(b.escritas(), [msg(&[0x11, 1, 0, 0x0C, 0x10, 0x04]), msg(&[0x11, 1, 6, 0x1D])]);
    }

    #[test]
    fn estados_da_bateria() {
        for (recurso, d, esperado) in [
            (BATERIA_UNIFICADA, [89, 8, 0], l(89, Descarregando)),
            (BATERIA_UNIFICADA, [50, 4, 1], l(50, Carregando)),
            (BATERIA_UNIFICADA, [50, 4, 2], l(50, Carregando)),
            (BATERIA_UNIFICADA, [100, 8, 3], l(100, Completa)),
            (BATERIA_UNIFICADA, [40, 4, 4], l(40, Descarregando)),
            (BATERIA_UNIFICADA, [0, 2, 0], l(20, Descarregando)),
            (BATERIA, [70, 50, 0], l(70, Descarregando)),
            (BATERIA, [0, 0, 1], l(None, Carregando)),
            (BATERIA, [0, 0, 3], l(100, Completa)),
        ] {
            assert_eq!(interpretar(recurso, &d), esperado.ok(), "{d:?}");
        }
        // Resposta de "capacidades", fora de faixa ou curta.
        for d in [&[15, 3, 0][..], &[101, 8, 0], &[50, 4, 5], &[50, 0, 0], &[50, 4]] {
            assert_eq!(interpretar(BATERIA_UNIFICADA, d), None, "{d:?}");
        }
    }

    #[test]
    fn usa_o_recurso_antigo_na_falta_do_novo() {
        let b = Banca::nova([(CABO, Papel::Vivo("G305", 3, vec![(4, BATERIA), (2, NOME)], [65, 50, 0, 0]))]);
        let mut v = b.descobrir(&[interface(0xC092, "cabo-antigo", 2)]);
        assert_eq!(v[0].ler(), l(65, Descarregando));
        assert_eq!(v[0].id(), "logitech:caboantigo:255");
        // Com fio e sem bateria: nao aparece.
        let b = Banca::nova([(CABO, Papel::Vivo("G203", 3, vec![(2, NOME)], [0; 4]))]);
        assert!(b.descobrir(&[interface(0xC092, "sem-bateria", 2)]).is_empty());
    }

    #[test]
    fn receptor_com_varios_perifericos_e_erros_na_colecao_curta() {
        let teclado = Papel::Vivo("Wireless Keyboard MX Keys", 0, vec![(8, BATERIA_UNIFICADA), (2, NOME)], [30, 4, 0, 0]);
        let b = Banca::nova([(1, Papel::Erro(0x08)), (2, teclado), (3, Papel::Erro(0x09)), (4, Papel::Erro(0x01)), (5, Papel::Erro(0x08))]);
        let lista = [interface(0xC52B, "unifying", 1), interface(0xC52B, "unifying", 2)];
        let mut v = b.descobrir(&lista);
        // 1 e 5 vazios, 3 dormindo, 4 HID++ 1.0 e 6 em silencio. So a primeira fica sem sinal de vida.
        assert_eq!(v.iter().map(|p| (p.id(), p.nome())).collect::<Vec<_>>(), [("logitech:unifying:1", "Dispositivo Logitech"), ("logitech:unifying:2", "MX Keys"), ("logitech:unifying:3", "Dispositivo Logitech")]);
        assert_eq!(v[2].ler(), l(None, SemResposta));

        // O erro chega pela colecao curta: casar so com o nosso pedido.
        let (longa, curta) = (Falso::novo(lista[1].caps.clone()), Falso::novo(lista[0].caps.clone()));
        let ligado = |f: &Falso| Religavel { i: lista[0].clone(), abrir: Arc::new(|_| Err(ErroHw::Desconectado)), aberto: Some(Box::new(f.clone())) };
        let mut c = Canal { longa: ligado(&longa), curta: Some(ligado(&curta)), conversa: conversa("so-deste-teste"), dispositivo: 3, bateria: None, aviso: None };
        // Um erro velho com o mesmo numero do pedido ja estava na fila.
        curta.estado().entradas.push_back(msg(&[0x10, 3, 0x8F, 0, 0x0A, 9]));
        let c2 = curta.clone();
        longa.estado().resposta = Some(Box::new(move |p| {
            assert_eq!(p[3], 0x0A);
            c2.estado().entradas.extend([msg(&[0x10, 3, 0x8F, 0, 0x01, 9]), msg(&[0x10, 2, 0x8F, 0, 0x0A, 9]), msg(&[0x10, 3, 0x41, 0, 0, 0]), msg(&[0x10, 3, 0x8F, 0, 0x0A, 8])]);
            Vec::new()
        }));
        let inicio = longa.agora();
        let prazo = Prazo { cada: ESPERA, fim: inicio + PRAZO_LEITURA };
        assert_eq!(c.ler(prazo), Err(Parada::Vazio));
        assert_eq!(longa.agora() - inicio, 4 * PASSO);
    }

    #[test]
    fn ignora_respostas_de_outros_programas() {
        let b = Banca::nova([(1, mouse())]);
        let mut v = b.descobrir(&[interface(RECEPTOR, "alheias", 2)]);
        let f = b.longo(0);
        let mapa = b.mapa.clone();
        f.estado().resposta = Some(Box::new(move |p| {
            let mut v = vec![msg(&[0x11, 1, p[2], p[3] & 0xF0 | 0x0E, 0x0A, 1, 1]), msg(&[0x11, 1, p[2], 0x10, 0x0A, 1, 1]), msg(&[0x11, 2, p[2], p[3], 0x0A, 1, 1]), vec![], vec![0x11, 1]];
            v.extend(responder(&mapa.lock().unwrap(), p));
            v
        }));
        assert_eq!(v[0].ler(), l(89, Descarregando));
    }

    #[test]
    fn mouse_dormindo_mantem_o_nivel_com_uma_tentativa_so() {
        let b = Banca::nova([(1, mouse())]);
        let lista = [interface(RECEPTOR, "dormindo", 2)];
        let mut v = b.descobrir(&lista);
        b.mapa.lock().unwrap().clear();
        b.escritas();
        let inicio = b.longo(0).agora();
        assert_eq!(v[0].ler(), l(89, SemResposta));
        assert_eq!((b.escritas().len(), b.longo(0).agora() - inicio), (1, ESPERA));
        // Redescoberto enquanto dorme, continua com nome e nivel.
        let mut v = b.descobrir(&lista);
        assert_eq!((v.len(), v[0].nome(), v[0].tipo()), (1, "PRO X 2", TipoDispositivo::Mouse));
        assert_eq!(v[0].ler(), l(89, SemResposta));
        b.longo(2).estado().falha = Some(ErroHw::Desconectado);
        assert_eq!(v[0].ler(), Err(ErroHw::Desconectado));
        // Depois de um erro, o handle e refeito.
        b.mapa.lock().unwrap().insert(1, mouse());
        assert_eq!(v[0].ler(), l(89, Descarregando));
    }

    #[test]
    fn quem_dorme_na_descoberta_ganha_nome_ao_acordar() {
        let b = Banca::nova([]);
        let mut v = b.descobrir(&[interface(RECEPTOR, "acorda", 2)]);
        assert_eq!((v.len(), v[0].nome()), (1, "Dispositivo Logitech"));
        assert_eq!(v[0].ler(), l(None, SemResposta));
        b.mapa.lock().unwrap().insert(1, mouse());
        assert_eq!(v[0].ler(), l(89, Descarregando));
        assert_eq!((v[0].nome(), v[0].tipo()), ("PRO X 2", TipoDispositivo::Mouse));
    }

    #[test]
    fn aviso_espontaneo_vale_quando_o_mouse_nao_responde() {
        let b = Banca::nova([(1, mouse())]);
        let mut v = b.descobrir(&[interface(RECEPTOR, "aviso", 2)]);
        let f = b.longo(0);
        b.mapa.lock().unwrap().clear();
        // O ultimo aviso valido vence; o de outro recurso ou sem sentido e ignorado.
        f.estado().entradas.extend([msg(&[0x11, 1, 6, 0, 88, 8, 0]), msg(&[0x11, 1, 6, 0, 87, 8, 1]), msg(&[0x11, 1, 6, 0, 15, 3, 0]), msg(&[0x11, 1, 9, 0, 10, 1, 0])]);
        assert_eq!(v[0].ler(), l(87, Carregando));
        assert_eq!(v[0].ler(), l(87, SemResposta));
        // Com resposta, ela vale mais do que o aviso.
        b.mapa.lock().unwrap().insert(1, mouse());
        f.estado().entradas.push_back(msg(&[0x11, 1, 6, 0, 50, 4, 0]));
        assert_eq!(v[0].ler(), l(89, Descarregando));
    }

    #[test]
    fn indice_do_recurso_pode_mudar() {
        let b = Banca::nova([(1, mouse())]);
        let mut v = b.descobrir(&[interface(RECEPTOR, "indice", 2)]);
        b.escritas();
        b.mapa.lock().unwrap().insert(1, Papel::Vivo("Outro", 3, vec![(9, BATERIA_UNIFICADA)], [40, 4, 0, 0]));
        assert_eq!(v[0].ler(), l(40, Descarregando));
        // A posicao antiga nao e mais usada: nela pode haver qualquer outra funcao.
        assert!(b.escritas().iter().all(|p| p[2] != 6));
    }

    #[test]
    fn no_cabo_continua_sendo_o_mesmo_mouse() {
        let b = Banca::nova([(1, mouse())]);
        let receptor = interface(RECEPTOR, "junta", 2);
        b.descobrir(std::slice::from_ref(&receptor));
        // Ao ligar o cabo, o mouse some do receptor e aparece como outro dispositivo USB.
        *b.mapa.lock().unwrap() = HashMap::from([(CABO, Papel::Vivo("PRO X 2", 3, vec![(6, BATERIA_UNIFICADA), (3, NOME)], [90, 8, 1, 1]))]);
        let n = b.abertos.lock().unwrap().len();
        let cabo = interface(0xC09B, "serie-do-mouse", 2);
        for lista in [[receptor.clone(), cabo.clone()], [cabo, receptor]] {
            let mut v = b.descobrir(&lista);
            assert_eq!(v.iter().map(|p| p.id()).collect::<Vec<_>>(), ["logitech:junta:1"]);
            assert_eq!(v[0].ler(), l(90, Carregando));
            // Cabo retirado entre duas descobertas: o receptor continua, e nao se diz que tudo sumiu.
            b.defeitos.lock().unwrap().insert(0xC09B, Defeito::NaoAbre(ErroHw::Desconectado));
            v[0].canais[0].longa.aberto = None;
            assert_eq!(v[0].ler(), l(90, SemResposta));
            b.defeitos.lock().unwrap().clear();
            b.abertos.lock().unwrap().truncate(n);
        }
    }

    #[test]
    fn so_leituras_permitidas_saem() {
        for recurso in 0..=0xFFFFu16 {
            for funcao in 0..16 {
                let i = u8::from(recurso != RAIZ);
                assert_eq!(montar(0x0A, 1, i, recurso, funcao, [0; 2]).is_ok(), PERMITIDAS.contains(&(recurso, funcao)));
            }
        }
        assert!(montar(0x0A, 1, 0, BATERIA, 0, [0; 2]).is_err() && montar(0x0A, 1, 3, RAIZ, 0, [0; 2]).is_err());

        let b = Banca::nova([(1, mouse()), (2, Papel::Erro(9))]);
        let mut v = b.descobrir(&[interface(RECEPTOR, "trava", 2), interface(RECEPTOR, "trava", 1)]);
        for p in &mut v {
            p.ler().unwrap();
        }
        let e = b.escritas();
        assert!(e.len() > 8);
        for p in e {
            assert!(p.len() == 20 && p[0] == LONGO && QUEM.contains(&(p[3] & 0x0F)));
            assert!(matches!((p[2], p[3] >> 4), (0, 0) | (3, 0..=2) | (6, 1)), "{p:x?}");
            assert!(p[6..].iter().all(|b| *b == 0));
        }
    }

    #[test]
    fn nao_envia_nada_a_quem_nao_reconhece() {
        let boa = interface(RECEPTOR, "x", 2);
        assert!(interessa(&boa) && interessa(&interface(RECEPTOR, "x", 1)));
        let mudancas: [fn(&mut InterfaceHid); 6] = [|i| i.vid = 1, |i| i.caps.usage_page = 0xFFA0, |i| i.caps.usage = 4, |i| i.caps.saida = 64, |i| i.caps.ids_saida = vec![0x50], |i| i.caminho = "hid#{00001812}_dev_vid&02046d".into()];
        let b = Banca::nova([(1, mouse())]);
        for m in mudancas {
            let mut i = boa.clone();
            m(&mut i);
            assert!(!interessa(&i) && b.descobrir(&[i]).is_empty());
        }
        assert!(b.abertos.lock().unwrap().is_empty());
    }

    #[test]
    fn mouse_que_acorda_depois_da_busca_e_achado_por_ler() {
        // Como o receptor responde logo depois de o PC ligar, ou nem chega a responder.
        let casos = [
            ("vazio", Some(Papel::Erro(0x08)), None, l(None, SemResposta)),
            ("longe", Some(Papel::Erro(0x09)), None, l(None, SemResposta)),
            ("antigo", Some(Papel::Erro(0x01)), None, l(None, SemResposta)),
            ("invalido", Some(Papel::Vivo("PRO X 2", 3, vec![(6, BATERIA_UNIFICADA), (3, NOME)], [0; 4])), None, l(None, SemResposta)),
            ("silencio", None, None, l(None, SemResposta)),
            ("escrita", Some(mouse()), Some(Defeito::Falha(ErroHw::Falha("x".into()))), Err(ErroHw::Falha("x".into()))),
            ("abertura", Some(mouse()), Some(Defeito::NaoAbre(ErroHw::AcessoNegado)), Err(ErroHw::AcessoNegado)),
        ];
        for (caso, papel, defeito, antes) in casos {
            let b = Banca::nova(papel.map(|p| (1, p)));
            b.defeitos.lock().unwrap().extend(defeito.map(|d| (RECEPTOR, d)));
            let mut v = b.descobrir(&[interface(RECEPTOR, &format!("boot-{caso}"), 1), interface(RECEPTOR, &format!("boot-{caso}"), 2)]);
            assert_eq!(v.iter().map(|p| (p.id().to_string(), p.nome())).collect::<Vec<_>>(), [(format!("logitech:boot{caso}:1"), "Dispositivo Logitech")], "{caso}");
            for _ in 0..3 {
                assert_eq!(v[0].ler(), antes, "{caso}");
            }
            b.defeitos.lock().unwrap().clear();
            b.mapa.lock().unwrap().insert(1, mouse());
            assert_eq!(v[0].ler(), l(89, Descarregando), "{caso}");
            assert_eq!((v[0].nome(), v[0].tipo()), ("PRO X 2", TipoDispositivo::Mouse), "{caso}");
        }
    }

    #[test]
    fn so_a_palavra_do_periferico_diz_que_nao_ha_bateria() {
        let sem = || Papel::Vivo("G203", 3, vec![(3, NOME)], [0; 4]);
        let b = Banca::nova([(1, sem())]);
        let lista = [interface(RECEPTOR, "sem-recurso", 2)];
        assert!(b.descobrir(&lista).is_empty());
        b.mapa.lock().unwrap().clear();
        let mut v = b.descobrir(&lista);
        assert_eq!(v[0].ler(), l(None, SemResposta));
        b.mapa.lock().unwrap().insert(1, sem());
        assert_eq!(v[0].ler(), Err(ErroHw::NaoSuportado));
    }

    #[test]
    fn outra_posicao_e_achada_em_uma_busca_posterior() {
        let b = Banca::nova([(1, mouse()), (2, Papel::Erro(0x08))]);
        let lista = [interface(RECEPTOR, "depois", 2)];
        let mut antigos = b.descobrir(&lista);
        assert_eq!(antigos.len(), 1);
        b.mapa.lock().unwrap().insert(2, Papel::Vivo("G915", 0, vec![(5, BATERIA_UNIFICADA), (3, NOME)], [40, 4, 0, 0]));
        // A busca anterior continua em uso.
        let mut novos = b.descobrir(&lista);
        assert_eq!(novos.iter().map(|p| p.nome()).collect::<Vec<_>>(), ["PRO X 2", "G915"]);
        assert_eq!((antigos[0].ler(), novos[0].ler(), novos[1].ler()), (l(89, Descarregando), l(89, Descarregando), l(40, Descarregando)));
    }

    #[test]
    fn resposta_a_outro_handle_nao_engana() {
        let b = Banca::nova([(1, mouse())]);
        let lista = [interface(RECEPTOR, "dois-handles", 2)];
        let (mut a, mut c) = (b.descobrir(&lista), b.descobrir(&lista));
        b.escritas();
        for _ in 0..5 {
            assert_eq!((a[0].ler(), c[0].ler()), (l(89, Descarregando), l(89, Descarregando)));
        }
        // Pedidos seguidos nunca repetem o numero, venham de que handle vierem.
        let e = b.abertos.lock().unwrap().iter().map(|f| f.escritas()).collect::<Vec<_>>();
        let (a0, c0) = (&e[0], &e[2]);
        let ordem: Vec<u8> = a0.chunks(2).zip(c0.chunks(2)).flat_map(|(a, c)| [a, c].concat()).map(|p| p[3] & 0x0F).collect();
        assert_eq!(ordem.len(), 20);
        assert!(ordem.windows(4).all(|w| w.iter().collect::<std::collections::BTreeSet<_>>().len() == 4), "{ordem:x?}");
        // Uma resposta atrasada, a um pedido anterior, nao serve para o atual.
        let mapa = b.mapa.clone();
        b.longo(0).estado().resposta = Some(Box::new(move |p| {
            let antes = if p[3] & 0x0F == *QUEM.start() { *QUEM.end() } else { (p[3] & 0x0F) - 1 };
            let mut r = vec![msg(&[LONGO, 1, 0, antes, 3])];
            r.extend(responder(&mapa.lock().unwrap(), p));
            r
        }));
        assert_eq!(a[0].ler(), l(89, Descarregando));
    }

    #[test]
    fn busca_e_leitura_ao_mesmo_tempo() {
        let b = Banca::nova([(1, mouse())]);
        let lista = [interface(RECEPTOR, "threads", 2)];
        let mut v = b.descobrir(&lista);
        std::thread::scope(|s| {
            s.spawn(|| {
                for _ in 0..40 {
                    let achados = b.descobrir(&lista);
                    assert_eq!(achados.iter().map(|p| p.nome()).collect::<Vec<_>>(), ["PRO X 2"]);
                }
            });
            for _ in 0..300 {
                // Esperando a vez, o relogio falso anda depressa e o prazo pode vencer; o nivel nunca muda.
                assert_eq!(v[0].ler().unwrap().nivel, Some(89));
            }
        });
        for p in b.escritas() {
            assert!(matches!((p[1], p[2], p[3] >> 4), (1, 0, 0) | (1, 3, 0..=2) | (1, 6, 1) | (2, 0, 0)), "{p:x?}");
        }
    }

    #[test]
    fn nomes() {
        let m = TipoDispositivo::Mouse;
        for (bruto, limpo) in [("PRO X 2", "PRO X 2"), ("G502 LIGHTSPEED Wireless Gaming Mouse", "G502 LIGHTSPEED"), ("Wireless Mouse MX Master 3\0\0", "MX Master 3"), ("Wireless Mouse", "Wireless Mouse"), ("", "Mouse Logitech")] {
            assert_eq!(limpar(bruto, m), limpo);
        }
        assert_eq!(limpar("", TipoDispositivo::Outro), "Dispositivo Logitech");
    }
}
