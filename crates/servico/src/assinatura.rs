//! SHA-256 e ECDSA P-256 pela criptografia do Windows (CNG). Usado pelo servico, que so confere, e pela ferramenta, que
//! tambem assina.
use std::io::{self, Read};
use std::ptr::null_mut;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_HASH_HANDLE, BCRYPT_KEY_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash,
    BCryptDestroyKey, BCryptFinishHash, BCryptHashData, BCryptImportKeyPair, BCryptVerifySignature,
};

pub struct Chave(pub BCRYPT_KEY_HANDLE);

impl Drop for Chave {
    fn drop(&mut self) {
        // SAFETY: handle criado pelo CNG e usado so por esta estrutura.
        unsafe { BCryptDestroyKey(self.0) };
    }
}

struct Resumo(BCRYPT_HASH_HANDLE);

impl Drop for Resumo {
    fn drop(&mut self) {
        // SAFETY: handle criado em `sha256` e usado so por esta estrutura.
        unsafe { BCryptDestroyHash(self.0) };
    }
}

pub fn conferir_status(s: i32, o_que: &str) -> io::Result<()> {
    if s == 0 { Ok(()) } else { Err(io::Error::other(format!("{o_que}: 0x{s:08X}"))) }
}

/// Le ate o fim. O limite de tamanho e de quem chama.
pub fn sha256(mut origem: impl Read) -> io::Result<[u8; 32]> {
    let mut h = null_mut();
    // SAFETY: pseudo-handle do algoritmo; sem objeto nem segredo, o CNG aloca o que precisa.
    conferir_status(unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, null_mut(), 0, null_mut(), 0, 0) }, "criar resumo")?;
    let h = Resumo(h);
    let mut b = vec![0u8; 64 * 1024];
    loop {
        match origem.read(&mut b) {
            Ok(0) => break,
            // SAFETY: `n` bytes validos no inicio de `b`.
            Ok(n) => conferir_status(unsafe { BCryptHashData(h.0, b.as_ptr(), n as u32, 0) }, "somar resumo")?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let mut r = [0; 32];
    // SAFETY: destino com os 32 bytes do SHA-256.
    conferir_status(unsafe { BCryptFinishHash(h.0, r.as_mut_ptr(), 32, 0) }, "fechar resumo")?;
    Ok(r)
}

/// Verdadeiro so se `assinatura` (r e s) foi feita sobre `dados` pela chave privada de `publica` (X e Y).
pub fn verificar(publica: &[u8; 64], dados: &[u8], assinatura: &[u8; 64]) -> bool {
    let mut blob = Vec::with_capacity(72);
    blob.extend(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend(32u32.to_le_bytes());
    blob.extend(publica);
    let mut h = null_mut();
    // SAFETY: blob com cabecalho e 64 bytes, o formato de BCRYPT_ECCPUBLIC_BLOB. O CNG recusa ponto fora da curva.
    if unsafe { BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, null_mut(), BCRYPT_ECCPUBLIC_BLOB, &mut h, blob.as_ptr(), blob.len() as u32, 0) } != 0 {
        return false;
    }
    let chave = Chave(h);
    let Ok(resumo) = sha256(dados) else { return false };
    // SAFETY: resumo e assinatura com os tamanhos informados.
    unsafe { BCryptVerifySignature(chave.0, std::ptr::null(), resumo.as_ptr(), 32, assinatura.as_ptr(), 64, 0) == 0 }
}

#[cfg(test)]
mod testes_assinatura {
    use super::*;

    fn hex<const N: usize>(s: &str) -> [u8; N] {
        std::array::from_fn(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap())
    }

    #[test]
    fn sha256_conhecido() {
        assert_eq!(sha256(&b"abc"[..]).unwrap(), hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert_eq!(sha256(&b""[..]).unwrap(), hex("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"));
    }

    /// Vetor publico do RFC 6979, A.2.5 (P-256, SHA-256, mensagem "sample"): confere com outra implementacao, nao so com a nossa.
    #[test]
    fn ecdsa_conhecido() {
        let publica = hex("60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb67903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299");
        let boa: [u8; 64] = hex("efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8");
        assert!(verificar(&publica, b"sample", &boa));
        assert!(!verificar(&publica, b"samplf", &boa) && !verificar(&publica, b"", &boa));
        for i in [0, 31, 32, 63] {
            let mut a = boa;
            a[i] ^= 1;
            assert!(!verificar(&publica, b"sample", &a));
            let mut p = publica;
            p[i] ^= 1;
            assert!(!verificar(&p, b"sample", &boa));
        }
        assert!(!verificar(&publica, b"sample", &[0; 64]) && !verificar(&[0; 64], b"sample", &[0; 64]), "zeros nunca valem");
    }
}
