//! Chave que assina as atualizacoes. A privada fica cifrada pela conta do Windows (DPAPI), fora da pasta do codigo. A copia
//! de seguranca, protegida por senha, e feita pelo `copiar-chave.ps1`.
use crate::assinatura::{self, Chave, conferir_status};
use crate::{Resultado, gravar, ler};
use matiz_nucleo::atualizacao::{self, CHAVE_PUBLICA, Manifesto, MAX_INSTALADOR, Versao, de_hex, em_hex};
use std::fs;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_ECCPRIVATE_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PRIVATE_P256_MAGIC, BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptImportKeyPair, BCryptSignHash, CRYPT_INTEGER_BLOB,
    CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

/// Cabecalho (8), X, Y e o segredo.
const TAMANHO: usize = 8 + 32 * 3;

/// Cria a chave. Nunca substitui uma existente: quem ja instalou o Matiz so aceita a chave antiga.
pub fn gerar(privada: &Path, publica: &Path) -> Resultado<()> {
    if privada.exists() {
        return Err(format!("{} já existe. Trocar a chave impediria todos os Matiz instalados de atualizar.", privada.display()));
    }
    let blob = nova()?;
    let cifrado = dpapi(&blob, true)?;
    if dpapi(&cifrado, false)? != blob {
        return Err("a chave cifrada não voltou igual".into());
    }
    let mut f = fs::OpenOptions::new().write(true).create_new(true).open(privada).map_err(|e| format!("{}: {e}", privada.display()))?;
    std::io::Write::write_all(&mut f, &cifrado).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", privada.display()))?;
    gravar(publica, format!("{}\n", em_hex(&blob[8..72])).as_bytes())?;
    println!("chave criada em {}; pública em {}", privada.display(), publica.display());
    Ok(())
}

/// Assina o instalador pronto e confere o resultado com a chave publica que vai dentro do programa.
pub fn assinar(privada: &Path, instalador: &Path, versao: &str, novidades: &Path, saida: &Path) -> Resultado<()> {
    let exe = ler(instalador)?;
    crate::verificar(instalador)?;
    if Versao::ler(versao) != Some(Versao::atual()) {
        return Err(format!("a versão {versao} não é a desta compilação ({})", Versao::atual()));
    }
    if exe.len() as u64 > MAX_INSTALADOR {
        return Err("instalador grande demais".into());
    }
    let novidades = String::from_utf8(ler(novidades)?).map_err(|_| "novidades precisam estar em UTF-8")?;
    let m = Manifesto {
        versao: versao.into(),
        tamanho: exe.len() as u64,
        sha256: em_hex(&assinatura::sha256(exe.as_slice()).map_err(|e| e.to_string())?),
        novidades: novidades.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect(),
    };
    let blob = dpapi(&ler(privada)?, false)?;
    let texto = atualizacao::escrever(&m, |dados| assinar_dados(&blob, dados))?;
    let publica = de_hex::<64>(CHAVE_PUBLICA.trim()).ok_or("chave pública inválida")?;
    atualizacao::ler(texto.as_bytes(), |d, a| assinatura::verificar(&publica, d, a)).map_err(|_| "a chave privada não é o par da chave pública do programa: ninguém aceitaria esta atualização")?;
    gravar(saida, texto.as_bytes())?;
    println!("{} assinado para a versão {versao}", saida.display());
    Ok(())
}

fn nova() -> Resultado<Vec<u8>> {
    let mut h = null_mut();
    // SAFETY: pseudo-handle do algoritmo; `h` recebe um handle novo.
    erro(unsafe { BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut h, 256, 0) }, "gerar chave")?;
    let h = Chave(h);
    let (mut blob, mut n) = (vec![0u8; TAMANHO], 0);
    // SAFETY: chave ainda nao finalizada; o destino tem o tamanho informado.
    unsafe {
        erro(BCryptFinalizeKeyPair(h.0, 0), "finalizar chave")?;
        erro(BCryptExportKey(h.0, null_mut(), BCRYPT_ECCPRIVATE_BLOB, blob.as_mut_ptr(), blob.len() as u32, &mut n, 0), "exportar chave")?;
    }
    if n as usize != TAMANHO { Err("chave com tamanho inesperado".into()) } else { Ok(blob) }
}

