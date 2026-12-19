//! Percebe se ha um jogo em tela cheia, do jeito mais discreto possivel: so pergunta ao Windows sobre a janela da frente.
//! Nada de injetar, ler memoria ou enumerar processos; jogos com anticheat nao tem do que reclamar.
use crate::win;
use matiz_nucleo::ModoJogo;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::Shell::SHQueryUserNotificationState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowThreadProcessId, GWL_STYLE, WS_CAPTION};

/// De quanto em quanto tempo conferir e, durante um jogo, renovar o aviso ao servico.
pub const CADENCIA: Duration = Duration::from_secs(10);

/// Quem ocupa a tela inteira sem ser jogo: navegadores, videos, apresentacoes e programas de trabalho.
const NAO_JOGOS: &[&str] = &[
    "chrome", "msedge", "firefox", "brave", "opera", "opera_gx", "vivaldi", "chromium", "arc", "zen", "librewolf", "waterfox", "iexplore", "msedgewebview2", //
    "vlc", "mpc-hc", "mpc-hc64", "mpc-be", "mpc-be64", "mpv", "mpvnet", "potplayer", "potplayermini", "potplayermini64", "kmplayer", "kmplayer64", "wmplayer", "microsoft.media.player", "video.ui", "smplayer", "plex", "plexhtpc", "kodi", "stremio", "jellyfinmediaplayer", "netflix", "spotify", "itunes", //
    "explorer", "applicationframehost", "shellexperiencehost", "startmenuexperiencehost", "searchhost", "searchapp", "textinputhost", "lockapp", "logonui", "screenclippinghost", "snippingtool", "dwm", "taskmgr", //
    "powerpnt", "winword", "excel", "acrobat", "acrord32", "sumatrapdf", "photos", "i_view64", "obs64", "streamlabs obs", "teams", "ms-teams", "zoom", "discord", "slack", "notion", "obsidian", "claude", "cursor", "whatsapp", "telegram", "code", "devenv", "idea64", "windowsterminal", "mstsc", "vmconnect", "vmware", "virtualboxvm", "anydesk", "teamviewer", "parsecd", //
    "matiz",
];

/// Janelas do proprio Windows que cobrem a tela.
const CLASSES_DO_WINDOWS: &[&str] = &[
    "Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd", "Windows.UI.Core.CoreWindow", "XamlExplorerHostIslandWindow", "MultitaskingViewFrame", "ForegroundStaging", "TaskSwitcherWnd", "TaskListThumbnailWnd", "LockScreenBackstopFrame", "WindowsScreenSaverClass", "SnipOverlayRootWindow",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Retangulo {
    pub esquerda: i32,
    pub topo: i32,
    pub direita: i32,
    pub base: i32,
}

impl Retangulo {
    fn cobre(&self, o: &Retangulo) -> bool {
        self.esquerda <= o.esquerda && self.topo <= o.topo && self.direita >= o.direita && self.base >= o.base
    }
}

impl From<RECT> for Retangulo {
    fn from(r: RECT) -> Self {
        Self { esquerda: r.left, topo: r.top, direita: r.right, base: r.bottom }
    }
}

/// A janela da frente, com o minimo que a decisao precisa.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Janela {
    pub area: Retangulo,
    pub monitor: Retangulo,
    pub classe: String,
    /// Tem barra de titulo: programa maximizado, nao tela cheia.
    pub com_titulo: bool,
    /// Nome do executavel, sem pasta nem extensao. `None` quando o Windows nao deixa ver.
    pub executavel: Option<String>,
}

/// Estados de `SHQueryUserNotificationState` que importam aqui.
const AUSENTE: i32 = 1;
const TELA_CHEIA_D3D: i32 = 3;
const APRESENTACAO: i32 = 4;

pub fn parece_jogo(notificacao: i32, janela: Option<&Janela>) -> bool {
    if matches!(notificacao, AUSENTE | APRESENTACAO) {
        return false;
    }
    let Some(j) = janela else { return notificacao == TELA_CHEIA_D3D };
    let conhecido = j.executavel.as_ref().is_some_and(|e| NAO_JOGOS.iter().any(|n| n.eq_ignore_ascii_case(e)));
    if conhecido || CLASSES_DO_WINDOWS.contains(&j.classe.as_str()) {
        return false;
    }
    notificacao == TELA_CHEIA_D3D || !j.com_titulo && j.area.cobre(&j.monitor)
}

