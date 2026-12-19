//! Carga anexada ao fim do InstalarMatiz.exe. Tambem incluido pela `ferramenta`, que a escreve.
//!
//! ```text
//! [exe original][conteudo dos arquivos, em sequencia][indice][rodape]
//! indice : quantidade u32, e por arquivo: tamanho do nome u16, nome UTF-8, tamanho u64, SHA-256
//! rodape : "MATIZPK1", tamanho do indice u32, tamanho do conteudo u64, SHA-256 do indice
//! ```
//! Inteiros em little-endian. Os nomes usam `/` e sao sempre relativos a pasta `programa`.
use crate::resumo::{Resumo, Sha256, sha256};
use std::io::{self, Read, Seek, SeekFrom, Write};

const MARCA: &[u8; 8] = b"MATIZPK1";
const RODAPE: usize = 8 + 4 + 8 + 32;
const MAX_INDICE: u32 = 1024 * 1024;
const MAX_ARQUIVOS: u32 = 2000;
const MAX_CONTEUDO: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub nome: String,
    pub tamanho: u64,
    pub resumo: Resumo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Carga {
    pub itens: Vec<Item>,
    /// Onde comeca o conteudo: tudo antes disto e o executavel sem carga.
    pub inicio: u64,
    pub total: u64,
}

#[derive(Debug)]
pub enum Erro {
    /// O executavel nao traz carga (e o caso do desinstalador).
    Ausente,
    Corrompida(String),
    Nome(String),
    Leitura(io::Error),
}

impl std::fmt::Display for Erro {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Erro::Ausente => write!(f, "este executável não contém os arquivos do Matiz"),
            Erro::Corrompida(o) => write!(f, "o instalador está corrompido ou incompleto ({o})"),
            Erro::Nome(n) => write!(f, "o instalador contém um nome de arquivo inválido: {n:?}"),
            Erro::Leitura(e) => write!(f, "não foi possível ler o instalador: {e}"),
        }
    }
}

impl From<io::Error> for Erro {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::UnexpectedEof => Erro::Corrompida("fim inesperado".into()),
            _ => Erro::Leitura(e),
        }
    }
}

fn corrompida<T>(motivo: &str) -> Result<T, Erro> {
    Err(Erro::Corrompida(motivo.into()))
}

