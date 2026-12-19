//! Teclados AULA Hero HE (BYTech), ligados por cabo.
//!
//! As teclas usam o comando de cor ao vivo (09 08 01). Uns 3 s depois do ultimo quadro, o teclado volta ao efeito
//! salvo nele; por isso o quadro parado e reenviado (`manter`).
//!
//! A faixa superior nao tem cor ao vivo: ela executa um efeito proprio, escolhido por 09 04 06. Nao se sabe se esse
//! ajuste gasta memoria permanente, entao ele so e escrito quando a escolha do usuario muda.
//!
//! No mesmo canal ha comandos de taxa de leitura, calibracao e firmware. Todo pacote sai por `Teclado::enviar`, que so
//! aceita os de `PERMITIDOS`.
use super::{conferir_quadro, Achado};
use crate::hid::{Caps, InterfaceHid, Transporte};
use crate::{Controlador, ErroHw, Resultado};
use matiz_nucleo::{efeitos, Capacidades, Cor, Estatistica, Iluminacao, InfoDispositivo, Led, Quadro, TipoDispositivo, TipoEfeito, Zona};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const TAM_PACOTE: usize = 64;
const DADOS_POR_PACOTE: usize = 56;
const MAX_GRUPOS: usize = 40;
const ENTRE_PACOTES: Duration = Duration::from_millis(1);

const TECLAS: [u8; 2] = [0x08, 0x01];
/// Efeito salvo das teclas, o que aparece sem nenhum programa aberto.
const PRINCIPAL: u8 = 0x01;
const FAIXA: u8 = 0x06;
const ESCREVER: u8 = 0x04;
const LER: u8 = 0x84;
const PERMITIDOS: [[u8; 2]; 5] = [TECLAS, [ESCREVER, PRINCIPAL], [ESCREVER, FAIXA], [LER, PRINCIPAL], [LER, FAIXA]];

const ZONA_FAIXA: usize = 1;
const EFEITOS_FAIXA: [TipoEfeito; 5] = [TipoEfeito::Fixo, TipoEfeito::OndaArcoIris, TipoEfeito::CicloCores, TipoEfeito::Respiracao, TipoEfeito::Varredura];

const INTERVALO_MANTER: Duration = Duration::from_millis(1500);
/// Folga para o `manter` que chega um pouco antes da hora; mais novo do que isto, o quadro ainda vale.
const QUADRO_RECENTE: Duration = Duration::from_millis(1200);
const ESPERA_AJUSTE: Duration = Duration::from_millis(30);
const ESPERA_LEITURA: Duration = Duration::from_millis(300);
const ENTRE_GRAVACOES: Duration = Duration::from_secs(10);

/// Protecao contra defeito que escreva ajustes sem parar; o uso normal nunca chega perto.
const MAX_AJUSTES: usize = 120;
const JANELA_AJUSTES: Duration = Duration::from_secs(600);

/// Codigo no teclado, nome, coluna e linha.
type Tecla = (u8, &'static str, u8, u8);

#[derive(Debug, PartialEq)]
pub struct Modelo {
    produto: &'static str,
    nome: &'static str,
    teclas: &'static [Tecla],
    testado: bool,
}

static MODELOS: &[Modelo] = &[
    Modelo { produto: "HERO 68 HE", nome: "AULA Hero 68 HE", teclas: HERO68, testado: true },
    Modelo { produto: "HERO 84 HE", nome: "AULA Hero 84 HE", teclas: HERO84, testado: false },
];

#[rustfmt::skip]
const HERO68: &[Tecla] = &[
    (1, "Esc", 0, 0), (15, "1", 1, 0), (16, "2", 2, 0), (17, "3", 3, 0), (18, "4", 4, 0), (19, "5", 5, 0), (20, "6", 6, 0), (21, "7", 7, 0), (22, "8", 8, 0), (23, "9", 9, 0), (24, "0", 10, 0), (25, "-", 11, 0), (26, "=", 12, 0), (27, "Backspace", 13, 0), (98, "Insert", 15, 0),
    (28, "Tab", 0, 1), (29, "Q", 1, 1), (30, "W", 2, 1), (31, "E", 3, 1), (32, "R", 4, 1), (33, "T", 5, 1), (34, "Y", 6, 1), (35, "U", 7, 1), (36, "I", 8, 1), (37, "O", 9, 1), (38, "P", 10, 1), (39, "[", 11, 1), (40, "]", 12, 1), (41, "\\", 13, 1), (99, "Delete", 15, 1),
    (42, "Caps Lock", 0, 2), (43, "A", 1, 2), (44, "S", 2, 2), (45, "D", 3, 2), (46, "F", 4, 2), (47, "G", 5, 2), (48, "H", 6, 2), (49, "J", 7, 2), (50, "K", 8, 2), (51, "L", 9, 2), (52, ";", 10, 2), (53, "'", 11, 2), (54, "Enter", 13, 2), (102, "Page Up", 15, 2),
    (55, "Shift esquerdo", 0, 3), (56, "Z", 2, 3), (57, "X", 3, 3), (58, "C", 4, 3), (59, "V", 5, 3), (60, "B", 6, 3), (61, "N", 7, 3), (62, "M", 8, 3), (63, ",", 9, 3), (64, ".", 10, 3), (65, "/", 11, 3), (66, "Shift direito", 12, 3), (74, "Seta para cima", 14, 3), (103, "Page Down", 15, 3),
    (67, "Ctrl esquerdo", 0, 4), (68, "Win", 1, 4), (69, "Alt esquerdo", 2, 4), (70, "Espaço", 6, 4), (71, "Alt direito", 10, 4), (72, "Fn", 11, 4), (73, "Ctrl direito", 12, 4), (76, "Seta para a esquerda", 13, 4), (75, "Seta para baixo", 14, 4), (77, "Seta para a direita", 15, 4),
];
#[rustfmt::skip]
const HERO84: &[Tecla] = &[
    (1, "Esc", 0, 0), (2, "F1", 1, 0), (3, "F2", 2, 0), (4, "F3", 3, 0), (5, "F4", 4, 0), (6, "F5", 5, 0), (7, "F6", 6, 0), (8, "F7", 7, 0), (9, "F8", 8, 0), (10, "F9", 9, 0), (11, "F10", 10, 0), (12, "F11", 11, 0), (13, "F12", 12, 0), (95, "PrtSc", 13, 0), (98, "Insert", 14, 0), (99, "Delete", 15, 0),
    (14, "`", 0, 1), (15, "1", 1, 1), (16, "2", 2, 1), (17, "3", 3, 1), (18, "4", 4, 1), (19, "5", 5, 1), (20, "6", 6, 1), (21, "7", 7, 1), (22, "8", 8, 1), (23, "9", 9, 1), (24, "0", 10, 1), (25, "-", 11, 1), (26, "=", 12, 1), (27, "Backspace", 13, 1), (100, "Home", 15, 1),
    (28, "Tab", 0, 2), (29, "Q", 1, 2), (30, "W", 2, 2), (31, "E", 3, 2), (32, "R", 4, 2), (33, "T", 5, 2), (34, "Y", 6, 2), (35, "U", 7, 2), (36, "I", 8, 2), (37, "O", 9, 2), (38, "P", 10, 2), (39, "[", 11, 2), (40, "]", 12, 2), (41, "\\", 13, 2), (101, "End", 15, 2),
    (42, "Caps Lock", 0, 3), (43, "A", 1, 3), (44, "S", 2, 3), (45, "D", 3, 3), (46, "F", 4, 3), (47, "G", 5, 3), (48, "H", 6, 3), (49, "J", 7, 3), (50, "K", 8, 3), (51, "L", 9, 3), (52, ";", 10, 3), (53, "'", 11, 3), (54, "Enter", 13, 3), (102, "Page Up", 15, 3),
    (55, "Shift esquerdo", 0, 4), (56, "Z", 2, 4), (57, "X", 3, 4), (58, "C", 4, 4), (59, "V", 5, 4), (60, "B", 6, 4), (61, "N", 7, 4), (62, "M", 8, 4), (63, ",", 9, 4), (64, ".", 10, 4), (65, "/", 11, 4), (66, "Shift direito", 12, 4), (74, "Seta para cima", 14, 4), (103, "Page Down", 15, 4),
    (67, "Ctrl esquerdo", 0, 5), (68, "Win", 1, 5), (69, "Alt esquerdo", 2, 5), (70, "Espaço", 6, 5), (71, "Alt direito", 10, 5), (72, "Fn", 11, 5), (73, "Ctrl direito", 12, 5), (76, "Seta para a esquerda", 13, 5), (75, "Seta para baixo", 14, 5), (77, "Seta para a direita", 15, 5),
];

/// Onde fica o 0x09 que inicia os pacotes. Quem decide e o descritor do teclado, nunca a tentativa.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Formato {
    /// O 0x09 e o proprio id do relatorio: o pacote de 64 bytes vai como esta.
    IdNove,
    /// Relatorios sem numero: o Windows exige um zero antes dos 64 bytes.
    SemId,
}

