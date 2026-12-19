//! Preset em texto, para copiar e colar em uma conversa. Nada passa por servidor.
//! Formato: "MATIZ1-" + base64url(JSON compacto do preset) + "-" + 4 digitos hexadecimais de conferencia.
use crate::Preset;

pub const PREFIXO: &str = "MATIZ1-";
/// Um preset com todas as camadas cabe com folga; acima disto nem tenta ler.
pub const MAX_CODIGO: usize = 16 * 1024;

const ALFABETO: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const VERSAO: u32 = 1;

const ESTRANHO: &str = "Isso não parece um código do Matiz. Ele começa com MATIZ1-.";
const GRANDE: &str = "Esse texto é grande demais para ser um código do Matiz.";
const INCOMPLETO: &str = "Esse código está incompleto. Copie de novo, do começo ao fim.";
const ALTERADO: &str = "Esse código está incompleto ou foi alterado. Copie de novo, do começo ao fim.";
const MAIS_NOVO: &str = "Esse código é de uma versão mais nova do Matiz.";

pub fn codificar(p: &Preset) -> String {
    let mut p = p.clone();
    arrumar(&mut p);
    // So falharia com chaves que nao sao texto ou falta de memoria; um preset arrumado nao tem nada disso.
    let json = serde_json::to_vec(&p).unwrap_or_default();
    let corpo = para_base64(&json);
    format!("{PREFIXO}{corpo}-{:04x}", conferencia(corpo.as_bytes()))
}

/// Aceita espacos e quebras de linha no meio. O erro e uma frase pronta para o usuario. O preset volta normalizado.
pub fn decodificar(texto: &str) -> Result<Preset, String> {
    ler(texto).map_err(String::from)
}

fn ler(texto: &str) -> Result<Preset, &'static str> {
    if texto.len() > 2 * MAX_CODIGO {
        return Err(GRANDE);
    }
    // Aplicativos de conversa quebram linhas e as vezes deixam marcas invisiveis ou de formatacao em volta.
    let limpo: String = texto.chars().filter(|c| !c.is_whitespace() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}')).collect();
    let limpo = limpo.trim_matches(['`', '"', '\'', '*']);
    if limpo.len() > MAX_CODIGO {
        return Err(GRANDE);
    }
    let resto = limpo.strip_prefix("MATIZ").ok_or(ESTRANHO)?;
    let digitos = resto.bytes().take_while(u8::is_ascii_digit).count();
    let (versao, resto) = resto.split_at(digitos);
    if versao.is_empty() {
        return Err(if resto.is_empty() { INCOMPLETO } else { ESTRANHO });
    }
    // Numero grande demais para u32 tambem e "mais novo".
    match versao.parse::<u32>() {
        Ok(VERSAO) => {}
        Ok(0) => return Err(ESTRANHO),
        _ => return Err(MAIS_NOVO),
    }
    if resto.is_empty() {
        return Err(INCOMPLETO);
    }
    // O "-" tambem existe no base64url, entao a conferencia e achada pela posicao, e nao pelo separador.
    let resto = resto.strip_prefix('-').ok_or(ESTRANHO)?.as_bytes();
    let (corpo, fim) = resto.split_at(resto.len().saturating_sub(5));
    let [b'-', digitos @ ..] = fim else { return Err(INCOMPLETO) };
    if corpo.is_empty() || digitos.len() != 4 || !digitos.iter().all(u8::is_ascii_hexdigit) {
        return Err(INCOMPLETO);
    }
    let lida = digitos.iter().fold(0u16, |v, &d| v << 4 | (d as char).to_digit(16).unwrap_or(0) as u16);
    if lida != conferencia(corpo) {
        return Err(ALTERADO);
    }
    let json = de_base64(corpo).ok_or(ALTERADO)?;
    // A conferencia bateu, entao o texto chegou inteiro: o que nao se entende e novidade (ex.: um efeito que nao existe aqui).
    let mut p: Preset = serde_json::from_slice(&json).map_err(|_| MAIS_NOVO)?;
    arrumar(&mut p);
    Ok(p)
}

/// Mesmos limites de `Config::normalizar`, mais a retirada de caracteres de controle, porque o nome vem de outra pessoa.
fn arrumar(p: &mut Preset) {
    let nome: String = p.nome.chars().filter(|c| !c.is_control()).collect();
    p.nome = nome.trim().chars().take(40).collect::<String>().trim_end().to_string();
    if p.nome.is_empty() {
        p.nome = "Preset compartilhado".into();
    }
    p.iluminacao.normalizar();
}

