//! A tela de atualizacao: uma janela pequena, sem bordas, com o logotipo, uma frase e a barra de progresso. E Win32 puro,
//! pintada como a bandeja, para aparecer na hora e custar quase nada; a interface (OpenGL) so nasce depois dela.
//! As decisoes ficam em `atualizador.rs`.
use crate::atualizador::{Leitura, Maquina, Ordem, Origem, Tela as Fase};
use crate::barra::{DefSubclassProc, SetWindowSubclass};
use crate::comunicacao::Servico;
use crate::menu::{Cores, Fonte, Pintar, Quadro};
use crate::pintura::{Area, Rgb};
use crate::simulacao::{Cena, Simulacao};
use crate::win::{self, largo};
use crate::{bandeja, logo, tema};
use matiz_nucleo::cliente::Cliente;
use matiz_nucleo::{Cor, Pedido, Resposta};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASSE: &str = "MatizAtualizacao";
const LARGURA: f32 = 300.0;
const ALTURA: f32 = 340.0;
/// Onde comeca a lista de novidades, e a margem dos lados.
const LISTA: f32 = 320.0;
const MARGEM: f32 = 28.0;
const MAX_LISTA: f32 = 180.0;
const RELOGIO: usize = 1;
const QUADRO_MS: u32 = 33;
/// Sem animacao, so se confere se algo mudou.
const PARADO_MS: u32 = 150;
/// A resposta costuma vir antes disto, e ai nem vale a pena mostrar uma janela.
const SEM_JANELA: Duration = Duration::from_millis(180);
/// Uma vez na tela, nao pisca.
const MINIMO_NA_TELA: Duration = Duration::from_millis(700);
const CONSULTA: Duration = Duration::from_millis(250);
const MOUSE_SAIU: u32 = 0x02A3;
const DPI_MUDOU: u32 = 0x02E0;
const VOLTA_SOZINHO: &str = "O Matiz fecha e volta sozinho. As luzes podem apagar por alguns segundos.";
const JA_TERMINA: &str = "Já está terminando. O Matiz abre sozinho em seguida.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Destino {
    /// Segue para a janela principal. `atualizado` so acontece na previa, que nao tem instalador.
    Abrir { atualizado: bool },
    /// O instalador pediu para fechar.
    Encerrar,
}

enum Recado {
    Leitura(Leitura),
    Recusado(String),
}

#[link(name = "user32")]
extern "system" {
    fn SetProcessDpiAwarenessContext(contexto: isize) -> i32;
    fn GetDpiForSystem() -> u32;
}

// ---------------------------------------------------------------- conversa com o servico

