//! Icone perto do relogio: menu, baterias e avisos. So Win32: uma janela escondida que dorme em GetMessage.
//! Toda conversa com o servico acontece em uma thread curta, para nada aqui travar a barra de tarefas.
use crate::bateria::{self, Alerta, Avisado, Faixa, Motivo, Vigia};
use crate::comunicacao::Servico;
use crate::menu::{self, Aparencia, Cores, Item, Itens, Menu};
use crate::pintura::{Area, Tela};
use crate::simulacao::{Cena, Simulacao};
use crate::{icones, jogo, logo, win};
use matiz_nucleo::atualizacao::{Atualizacao, ModoAtualizacao};
use matiz_nucleo::cliente::Cliente;
use matiz_nucleo::{presets, Bateria, EstadoBateria, Iluminacao, ModoJogo, Pedido, Preferencias, Preset, Resposta};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASSE: &str = "MatizBandeja";
const ID_ICONE: u32 = 1;
const MSG_ICONE: u32 = WM_APP + 1;
/// Resposta do servico; LPARAM: `Box<Option<Dados>>`.
const MSG_DADOS: u32 = WM_APP + 2;
/// Falha de um pedido; LPARAM: `Box<String>`.
const MSG_FALHA: u32 = WM_APP + 3;
/// A janela do Matiz viu a instalacao comecar.
pub const MSG_INSTALANDO: u32 = WM_APP + 4;

const RELOGIO_CONSULTA: usize = 1;
const RELOGIO_AVISOS: usize = 2;
const RELOGIO_JOGO: usize = 3;
/// Uma segunda olhada depois da troca de janela: muito jogo abre pequeno e so depois cobre a tela.
const RELOGIO_JOGO_LOGO: usize = 4;
const RELOGIO_CONSULTA_LOGO: usize = 5;
const INTERVALO: u32 = 60_000;
const INTERVALO_CARREGANDO: u32 = 30_000;
/// Com o simulador, as mudancas aparecem logo.
const INTERVALO_PREVIA: u32 = 3_000;
/// Durante uma atualizacao, para saber logo se ela terminou mal.
const INTERVALO_ATUALIZANDO: u32 = 1_000;
/// Sem noticia por este tempo, a instalacao nao esta mais acontecendo.
const INSTALACAO: Duration = Duration::from_secs(180);
/// Entre dois avisos seguidos, para um nao apagar o outro.
const ENTRE_AVISOS: u32 = 7_000;

const CMD_ABRIR: usize = 1;
const CMD_LUZES: usize = 2;
const CMD_SINCRONIZAR: usize = 3;
const CMD_SAIR: usize = 4;
const CMD_INICIAR: usize = 5;
const CMD_BATERIA: usize = 6;
const CMD_ATUALIZAR: usize = 7;
/// Um por modo, na ordem de `MODOS`.
const CMD_JOGO: usize = 20;
const CMD_PRESET: usize = 100;

const MODOS: [(ModoJogo, &str); 3] = [(ModoJogo::Desligado, "Desligado"), (ModoJogo::Automatico, "Automático"), (ModoJogo::Sempre, "Sempre")];

#[link(name = "user32")]
extern "system" {
    fn SetProcessDpiAwarenessContext(contexto: isize) -> i32;
    fn GetDpiForWindow(janela: HWND) -> u32;
}

/// So existe com `--previa`: o servico de mentira, dentro do proprio processo.
static SIMULADO: OnceLock<Mutex<Simulacao>> = OnceLock::new();
static TEMA_FORCADO: OnceLock<Cores> = OnceLock::new();

/// O que o servico contou. `extra` so vem na consulta completa, feita ao abrir o menu.
struct Dados {
    ligado: bool,
    baterias: Vec<Bateria>,
    preferencias: Preferencias,
    atualizacao: Atualizacao,
    extra: Option<Extra>,
}

#[derive(Default, Clone, Debug, PartialEq)]
struct Extra {
    global: Iluminacao,
    /// Todos, em ordem; a posicao faz parte do comando.
    presets: Vec<(String, Iluminacao)>,
    /// Nome do grupo e quantos presets seguidos ele tem. O primeiro, se houver, e o do usuario.
    grupos: Vec<(String, usize)>,
    jogo_ativo: bool,
}

/// Copia da ultima resposta, para o menu abrir na hora.
#[derive(Default, Debug)]
struct Foto {
    conectado: bool,
    ligado: bool,
    baterias: Vec<Bateria>,
    preferencias: Preferencias,
    atualizacao: Atualizacao,
    extra: Extra,
}

#[derive(Default)]
struct Bandeja {
    icone: HICON,
    faixa_do_icone: Option<Faixa>,
    dica: String,
    barra_recriada: u32,
    foto: Foto,
    vigia: Vigia,
    fila: VecDeque<Alerta>,
    /// Ha um aviso na tela ha menos de `ENTRE_AVISOS`.
    avisando: bool,
    icone_do_aviso: HICON,
    falhas: u8,
    consulta: Option<Instant>,
    intervalo: u32,
    menu_aberto: bool,
    reabrir: bool,
    jogo: jogo::Vigia,
    /// Existe enquanto o modo for Automatico.
    gancho: Option<win::TrocaDeJanela>,
    /// Versao do ultimo aviso de atualizacao.
    avisada: Option<String>,
    /// O balao na tela e o da atualizacao: clicar nele atualiza.
    balao_atualiza: bool,
    /// A instalacao comecou: o icone saiu da barra, porque o instalador encerra este processo sem dar tempo de tira-lo e
    /// ele ficaria la, morto. O processo segue vivo para o instalador saber que precisa reabri-lo.
    instalando: Option<Instant>,
}

thread_local! {
    static BANDEJA: RefCell<Bandeja> = RefCell::new(Bandeja::default());
    /// Fora de `BANDEJA` porque o aviso de troca de janela pode chegar com ela emprestada.
    static JANELA: Cell<HWND> = const { Cell::new(null_mut()) };
}

/// Nenhuma chamada ao Windows que possa devolver mensagens acontece aqui dentro: o emprestimo seria pedido duas vezes.
fn com<R>(f: impl FnOnce(&mut Bandeja) -> R) -> R {
    BANDEJA.with_borrow_mut(f)
}

