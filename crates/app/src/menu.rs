//! Menu da bandeja desenhado pelo Matiz: linhas de bateria com icone e pilha, e os comandos no mesmo estilo.
//! O Windows continua dono do comportamento (teclado, submenu, fechar ao clicar fora); aqui so se mede e pinta.
use crate::bateria::{self, Faixa};
use crate::icones::{self, Icone};
use crate::pintura::{Area, Rgb, Tela};
use crate::win;
use matiz_nucleo::{Bateria, EstadoBateria};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, PartialEq, Debug)]
pub enum Item {
    Bateria(Bateria),
    Comando { texto: String, forte: bool, marcado: bool },
    /// `destaque`: leva ao que esta em uso agora.
    Submenu { texto: String, destaque: bool, itens: Itens },
    /// Linha pequena que so informa.
    Info(String),
    Separador,
}

impl Item {
    pub fn comando(texto: &str) -> Self {
        Self::Comando { texto: texto.into(), forte: false, marcado: false }
    }

    /// Lido por leitores de tela e pela busca por letra.
    fn texto(&self) -> String {
        match self {
            Item::Bateria(b) => format!("{}: {}{}", b.nome, bateria::texto_do_nivel(b).map_or(String::new(), |n| n + ", "), bateria::texto_do_estado(b)),
            Item::Comando { texto, .. } | Item::Submenu { texto, .. } | Item::Info(texto) => texto.clone(),
            Item::Separador => String::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cores {
    pub fundo: Rgb,
    pub realce: Rgb,
    pub texto: Rgb,
    pub texto_do_realce: Rgb,
    pub fraco: Rgb,
    pub linha: Rgb,
    pub contorno: Rgb,
    pub boa: Rgb,
    pub alerta: Rgb,
    pub critica: Rgb,
}

impl Cores {
    pub const ESCURO: Cores = Cores {
        fundo: [31, 34, 39],
        realce: [47, 52, 60],
        texto: [234, 237, 240],
        texto_do_realce: [234, 237, 240],
        fraco: [166, 174, 184],
        linha: [52, 58, 66],
        contorno: [140, 149, 160],
        boa: [74, 203, 126],
        alerta: [240, 184, 92],
        critica: [255, 107, 94],
    };
    pub const CLARO: Cores = Cores {
        fundo: [249, 249, 251],
        realce: [231, 234, 238],
        texto: [27, 30, 34],
        texto_do_realce: [27, 30, 34],
        fraco: [88, 96, 106],
        linha: [222, 225, 230],
        contorno: [118, 126, 137],
        boa: [26, 148, 80],
        alerta: [196, 124, 12],
        critica: [204, 52, 40],
    };

    /// Alto contraste usa as cores do proprio usuario; senao, o tema dos aplicativos.
    pub fn do_windows() -> Self {
        if !win::alto_contraste() {
            return if win::tema_claro() { Self::CLARO } else { Self::ESCURO };
        }
        // SAFETY: leitura de cor do sistema, sem ponteiros.
        let cor = |i| unsafe { GetSysColor(i) }.to_le_bytes();
        let rgb = |i| [cor(i)[0], cor(i)[1], cor(i)[2]];
        let (fundo, texto, realce, sobre) = (rgb(COLOR_MENU), rgb(COLOR_MENUTEXT), rgb(COLOR_HIGHLIGHT), rgb(COLOR_HIGHLIGHTTEXT));
        Self { fundo, realce, texto, texto_do_realce: sobre, fraco: texto, linha: texto, contorno: texto, boa: texto, alerta: texto, critica: texto }
    }

    pub fn da_faixa(&self, f: Faixa) -> Rgb {
        match f {
            Faixa::Boa => self.boa,
            Faixa::Fraca => self.alerta,
            Faixa::Critica => self.critica,
            Faixa::Apagada => self.contorno,
        }
    }
}

pub struct Fonte(pub HFONT);

impl Fonte {
    pub fn nova(familia: &str, pontos: f32, escala: f32) -> Self {
        let mut f = LOGFONTW { lfHeight: -(pontos * escala).round() as i32, lfWeight: 400, lfCharSet: 1, ..Default::default() };
        for (d, c) in f.lfFaceName.iter_mut().zip(win::largo(familia)) {
            *d = c;
        }
        // SAFETY: estrutura completa; o nome cabe e termina em zero.
        Self(unsafe { CreateFontIndirectW(&f) })
    }
}

impl Drop for Fonte {
    fn drop(&mut self) {
        // SAFETY: criada aqui e fora de qualquer DC neste ponto.
        unsafe { DeleteObject(self.0) };
    }
}

/// Imagem em memoria em que tanto a pintura por software quanto o texto do GDI escrevem.
pub struct Quadro {
    pub dc: HDC,
    bitmap: HBITMAP,
    anterior: HGDIOBJ,
    pixels: *mut [u8; 4],
    pub largura: usize,
    pub altura: usize,
}

impl Quadro {
    pub fn novo(largura: usize, altura: usize) -> Option<Self> {
        let (largura, altura) = (largura.clamp(1, 8192), altura.clamp(1, 8192));
        let cabecalho = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: largura as i32, biHeight: -(altura as i32), biPlanes: 1, biBitCount: 32, ..Default::default() };
        let info = BITMAPINFO { bmiHeader: cabecalho, ..Default::default() };
        let mut bits = null_mut();
        // SAFETY: cabecalho completo; em caso de falha nada e selecionado e o DC e liberado.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let anterior = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Self { dc, bitmap, anterior, pixels: bits.cast(), largura, altura })
        }
    }

    pub fn tela(&mut self) -> Tela<'_> {
        // SAFETY: o DIB tem largura x altura pixels de 4 bytes e vive enquanto `self`; GdiFlush termina o que o GDI deve.
        let pixels = unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, self.largura * self.altura)
        };
        Tela { largura: self.largura, altura: self.altura, pixels }
    }
}