fn formato(c: &Caps) -> Option<Formato> {
    if c.ids_saida.contains(&0x09) && c.saida >= TAM_PACOTE {
        Some(Formato::IdNove)
    } else if c.ids_saida == [0] && c.saida == TAM_PACOTE + 1 {
        Some(Formato::SemId)
    } else {
        None
    }
}

pub fn interessa(i: &InterfaceHid) -> bool {
    (i.vid, i.pid, i.caps.usage_page, i.caps.usage) == (0x372E, 0x103E, 0xFF60, 0x61) && i.interface_usb().is_none_or(|n| n == 2)
}

pub fn identificar(i: &InterfaceHid) -> Achado<(&'static Modelo, Formato)> {
    if !interessa(i) {
        return Achado::Nao;
    }
    if i.produto.eq_ignore_ascii_case("2.4G Dongle") {
        return Achado::Aviso("O teclado AULA está no receptor sem fio, que não aceita controle de luz. Ligue-o pelo cabo USB.".into());
    }
    let Some(m) = MODELOS.iter().find(|m| m.produto.eq_ignore_ascii_case(&i.produto)) else {
        return Achado::Aviso(format!("Teclado AULA \"{}\" ainda não é compatível.", i.produto));
    };
    match formato(&i.caps) {
        Some(f) => Achado::Sim((m, f)),
        None => Achado::Aviso(format!("{} foi encontrado, mas usa um formato de comunicação desconhecido.", m.nome)),
    }
}

/// Completa com zeros e fecha com o complemento da soma dos bytes anteriores.
fn pacote(cabecalho: &[u8], dados: &[u8]) -> [u8; TAM_PACOTE] {
    let mut p = [0u8; TAM_PACOTE];
    for (d, o) in p[..TAM_PACOTE - 1].iter_mut().zip(cabecalho.iter().chain(dados)) {
        *d = *o;
    }
    p[TAM_PACOTE - 1] = 0xFF - p[..TAM_PACOTE - 1].iter().fold(0u8, |s, b| s.wrapping_add(*b));
    p
}

struct Grupo {
    /// Media das cores, ponderada pelo numero de teclas.
    cor: [f32; 3],
    teclas: Vec<u8>,
}

impl Grupo {
    /// Quanto erro a fusao acrescenta. Pesar pelo tamanho evita que muitas teclas mudem de tom para salvar uma.
    fn custo(&self, o: &Grupo) -> f32 {
        let [r, g, b] = [0, 1, 2].map(|i| self.cor[i] - o.cor[i]);
        let (a, c) = (self.teclas.len() as f32, o.teclas.len() as f32);
        a * c / (a + c) * (2.0 * r * r + 4.0 * g * g + 3.0 * b * b)
    }

    fn juntar(&mut self, o: Grupo) {
        let (a, b) = (self.teclas.len() as f32, o.teclas.len() as f32);
        for (c, d) in self.cor.iter_mut().zip(o.cor) {
            *c = (*c * a + d * b) / (a + b);
        }
        self.teclas.extend(o.teclas);
    }
}

/// Agrupa cores iguais e, acima do limite do teclado, funde sempre o par mais parecido. Nenhuma tecla fica de fora.
fn agrupar(teclas: &[Tecla], cores: &[Cor]) -> Vec<(Cor, Vec<u8>)> {
    let mut unicas: Vec<(Cor, Vec<u8>)> = Vec::new();
    for (t, c) in teclas.iter().zip(cores) {
        match unicas.iter_mut().find(|(u, _)| u == c) {
            Some((_, v)) => v.push(t.0),
            None => unicas.push((*c, vec![t.0])),
        }
    }
    if unicas.len() <= MAX_GRUPOS {
        return unicas;
    }
    let mut g: Vec<Grupo> = unicas.into_iter().map(|(c, teclas)| Grupo { cor: [c.r, c.g, c.b].map(f32::from), teclas }).collect();
    while g.len() > MAX_GRUPOS {
        let (mut i, mut j, mut menor) = (0, 1, f32::INFINITY);
        for a in 0..g.len() {
            for b in a + 1..g.len() {
                let c = g[a].custo(&g[b]);
                if c < menor {
                    (i, j, menor) = (a, b, c);
                }
            }
        }
        let o = g.remove(j);
        g[i].juntar(o);
    }
    g.into_iter()
        .map(|g| {
            let [r, v, b] = g.cor.map(|c| c.round() as u8);
            (Cor::nova(r, v, b), g.teclas)
        })
        .collect()
}

fn pacotes_teclas(teclas: &[Tecla], cores: &[Cor]) -> Vec<[u8; TAM_PACOTE]> {
    let mut dados = Vec::new();
    for (c, t) in agrupar(teclas, cores) {
        dados.extend([c.r, c.g, c.b, t.len() as u8]);
        dados.extend(t);
    }
    let total = dados.len().div_ceil(DADOS_POR_PACOTE) as u8;
    dados.chunks(DADOS_POR_PACOTE).enumerate().map(|(i, d)| pacote(&[0x09, 0x08, 0x01, 0x00, total, i as u8, d.len() as u8], d)).collect()
}

/// Modo, indice de cor (0 = cor propria, 7 = multicolor), R, G, B, brilho e velocidade.
type Ajuste = [u8; 7];