/// Decide o que contar ao servico: na mudanca e, durante o jogo, de novo a cada `CADENCIA`.
#[derive(Default)]
pub struct Vigia {
    avisado: Option<Instant>,
}

impl Vigia {
    pub fn em_jogo(&self) -> bool {
        self.avisado.is_some()
    }

    pub fn conferir(&mut self, modo: ModoJogo, jogo: bool, agora: Instant) -> Option<bool> {
        let jogo = jogo && modo == ModoJogo::Automatico;
        match (jogo, self.avisado) {
            // Meio segundo de folga: o relogio do Windows as vezes toca um pouco antes.
            (true, Some(quando)) if agora.saturating_duration_since(quando) + Duration::from_millis(500) < CADENCIA => None,
            (true, _) => {
                self.avisado = Some(agora);
                Some(true)
            }
            (false, Some(_)) => {
                self.avisado = None;
                Some(false)
            }
            (false, None) => None,
        }
    }
}

// ---------------------------------------------------------------- Windows

fn nome_do_executavel(processo: u32) -> Option<String> {
    let mut caminho = [0u16; 1024];
    let mut tamanho = caminho.len() as u32;
    // SAFETY: pede so a permissao minima de consulta; o handle e fechado em seguida e o tamanho acompanha o buffer.
    let ok = unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, processo);
        if p.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(p, 0, caminho.as_mut_ptr(), &mut tamanho);
        CloseHandle(p);
        ok
    };
    if ok == 0 {
        return None;
    }
    let caminho = String::from_utf16_lossy(caminho.get(..tamanho as usize)?);
    std::path::Path::new(&caminho).file_stem().map(|n| n.to_string_lossy().into_owned())
}

fn janela_da_frente() -> Option<Janela> {
    // SAFETY: consultas sobre a janela da frente; um HWND que deixou de existir so faz as chamadas falharem.
    unsafe {
        let h: HWND = GetForegroundWindow();
        if h.is_null() {
            return None;
        }
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) == 0 {
            return None;
        }
        let mut classe = [0u16; 128];
        let n = GetClassNameW(h, classe.as_mut_ptr(), classe.len() as i32).max(0) as usize;
        let mut j = Janela {
            area: win::area_visivel(h)?.into(),
            monitor: info.rcMonitor.into(),
            classe: String::from_utf16_lossy(&classe[..n]),
            com_titulo: GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION,
            executavel: None,
        };
        let mut processo = 0;
        GetWindowThreadProcessId(h, &mut processo);
        j.executavel = nome_do_executavel(processo);
        Some(j)
    }
}

pub fn agora() -> bool {
    let mut estado = 0;
    // SAFETY: escreve um inteiro no endereco dado.
    if unsafe { SHQueryUserNotificationState(&mut estado) } != 0 {
        estado = 0;
    }
    parece_jogo(estado, janela_da_frente().as_ref())
}

#[cfg(test)]
mod testes {
    use super::*;

    const TELA: Retangulo = Retangulo { esquerda: 0, topo: 0, direita: 2560, base: 1440 };
    const NORMAL: i32 = 5;
    const OCUPADO: i32 = 2;

    fn janela(executavel: &str) -> Janela {
        Janela { area: TELA, monitor: TELA, classe: "UnrealWindow".into(), com_titulo: false, executavel: Some(executavel.into()) }
    }

    #[test]
    fn tela_cheia_exclusiva_e_sem_bordas_contam() {
        assert!(parece_jogo(TELA_CHEIA_D3D, Some(&janela("VALORANT-Win64-Shipping"))));
        assert!(parece_jogo(NORMAL, Some(&janela("cs2"))));
        assert!(parece_jogo(OCUPADO, Some(&janela("cs2"))), "o Windows chama qualquer tela cheia de ocupado");
        let protegido = Janela { executavel: None, ..janela("") };
        assert!(parece_jogo(NORMAL, Some(&protegido)), "sem ver o nome, vale o comportamento");
        assert!(parece_jogo(TELA_CHEIA_D3D, None));
    }

