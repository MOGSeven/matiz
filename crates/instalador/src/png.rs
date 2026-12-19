//! PNG RGBA de 8 bits sem compressao (zlib "stored"). Tambem incluido pela `ferramenta`.

pub fn codificar(largura: u32, altura: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), largura as usize * altura as usize * 4);
    let mut linhas = Vec::with_capacity(rgba.len() + altura as usize);
    for linha in rgba.chunks_exact(largura as usize * 4) {
        linhas.push(0);
        linhas.extend(linha);
    }
    let mut zlib = vec![0x78, 0x01];
    let total = linhas.chunks(0xFFFF).count();
    for (i, bloco) in linhas.chunks(0xFFFF).enumerate() {
        let n = bloco.len() as u16;
        zlib.push(u8::from(i + 1 == total));
        zlib.extend(n.to_le_bytes());
        zlib.extend((!n).to_le_bytes());
        zlib.extend(bloco);
    }
    zlib.extend(adler32(&linhas).to_be_bytes());

    let mut cabecalho = Vec::new();
    cabecalho.extend(largura.to_be_bytes());
    cabecalho.extend(altura.to_be_bytes());
    cabecalho.extend([8, 6, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    for (tipo, dados) in [(b"IHDR", &cabecalho), (b"IDAT", &zlib), (b"IEND", &vec![])] {
        png.extend((dados.len() as u32).to_be_bytes());
        let inicio = png.len();
        png.extend(tipo);
        png.extend(dados);
        png.extend(crc32(&png[inicio..]).to_be_bytes());
    }
    png
}

fn crc32(dados: &[u8]) -> u32 {
    !dados.iter().fold(!0u32, |mut c, b| {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
        c
    })
}

fn adler32(dados: &[u8]) -> u32 {
    let (a, b) = dados.iter().fold((1u32, 0u32), |(a, b), d| {
        let a = (a + u32::from(*d)) % 65521;
        (a, (b + a) % 65521)
    });
    (b << 16) | a
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn somas_conhecidas() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn estrutura() {
        let png = codificar(2, 1, &[1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
        // CRC do IEND vazio e uma constante conhecida do formato.
        assert_eq!(&png[png.len() - 4..], &0xAE42_6082u32.to_be_bytes());
    }
}