const MULTICOLOR: u8 = 7;
const FIXO_FAIXA: u8 = 3;
const FIXO_PRINCIPAL: u8 = 1;
const BRILHO_FAIXA: u8 = 4;
const BRILHO_PRINCIPAL: u8 = 20;
const VELOCIDADE_MAXIMA: u8 = 4;

fn fixo_faixa(c: Cor) -> Ajuste {
    [FIXO_FAIXA, 0, c.r, c.g, c.b, BRILHO_FAIXA, 1]
}

/// `None` quando a faixa nao executa o efeito. Com cor propria o brilho vai na cor, que tem 256 niveis em vez de 5.
fn ajuste_faixa(i: &Iluminacao) -> Option<Ajuste> {
    let mut i = i.clone();
    i.normalizar();
    let velocidade = (i.velocidade * f32::from(VELOCIDADE_MAXIMA)).round() as u8;
    let cor = i.cor_principal().escalar(i.brilho);
    let (modo, multicolor) = match i.efeito {
        TipoEfeito::Fixo => return Some(fixo_faixa(cor)),
        TipoEfeito::OndaArcoIris => (1, true),
        TipoEfeito::CicloCores => (2, true),
        TipoEfeito::Respiracao => (4, false),
        TipoEfeito::Varredura => (5, false),
        _ => return None,
    };
    Some(match (multicolor, (i.brilho * f32::from(BRILHO_FAIXA)).round() as u8) {
        (true, _) if i.brilho == 0.0 => fixo_faixa(Cor::PRETO),
        (true, n) => {
            let n = n.max(1);
            // Aqui o pacote declara so 4 bytes de dados. Nao ha prova de que o teclado leia brilho e velocidade no fim
            // mesmo assim, entao eles vao tambem logo depois do indice, onde ficaria a cor, que este modo nao usa.
            [modo, MULTICOLOR, n, velocidade, 0, n, velocidade]
        }
        _ if cor == Cor::PRETO => fixo_faixa(cor),
        _ => [modo, 0, cor.r, cor.g, cor.b, BRILHO_FAIXA, velocidade],
    })
}

fn pacote_ajuste(alvo: u8, a: &Ajuste) -> [u8; TAM_PACOTE] {
    pacote(&[0x09, ESCREVER, alvo, 0x00, 0x01, 0x00, if a[1] == MULTICOLOR { 4 } else { 7 }], a)
}

fn pacote_leitura(alvo: u8) -> [u8; TAM_PACOTE] {
    pacote(&[0x09, LER, alvo, 0x00, 0x01, 0x00, 0x07], &[])
}

/// Dados da resposta, ou `None` para ecos, anuncios e mensagens truncadas ou corrompidas.
fn interpretar(alvo: u8, m: &[u8]) -> Option<Ajuste> {
    let m: &[u8; TAM_PACOTE] = m.get(..TAM_PACOTE)?.try_into().ok()?;
    // O tamanho declarado na resposta nao e confiavel, por isso fica fora da conferencia.
    let certo = m[..6] == [0x09, LER, alvo, 0x00, 0x01, 0x00] && *m == pacote(&m[..TAM_PACOTE - 1], &[]);
    let a: Ajuste = m[7..14].try_into().ok()?;
    let brilho = if alvo == FAIXA { BRILHO_FAIXA } else { BRILHO_PRINCIPAL };
    (certo && a[5] <= brilho && a[6] <= VELOCIDADE_MAXIMA).then_some(a)
}

/// No modo multicolor o teclado nao guarda a cor.
fn confere(escrito: &Ajuste, lido: &Ajuste) -> bool {
    lido[..2] == escrito[..2] && (escrito[1] == MULTICOLOR || lido[2..5] == escrito[2..5])
}

/// Mais exigente que `confere`: brilho e velocidade tambem precisam bater para dispensar a escrita.
fn ja_esta(desejado: &Ajuste, lido: &Ajuste) -> bool {
    confere(desejado, lido) && lido[5] == desejado[5] && (desejado[0] == FIXO_FAIXA || lido[6] == desejado[6])
}

/// O que a leitura disse depois de uma escrita.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Conferencia {
    Igual,
    Diferente,
    SemResposta,
}

/// Cores das teclas que estao valendo, com os pacotes prontos para reenviar.
struct Enviado {
    cores: Vec<Cor>,
    pacotes: Vec<[u8; TAM_PACOTE]>,
    em: Instant,
}

pub struct Teclado {
    t: Box<dyn Transporte>,
    modelo: &'static Modelo,
    formato: Formato,
    info: InfoDispositivo,
    ultimo: Option<Enviado>,
    /// Ajuste da faixa em vigor e o efeito que o usuario pediu.
    faixa: Option<(Ajuste, TipoEfeito)>,
    /// Escritas de ajuste recentes. Nao sao esquecidas em `iniciar`.
    ajustes: VecDeque<Instant>,
    gravada_em: Option<Instant>,
}

