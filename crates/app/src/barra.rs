//! Botoes do Matiz na barra de titulo: a seta de atualizacao, quando ha uma, e o inseto do relato. A barra continua sendo a do Windows, inteira: arrastar, encaixar, menu de layouts,
//! bordas, sombra e cantos nao passam por aqui. Os botoes sao uma janelinha transparente, da principal, colada a
//! esquerda de minimizar e que a acompanha. Para teclado e leitor de tela, os mesmos comandos entram no menu do sistema
//! (Alt+Espaco), que e onde os botoes da barra tambem moram.
use crate::icones::Icone;
use crate::menu::Quadro;
use crate::pintura::{Area, Rgb};
use crate::win::{self, largo};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const DICA: &str = "Relatar problema ou pedir suporte";
/// Comando do menu do sistema: abaixo de 0xF000 e com os 4 bits baixos livres, como o Windows exige.
const COMANDO: usize = 0x4D10;
pub const COMANDO_ATUALIZAR: usize = 0x4D20;
const SUBCLASSE: usize = 0x4D41;
const RELOGIO_VOLTAR: usize = 1;
const RELOGIO_ENTRADA: usize = 2;
/// A seta entra em tantos passos de um quadro cada.
const PASSOS: u8 = 16;
/// Largura de um botao, igual a dos do Windows.
const LARGURA: f32 = 46.0;
/// A animacao de maximizar e restaurar do Windows dura perto disto; ate la o botao fica escondido.
const ANIMACAO_MS: u32 = 260;
const CAPTURA_PERDIDA: u32 = 0x0215;
const MOUSE_SAIU: u32 = 0x02A3;
const DPI_MUDOU: u32 = 0x02E0;

type Subclasse = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM, usize, usize) -> LRESULT;

#[link(name = "comctl32")]
extern "system" {
    pub fn SetWindowSubclass(janela: HWND, funcao: Option<Subclasse>, id: usize, dado: usize) -> i32;
    fn RemoveWindowSubclass(janela: HWND, funcao: Option<Subclasse>, id: usize) -> i32;
    pub fn DefSubclassProc(janela: HWND, mensagem: u32, w: WPARAM, l: LPARAM) -> LRESULT;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Botao {
    Atualizar,
    Relatar,
}

#[derive(Clone, Copy, PartialEq, Default)]
struct Aparencia {
    sobre: Option<Botao>,
    apertado: Option<Botao>,
    ativa: bool,
    /// Ha uma atualizacao: a seta aparece. Vai de 1 a `PASSOS` enquanto entra.
    seta: u8,
}

impl Aparencia {
    /// Da esquerda para a direita.
    fn botoes(&self) -> &'static [Botao] {
        if self.seta > 0 { &[Botao::Atualizar, Botao::Relatar] } else { &[Botao::Relatar] }
    }

    fn em(&self, x: i32, largura: i32) -> Botao {
        let b = self.botoes();
        let k = (x.max(0) as usize * b.len()) / largura.max(1) as usize;
        b[k.min(b.len() - 1)]
    }
}

struct Barra {
    principal: HWND,
    botao: HWND,
    aparencia: Aparencia,
    maximizada: bool,
    /// Onde esta e como foi pintado, para nao refazer sem mudanca.
    lugar: (i32, i32, i32, i32),
    pintado: Option<(i32, i32, Aparencia)>,
    clicou: Option<Botao>,
    versao: Option<String>,
    /// Onde o mouse desceu: arrastar a partir do botao arrasta a janela, como no resto da barra.
    desceu: Option<(Botao, i32, i32)>,
    acordar: Box<dyn Fn()>,
}

thread_local! {
    static BARRA: RefCell<Option<Barra>> = const { RefCell::new(None) };
}

