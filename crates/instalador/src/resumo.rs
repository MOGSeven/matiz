//! SHA-256 (FIPS 180-4). Escrito aqui porque o instalador nao usa dependencias de criptografia;
//! serve so para integridade da carga, sem segredo envolvido.
//! Este arquivo tambem e incluido pela `ferramenta`.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub type Resumo = [u8; 32];

pub struct Sha256 {
    estado: [u32; 8],
    bloco: [u8; 64],
    usados: usize,
    total: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self {
            estado: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19],
            bloco: [0; 64],
            usados: 0,
            total: 0,
        }
    }
}

impl Sha256 {
    pub fn alimentar(&mut self, mut dados: &[u8]) {
        self.total = self.total.wrapping_add(dados.len() as u64);
        if self.usados > 0 {
            let n = dados.len().min(64 - self.usados);
            self.bloco[self.usados..self.usados + n].copy_from_slice(&dados[..n]);
            self.usados += n;
            dados = &dados[n..];
            if self.usados < 64 {
                return;
            }
            let bloco = self.bloco;
            self.comprimir(&bloco);
            self.usados = 0;
        }
        let (blocos, resto) = dados.as_chunks::<64>();
        blocos.iter().for_each(|b| self.comprimir(b));
        self.bloco[..resto.len()].copy_from_slice(resto);
        self.usados = resto.len();
    }

    pub fn concluir(mut self) -> Resumo {
        let bits = self.total.wrapping_mul(8);
        self.alimentar(&[0x80]);
        while self.usados != 56 {
            self.alimentar(&[0]);
        }
        self.alimentar(&bits.to_be_bytes());
        let mut saida = [0u8; 32];
        for (destino, palavra) in saida.as_chunks_mut::<4>().0.iter_mut().zip(self.estado) {
            destino.copy_from_slice(&palavra.to_be_bytes());
        }
        saida
    }

    fn comprimir(&mut self, bloco: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (palavra, b) in w.iter_mut().zip(bloco.as_chunks::<4>().0) {
            *palavra = u32::from_be_bytes(*b);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.estado;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let t1 = h.wrapping_add(s1).wrapping_add((e & f) ^ (!e & g)).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let t2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in self.estado.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }
}

pub fn sha256(dados: &[u8]) -> Resumo {
    let mut s = Sha256::default();
    s.alimentar(dados);
    s.concluir()
}

#[cfg_attr(not(test), allow(dead_code))] // Usada pela `ferramenta`.
pub fn hexadecimal(resumo: &Resumo) -> String {
    resumo.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn vetores_conhecidos() {
        let casos: [(&[u8], &str); 4] = [
            (b"", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            (b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            (b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq", "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"),
            (
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
                "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
            ),
        ];
        for (entrada, esperado) in casos {
            assert_eq!(hexadecimal(&sha256(entrada)), esperado);
        }
        assert_eq!(hexadecimal(&sha256(&vec![b'a'; 1_000_000])), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn partes_de_qualquer_tamanho_dao_o_mesmo_resumo() {
        let dados: Vec<u8> = (0..1000u32).map(|i| (i * 7 % 251) as u8).collect();
        for passo in [1, 3, 55, 56, 63, 64, 65, 127, 999] {
            let mut s = Sha256::default();
            dados.chunks(passo).for_each(|p| s.alimentar(p));
            assert_eq!(s.concluir(), sha256(&dados), "passo {passo}");
        }
    }
}