impl Teclado {
    pub fn novo(t: Box<dyn Transporte>, (modelo, formato): (&'static Modelo, Formato), i: &InterfaceHid) -> Self {
        let max = |f: fn(&Tecla) -> u8| f32::from(modelo.teclas.iter().map(f).max().unwrap_or(1).max(1));
        let (colunas, linhas) = (max(|t| t.2), max(|t| t.3));
        let teclas = modelo.teclas.iter().map(|&(_, nome, x, y)| Led { nome: nome.into(), x: f32::from(x) / colunas, y: f32::from(y) / linhas }).collect();
        let faixa = vec![Led { nome: "Faixa".into(), x: 0.5, y: 0.5 }];
        let info = InfoDispositivo {
            id: format!("aula:{}", i.chave()),
            nome: modelo.nome.into(),
            fabricante: "AULA".into(),
            modelo: modelo.produto.into(),
            tipo: TipoDispositivo::Teclado,
            conexao: "USB".into(),
            firmware: Some(format!("{:x}.{:02x}", i.versao >> 8, i.versao & 0xFF)),
            zonas: vec![
                Zona { id: "teclas".into(), nome: "Teclas".into(), leds: teclas, ..Default::default() },
                Zona { id: "faixa".into(), nome: "Faixa superior".into(), leds: faixa, efeitos_firmware: EFEITOS_FAIXA.to_vec(), ..Default::default() },
            ],
            capacidades: Capacidades { fps_max: 30, grava_inicializacao: modelo.testado, testado: modelo.testado, exige_confirmacao: !modelo.testado, ..Default::default() },
        };
        Self { t, modelo, formato, info, ultimo: None, faixa: None, ajustes: VecDeque::new(), gravada_em: None }
    }

    /// Unica saida de pacotes.
    fn enviar(&mut self, p: &[u8; TAM_PACOTE]) -> Resultado<()> {
        if p[0] != 0x09 || !PERMITIDOS.contains(&[p[1], p[2]]) {
            return Err(ErroHw::Recusado(format!("o comando {:02x} {:02x} do teclado não é permitido", p[1], p[2])));
        }
        if p[1] == ESCREVER {
            let agora = self.t.agora();
            self.ajustes.retain(|a| agora.saturating_duration_since(*a) < JANELA_AJUSTES);
            if self.ajustes.len() >= MAX_AJUSTES {
                return Err(ErroHw::Recusado("ajustes demais no teclado em pouco tempo; espere alguns minutos".into()));
            }
            self.ajustes.push_back(agora);
        }
        match self.formato {
            Formato::IdNove => self.t.escrever(p),
            Formato::SemId => self.t.escrever(&[&[0u8], p.as_slice()].concat()),
        }?;
        self.t.pausar(ENTRE_PACOTES);
        Ok(())
    }

    /// Ajuste guardado no teclado, ou `None` se ele nao responder a tempo com algo que faca sentido.
    fn ler_ajuste(&mut self, alvo: u8) -> Resultado<Option<Ajuste>> {
        self.t.limpar_entrada();
        self.enviar(&pacote_leitura(alvo))?;
        let fim = self.t.agora() + ESPERA_LEITURA;
        loop {
            let falta = fim.saturating_duration_since(self.t.agora());
            if falta.is_zero() {
                return Ok(None);
            }
            let Some(m) = self.t.ler(falta)? else { continue };
            let m = if self.formato == Formato::SemId { m.get(1..).unwrap_or_default() } else { &m };
            if let Some(a) = interpretar(alvo, m) {
                return Ok(Some(a));
            }
        }
    }

    /// Escreve e confere; se a leitura mostrar outra coisa, tenta so mais uma vez.
    fn ajustar(&mut self, alvo: u8, a: &Ajuste) -> Resultado<Conferencia> {
        for _ in 0..2 {
            self.enviar(&pacote_ajuste(alvo, a))?;
            self.t.pausar(ESPERA_AJUSTE);
            match self.ler_ajuste(alvo)? {
                None => return Ok(Conferencia::SemResposta),
                Some(l) if confere(a, &l) && (alvo == FAIXA || l[5] == a[5]) => return Ok(Conferencia::Igual),
                Some(_) => {}
            }
        }
        Ok(Conferencia::Diferente)
    }

    fn enviar_teclas(&mut self, pacotes: &[[u8; TAM_PACOTE]]) -> Resultado<()> {
        pacotes.iter().try_for_each(|p| self.enviar(p))
    }

    fn esquecer(&mut self) {
        self.ultimo = None;
        self.faixa = None;
    }
}

impl Controlador for Teclado {
    fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    /// O teclado nao tem comando de "modo software": so esquecemos o que foi enviado antes.
    fn iniciar(&mut self) -> Resultado<()> {
        self.esquecer();
        Ok(())
    }

    /// So as teclas. A faixa tem efeito proprio (`aplicar_zona_firmware`), e a cor dela no quadro nao importa.
    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool> {
        conferir_quadro(&self.info, quadro)?;
        let cores = &quadro.zonas[0];
        if self.ultimo.as_ref().is_some_and(|u| u.cores == *cores) {
            return Ok(false);
        }
        self.ultimo = None;
        let pacotes = pacotes_teclas(self.modelo.teclas, cores);
        self.enviar_teclas(&pacotes)?;
        self.ultimo = Some(Enviado { cores: cores.clone(), pacotes, em: self.t.agora() });
        Ok(true)
    }

    fn aplicar_zona_firmware(&mut self, zona: usize, i: &Iluminacao) -> Resultado<bool> {
        let a = ajuste_faixa(i).filter(|_| zona == ZONA_FAIXA).ok_or(ErroHw::NaoSuportado)?;
        if let Some((atual, efeito)) = &mut self.faixa {
            if *atual == a {
                *efeito = i.efeito;
                return Ok(false);
            }
        }
        // Depois de ligar ou acordar nao se sabe o que a faixa mostra. A cor dela fica em memoria permanente (conferido no
        // teclado real: sobrevive sem energia), entao vale ler antes e so gravar se for diferente.
        if self.faixa.take().is_none() && self.ler_ajuste(FAIXA)?.is_some_and(|l| ja_esta(&a, &l)) {
            self.faixa = Some((a, i.efeito));
            return Ok(false);
        }
        // Sem resposta a leitura, insistir nao ajudaria: fica valendo o que foi enviado.
        if self.ajustar(FAIXA, &a)? == Conferencia::Diferente {
            return Err(ErroHw::Falha("a faixa superior do teclado não aceitou o ajuste".into()));
        }
        self.faixa = Some((a, i.efeito));
        Ok(true)
    }

    fn intervalo_manter(&self) -> Option<Duration> {
        Some(INTERVALO_MANTER)
    }

    /// Vale tambem para o quadro todo preto: sem ele, o teclado acenderia o efeito salvo.
    fn manter(&mut self) -> Resultado<()> {
        let agora = self.t.agora();
        let Some(mut u) = self.ultimo.take() else { return Ok(()) };
        if agora.saturating_duration_since(u.em) >= QUADRO_RECENTE {
            self.enviar_teclas(&u.pacotes)?;
            u.em = agora;
        }
        self.ultimo = Some(u);
        Ok(())
    }

    /// Troca o efeito salvo das teclas e o da faixa por uma cor fixa. Preto tambem vai com brilho normal: com brilho
    /// zero o teclado parece defeituoso quando nenhum programa o controla.
    fn gravar_inicializacao(&mut self, cor: Cor) -> Resultado<()> {
        if !self.info.capacidades.grava_inicializacao {
            return Err(ErroHw::NaoSuportado);
        }
        let agora = self.t.agora();
        if self.gravada_em.is_some_and(|t| agora.saturating_duration_since(t) < ENTRE_GRAVACOES) {
            return Err(ErroHw::Recusado("a cor acabou de ser gravada; espere alguns segundos para gravar de novo".into()));
        }
        let (Some(principal), Some(_)) = (self.ler_ajuste(PRINCIPAL)?, self.ler_ajuste(FAIXA)?) else {
            return Err(ErroHw::Falha("o teclado não informou os ajustes atuais; nada foi gravado".into()));
        };
        self.esquecer();
        self.gravada_em = Some(agora);
        let teclas = [FIXO_PRINCIPAL, 0, cor.r, cor.g, cor.b, BRILHO_PRINCIPAL, principal[6]];
        for (alvo, a, nome) in [(PRINCIPAL, teclas, "das teclas"), (FAIXA, fixo_faixa(cor), "da faixa superior")] {
            if self.ajustar(alvo, &a)? != Conferencia::Igual {
                return Err(ErroHw::Falha(format!("o teclado não confirmou a cor {nome}")));
            }
        }
        Ok(())
    }