impl Drop for Quadro {
    fn drop(&mut self) {
        // SAFETY: objetos criados em `novo`, liberados uma vez.
        unsafe {
            SelectObject(self.dc, self.anterior);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// Tudo que a pintura precisa enquanto o menu esta aberto.
pub struct Aparencia {
    pub cores: Cores,
    escala: f32,
    nivel_fraco: u8,
    normal: Fonte,
    forte: Fonte,
    pequena: Fonte,
}

const MARGEM: f32 = 14.0;
const LADO_ICONE: f32 = 26.0;
const LARGURA_MINIMA: f32 = 300.0;
const PILHA: (f32, f32) = (30.0, 14.0);

impl Aparencia {
    pub fn nova(cores: Cores, dpi: u32, nivel_fraco: u8) -> Self {
        let escala = dpi.clamp(72, 768) as f32 / 96.0;
        Self { cores, escala, nivel_fraco, normal: Fonte::nova("Segoe UI", 13.0, escala), forte: Fonte::nova("Segoe UI Semibold", 13.0, escala), pequena: Fonte::nova("Segoe UI", 12.0, escala) }
    }

    fn px(&self, v: f32) -> f32 {
        (v * self.escala).round()
    }

    fn largura_do_texto(&self, texto: &str, fonte: &Fonte) -> f32 {
        let t: Vec<u16> = texto.encode_utf16().collect();
        let mut s = SIZE::default();
        // SAFETY: DC da tela devolvido logo em seguida, com a fonte original de volta.
        unsafe {
            let dc = GetDC(null_mut());
            let antes = SelectObject(dc, fonte.0);
            GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut s);
            SelectObject(dc, antes);
            ReleaseDC(null_mut(), dc);
        }
        s.cx as f32
    }

    /// Largura e altura em pixels.
    pub fn medir(&self, item: &Item) -> (u32, u32) {
        let (l, a) = match item {
            Item::Bateria(b) => {
                let nome = self.largura_do_texto(&b.nome, &self.forte).min(self.px(240.0));
                ((self.px(MARGEM * 2.0 + LADO_ICONE + 12.0 + 12.0 + 44.0 + PILHA.0) + nome).max(self.px(LARGURA_MINIMA)), self.px(54.0))
            }
            Item::Comando { texto, forte, .. } => (self.largura_do_texto(texto, if *forte { &self.forte } else { &self.normal }) + self.px(MARGEM * 2.0 + 24.0), self.px(31.0)),
            Item::Submenu { texto, .. } => (self.largura_do_texto(texto, &self.forte) + self.px(MARGEM * 2.0 + 24.0), self.px(31.0)),
            Item::Info(texto) => (self.largura_do_texto(texto, &self.pequena) + self.px(MARGEM * 2.0 + 4.0), self.px(22.0)),
            Item::Separador => (0.0, self.px(9.0)),
        };
        (l as u32, a as u32)
    }

    fn escrever(&self, q: &Quadro, texto: &str, fonte: &Fonte, cor: Rgb, r: Area, direita: bool) {
        if texto.is_empty() {
            return;
        }
        let t: Vec<u16> = texto.encode_utf16().collect();
        let mut rect = RECT { left: r.x as i32, top: r.y as i32, right: (r.x + r.l) as i32, bottom: (r.y + r.a) as i32 };
        let modo = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | if direita { DT_RIGHT } else { DT_LEFT };
        // SAFETY: DC e fonte validos; o texto e passado com o tamanho exato.
        unsafe {
            let antes = SelectObject(q.dc, fonte.0);
            SetTextColor(q.dc, u32::from_le_bytes([cor[0], cor[1], cor[2], 0]));
            DrawTextW(q.dc, t.as_ptr(), t.len() as i32, &mut rect, modo);
            SelectObject(q.dc, antes);
        }
    }

    pub fn pintar(&self, q: &mut Quadro, item: &Item, realcado: bool) {
        let (l, a) = (q.largura as f32, q.altura as f32);
        let c = self.cores;
        q.tela().limpar(c.fundo);
        if let Item::Separador = item {
            let h = self.escala.round().max(1.0);
            q.tela().caixa(Area::nova(self.px(MARGEM), (a / 2.0).floor(), l - self.px(2.0 * MARGEM), h), 0.0, c.linha);
            return;
        }
        if let Item::Info(t) = item {
            let x = self.px(MARGEM);
            return self.escrever(q, t, &self.pequena, c.fraco, Area::nova(x, -self.px(3.0), l - 2.0 * x, a), false);
        }
        if realcado {
            q.tela().caixa(Area::nova(self.px(4.0), self.px(1.0), l - self.px(8.0), a - self.px(2.0)), self.px(4.0), c.realce);
        }
        let (fundo, texto) = if realcado { (c.realce, c.texto_do_realce) } else { (c.fundo, c.texto) };
        let fraco = if realcado && c.fraco == c.texto { c.texto_do_realce } else { c.fraco };
        let x = self.px(MARGEM);
        match item {
            Item::Bateria(b) => self.pintar_bateria(q, b, fundo, texto, fraco),
            Item::Comando { texto: t, forte, marcado } => {
                self.escrever(q, t, if *forte { &self.forte } else { &self.normal }, texto, Area::nova(x, 0.0, l - x - self.px(MARGEM + 20.0), a), false);
                if *marcado {
                    let s = self.px(16.0);
                    q.tela().icone(Icone::Confere, Area::nova(l - self.px(MARGEM) - s, (a - s) / 2.0, s, s), texto);
                }
            }
            Item::Submenu { texto: t, destaque, .. } => {
                self.escrever(q, t, if *destaque { &self.forte } else { &self.normal }, texto, Area::nova(x, 0.0, l - x - self.px(MARGEM + 20.0), a), false);
                let s = self.px(16.0);
                q.tela().icone(Icone::Adiante, Area::nova(l - self.px(MARGEM) - s, (a - s) / 2.0, s, s), fraco);
            }
            Item::Separador | Item::Info(_) => {}
        }
    }

    fn pintar_bateria(&self, q: &mut Quadro, b: &Bateria, fundo: Rgb, texto: Rgb, fraco: Rgb) {
        let (l, a) = (q.largura as f32, q.altura as f32);
        let (x, lado) = (self.px(MARGEM), self.px(LADO_ICONE));
        let faixa = bateria::faixa(b, self.nivel_fraco);
        let vivo = faixa != Faixa::Apagada;
        q.tela().icone(icones::do_tipo(b.tipo), Area::nova(x, ((a - lado) / 2.0).round(), lado, lado), if vivo { texto } else { fraco });

        let (pl, pa) = (self.px(PILHA.0), self.px(PILHA.1));
        let pilha = Area::nova(l - self.px(MARGEM) - pl, ((a - pa) / 2.0).round(), pl, pa);
        let contorno = if self.cores.contorno == self.cores.texto { texto } else { self.cores.contorno };
        let carga = if self.cores.boa == self.cores.texto { texto } else { self.cores.da_faixa(faixa) };
        let mut t = q.tela();
        t.pilha(pilha, b.nivel.filter(|_| vivo), carga, contorno);
        if b.estado == EstadoBateria::Carregando {
            t.raio_de_carga(pilha, texto, fundo);
        }
        let mut fim = pilha.x - self.px(8.0);
        if let Some(n) = bateria::texto_do_nivel(b) {
            let w = self.px(40.0);
            self.escrever(q, &n, &self.forte, texto, Area::nova(fim - w, 0.0, w, a), true);
            fim -= w + self.px(8.0);
        }
        let inicio = x + lado + self.px(12.0);
        let linha = self.px(18.0);
        let topo = ((a - 2.0 * linha) / 2.0).round() - self.px(1.0);
        self.escrever(q, &b.nome, &self.forte, texto, Area::nova(inicio, topo, fim - inicio, linha), false);
        self.escrever(q, &bateria::texto_do_estado(b), &self.pequena, fraco, Area::nova(inicio, topo + linha, fim - inicio, linha), false);
    }
}

#[repr(C)]
struct Medir {
    tipo: u32,
    controle: u32,
    item: u32,
    largura: u32,
    altura: u32,
    dado: usize,
}

#[repr(C)]
/// DRAWITEMSTRUCT.
pub struct Pintar {
    tipo: u32,
    pub controle: u32,
    item: u32,
    acao: u32,
    pub estado: u32,
    dono: HWND,
    pub dc: HDC,
    pub area: RECT,
    dado: usize,
}

const TIPO_MENU: u32 = 1;
const ESTADO_REALCADO: u32 = 1;
const ACAO_INTEIRA: u32 = 1;

/// Comando e desenho de cada linha, na ordem do menu.
pub type Itens = Vec<(usize, Item)>;

struct Aberto {
    raiz: Itens,
    /// Todos os itens, de todos os niveis, na ordem em que entraram: a posicao e o dado que o Windows devolve.
    plano: Vec<Item>,
    aparencia: Aparencia,
}

thread_local! {
    static ABERTO: RefCell<Option<Aberto>> = const { RefCell::new(None) };
}

struct PincelGdi(HBRUSH);

impl Drop for PincelGdi {
    fn drop(&mut self) {
        // SAFETY: criado por CreateSolidBrush e liberado depois do menu.
        unsafe { DeleteObject(self.0) };
    }
}

pub struct Menu {
    principal: HMENU,
    _fundo: PincelGdi,
}

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: destroi tambem o submenu anexado.
        unsafe { DestroyMenu(self.principal) };
        ABERTO.with_borrow_mut(|a| *a = None);
    }
}

