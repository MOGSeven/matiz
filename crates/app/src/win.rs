//! O pouco de Win32 que a interface e a bandeja compartilham.
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, RECT, WAIT_OBJECT_0};
use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TITULO: &str = "Matiz";
/// Classe padrao das janelas do winit; com o titulo, identifica a nossa (o Explorer aberto em C:\Matiz tem o mesmo titulo).
const CLASSE_WINIT: &str = "Window Class";

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: HWND, atributo: u32, valor: *const core::ffi::c_void, tamanho: u32) -> i32;
    fn DwmGetWindowAttribute(hwnd: HWND, atributo: u32, valor: *mut core::ffi::c_void, tamanho: u32) -> i32;
}

pub fn largo(texto: &str) -> Vec<u16> {
    texto.encode_utf16().chain(Some(0)).collect()
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: o handle veio de uma chamada que deu certo e so e fechado aqui.
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Segura o mutex nomeado enquanto o processo viver.
pub struct InstanciaUnica(#[allow(dead_code)] Handle);

impl InstanciaUnica {
    /// `None` quando outra instancia ja esta aberta nesta sessao.
    pub fn obter(nome: &str) -> Option<Self> {
        let nome = largo(nome);
        // SAFETY: nome terminado em zero e vivo durante a chamada.
        let (handle, erro) = unsafe { (CreateMutexW(null(), 0, nome.as_ptr()), GetLastError()) };
        let handle = Handle(handle);
        (erro != ERROR_ALREADY_EXISTS).then_some(Self(handle))
    }
}

/// A telinha de atualizacao que outra copia deixou aberta, se houver, vem para a frente.
fn mostrar_telinha_existente() {
    let classe = largo(crate::telinha::CLASSE);
    // SAFETY: texto terminado em zero; HWND nulo so faz a chamada falhar.
    unsafe { SetForegroundWindow(FindWindowExW(null_mut(), null_mut(), classe.as_ptr(), null())) };
}

/// Pede a janela que ja esta aberta para comecar a atualizacao, como se a seta dela tivesse sido clicada.
pub fn atualizar_pela_janela_existente() {
    let (classe, titulo) = (largo(CLASSE_WINIT), largo(TITULO));
    // SAFETY: textos terminados em zero; a mensagem nao leva ponteiros.
    unsafe {
        let janela = FindWindowExW(null_mut(), null_mut(), classe.as_ptr(), titulo.as_ptr());
        if !janela.is_null() {
            PostMessageW(janela, WM_SYSCOMMAND, crate::barra::COMANDO_ATUALIZAR, 0);
        }
    }
}

/// Traz a interface que ja esta aberta para a frente.
pub fn mostrar_janela_existente() -> bool {
    let (classe, titulo) = (largo(CLASSE_WINIT), largo(TITULO));
    // SAFETY: textos terminados em zero; o HWND devolvido so e usado em chamadas que aceitam HWND invalido.
    unsafe {
        let janela = FindWindowExW(null_mut(), null_mut(), classe.as_ptr(), titulo.as_ptr());
        if janela.is_null() {
            mostrar_telinha_existente();
            return false;
        }
        if IsIconic(janela) != 0 {
            ShowWindow(janela, SW_RESTORE);
        }
        SetForegroundWindow(janela);
    }
    true
}

/// Pinta a barra de titulo com a cor de fundo da interface (Windows 11; no 10 so escurece).
pub fn pintar_barra_de_titulo(fundo: [u8; 3], texto: [u8; 3]) {
    unsafe extern "system" fn pintar(janela: HWND, cores: isize) -> i32 {
        // SAFETY: `cores` aponta para o vetor da funcao chamadora, vivo durante EnumThreadWindows.
        let cores = unsafe { &*(cores as *const [u32; 2]) };
        let escuro = 1u32;
        for (atributo, valor) in [(20u32, &escuro), (35, &cores[0]), (34, &cores[0]), (36, &cores[1])] {
            // SAFETY: cada atributo recebe um DWORD valido; atributo desconhecido so devolve erro.
            unsafe { DwmSetWindowAttribute(janela, atributo, (valor as *const u32).cast(), 4) };
        }
        1
    }
    let rgb = |c: [u8; 3]| u32::from_le_bytes([c[0], c[1], c[2], 0]);
    let cores = [rgb(fundo), rgb(texto)];
    // SAFETY: so enumera janelas desta thread e a funcao acima respeita o contrato do parametro.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(pintar), &cores as *const _ as isize) };
}

/// A janela da interface, procurada so entre as desta thread.
pub fn janela_principal() -> HWND {
    unsafe extern "system" fn conferir(janela: HWND, saida: isize) -> i32 {
        let mut classe = [0u16; 32];
        // SAFETY: buffer com o tamanho informado; `saida` aponta para o HWND da funcao chamadora.
        unsafe {
            let n = GetClassNameW(janela, classe.as_mut_ptr(), classe.len() as i32).max(0) as usize;
            if String::from_utf16_lossy(&classe[..n]) != CLASSE_WINIT {
                return 1;
            }
            *(saida as *mut HWND) = janela;
        }
        0
    }
    let mut achada: HWND = null_mut();
    // SAFETY: so enumera janelas desta thread e escreve no endereco dado, vivo durante a chamada.
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(conferir), &mut achada as *mut HWND as isize) };
    achada
}