fn assinar_dados(blob: &[u8], dados: &[u8]) -> Resultado<[u8; 64]> {
    if blob.len() != TAMANHO || blob[..4] != BCRYPT_ECDSA_PRIVATE_P256_MAGIC.to_le_bytes() {
        return Err("arquivo de chave inválido".into());
    }
    let resumo = assinatura::sha256(dados).map_err(|e| e.to_string())?;
    let mut h = null_mut();
    // SAFETY: blob com o tamanho e o cabecalho conferidos acima.
    erro(unsafe { BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, null_mut(), BCRYPT_ECCPRIVATE_BLOB, &mut h, blob.as_ptr(), blob.len() as u32, 0) }, "abrir chave")?;
    let h = Chave(h);
    let (mut a, mut n) = ([0u8; 64], 0);
    // SAFETY: resumo de 32 bytes e destino de 64.
    erro(unsafe { BCryptSignHash(h.0, null(), resumo.as_ptr(), 32, a.as_mut_ptr(), 64, &mut n, 0) }, "assinar")?;
    if n == 64 { Ok(a) } else { Err("assinatura com tamanho inesperado".into()) }
}

fn erro(s: i32, o_que: &str) -> Resultado<()> {
    conferir_status(s, o_que).map_err(|e| e.to_string())
}

fn dpapi(dados: &[u8], cifrar: bool) -> Resultado<Vec<u8>> {
    let entrada = CRYPT_INTEGER_BLOB { cbData: dados.len() as u32, pbData: dados.as_ptr().cast_mut() };
    let mut saida = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: a entrada so e lida; a saida e alocada pelo Windows, copiada e liberada aqui.
    unsafe {
        let ok = if cifrar {
            CryptProtectData(&entrada, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut saida)
        } else {
            CryptUnprotectData(&entrada, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut saida)
        };
        if ok == 0 {
            return Err(format!("esta chave só abre na conta do Windows que a criou ({})", std::io::Error::last_os_error()));
        }
        let v = std::slice::from_raw_parts(saida.pbData, saida.cbData as usize).to_vec();
        LocalFree(saida.pbData.cast());
        Ok(v)
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn assina_confere_e_recusa_adulterado() {
        let blob = nova().unwrap();
        let publica: [u8; 64] = blob[8..72].try_into().unwrap();
        let m = Manifesto { versao: "9.9.9".into(), tamanho: 5, sha256: "0a".repeat(32), novidades: vec!["Novidade.".into()] };
        let t = atualizacao::escrever(&m, |d| assinar_dados(&blob, d)).unwrap();
        let ler_com = |t: &str, p: &[u8; 64]| atualizacao::ler(t.as_bytes(), |d, a| assinatura::verificar(p, d, a));
        assert_eq!(ler_com(&t, &publica).unwrap(), m);
        assert!(ler_com(&t.replace("9.9.9", "9.9.8"), &publica).is_err());
        assert!(ler_com(&t.replace("0a0a", "0b0a"), &publica).is_err());
        let outra: [u8; 64] = nova().unwrap()[8..72].try_into().unwrap();
        assert!(ler_com(&t, &outra).is_err(), "chave de outra pessoa");
    }

    #[test]
    fn chave_cifrada_nunca_e_substituida() {
        let pasta = std::env::temp_dir().join(format!("matiz-chave-{}", std::process::id()));
        fs::create_dir_all(&pasta).unwrap();
        let (a, b) = (pasta.join("p.dpapi"), pasta.join("publica.txt"));
        gerar(&a, &b).unwrap();
        let antes = fs::read(&a).unwrap();
        let blob = dpapi(&antes, false).unwrap();
        assert_eq!(fs::read_to_string(&b).unwrap().trim(), em_hex(&blob[8..72]));
        assert!(!antes.windows(32).any(|j| j == &blob[72..]), "o segredo nao aparece no arquivo");
        assert!(gerar(&a, &b).is_err());
        assert_eq!(fs::read(&a).unwrap(), antes);
        fs::remove_dir_all(pasta).unwrap();
    }
}