/// Coloca em `plano` todos os itens de uma arvore, um nivel inteiro de cada vez.
fn achatar(itens: &Itens, plano: &mut Vec<Item>) {
    plano.extend(itens.iter().map(|i| i.1.clone()));
    for (_, item) in itens {
        if let Item::Submenu { itens, .. } = item {
            achatar(itens, plano);
        }
    }
}

/// Cria o menu de um nivel e os de baixo, na mesma ordem de `achatar`.
fn criar(itens: &Itens, proximo: &mut usize) -> HMENU {
    let inicio = *proximo;
    *proximo += itens.len();
    // SAFETY: criacao simples; os submenus passam a pertencer a este menu.
    let menu = unsafe { CreatePopupMenu() };
    for (k, (id, item)) in itens.iter().enumerate() {
        let sub = if let Item::Submenu { itens, .. } = item { criar(itens, proximo) } else { null_mut() };
        incluir(menu, *id, item, inicio + k, sub);
    }
    menu
}

impl Menu {
    pub fn montar(raiz: Itens, aparencia: Aparencia) -> Self {
        let f = aparencia.cores.fundo;
        // SAFETY: criacao de um pincel do GDI.
        let fundo = PincelGdi(unsafe { CreateSolidBrush(u32::from_le_bytes([f[0], f[1], f[2], 0])) });
        let menu = criar(&raiz, &mut 0);
        let info = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS | MIM_STYLE, dwStyle: MNS_NOCHECK, hbrBack: fundo.0, ..Default::default() };
        // SAFETY: estrutura completa; o pincel vive tanto quanto o menu.
        unsafe { SetMenuInfo(menu, &info) };
        let mut plano = Vec::new();
        achatar(&raiz, &mut plano);
        ABERTO.with_borrow_mut(|a| *a = Some(Aberto { raiz, plano, aparencia }));
        Self { principal: menu, _fundo: fundo }
    }

    /// Espera a escolha. 0 = fechou sem escolher.
    pub fn mostrar(&self, dono: HWND, x: i32, y: i32) -> usize {
        // SAFETY: janela e menu validos. O primeiro plano e a mensagem vazia sao exigidos pelo Windows para o menu
        // fechar quando o usuario clica fora.
        unsafe {
            SetForegroundWindow(dono);
            let c = TrackPopupMenu(self.principal, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, x, y, 0, dono, null());
            PostMessageW(dono, WM_NULL, 0, 0);
            c as usize
        }
    }

    #[cfg(test)]
    pub fn quantos(&self) -> i32 {
        // SAFETY: menu valido.
        unsafe { GetMenuItemCount(self.principal) }
    }
}