/// Cantos redondos e borda fina na telinha de atualizacao. No Windows 10, que nao tem isso, recorta a janela.
pub fn moldura_da_telinha(janela: HWND, borda: [u8; 3]) {
    let (redondos, borda) = (2u32, u32::from_le_bytes([borda[0], borda[1], borda[2], 0]));
    // SAFETY: cada atributo recebe um DWORD valido. Depois de SetWindowRgn, a regiao passa a ser do Windows.
    unsafe {
        let ok = DwmSetWindowAttribute(janela, 33, (&redondos as *const u32).cast(), 4) == 0;
        DwmSetWindowAttribute(janela, 34, (&borda as *const u32).cast(), 4);
        if !ok {
            let mut r = RECT::default();
            GetWindowRect(janela, &mut r);
            let canto = (16 * dpi(janela) / 96) as i32;
            SetWindowRgn(janela, CreateRoundRectRgn(0, 0, r.right - r.left + 1, r.bottom - r.top + 1, canto, canto), 1);
        }
    }
}

/// Retangulo de minimizar, maximizar e fechar, relativo ao canto da janela.
pub fn botoes_da_barra(janela: HWND) -> Option<RECT> {
    const LIMITES_DOS_BOTOES: u32 = 5;
    let mut r = RECT::default();
    // SAFETY: escreve um RECT no endereco dado; janela invalida so devolve erro.
    (unsafe { DwmGetWindowAttribute(janela, LIMITES_DOS_BOTOES, (&mut r as *mut RECT).cast(), size_of::<RECT>() as u32) } == 0).then_some(r)
}

pub fn dpi(janela: HWND) -> u32 {
    // SAFETY: consulta; zero para janela invalida.
    unsafe { GetDpiForWindow(janela) }.max(96)
}

/// Cor dos simbolos na barra de titulo. Em alto contraste valem as cores que o usuario escolheu no Windows.
pub fn cor_da_barra(ativa: bool, contraste: bool) -> [u8; 3] {
    if contraste {
        const TEXTO_DA_BARRA: i32 = 9;
        const TEXTO_DA_BARRA_INATIVA: i32 = 19;
        // SAFETY: consulta de cor do sistema.
        let c = unsafe { GetSysColor(if ativa { TEXTO_DA_BARRA } else { TEXTO_DA_BARRA_INATIVA }) }.to_le_bytes();
        return [c[0], c[1], c[2]];
    }
    let c = if ativa { crate::tema::TEXTO } else { crate::tema::TEXTO_3 };
    [c.r(), c.g(), c.b()]
}

#[link(name = "ntdll")]
extern "system" {
    fn RtlGetVersion(versao: *mut Versao) -> i32;
}