pub fn executar(argumentos: &[String]) {
    let previa = argumentos.iter().any(|a| a == "--previa");
    if previa {
        let valor = |nome: &str| argumentos.iter().position(|a| a == nome).and_then(|i| argumentos.get(i + 1)).map(String::as_str);
        let cena = valor("--cena").map(Cena::de_nome).unwrap_or_default();
        let _ = SIMULADO.set(Mutex::new(Simulacao::nova(cena)));
        let _ = match valor("--tema") {
            Some("claro") => TEMA_FORCADO.set(Cores::CLARO),
            Some("escuro") => TEMA_FORCADO.set(Cores::ESCURO),
            _ => Ok(()),
        };
    }
    let Some(_instancia) = win::InstanciaUnica::obter(if previa { r"Local\MatizBandejaPrevia" } else { r"Local\MatizBandeja" }) else { return };
    // SAFETY: chamadas de inicializacao da propria thread, com textos terminados em zero e estruturas vivas na pilha.
    unsafe {
        SetProcessDpiAwarenessContext(-4);
        permitir_menu_escuro();
        let classe = win::largo(CLASSE);
        let modulo = GetModuleHandleW(null());
        let registro = WNDCLASSW { lpfnWndProc: Some(janela), hInstance: modulo, lpszClassName: classe.as_ptr(), ..Default::default() };
        if RegisterClassW(&registro) == 0 {
            return;
        }
        // Janela comum escondida: uma janela so de mensagens nao receberia o TaskbarCreated.
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, classe.as_ptr(), classe.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), modulo, null());
        if hwnd.is_null() {
            return;
        }
        let recriada = RegisterWindowMessageW(win::largo("TaskbarCreated").as_ptr());
        com(|b| b.barra_recriada = recriada);
        JANELA.set(hwnd);
        atualizar_icone(hwnd);
        // A primeira consulta e a completa: traz os presets para o menu ja abrir pronto.
        consultar(hwnd, true);
        agendar(hwnd);
        let mut m = MSG::default();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        Shell_NotifyIconW(NIM_DELETE, &dados(hwnd));
        despedir();
        let (icone, aviso) = com(|b| (b.icone, b.icone_do_aviso));
        DestroyIcon(icone);
        DestroyIcon(aviso);
    }
}

/// Saindo no meio de um jogo: conta ao servico, sem esperar mais que um instante.
fn despedir() {
    let (gancho, jogando) = com(|b| (b.gancho.take(), b.jogo.em_jogo()));
    drop(gancho);
    if jogando {
        let t = std::thread::spawn(|| conversar(Duration::from_millis(300), &[Pedido::EmJogo(false)]));
        let limite = Instant::now() + Duration::from_secs(1);
        while !t.is_finished() && Instant::now() < limite {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// O Windows nao tem API publica para isso; sem estas funcoes so a moldura do menu continua clara.
fn permitir_menu_escuro() {
    // SAFETY: ordinais 135 e 136 de uxtheme existem desde o Windows 10 1903, com estas assinaturas; antes disso 135
    // tinha outra assinatura, tambem com um inteiro, e so devolvia um booleano.
    unsafe {
        let uxtheme = LoadLibraryW(win::largo("uxtheme.dll").as_ptr());
        if uxtheme.is_null() {
            return;
        }
        if let Some(f) = GetProcAddress(uxtheme, 135 as *const u8) {
            let definir_modo: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            // 1 segue o tema dos aplicativos; 2 e 3 forcam escuro e claro, so na previa.
            definir_modo(match TEMA_FORCADO.get() {
                Some(c) if *c == Cores::CLARO => 3,
                Some(_) => 2,
                None => 1,
            });
        }
        if let Some(f) = GetProcAddress(uxtheme, 136 as *const u8) {
            let atualizar_menus: unsafe extern "system" fn() = std::mem::transmute(f);
            atualizar_menus();
        }
    }
}

// ---------------------------------------------------------------- icone

/// Pixels BGRA do icone. Com bateria fraca, o ponto do proprio logotipo desce para o canto, cresce e fica da cor do aviso.
fn pixels_do_icone(lado: usize, faixa: Faixa) -> Vec<[u8; 4]> {
    const CANTO: f32 = 0.375;
    let alerta = matches!(faixa, Faixa::Fraca | Faixa::Critica);
    let mut pixels: Vec<[u8; 4]> = logo::rasterizar(lado, if alerta { CANTO } else { logo::MATIZ_PADRAO }).as_chunks::<4>().0.iter().map(|p| [p[2], p[1], p[0], p[3]]).collect();
    if alerta {
        let l = lado as f32;
        let (centro, raio) = (l * 0.76, l * 0.205);
        let mut t = Tela { largura: lado, altura: lado, pixels: &mut pixels };
        t.furar(centro, centro, raio + l * 0.06);
        t.disco(centro, centro, raio, Cores::ESCURO.da_faixa(faixa));
    }
    pixels
}

/// O periferico do aviso, com a pilha embaixo.
fn pixels_do_aviso(lado: usize, a: &Alerta) -> Vec<[u8; 4]> {
    let c = Cores::ESCURO;
    let l = lado as f32;
    let mut pixels = vec![[0; 4]; lado * lado];
    let mut t = Tela { largura: lado, altura: lado, pixels: &mut pixels };
    t.caixa(Area::nova(0.0, 0.0, l, l), l * 0.2, c.fundo);
    t.icone(icones::do_tipo(a.tipo), Area::nova(l * 0.22, l * 0.08, l * 0.56, l * 0.56), c.texto);
    let cor = match a.motivo {
        Motivo::Cheia => c.boa,
        Motivo::Fraca => c.alerta,
        Motivo::Critica => c.critica,
    };
    t.pilha(Area::nova(l * 0.25, l * 0.69, l * 0.52, l * 0.21), Some(a.nivel), cor, c.contorno);
    pixels
}

/// O logotipo como icone de janela. Quem pede destroi.
pub fn icone_do_matiz(lado: usize) -> HICON {
    criar_icone(lado, &pixels_do_icone(lado, Faixa::Apagada))
}

fn criar_icone(lado: usize, pixels: &[[u8; 4]]) -> HICON {
    let mascara = vec![0u8; lado.div_ceil(16) * 2 * lado];
    let l = lado as i32;
    // SAFETY: os vetores tem o tamanho exato dos bitmaps e CreateIconIndirect copia os dois.
    unsafe {
        let cor = CreateBitmap(l, l, 1, 32, pixels.as_ptr().cast());
        let mascara = CreateBitmap(l, l, 1, 1, mascara.as_ptr().cast());
        let icone = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mascara, hbmColor: cor });
        DeleteObject(cor);
        DeleteObject(mascara);
        icone
    }
}

fn copiar(destino: &mut [u16], texto: &str) {
    let limite = destino.len() - 1;
    for (d, c) in destino.iter_mut().zip(texto.encode_utf16().take(limite)) {
        *d = c;
    }
}

fn dados(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: ID_ICONE, ..Default::default() }
}

