//! Troca um booleano dentro do config.json sem tocar no resto do texto: campos que este instalador nao conhece,
//! ordem e formatacao continuam iguais. So entende o necessario, mas recusa JSON invalido em vez de piora-lo.
use std::ops::Range;

const MAX_PROFUNDIDADE: u32 = 64;

/// `None` = o texto nao e um objeto JSON valido (ou `secao` existe e nao e objeto).
pub fn definir(texto: &str, secao: &str, chave: &str, valor: bool) -> Option<String> {
    let raiz = membros(texto, 0..texto.len())?;
    let (trecho, novo) = match raiz.iter().rev().find(|m| m.chave == secao) {
        Some(m) => {
            let dentro = membros(texto, m.valor.clone())?;
            match dentro.iter().rev().find(|m| m.chave == chave) {
                Some(alvo) => (alvo.valor.clone(), valor.to_string()),
                None => inserir(texto, &m.valor, &format!("\"{chave}\": {valor}"), dentro.is_empty()),
            }
        }
        None => inserir(texto, &(0..texto.len()), &format!("\"{secao}\": {{\"{chave}\": {valor}}}"), raiz.is_empty()),
    };
    Some(format!("{}{novo}{}", &texto[..trecho.start], &texto[trecho.end..]))
}

pub fn ler(texto: &str, secao: &str, chave: &str) -> Option<bool> {
    let raiz = membros(texto, 0..texto.len())?;
    let m = raiz.iter().rev().find(|m| m.chave == secao)?;
    let alvo = membros(texto, m.valor.clone())?.into_iter().rev().find(|m| m.chave == chave)?;
    texto[alvo.valor].parse().ok()
}

fn inserir(texto: &str, objeto: &Range<usize>, membro: &str, vazio: bool) -> (Range<usize>, String) {
    let abre = objeto.start + texto[objeto.clone()].find('{').unwrap_or(0) + 1;
    (abre..abre, if vazio { membro.to_string() } else { format!("{membro}, ") })
}

struct Membro<'a> {
    chave: &'a str,
    valor: Range<usize>,
}

fn membros(texto: &str, trecho: Range<usize>) -> Option<Vec<Membro<'_>>> {
    let mut l = Leitor { texto, b: &texto.as_bytes()[..trecho.end], i: trecho.start };
    l.espacos();
    let mut lista = Vec::new();
    l.objeto(0, &mut |chave, valor| lista.push(Membro { chave, valor }))?;
    l.espacos();
    (l.i == l.b.len()).then_some(lista)
}

struct Leitor<'a> {
    texto: &'a str,
    b: &'a [u8],
    i: usize,
}

impl<'a> Leitor<'a> {
    fn espacos(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.i += 1;
        }
    }

    fn come(&mut self, c: u8) -> Option<()> {
        (self.b.get(self.i) == Some(&c)).then(|| self.i += 1)
    }

    fn objeto(&mut self, nivel: u32, ao_achar: &mut dyn FnMut(&'a str, Range<usize>)) -> Option<()> {
        self.come(b'{')?;
        self.espacos();
        if self.come(b'}').is_some() {
            return Some(());
        }
        loop {
            self.espacos();
            let chave = self.cadeia()?;
            self.espacos();
            self.come(b':')?;
            self.espacos();
            let inicio = self.i;
            self.valor(nivel + 1)?;
            ao_achar(&self.texto[chave], inicio..self.i);
            self.espacos();
            if self.come(b',').is_none() {
                return self.come(b'}');
            }
        }
    }

    fn lista(&mut self, nivel: u32) -> Option<()> {
        self.come(b'[')?;
        self.espacos();
        if self.come(b']').is_some() {
            return Some(());
        }
        loop {
            self.espacos();
            self.valor(nivel + 1)?;
            self.espacos();
            if self.come(b',').is_none() {
                return self.come(b']');
            }
        }
    }

    fn valor(&mut self, nivel: u32) -> Option<()> {
        if nivel > MAX_PROFUNDIDADE {
            return None;
        }
        match self.b.get(self.i)? {
            b'{' => self.objeto(nivel, &mut |_, _| {}),
            b'[' => self.lista(nivel),
            b'"' => self.cadeia().map(|_| ()),
            _ => {
                let inicio = self.i;
                while self.b.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)) {
                    self.i += 1;
                }
                let t = &self.texto[inicio..self.i];
                let numero = t.starts_with(|c: char| c == '-' || c.is_ascii_digit()) && t.parse::<f64>().is_ok_and(f64::is_finite);
                (["true", "false", "null"].contains(&t) || numero).then_some(())
            }
        }
    }

    /// Devolve o miolo, sem aspas e sem interpretar escapes.
    fn cadeia(&mut self) -> Option<Range<usize>> {
        self.come(b'"')?;
        let inicio = self.i;
        loop {
            match self.b.get(self.i)? {
                b'"' => {
                    self.i += 1;
                    return Some(inicio..self.i - 1);
                }
                b'\\' => self.i += 2,
                0..=0x1F => return None,
                _ => self.i += 1,
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn d(t: &str, v: bool) -> Option<String> {
        definir(t, "preferencias", "iniciar_com_windows", v)
    }

    #[test]
    fn troca_so_o_valor() {
        let original = "{\r\n  \"versao\": 1,\n  \"x\": [1, {\"iniciar_com_windows\": true}],\n  \"preferencias\" : { \"fps\": 30, \"iniciar_com_windows\" : true , \"novo\": \"}\\\"{\" }\n}\n";
        let novo = d(original, false).unwrap();
        assert_eq!(novo, original.replace("\"iniciar_com_windows\" : true", "\"iniciar_com_windows\" : false"));
        assert_eq!(ler(&novo, "preferencias", "iniciar_com_windows"), Some(false));
        assert_eq!(d(&novo, true).unwrap(), original);
    }

    #[test]
    fn acrescenta_o_que_falta() {
        assert_eq!(d("{}", true).unwrap(), r#"{"preferencias": {"iniciar_com_windows": true}}"#);
        assert_eq!(d(r#"{"versao":1}"#, false).unwrap(), r#"{"preferencias": {"iniciar_com_windows": false}, "versao":1}"#);
        assert_eq!(d(r#"{"preferencias":{"fps":30}}"#, true).unwrap(), r#"{"preferencias":{"iniciar_com_windows": true, "fps":30}}"#);
        assert_eq!(d(r#"{"preferencias":{ }}"#, true).unwrap(), r#"{"preferencias":{"iniciar_com_windows": true }}"#);
    }

    #[test]
    fn acentos_e_escapes_ficam_intactos() {
        let t = r#"{"presets":[{"nome":"Pôr do sol \"1\" \\"}],"preferencias":{"iniciar_com_windows":true}}"#;
        assert_eq!(d(t, false).unwrap(), t.replace("true", "false"));
    }

    #[test]
    fn recusa_o_que_nao_entende() {
        for ruim in ["", "[]", "{", "{\"a\":1,}", "{\"a\" 1}", "{\"a\":1} x", "{\"a\":nada}", "{\"preferencias\":3}", "{\"a\":\"x\ny\"}", "{\"a\":\"\\", "\u{feff}{}", "{\"a\":inf}"] {
            assert_eq!(d(ruim, true), None, "{ruim:?}");
        }
        let fundo = format!("{{\"a\":{}{}}}", "[".repeat(500), "]".repeat(500));
        assert_eq!(d(&fundo, true), None);
    }
}