#[repr(C)]
struct Versao {
    tamanho: u32,
    maior: u32,
    menor: u32,
    compilacao: u32,
    plataforma: u32,
    pacote: [u16; 128],
}

/// "Windows 11 (26100)". So a versao: nada que identifique o PC.
pub fn versao_do_windows() -> String {
    let mut v = Versao { tamanho: size_of::<Versao>() as u32, maior: 10, menor: 0, compilacao: 0, plataforma: 0, pacote: [0; 128] };
    // SAFETY: estrutura com o leiaute de RTL_OSVERSIONINFOW e o tamanho preenchido.
    unsafe { RtlGetVersion(&mut v) };
    nome_do_windows(v.maior, v.compilacao)
}

fn nome_do_windows(maior: u32, compilacao: u32) -> String {
    format!("Windows {} ({compilacao})", if maior == 10 && compilacao >= 22_000 { 11 } else { maior })
}

/// Abre no navegador uma pagina do GitHub, e nenhuma outra. Sem linha de comando no meio.
pub fn abrir_github(endereco: &str) -> bool {
    if !e_do_github(endereco) {
        return false;
    }
    let (verbo, alvo) = (largo("open"), largo(endereco));
    // SAFETY: textos terminados em zero. Acima de 32, a chamada deu certo.
    unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(null_mut(), verbo.as_ptr(), alvo.as_ptr(), null(), null(), SW_SHOWNORMAL) as usize > 32 }
}

fn e_do_github(endereco: &str) -> bool {
    endereco.starts_with("https://github.com/") && endereco.bytes().all(|b| b.is_ascii_graphic() && b != b'"')
}

/// OPENFILENAMEW.
#[repr(C)]
struct EscolhaDeArquivo {
    tamanho: u32,
    dona: HWND,
    modulo: isize,
    filtros: *const u16,
    filtro_livre: *mut u16,
    max_filtro_livre: u32,
    filtro: u32,
    arquivo: *mut u16,
    max_arquivo: u32,
    so_nome: *mut u16,
    max_so_nome: u32,
    pasta: *const u16,
    titulo: *const u16,
    opcoes: u32,
    inicio_do_nome: u16,
    inicio_da_extensao: u16,
    extensao: *const u16,
    dado: isize,
    gancho: isize,
    modelo: *const u16,
    reservado: isize,
    reservado2: u32,
    opcoes2: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetSaveFileNameW(escolha: *mut EscolhaDeArquivo) -> i32;
}

/// Pergunta onde salvar. Bloqueia: chame fora da thread da janela. `None` quando a pessoa cancela.
pub fn escolher_onde_salvar(dona: usize, nome: &str) -> Option<PathBuf> {
    const PERGUNTAR_ANTES_DE_TROCAR: u32 = 0x2;
    const NAO_MUDAR_A_PASTA: u32 = 0x8;
    const ESCONDER_SO_LEITURA: u32 = 0x4;
    const PASTA_PRECISA_EXISTIR: u32 = 0x800;
    let (filtros, extensao, titulo) = (largo("Texto (*.txt)\0*.txt\0"), largo("txt"), largo("Salvar o relatório"));
    let mut arquivo = [0u16; 1024];
    for (c, n) in arquivo.iter_mut().zip(nome.encode_utf16().take(200)) {
        *c = n;
    }
    let mut e = EscolhaDeArquivo {
        tamanho: size_of::<EscolhaDeArquivo>() as u32,
        dona: dona as HWND,
        modulo: 0,
        filtros: filtros.as_ptr(),
        filtro_livre: null_mut(),
        max_filtro_livre: 0,
        filtro: 1,
        arquivo: arquivo.as_mut_ptr(),
        max_arquivo: arquivo.len() as u32,
        so_nome: null_mut(),
        max_so_nome: 0,
        pasta: null(),
        titulo: titulo.as_ptr(),
        opcoes: PERGUNTAR_ANTES_DE_TROCAR | NAO_MUDAR_A_PASTA | ESCONDER_SO_LEITURA | PASTA_PRECISA_EXISTIR,
        inicio_do_nome: 0,
        inicio_da_extensao: 0,
        extensao: extensao.as_ptr(),
        dado: 0,
        gancho: 0,
        modelo: null(),
        reservado: 0,
        reservado2: 0,
        opcoes2: 0,
    };
    // SAFETY: estrutura completa, com textos terminados em zero (a lista de filtros em dois) vivos durante a chamada.
    if unsafe { GetSaveFileNameW(&mut e) } == 0 {
        return None;
    }
    let n = arquivo.iter().position(|c| *c == 0).unwrap_or(arquivo.len());
    Some(PathBuf::from(std::ffi::OsString::from_wide(&arquivo[..n])))
}