fn mostrar_icone(hwnd: HWND, acao: NOTIFY_ICON_MESSAGE) {
    let mut d = dados(hwnd);
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    d.uCallbackMessage = MSG_ICONE;
    com(|b| {
        d.hIcon = b.icone;
        copiar(&mut d.szTip, &b.dica);
    });
    // SAFETY: estrutura completa e viva durante a chamada.
    unsafe { Shell_NotifyIconW(acao, &d) };
}

/// Com a instalacao em andamento, fica fora ate o servico dizer outra coisa (falhou) ou sumir por tempo demais.
fn segue_instalando(desde: Option<Instant>, respondeu: bool, a: &Atualizacao, agora: Instant) -> Option<Instant> {
    match a {
        Atualizacao::Instalando { .. } if respondeu => desde.or(Some(agora)),
        _ if respondeu => None,
        _ => desde.filter(|d| agora.saturating_duration_since(*d) < INSTALACAO),
    }
}

fn definir_instalando(hwnd: HWND, novo: Option<Instant>) {
    let antes = com(|b| std::mem::replace(&mut b.instalando, novo));
    if antes.is_some() == novo.is_some() {
        return;
    }
    if novo.is_some() {
        // SAFETY: estrutura completa; tira o icone desta janela.
        unsafe { Shell_NotifyIconW(NIM_DELETE, &dados(hwnd)) };
    } else {
        // O icone nao existe mais no Windows: e criado de novo.
        com(|b| b.faixa_do_icone = None);
        atualizar_icone(hwnd);
    }
    agendar(hwnd);
}

/// Refaz o desenho e a dica so quando algo mudou.
fn atualizar_icone(hwnd: HWND) {
    if com(|b| b.instalando.is_some()) {
        return;
    }
    let (faixa, dica, antes, mesma_dica) = com(|b| {
        let f = &b.foto;
        let visiveis: &[Bateria] = if f.preferencias.mostrar_baterias { &f.baterias } else { &[] };
        let dica = bateria::dica(visiveis);
        let mesma = dica == b.dica;
        (bateria::pior(visiveis, f.preferencias.nivel_bateria_fraca), dica, b.faixa_do_icone, mesma)
    });
    let redesenhar = antes != Some(faixa);
    if !redesenhar && mesma_dica {
        return;
    }
    let mut velho = null_mut();
    if redesenhar {
        // SAFETY: leitura de metrica do sistema.
        let lado = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as usize;
        let novo = criar_icone(lado, &pixels_do_icone(lado, faixa));
        velho = com(|b| {
            b.faixa_do_icone = Some(faixa);
            std::mem::replace(&mut b.icone, novo)
        });
    }
    com(|b| b.dica = dica);
    mostrar_icone(hwnd, if antes.is_none() { NIM_ADD } else { NIM_MODIFY });
    if !velho.is_null() {
        // SAFETY: o Windows ja copiou o novo; o antigo nao e mais usado.
        unsafe { DestroyIcon(velho) };
    }
}

// ---------------------------------------------------------------- avisos