    #[test]
    fn janela_comum_ou_maximizada_nao_conta() {
        let mut j = janela("cs2");
        j.area.base = 1400;
        assert!(!parece_jogo(NORMAL, Some(&j)), "nao cobre a barra de tarefas");
        let j = Janela { com_titulo: true, ..janela("notepad") };
        assert!(!parece_jogo(NORMAL, Some(&j)), "maximizado com a barra de tarefas escondida");
        assert!(!parece_jogo(NORMAL, None));
    }

    #[test]
    fn segundo_monitor_conta_pelo_proprio_monitor() {
        let outro = Retangulo { esquerda: 2560, topo: 180, direita: 4480, base: 1260 };
        assert!(parece_jogo(NORMAL, Some(&Janela { area: outro, monitor: outro, ..janela("eldenring") })));
        assert!(!parece_jogo(NORMAL, Some(&Janela { area: outro, ..janela("eldenring") })));
    }

    #[test]
    fn navegador_video_e_windows_nao_sao_jogo() {
        for nome in ["chrome", "CHROME", "msedge", "firefox", "brave", "opera", "vlc", "mpc-hc64", "POWERPNT", "explorer", "Matiz", "obs64"] {
            assert!(!parece_jogo(OCUPADO, Some(&janela(nome))), "{nome}");
            assert!(!parece_jogo(TELA_CHEIA_D3D, Some(&janela(nome))), "{nome} em video exclusivo");
        }
        for classe in ["Progman", "WorkerW", "Windows.UI.Core.CoreWindow", "MultitaskingViewFrame"] {
            assert!(!parece_jogo(NORMAL, Some(&Janela { classe: classe.into(), executavel: None, ..janela("") })), "{classe}");
        }
        assert!(!parece_jogo(AUSENTE, Some(&janela("cs2"))), "tela bloqueada");
        assert!(!parece_jogo(APRESENTACAO, Some(&janela("cs2"))));
    }

    #[test]
    fn avisa_na_mudanca_e_renova_a_cada_dez_segundos() {
        let (mut v, t0) = (Vigia::default(), Instant::now());
        let s = |n: u64| t0 + Duration::from_secs(n);
        let auto = ModoJogo::Automatico;
        assert_eq!(v.conferir(auto, false, s(0)), None, "nada a dizer sem jogo");
        assert_eq!(v.conferir(auto, true, s(1)), Some(true));
        assert_eq!(v.conferir(auto, true, s(2)), None, "troca de foco nao repete o aviso");
        assert_eq!(v.conferir(auto, true, s(8)), None);
        assert_eq!(v.conferir(auto, true, s(11)), Some(true), "renova antes dos 30 s de validade");
        assert_eq!(v.conferir(auto, true, s(21)), Some(true));
        assert_eq!(v.conferir(auto, false, s(22)), Some(false));
        assert_eq!(v.conferir(auto, false, s(32)), None);
    }

    #[test]
    fn renovacao_cabe_com_folga_na_validade() {
        assert!(CADENCIA * 2 < matiz_nucleo::VALIDADE_JOGO, "um aviso perdido nao pode encerrar o modo");
        let (mut v, t0) = (Vigia::default(), Instant::now());
        let mut ultimo = t0;
        for k in 0..200u64 {
            // O temporizador adianta ou atrasa um pouco.
            let agora = t0 + CADENCIA * k as u32 + Duration::from_millis([0, 480, 0, 120][k as usize % 4]);
            if v.conferir(ModoJogo::Automatico, true, agora) == Some(true) {
                assert!(agora - ultimo < matiz_nucleo::VALIDADE_JOGO);
                ultimo = agora;
            }
        }
        assert!(ultimo > t0 + CADENCIA * 197);
    }

    #[test]
    fn fora_do_automatico_so_encerra_o_que_tinha_avisado() {
        let (mut v, t) = (Vigia::default(), Instant::now());
        for modo in [ModoJogo::Desligado, ModoJogo::Sempre] {
            assert_eq!(v.conferir(modo, true, t), None);
            v.conferir(ModoJogo::Automatico, true, t);
            assert!(v.em_jogo());
            assert_eq!(v.conferir(modo, true, t), Some(false));
            assert!(!v.em_jogo());
        }
    }

    #[test]
    fn consultar_o_windows_nao_quebra() {
        agora();
    }

    #[test]
    #[ignore = "mostra o que se le da janela da frente deste PC"]
    fn janela_de_agora() {
        println!("{:?} jogo={}", janela_da_frente(), agora());
    }
}