fn incluir(menu: HMENU, id: usize, item: &Item, dado: usize, sub: HMENU) {
    let mut texto = win::largo(&item.texto());
    let separador = matches!(item, Item::Separador);
    let info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_ID | MIIM_DATA | MIIM_STRING | MIIM_STATE | if sub.is_null() { 0 } else { MIIM_SUBMENU },
        fState: if matches!(item, Item::Info(_)) { MFS_DISABLED } else { MFS_ENABLED },
        fType: MFT_OWNERDRAW | if separador { MFT_SEPARATOR } else { 0 },
        wID: id as u32,
        hSubMenu: sub,
        dwItemData: dado,
        dwTypeData: texto.as_mut_ptr(),
        ..Default::default()
    };
    // SAFETY: estrutura completa e texto vivo; o Windows copia o conteudo.
    unsafe { InsertMenuItemW(menu, u32::MAX, 1, &info) };
}

/// A mesma arvore, so com outros valores dentro. Nos niveis de baixo os textos tambem precisam ser iguais, porque a
/// largura ja foi medida.
fn mesma_forma(a: &Itens, b: &Itens, topo: bool) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            let textos = topo && !matches!(x.1, Item::Info(_)) || x.1.texto() == y.1.texto();
            let dentro = match (&x.1, &y.1) {
                (Item::Submenu { itens: a, .. }, Item::Submenu { itens: b, .. }) => mesma_forma(a, b, false),
                _ => true,
            };
            x.0 == y.0 && std::mem::discriminant(&x.1) == std::mem::discriminant(&y.1) && textos && dentro
        })
}