/// Area que a janela ocupa na tela, sem a sombra invisivel que o Windows soma as bordas.
pub fn area_visivel(janela: HWND) -> Option<RECT> {
    const LIMITES_VISIVEIS: u32 = 9;
    let mut r = RECT::default();
    // SAFETY: as duas chamadas escrevem um RECT no endereco dado; janela invalida so devolve erro.
    unsafe {
        let visivel = DwmGetWindowAttribute(janela, LIMITES_VISIVEIS, (&mut r as *mut RECT).cast(), size_of::<RECT>() as u32) == 0;
        (visivel || GetWindowRect(janela, &mut r) != 0).then_some(r)
    }
}

type AoTrocarDeJanela = unsafe extern "system" fn(isize, u32, HWND, i32, i32, u32, u32);

#[link(name = "user32")]
extern "system" {
    fn SetWinEventHook(de: u32, ate: u32, modulo: *const core::ffi::c_void, funcao: Option<AoTrocarDeJanela>, processo: u32, thread: u32, opcoes: u32) -> isize;
    fn UnhookWinEvent(gancho: isize) -> i32;
    fn GetDpiForWindow(janela: HWND) -> u32;
    fn GetSysColor(indice: i32) -> u32;
}

/// Aviso do Windows quando outra janela vem para a frente. Fora de contexto: nada e carregado nos outros programas.
pub struct TrocaDeJanela(isize);

impl TrocaDeJanela {
    pub fn acompanhar(funcao: AoTrocarDeJanela) -> Option<Self> {
        const EVENT_SYSTEM_FOREGROUND: u32 = 3;
        // WINEVENT_OUTOFCONTEXT e 0; 2 ignora as janelas deste processo.
        const FORA_DE_CONTEXTO: u32 = 2;
        // SAFETY: a funcao tem a assinatura pedida e vive o programa todo; sem modulo, o aviso chega pela fila desta thread.
        let g = unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, null(), Some(funcao), 0, 0, FORA_DE_CONTEXTO) };
        (g != 0).then_some(Self(g))
    }
}

impl Drop for TrocaDeJanela {
    fn drop(&mut self) {
        // SAFETY: gancho criado aqui e desfeito uma vez, na mesma thread.
        unsafe { UnhookWinEvent(self.0) };
    }
}

/// Cantos arredondados pequenos e borda de 1 px da cor dada (Windows 11; antes disso nao faz nada).
pub fn cantos_de_menu(janela: HWND, borda: u32) {
    let pequenos = 3u32;
    for (atributo, valor) in [(33u32, &pequenos), (34, &borda)] {
        // SAFETY: cada atributo recebe um DWORD valido; atributo desconhecido so devolve erro.
        unsafe { DwmSetWindowAttribute(janela, atributo, (valor as *const u32).cast(), 4) };
    }
}

/// O usuario desligou os efeitos de animacao nas configuracoes do Windows.
pub fn animacoes_desligadas() -> bool {
    let mut ligadas = 1i32;
    // SAFETY: SPI_GETCLIENTAREAANIMATION escreve um BOOL no ponteiro.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut ligadas as *mut i32).cast(), 0) };
    ok != 0 && ligadas == 0
}

