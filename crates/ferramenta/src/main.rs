//! Ferramenta de linha de comando do Matiz: gera o icone, monta e confere o instalador.
// Os mesmos arquivos do instalador, para quem escreve e quem le a carga nunca divergirem.
#[path = "../../servico/src/assinatura.rs"]
mod assinatura;
mod chave;
#[allow(dead_code)]
#[path = "../../instalador/src/carga.rs"]
mod carga;
#[allow(dead_code)]
#[path = "../../instalador/src/icone.rs"]
mod icone;
#[path = "../../instalador/src/png.rs"]
mod png;
#[allow(dead_code)]
#[path = "../../instalador/src/resumo.rs"]
mod resumo;

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USO: &str = "\
matiz-ferramenta icone <saida.ico> [conferencia.png]
matiz-ferramenta empacotar <instalador-sem-carga.exe> <saida.exe> <nome=arquivo | nome/=pasta>...
matiz-ferramenta verificar <instalador.exe>
matiz-ferramenta gerar-chave <privada.dpapi> <publica.txt>
matiz-ferramenta assinar <privada.dpapi> <instalador.exe> <versao> <novidades.txt> <saida.txt>";

type Resultado<T> = Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let partes: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = match partes.as_slice() {
        ["icone", saida] => gerar_icone(Path::new(saida), None),
        ["icone", saida, conferencia] => gerar_icone(Path::new(saida), Some(Path::new(conferencia))),
        ["empacotar", base, saida, itens @ ..] if !itens.is_empty() => empacotar(Path::new(base), Path::new(saida), itens),
        ["verificar", exe] => verificar(Path::new(exe)),
        ["gerar-chave", privada, publica] => chave::gerar(Path::new(privada), Path::new(publica)),
        ["assinar", privada, exe, versao, novidades, saida] => chave::assinar(Path::new(privada), Path::new(exe), versao, Path::new(novidades), Path::new(saida)),
        _ => Err(format!("uso:\n{USO}")),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("erro: {e}");
            ExitCode::FAILURE
        }
    }
}

fn gravar(caminho: &Path, dados: &[u8]) -> Resultado<()> {
    fs::write(caminho, dados).map_err(|e| format!("{}: {e}", caminho.display()))
}

const TAMANHOS: [u32; 8] = [16, 20, 24, 32, 48, 64, 128, 256];

fn gerar_icone(saida: &Path, conferencia: Option<&Path>) -> Resultado<()> {
    gravar(saida, &montar_ico(&TAMANHOS.map(|l| (l, icone::desenhar(l)))))?;
    if let Some(c) = conferencia {
        gravar(c, &folha_de_conferencia())?;
    }
    println!("{} ({} tamanhos)", saida.display(), TAMANHOS.len());
    Ok(())
}

/// Ate 48 px em BMP de 32 bits, que todo leitor de icone entende; acima disso, PNG.
fn montar_ico(imagens: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut ico = vec![0, 0, 1, 0];
    ico.extend((imagens.len() as u16).to_le_bytes());
    let mut posicao = 6 + 16 * imagens.len() as u32;
    let mut corpo = Vec::new();
    for (lado, rgba) in imagens {
        let dados = if *lado <= 48 { bmp(*lado, rgba) } else { png::codificar(*lado, *lado, rgba) };
        let byte_lado = if *lado >= 256 { 0 } else { *lado as u8 };
        ico.extend([byte_lado, byte_lado, 0, 0, 1, 0, 32, 0]);
        ico.extend((dados.len() as u32).to_le_bytes());
        ico.extend(posicao.to_le_bytes());
        posicao += dados.len() as u32;
        corpo.extend(dados);
    }
    ico.extend(corpo);
    ico
}