/// Troca os dados do menu aberto. Falso quando a estrutura mudou e ele precisa ser montado de novo.
pub fn atualizar(raiz: Itens) -> bool {
    let mudou = ABERTO.with_borrow_mut(|a| {
        let a = a.as_mut().filter(|a| mesma_forma(&a.raiz, &raiz, true))?;
        let mudou = a.raiz != raiz;
        if mudou {
            a.plano.clear();
            achatar(&raiz, &mut a.plano);
            a.raiz = raiz;
        }
        Some(mudou)
    });
    if mudou == Some(true) {
        repintar();
    }
    mudou.is_some()
}
/// Janelas de menu abertas por esta thread: o principal e, se aberto, o submenu.
fn janelas(mut f: impl FnMut(HWND)) {
    let classe = win::largo("#32768");
    let mut janela = null_mut();
    loop {
        // SAFETY: so percorre janelas existentes; a thread dona e conferida antes do uso.
        let minha = unsafe {
            janela = FindWindowExW(null_mut(), janela, classe.as_ptr(), null());
            if janela.is_null() {
                return;
            }
            GetWindowThreadProcessId(janela, null_mut()) == GetCurrentThreadId()
        };
        if minha {
            f(janela);
        }
    }
}

fn repintar() {
    // SAFETY: janela desta thread.
    janelas(|j| unsafe {
        InvalidateRect(j, null(), 0);
    });
}