pub fn mensagem(titulo: &str, texto: &str) {
    let (titulo, texto) = (largo(titulo), largo(texto));
    // SAFETY: textos terminados em zero e vivos durante a chamada.
    unsafe { MessageBoxW(null_mut(), texto.as_ptr(), titulo.as_ptr(), MB_OK | MB_ICONERROR) };
}

/// Inicia um executavel sem janela de console. `esperar_ms` > 0 devolve o codigo de saida.
fn iniciar(programa: &std::path::Path, argumentos: &str, esperar_ms: u32) -> Result<Option<u32>, u32> {
    let caminho = largo(&programa.to_string_lossy());
    let mut linha = largo(&format!("\"{}\" {argumentos}", programa.display()));
    let inicio = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut processo = PROCESS_INFORMATION::default();
    // SAFETY: caminho e linha terminam em zero, a linha e mutavel como a API exige e as estruturas vivem na pilha.
    let ok = unsafe { CreateProcessW(caminho.as_ptr(), linha.as_mut_ptr(), null(), null(), 0, CREATE_NO_WINDOW, null(), null(), &inicio, &mut processo) };
    if ok == 0 {
        // SAFETY: leitura do ultimo erro desta thread.
        return Err(unsafe { GetLastError() });
    }
    let (processo, _thread) = (Handle(processo.hProcess), Handle(processo.hThread));
    if esperar_ms == 0 {
        return Ok(None);
    }
    let mut codigo = 0;
    // SAFETY: handle valido enquanto `processo` existir.
    unsafe {
        if WaitForSingleObject(processo.0, esperar_ms) == WAIT_OBJECT_0 && GetExitCodeProcess(processo.0, &mut codigo) != 0 {
            return Ok(Some(codigo));
        }
    }
    Ok(None)
}

fn system32() -> PathBuf {
    let mut buffer = [0u16; 260];
    // SAFETY: buffer e tamanho combinam; a funcao devolve quantos caracteres escreveu.
    let n = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if n == 0 || n >= buffer.len() {
        return PathBuf::from(r"C:\Windows\System32");
    }
    PathBuf::from(String::from_utf16_lossy(&buffer[..n]))
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, tamanho: u32) -> u32;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(chave: isize, sub: *const u16, nome: *const u16, filtro: u32, tipo: *mut u32, dado: *mut core::ffi::c_void, tamanho: *mut u32) -> u32;
    #[allow(clippy::too_many_arguments)]
    fn RegCreateKeyExW(chave: isize, sub: *const u16, zero: u32, classe: *const u16, opcoes: u32, acesso: u32, seguranca: *const core::ffi::c_void, saida: *mut isize, criada: *mut u32) -> u32;
    fn RegSetValueExW(chave: isize, nome: *const u16, zero: u32, tipo: u32, dado: *const u32, tamanho: u32) -> u32;
    fn RegCloseKey(chave: isize) -> u32;
}

const USUARIO_ATUAL: isize = 0x8000_0001_u32 as i32 as isize;
/// Chave volatil: vive so na memoria do Windows e some quando a sessao termina. Nada fica gravado no PC.
const CHAVE_DA_SESSAO: &str = r"Software\MatizSessao";

fn ler_numero(sub: &str, nome: &str) -> Option<u32> {
    const SO_DWORD: u32 = 0x10;
    let (sub, nome, mut valor, mut tamanho) = (largo(sub), largo(nome), 0u32, 4u32);
    // SAFETY: textos terminados em zero; o destino tem os 4 bytes informados.
    let r = unsafe { RegGetValueW(USUARIO_ATUAL, sub.as_ptr(), nome.as_ptr(), SO_DWORD, null_mut(), (&mut valor as *mut u32).cast(), &mut tamanho) };
    (r == 0).then_some(valor)
}

/// A Iluminacao Dinamica do Windows esta ligada e pode disputar as mesmas luzes. So leitura: quem muda e o usuario.
pub fn iluminacao_dinamica() -> bool {
    ler_numero(r"Software\Microsoft\Lighting", "AmbientLightingEnabled") == Some(1)
}