fn bmp(lado: u32, rgba: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend(40u32.to_le_bytes());
    v.extend(lado.to_le_bytes());
    // O formato exige o dobro da altura: cores mais mascara.
    v.extend((lado * 2).to_le_bytes());
    v.extend([1, 0, 32, 0]);
    v.extend([0; 24]);
    let linhas = || rgba.chunks_exact(lado as usize * 4).rev();
    for linha in linhas() {
        for p in linha.as_chunks::<4>().0 {
            v.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    for linha in linhas() {
        let mut mascara = vec![0u8; lado.div_ceil(32) as usize * 4];
        for (x, p) in linha.as_chunks::<4>().0.iter().enumerate() {
            if p[3] == 0 {
                mascara[x / 8] |= 0x80 >> (x % 8);
            }
        }
        v.extend(mascara);
    }
    v
}

/// PNG de 512 px com o icone grande e os pequenos ampliados, em fundo claro e escuro, so para olhar.
fn folha_de_conferencia() -> Vec<u8> {
    const L: usize = 512;
    let mut tela = vec![0u8; L * L * 4];
    for (i, p) in tela.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let tom = if i / L < 256 { [32, 32, 36, 255] } else { [238, 238, 240, 255] };
        p.copy_from_slice(&tom);
    }
    let mut colar = |lado: u32, zoom: usize, x0: usize, y0: usize| {
        let img = icone::desenhar(lado);
        for y in 0..lado as usize * zoom {
            for x in 0..lado as usize * zoom {
                let o = (y / zoom * lado as usize + x / zoom) * 4;
                let d = ((y0 + y) * L + x0 + x) * 4;
                let a = u32::from(img[o + 3]);
                for c in 0..3 {
                    tela[d + c] = ((u32::from(img[o + c]) * a + u32::from(tela[d + c]) * (255 - a)) / 255) as u8;
                }
            }
        }
    };
    for base in [0, 256] {
        colar(128, 1, 8, base + 8);
        colar(64, 1, 144, base + 8);
        colar(48, 1, 216, base + 8);
        colar(32, 1, 272, base + 8);
        colar(24, 1, 312, base + 8);
        colar(20, 1, 344, base + 8);
        colar(16, 1, 372, base + 8);
        colar(16, 8, 144, base + 88);
        colar(24, 5, 280, base + 96);
        colar(48, 2, 408, base + 100);
    }
    png::codificar(L as u32, L as u32, &tela)
}

fn empacotar(base: &Path, saida: &Path, itens: &[&str]) -> Resultado<()> {
    let exe = ler(base)?;
    if !matches!(carga::abrir(&mut std::io::Cursor::new(&exe)), Err(carga::Erro::Ausente)) {
        return Err(format!("{} já tem carga anexada", base.display()));
    }
    let mut arquivos = Vec::new();
    for item in itens {
        let (nome, origem) = item.split_once('=').ok_or_else(|| format!("esperava nome=arquivo: {item}"))?;
        let origem = PathBuf::from(origem);
        match nome.strip_suffix('/') {
            Some(prefixo) => juntar_pasta(prefixo, &origem, &mut arquivos)?,
            None => arquivos.push((nome.to_string(), ler(&origem)?)),
        }
    }
    let parcial = saida.with_extension("parcial");
    let escrever = || -> Result<(), carga::Erro> {
        let mut f = BufWriter::new(File::create(&parcial)?);
        f.write_all(&exe)?;
        carga::anexar(&mut f, &arquivos)?;
        f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        Ok(())
    };
    escrever().map_err(|e| e.to_string())?;
    verificar(&parcial)?;
    fs::rename(&parcial, saida).map_err(|e| format!("{}: {e}", saida.display()))?;
    println!("SHA-256 {}  {}", resumo::hexadecimal(&resumo::sha256(&ler(saida)?)), saida.display());
    Ok(())
}

fn juntar_pasta(prefixo: &str, pasta: &Path, arquivos: &mut Vec<(String, Vec<u8>)>) -> Resultado<()> {
    let erro = |e: std::io::Error| format!("{}: {e}", pasta.display());
    let mut entradas = fs::read_dir(pasta).map_err(erro)?.collect::<Result<Vec<_>, _>>().map_err(erro)?;
    entradas.sort_by_key(fs::DirEntry::file_name);
    for e in entradas {
        let nome = format!("{prefixo}/{}", e.file_name().to_string_lossy());
        if e.file_type().map_err(erro)?.is_dir() {
            juntar_pasta(&nome, &e.path(), arquivos)?;
        } else {
            arquivos.push((nome, ler(&e.path())?));
        }
    }
    Ok(())
}

fn ler(caminho: &Path) -> Resultado<Vec<u8>> {
    fs::read(caminho).map_err(|e| format!("{}: {e}", caminho.display()))
}

fn verificar(exe: &Path) -> Resultado<()> {
    let mut f = File::open(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let c = carga::abrir(&mut f).map_err(|e| e.to_string())?;
    carga::conferir(&mut f, &c).map_err(|e| e.to_string())?;
    for i in &c.itens {
        println!("  {:>10}  {}  {}", i.tamanho, &resumo::hexadecimal(&i.resumo)[..16], i.nome);
    }
    println!("{} arquivos, {} bytes, todos conferidos", c.itens.len(), c.total);
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn ico_aponta_para_dentro_do_arquivo() {
        let ico = montar_ico(&TAMANHOS.map(|l| (l, vec![255; (l * l * 4) as usize])));
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 8, 0]);
        let mut esperado = 6 + 16 * 8;
        for (i, lado) in TAMANHOS.iter().enumerate() {
            let e = &ico[6 + 16 * i..22 + 16 * i];
            assert_eq!(u32::from(e[0]), lado % 256);
            let (tam, pos) = (u32::from_le_bytes(e[8..12].try_into().unwrap()), u32::from_le_bytes(e[12..].try_into().unwrap()));
            assert_eq!(pos, esperado);
            let png = ico[pos as usize..].starts_with(b"\x89PNG");
            assert_eq!(png, *lado > 48);
            esperado += tam;
        }
        assert_eq!(esperado as usize, ico.len());
    }

    #[test]
    fn empacota_e_verifica() {
        let pasta = std::env::temp_dir().join(format!("matiz-ferramenta-{}", std::process::id()));
        fs::create_dir_all(pasta.join("mod/sub")).unwrap();
        let p = |n: &str| pasta.join(n);
        fs::write(p("base.exe"), b"MZ...").unwrap();
        fs::write(p("mod/a.bin"), b"a").unwrap();
        fs::write(p("mod/sub/b.bin"), b"bb").unwrap();
        let item = format!("modulos/={}", p("mod").display());
        empacotar(&p("base.exe"), &p("saida.exe"), &[&item]).unwrap();
        let c = carga::abrir(&mut File::open(p("saida.exe")).unwrap()).unwrap();
        assert_eq!(c.itens.iter().map(|i| i.nome.as_str()).collect::<Vec<_>>(), ["modulos/a.bin", "modulos/sub/b.bin"]);
        assert!(empacotar(&p("saida.exe"), &p("x.exe"), &[&item]).is_err(), "nao empilha cargas");
        assert!(empacotar(&p("base.exe"), &p("x.exe"), &["../x=nada"]).is_err());
        fs::remove_dir_all(pasta).unwrap();
    }
}