/// Menu desenhado pelo programa perde a moldura moderna do Windows: volta a cor do tema, a borda fina e os cantos.
fn emoldurar(cores: &Cores) {
    let cor = |c: Rgb| u32::from_le_bytes([c[0], c[1], c[2], 0]);
    // SAFETY: janela desta thread; o DC e devolvido e o pincel apagado em seguida.
    janelas(|j| unsafe {
        win::cantos_de_menu(j, cor(cores.linha));
        let (mut fora, mut dentro, mut canto) = (RECT::default(), RECT::default(), POINT::default());
        GetWindowRect(j, &mut fora);
        GetClientRect(j, &mut dentro);
        ClientToScreen(j, &mut canto);
        let dc = GetWindowDC(j);
        let (x, y) = (canto.x - fora.left, canto.y - fora.top);
        ExcludeClipRect(dc, x, y, x + dentro.right, y + dentro.bottom);
        let pincel = CreateSolidBrush(cor(cores.fundo));
        FillRect(dc, &RECT { left: 0, top: 0, right: fora.right - fora.left, bottom: fora.bottom - fora.top }, pincel);
        DeleteObject(pincel);
        ReleaseDC(j, dc);
    });
}

fn com_item<R>(dado: usize, f: impl FnOnce(&Aparencia, &Item) -> R) -> Option<R> {
    ABERTO.with(|a| {
        let a = a.try_borrow().ok()?;
        let a = a.as_ref()?;
        let item = a.plano.get(dado)?;
        Some(f(&a.aparencia, item))
    })
}