/// Os emprestimos sao curtos e nunca atravessam uma chamada que possa devolver mensagens.
fn com<R>(f: impl FnOnce(&mut Barra) -> R) -> Option<R> {
    BARRA.with(|b| b.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Cria o botao. Falhar nao atrapalha a janela: o relato tambem se abre em Sistema.
pub fn instalar(principal: HWND, acordar: impl Fn() + 'static) {
    if principal.is_null() || BARRA.with_borrow(|b| b.is_some()) {
        return;
    }
    let (classe, nome) = (largo("MatizInseto"), largo(DICA));
    // SAFETY: registro e criacao simples, com textos terminados em zero; a janela e da mesma thread que a principal.
    let botao = unsafe {
        let modulo = GetModuleHandleW(null());
        let c = WNDCLASSW { lpfnWndProc: Some(no_botao), hInstance: modulo, lpszClassName: classe.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_ARROW), ..Default::default() };
        RegisterClassW(&c);
        CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, classe.as_ptr(), nome.as_ptr(), WS_POPUP, 0, 0, 0, 0, principal, null_mut(), modulo, null())
    };
    if botao.is_null() {
        return;
    }
    // SAFETY: consultas e mudancas na janela da propria thread; o menu do sistema e copiado na primeira chamada.
    let (maximizada, ativa) = unsafe {
        let menu = GetSystemMenu(principal, 0);
        if !menu.is_null() {
            let texto = largo(&format!("{DICA}…"));
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, COMANDO, texto.as_ptr());
        }
        (IsZoomed(principal) != 0, GetForegroundWindow() == principal)
    };
    BARRA.with_borrow_mut(|b| {
        *b = Some(Barra { principal, botao, aparencia: Aparencia { ativa, ..Default::default() }, maximizada, lugar: (0, 0, 0, 0), pintado: None, clicou: None, versao: None, desceu: None, acordar: Box::new(acordar) });
    });
    // SAFETY: funcao com a assinatura pedida e viva o programa todo; removida em WM_NCDESTROY.
    unsafe { SetWindowSubclass(principal, Some(na_principal), SUBCLASSE, 0) };
    acompanhar();
}

/// Mostra ou tira a seta. Sem versao, nenhum espaco sobra.
pub fn definir_atualizacao(versao: Option<&str>) {
    let mudou = com(|b| (b.versao.as_deref() != versao).then(|| (std::mem::replace(&mut b.versao, versao.map(str::to_owned)).is_some(), b.principal, b.botao)));
    let Some(Some((tinha, principal, botao))) = mudou else { return };
    let parado = win::animacoes_desligadas();
    com(|b| {
        b.aparencia.seta = match versao {
            None => 0,
            Some(_) if tinha => b.aparencia.seta,
            Some(_) if parado => PASSOS,
            Some(_) => 1,
        };
        (b.aparencia.sobre, b.aparencia.apertado, b.desceu) = (None, None, None);
    });
    // SAFETY: menu e relogio das janelas da propria thread; o texto termina em zero.
    unsafe {
        let menu = GetSystemMenu(principal, 0);
        if !menu.is_null() {
            DeleteMenu(menu, COMANDO_ATUALIZAR as u32, MF_BYCOMMAND);
            if let Some(v) = versao {
                let texto = largo(&format!("Atualizar para {v}"));
                AppendMenuW(menu, MF_STRING, COMANDO_ATUALIZAR, texto.as_ptr());
            }
        }
        if versao.is_some() && !tinha && !parado {
            SetTimer(botao, RELOGIO_ENTRADA, 16, None);
        }
    }
    if com(|b| b.lugar.2 > 0) == Some(true) {
        acompanhar();
    }
}

/// Uma vez por clique (ou pelo menu do sistema).
pub fn clicado() -> Option<Botao> {
    com(|b| b.clicou.take()).flatten()
}

pub fn sob_o_mouse() -> Option<Botao> {
    com(|b| b.aparencia.sobre.filter(|_| b.desceu.is_none())).flatten()
}

/// Retangulo dos botoes nativos, em coordenadas da tela, e a escala.
fn botoes_do_windows(janela: HWND) -> Option<(RECT, f32)> {
    let r = win::botoes_da_barra(janela)?;
    let mut fora = RECT::default();
    // SAFETY: escreve um RECT; o DPI e so uma consulta.
    let dpi = unsafe {
        if GetWindowRect(janela, &mut fora) == 0 {
            return None;
        }
        win::dpi(janela)
    };
    let r = RECT { left: r.left + fora.left, top: r.top + fora.top, right: r.right + fora.left, bottom: r.bottom + fora.top };
    (r.right > r.left && r.bottom > r.top).then_some((r, dpi as f32 / 96.0))
}

