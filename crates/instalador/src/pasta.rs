//! Escolha da pasta: as regras que nao dependem do disco. As que dependem ficam em `instalar::validar_pasta`.
use crate::carga::nome_valido;
use crate::erro::{Erro, Res};
use std::path::{Path, PathBuf};

pub const PADRAO: &str = r"C:\Matiz";
pub const PROGRAMA: &str = "programa";
pub const DADOS: &str = "dados";
pub const DESENVOLVIMENTO: &str = "desenvolvimento";

/// Pastas em que nunca se instala, e as que so aceitam uma subpasta propria.
pub struct Sistema {
    pub windows: PathBuf,
    pub programas: Vec<PathBuf>,
}

/// Transforma o texto digitado em caminho absoluto simples (`C:\Pasta\Matiz`).
pub fn interpretar(texto: &str, sistema: &Sistema) -> Res<PathBuf> {
    let t = texto.trim().trim_matches('"').replace('/', "\\");
    let t = t.trim_end_matches('\\');
    let b = t.as_bytes();
    if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
        return Err(Erro::novo("Escreva o caminho completo de uma pasta deste computador, como C:\\Matiz."));
    }
    let resto = t[2..].strip_prefix('\\').unwrap_or_default();
    if resto.is_empty() {
        return Err(Erro::novo("Escolha uma pasta, e não o disco inteiro. Por exemplo: C:\\Matiz."));
    }
    if !nome_valido(&resto.replace('\\', "/")) || t.chars().count() > 120 {
        return Err(Erro::novo("O caminho tem algum nome que o Windows não aceita ou é longo demais."));
    }
    let pasta = PathBuf::from(format!("{}:\\{resto}", (b[0] as char).to_ascii_uppercase()));
    if dentro_de(&pasta, &sistema.windows) || dentro_de(&sistema.windows, &pasta) {
        return Err(Erro::novo("A pasta do Windows não pode ser usada."));
    }
    if sistema.programas.iter().any(|p| dentro_de(p, &pasta)) {
        return Err(Erro::novo("Escolha uma subpasta própria, como C:\\Program Files\\Matiz."));
    }
    Ok(pasta)
}

fn partes(p: &Path) -> Vec<String> {
    p.to_string_lossy().trim_end_matches('\\').to_lowercase().split('\\').map(String::from).collect()
}

/// Verdadeiro tambem quando sao iguais. Compara por componente, sem diferenciar maiusculas.
pub fn dentro_de(p: &Path, base: &Path) -> bool {
    partes(p).starts_with(&partes(base))
}

pub fn iguais(a: &Path, b: &Path) -> bool {
    partes(a) == partes(b)
}

/// Uma pasta com coisas de outra pessoa ou programa seria trancada junto: por isso so aceita vazia ou ja do Matiz.
pub fn conteudo_aceito(entradas: &[String], ja_instalado_aqui: bool) -> Res<()> {
    let conhecida = |n: &String| {
        let n = n.to_lowercase();
        [PROGRAMA, DADOS, DESENVOLVIMENTO].contains(&n.as_str()) || n.starts_with("programa.") || n.starts_with("dados.")
    };
    match entradas.iter().find(|n| !conhecida(n)) {
        Some(n) if !ja_instalado_aqui => {
            Err(Erro::com("Essa pasta já tem outros arquivos. Escolha uma pasta vazia ou nova, para o Matiz não mexer no que não é dele.", format!("encontrado: {n}")))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn s() -> Sistema {
        Sistema { windows: r"C:\Windows".into(), programas: vec![r"C:\Program Files".into(), r"C:\Program Files (x86)".into()] }
    }

    #[test]
    fn aceita_e_normaliza() {
        for (t, esperado) in [
            (r"C:\Matiz", r"C:\Matiz"),
            (" \"c:/Matiz/\" ", r"C:\Matiz"),
            (r"D:\Programas\Matiz RGB\", r"D:\Programas\Matiz RGB"),
            (r"C:\Program Files\Matiz", r"C:\Program Files\Matiz"),
            (r"C:\WindowsMatiz", r"C:\WindowsMatiz"),
        ] {
            assert_eq!(interpretar(t, &s()).unwrap(), PathBuf::from(esperado), "{t}");
        }
    }

    #[test]
    fn recusa() {
        for t in [
            "", "Matiz", r"\Matiz", r"C:Matiz", "C:", r"C:\", r"C:\\", r"\\servidor\x", r"\\?\C:\x", r"C:\a\..\b", r"C:\..", r"C:\Matiz.", r"C:\a:b", r"C:\NUL",
            r"C:\Windows", r"c:\windows\Temp\x", r"C:\Program Files", r"C:\program files (x86)\", r"C:\a\\b", "C:\\a\tb", "é:\\x",
        ] {
            assert!(interpretar(t, &s()).is_err(), "{t:?} deveria ser recusado");
        }
        assert!(interpretar(&format!(r"C:\{}", "a".repeat(130)), &s()).is_err());
    }

    #[test]
    fn conteudo() {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(conteudo_aceito(&[], false).is_ok());
        assert!(conteudo_aceito(&v(&["desenvolvimento"]), false).is_ok());
        assert!(conteudo_aceito(&v(&["Programa", "dados", "dados.antigos-1"]), false).is_ok());
        assert!(conteudo_aceito(&v(&["dados", "fotos"]), false).is_err());
        assert!(conteudo_aceito(&v(&["dados", "notas.txt"]), true).is_ok());
    }

    #[test]
    fn dentro() {
        assert!(dentro_de(Path::new(r"C:\Matiz\programa\Matiz.exe"), Path::new(r"c:\matiz\PROGRAMA")));
        assert!(!dentro_de(Path::new(r"C:\Matiz\programa2\x.exe"), Path::new(r"C:\Matiz\programa")));
    }
}