    fn estatisticas(&mut self) -> Vec<Estatistica> {
        let Some((a, efeito)) = &self.faixa else { return Vec::new() };
        let cor = Cor::nova(a[2], a[3], a[4]);
        let texto = match a[1] {
            MULTICOLOR => efeitos::nome(*efeito).to_string(),
            _ if cor == Cor::PRETO => "Apagada".into(),
            _ => format!("{}, {}", efeitos::nome(*efeito), cor.hex()),
        };
        vec![Estatistica::nova("Faixa", texto)]
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::hid::falso::Falso;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    const AZUL: Cor = Cor::nova(0, 0, 255);

    fn interface(produto: &str, saida: usize, ids_saida: Vec<u8>) -> InterfaceHid {
        InterfaceHid { vid: 0x372E, pid: 0x103E, versao: 0x0105, serie: "S1".into(), produto: produto.into(), caps: Caps { usage_page: 0xFF60, usage: 0x61, entrada: 64, saida, ids_saida, ..Default::default() }, ..Default::default() }
    }

    fn criar(i: &InterfaceHid) -> (Teclado, Falso) {
        let f = Falso::novo(i.caps.clone());
        let Achado::Sim(m) = identificar(i) else { panic!("nao reconhecido") };
        (Teclado::novo(Box::new(f.clone()), m, i), f)
    }

    fn hero68() -> (Teclado, Falso) {
        criar(&interface("HERO 68 HE", 64, vec![9]))
    }

    fn quadro(t: &Teclado, cor: impl Fn(usize) -> Cor, faixa: Cor) -> Quadro {
        Quadro { zonas: vec![(0..t.info.zonas[0].leds.len()).map(cor).collect(), vec![faixa]] }
    }

    /// Ajustes lidos do teclado real: teclas no modo personalizado com brilho zero, e faixa vermelha fixa.
    const PRINCIPAL_REAL: Ajuste = [0x13, 0x00, 0xEE, 0x00, 0xF0, 0x00, 0x02];
    const FAIXA_REAL: Ajuste = [0x03, 0x00, 0xFF, 0x00, 0x00, 0x02, 0x01];

    fn resposta(alvo: u8, a: Ajuste) -> Vec<u8> {
        pacote(&[0x09, 0x84, alvo, 0x00, 0x01, 0x00, 0x07], &a).to_vec()
    }

    /// Teclado que guarda os ajustes, ecoa as escritas e intercala anuncios. As primeiras `perder` escritas se perdem.
    fn teclado_falso(f: &Falso, mut perder: usize) -> Arc<Mutex<BTreeMap<u8, Ajuste>>> {
        let m = Arc::new(Mutex::new(BTreeMap::from([(PRINCIPAL, PRINCIPAL_REAL), (FAIXA, FAIXA_REAL)])));
        let memoria = m.clone();
        f.estado().resposta = Some(Box::new(move |p| {
            let anuncio = [&[0x09, 0xFE][..], &[7; 62]].concat();
            match p[1] {
                ESCREVER if perder > 0 => {
                    perder -= 1;
                    vec![p.to_vec()]
                }
                ESCREVER => {
                    let mut a: Ajuste = p[7..14].try_into().unwrap();
                    if a[1] == MULTICOLOR {
                        a[2..5].fill(0x55);
                    }
                    memoria.lock().unwrap().insert(p[2], a);
                    vec![p.to_vec()]
                }
                LER => vec![anuncio, resposta(p[2], memoria.lock().unwrap()[&p[2]])],
                _ => vec![p.to_vec()],
            }
        }));
        m
    }

    fn soma(p: &[u8]) -> u8 {
        0xFF - (p.iter().map(|b| u32::from(*b)).sum::<u32>() & 0xFF) as u8
    }

    /// Refaz o caminho do teclado: junta os pacotes e devolve a cor de cada codigo.
    fn decodificar(pacotes: &[Vec<u8>]) -> (BTreeMap<u8, Cor>, usize) {
        let mut dados = Vec::new();
        for (i, p) in pacotes.iter().enumerate() {
            assert_eq!(p.len(), 64);
            assert_eq!(p[..6], [0x09, 0x08, 0x01, 0x00, pacotes.len() as u8, i as u8]);
            assert_eq!(p[63], soma(&p[..63]));
            let n = usize::from(p[6]);
            assert!(n <= 56 && (n == 56 || i + 1 == pacotes.len()));
            assert!(p[7 + n..63].iter().all(|b| *b == 0));
            dados.extend_from_slice(&p[7..7 + n]);
        }
        let (mut mapa, mut grupos, mut r) = (BTreeMap::new(), 0, dados.as_slice());
        while let [vr, vg, vb, n, resto @ ..] = r {
            let (teclas, fim) = resto.split_at(usize::from(*n));
            for t in teclas {
                assert!(mapa.insert(*t, Cor::nova(*vr, *vg, *vb)).is_none(), "tecla {t} repetida");
            }
            grupos += 1;
            r = fim;
        }
        assert!(r.is_empty());
        (mapa, grupos)
    }

    #[test]
    fn identificacao() {
        let (t, _) = hero68();
        let i = t.info();
        assert_eq!((i.id.as_str(), i.nome.as_str(), i.zonas[0].leds.len(), i.zonas[1].leds.len()), ("aula:S1", "AULA Hero 68 HE", 68, 1));
        assert!(i.capacidades.testado && i.capacidades.fps_max == 30 && i.capacidades.grava_inicializacao);
        assert!(i.zonas[0].efeitos_firmware.is_empty() && i.zonas[1].efeitos_firmware == EFEITOS_FAIXA);
        assert!(i.zonas[0].leds.iter().all(|l| (0.0..=1.0).contains(&l.x) && (0.0..=1.0).contains(&l.y)));
        let (t, _) = criar(&interface("HERO 84 HE", 64, vec![9]));
        assert!(t.info.zonas[0].leds.len() == 84 && !t.info.capacidades.testado && !t.info.capacidades.grava_inicializacao);
        assert!(matches!(identificar(&interface("2.4G Dongle", 64, vec![9])), Achado::Aviso(a) if a.contains("cabo")));
        assert!(matches!(identificar(&interface("HERO 99", 64, vec![9])), Achado::Aviso(_)));
        let mut outra = interface("HERO 68 HE", 64, vec![9]);
        outra.caminho = r"\\?\hid#vid_372e&pid_103e&mi_01&col01#x".into();
        assert_eq!(identificar(&outra), Achado::Nao);
        for m in MODELOS {
            let mut codigos: Vec<u8> = m.teclas.iter().map(|t| t.0).collect();
            codigos.sort_unstable();
            codigos.dedup();
            assert_eq!(codigos.len(), m.teclas.len());
        }
    }

    #[test]
    fn formato_vem_do_descritor() {
        let f = |saida, ids: &[u8]| formato(&Caps { saida, ids_saida: ids.to_vec(), ..Default::default() });
        assert_eq!(f(64, &[9]), Some(Formato::IdNove));
        assert_eq!(f(65, &[0]), Some(Formato::SemId));
        for (s, i) in [(33, &[9][..]), (64, &[0]), (65, &[]), (65, &[1]), (0, &[])] {
            assert_eq!(f(s, i), None);
            assert!(matches!(identificar(&interface("HERO 68 HE", s, i.to_vec())), Achado::Aviso(_)));
        }
        // Sem id numerado, o mesmo pacote ganha um zero na frente.
        let (mut t, e) = criar(&interface("HERO 68 HE", 65, vec![0]));
        let (mut t9, e9) = hero68();
        let q = quadro(&t, |_| AZUL, AZUL);
        t.aplicar(&q).unwrap();
        t9.aplicar(&q).unwrap();
        for (a, b) in e.escritas().iter().zip(e9.escritas()) {
            assert_eq!((a[0], &a[1..]), (0, b.as_slice()));
        }
    }

    #[test]
    fn cor_unica_byte_a_byte() {
        let (mut t, f) = hero68();
        let q = quadro(&t, |_| AZUL, Cor::PRETO);
        assert_eq!(t.aplicar(&q), Ok(true));
        // 4 bytes de grupo + 68 codigos = 72: um pacote cheio e um com 16.
        let mut dados = vec![0, 0, 255, 68, 1];
        dados.extend((15..=27).chain([98]).chain(28..=41).chain([99]).chain(42..=54).chain([102]).chain(55..=66).chain([74, 103]).chain(67..=73).chain([76, 75, 77]));
        assert_eq!(dados.len(), 72);
        let mut a = [&[0x09, 0x08, 0x01, 0x00, 2, 0, 56], &dados[..56]].concat();
        a.push(soma(&a));
        let mut b = [&[0x09, 0x08, 0x01, 0x00, 2, 1, 16], &dados[56..]].concat();
        b.resize(63, 0);
        b.push(soma(&b));
        assert_eq!(f.escritas(), [a, b]);
    }

    #[test]
    fn pacotes_de_ajuste_byte_a_byte() {
        let inteiro = |b: &[u8]| {
            let mut p = b.to_vec();
            p.resize(63, 0);
            p.push(soma(&p));
            p
        };
        let fixo = pacote_ajuste(FAIXA, &fixo_faixa(Cor::nova(255, 0, 0)));
        assert_eq!(fixo.to_vec(), inteiro(&[0x09, 0x04, 0x06, 0x00, 0x01, 0x00, 0x07, 0x03, 0x00, 255, 0, 0, 0x04, 0x01]));
        // 9+4+6+1+7+3+255+4+1 = 290 = 0x122; complemento de 0x22.
        assert_eq!(fixo[63], 0xDD);
        assert_eq!(pacote_ajuste(FAIXA, &[1, 7, 4, 2, 0, 4, 2]).to_vec(), inteiro(&[0x09, 0x04, 0x06, 0x00, 0x01, 0x00, 0x04, 0x01, 0x07, 4, 2, 0, 4, 2]));
        assert_eq!(pacote_leitura(PRINCIPAL).to_vec(), inteiro(&[0x09, 0x84, 0x01, 0x00, 0x01, 0x00, 0x07]));
        assert_eq!(pacote_leitura(FAIXA).to_vec(), inteiro(&[0x09, 0x84, 0x06, 0x00, 0x01, 0x00, 0x07]));
    }

    #[test]
    fn respostas_reais() {
        let principal = resposta(PRINCIPAL, PRINCIPAL_REAL);
        assert_eq!(interpretar(PRINCIPAL, &principal), Some([0x13, 0, 0xEE, 0, 0xF0, 0, 2]));
        assert_eq!(interpretar(FAIXA, &resposta(FAIXA, FAIXA_REAL)), Some([3, 0, 0xFF, 0, 0, 2, 1]));
        // Outro alvo, eco de escrita, anuncio, curta, corrompida e fora de faixa.
        assert_eq!(interpretar(FAIXA, &principal), None);
        assert_eq!(interpretar(FAIXA, &pacote_ajuste(FAIXA, &FAIXA_REAL)), None);
        assert_eq!(interpretar(FAIXA, &[0xFE; 64]), None);
        assert_eq!(interpretar(PRINCIPAL, &principal[..63]), None);
        let mut ruim = principal.clone();
        ruim[9] ^= 1;
        assert_eq!(interpretar(PRINCIPAL, &ruim), None);
        assert_eq!(interpretar(PRINCIPAL, &resposta(PRINCIPAL, [1, 0, 0, 0, 0, 21, 0])), None);
        assert_eq!(interpretar(FAIXA, &resposta(FAIXA, [1, 0, 0, 0, 0, 0, 5])), None);
    }

    #[test]
    fn efeitos_da_faixa() {
        let i = |efeito, brilho, velocidade| Iluminacao { efeito, brilho, velocidade, ..Iluminacao::fixa(Cor::nova(200, 100, 0)) };
        for (ilum, esperado) in [
            (i(TipoEfeito::Fixo, 1.0, 0.9), [3, 0, 200, 100, 0, 4, 1]),
            (i(TipoEfeito::Fixo, 0.5, 0.0), [3, 0, 100, 50, 0, 4, 1]),
            (i(TipoEfeito::Fixo, 0.0, 0.5), [3, 0, 0, 0, 0, 4, 1]),
            (i(TipoEfeito::Respiracao, 1.0, 1.0), [4, 0, 200, 100, 0, 4, 4]),
            (i(TipoEfeito::Varredura, 1.0, 0.0), [5, 0, 200, 100, 0, 4, 0]),
            (i(TipoEfeito::Varredura, 0.0, 0.5), [3, 0, 0, 0, 0, 4, 1]),
            (i(TipoEfeito::OndaArcoIris, 1.0, 0.5), [1, 7, 4, 2, 0, 4, 2]),
            (i(TipoEfeito::CicloCores, 0.5, 1.0), [2, 7, 2, 4, 0, 2, 4]),
            (i(TipoEfeito::CicloCores, 0.01, 1.0), [2, 7, 1, 4, 0, 1, 4]),
            (i(TipoEfeito::OndaArcoIris, 0.0, 0.5), [3, 0, 0, 0, 0, 4, 1]),
            (i(TipoEfeito::OndaArcoIris, f32::NAN, f32::NAN), [1, 7, 4, 2, 0, 4, 2]),
        ] {
            assert_eq!(ajuste_faixa(&ilum), Some(esperado), "{ilum:?}");
        }
        for e in EFEITOS_FAIXA {
            assert!(ajuste_faixa(&i(e, 1.0, 0.5)).is_some());
        }
        assert_eq!(ajuste_faixa(&i(TipoEfeito::Fogo, 1.0, 0.5)), None);
    }

    #[test]
    fn ate_40_cores_saem_exatas_e_68_cores_cobrem_todas_as_teclas() {
        let (mut t, f) = hero68();
        let exata = |i: usize| Cor::nova((i % 40) as u8 * 6, 0, 255 - (i % 40) as u8 * 6);
        let q = quadro(&t, exata, AZUL);
        t.aplicar(&q).unwrap();
        let (mapa, grupos) = decodificar(&f.escritas());
        assert_eq!(grupos, 40);
        for (i, tecla) in HERO68.iter().enumerate() {
            assert_eq!(mapa[&tecla.0], exata(i));
        }
        // Arco-iris com uma cor por tecla.
        let arco = |i: usize| Cor::de_hsv(i as f32 / 68.0, 1.0, 1.0);
        let q = quadro(&t, arco, AZUL);
        t.aplicar(&q).unwrap();
        let e = f.escritas();
        let (mapa, grupos) = decodificar(&e);
        assert_eq!((grupos, mapa.len(), e.len()), (40, 68, 5));
        for (i, tecla) in HERO68.iter().enumerate() {
            let (a, b) = (mapa[&tecla.0], arco(i));
            let erro = [(a.r, b.r), (a.g, b.g), (a.b, b.b)].iter().map(|(x, y)| x.abs_diff(*y)).max().unwrap();
            assert!(erro <= 24, "{}: {a:?} x {b:?}", tecla.1);
        }
    }

    #[test]
    fn fusao_poupa_a_cor_isolada() {
        // 67 tons proximos e uma tecla vermelha: ela nao pode ser diluida.
        let cores: Vec<Cor> = (0..68).map(|i| if i == 30 { Cor::nova(255, 0, 0) } else { Cor::nova(0, 100, i as u8 * 3) }).collect();
        let g = agrupar(HERO68, &cores);
        assert_eq!(g.len(), 40);
        assert!(g.iter().any(|(c, t)| *c == Cor::nova(255, 0, 0) && t == &[HERO68[30].0]));
        assert_eq!(g.iter().map(|(_, t)| t.len()).sum::<usize>(), 68);
    }

    #[test]
    fn manter_reenvia_so_as_teclas() {
        let (mut t, f) = hero68();
        assert_eq!(t.intervalo_manter(), Some(Duration::from_millis(1500)));
        f.avancar(5000);
        t.manter().unwrap();
        assert!(f.escritas().is_empty());
        for cor in [AZUL, Cor::PRETO] {
            let q = quadro(&t, |_| cor, cor);
            t.aplicar(&q).unwrap();
            let enviado = f.escritas();
            assert!(enviado.len() == 2 && enviado.iter().all(|p| p[1] == 0x08));
            f.avancar(1000);
            t.manter().unwrap();
            assert!(f.escritas().is_empty());
            // Parado por um minuto, o intervalo entre quadros nunca chega aos 3 s do teclado.
            for _ in 0..40 {
                f.avancar(1500);
                t.manter().unwrap();
                assert_eq!(f.escritas(), enviado);
            }
            assert_eq!(t.aplicar(&q), Ok(false));
        }
        t.iniciar().unwrap();
        f.avancar(5000);
        t.manter().unwrap();
        assert!(f.escritas().is_empty());
    }

    #[test]
    fn erro_ao_manter_faz_o_proximo_quadro_sair() {
        let (mut t, f) = hero68();
        let q = quadro(&t, |_| AZUL, AZUL);
        t.aplicar(&q).unwrap();
        f.avancar(1500);
        f.estado().falha = Some(ErroHw::Desconectado);
        assert_eq!(t.manter(), Err(ErroHw::Desconectado));
        assert_eq!(t.aplicar(&q), Ok(true));
    }

    #[test]
    fn aplicar_ignora_a_faixa() {
        let (mut t, f) = hero68();
        let (a, b) = (quadro(&t, |_| AZUL, AZUL), quadro(&t, |_| AZUL, Cor::BRANCO));
        assert_eq!((t.aplicar(&a), t.aplicar(&b)), (Ok(true), Ok(false)));
        for i in 0..300u32 {
            let c = Cor::nova(i as u8, (i / 256) as u8, 7);
            let q = quadro(&t, |_| c, c);
            assert_eq!(t.aplicar(&q), Ok(true));
            f.avancar(33);
        }
        assert!(f.escritas().iter().all(|p| p[1] == 0x08));
    }

    #[test]
    fn faixa_escreve_confere_e_nao_repete() {
        let (mut t, f) = hero68();
        let m = teclado_falso(&f, 0);
        let fixa = Iluminacao::fixa(AZUL);
        assert_eq!(t.aplicar_zona_firmware(1, &fixa), Ok(true));
        let ler = pacote_leitura(FAIXA).to_vec();
        assert_eq!(f.escritas(), [ler.clone(), pacote_ajuste(FAIXA, &[3, 0, 0, 0, 255, 4, 1]).to_vec(), ler.clone()]);
        assert_eq!(m.lock().unwrap()[&FAIXA], [3, 0, 0, 0, 255, 4, 1]);
        assert_eq!(t.aplicar_zona_firmware(1, &fixa), Ok(false));
        assert_eq!(t.estatisticas(), [Estatistica::nova("Faixa", "Cor fixa, #0000ff")]);
        // Multicolor: o teclado nao devolve a cor, e isso nao e erro.
        let onda = Iluminacao { efeito: TipoEfeito::OndaArcoIris, ..fixa.clone() };
        assert_eq!(t.aplicar_zona_firmware(1, &onda), Ok(true));
        assert_eq!(f.escritas().len(), 2);
        assert_eq!(t.estatisticas(), [Estatistica::nova("Faixa", efeitos::nome(TipoEfeito::OndaArcoIris))]);
        t.aplicar_zona_firmware(1, &Iluminacao::fixa(Cor::PRETO)).unwrap();
        assert_eq!(t.estatisticas(), [Estatistica::nova("Faixa", "Apagada")]);
        f.tomar();
        // Depois de ligar ou acordar, o teclado que ja esta certo so e lido: nenhuma escrita na memoria dele.
        for i in [Iluminacao::fixa(Cor::PRETO), onda] {
            t.aplicar_zona_firmware(1, &i).unwrap();
            f.tomar();
            t.iniciar().unwrap();
            assert!(t.estatisticas().is_empty());
            assert_eq!(t.aplicar_zona_firmware(1, &i), Ok(false));
            assert_eq!(f.escritas(), std::slice::from_ref(&ler));
            assert!(!t.estatisticas().is_empty());
        }
        // Mesma cor com outro brilho nao serve.
        t.iniciar().unwrap();
        m.lock().unwrap().insert(FAIXA, [3, 0, 0, 0, 255, 2, 1]);
        assert_eq!(t.aplicar_zona_firmware(1, &fixa), Ok(true));
        f.tomar();
        assert_eq!(t.aplicar_zona_firmware(0, &fixa), Err(ErroHw::NaoSuportado));
        assert_eq!(t.aplicar_zona_firmware(1, &Iluminacao { efeito: TipoEfeito::Fogo, ..fixa }), Err(ErroHw::NaoSuportado));
        assert!(f.escritas().is_empty());
    }

    #[test]
    fn faixa_que_nao_aceita_e_reenviada_uma_vez() {
        let fixa = Iluminacao::fixa(AZUL);
        let comandos = |f: &Falso| f.escritas().iter().map(|p| p[1]).collect::<Vec<_>>();
        // Perde a primeira escrita: a segunda resolve.
        let (mut t, f) = hero68();
        teclado_falso(&f, 1);
        assert_eq!(t.aplicar_zona_firmware(1, &fixa), Ok(true));
        assert_eq!(comandos(&f), [0x84, 0x04, 0x84, 0x04, 0x84]);
        // Perde as duas: erro, mas o mesmo pedido pode ser tentado de novo.
        let (mut t, f) = hero68();
        teclado_falso(&f, 2);
        assert!(matches!(t.aplicar_zona_firmware(1, &fixa), Err(ErroHw::Falha(_))));
        assert!(t.estatisticas().is_empty());
        f.tomar();
        assert_eq!(t.aplicar_zona_firmware(1, &fixa), Ok(true));
        // Sem resposta a leitura: aceita, sem insistir e sem demorar.
        let (mut t, f) = hero68();
        let inicio = f.agora();
        assert_eq!(t.aplicar_zona_firmware(1, &fixa), Ok(true));
        assert_eq!(comandos(&f), [0x84, 0x04, 0x84]);
        assert!(f.agora() - inicio < Duration::from_millis(800));
        assert_eq!(t.aplicar_zona_firmware(1, &fixa), Ok(false));
    }

    #[test]
    fn faixa_muda_a_cada_escolha_e_so_um_defeito_e_barrado() {
        let (mut t, f) = hero68();
        let m = teclado_falso(&f, 0);
        let cor = |n: usize| Cor::nova(n as u8, 1, 2);
        for n in 0..MAX_AJUSTES {
            assert_eq!(t.aplicar_zona_firmware(1, &Iluminacao::fixa(cor(n))), Ok(true));
            assert_eq!(m.lock().unwrap()[&FAIXA][2], n as u8);
            f.avancar(1000);
        }
        f.tomar();
        t.iniciar().unwrap();
        assert!(matches!(t.aplicar_zona_firmware(1, &Iluminacao::fixa(AZUL)), Err(ErroHw::Recusado(_))));
        assert_eq!(f.escritas(), [pacote_leitura(FAIXA).to_vec()]);
        // As teclas nao dependem desse limite, e ele passa com o tempo.
        let q = quadro(&t, |_| AZUL, AZUL);
        assert_eq!(t.aplicar(&q), Ok(true));
        f.avancar(600_000);
        assert_eq!(t.aplicar_zona_firmware(1, &Iluminacao::fixa(AZUL)), Ok(true));
    }

    #[test]
    fn grava_a_cor_de_inicio() {
        for (n, cor) in [AZUL, Cor::PRETO].into_iter().enumerate() {
            let (mut t, f) = hero68();
            let m = teclado_falso(&f, n);
            t.gravar_inicializacao(cor).unwrap();
            let (teclas, faixa) = ([1, 0, 0, 0, cor.b, 20, 2], [3, 0, 0, 0, cor.b, 4, 1]);
            assert_eq!(*m.lock().unwrap(), BTreeMap::from([(PRINCIPAL, teclas), (FAIXA, faixa)]));
            let [ler_p, ler_f] = [PRINCIPAL, FAIXA].map(|a| pacote_leitura(a).to_vec());
            let mut esperado = vec![ler_p.clone(), ler_f.clone()];
            // Na segunda volta, o teclado perde a primeira escrita.
            for _ in 0..=n {
                esperado.extend([pacote_ajuste(PRINCIPAL, &teclas).to_vec(), ler_p.clone()]);
            }
            esperado.extend([pacote_ajuste(FAIXA, &faixa).to_vec(), ler_f]);
            assert_eq!(f.escritas(), esperado);
            assert!(matches!(t.gravar_inicializacao(cor), Err(ErroHw::Recusado(_))));
            assert!(f.escritas().is_empty());
            f.avancar(10_000);
            t.gravar_inicializacao(cor).unwrap();
        }
    }

    #[test]
    fn nao_grava_sem_ler_antes_e_avisa_se_nao_confirmar() {
        let escreveu = |f: &Falso| f.escritas().iter().any(|p| p[1] == ESCREVER);
        // Mudo, so com anuncios, ou com ajustes fora de faixa.
        for respostas in [vec![], vec![vec![0xFE; 64]], vec![resposta(PRINCIPAL, [1, 0, 0, 0, 0, 99, 2]), resposta(FAIXA, FAIXA_REAL)], vec![resposta(PRINCIPAL, PRINCIPAL_REAL)]] {
            let (mut t, f) = hero68();
            f.estado().resposta = Some(Box::new(move |_| respostas.clone()));
            assert!(matches!(t.gravar_inicializacao(AZUL), Err(ErroHw::Falha(_))));
            assert!(!escreveu(&f));
        }
        let (mut t, f) = hero68();
        teclado_falso(&f, 99);
        assert!(matches!(t.gravar_inicializacao(AZUL), Err(ErroHw::Falha(m)) if m.contains("teclas")));
        // Nao passa para a faixa depois da primeira falha.
        assert!(f.escritas().iter().all(|p| p[1..3] != [ESCREVER, FAIXA]));
        let (mut t, f) = criar(&interface("HERO 84 HE", 64, vec![9]));
        teclado_falso(&f, 0);
        assert_eq!(t.gravar_inicializacao(AZUL), Err(ErroHw::NaoSuportado));
        assert!(f.escritas().is_empty());
    }

    #[test]
    fn so_comandos_permitidos_saem_e_o_efeito_salvo_so_muda_ao_gravar() {
        let (mut t, f) = hero68();
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                if !PERMITIDOS.contains(&[a, b]) {
                    assert!(matches!(t.enviar(&pacote(&[0x09, a, b], &[])), Err(ErroHw::Recusado(_))));
                }
            }
        }
        assert!(t.enviar(&pacote(&[0x06, 0x08, 0x01], &[])).is_err());
        assert!(f.tomar().is_empty());