/// Maximizada, a janela passa alguns pixels da borda da tela; o botao fica so na parte que aparece, como os do Windows.
fn lugar_do_botao(botoes: RECT, topo_da_tela: i32, escala: f32, quantos: usize) -> (i32, i32, i32, i32) {
    let l = (LARGURA * escala).round() as i32 * quantos as i32;
    let topo = if topo_da_tela < botoes.bottom { botoes.top.max(topo_da_tela) } else { botoes.top };
    (botoes.left - l, topo, l, botoes.bottom - topo)
}

/// Topo do monitor quando a janela esta maximizada; fora disso, nada a cortar.
fn topo_da_tela(janela: HWND) -> i32 {
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: consultas sobre a janela da propria thread; a estrutura tem o tamanho preenchido.
    let maximizada = unsafe { IsZoomed(janela) != 0 && GetMonitorInfoW(MonitorFromWindow(janela, MONITOR_DEFAULTTONEAREST), &mut m) != 0 };
    if maximizada { m.rcMonitor.top } else { i32::MIN }
}

/// Leva o botao para junto dos botoes do Windows e repinta se algo mudou.
fn acompanhar() {
    let Some((principal, botao)) = com(|b| (b.principal, b.botao)) else { return };
    // SAFETY: consulta a janela da propria thread.
    let some = unsafe { IsIconic(principal) != 0 || IsWindowVisible(principal) == 0 };
    let Some((r, escala)) = botoes_do_windows(principal).filter(|_| !some) else {
        // SAFETY: esconder uma janela propria.
        unsafe { ShowWindow(botao, SW_HIDE) };
        com(|b| b.lugar = (0, 0, 0, 0));
        return;
    };
    let quantos = com(|b| b.aparencia.botoes().len()).unwrap_or(1);
    let lugar = lugar_do_botao(r, topo_da_tela(principal), escala, quantos);
    let (l, a) = (lugar.2, lugar.3);
    if com(|b| std::mem::replace(&mut b.lugar, lugar) != lugar) == Some(true) {
        pintar();
        // SAFETY: move a janela propria sem ativar nem mexer na ordem.
        unsafe { SetWindowPos(botao, null_mut(), lugar.0, lugar.1, l, a, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_SHOWWINDOW) };
    } else {
        pintar();
    }
}

fn pintar() {
    let Some((botao, (_, _, l, a), ap)) = com(|b| (b.botao, b.lugar, b.aparencia)) else { return };
    if l <= 0 || a <= 0 || com(|b| b.pintado.replace((l, a, ap)) == Some((l, a, ap))) == Some(true) {
        return;
    }
    let Some(mut q) = Quadro::novo(l as usize, a as usize) else { return };
    let contraste = win::alto_contraste();
    let cor = win::cor_da_barra(ap.ativa, contraste);
    let verde = if contraste { cor } else { let c = crate::tema::BOM; [c.r(), c.g(), c.b()] };
    desenhar(&mut q, ap, cor, verde);
    let (tamanho, origem) = (SIZE { cx: l, cy: a }, POINT { x: 0, y: 0 });
    let mistura = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    // SAFETY: o DC tem um bitmap de 32 bits do tamanho dado, com alfa ja multiplicado; a janela e em camadas.
    unsafe { UpdateLayeredWindow(botao, null_mut(), null(), &tamanho, q.dc, &origem, 0, &mistura, ULW_ALPHA) };
}

