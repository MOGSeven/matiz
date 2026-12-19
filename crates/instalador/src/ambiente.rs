//! O que ja existe neste computador. Tudo aqui e so leitura.
use crate::registro::{Chave, DESINSTALAR, HKEY_LOCAL_MACHINE, HKEY_USERS, INICIAR, PAWNIO, Valor};
use crate::usuario::Usuario;
use crate::{atalho, json, pasta, servico, win};
use std::path::{Path, PathBuf};

pub const VERSAO: &str = env!("CARGO_PKG_VERSION");
const SERVICO_SIGNALRGB: &str = "SignalRgb.Service";

#[derive(Clone, Debug, PartialEq)]
pub struct Instalado {
    pub pasta: PathBuf,
    pub versao: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignalRgb {
    pub aberto: bool,
    pub servico: bool,
    pub abre_com_windows: bool,
}

impl SignalRgb {
    pub fn presente(&self) -> bool {
        self.aberto || self.servico || self.abre_com_windows
    }
}

#[derive(Clone, Debug)]
pub struct Ambiente {
    pub instalado: Option<Instalado>,
    pub pawnio: bool,
    pub signalrgb: SignalRgb,
    /// Escolhas atuais de uma instalacao existente, para a atualizacao nao mudar nada sem pedir.
    pub iniciar_com_windows: bool,
    pub atalho_area: bool,
    pub atalho_menu: bool,
}

pub fn sistema() -> pasta::Sistema {
    let programas = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    pasta::Sistema { windows: win::pasta_do_windows(), programas }
}

pub fn instalado() -> Option<Instalado> {
    let k = Chave::abrir(HKEY_LOCAL_MACHINE, DESINSTALAR, false)?;
    // A pasta vem do registro e vai ser apagada na desinstalacao: passa pelas mesmas regras do texto digitado.
    let pasta = pasta::interpretar(&k.texto("InstallLocation")?, &sistema()).ok()?;
    Some(Instalado { pasta, versao: k.texto("DisplayVersion").unwrap_or_default() })
}

pub fn detectar() -> Ambiente {
    let instalado = instalado();
    let existe = |c: crate::erro::Res<PathBuf>| c.is_ok_and(|p| p.exists());
    Ambiente {
        pawnio: Chave::abrir(HKEY_LOCAL_MACHINE, PAWNIO, false).is_some(),
        signalrgb: SignalRgb {
            aberto: win::processos().iter().any(|(_, n)| parece_signalrgb(n)),
            servico: servico::consultar(SERVICO_SIGNALRGB).ok().flatten().is_some(),
            abre_com_windows: Usuario::da_area_de_trabalho().is_ok_and(|u| !inicio_do_signalrgb(&u).is_empty()),
        },
        iniciar_com_windows: instalado.as_ref().is_none_or(|i| preferencia_atual(&i.pasta).or_else(inicio_do_servico).unwrap_or(true)),
        atalho_area: instalado.is_none() || existe(atalho::area_de_trabalho()),
        atalho_menu: instalado.is_none() || existe(atalho::menu_iniciar()),
        instalado,
    }
}

/// Sem config.json legivel, vale o que o Windows esta fazendo hoje.
fn inicio_do_servico() -> Option<bool> {
    servico::consultar(servico::NOME).ok().flatten().map(|c| c.automatico)
}

fn preferencia_atual(raiz: &Path) -> Option<bool> {
    let texto = std::fs::read_to_string(raiz.join(pasta::DADOS).join("config.json")).ok()?;
    json::ler(&texto, "preferencias", "iniciar_com_windows")
}

fn parece_signalrgb(t: &str) -> bool {
    t.to_lowercase().contains("signalrgb")
}

pub fn caminho_do_inicio(sid: &str) -> String {
    format!(r"{sid}\{INICIAR}")
}

/// Entradas de inicio automatico do SignalRGB na conta do usuario. Devolve vazio se a conta nao puder ser lida.
pub fn inicio_do_signalrgb(u: &Usuario) -> Vec<(String, Valor)> {
    u.como(|| {
        let Some(k) = Chave::abrir(HKEY_USERS, &caminho_do_inicio(&u.sid), false) else { return Ok(vec![]) };
        let todos = k.nomes().into_iter().filter_map(|n| k.ler(&n).map(|v| (n, v)));
        Ok(todos.filter(|(n, v)| parece_signalrgb(n) || v.texto().is_some_and(|t| parece_signalrgb(&t))).collect())
    })
    .unwrap_or_default()
}

/// Copia do que foi retirado do inicio do usuario, para devolver na desinstalacao.
#[derive(Debug, PartialEq)]
pub struct Guardado {
    pub sid: String,
    pub valores: Vec<(String, Valor)>,
}

pub const ARQUIVO_GUARDADO: &str = "signalrgb-inicio.txt";

impl Guardado {
    pub fn escrever(&self) -> String {
        let mut t = format!("Início automático do SignalRGB, retirado pelo instalador do Matiz a pedido do usuário.\r\nEle é devolvido quando o Matiz é desinstalado.\r\nconta {}\r\n", self.sid);
        for (nome, v) in &self.valores {
            let bytes: String = v.bytes.iter().map(|b| format!("{b:02x}")).collect();
            t += &format!("valor {} {bytes} {nome}\r\n", v.tipo);
        }
        t
    }

    pub fn ler(texto: &str) -> Option<Self> {
        let sid = texto.lines().find_map(|l| l.strip_prefix("conta "))?.to_string();
        if !sid.starts_with("S-1-") || !sid[4..].chars().all(|c| c.is_ascii_digit() || c == '-') {
            return None;
        }
        let valor = |l: &str| {
            let mut p = l.strip_prefix("valor ")?.splitn(3, ' ');
            let (tipo, hexa, nome) = (p.next()?.parse().ok()?, p.next()?, p.next()?);
            let bytes = hexa.as_bytes().chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect::<Option<Vec<u8>>>()?;
            Some((nome.to_string(), Valor { tipo, bytes }))
        };
        Some(Self { sid, valores: texto.lines().filter_map(valor).collect() })
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn guardado_ida_e_volta() {
        let g = Guardado {
            sid: "S-1-5-21-1-2-3-1000".into(),
            valores: vec![("Signal Rgb é".into(), Valor { tipo: 2, ..Valor::de_texto(r#""%LOCALAPPDATA%\x y\SignalRgbLauncher.exe" --silent"#) })],
        };
        assert_eq!(Guardado::ler(&g.escrever()), Some(g));
        assert_eq!(Guardado::ler(""), None);
        assert_eq!(Guardado::ler("conta S-1-5\\..\\x"), None);
        assert_eq!(Guardado::ler("conta S-1-5-1\nvalor 1 zz nome").unwrap().valores, vec![]);
    }

    #[test]
    fn reconhece_signalrgb() {
        assert!(parece_signalrgb("SignalRgbLauncher.exe") && parece_signalrgb(r#""C:\x\VortxEngine\SignalRgb.exe""#));
        assert!(!parece_signalrgb("Signal.exe"));
    }

    #[test]
    fn detectar_nao_quebra() {
        let a = detectar();
        assert!(a.instalado.is_some() || (a.iniciar_com_windows && a.atalho_area && a.atalho_menu));
    }
}