/// CRC-16/CCITT-FALSE do texto em base64: pega troca, falta e repeticao de letras. Nao e assinatura.
fn conferencia(dados: &[u8]) -> u16 {
    dados.iter().fold(0xffff, |crc: u16, &b| (0..8).fold(crc ^ (b as u16) << 8, |c, _| if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }))
}

fn para_base64(dados: &[u8]) -> String {
    let mut s = String::with_capacity(dados.len().div_ceil(3) * 4);
    for g in dados.chunks(3) {
        let v = (0..3).fold(0u32, |v, k| v << 8 | g.get(k).copied().unwrap_or(0) as u32);
        for k in 0..=g.len() {
            s.push(ALFABETO[(v >> (18 - 6 * k) & 63) as usize] as char);
        }
    }
    s
}

fn de_base64(texto: &[u8]) -> Option<Vec<u8>> {
    let mut saida = Vec::with_capacity(texto.len() / 4 * 3 + 2);
    for g in texto.chunks(4) {
        if g.len() == 1 {
            return None;
        }
        let mut v = 0u32;
        for k in 0..4 {
            let valor = match g.get(k) {
                Some(l) => ALFABETO.iter().position(|a| a == l)? as u32,
                None => 0,
            };
            v = v << 6 | valor;
        }
        let [_, bytes @ ..] = v.to_be_bytes();
        let (uteis, sobra) = bytes.split_at(g.len() - 1);
        // Bits de sobra diferentes de zero: nao foi este codificador que escreveu.
        if sobra.iter().any(|&b| b != 0) {
            return None;
        }
        saida.extend_from_slice(uteis);
    }
    Some(saida)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::{efeitos::TODOS, presets, Camada, Cor, Direcao, Iluminacao, Mistura};

    /// Gerador simples e repetivel (xorshift).
    struct Sorte(u64);

    impl Sorte {
        fn ate(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as usize % n
        }

        fn fracao(&mut self) -> f32 {
            self.ate(1 << 24) as f32 / (1 << 24) as f32
        }

        fn cores(&mut self) -> Vec<Cor> {
            (0..1 + self.ate(8)).map(|_| Cor::nova(self.ate(256) as u8, self.ate(256) as u8, self.ate(256) as u8)).collect()
        }

        fn direcao(&mut self) -> Direcao {
            [Direcao::Direita, Direcao::Esquerda, Direcao::Cima, Direcao::Baixo, Direcao::Expandir, Direcao::Contrair][self.ate(6)]
        }

        fn preset(&mut self) -> Preset {
            let camadas = (0..self.ate(5))
                .map(|_| Camada {
                    ativa: self.ate(2) == 0,
                    efeito: TODOS[self.ate(TODOS.len())],
                    cores: self.cores(),
                    velocidade: self.fracao(),
                    tamanho: self.fracao(),
                    direcao: self.direcao(),
                    opacidade: self.fracao(),
                    mistura: [Mistura::Normal, Mistura::Somar, Mistura::Clarear, Mistura::Multiplicar, Mistura::Mascara][self.ate(5)],
                })
                .collect();
            let nome = ["Ação \"Ñ\" \\ 日本 🌈", "a", "Nome com exatos quarenta caracteres....."][self.ate(3)].to_string();
            let iluminacao = Iluminacao { efeito: TODOS[self.ate(TODOS.len())], cores: self.cores(), velocidade: self.fracao(), brilho: self.fracao(), tamanho: self.fracao(), direcao: self.direcao(), camadas };
            Preset { nome, iluminacao }
        }
    }

    fn codigo_de(json: &str) -> String {
        let corpo = para_base64(json.as_bytes());
        format!("{PREFIXO}{corpo}-{:04x}", conferencia(corpo.as_bytes()))
    }

    #[test]
    fn base64_e_conferencia_seguem_o_padrao() {
        for (claro, codigo) in [("", ""), ("f", "Zg"), ("fo", "Zm8"), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(para_base64(claro.as_bytes()), codigo);
            assert_eq!(de_base64(codigo.as_bytes()).unwrap(), claro.as_bytes());
        }
        assert_eq!(para_base64(&[0xfb, 0xff]), "-_8");
        for ruim in ["A", "Zg==", "Zh", "Z+8", "AAAAA"] {
            assert_eq!(de_base64(ruim.as_bytes()), None, "{ruim}");
        }
        assert_eq!(conferencia(b"123456789"), 0x29b1);
    }

    #[test]
    fn ida_e_volta_exata() {
        let mut s = Sorte(0x5eed);
        let aleatorios = (0..2000).map(|_| s.preset()).collect::<Vec<_>>();
        for p in presets::de_fabrica().iter().chain(&aleatorios) {
            let codigo = codificar(p);
            assert!(codigo.len() < MAX_CODIGO / 4, "{}", codigo.len());
            assert_eq!(decodificar(&codigo).as_ref(), Ok(p));
        }
    }

    #[test]
    fn aceita_espacos_quebras_e_marcas_em_volta() {
        let p = Sorte(7).preset();
        let codigo = codificar(&p);
        let quebrado: String = codigo.chars().enumerate().map(|(k, c)| if k % 20 == 19 { format!("{c}\r\n \u{200b}") } else { c.to_string() }).collect();
        assert_eq!(decodificar(&format!("  ```\n{quebrado}\n```\u{feff} ")), Ok(p));
    }

    #[test]
    fn erros_explicam_o_que_houve() {
        let codigo = codificar(&Sorte(9).preset());
        for (texto, erro) in [
            ("", ESTRANHO),
            ("oi, tudo bem?", ESTRANHO),
            ("MATIZeiro", ESTRANHO),
            ("MATIZ0-abc-0000", ESTRANHO),
            ("MATIZ", INCOMPLETO),
            ("MATIZ1", INCOMPLETO),
            ("MATIZ1-", INCOMPLETO),
            ("MATIZ1--0000", INCOMPLETO),
            ("MATIZ1-abc", INCOMPLETO),
            ("MATIZ1-abc-00", INCOMPLETO),
            ("MATIZ1-çãéí-ffff", ALTERADO),
            ("MATIZ2-qualquer coisa", MAIS_NOVO),
            ("MATIZ99999999999999999999-x", MAIS_NOVO),
            (&codigo[..codigo.len() - 1], INCOMPLETO),
            (&codigo.replacen("MATIZ1-e", "MATIZ1-f", 1), ALTERADO),
            (&"M".repeat(MAX_CODIGO + 1), GRANDE),
            (&" ".repeat(2 * MAX_CODIGO + 1), GRANDE),
            (&codigo_de(r#"{"nome":"x","iluminacao":{"efeito":"EfeitoDoFuturo"}}"#), MAIS_NOVO),
            (&codigo_de("[[["), MAIS_NOVO),
        ] {
            assert_eq!(decodificar(texto), Err(erro.to_string()), "{texto:.40}");
        }
    }

    #[test]
    fn volta_sempre_normalizado() {
        let cores = vec!["\"#ffffff\""; 50].join(",");
        let camadas = vec![r##"{"cores":[],"opacidade":-9}"##; 30].join(",");
        let p = decodificar(&codigo_de(&format!(r#"{{"nome":"  \u0000\u001b{} ","iluminacao":{{"velocidade":1e30,"cores":[{cores}],"camadas":[{camadas}]}}}}"#, "é".repeat(90)))).unwrap();
        assert_eq!((p.nome.chars().count(), p.iluminacao.cores.len(), p.iluminacao.camadas.len()), (40, 8, 4));
        assert!(!p.nome.chars().any(char::is_control));
        let mut igual = p.iluminacao.clone();
        igual.normalizar();
        assert_eq!(igual, p.iluminacao);
        assert_eq!(decodificar(&codigo_de(r#"{"nome":" ","iluminacao":{}}"#)).unwrap().nome, "Preset compartilhado");

        // Codificar tambem arruma: NaN nao existe em JSON.
        let torto = Preset { nome: "x".into(), iluminacao: Iluminacao { velocidade: f32::NAN, cores: vec![], ..Default::default() } };
        assert_eq!(decodificar(&codificar(&torto)).unwrap().iluminacao, Iluminacao::default());
    }

    #[test]
    fn lixo_nunca_causa_panico_nem_passa() {
        let mut s = Sorte(0xbad);
        let codigo = codificar(&s.preset());
        for n in 0..codigo.len() {
            assert!(decodificar(&codigo[..n]).is_err(), "cortado em {n}");
        }
        for _ in 0..20_000 {
            // Bytes quaisquer, com e sem o prefixo certo.
            let bytes: Vec<u8> = (0..s.ate(80)).map(|_| s.ate(256) as u8).collect();
            let texto = String::from_utf8_lossy(&bytes);
            assert!(decodificar(&texto).is_err());
            assert!(decodificar(&format!("{PREFIXO}{texto}")).is_err());
            // JSON quebrado, mas com conferencia correta: exercita a leitura de verdade.
            let _ = decodificar(&codigo_de(&texto));
            // Uma letra trocada nunca passa: o CRC pega qualquer erro de ate 16 bits seguidos.
            let mut trocado = codigo.clone().into_bytes();
            let k = s.ate(trocado.len());
            let nova = ALFABETO[s.ate(64)];
            if !trocado[k].eq_ignore_ascii_case(&nova) {
                trocado[k] = nova;
                assert!(decodificar(&String::from_utf8(trocado).unwrap()).is_err());
            }
        }
    }
}