/// Pinta em preto e branco e usa o claro como cobertura: o resto fica transparente e vale sobre qualquer cor de barra.
fn desenhar(q: &mut Quadro, ap: Aparencia, cor: Rgb, verde: Rgb) {
    let botoes = ap.botoes();
    let (l, a) = (q.largura as f32 / botoes.len() as f32, q.altura as f32);
    let escala = l / LARGURA;
    let t = &mut q.tela();
    t.limpar([0, 0, 0]);
    let lado = (16.0 * escala).round();
    // A seta desce para o lugar enquanto acende, freando no fim.
    let entrada = 1.0 - (1.0 - f32::from(ap.seta) / f32::from(PASSOS)).powi(3);
    for (k, b) in botoes.iter().enumerate() {
        let x = (k as f32 * l + (l - lado) / 2.0).round();
        let y = ((a - lado) / 2.0).round();
        match b {
            // O traco da divisoria toma espaco a direita; o icone fica no centro do que sobra.
            Botao::Relatar => t.icone(Icone::Inseto, Area::nova(x - escala.round(), y, lado, lado), [255; 3]),
            // Traco mais grosso que o do inseto: e um convite, e o verde fino some no escuro.
            Botao::Atualizar => t.icone_com_traco(Icone::Importar, Area::nova(x, y - (1.0 - entrada) * 8.0 * escala, lado, lado), 2.5, [(255.0 * entrada) as u8; 3]),
        }
    }
    let fio = escala.round().max(1.0) as usize;
    let (topo, base) = ((a * 0.28).round() as usize, (a * 0.72).round() as usize);
    let largura = t.largura;
    for (i, p) in t.pixels.iter_mut().enumerate() {
        let (x, y) = (i % largura, i / largura);
        let aqui = ap.em(x as i32, largura as i32);
        let fundo = if ap.apertado == Some(aqui) { 0.16 } else if ap.sobre == Some(aqui) { 0.10 } else { 0.0 };
        let no_fio = x >= largura - fio && (topo..base).contains(&y);
        let cobertura = if no_fio { 0.35 } else { f32::from(p[0]) / 255.0 };
        // Alfa minimo: com zero, o clique passaria para a barra.
        let alfa = (cobertura + fundo * (1.0 - cobertura)).max(1.0 / 255.0);
        // So o traco tem a cor do botao; o realce do fundo e neutro, como o dos botoes do Windows.
        let frente = if aqui == Botao::Atualizar { verde } else { cor };
        let canal = |c: usize| (f32::from(frente[c]) * cobertura + f32::from(cor[c]) * fundo * (1.0 - cobertura)).round() as u8;
        *p = [canal(2), canal(1), canal(0), (alfa * 255.0).round() as u8];
    }
}
fn mudar(f: impl FnOnce(&mut Barra)) {
    let mudou = com(|b| {
        let antes = b.aparencia;
        f(b);
        b.aparencia != antes
    });
    if mudou == Some(true) {
        pintar();
        com(|b| (b.acordar)());
    }
}

fn clicar(qual: Botao) {
    com(|b| {
        b.clicou = Some(qual);
        (b.acordar)();
    });
}

fn ponto(l: LPARAM) -> (i32, i32) {
    (i32::from(l as i16), i32::from((l >> 16) as i16))
}