/// Aceita so caminhos relativos simples. Recusa tudo que o Windows interpretaria de outro jeito:
/// `..`, unidade, UNC, fluxo alternativo (`:`), nome de dispositivo, ponto ou espaco no fim.
pub fn nome_valido(nome: &str) -> bool {
    const DISPOSITIVOS: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    !nome.is_empty()
        && nome.len() <= 200
        && nome.split('/').all(|parte| {
            let base = parte.split('.').next().unwrap_or_default().trim_end().to_uppercase();
            let numerado = ["COM", "LPT"].iter().any(|p| base.strip_prefix(p).is_some_and(|r| r.chars().count() == 1 && !r.starts_with(|c: char| c.is_ascii_alphabetic())));
            !parte.is_empty()
                && !parte.ends_with(['.', ' '])
                && !parte.starts_with(' ')
                && !parte.contains(|c: char| c.is_control() || r#"<>:"\|?*"#.contains(c))
                && !DISPOSITIVOS.contains(&base.as_str())
                && !numerado
        })
}

/// Uma passada que falhe no meio deixa `saida` incompleta: quem chama escreve em arquivo temporario.
#[cfg_attr(not(test), allow(dead_code))] // Usada pela `ferramenta`.
pub fn anexar(saida: &mut impl Write, arquivos: &[(String, Vec<u8>)]) -> Result<(), Erro> {
    let mut indice = (arquivos.len() as u32).to_le_bytes().to_vec();
    let mut total = 0u64;
    for (nome, conteudo) in arquivos {
        if !nome_valido(nome) {
            return Err(Erro::Nome(nome.clone()));
        }
        saida.write_all(conteudo)?;
        total += conteudo.len() as u64;
        indice.extend((nome.len() as u16).to_le_bytes());
        indice.extend(nome.as_bytes());
        indice.extend((conteudo.len() as u64).to_le_bytes());
        indice.extend(sha256(conteudo));
    }
    saida.write_all(&indice)?;
    saida.write_all(MARCA)?;
    saida.write_all(&(indice.len() as u32).to_le_bytes())?;
    saida.write_all(&total.to_le_bytes())?;
    saida.write_all(&sha256(&indice))?;
    Ok(())
}

/// Le e valida o indice. Nao confere o conteudo: isso acontece em `copiar`/`conferir`.
pub fn abrir(exe: &mut (impl Read + Seek)) -> Result<Carga, Erro> {
    let fim = exe.seek(SeekFrom::End(0))?;
    if fim < RODAPE as u64 {
        return Err(Erro::Ausente);
    }
    exe.seek(SeekFrom::Start(fim - RODAPE as u64))?;
    let mut rodape = [0u8; RODAPE];
    exe.read_exact(&mut rodape)?;
    let mut r = Leitor(&rodape);
    if r.bytes(8)? != MARCA {
        return Err(Erro::Ausente);
    }
    let tam_indice = r.u32()?;
    let total = r.u64()?;
    let esperado = r.resumo()?;
    if tam_indice > MAX_INDICE || total > MAX_CONTEUDO {
        return corrompida("tamanhos fora do limite");
    }
    let Some(inicio) = fim.checked_sub(RODAPE as u64 + u64::from(tam_indice) + total) else {
        return corrompida("tamanhos maiores que o arquivo");
    };
    exe.seek(SeekFrom::Start(inicio + total))?;
    let mut indice = vec![0u8; tam_indice as usize];
    exe.read_exact(&mut indice)?;
    if sha256(&indice) != esperado {
        return corrompida("índice não confere");
    }
    let mut r = Leitor(&indice);
    let quantidade = r.u32()?;
    if quantidade == 0 || quantidade > MAX_ARQUIVOS {
        return corrompida("quantidade de arquivos");
    }
    let mut itens: Vec<Item> = Vec::new();
    let mut soma = 0u64;
    for _ in 0..quantidade {
        let n = r.u16()? as usize;
        let Ok(nome) = std::str::from_utf8(r.bytes(n)?).map(str::to_string) else {
            return corrompida("nome ilegível");
        };
        if !nome_valido(&nome) {
            return Err(Erro::Nome(nome));
        }
        if itens.iter().any(|i| i.nome.to_lowercase() == nome.to_lowercase()) {
            return corrompida("arquivo repetido");
        }
        let tamanho = r.u64()?;
        let Some(s) = soma.checked_add(tamanho) else { return corrompida("soma dos tamanhos") };
        soma = s;
        itens.push(Item { nome, tamanho, resumo: r.resumo()? });
    }
    if !r.0.is_empty() || soma != total {
        return corrompida("índice inconsistente");
    }
    Ok(Carga { itens, inicio, total })
}

/// Entrega o conteudo do item em blocos e confere o resumo no fim. Se falhar, o que foi entregue nao vale.
pub fn copiar(exe: &mut (impl Read + Seek), carga: &Carga, item: usize, mut destino: impl FnMut(&[u8]) -> io::Result<()>) -> Result<(), Erro> {
    let anteriores: u64 = carga.itens[..item].iter().map(|i| i.tamanho).sum();
    let alvo = &carga.itens[item];
    exe.seek(SeekFrom::Start(carga.inicio + anteriores))?;
    let mut falta = alvo.tamanho;
    let mut bloco = vec![0u8; 256 * 1024];
    let mut resumo = Sha256::default();
    while falta > 0 {
        let n = falta.min(bloco.len() as u64) as usize;
        exe.read_exact(&mut bloco[..n])?;
        resumo.alimentar(&bloco[..n]);
        destino(&bloco[..n]).map_err(Erro::Leitura)?;
        falta -= n as u64;
    }
    if resumo.concluir() != alvo.resumo {
        return Err(Erro::Corrompida(format!("{} não confere", alvo.nome)));
    }
    Ok(())
}

/// Confere o resumo de todos os arquivos sem extrair nada.
pub fn conferir(exe: &mut (impl Read + Seek), carga: &Carga) -> Result<(), Erro> {
    (0..carga.itens.len()).try_for_each(|i| copiar(exe, carga, i, |_| Ok(())))
}

struct Leitor<'a>(&'a [u8]);