/// Abre a tela do Windows em que se liga e desliga a Iluminacao Dinamica.
pub fn abrir_iluminacao_dinamica() -> bool {
    let (verbo, alvo) = (largo("open"), largo("ms-settings:personalization-lighting"));
    // SAFETY: textos terminados em zero; o endereco e fixo. Acima de 32, a chamada deu certo.
    unsafe { windows_sys::Win32::UI::Shell::ShellExecuteW(null_mut(), verbo.as_ptr(), alvo.as_ptr(), null(), null(), SW_SHOWNORMAL) as usize > 32 }
}

/// O usuario escolheu o tema claro para os aplicativos. Windows antigo, sem a opcao, e claro.
pub fn tema_claro() -> bool {
    ler_numero(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") != Some(0)
}

pub fn alto_contraste() -> bool {
    #[repr(C)]
    struct AltoContraste {
        tamanho: u32,
        opcoes: u32,
        esquema: *mut u16,
    }
    let mut a = AltoContraste { tamanho: size_of::<AltoContraste>() as u32, opcoes: 0, esquema: null_mut() };
    // SAFETY: estrutura com o leiaute de HIGHCONTRASTW e o tamanho preenchido.
    let ok = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, a.tamanho, (&mut a as *mut AltoContraste).cast(), 0) };
    ok != 0 && a.opcoes & 1 != 0
}

/// O que ja foi avisado nesta sessao do Windows, mesmo que a bandeja tenha reiniciado.
pub fn lembrado(id: &str) -> Option<u32> {
    ler_numero(CHAVE_DA_SESSAO, id)
}

/// Avisos da verificacao que o usuario dispensou. Ficam no registro dele, para nao voltarem a cada abertura.
const CHAVE_DE_DISPENSADOS: &str = r"Software\Matiz\Dispensados";

pub fn dispensado(id: &str) -> bool {
    ler_numero(CHAVE_DE_DISPENSADOS, id) == Some(1)
}

pub fn dispensar(id: &str, sim: bool) {
    gravar_numero(CHAVE_DE_DISPENSADOS, 0, id, u32::from(sim));
}

pub fn lembrar(id: &str, valor: u32) {
    const VOLATIL: u32 = 1;
    gravar_numero(CHAVE_DA_SESSAO, VOLATIL, id, valor);
}

fn gravar_numero(sub: &str, opcoes: u32, id: &str, valor: u32) {
    const ESCREVER: u32 = 0x2;
    const DWORD: u32 = 4;
    let (sub, nome, mut chave) = (largo(sub), largo(id), 0isize);
    // SAFETY: textos terminados em zero; a chave so e usada se foi aberta e e fechada em seguida.
    unsafe {
        if RegCreateKeyExW(USUARIO_ATUAL, sub.as_ptr(), 0, null(), opcoes, ESCREVER, null(), &mut chave, null_mut()) == 0 {
            RegSetValueExW(chave, nome.as_ptr(), 0, DWORD, &valor, 4);
            RegCloseKey(chave);
        }
    }
}

/// O instalador esta trabalhando, aqui ou na sessao do servico.
fn instalador_aberto() -> bool {
    const ACESSO_NEGADO: u32 = 5;
    const SINCRONIZAR: u32 = 0x0010_0000;
    let nome = largo(r"Global\InstalarMatiz");
    // SAFETY: nome terminado em zero; o handle, se vier, e fechado em seguida. Negado tambem quer dizer que existe.
    unsafe {
        let (h, erro) = (OpenMutexW(SINCRONIZAR, 0, nome.as_ptr()), GetLastError());
        !Handle(h).0.is_null() || erro == ACESSO_NEGADO
    }
}

/// Pede ao Windows para iniciar o servico. O instalador deu esse direito ao usuario, entao nao ha elevacao.
pub fn iniciar_servico() -> Result<(), String> {
    if instalador_aberto() {
        return Err("O Matiz está sendo instalado ou atualizado. Ele volta em instantes.".into());
    }
    traduzir_sc(iniciar(&system32().join("sc.exe"), "start MatizServico", 8000))
}

