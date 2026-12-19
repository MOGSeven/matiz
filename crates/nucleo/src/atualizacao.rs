//! Formato das atualizacoes publicadas no GitHub. O servico roda como SYSTEM: ele so instala o que tiver a assinatura da
//! chave do projeto, entao invadir a conta do GitHub nao basta para alcancar os PCs. Aqui so ha texto e numeros; a
//! criptografia fica em `servico/src/assinatura.rs`.
use crate::relato::REPOSITORIO;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Chave publica (X e Y da curva P-256, em hexadecimal). A privada nunca entra no codigo.
pub const CHAVE_PUBLICA: &str = include_str!("../../../recursos/chave-publica.txt");
pub const MAX_MANIFESTO: usize = 16 * 1024;
pub const MAX_INSTALADOR: u64 = 100 * 1024 * 1024;
pub const ARQUIVO_MANIFESTO: &str = "atualizacao.txt";
pub const ARQUIVO_INSTALADOR: &str = "InstalarMatiz.exe";
const MARCA: &str = "MATIZ1 ";
/// Entra no que e assinado, para a assinatura nunca servir a outro uso da mesma chave.
const CONTEXTO: &[u8] = b"Matiz atualizacao v1\n";
const MAX_NOVIDADES: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Versao(pub u16, pub u16, pub u16);

impl Versao {
    /// So "1.4.0": tres numeros, sem zeros a esquerda. O texto entra em um endereco e em um nome de arquivo.
    pub fn ler(s: &str) -> Option<Self> {
        let mut partes = s.split('.').map(|p| p.parse::<u16>().ok().filter(|n| n.to_string() == p));
        let v = Self(partes.next()??, partes.next()??, partes.next()??);
        partes.next().is_none().then_some(v)
    }

    pub fn atual() -> Self {
        Self::ler(env!("CARGO_PKG_VERSION")).unwrap_or(Self(0, 0, 0))
    }
}

impl fmt::Display for Versao {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Manifesto {
    pub versao: String,
    pub tamanho: u64,
    /// SHA-256 do instalador, em hexadecimal minusculo.
    pub sha256: String,
    /// O que mudou, uma frase por item, pronto para mostrar.
    #[serde(default)]
    pub novidades: Vec<String>,
}

impl Manifesto {
    pub fn versao(&self) -> Option<Versao> {
        Versao::ler(&self.versao)
    }

    fn valido(&self) -> bool {
        self.versao().is_some()
            && (1..=MAX_INSTALADOR).contains(&self.tamanho)
            && de_hex::<32>(&self.sha256).is_some()
            && self.novidades.len() <= MAX_NOVIDADES
            && self.novidades.iter().all(|n| n.chars().count() <= 300 && !n.chars().any(char::is_control))
    }
}

/// Monta o arquivo publicado. `assinar` recebe os bytes exatos a assinar.
pub fn escrever(m: &Manifesto, assinar: impl FnOnce(&[u8]) -> Result<[u8; 64], String>) -> Result<String, String> {
    if !m.valido() {
        return Err("versão, tamanho, resumo ou novidades fora do formato".into());
    }
    let corpo = serde_json::to_string(m).map_err(|e| e.to_string())?;
    let texto = format!("{MARCA}{}\n{corpo}", em_hex(&assinar(&assinado(corpo.as_bytes()))?));
    if texto.len() > MAX_MANIFESTO {
        return Err("novidades longas demais".into());
    }
    Ok(texto)
}

/// Confere a assinatura ANTES de interpretar o conteudo. `conferir` recebe os bytes assinados e a assinatura.
pub fn ler(bytes: &[u8], conferir: impl FnOnce(&[u8], &[u8; 64]) -> bool) -> Result<Manifesto, &'static str> {
    const INVALIDO: &str = "A atualização publicada não tem a assinatura do Matiz, então não foi usada.";
    if bytes.len() > MAX_MANIFESTO {
        return Err(INVALIDO);
    }
    let fim = bytes.iter().position(|b| *b == b'\n').ok_or(INVALIDO)?;
    let assinatura = std::str::from_utf8(&bytes[..fim]).ok().and_then(|l| l.strip_prefix(MARCA)).and_then(de_hex::<64>).ok_or(INVALIDO)?;
    let corpo = &bytes[fim + 1..];
    if !conferir(&assinado(corpo), &assinatura) {
        return Err(INVALIDO);
    }
    serde_json::from_slice::<Manifesto>(corpo).ok().filter(Manifesto::valido).ok_or("A atualização publicada está em um formato que esta versão não entende.")
}

fn assinado(corpo: &[u8]) -> Vec<u8> {
    [CONTEXTO, corpo].concat()
}

pub fn endereco_do_manifesto() -> String {
    format!("https://github.com/{REPOSITORIO}/releases/latest/download/{ARQUIVO_MANIFESTO}")
}