unsafe extern "system" fn no_botao(janela: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        // Clicar nao rouba o foco da janela nem a traz para a frente sozinha.
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: janela, dwHoverTime: 0 };
            // SAFETY: estrutura completa; pede o aviso de saida do mouse.
            unsafe { TrackMouseEvent(&mut t) };
            let (x, y) = ponto(l);
            let arrastou = com(|b| b.desceu.is_some_and(|(_, a, c)| (x - a).abs() > 6 || (y - c).abs() > 6)).unwrap_or(false);
            if arrastou {
                let principal = com(|b| {
                    b.desceu = None;
                    b.principal
                });
                mudar(|b| b.aparencia.apertado = None);
                if let Some(p) = principal {
                    let mut c = POINT::default();
                    // SAFETY: entrega o arrasto a barra de titulo da propria janela.
                    unsafe {
                        ReleaseCapture();
                        GetCursorPos(&mut c);
                        PostMessageW(p, WM_NCLBUTTONDOWN, HTCAPTION as usize, ((c.y << 16) | (c.x & 0xffff)) as LPARAM);
                    }
                }
            } else {
                mudar(|b| b.aparencia.sobre = Some(b.aparencia.em(x, b.lugar.2)));
            }
            return 0;
        }
        MOUSE_SAIU => mudar(|b| b.aparencia.sobre = None),
        WM_LBUTTONDOWN => {
            // SAFETY: captura para a propria janela, solta ao subir o botao.
            unsafe { SetCapture(janela) };
            let (x, y) = ponto(l);
            mudar(|b| {
                let qual = b.aparencia.em(x, b.lugar.2);
                (b.desceu, b.aparencia.apertado) = (Some((qual, x, y)), Some(qual));
            });
            return 0;
        }
        WM_LBUTTONUP => {
            let (x, y) = ponto(l);
            let dentro = com(|b| b.desceu.take().map(|d| d.0).filter(|q| (0..b.lugar.2).contains(&x) && (0..b.lugar.3).contains(&y) && b.aparencia.em(x, b.lugar.2) == *q)).flatten();
            // SAFETY: solta a captura pedida acima.
            unsafe { ReleaseCapture() };
            mudar(|b| b.aparencia.apertado = None);
            if let Some(qual) = dentro {
                if let Some(p) = com(|b| b.principal) {
                    // SAFETY: a janela da propria thread, depois de um clique do usuario nela.
                    unsafe { SetForegroundWindow(p) };
                }
                clicar(qual);
            }
            return 0;
        }
        CAPTURA_PERDIDA => {
            com(|b| b.desceu = None);
            mudar(|b| b.aparencia.apertado = None);
        }
        WM_TIMER if w == RELOGIO_ENTRADA => {
            let acabou = com(|b| {
                if b.aparencia.seta > 0 {
                    b.aparencia.seta = (b.aparencia.seta + 1).min(PASSOS);
                }
                b.aparencia.seta == 0 || b.aparencia.seta == PASSOS
            });
            if acabou != Some(false) {
                // SAFETY: relogio desta janela.
                unsafe { KillTimer(janela, RELOGIO_ENTRADA) };
            }
            pintar();
            return 0;
        }
        WM_TIMER if w == RELOGIO_VOLTAR => {
            // SAFETY: relogio desta janela, que toca uma vez.
            unsafe { KillTimer(janela, RELOGIO_VOLTAR) };
            com(|b| b.lugar = (0, 0, 0, 0));
            acompanhar();
            return 0;
        }
        _ => {}
    }
    // SAFETY: repassa a mensagem como veio.
    unsafe { DefWindowProcW(janela, m, w, l) }
}

unsafe extern "system" fn na_principal(janela: HWND, m: u32, w: WPARAM, l: LPARAM, _id: usize, _dado: usize) -> LRESULT {
    if m == WM_SYSCOMMAND {
        let qual = match w & 0xFFF0 {
            COMANDO => Some(Botao::Relatar),
            COMANDO_ATUALIZAR => Some(Botao::Atualizar),
            _ => None,
        };
        if let Some(q) = qual {
            clicar(q);
            return 0;
        }
    }
    // SAFETY: o Windows e o winit tratam tudo primeiro; aqui so se observa.
    let r = unsafe { DefSubclassProc(janela, m, w, l) };
    match m {
        WM_WINDOWPOSCHANGED => {
            // SAFETY: consulta a propria janela.
            let maximizada = unsafe { IsZoomed(janela) != 0 };
            let trocou = com(|b| (std::mem::replace(&mut b.maximizada, maximizada) != maximizada, b.botao));
            if let Some((true, botao)) = trocou {
                // Durante a animacao o botao ficaria solto no ar.
                // SAFETY: janela propria.
                unsafe {
                    ShowWindow(botao, SW_HIDE);
                    SetTimer(botao, RELOGIO_VOLTAR, ANIMACAO_MS, None);
                }
            } else if com(|b| b.lugar.2 > 0) == Some(true) {
                acompanhar();
            } else if let Some((_, botao)) = trocou {
                // Voltando de minimizada ou escondida.
                // SAFETY: janela propria.
                unsafe { SetTimer(botao, RELOGIO_VOLTAR, ANIMACAO_MS, None) };
            }
        }
        WM_NCACTIVATE => mudar(|b| b.aparencia.ativa = w != 0),
        DPI_MUDOU | WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED | WM_SIZE => {
            com(|b| b.pintado = None);
            if com(|b| b.lugar.2 > 0) == Some(true) {
                acompanhar();
            }
        }
        WM_NCDESTROY => {
            // SAFETY: desfaz a subclasse criada em `instalar`. O botao e destruido pelo Windows junto com a dona.
            unsafe { RemoveWindowSubclass(janela, Some(na_principal), SUBCLASSE) };
            BARRA.with(|b| {
                if let Ok(mut b) = b.try_borrow_mut() {
                    *b = None;
                }
            });
        }
        _ => {}
    }
    r
}