fn balao(hwnd: HWND, titulo: &str, texto: &str, icone: HICON) {
    com(|b| b.balao_atualiza = false);
    let mut d = dados(hwnd);
    d.uFlags = NIF_INFO;
    // Com o Nao incomodar ligado, o Windows guarda o aviso na central sem mostrar nada na tela. NIIF_RESPECT_QUIET_TIME
    // faria ele ser descartado de vez. Sem som: e um lembrete, nao um alarme.
    d.dwInfoFlags = if icone.is_null() { NIIF_WARNING } else { NIIF_USER | NIIF_LARGE_ICON | NIIF_NOSOUND };
    d.hBalloonIcon = icone;
    copiar(&mut d.szInfoTitle, titulo);
    copiar(&mut d.szInfo, texto);
    // SAFETY: estrutura completa; o icone vive ate o proximo aviso.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

fn avisar_proximo(hwnd: HWND) {
    let proximo = com(|b| {
        let a = b.fila.pop_front();
        b.avisando = a.is_some();
        a
    });
    let Some(a) = proximo else {
        // SAFETY: relogio desta janela; nao existir nao e erro.
        unsafe { KillTimer(hwnd, RELOGIO_AVISOS) };
        return;
    };
    // SAFETY: leitura de metrica do sistema.
    let lado = (unsafe { GetSystemMetrics(SM_CXICON) } * 2).clamp(64, 256) as usize;
    let icone = criar_icone(lado, &pixels_do_aviso(lado, &a));
    balao(hwnd, &a.titulo(), a.texto(), icone);
    let velho = com(|b| std::mem::replace(&mut b.icone_do_aviso, icone));
    // SAFETY: o icone do aviso anterior ja foi copiado pelo Windows; o relogio pertence a esta janela.
    unsafe {
        if !velho.is_null() {
            DestroyIcon(velho);
        }
        SetTimer(hwnd, RELOGIO_AVISOS, ENTRE_AVISOS, None);
    }
}

/// So existe para nao abrir nada a partir da previa.
fn atualizar() {
    if SIMULADO.get().is_none() {
        win::abrir_para_atualizar();
    }
}

/// Um aviso por versao, e nunca por cima de um jogo: nesse caso fica para a proxima consulta.
fn pode_avisar(a: &Atualizacao, modo: ModoAtualizacao, avisada: Option<&str>, jogando: bool) -> Option<String> {
    let Atualizacao::Disponivel { versao, .. } = a else { return None };
    (modo != ModoAtualizacao::Desligado && !jogando && avisada != Some(versao)).then(|| versao.clone())
}

fn avisar_atualizacao(hwnd: HWND) {
    let (versao, modo) = com(|b| {
        let f = &b.foto;
        let jogando = b.jogo.em_jogo() || f.extra.jogo_ativo && f.preferencias.modo_jogo == ModoJogo::Automatico;
        let v = if b.avisando || b.menu_aberto { None } else { pode_avisar(&f.atualizacao, f.preferencias.atualizacoes, b.avisada.as_deref(), jogando) };
        (v, f.preferencias.atualizacoes)
    });
    let Some(versao) = versao else { return };
    let (previa, chave) = (SIMULADO.get().is_some(), format!("atualizacao:{versao}"));
    if !previa && win::dispensado(&chave) {
        return com(|b| b.avisada = Some(versao));
    }
    // Com o Modo de Jogo desligado ninguem vigia os jogos; a pergunta e feita so agora, uma vez.
    if jogo::agora() {
        return;
    }
    // SAFETY: leitura de metrica do sistema.
    let lado = (unsafe { GetSystemMetrics(SM_CXICON) } * 2).clamp(64, 256) as usize;
    let icone = icone_do_matiz(lado);
    let texto = if modo == ModoAtualizacao::Automatico { "Ele se atualiza quando você abrir a janela. Para atualizar agora, clique aqui." } else { "Clique aqui para atualizar, ou deixe para depois." };
    balao(hwnd, &format!("Matiz {versao} disponível"), texto, icone);
    if !previa {
        win::dispensar(&chave, true);
    }
    let velho = com(|b| {
        (b.avisada, b.balao_atualiza) = (Some(versao), true);
        std::mem::replace(&mut b.icone_do_aviso, icone)
    });
    if !velho.is_null() {
        // SAFETY: o icone do aviso anterior ja foi copiado pelo Windows.
        unsafe { DestroyIcon(velho) };
    }
}

fn vigiar(hwnd: HWND) {
    let previa = SIMULADO.get().is_some();
    let (mostrar, memoria) = com(|b| {
        let novos = b.vigia.observar(&b.foto.baterias, &b.foto.preferencias, |id| if previa { None } else { win::lembrado(id).map(Avisado::de_bits) });
        b.fila.extend(novos);
        (!b.avisando && !b.fila.is_empty(), b.vigia.memoria().map(|(k, v)| (k.to_owned(), v.para_bits())).collect::<Vec<_>>())
    });
    if !previa {
        for (id, bits) in memoria {
            if win::lembrado(&id) != Some(bits) {
                win::lembrar(&id, bits);
            }
        }
    }
    if mostrar {
        avisar_proximo(hwnd);
    }
}

// ---------------------------------------------------------------- servico

/// Manda um valor para a janela principal a partir de outra thread.
fn entregar<T>(hwnd: usize, mensagem: u32, valor: T) {
    let p = Box::into_raw(Box::new(valor));
    // SAFETY: se a janela nao existir mais, o valor volta para ca e e liberado; senao, quem recebe assume a posse.
    unsafe {
        if PostMessageW(hwnd as HWND, mensagem, 0, p as LPARAM) == 0 {
            drop(Box::from_raw(p));
        }
    }
}

fn em_thread(tarefa: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(tarefa);
}

/// Uma conexao por conversa, fechada em seguida, para nao ocupar vaga no pipe.
fn conversar(prazo: Duration, pedidos: &[Pedido]) -> io::Result<Resposta> {
    fn seguir(servico: &mut dyn Servico, pedidos: &[Pedido]) -> io::Result<Resposta> {
        let mut ultima = Resposta::Ok;
        for p in pedidos {
            ultima = servico.pedir(p)?;
            if let Resposta::Erro(_) = ultima {
                break;
            }
        }
        Ok(ultima)
    }
    match SIMULADO.get() {
        Some(s) => seguir(&mut *s.lock().unwrap_or_else(|e| e.into_inner()), pedidos),
        None => seguir(&mut Cliente::conectar(prazo)?, pedidos),
    }
}

fn juntar(global: Iluminacao, meus: Vec<Preset>, jogo_ativo: bool) -> Extra {
    let mut extra = Extra { global, jogo_ativo, ..Default::default() };
    let meus = (!meus.is_empty()).then_some(("Meus presets", meus));
    for (nome, lista) in meus.into_iter().chain(presets::categorias()) {
        extra.grupos.push((nome.to_owned(), lista.len()));
        extra.presets.extend(lista.into_iter().map(|p| (p.nome, p.iluminacao)));
    }
    extra
}

fn consultar(hwnd: HWND, completa: bool) {
    // Uma consulta por vez; se o servico engasgou, tenta de novo depois de um tempo.
    let livre = com(|b| {
        let livre = completa || b.consulta.is_none_or(|q| q.elapsed() > Duration::from_secs(150));
        if livre {
            b.consulta = Some(Instant::now());
        }
        livre
    });
    if !livre {
        return;
    }
    let destino = hwnd as usize;
    em_thread(move || {
        let pedido = if completa { Pedido::Estado } else { Pedido::Baterias };
        let dados = match conversar(Duration::from_millis(250), &[pedido]) {
            Ok(Resposta::Baterias { lista, preferencias, ligado, atualizacao }) => Some(Dados { ligado, baterias: lista, preferencias, atualizacao, extra: None }),
            Ok(Resposta::Estado(e)) => {
                let extra = Some(juntar(e.config.global, e.config.presets, e.modo_jogo_ativo));
                Some(Dados { ligado: e.config.ligado, baterias: e.baterias, preferencias: e.config.preferencias, atualizacao: e.atualizacao, extra })
            }
            _ => None,
        };
        entregar(destino, MSG_DADOS, dados);
    });
}

fn agendar(hwnd: HWND) {
    let ms = com(|b| {
        let carregando = b.foto.baterias.iter().any(|b| b.estado == EstadoBateria::Carregando);
        let ms = if b.instalando.is_some() || matches!(b.foto.atualizacao, Atualizacao::Baixando { .. }) {
            INTERVALO_ATUALIZANDO
        } else if SIMULADO.get().is_some() {
            INTERVALO_PREVIA
        } else if carregando {
            INTERVALO_CARREGANDO
        } else {
            INTERVALO
        };
        (std::mem::replace(&mut b.intervalo, ms) != ms).then_some(ms)
    });
    if let Some(ms) = ms {
        // SAFETY: relogio desta janela; o mesmo numero substitui o anterior.
        unsafe { SetTimer(hwnd, RELOGIO_CONSULTA, ms, None) };
    }
}

fn receber(hwnd: HWND, dados: Option<Dados>) {
    let respondeu = dados.is_some();
    com(|b| {
        b.consulta = None;
        match dados {
            Some(d) => {
                b.falhas = 0;
                b.foto.conectado = true;
                (b.foto.ligado, b.foto.baterias, b.foto.preferencias, b.foto.atualizacao) = (d.ligado, d.baterias, d.preferencias, d.atualizacao);
                if let Some(e) = d.extra {
                    b.foto.extra = e;
                }
            }
            None => {
                b.falhas = b.falhas.saturating_add(1);
                // Uma falha solta pode ser so o pipe ocupado; com o menu na tela, a resposta precisa ser honesta ja.
                if b.falhas >= 2 || b.menu_aberto {
                    b.foto.conectado = false;
                    b.foto.baterias.clear();
                }
            }
        }
    });
    let instalando = com(|b| segue_instalando(b.instalando, respondeu, &b.foto.atualizacao, Instant::now()));
    definir_instalando(hwnd, instalando);
    if instalando.is_some() {
        return;
    }
    vigiar(hwnd);
    atualizar_icone(hwnd);
    agendar(hwnd);
    acompanhar_jogos(hwnd);
    avisar_atualizacao(hwnd);
    if com(|b| b.menu_aberto) {
        let novos = com(|b| itens(&b.foto));
        if !menu::atualizar(novos) {
            com(|b| b.reabrir = true);
            // SAFETY: fecha o menu desta thread; `abrir_menu` o monta de novo no mesmo lugar.
            unsafe { EndMenu() };
        }
    }
}

fn pedir(hwnd: HWND, pedidos: Vec<Pedido>) {
    let hwnd = hwnd as usize;
    em_thread(move || match conversar(Duration::from_secs(1), &pedidos) {
        Ok(Resposta::Erro(m)) => entregar(hwnd, MSG_FALHA, m),
        Ok(_) => {}
        Err(_) => entregar(hwnd, MSG_FALHA, "O serviço do Matiz não respondeu.".to_string()),
    });
}

// ---------------------------------------------------------------- menu

fn itens(f: &Foto) -> Itens {
    let mut m: Itens = Vec::new();
    if f.conectado && f.preferencias.mostrar_baterias && !f.baterias.is_empty() {
        m.extend(f.baterias.iter().map(|b| (CMD_BATERIA, Item::Bateria(b.clone()))));
        m.push((0, Item::Separador));
    }
    m.push((CMD_ABRIR, Item::Comando { texto: "Abrir Matiz".into(), forte: true, marcado: false }));
    if f.conectado {
        match &f.atualizacao {
            Atualizacao::Baixando { versao, .. } | Atualizacao::Instalando { versao } => m.push((0, Item::Info(format!("Atualizando para {versao}")))),
            a => m.extend(a.disponivel().map(|v| (CMD_ATUALIZAR, Item::comando(&format!("Atualizar para {v}"))))),
        }
    }
    m.push((0, Item::Separador));
    if f.conectado {
        m.push((CMD_LUZES, Item::comando(if f.ligado { "Desligar luzes" } else { "Ligar luzes" })));
        if !f.extra.presets.is_empty() {
            m.push((0, Item::Submenu { texto: "Presets".into(), destaque: f.extra.presets.iter().any(|p| p.1 == f.extra.global), itens: por_grupo(&f.extra) }));
        }
        m.push((CMD_SINCRONIZAR, Item::comando("Sincronizar tudo")));
        m.push((0, Item::Separador));
        let modos = MODOS.iter().enumerate().map(|(k, (modo, nome))| (CMD_JOGO + k, Item::Comando { texto: (*nome).into(), forte: false, marcado: *modo == f.preferencias.modo_jogo })).collect();
        m.push((0, Item::Submenu { texto: "Modo de Jogo".into(), destaque: false, itens: modos }));
        if f.extra.jogo_ativo {
            m.push((0, Item::Info("Ativo: as luzes estão aliviando o PC".into())));
        }
    } else {
        m.push((CMD_INICIAR, Item::comando("Iniciar o serviço")));
    }
    m.push((0, Item::Separador));
    m.push((CMD_SAIR, Item::comando("Sair da bandeja")));
    m
}

/// Um submenu por grupo: a lista inteira nao cabe na tela.
fn por_grupo(e: &Extra) -> Itens {
    let mut inicio = 0;
    let mut grupos = Vec::new();
    for (nome, quantos) in &e.grupos {
        let lista = e.presets.iter().enumerate().skip(inicio).take(*quantos);
        let destaque = lista.clone().any(|(_, p)| p.1 == e.global);
        let itens = lista.map(|(k, (nome, i))| (CMD_PRESET + k, Item::Comando { texto: nome.clone(), forte: false, marcado: *i == e.global })).collect();
        grupos.push((0, Item::Submenu { texto: nome.clone(), destaque, itens }));
        inicio += quantos;
    }
    grupos
}
fn abrir_menu(hwnd: HWND) {
    if com(|b| std::mem::replace(&mut b.menu_aberto, true)) {
        return;
    }
    let mut p = POINT::default();
    // SAFETY: a janela escondida vai para o monitor do clique, para o menu usar a escala dele.
    let dpi = unsafe {
        GetCursorPos(&mut p);
        SetWindowPos(hwnd, null_mut(), p.x, p.y, 0, 0, SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE);
        GetDpiForWindow(hwnd)
    };
    // Abre ja com o ultimo valor; a resposta nova entra por baixo, com o menu na tela.
    consultar(hwnd, true);
    let comando = loop {
        let (linhas, nivel) = com(|b| {
            b.reabrir = false;
            (itens(&b.foto), b.foto.preferencias.nivel_bateria_fraca)
        });
        let cores = TEMA_FORCADO.get().copied().unwrap_or_else(Cores::do_windows);
        let comando = Menu::montar(linhas, Aparencia::nova(cores, dpi, nivel)).mostrar(hwnd, p.x, p.y);
        if comando != 0 || !com(|b| b.reabrir) {
            break comando;
        }
    };
    com(|b| b.menu_aberto = false);
    executar_comando(hwnd, comando);
}

fn executar_comando(hwnd: HWND, comando: usize) {
    let pedidos = com(|b| pedidos_do(comando, &b.foto));
    match comando {
        CMD_ABRIR | CMD_BATERIA => win::abrir_interface(),
        CMD_ATUALIZAR => atualizar(),
        // SAFETY: janela desta thread.
        CMD_SAIR => unsafe {
            DestroyWindow(hwnd);
        },
        CMD_INICIAR => {
            let destino = hwnd as usize;
            em_thread(move || {
                if let Err(m) = win::iniciar_servico() {
                    entregar(destino, MSG_FALHA, m);
                }
            });
        }
        c if (CMD_JOGO..CMD_JOGO + MODOS.len()).contains(&c) => mudar_modo(hwnd, MODOS[c - CMD_JOGO].0),
        _ if !pedidos.is_empty() => pedir(hwnd, pedidos),
        _ => {}
    }
}

/// Muda so o modo, sobre as preferencias que o servico tem agora: a interface pode ter mexido nas outras.
fn mudar_modo(hwnd: HWND, modo: ModoJogo) {
    com(|b| b.foto.preferencias.modo_jogo = modo);
    acompanhar_jogos(hwnd);
    let destino = hwnd as usize;
    em_thread(move || {
        let prazo = Duration::from_secs(1);
        let r = conversar(prazo, &[Pedido::Baterias]).and_then(|r| match r {
            Resposta::Baterias { preferencias, .. } => conversar(prazo, &[Pedido::DefinirPreferencias(Preferencias { modo_jogo: modo, ..preferencias })]),
            outra => Ok(outra),
        });
        match r {
            Ok(Resposta::Erro(m)) => entregar(destino, MSG_FALHA, m),
            Ok(_) => {}
            Err(_) => entregar(destino, MSG_FALHA, "O serviço do Matiz não respondeu.".to_string()),
        }
    });
    // SAFETY: relogio desta janela, desligado quando toca.
    unsafe { SetTimer(hwnd, RELOGIO_CONSULTA_LOGO, 1_500, None) };
}

// ---------------------------------------------------------------- modo de jogo

/// Liga a vigia so no modo Automatico; nos outros nao ha gancho nem relogio.
fn acompanhar_jogos(hwnd: HWND) {
    let (quer, tem) = com(|b| (b.foto.conectado && b.foto.preferencias.modo_jogo == ModoJogo::Automatico, b.gancho.is_some()));
    if quer == tem {
        return;
    }
    // SAFETY: relogios desta janela; desligar um que nao existe nao e erro.
    unsafe {
        if quer {
            let gancho = win::TrocaDeJanela::acompanhar(trocou_de_janela);
            com(|b| b.gancho = gancho);
            SetTimer(hwnd, RELOGIO_JOGO, jogo::CADENCIA.as_millis() as u32, None);
        } else {
            let gancho = com(|b| b.gancho.take());
            drop(gancho);
            KillTimer(hwnd, RELOGIO_JOGO);
            KillTimer(hwnd, RELOGIO_JOGO_LOGO);
        }
    }
    conferir_jogo(hwnd);
}

unsafe extern "system" fn trocou_de_janela(_gancho: isize, _evento: u32, _janela: HWND, _objeto: i32, _filho: i32, _thread: u32, _hora: u32) {
    let hwnd = JANELA.get();
    if !hwnd.is_null() {
        // SAFETY: relogio da janela desta thread; o aviso chega pela mesma thread que criou o gancho.
        unsafe { SetTimer(hwnd, RELOGIO_JOGO_LOGO, 1_500, None) };
    }
}

fn conferir_jogo(hwnd: HWND) {
    let modo = com(|b| b.foto.preferencias.modo_jogo);
    let jogando = modo == ModoJogo::Automatico && jogo::agora();
    let Some(v) = com(|b| b.jogo.conferir(modo, jogando, Instant::now())) else { return };
    // Falha aqui nao incomoda ninguem: a proxima renovacao tenta de novo, e o aviso antigo vence sozinho no servico.
    em_thread(move || {
        let _ = conversar(Duration::from_millis(500), &[Pedido::EmJogo(v)]);
    });
    if v {
        // SAFETY: relogio desta janela, desligado quando toca.
        unsafe { SetTimer(hwnd, RELOGIO_CONSULTA_LOGO, 1_500, None) };
    }
}

fn pedidos_do(comando: usize, foto: &Foto) -> Vec<Pedido> {
    match comando {
        CMD_LUZES => vec![Pedido::Ligar(!foto.ligado)],
        CMD_SINCRONIZAR => vec![Pedido::SincronizarTudo],
        c if c >= CMD_PRESET => {
            let Some((_, i)) = foto.extra.presets.get(c - CMD_PRESET) else { return Vec::new() };
            let mut p = vec![Pedido::DefinirGlobal(i.clone())];
            if !foto.ligado {
                p.push(Pedido::Ligar(true));
            }
            p
        }
        _ => Vec::new(),
    }
}

unsafe extern "system" fn janela(hwnd: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(r) = menu::mensagem(m, w, l) {
        return r;
    }
    match m {
        MSG_ICONE => {
            match l as u32 {
                // No duplo clique o segundo so traz a janela recem-aberta para a frente.
                NIN_BALLOONUSERCLICK if com(|b| std::mem::take(&mut b.balao_atualiza)) => atualizar(),
                WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_BALLOONUSERCLICK => win::abrir_interface(),
                WM_RBUTTONUP | WM_CONTEXTMENU => abrir_menu(hwnd),
                _ => {}
            }
            0
        }
        MSG_DADOS if l != 0 => {
            // SAFETY: o ponteiro veio de `entregar`, que cedeu a posse; outra janela do mesmo usuario e a unica que poderia
            // forjar a mensagem, e ela ja tem os mesmos direitos deste processo.
            let d = unsafe { Box::from_raw(l as *mut Option<Dados>) };
            receber(hwnd, *d);
            0
        }
        MSG_FALHA if l != 0 => {
            // SAFETY: como em MSG_DADOS.
            let texto = unsafe { Box::from_raw(l as *mut String) };
            balao(hwnd, "Matiz", &texto, null_mut());
            0
        }
        MSG_INSTALANDO => {
            definir_instalando(hwnd, Some(Instant::now()));
            0
        }
        WM_TIMER => {
            match w {
                RELOGIO_CONSULTA => consultar(hwnd, false),
                RELOGIO_AVISOS => avisar_proximo(hwnd),
                RELOGIO_JOGO => conferir_jogo(hwnd),
                RELOGIO_JOGO_LOGO | RELOGIO_CONSULTA_LOGO => {
                    // SAFETY: estes tocam uma vez so.
                    unsafe { KillTimer(hwnd, w) };
                    if w == RELOGIO_JOGO_LOGO {
                        conferir_jogo(hwnd);
                    } else {
                        consultar(hwnd, false);
                    }
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            // SAFETY: encerra o laco desta thread.
            unsafe { PostQuitMessage(0) };
            0
        }
        // O Explorer reiniciou (ou a escala mudou) e esqueceu os icones.
        _ if m != 0 && BANDEJA.with(|b| b.try_borrow().is_ok_and(|b| b.barra_recriada == m)) => {
            com(|b| b.faixa_do_icone = None);
            atualizar_icone(hwnd);
            0
        }
        // SAFETY: repassa a mensagem recebida sem alteracao.
        _ => unsafe { DefWindowProcW(hwnd, m, w, l) },
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::{Cor, TipoDispositivo};

    fn foto(ligado: bool) -> Foto {
        let extra = juntar(Iluminacao::default(), vec![Preset { nome: "Meu & seu".into(), iluminacao: Iluminacao::fixa(Cor::BRANCO) }], false);
        let mouse = Bateria { id: "m".into(), nome: "PRO X 2".into(), tipo: TipoDispositivo::Mouse, nivel: Some(50), estado: EstadoBateria::Descarregando, idade_s: Some(1) };
        Foto { conectado: true, ligado, extra, baterias: vec![mouse], ..Default::default() }
    }

    #[test]
    fn comandos_viram_pedidos() {
        assert_eq!(pedidos_do(CMD_LUZES, &foto(true)), [Pedido::Ligar(false)]);
        assert_eq!(pedidos_do(CMD_SINCRONIZAR, &foto(true)), [Pedido::SincronizarTudo]);
        assert_eq!(pedidos_do(CMD_PRESET, &foto(true)).len(), 1);
        assert_eq!(pedidos_do(CMD_PRESET, &foto(false)).last(), Some(&Pedido::Ligar(true)), "preset acende as luzes");
        for c in [0, CMD_ABRIR, CMD_SAIR, CMD_BATERIA, CMD_JOGO, CMD_PRESET + 999] {
            assert!(pedidos_do(c, &foto(true)).is_empty());
        }
    }

    #[test]
    fn menu_tem_os_itens_certos() {
        let quantos = |f: &Foto| {
            Menu::montar(itens(f), Aparencia::nova(Cores::ESCURO, 96, 20)).quantos()
        };
        assert_eq!(quantos(&foto(true)), 11);
        let mut sem = foto(true);
        sem.preferencias.mostrar_baterias = false;
        assert_eq!(quantos(&sem), 9, "baterias escondidas nas preferencias");
        assert_eq!(quantos(&Foto::default()), 5);
        assert!(matches!(itens(&foto(true))[0].1, Item::Bateria(_)), "baterias no topo");
    }

    /// Retrato do menu, do icone e dos avisos em varias escalas, para conferir a olho:
    /// `MATIZ_RETRATOS=pasta cargo test -p matiz-app retratos -- --ignored`
    #[test]
    #[ignore = "gera imagens"]
    fn retratos() {
        let pasta = std::path::PathBuf::from(std::env::var("MATIZ_RETRATOS").unwrap());
        std::fs::write(pasta.join("codigo.txt"), matiz_nucleo::compartilhar::codificar(&presets::de_fabrica()[7])).unwrap();
        let salvar = |nome: &str, l: usize, a: usize, px: &[[u8; 4]]| {
            let pixels = px.iter().map(|p| eframe::egui::Color32::from_rgb(p[2], p[1], p[0])).collect();
            crate::captura::salvar(&pasta.join(nome), &eframe::egui::ColorImage::new([l, a], pixels)).unwrap();
        };
        for (tema, cores) in [("escuro", Cores::ESCURO), ("claro", Cores::CLARO)] {
            for dpi in [96, 144, 192] {
                let mut linhas: Itens = Vec::new();
                for cena in [Cena::Normal, Cena::Fraca, Cena::Desligado] {
                    let mut s = Simulacao::nova(cena);
                    let Ok(Resposta::Baterias { lista, .. }) = s.pedir(&Pedido::Baterias) else { unreachable!() };
                    linhas.extend(lista.into_iter().map(|b| (0, Item::Bateria(b))));
                }
                linhas.push((0, Item::Separador));
                let mut com_jogo = foto(true);
                com_jogo.extra.jogo_ativo = true;
                linhas.extend(itens(&com_jogo).into_iter().skip(2));
                let a = Aparencia::nova(cores, dpi, 20);
                let largura = linhas.iter().map(|(_, i)| a.medir(i).0).max().unwrap() as usize;
                let mut px = Vec::new();
                for (k, (_, i)) in linhas.iter().enumerate() {
                    let mut q = menu::Quadro::novo(largura, a.medir(i).1 as usize).unwrap();
                    a.pintar(&mut q, i, k == 1);
                    px.extend_from_slice(q.tela().pixels);
                }
                salvar(&format!("bandeja-menu-{tema}-{}.png", dpi * 100 / 96), largura, px.len() / largura, &px);
            }
        }
        // Icones sobre a cor da barra de tarefas escura e da clara.
        let (l, a) = (760, 280);
        let mut px = vec![[32u8, 32, 32, 255]; l * a];
        px[l * 140..].fill([243, 243, 243, 255]);
        let mut colar = |x0: usize, y0: usize, lado: usize, im: &[[u8; 4]]| {
            for (k, p) in im.iter().enumerate() {
                let d = &mut px[(y0 + k / lado) * l + x0 + k % lado];
                for c in 0..3 {
                    d[c] = ((p[c] as u32 * p[3] as u32 + d[c] as u32 * (255 - p[3] as u32)) / 255) as u8;
                }
            }
        };
        let alerta = |motivo, tipo, nivel| Alerta { motivo, nome: String::new(), tipo, nivel };
        let alertas = [alerta(Motivo::Fraca, TipoDispositivo::Mouse, 20), alerta(Motivo::Critica, TipoDispositivo::Headset, 10), alerta(Motivo::Cheia, TipoDispositivo::Headset, 100)];
        for y in [0, 140] {
            let mut x = 16;
            for lado in [16, 20, 24, 32] {
                for f in [Faixa::Boa, Faixa::Fraca, Faixa::Critica] {
                    colar(x, y + 16, lado, &pixels_do_icone(lado, f));
                    x += lado + 10;
                }
            }
            for (k, al) in alertas.iter().enumerate() {
                colar(420 + k * 110, y + 16, 96, &pixels_do_aviso(96, al));
            }
        }
        salvar("bandeja-icones.png", l, a, &px);
    }

    #[test]
    fn texto_longo_nao_estoura_o_campo() {
        let mut d = [0u16; 8];
        copiar(&mut d, "um texto maior que o campo");
        assert_eq!(d[7], 0);
    }

    #[test]
    fn atualizacao_no_menu_e_um_aviso_por_versao() {
        let disponivel = |v: &str| Atualizacao::Disponivel { versao: v.into(), novidades: Vec::new() };
        let mut f = foto(true);
        let tem = |f: &Foto| itens(f).into_iter().find(|i| i.0 == CMD_ATUALIZAR).map(|i| matches!(i.1, Item::Comando { texto, .. } if texto == "Atualizar para 1.5.1"));
        assert_eq!(tem(&f), None, "sem novidade, nenhuma linha");
        f.atualizacao = disponivel("1.5.1");
        assert_eq!(tem(&f), Some(true));
        f.atualizacao = Atualizacao::Falhou { texto: "x".into(), versao: Some("1.5.1".into()) };
        assert_eq!(tem(&f), Some(true), "da para tentar de novo");
        f.atualizacao = Atualizacao::Baixando { versao: "1.5.1".into(), recebidos: 1, total: 2 };
        assert!(tem(&f).is_none() && itens(&f).iter().any(|i| matches!(&i.1, Item::Info(t) if t == "Atualizando para 1.5.1")));

        let avisa = |a: &Atualizacao, avisada, jogando| pode_avisar(a, ModoAtualizacao::Avisar, avisada, jogando);
        assert_eq!(avisa(&disponivel("1.5.1"), None, false).as_deref(), Some("1.5.1"));
        assert_eq!(avisa(&disponivel("1.5.1"), Some("1.5.1"), false), None, "uma vez por versao");
        assert_eq!(avisa(&disponivel("1.5.2"), Some("1.5.1"), false).as_deref(), Some("1.5.2"));
        assert_eq!(avisa(&disponivel("1.5.1"), None, true), None, "nunca durante um jogo");
        assert_eq!(avisa(&f.atualizacao, None, false), None);
        assert_eq!(pode_avisar(&disponivel("1.5.1"), ModoAtualizacao::Desligado, None, false), None);
    }

    #[test]
    fn icone_sai_na_instalacao_e_volta_se_ela_falhar() {
        let t = Instant::now();
        let s = |n| t + Duration::from_secs(n);
        let instalando = Atualizacao::Instalando { versao: "1.5.1".into() };
        assert_eq!(segue_instalando(None, true, &instalando, t), Some(t));
        assert_eq!(segue_instalando(Some(t), true, &instalando, s(9)), Some(t));
        assert_eq!(segue_instalando(Some(t), false, &instalando, s(60)), Some(t), "o servico parado faz parte da troca");
        assert_eq!(segue_instalando(Some(t), false, &instalando, s(181)), None, "nao some para sempre");
        assert_eq!(segue_instalando(Some(t), true, &Atualizacao::Falhou { texto: "x".into(), versao: None }, s(9)), None);
        assert_eq!(segue_instalando(None, false, &instalando, t), None, "servico fora do ar, sem instalacao, mantem o icone");
    }

    #[test]
    fn presets_agrupados_sem_perder_nenhum() {
        let f = foto(true);
        let mut vistos = Vec::new();
        for (_, grupo) in por_grupo(&f.extra) {
            let Item::Submenu { texto, itens, .. } = grupo else { panic!("grupo sem submenu") };
            assert!(!itens.is_empty() && itens.len() <= 12, "{texto}: {}", itens.len());
            for (id, item) in itens {
                let Item::Comando { texto, .. } = item else { panic!() };
                assert_eq!(f.extra.presets[id - CMD_PRESET].0, texto, "o comando aplica o preset do nome");
                vistos.push(texto);
            }
        }
        assert_eq!(vistos.len(), presets::de_fabrica().len() + 1);
        assert_eq!(vistos[0], "Meu & seu", "os do usuario vem primeiro");
    }

    #[test]
    fn modo_de_jogo_marca_o_atual_e_mostra_quando_esta_ativo() {
        let mut f = foto(true);
        f.preferencias.modo_jogo = ModoJogo::Sempre;
        let marcado = |f: &Foto| itens(f).into_iter().find_map(|(_, i)| if let Item::Submenu { texto, itens, .. } = i { (texto == "Modo de Jogo").then(|| itens.into_iter().filter_map(|(id, i)| matches!(i, Item::Comando { marcado: true, .. }).then_some(id)).collect::<Vec<_>>()) } else { None });
        assert_eq!(marcado(&f), Some(vec![CMD_JOGO + 2]));
        let info = |f: &Foto| itens(f).iter().any(|i| matches!(i.1, Item::Info(_)));
        assert!(!info(&f));
        f.extra.jogo_ativo = true;
        assert!(info(&f));
    }

    #[test]
    fn ponto_no_icone_so_com_bateria_fraca() {
        let canto = |f| pixels_do_icone(32, f)[25 * 32 + 25];
        assert_eq!(canto(Faixa::Boa), pixels_do_icone(32, Faixa::Apagada)[25 * 32 + 25]);
        assert_eq!(canto(Faixa::Fraca), [92, 184, 240, 255]);
        assert_eq!(canto(Faixa::Critica), [94, 107, 255, 255]);
    }
}