pub fn endereco_do_instalador(v: Versao) -> String {
    format!("https://github.com/{REPOSITORIO}/releases/download/v{v}/{ARQUIVO_INSTALADOR}")
}

pub fn em_hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

/// So minusculas e tamanho exato: uma unica escrita possivel para cada valor.
pub fn de_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.as_bytes();
    let digito = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    if s.len() != N * 2 {
        return None;
    }
    let mut v = [0; N];
    for (i, par) in s.as_chunks::<2>().0.iter().enumerate() {
        v[i] = (digito(par[0])? << 4) | digito(par[1])?;
    }
    Some(v)
}

/// Quando o Matiz procura e instala versoes novas.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum ModoAtualizacao {
    /// Procura sozinho e instala ao abrir a janela.
    #[default]
    Automatico,
    /// Procura sozinho, mas so instala quando o usuario clica.
    Avisar,
    /// Nao usa a internet. Procura so quando o usuario pede.
    Desligado,
}

/// Situacao das atualizacoes, para a interface.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Atualizacao {
    #[default]
    Desconhecida,
    Procurando,
    EmDia,
    Disponivel { versao: String, novidades: Vec<String> },
    Baixando { versao: String, recebidos: u64, total: u64 },
    /// O instalador esta trabalhando: o servico e a janela vao fechar e voltar.
    Instalando { versao: String },
    /// `versao` presente = a busca deu certo, e o que falhou foi baixar ou instalar.
    Falhou { texto: String, versao: Option<String> },
}

impl Atualizacao {
    /// Versao que da para instalar agora com um clique.
    pub fn disponivel(&self) -> Option<&str> {
        match self {
            Self::Disponivel { versao, .. } | Self::Falhou { versao: Some(versao), .. } => Some(versao),
            _ => None,
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn exemplo() -> Manifesto {
        Manifesto { versao: "1.5.1".into(), tamanho: 13_000_000, sha256: "ab".repeat(32), novidades: vec!["Corrige as fans.".into()] }
    }

    #[test]
    fn versoes() {
        assert!(Versao::ler("1.10.0") > Versao::ler("1.9.9") && Versao::ler("2.0.0") > Versao::ler("1.99.99"));
        for ruim in ["", "1.4", "1.4.0.0", "01.4.0", "1.4.0-beta", "v1.4.0", "1.4.+1", "1.4.70000", "1.4.0/x", " 1.4.0"] {
            assert_eq!(Versao::ler(ruim), None, "{ruim}");
        }
        assert_eq!(Versao::atual().to_string(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn ida_e_volta_confere_os_mesmos_bytes() {
        let mut vistos = Vec::new();
        let t = escrever(&exemplo(), |b| {
            vistos = b.to_vec();
            Ok([7; 64])
        })
        .unwrap();
        let m = ler(t.as_bytes(), |b, a| b == vistos && *a == [7; 64]).unwrap();
        assert_eq!(m, exemplo());
        assert!(vistos.starts_with(CONTEXTO));
    }

    #[test]
    fn sem_assinatura_o_conteudo_nem_e_lido() {
        let bom = escrever(&exemplo(), |_| Ok([7; 64])).unwrap();
        assert!(ler(bom.as_bytes(), |_, _| false).unwrap_err().contains("assinatura"));
        let nunca = |_: &[u8], _: &[u8; 64]| -> bool { panic!("nem deveria conferir") };
        for ruim in [String::new(), "MATIZ1 ".into(), "{}".into(), bom.replace("MATIZ1", "MATIZ2"), bom.replacen("07", "0G", 1), bom.replacen("07", "", 1), "x".repeat(MAX_MANIFESTO + 1)] {
            assert!(ler(ruim.as_bytes(), nunca).is_err());
        }
    }

    #[test]
    fn assinado_mas_fora_do_formato() {
        for m in [
            Manifesto { versao: "1/1".into(), ..exemplo() },
            Manifesto { tamanho: 0, ..exemplo() },
            Manifesto { tamanho: MAX_INSTALADOR + 1, ..exemplo() },
            Manifesto { sha256: "AB".repeat(32), ..exemplo() },
            Manifesto { novidades: vec!["a\nb".into()], ..exemplo() },
        ] {
            assert!(escrever(&m, |_| Ok([0; 64])).is_err(), "{m:?}");
            let t = format!("{MARCA}{}\n{}", "00".repeat(64), serde_json::to_string(&m).unwrap());
            assert!(ler(t.as_bytes(), |_, _| true).is_err(), "{m:?}");
        }
    }

    #[test]
    fn enderecos_fixos() {
        assert_eq!(endereco_do_manifesto(), "https://github.com/MOGSeven/matiz/releases/latest/download/atualizacao.txt");
        assert_eq!(endereco_do_instalador(Versao(1, 5, 0)), "https://github.com/MOGSeven/matiz/releases/download/v1.5.0/InstalarMatiz.exe");
        assert!(de_hex::<64>(CHAVE_PUBLICA.trim()).is_some());
    }
}