/// Mensagens de menu. `None` = nao era para o menu.
pub fn mensagem(m: u32, w: usize, l: LPARAM) -> Option<LRESULT> {
    match m {
        WM_MEASUREITEM if l != 0 => {
            // SAFETY: em WM_MEASUREITEM o Windows passa um MEASUREITEMSTRUCT valido, com o leiaute de `Medir`.
            let p = unsafe { &mut *(l as *mut Medir) };
            if p.tipo != TIPO_MENU {
                return None;
            }
            (p.largura, p.altura) = com_item(p.dado, |a, i| a.medir(i))?;
            Some(1)
        }
        WM_DRAWITEM if l != 0 => {
            // SAFETY: em WM_DRAWITEM o Windows passa um DRAWITEMSTRUCT valido, com o leiaute de `Pintar`.
            let p = unsafe { &*(l as *const Pintar) };
            if p.tipo != TIPO_MENU {
                return None;
            }
            let r = p.area;
            com_item(p.dado, |a, item| {
                let Some(mut q) = Quadro::novo((r.right - r.left).max(0) as usize, (r.bottom - r.top).max(0) as usize) else { return };
                a.pintar(&mut q, item, p.estado & ESTADO_REALCADO != 0);
                // SAFETY: copia entre DCs validos. Excluir a area impede o Windows de riscar a seta dele por cima da nossa.
                unsafe {
                    BitBlt(p.dc, r.left, r.top, r.right - r.left, r.bottom - r.top, q.dc, 0, 0, SRCCOPY);
                    ExcludeClipRect(p.dc, r.left, r.top, r.right, r.bottom);
                }
                // Na pintura inteira, nao a cada item que o mouse realca.
                if p.acao & ACAO_INTEIRA != 0 {
                    emoldurar(&a.cores);
                }
            })?;
            Some(1)
        }
        // Letra digitada: menu desenhado pelo programa precisa procurar o item por conta propria.
        WM_MENUCHAR => {
            let letra = char::from_u32((w & 0xffff) as u32)?.to_lowercase().next()?;
            // SAFETY: o LPARAM e o menu ativo; a estrutura esta completa.
            let dado = |k: i32| unsafe {
                let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_DATA, ..Default::default() };
                (GetMenuItemInfoW(l as HMENU, k as u32, 1, &mut info) != 0).then_some(info.dwItemData)
            };
            // SAFETY: como acima.
            let quantos = unsafe { GetMenuItemCount(l as HMENU) };
            let comeca = |_: &Aparencia, i: &Item| !matches!(i, Item::Info(_)) && i.texto().to_lowercase().starts_with(letra);
            let posicao = (0..quantos).find(|&k| dado(k).and_then(|d| com_item(d, comeca)) == Some(true))? as usize;
            Some(((MNC_SELECT as usize) << 16 | posicao) as LRESULT)
        }
        _ => None,
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::TipoDispositivo;

    fn bateria(nome: &str, tipo: TipoDispositivo, nivel: Option<u8>, estado: EstadoBateria) -> Item {
        Item::Bateria(Bateria { id: nome.into(), nome: nome.into(), tipo, nivel, estado, idade_s: Some(5) })
    }

    #[test]
    fn mede_e_pinta_todos_os_itens_em_qualquer_escala() {
        use EstadoBateria::*;
        let itens = [
            bateria("PRO X 2", TipoDispositivo::Mouse, Some(89), Descarregando),
            bateria("Periférico com um nome bem maior que o espaço do menu", TipoDispositivo::Headset, None, SemResposta),
            Item::Comando { texto: "Abrir Matiz".into(), forte: true, marcado: true },
            Item::Submenu { texto: "Presets".into(), destaque: true, itens: Vec::new() },
            Item::Info("Ativo agora".into()),
            Item::Separador,
        ];
        for dpi in [96, 120, 144, 192, 288] {
            for cores in [Cores::ESCURO, Cores::CLARO] {
                let a = Aparencia::nova(cores, dpi, 20);
                for item in &itens {
                    let (l, h) = a.medir(item);
                    assert!(h >= 9 && l <= 420 * dpi / 96, "{item:?} {l}x{h}");
                    let mut q = Quadro::novo(l.max(420) as usize, h as usize).unwrap();
                    a.pintar(&mut q, item, true);
                    let fundo = [cores.fundo[2], cores.fundo[1], cores.fundo[0]];
                    assert!(q.tela().pixels.iter().any(|p| p[..3] != fundo), "{item:?} ficou vazio");
                }
            }
        }
    }

    #[test]
    fn troca_dados_sem_remontar_so_com_a_mesma_estrutura() {
        let linha = |n| (1, bateria("PRO X 2", TipoDispositivo::Mouse, Some(n), EstadoBateria::Descarregando));
        let sub = |nome: &str, marcado| (0, Item::Submenu { texto: "Presets".into(), destaque: marcado, itens: vec![(0, Item::Submenu { texto: "Neon".into(), destaque: marcado, itens: vec![(100, Item::Comando { texto: nome.into(), forte: false, marcado })] })] });
        let luzes = |t: &str| (2, Item::comando(t));
        let m = Menu::montar(vec![linha(50), luzes("Ligar luzes"), sub("Circuito", false)], Aparencia::nova(Cores::ESCURO, 96, 20));
        assert!(atualizar(vec![linha(49), luzes("Desligar luzes"), sub("Circuito", true)]));
        assert_eq!(com_item(2, |_, i| matches!(i, Item::Submenu { destaque: true, .. })), Some(true), "o destaque muda sem remontar");
        assert_eq!(com_item(4, |_, i| i.texto()), Some("Circuito".into()), "o plano segue a ordem dos niveis");
        assert!(!atualizar(vec![luzes("Desligar luzes"), sub("Circuito", true)]), "sumiu uma linha");
        assert!(!atualizar(vec![linha(49), luzes("Desligar luzes"), sub("Vórtice", true)]), "outro nome, outra largura");
        drop(m);
        assert!(!atualizar(Vec::new()), "menu fechado");
    }
}