        let m = teclado_falso(&f, 1);
        for e in EFEITOS_FAIXA {
            t.iniciar().unwrap();
            let q = quadro(&t, |i| Cor::nova(i as u8, 0, 0), AZUL);
            t.aplicar(&q).unwrap();
            t.aplicar_zona_firmware(1, &Iluminacao { efeito: e, ..Iluminacao::fixa(AZUL) }).unwrap();
            f.avancar(1500);
            t.manter().unwrap();
            t.estatisticas();
        }
        assert!(f.escritas().iter().all(|p| matches!(p[..3], [9, 0x08, 0x01] | [9, 0x04, 0x06] | [9, 0x84, 0x06])));
        assert_eq!(m.lock().unwrap()[&PRINCIPAL], PRINCIPAL_REAL);
    }

    #[test]
    fn recusa_quadro_errado_e_recomeca_depois_de_erro() {
        let (mut t, f) = hero68();
        assert!(t.aplicar(&Quadro::default()).is_err());
        f.estado().falha = Some(ErroHw::Desconectado);
        let q = quadro(&t, |_| AZUL, AZUL);
        assert_eq!(t.aplicar(&q), Err(ErroHw::Desconectado));
        assert_eq!(t.aplicar(&q), Ok(true));
        f.estado().falha = Some(ErroHw::Desconectado);
        assert_eq!(t.aplicar_zona_firmware(1, &Iluminacao::fixa(AZUL)), Err(ErroHw::Desconectado));
        assert_eq!(t.aplicar_zona_firmware(1, &Iluminacao::fixa(AZUL)), Ok(true));
        assert_eq!(t.aplicar_firmware(&[]), Err(ErroHw::NaoSuportado));
    }

    #[test]
    fn leitura_tambem_funciona_sem_id_de_relatorio() {
        let (mut t, f) = criar(&interface("HERO 68 HE", 65, vec![0]));
        f.estado().resposta = Some(Box::new(|p| match p[2..4] {
            [LER, alvo] => vec![[vec![0], resposta(alvo, if alvo == FAIXA { FAIXA_REAL } else { PRINCIPAL_REAL })].concat()],
            _ => vec![],
        }));
        assert_eq!(t.ler_ajuste(PRINCIPAL), Ok(Some(PRINCIPAL_REAL)));
        assert_eq!(t.ler_ajuste(FAIXA), Ok(Some(FAIXA_REAL)));
    }
}