#[cfg(test)]
mod testes {
    use super::*;

    const VERDE: Rgb = [74, 203, 126];

    fn pintar(ap: Aparencia, escala: f32) -> (usize, usize, Vec<[u8; 4]>) {
        let (l, a) = ((LARGURA * escala) as usize * ap.botoes().len(), (31.0 * escala) as usize);
        let mut q = Quadro::novo(l, a).unwrap();
        desenhar(&mut q, ap, [166, 174, 184], VERDE);
        let p = q.tela().pixels.to_vec();
        (l, a, p)
    }

    #[test]
    fn os_botoes_recebem_o_clique_e_o_fundo_aparece_por_baixo() {
        for seta in [0, PASSOS] {
            for escala in [1.0, 1.25, 1.5, 2.0] {
                let (l, a, p) = pintar(Aparencia { seta, ..Default::default() }, escala);
                assert!(p.iter().all(|p| p[3] > 0), "alfa zero deixaria o clique passar");
                assert!(p[0][3] <= 2, "o canto e da barra do Windows");
                assert!(p.iter().filter(|p| p[3] > 200).count() > 20, "o icone aparece");
                assert!(p[a / 2 * l + l - 1][3] > 60 && p[l - 1][3] <= 2, "a divisoria fica no meio da altura, sem tocar as bordas");
                assert!(p.iter().all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3]), "cor ja multiplicada pelo alfa");
            }
        }
    }

    #[test]
    fn seta_verde_a_esquerda_do_inseto_com_entrada_suave() {
        let verdes = |seta| {
            let (l, _, p) = pintar(Aparencia { seta, ..Default::default() }, 1.0);
            let v: Vec<usize> = p.iter().enumerate().filter(|(_, p)| p[3] > 120 && p[1] > p[2] + 40).map(|(i, _)| i % l).collect();
            assert!(v.iter().all(|x| *x < l / 2), "so a metade esquerda e verde");
            v.len()
        };
        assert!(verdes(PASSOS) > 20);
        assert!(verdes(1) < verdes(PASSOS));
        let ap = |seta| Aparencia { seta, ..Default::default() };
        assert_eq!((ap(0).em(10, 46), ap(PASSOS).em(10, 92), ap(PASSOS).em(60, 92), ap(PASSOS).em(91, 92)), (Botao::Relatar, Botao::Atualizar, Botao::Relatar, Botao::Relatar));
    }

    #[test]
    fn encosta_nos_botoes_e_nao_passa_da_tela() {
        let r = |left, top, bottom| RECT { left, top, right: left + 138, bottom };
        assert_eq!(lugar_do_botao(r(1443, 140, 170), i32::MIN, 1.0, 1), (1397, 140, 46, 30));
        assert_eq!(lugar_do_botao(r(1443, 140, 170), i32::MIN, 1.0, 2), (1351, 140, 92, 30), "a seta cresce para a esquerda");
        assert_eq!(lugar_do_botao(r(1773, -8, 22), 0, 1.0, 1), (1727, 0, 46, 22), "maximizada");
        assert_eq!(lugar_do_botao(r(5000, -1091, -1046), -1080, 1.5, 1), (4931, -1080, 69, 34), "monitor de cima, a 150%");
    }

    #[test]
    fn realce_muda_so_o_botao_certo() {
        let canto = |ap: Aparencia, x: usize| pintar(Aparencia { seta: PASSOS, ..ap }, 1.0).2[x][3];
        let sobre = Aparencia { sobre: Some(Botao::Atualizar), ..Default::default() };
        let apertado = Aparencia { apertado: Some(Botao::Atualizar), ..sobre };
        assert!(canto(Aparencia::default(), 0) < canto(sobre, 0) && canto(sobre, 0) < canto(apertado, 0));
        assert_eq!(canto(apertado, 50), canto(Aparencia::default(), 50));
    }
    #[test]
    fn comando_do_menu_respeita_a_regra_do_windows() {
        const { assert!(COMANDO < 0xF000 && COMANDO & 0xF == 0 && COMANDO_ATUALIZAR < 0xF000 && COMANDO_ATUALIZAR & 0xF == 0) };
    }
}
