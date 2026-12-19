//! Endereco dos formularios de problema e de pedido de suporte. O Matiz nao envia nada: abre a pagina no navegador, e a
//! pessoa revisa e publica. Os ids dos campos sao os de `.github/ISSUE_TEMPLATE`.

/// "dono/repositorio" no GitHub. Vazio = ainda nao publicado: a interface so oferece copiar e salvar o relatorio.
pub const REPOSITORIO: &str = "MOGSeven/matiz";

/// O Windows nao abre enderecos maiores que isto. O relatorio completo vai pela area de transferencia.
const MAX_ENDERECO: usize = 2000;
const MAX_CAMPO: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Assunto {
    Problema,
    Dispositivo,
}

/// Endereco do formulario, ou `None` enquanto nao ha repositorio. `titulo` e o que a pessoa escreveu ou o modelo da peca;
/// `windows` e so a versao, como "Windows 11 (26100)".
pub fn endereco(assunto: Assunto, titulo: &str, windows: &str) -> Option<String> {
    montar(REPOSITORIO, assunto, titulo, windows)
}

fn montar(repositorio: &str, assunto: Assunto, titulo: &str, windows: &str) -> Option<String> {
    let (dono, nome) = repositorio.split_once('/')?;
    let valido = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if !valido(dono) || !valido(nome) {
        return None;
    }
    let (modelo, prefixo) = match assunto {
        Assunto::Problema => ("problema.yml", "[Problema] "),
        Assunto::Dispositivo => ("dispositivo.yml", "[Dispositivo] "),
    };
    let base = format!("https://github.com/{repositorio}/issues/new?template={modelo}&versao={}", codificar(env!("CARGO_PKG_VERSION")));
    let mut url = base.clone();
    for (campo, valor) in [("windows", windows.to_string()), ("title", format!("{prefixo}{}", titulo.trim()))] {
        let valor: String = valor.chars().filter(|c| !c.is_control()).take(MAX_CAMPO).collect();
        let parte = format!("&{campo}={}", codificar(&valor));
        if url.len() + parte.len() <= MAX_ENDERECO {
            url.push_str(&parte);
        }
    }
    Some(url)
}

fn codificar(s: &str) -> String {
    let mut v = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => v.push(b as char),
            _ => v.push_str(&format!("%{b:02X}")),
        }
    }
    v
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn sem_repositorio_valido_nao_ha_endereco() {
        for ruim in ["", "dono", "dono/", "/nome", "dono/nome/extra", "dono/no me", "dono/nome?x=1", "dono/nome#"] {
            assert_eq!(montar(ruim, Assunto::Problema, "a", "b"), None, "{ruim}");
        }
    }

    #[test]
    fn texto_da_pessoa_nao_muda_o_endereco() {
        let u = montar("dono/matiz", Assunto::Problema, "Não liga & pisca?#\r\n&template=outro.yml\"", "Windows 11 (26100)").unwrap();
        assert!(u.starts_with("https://github.com/dono/matiz/issues/new?template=problema.yml&versao="));
        assert_eq!((u.matches("&template=").count(), u.matches('#').count(), u.matches('"').count()), (0, 0, 0));
        assert!(u.contains("N%C3%A3o%20liga%20%26%20pisca%3F%23") && u.contains("&windows=Windows%2011%20%2826100%29"));
    }

    #[test]
    fn cabe_no_que_o_windows_abre() {
        let u = montar("dono/matiz", Assunto::Dispositivo, &"\u{1F3A8}".repeat(5000), &"é".repeat(5000)).unwrap();
        assert!(u.len() <= MAX_ENDERECO && u.is_ascii() && u.contains("template=dispositivo.yml"));
    }
}