impl<'a> Leitor<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], Erro> {
        if n > self.0.len() {
            return corrompida("índice truncado");
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn fixo<const N: usize>(&mut self) -> Result<[u8; N], Erro> {
        let mut v = [0u8; N];
        v.copy_from_slice(self.bytes(N)?);
        Ok(v)
    }
    fn u16(&mut self) -> Result<u16, Erro> {
        self.fixo().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Result<u32, Erro> {
        self.fixo().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Result<u64, Erro> {
        self.fixo().map(u64::from_le_bytes)
    }
    fn resumo(&mut self) -> Result<Resumo, Erro> {
        self.fixo()
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::io::Cursor;

    fn exemplo() -> Vec<(String, Vec<u8>)> {
        vec![
            ("Matiz.exe".into(), vec![7; 300_000]),
            ("modulos/SmbusPIIX4.bin".into(), (0..=255).collect()),
            ("licencas/vazio.txt".into(), vec![]),
        ]
    }

    fn montar(arquivos: &[(String, Vec<u8>)]) -> Vec<u8> {
        let mut v = b"MZ executavel qualquer".to_vec();
        anexar(&mut v, arquivos).unwrap();
        v
    }

    /// Monta um indice arbitrario com rodape coerente, para testar a validacao depois do resumo.
    fn forjar(indice: &[u8], conteudo: &[u8]) -> Vec<u8> {
        let mut v = conteudo.to_vec();
        v.extend(indice);
        v.extend(MARCA);
        v.extend((indice.len() as u32).to_le_bytes());
        v.extend((conteudo.len() as u64).to_le_bytes());
        v.extend(sha256(indice));
        v
    }

    fn entrada(nome: &str, tamanho: u64) -> Vec<u8> {
        let mut v = (nome.len() as u16).to_le_bytes().to_vec();
        v.extend(nome.as_bytes());
        v.extend(tamanho.to_le_bytes());
        v.extend([0; 32]);
        v
    }

    #[test]
    fn ida_e_volta() {
        let mut c = Cursor::new(montar(&exemplo()));
        let carga = abrir(&mut c).unwrap();
        assert_eq!(carga.inicio, 22);
        conferir(&mut c, &carga).unwrap();
        for (i, (nome, conteudo)) in exemplo().iter().enumerate() {
            let mut saida = vec![];
            copiar(&mut c, &carga, i, |b| saida.write_all(b)).unwrap();
            assert_eq!((&carga.itens[i].nome, &saida), (nome, conteudo));
        }
    }

    #[test]
    fn exe_sem_carga() {
        assert!(matches!(abrir(&mut Cursor::new(vec![0u8; 10])), Err(Erro::Ausente)));
        assert!(matches!(abrir(&mut Cursor::new(vec![0u8; 5000])), Err(Erro::Ausente)));
    }

    #[test]
    fn qualquer_byte_trocado_e_percebido() {
        let arquivos = vec![("a.txt".to_string(), b"conteudo".to_vec()), ("b/c.bin".to_string(), vec![1, 2, 3])];
        let bom = montar(&arquivos);
        for i in 22..bom.len() {
            let mut ruim = bom.clone();
            ruim[i] ^= 0x10;
            let mut c = Cursor::new(ruim);
            assert!(abrir(&mut c).and_then(|x| conferir(&mut c, &x)).is_err(), "byte {i}");
        }
    }

    #[test]
    fn truncado_ou_com_tamanhos_absurdos() {
        let bom = montar(&exemplo());
        assert!(abrir(&mut Cursor::new(&bom[..bom.len() - 1])).is_err());
        // Cortado no comeco (download pela metade, por exemplo): os tamanhos nao cabem mais no arquivo.
        assert!(matches!(abrir(&mut Cursor::new(&bom[100..])), Err(Erro::Corrompida(_))));
        let mut ruim = bom.clone();
        let p = ruim.len() - RODAPE + 12;
        ruim[p..p + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(matches!(abrir(&mut Cursor::new(ruim)), Err(Erro::Corrompida(_))));
        let mut indice = 2u32.to_le_bytes().to_vec();
        indice.extend(entrada("a", u64::MAX));
        indice.extend(entrada("b", 2));
        assert!(matches!(abrir(&mut Cursor::new(forjar(&indice, b"x"))), Err(Erro::Corrompida(_))));
    }

    #[test]
    fn caminhos_maliciosos() {
        for nome in [
            "", "..", "../x", "a/../../x", "a/..", "/x", "C:/x", "C:x", "\\\\srv\\x", "a\\b", "a//b", "a/", "x:fluxo", "CON", "nul.txt", "modulos/COM1.bin", "lpt9",
            "COM¹", "fim.", "fim ", " inicio", "a\0b", "a\nb", "a*", "./a", "a/./b",
        ] {
            assert!(!nome_valido(nome), "{nome:?} deveria ser recusado");
            let mut indice = 1u32.to_le_bytes().to_vec();
            indice.extend(entrada(nome, 0));
            assert!(matches!(abrir(&mut Cursor::new(forjar(&indice, b""))), Err(Erro::Nome(_))), "{nome:?}");
            assert!(matches!(anexar(&mut vec![], &[(nome.into(), vec![])]), Err(Erro::Nome(_))), "{nome:?}");
        }
        for nome in ["Matiz.exe", "LEIA-ME.txt", "modulos/SmbusI801.bin", "licencas/Licença.txt", "COMUM.txt", "console.txt", "COM10", "..a/b"] {
            assert!(nome_valido(nome), "{nome:?} deveria ser aceito");
        }
    }

    #[test]
    fn repetidos_diferindo_so_na_caixa() {
        let mut indice = 2u32.to_le_bytes().to_vec();
        indice.extend(entrada("Matiz.exe", 0));
        indice.extend(entrada("MATIZ.EXE", 0));
        assert!(matches!(abrir(&mut Cursor::new(forjar(&indice, b""))), Err(Erro::Corrompida(_))));
    }
}