/// Pergunta a situacao quatro vezes por segundo enquanto a telinha existir. Termina quando ela solta o canal.
fn vigiar(previa: Option<Cena>) -> (Sender<Pedido>, Receiver<Recado>) {
    let (pedir, pedidos) = channel::<Pedido>();
    let (contar, recados) = channel();
    let _ = std::thread::Builder::new().name("atualizacao".into()).stack_size(256 * 1024).spawn(move || {
        let mut servico: Option<Box<dyn Servico>> = None;
        let mut pendente: Option<Pedido> = None;
        loop {
            if servico.is_none() {
                servico = match previa {
                    Some(cena) => Some(Box::new(Simulacao::nova(cena))),
                    None => Cliente::conectar(Duration::from_millis(400)).ok().map(|c| Box::new(c) as Box<dyn Servico>),
                };
            }
            let recado = conversar(&mut servico, &mut pendente);
            for r in recado {
                if contar.send(r).is_err() {
                    return;
                }
            }
            match pedidos.recv_timeout(CONSULTA) {
                Ok(p) => pendente = Some(p),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    (pedir, recados)
}

fn conversar(servico: &mut Option<Box<dyn Servico>>, pendente: &mut Option<Pedido>) -> Vec<Recado> {
    let mut v = Vec::new();
    let Some(s) = servico else { return vec![Recado::Leitura(None)] };
    if let Some(p) = pendente.clone() {
        match s.pedir(&p) {
            Ok(r) => {
                *pendente = None;
                // Nao conseguir procurar aparece na propria situacao; so a recusa de instalar precisa ser dita aqui.
                if let (Resposta::Erro(m), Pedido::InstalarAtualizacao) = (r, p) {
                    v.push(Recado::Recusado(m));
                }
            }
            Err(_) => {
                *servico = None;
                return vec![Recado::Leitura(None)];
            }
        }
    }
    match s.pedir(&Pedido::Baterias) {
        Ok(Resposta::Baterias { preferencias, atualizacao, .. }) => v.push(Recado::Leitura(Some((preferencias.atualizacoes, atualizacao)))),
        Ok(_) => v.push(Recado::Leitura(None)),
        Err(_) => {
            *servico = None;
            v.push(Recado::Leitura(None));
        }
    }
    v
}

// ---------------------------------------------------------------- desenho

#[derive(Clone, Copy)]
struct Paleta {
    fundo: Rgb,
    texto: Rgb,
    fraco: Rgb,
    linha: Rgb,
    controle: Rgb,
    contraste: bool,
}

impl Paleta {
    fn do_windows() -> Self {
        if win::alto_contraste() {
            let c = Cores::do_windows();
            return Self { fundo: c.fundo, texto: c.texto, fraco: c.texto, linha: c.texto, controle: c.fundo, contraste: true };
        }
        Self::normal()
    }

    fn normal() -> Self {
        let c = |c: eframe::egui::Color32| [c.r(), c.g(), c.b()];
        Self { fundo: c(tema::FUNDO), texto: c(tema::TEXTO), fraco: c(tema::TEXTO_2), linha: c(tema::LINHA_FORTE), controle: c(tema::CONTROLE), contraste: false }
    }
}

struct Fontes {
    titulo: Fonte,
    normal: Fonte,
    pequena: Fonte,
    botao: Fonte,
}

impl Fontes {
    fn novas(escala: f32) -> Self {
        Self { titulo: Fonte::nova("Segoe UI Semibold", 16.0, escala), normal: Fonte::nova("Segoe UI", 13.0, escala), pequena: Fonte::nova("Segoe UI", 12.0, escala), botao: Fonte::nova("Segoe UI Semibold", 13.0, escala) }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Progresso {
    Nenhum,
    /// Faixa que passeia; posicao de 0 a 1.
    Indefinido(f32),
    Parte(f32),
}

/// Tudo que aparece em um quadro.
#[derive(Clone, PartialEq, Debug)]
struct Vista {
    titulo: String,
    linha: String,
    progresso: Progresso,
    esquerda: String,
    direita: String,
    /// Onde esta o ponto do logotipo, em voltas.
    giro: f32,
    erro: bool,
}

impl Vista {
    fn mesmos_textos(&self, o: &Self) -> bool {
        (&self.titulo, &self.linha, &self.esquerda, &self.direita, self.erro) == (&o.titulo, &o.linha, &o.esquerda, &o.direita, o.erro) && (self.progresso == Progresso::Nenhum) == (o.progresso == Progresso::Nenhum)
    }
}

fn mega(b: u64) -> String {
    format!("{:.1}", b as f64 / 1_048_576.0).replace('.', ",")
}

fn vista(fase: &Fase, origem: Origem, t: f32, mostrado: f32, avisar: bool, parado: bool) -> Vista {
    let passeio = if parado { Progresso::Nenhum } else { Progresso::Indefinido((t / 1.5).fract()) };
    let mut v = Vista { titulo: String::new(), linha: String::new(), progresso: passeio, esquerda: String::new(), direita: String::new(), giro: if parado { logo::MATIZ_PADRAO } else { (t * 0.30 + logo::MATIZ_PADRAO).fract() }, erro: false };
    match fase {
        Fase::Procurando => v.titulo = "Procurando atualizações…".into(),
        Fase::Preparando { versao } => (v.titulo, v.linha) = (format!("Preparando a versão {versao}…"), VOLTA_SOZINHO.into()),
        Fase::Baixando { versao, recebidos, total } => {
            (v.titulo, v.linha) = (format!("Baixando atualização {versao}"), VOLTA_SOZINHO.into());
            if *total > 0 {
                v.progresso = Progresso::Parte(mostrado);
                v.esquerda = format!("{}%", (mostrado * 100.0).round() as u32);
                v.direita = format!("{} de {} MB", mega(*recebidos), mega(*total));
            }
        }
        Fase::Instalando { .. } => (v.titulo, v.linha) = ("Instalando…".into(), VOLTA_SOZINHO.into()),
        Fase::Falhou { texto, versao } => {
            v.titulo = if versao.is_some() { "A atualização não terminou" } else { "Não deu para procurar" }.into();
            (v.linha, v.progresso, v.erro, v.giro) = (texto.clone(), Progresso::Nenhum, true, logo::MATIZ_PADRAO);
        }
    }
    if avisar {
        v.linha = if origem == Origem::Clique { VOLTA_SOZINHO } else { JA_TERMINA }.into();
    }
    v
}

/// Escreve e devolve a altura usada. Com `so_medir`, nada aparece.
fn escrever(q: &Quadro, fonte: &Fonte, texto: &str, cor: Rgb, r: RECT, modo: u32, so_medir: bool) -> i32 {
    // Um Vec vazio aponta para lugar nenhum, e o DrawTextW le o ponteiro mesmo com tamanho zero.
    if texto.is_empty() {
        return 0;
    }
    let t: Vec<u16> = texto.encode_utf16().collect();
    let mut r = r;
    // SAFETY: DC e fonte validos; o texto vai com o tamanho exato e o retangulo e uma copia local.
    unsafe {
        let antes = SelectObject(q.dc, fonte.0);
        SetTextColor(q.dc, u32::from_le_bytes([cor[0], cor[1], cor[2], 0]));
        let a = DrawTextW(q.dc, t.as_ptr(), t.len() as i32, &mut r, modo | DT_NOPREFIX | if so_medir { DT_CALCRECT } else { 0 });
        SelectObject(q.dc, antes);
        a
    }
}

struct Lista {
    itens: Vec<String>,
    alturas: Vec<i32>,
    altura: i32,
}

/// Novidades que cabem; o resto vira uma linha so.
fn medir_lista(q: &Quadro, f: &Fontes, escala: f32, novidades: &[String]) -> Lista {
    let px = |v: f32| (v * escala).round() as i32;
    let largura = px(LARGURA - 2.0 * MARGEM - 14.0);
    let medir = |t: &str| escrever(q, &f.normal, t, [0; 3], RECT { left: 0, top: 0, right: largura, bottom: 0 }, DT_WORDBREAK, true);
    let (mut itens, mut alturas, mut altura) = (Vec::new(), Vec::new(), 0);
    for (k, n) in novidades.iter().enumerate() {
        let a = medir(n);
        if k > 0 && altura + a > px(MAX_LISTA) {
            let faltam = novidades.len() - k;
            let resto = if faltam == 1 { "E mais uma mudança.".to_string() } else { format!("E mais {faltam} mudanças.") };
            let a = medir(&resto);
            itens.push(resto);
            alturas.push(a);
            altura += a + px(7.0);
            break;
        }
        itens.push(n.clone());
        alturas.push(a);
        altura += a + px(7.0);
    }
    Lista { itens, alturas, altura }
}

fn tamanho(escala: f32, lista: &Lista) -> (i32, i32) {
    let px = |v: f32| (v * escala).round() as i32;
    (px(LARGURA), if lista.itens.is_empty() { px(ALTURA) } else { px(LISTA + 34.0) + lista.altura + px(16.0) })
}

/// O logotipo e o brilho em volta dele, prontos para girar.
struct Giro {
    logo: logo::Animado,
    /// Forca do brilho em cada pixel do quadrado que o contem, de 0 a 255.
    brilho: Vec<u8>,
    alcance: i32,
}

impl Giro {
    fn novo(lado: i32) -> Self {
        // Para antes do titulo: assim so este quadrado precisa ser repintado a cada quadro.
        let alcance = (lado as f32 * 0.70) as i32;
        let n = alcance * 2;
        let forca = |k: i32| {
            let (x, y) = ((k % n - alcance) as f32 + 0.5, (k / n - alcance) as f32 + 0.5);
            ((1.0 - x.hypot(y) / alcance as f32).max(0.0).powi(2) * 0.26 * 255.0) as u8
        };
        Self { logo: logo::Animado::novo(lado.max(1) as usize), brilho: (0..n * n).map(forca).collect(), alcance }
    }
}

/// Limpa o quadrado do logotipo e o pinta com o ponto em `giro`.
fn desenhar_logo(q: &mut Quadro, g: &Giro, (cx, cy): (i32, i32), giro: f32, fundo: Rgb, brilho: bool) {
    let cor = Cor::de_hsv(giro, 0.7, 1.0);
    let (largura, altura) = (q.largura as i32, q.altura as i32);
    let t = q.tela();
    let base = [fundo[2], fundo[1], fundo[0]];
    let luz = [cor.b, cor.g, cor.r];
    for y in (cy - g.alcance).max(0)..(cy + g.alcance).min(altura) {
        let linha = (y - cy + g.alcance) * g.alcance * 2;
        for x in (cx - g.alcance).max(0)..(cx + g.alcance).min(largura) {
            let f = if brilho { u32::from(g.brilho[(linha + x - cx + g.alcance) as usize]) } else { 0 };
            let p = &mut t.pixels[(y * largura + x) as usize];
            for c in 0..3 {
                p[c] = (u32::from(base[c]) + u32::from(luz[c]) * f / 255).min(255) as u8;
            }
        }
    }
    let lado = g.logo.lado() as i32;
    g.logo.girar(giro, |k, cor, f| {
        let (x, y) = (cx - lado / 2 + k as i32 % lado, cy - lado / 2 + k as i32 / lado);
        if (0..largura).contains(&x) && (0..altura).contains(&y) {
            let p = &mut t.pixels[(y * largura + x) as usize];
            let a = (f * 255.0) as u32;
            for (c, v) in [cor[2], cor[1], cor[0]].into_iter().enumerate() {
                p[c] = ((u32::from(v) * a + u32::from(p[c]) * (255 - a)) / 255) as u8;
            }
        }
    });
}

/// Centro do logotipo e lado dele, em unidades logicas. Menor quando ha um erro a explicar.
fn lugar_do_logo(erro: bool) -> (f32, f32) {
    if erro { (72.0, 76.0) } else { (106.0, 108.0) }
}

fn trilho(escala: f32, largura: i32) -> Area {
    let px = |v: f32| (v * escala).round();
    Area::nova(px(48.0), px(268.0), largura as f32 - 2.0 * px(48.0), px(6.0))
}

fn desenhar_barra(q: &mut Quadro, p: Paleta, escala: f32, v: &Vista) {
    let r = trilho(escala, q.largura as i32);
    if v.progresso == Progresso::Nenhum {
        return;
    }
    let cheia = if p.contraste {
        p.texto
    } else {
        // A barra acompanha o ponto do logotipo.
        let c = Cor::de_hsv(v.giro, 0.72, 1.0);
        [c.r, c.g, c.b]
    };
    let raio = r.a / 2.0;
    q.tela().caixa(Area::nova(r.x - 1.0, r.y - 1.0, r.l + 2.0, r.a + 2.0), 0.0, p.fundo);
    q.tela().caixa(r, raio, p.controle);
    if p.contraste {
        q.tela().contorno(r, raio, 1.0, p.texto);
    }
    let (x0, x1) = match v.progresso {
        Progresso::Parte(f) => (0.0, f.clamp(0.0, 1.0)),
        Progresso::Indefinido(t) => {
            // Entra por um lado e sai pelo outro, desacelerando nas pontas.
            let s = t * t * (3.0 - 2.0 * t);
            ((s * 1.36 - 0.36).max(0.0), (s * 1.36).min(1.0))
        }
        Progresso::Nenhum => (0.0, 0.0),
    };
    let largura = (x1 - x0) * r.l;
    if largura > 0.5 {
        let largura = largura.max(r.a);
        q.tela().caixa(Area::nova((r.x + x0 * r.l).min(r.x + r.l - largura), r.y, largura, r.a), raio, cheia);
    }
}

/// So o que se mexe: o logotipo e a barra. Os textos ficam como estao.
fn desenhar_movel(q: &mut Quadro, g: &Giro, p: Paleta, escala: f32, v: &Vista) {
    let meio = (q.largura as i32 / 2, (lugar_do_logo(v.erro).0 * escala).round() as i32);
    desenhar_logo(q, g, meio, v.giro, p.fundo, !v.erro && !p.contraste);
    desenhar_barra(q, p, escala, v);
}
fn desenhar(q: &mut Quadro, f: &Fontes, g: &Giro, p: Paleta, escala: f32, v: &Vista, (versao, lista): (&str, &Lista)) {
    let px = |v: f32| (v * escala).round() as i32;
    let (l, centro) = (q.largura as i32, DT_CENTER | DT_WORDBREAK);
    q.tela().limpar(p.fundo);
    desenhar_movel(q, g, p, escala, v);
    let m = px(MARGEM);
    let topo = px(if v.erro { 132.0 } else { 184.0 });
    let a = escrever(q, &f.titulo, &v.titulo, p.texto, RECT { left: px(12.0), top: topo, right: l - px(12.0), bottom: topo + px(48.0) }, centro, false);
    let y = topo + a + px(6.0);
    escrever(q, &f.normal, &v.linha, p.fraco, RECT { left: m, top: y, right: l - m, bottom: y + px(if v.erro { 110.0 } else { 40.0 }) }, centro | DT_END_ELLIPSIS | DT_EDITCONTROL, false);

    let trilho = trilho(escala, l);
    let r = RECT { left: trilho.x as i32, top: px(281.0), right: (trilho.x + trilho.l) as i32, bottom: px(300.0) };
    escrever(q, &f.pequena, &v.esquerda, p.texto, r, DT_LEFT | DT_SINGLELINE, false);
    escrever(q, &f.pequena, &v.direita, p.fraco, r, DT_RIGHT | DT_SINGLELINE, false);

    if !lista.itens.is_empty() && !v.erro {
        q.tela().caixa(Area::nova(m as f32, px(LISTA - 10.0) as f32, (l - 2 * m) as f32, escala.round().max(1.0)), 0.0, p.linha);
        let mut y = px(LISTA + 4.0);
        escrever(q, &f.botao, &format!("O que muda na {versao}"), p.texto, RECT { left: m, top: y, right: l - m, bottom: y + px(20.0) }, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS, false);
        y += px(26.0);
        for (t, a) in lista.itens.iter().zip(&lista.alturas) {
            q.tela().disco((m + px(3.0)) as f32, (y + px(9.0)) as f32, 2.2 * escala, p.fraco);
            escrever(q, &f.normal, t, p.fraco, RECT { left: m + px(14.0), top: y, right: l - m, bottom: y + a }, DT_LEFT | DT_WORDBREAK, false);
            y += a + px(7.0);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct EstadoDoBotao {
    sobre: bool,
    apertado: bool,
    foco: bool,
}

fn misturar(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t) as u8)
}

fn desenhar_botao(q: &mut Quadro, f: &Fontes, p: Paleta, escala: f32, texto: &str, principal: bool, e: EstadoDoBotao) {
    let (l, a) = (q.largura as f32, q.altura as f32);
    q.tela().limpar(p.fundo);
    let dentro = Area::nova(0.0, 0.0, l, a).encolher(3.0 * escala);
    let base = if principal && !p.contraste { p.texto } else { p.controle };
    let cor = misturar(base, if principal { p.fundo } else { p.texto }, if e.apertado { 0.18 } else if e.sobre { 0.09 } else { 0.0 });
    let raio = 6.0 * escala;
    q.tela().caixa(dentro, raio, cor);
    if !principal || p.contraste {
        q.tela().contorno(dentro, raio, escala.max(1.0), p.linha);
    }
    if e.foco {
        q.tela().contorno(Area::nova(0.0, 0.0, l, a).encolher(0.5 * escala), raio + 2.0 * escala, 1.6 * escala, p.texto);
    }
    let letra = if principal && !p.contraste { p.fundo } else { p.texto };
    escrever(q, &f.botao, texto, letra, RECT { left: 0, top: 0, right: l as i32, bottom: a as i32 }, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS, false);
}

/// Retangulo do botao `k` (0 = principal, embaixo e a direita) na janela.
fn lugar_do_botao(k: usize, escala: f32, altura: i32) -> RECT {
    let px = |v: f32| (v * escala).round() as i32;
    let (l, a) = (px(124.0), px(40.0));
    let vao = px(4.0);
    let esquerda = (px(LARGURA) - 2 * l - vao) / 2;
    let x = esquerda + if k == 0 { l + vao } else { 0 };
    let y = altura - a - px(22.0);
    RECT { left: x, top: y, right: x + l, bottom: y + a }
}

fn rotulos(ja_aberto: bool) -> [&'static str; 2] {
    [if ja_aberto { "Voltar ao Matiz" } else { "Abrir o Matiz" }, "Tentar de novo"]
}

// ---------------------------------------------------------------- janela

struct Janela {
    hwnd: HWND,
    dona: HWND,
    origem: Origem,
    previa: bool,
    maquina: Maquina,
    pedir: Sender<Pedido>,
    recados: Receiver<Recado>,
    fontes: Fontes,
    paleta: Paleta,
    escala: f32,
    quadro: Quadro,
    giro: Giro,
    lista: Lista,
    versao: String,
    botoes: [HWND; 2],
    sobre: Option<usize>,
    inicio: Instant,
    /// Progresso desenhado: corre atras do de verdade, sem pulos.
    mostrado: f32,
    avisar_ate: Option<Instant>,
    pintado: Option<Vista>,
    dito: String,
    parado: bool,
    sair: bool,
    /// A bandeja ja sabe que a instalacao comecou.
    bandeja_sabe: bool,
}

thread_local! {
    static JANELA: RefCell<Option<Janela>> = const { RefCell::new(None) };
    static DESTINO: Cell<Option<Destino>> = const { Cell::new(None) };
}

/// Emprestimos curtos: nenhuma chamada que devolva mensagens acontece aqui dentro.
fn com<R>(f: impl FnOnce(&mut Janela) -> R) -> Option<R> {
    JANELA.with(|j| j.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn aberta() -> bool {
    JANELA.with(|j| j.try_borrow().map_or(true, |j| j.is_some()))
}

/// Ao abrir o Matiz, antes de existir qualquer outra janela. Volta quando for hora de seguir.
pub fn executar(origem: Origem, previa: Option<Cena>) -> Destino {
    // SAFETY: vale para o processo todo e so a primeira chamada conta; a interface pede o mesmo depois.
    unsafe { SetProcessDpiAwarenessContext(-4) };
    let (pedir, recados) = vigiar(previa);
    let mut maquina = Maquina::nova(Instant::now());
    let limite = Instant::now() + SEM_JANELA;
    while maquina.tela == Fase::Procurando {
        let Ok(r) = recados.recv_timeout(limite.saturating_duration_since(Instant::now())) else { break };
        match tratar(&mut maquina, origem, r) {
            Some(Ordem::Abrir) => return Destino::Abrir { atualizado: false },
            Some(Ordem::Pedir(p)) => {
                let _ = pedir.send(p);
            }
            None => {}
        }
    }
    if !criar(null_mut(), origem, previa.is_some(), maquina, pedir, recados) {
        return Destino::Abrir { atualizado: false };
    }
    let mut m = MSG::default();
    // SAFETY: laco de mensagens comum desta thread; acaba quando a janela escolhe o destino.
    unsafe {
        while DESTINO.get().is_none() && GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    DESTINO.take().unwrap_or(Destino::Encerrar)
}

/// Com o Matiz aberto: por cima dele, e o laco de mensagens da interface serve as duas.
pub fn por_clique(dona: HWND, previa: Option<Cena>) {
    if aberta() {
        return;
    }
    let (pedir, recados) = vigiar(previa);
    let mut maquina = Maquina::nova(Instant::now());
    // As novidades fazem parte do tamanho da janela: a primeira resposta vale a espera curta.
    if let Ok(r) = recados.recv_timeout(Duration::from_millis(400)) {
        if let Some(Ordem::Pedir(p)) = tratar(&mut maquina, Origem::Clique, r) {
            let _ = pedir.send(p);
        }
    }
    criar(dona, Origem::Clique, previa.is_some(), maquina, pedir, recados);
}

fn tratar(m: &mut Maquina, origem: Origem, r: Recado) -> Option<Ordem> {
    match r {
        Recado::Leitura(l) => m.ler(origem, l, Instant::now()),
        Recado::Recusado(t) => m.recusado(origem, &t),
    }
}

fn criar(dona: HWND, origem: Origem, previa: bool, maquina: Maquina, pedir: Sender<Pedido>, recados: Receiver<Recado>) -> bool {
    const SOMBRA: u32 = 0x0002_0000;
    let (classe, nome) = (largo(CLASSE), largo("Matiz"));
    // SAFETY: registro e consultas simples desta thread.
    let (modulo, dpi, perto) = unsafe {
        let modulo = GetModuleHandleW(null());
        let c = WNDCLASSW { style: SOMBRA, lpfnWndProc: Some(mensagem), hInstance: modulo, lpszClassName: classe.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_ARROW), ..Default::default() };
        RegisterClassW(&c);
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        let monitor = if dona.is_null() { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) } else { MonitorFromWindow(dona, MONITOR_DEFAULTTONEAREST) };
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(monitor, &mut m);
        let mut r = m.rcWork;
        if !dona.is_null() {
            GetWindowRect(dona, &mut r);
        }
        (modulo, if dona.is_null() { GetDpiForSystem() } else { win::dpi(dona) }, r)
    };
    let versao = match &maquina.tela {
        Fase::Preparando { versao } | Fase::Baixando { versao, .. } => versao.clone(),
        _ => String::new(),
    };
    let novidades = if origem == Origem::Clique { maquina.novidades.clone() } else { Vec::new() };
    let Some(medida) = Medida::nova(dpi, &novidades) else { return false };
    let (l, a) = medida.tamanho;
    let (x, y) = (perto.left + (perto.right - perto.left - l) / 2, perto.top + (perto.bottom - perto.top - a) / 2);
    // WS_SYSMENU da o "Fechar" da barra de tarefas, que passa pela mesma explicacao do Esc.
    // SAFETY: textos terminados em zero; a dona, quando ha, e da mesma thread.
    let hwnd = unsafe { CreateWindowExW(if dona.is_null() { WS_EX_APPWINDOW } else { 0 }, classe.as_ptr(), nome.as_ptr(), WS_POPUP | WS_SYSMENU | WS_CLIPCHILDREN, x, y, l, a, dona, null_mut(), modulo, null()) };
    if hwnd.is_null() {
        return false;
    }
    let parado = win::animacoes_desligadas();
    let botoes = [0usize, 1].map(|k| {
        let (tipo, texto) = (largo("BUTTON"), largo(rotulos(!dona.is_null())[k]));
        let r = lugar_do_botao(k, medida.escala, a);
        // SAFETY: botao comum do Windows, filho desta janela; o leitor de tela o le sozinho.
        unsafe {
            let b = CreateWindowExW(0, tipo.as_ptr(), texto.as_ptr(), WS_CHILD | WS_TABSTOP | BS_OWNERDRAW as u32, r.left, r.top, r.right - r.left, r.bottom - r.top, hwnd, (k + 1) as HMENU, modulo, null());
            SetWindowSubclass(b, Some(no_botao), 1, k);
            b
        }
    });
    let (pequeno, grande) = (bandeja::icone_do_matiz(32), bandeja::icone_do_matiz(64));
    let paleta = Paleta::do_windows();
    win::moldura_da_telinha(hwnd, paleta.linha);
    DESTINO.set(None);
    JANELA.with_borrow_mut(|j| {
        *j = Some(Janela {
            hwnd,
            dona,
            origem,
            previa,
            maquina,
            pedir,
            recados,
            fontes: medida.fontes,
            paleta,
            escala: medida.escala,
            quadro: medida.quadro,
            giro: Giro::novo((lugar_do_logo(false).1 * medida.escala).round() as i32),
            lista: medida.lista,
            versao,
            botoes,
            sobre: None,
            inicio: Instant::now(),
            mostrado: 0.0,
            avisar_ate: None,
            pintado: None,
            dito: String::new(),
            parado,
            sair: false,
            bandeja_sabe: false,
        })
    });
    passo();
    // SAFETY: janelas da propria thread.
    unsafe {
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, pequeno as LPARAM);
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, grande as LPARAM);
        if !dona.is_null() {
            EnableWindow(dona, 0);
        }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetTimer(hwnd, RELOGIO, if parado { PARADO_MS } else { QUADRO_MS }, None);
    }
    true
}

struct Medida {
    escala: f32,
    fontes: Fontes,
    lista: Lista,
    tamanho: (i32, i32),
    quadro: Quadro,
}

impl Medida {
    fn nova(dpi: u32, novidades: &[String]) -> Option<Self> {
        let escala = dpi.clamp(72, 768) as f32 / 96.0;
        let fontes = Fontes::novas(escala);
        let lista = medir_lista(&Quadro::novo(1, 1)?, &fontes, escala, novidades);
        let tamanho = tamanho(escala, &lista);
        let quadro = Quadro::novo(tamanho.0 as usize, tamanho.1 as usize)?;
        Some(Self { escala, fontes, lista, tamanho, quadro })
    }
}

/// Um quadro: le o que chegou, decide, pinta se mudou.
fn passo() {
    let agora = Instant::now();
    let feito = com(|j| {
        // Na primeira passada os botoes ainda nao foram mostrados nem escondidos.
        let antes_era_erro = j.pintado.is_some() && matches!(j.maquina.tela, Fase::Falhou { .. });
        let mut ordens: Vec<Ordem> = Vec::new();
        while let Ok(r) = j.recados.try_recv() {
            ordens.extend(tratar(&mut j.maquina, j.origem, r));
        }
        ordens.extend(j.maquina.passar(agora));
        for o in ordens {
            match o {
                Ordem::Pedir(p) => {
                    let _ = j.pedir.send(p);
                }
                Ordem::Abrir => j.sair = true,
            }
        }
        if let Fase::Baixando { recebidos, total, .. } = j.maquina.tela {
            let alvo = if total > 0 { (recebidos as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
            j.mostrado = if j.parado { alvo } else { j.mostrado + (alvo - j.mostrado) * 0.25 };
            if (alvo - j.mostrado).abs() < 0.002 {
                j.mostrado = alvo;
            }
        }
        let t = j.inicio.elapsed().as_secs_f32();
        let v = vista(&j.maquina.tela, j.origem, t, j.mostrado, j.avisar_ate.is_some_and(|a| agora < a), j.parado);
        let erro = v.erro;
        let mudou = j.pintado.as_ref() != Some(&v);
        let so_o_movel = j.pintado.as_ref().is_some_and(|a| v.mesmos_textos(a));
        if mudou && so_o_movel {
            desenhar_movel(&mut j.quadro, &j.giro, j.paleta, j.escala, &v);
        } else if mudou {
            let lado = (lugar_do_logo(erro).1 * j.escala).round() as i32;
            if j.giro.logo.lado() as i32 != lado {
                j.giro = Giro::novo(lado);
            }
            desenhar(&mut j.quadro, &j.fontes, &j.giro, j.paleta, j.escala, &v, (&j.versao, &j.lista));
        }
        // O titulo da janela e o que o leitor de tela anuncia. A porcentagem, so de dez em dez.
        let dezena = if v.esquerda.is_empty() { String::new() } else { format!(", {}%", (j.mostrado * 10.0) as u32 * 10) };
        let dito = format!("{}{dezena}", v.titulo);
        let dizer = (dito != j.dito).then(|| dito.clone());
        j.dito = dito;
        j.pintado = Some(v);
        // O instalador encerra a bandeja a forca: ela precisa tirar o proprio icone antes. A da previa nao existe, e a de
        // verdade nao pode ouvir falar de uma instalacao de mentira.
        if !j.previa && !j.bandeja_sabe && matches!(j.maquina.tela, Fase::Instalando { .. }) {
            j.bandeja_sabe = true;
            win::avisar_bandeja_da_instalacao();
        }
        let sair = j.sair && j.inicio.elapsed() >= MINIMO_NA_TELA;
        (j.hwnd, j.botoes, mudou, dizer, (erro != antes_era_erro).then_some(erro), sair.then_some(j.previa && j.versao_trocada()))
    });
    let Some((hwnd, botoes, mudou, dizer, trocar_botoes, sair)) = feito else { return };
    if let Some(t) = dizer {
        let t = largo(&format!("Matiz: {t}"));
        // SAFETY: texto terminado em zero.
        unsafe { SetWindowTextW(hwnd, t.as_ptr()) };
    }
    if let Some(erro) = trocar_botoes {
        // SAFETY: botoes desta janela.
        unsafe {
            for b in botoes {
                ShowWindow(b, if erro { SW_SHOW } else { SW_HIDE });
            }
            if erro {
                SetFocus(botoes[0]);
            } else if botoes.contains(&GetFocus()) {
                SetFocus(hwnd);
            }
        }
    }
    if mudou {
        // SAFETY: pede a pintura da propria janela.
        unsafe { InvalidateRect(hwnd, null(), 0) };
    }
    if let Some(atualizado) = sair {
        fechar(Destino::Abrir { atualizado });
    }
}

impl Janela {
    fn versao_trocada(&self) -> bool {
        matches!(self.maquina.tela, Fase::Instalando { .. })
    }
}

fn fechar(destino: Destino) {
    // Sai do lugar antes de destruir: as mensagens da destruicao ja nao encontram nada para fazer.
    let Some(j) = JANELA.with(|j| j.try_borrow_mut().ok().and_then(|mut j| j.take())) else { return };
    DESTINO.set(Some(destino));
    // SAFETY: janelas da propria thread. A dona volta a aceitar o mouse antes de a telinha sumir, para receber o foco.
    unsafe {
        KillTimer(j.hwnd, RELOGIO);
        if !j.dona.is_null() {
            EnableWindow(j.dona, 1);
            SetForegroundWindow(j.dona);
        }
        for tipo in [ICON_SMALL, ICON_BIG] {
            DestroyIcon(SendMessageW(j.hwnd, WM_SETICON, tipo as usize, 0) as HICON);
        }
        DestroyWindow(j.hwnd);
    }
}

/// Esc, Alt+F4 ou a barra de tarefas.
fn tentar_fechar() {
    let pode = com(|j| {
        let pode = j.maquina.pode_fechar();
        if !pode {
            j.avisar_ate = Some(Instant::now() + Duration::from_secs(5));
        }
        pode
    });
    match pode {
        Some(true) => fechar(Destino::Abrir { atualizado: false }),
        Some(false) => passo(),
        None => {}
    }
}

fn apertar(k: usize) {
    if k == 0 {
        return fechar(Destino::Abrir { atualizado: false });
    }
    com(|j| {
        j.mostrado = 0.0;
        if let Some(Ordem::Pedir(p)) = j.maquina.tentar_de_novo(Instant::now()) {
            let _ = j.pedir.send(p);
        }
    });
    passo();
}

unsafe extern "system" fn mensagem(hwnd: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_TIMER if w == RELOGIO => {
            passo();
            return 0;
        }
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            // SAFETY: par BeginPaint/EndPaint; o quadro tem o tamanho da area cliente.
            unsafe {
                let dc = BeginPaint(hwnd, &mut p);
                com(|j| BitBlt(dc, 0, 0, j.quadro.largura as i32, j.quadro.altura as i32, j.quadro.dc, 0, 0, SRCCOPY));
                EndPaint(hwnd, &p);
            }
            return 0;
        }
        WM_ERASEBKGND => return 1,
        // Sem barra de titulo, o fundo todo arrasta.
        WM_NCHITTEST => return HTCAPTION as LRESULT,
        WM_KEYDOWN if w as u16 == VK_ESCAPE => {
            tentar_fechar();
            return 0;
        }
        WM_SYSCOMMAND if w & 0xFFF0 == SC_CLOSE as usize => {
            tentar_fechar();
            return 0;
        }
        // Quem fecha por aqui e outro programa. No meio da troca, e o instalador, e ele precisa ser atendido.
        WM_CLOSE => {
            match com(|j| j.maquina.pode_fechar()) {
                Some(false) => fechar(Destino::Encerrar),
                _ => tentar_fechar(),
            }
            return 0;
        }
        WM_COMMAND if l != 0 && w >> 16 == 0 => {
            apertar((w & 0xffff).saturating_sub(1));
            return 0;
        }
        WM_DRAWITEM if l != 0 => {
            // SAFETY: em WM_DRAWITEM o Windows passa um DRAWITEMSTRUCT valido, com o leiaute de `Pintar`.
            let p = unsafe { &*(l as *const Pintar) };
            let k = (p.controle as usize).saturating_sub(1);
            com(|j| {
                let Some(mut q) = Quadro::novo((p.area.right - p.area.left).max(1) as usize, (p.area.bottom - p.area.top).max(1) as usize) else { return };
                let e = EstadoDoBotao { sobre: j.sobre == Some(k), apertado: p.estado & 1 != 0, foco: p.estado & 0x10 != 0 };
                desenhar_botao(&mut q, &j.fontes, j.paleta, j.escala, rotulos(!j.dona.is_null())[k.min(1)], k == 0, e);
                // SAFETY: copia entre DCs validos do mesmo tamanho.
                unsafe { BitBlt(p.dc, p.area.left, p.area.top, q.largura as i32, q.altura as i32, q.dc, 0, 0, SRCCOPY) };
            });
            return 1;
        }
        DPI_MUDOU => {
            let novidades = com(|j| if j.lista.itens.is_empty() { Vec::new() } else { j.maquina.novidades.clone() }).unwrap_or_default();
            if let Some(nova) = Medida::nova((w & 0xffff) as u32, &novidades) {
                let (tamanho, escala) = (nova.tamanho, nova.escala);
                let botoes = com(|j| {
                    (j.fontes, j.lista, j.quadro, j.escala, j.pintado) = (nova.fontes, nova.lista, nova.quadro, escala, None);
                    j.botoes
                });
                // SAFETY: em WM_DPICHANGED o LPARAM aponta para o retangulo sugerido pelo Windows.
                unsafe {
                    let r = *(l as *const RECT);
                    SetWindowPos(hwnd, null_mut(), r.left, r.top, tamanho.0, tamanho.1, SWP_NOZORDER | SWP_NOACTIVATE);
                    for (k, b) in botoes.into_iter().flatten().enumerate() {
                        let r = lugar_do_botao(k, escala, tamanho.1);
                        SetWindowPos(b, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
                passo();
            }
            return 0;
        }
        _ => {}
    }
    // SAFETY: repassa a mensagem como veio.
    unsafe { DefWindowProcW(hwnd, m, w, l) }
}

unsafe extern "system" fn no_botao(b: HWND, m: u32, w: WPARAM, l: LPARAM, _id: usize, k: usize) -> LRESULT {
    let realcar = |v: Option<usize>| {
        if com(|j| std::mem::replace(&mut j.sobre, v) != v) == Some(true) {
            // SAFETY: repinta o proprio botao.
            unsafe { InvalidateRect(b, null(), 0) };
        }
    };
    match m {
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: b, dwHoverTime: 0 };
            // SAFETY: estrutura completa; pede o aviso de saida do mouse.
            unsafe { TrackMouseEvent(&mut t) };
            realcar(Some(k));
        }
        MOUSE_SAIU => realcar(None),
        WM_KEYDOWN => match w as u16 {
            VK_ESCAPE => {
                tentar_fechar();
                return 0;
            }
            VK_RETURN => {
                apertar(k);
                return 0;
            }
            VK_TAB | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                if let Some(outro) = com(|j| j.botoes[1 - k.min(1)]) {
                    // SAFETY: botao irmao, da mesma thread.
                    unsafe { SetFocus(outro) };
                }
                return 0;
            }
            _ => {}
        },
        _ => {}
    }
    // SAFETY: repassa a mensagem como veio.
    unsafe { DefSubclassProc(b, m, w, l) }
}

// ---------------------------------------------------------------- retratos

/// Pinta um estado em um arquivo, sem abrir janela: `--telinha baixando --captura x.png`.
pub fn fotografar(nome: &str, escala: f32, arquivo: &std::path::Path) -> bool {
    let versao = "1.5.1".to_string();
    let novidades: Vec<String> = ["As fans voltam a animar depois da suspensão.", "Novo efeito Maré nas fitas de LED.", "O menu da bandeja abre mais rápido."].map(String::from).to_vec();
    let mut origem = Origem::AoAbrir;
    let (fase, mostrado) = match nome {
        "procurando" => (Fase::Procurando, 0.0),
        "preparando" => (Fase::Preparando { versao: versao.clone() }, 0.0),
        "baixando" => (Fase::Baixando { versao: versao.clone(), recebidos: 5_662_310, total: 13_631_488 }, 0.4154),
        "instalando" | "explica" => (Fase::Instalando { versao: versao.clone() }, 0.0),
        "falhou" => (Fase::Falhou { texto: "O download parou no meio. Confira a internet e tente de novo. A versão que você tem continua inteira.".into(), versao: Some(versao.clone()) }, 0.0),
        "clique" => {
            origem = Origem::Clique;
            (Fase::Baixando { versao: versao.clone(), recebidos: 9_961_472, total: 13_631_488 }, 0.7308)
        }
        _ => return false,
    };
    let vazio = Vec::new();
    let Some(mut m) = Medida::nova((escala * 96.0) as u32, if origem == Origem::Clique { &novidades } else { &vazio }) else { return false };
    let v = vista(&fase, origem, 1.1, mostrado, nome == "explica", false);
    let paleta = Paleta::normal();
    let giro = Giro::novo((lugar_do_logo(v.erro).1 * m.escala).round() as i32);
    desenhar(&mut m.quadro, &m.fontes, &giro, paleta, m.escala, &v, (&versao, &m.lista));
    if v.erro {
        for k in [0, 1] {
            let r = lugar_do_botao(k, m.escala, m.tamanho.1);
            let Some(mut b) = Quadro::novo((r.right - r.left) as usize, (r.bottom - r.top) as usize) else { continue };
            desenhar_botao(&mut b, &m.fontes, paleta, m.escala, rotulos(origem == Origem::Clique)[k], k == 0, EstadoDoBotao { foco: k == 0, ..Default::default() });
            // SAFETY: copia entre dois quadros em memoria, dentro dos limites.
            unsafe { BitBlt(m.quadro.dc, r.left, r.top, b.largura as i32, b.altura as i32, b.dc, 0, 0, SRCCOPY) };
        }
    }
    let (l, a) = (m.quadro.largura, m.quadro.altura);
    let pixels = m.quadro.tela().pixels.iter().map(|p| eframe::egui::Color32::from_rgb(p[2], p[1], p[0])).collect();
    crate::captura::salvar(arquivo, &eframe::egui::ColorImage::new([l, a], pixels)).is_ok()
}

#[cfg(test)]
mod testes {
    use super::*;

    const V: &str = "1.5.1";

    #[test]
    fn frases_de_cada_fase() {
        let f = |fase: &Fase| vista(fase, Origem::AoAbrir, 0.4, 0.42, false, false);
        assert_eq!(f(&Fase::Procurando).titulo, "Procurando atualizações…");
        let b = f(&Fase::Baixando { versao: V.into(), recebidos: 5_662_310, total: 13_631_488 });
        assert_eq!((b.titulo.as_str(), b.esquerda.as_str(), b.direita.as_str(), b.progresso), ("Baixando atualização 1.5.1", "42%", "5,4 de 13,0 MB", Progresso::Parte(0.42)));
        assert!(b.linha.contains("fecha e volta sozinho") && b.linha.contains("luzes podem apagar"));
        let sem_total = f(&Fase::Baixando { versao: V.into(), recebidos: 0, total: 0 });
        assert!(sem_total.esquerda.is_empty() && matches!(sem_total.progresso, Progresso::Indefinido(_)));
        assert!(vista(&Fase::Instalando { versao: V.into() }, Origem::AoAbrir, 0.0, 0.0, true, false).linha.contains("Já está terminando"));
        let e = f(&Fase::Falhou { texto: "Sem internet.".into(), versao: None });
        assert!(e.erro && e.linha == "Sem internet." && e.progresso == Progresso::Nenhum);
    }

    #[test]
    fn sem_animacao_o_quadro_nao_muda_com_o_tempo() {
        for fase in [Fase::Procurando, Fase::Preparando { versao: V.into() }, Fase::Instalando { versao: V.into() }] {
            assert_eq!(vista(&fase, Origem::AoAbrir, 0.2, 0.0, false, true), vista(&fase, Origem::AoAbrir, 5.7, 0.0, false, true));
            assert_ne!(vista(&fase, Origem::AoAbrir, 0.2, 0.0, false, false), vista(&fase, Origem::AoAbrir, 5.7, 0.0, false, false));
        }
    }

    #[test]
    fn novidades_longas_nao_passam_do_limite() {
        let longas: Vec<String> = (0..12).map(|i| format!("Mudança {i}: {}", "uma frase comprida que quebra em mais de uma linha ".repeat(5))).collect();
        for dpi in [96, 144, 192] {
            let m = Medida::nova(dpi, &longas).unwrap();
            let logico = m.tamanho.1 as f32 / m.escala;
            assert!(logico <= LISTA + 34.0 + MAX_LISTA + 60.0, "{logico}");
            assert!(m.lista.itens.last().unwrap().starts_with("E mais"));
            assert_eq!(Medida::nova(dpi, &[]).unwrap().tamanho.1, (ALTURA * m.escala).round() as i32);
        }
    }

    #[test]
    fn todo_estado_pinta_em_qualquer_escala() {
        let pasta = std::env::temp_dir().join(format!("matiz-telinha-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        for nome in ["procurando", "preparando", "baixando", "instalando", "explica", "falhou", "clique"] {
            for escala in [1.0, 1.5, 2.0] {
                assert!(fotografar(nome, escala, &pasta.join("x.png")), "{nome}");
            }
        }
        assert!(!fotografar("nada", 1.0, &pasta.join("x.png")));
        std::fs::remove_dir_all(&pasta).unwrap();
    }

    #[test]
    #[ignore = "mede o tempo de um quadro"]
    fn custo_de_um_quadro() {
        let mut m = Medida::nova(96, &[]).unwrap();
        let g = Giro::novo(108);
        let v = |t| vista(&Fase::Instalando { versao: V.into() }, Origem::AoAbrir, t, 0.0, false, false);
        let p = Paleta::normal();
        for (nome, parte) in [("tudo", 0), ("logo", 1), ("barra", 2)] {
            let t = Instant::now();
            for k in 0..300 {
                let v = v(k as f32 * 0.033);
                match parte {
                    0 => desenhar(&mut m.quadro, &m.fontes, &g, p, 1.0, &v, (V, &m.lista)),
                    1 => desenhar_logo(&mut m.quadro, &g, (150, 106), v.giro, p.fundo, true),
                    _ => desenhar_barra(&mut m.quadro, p, 1.0, &v),
                }
            }
            println!("{nome}: {:.2} ms", t.elapsed().as_secs_f64() * 1000.0 / 300.0);
        }
    }

    #[test]
    fn botoes_cabem_e_nao_se_tocam() {
        for escala in [1.0, 1.25, 1.75] {
            let (a, b) = (lugar_do_botao(0, escala, 400), lugar_do_botao(1, escala, 400));
            assert!(b.left >= 0 && b.right <= a.left && a.right <= (LARGURA * escala).round() as i32);
        }
    }
}