fn traduzir_sc(saida: Result<Option<u32>, u32>) -> Result<(), String> {
    match saida {
        // 1056: ja estava rodando.
        Ok(Some(0 | 1056)) => Ok(()),
        Ok(Some(1060)) => Err("O serviço do Matiz não está instalado neste PC. Rode o instalador de novo.".into()),
        Ok(Some(5)) => Err("O Windows não deixou iniciar o serviço. Rode o instalador de novo para corrigir a permissão.".into()),
        Ok(Some(1058)) => Err("O serviço do Matiz está desativado no Windows.".into()),
        Ok(Some(c)) => Err(format!("O Windows respondeu com o erro {c} ao iniciar o serviço.")),
        Ok(None) => Err("O Windows demorou demais para iniciar o serviço.".into()),
        Err(c) => Err(format!("Não foi possível chamar o Windows para iniciar o serviço (erro {c}).")),
    }
}

/// Abre a interface a partir da bandeja.
pub fn abrir_interface() {
    if mostrar_janela_existente() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = iniciar(&exe, "", 0);
    }
}

/// Conta a bandeja que o instalador vai agir agora.
pub fn avisar_bandeja_da_instalacao() {
    let classe = largo(crate::bandeja::CLASSE);
    // SAFETY: texto terminado em zero; a mensagem nao leva ponteiros e nao espera resposta.
    unsafe {
        let bandeja = FindWindowExW(null_mut(), null_mut(), classe.as_ptr(), null());
        if !bandeja.is_null() {
            PostMessageW(bandeja, crate::bandeja::MSG_INSTALANDO, 0, 0);
        }
    }
}

/// Clique em "Atualizar" na bandeja: a janela aberta cuida disso, ou uma nova nasce ja atualizando.
pub fn abrir_para_atualizar() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = iniciar(&exe, "--atualizar", 0);
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn respostas_do_sc() {
        assert!(traduzir_sc(Ok(Some(0))).is_ok());
        assert!(traduzir_sc(Ok(Some(1056))).is_ok());
        assert!(traduzir_sc(Ok(Some(1060))).unwrap_err().contains("instalado"));
        for ruim in [Ok(Some(5)), Ok(Some(1058)), Ok(Some(1)), Ok(None), Err(2)] {
            assert!(traduzir_sc(ruim).is_err());
        }
    }

    #[test]
    #[ignore = "escreve uma chave volatil no registro do usuario"]
    fn memoria_da_sessao() {
        assert_eq!(lembrado("teste:nunca"), None);
        for v in [5, 0] {
            lembrar("teste:a", v);
            assert_eq!(lembrado("teste:a"), Some(v));
        }
    }

    #[test]
    fn so_abre_paginas_do_github() {
        assert!(e_do_github("https://github.com/dono/matiz/issues/new?template=problema.yml&title=a%20b"));
        for ruim in ["", "http://github.com/a", "https://github.com.exemplo.net/a", "https://exemplo.net/https://github.com/", "file:///C:/x", "https://github.com/a b", "https://github.com/a\"b", "https://github.com/\r\nx", "calc.exe"] {
            assert!(!e_do_github(ruim), "{ruim}");
        }
        assert!(!abrir_github("calc.exe"), "recusa antes de chamar o Windows");
    }

    #[test]
    fn versao_do_windows_e_curta() {
        assert_eq!((nome_do_windows(10, 26_100), nome_do_windows(10, 19_045)), ("Windows 11 (26100)".into(), "Windows 10 (19045)".into()));
        assert!(versao_do_windows().starts_with("Windows 1"));
        // Leiaute de OPENFILENAMEW em 64 bits.
        assert_eq!(size_of::<EscolhaDeArquivo>(), 152);
    }

    #[test]
    fn instancia_unica() {
        let nome = format!("Local\\MatizTeste{}", std::process::id());
        let primeira = InstanciaUnica::obter(&nome);
        assert!(primeira.is_some());
        assert!(InstanciaUnica::obter(&nome).is_none());
        drop(primeira);
        assert!(InstanciaUnica::obter(&nome).is_some());
    }
}