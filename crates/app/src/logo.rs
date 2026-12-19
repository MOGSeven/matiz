//! O simbolo do Matiz: um anel com o espectro, cortado no tom atual, onde fica o ponto.
//! Funcao pura, sem dependencia da interface, para ser repetida em icones e no instalador.

/// Raio do centro do traco, meia espessura e raio do ponto, em fracoes do lado da imagem.
const RAIO: f32 = 0.350;
const MEIA_ESPESSURA: f32 = 0.088;
const PONTO: f32 = 0.120;
/// Metade do corte, em voltas.
const MEIO_CORTE: f32 = 0.118;
/// Tom marcado quando nao ha cor do usuario.
pub const MATIZ_PADRAO: f32 = 0.125;

fn espectro(h: f32) -> [f32; 3] {
    let c = matiz_nucleo::Cor::de_hsv(h, 0.86, 1.0);
    [c.r as f32, c.g as f32, c.b as f32]
}

/// RGBA sem premultiplicar, `lado` x `lado`. Matiz em voltas: 0 (vermelho) no topo, sentido horario.
pub fn rasterizar(lado: usize, matiz: f32) -> Vec<u8> {
    let matiz = if matiz.is_finite() { matiz.rem_euclid(1.0) } else { MATIZ_PADRAO };
    let l = lado as f32;
    let no_anel = |volta: f32| {
        let a = volta * std::f32::consts::TAU;
        (0.5 + RAIO * a.sin(), 0.5 - RAIO * a.cos())
    };
    let pontas = [no_anel(matiz - MEIO_CORTE), no_anel(matiz + MEIO_CORTE)];
    let centro = no_anel(matiz);
    let mut saida = Vec::with_capacity(lado * lado * 4);
    for j in 0..lado {
        for i in 0..lado {
            let (x, y) = ((i as f32 + 0.5) / l, (j as f32 + 0.5) / l);
            let (dx, dy) = (x - 0.5, y - 0.5);
            let volta = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0);
            let desvio = (volta - matiz + 0.5).rem_euclid(1.0) - 0.5;
            let distancia = |p: (f32, f32)| (x - p.0).hypot(y - p.1);
            let anel = if desvio.abs() >= MEIO_CORTE { (dx.hypot(dy) - RAIO).abs() } else { distancia(pontas[0]).min(distancia(pontas[1])) } - MEIA_ESPESSURA;
            let ponto = distancia(centro) - PONTO;
            let cobertura = (0.5 - anel.min(ponto) * l).clamp(0.0, 1.0);
            let cor = espectro(if ponto < anel { matiz } else { volta });
            saida.extend([cor[0] as u8, cor[1] as u8, cor[2] as u8, (cobertura * 255.0) as u8]);
        }
    }
    saida
}

/// O mesmo desenho de `rasterizar`, para girar muitas vezes: o que nao depende do tom fica calculado.
pub struct Animado {
    lado: usize,
    /// So os pixels que o anel ou o ponto podem tocar: indice, volta, distancia ao traco e cor do espectro.
    pontos: Vec<(u32, f32, f32, [u8; 3])>,
}

impl Animado {
    pub fn novo(lado: usize) -> Self {
        let l = lado as f32;
        let mut pontos = Vec::new();
        for k in 0..lado * lado {
            let (dx, dy) = (((k % lado) as f32 + 0.5) / l - 0.5, ((k / lado) as f32 + 0.5) / l - 0.5);
            let traco = (dx.hypot(dy) - RAIO).abs();
            if traco < PONTO + 1.0 / l {
                let volta = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0);
                pontos.push((k as u32, volta, traco, espectro(volta).map(|c| c as u8)));
            }
        }
        Self { lado, pontos }
    }

    pub fn lado(&self) -> usize {
        self.lado
    }

    /// Chama `pintar(indice, cor, cobertura)` para cada pixel que aparece com o ponto em `matiz`.
    pub fn girar(&self, matiz: f32, mut pintar: impl FnMut(usize, [u8; 3], f32)) {
        let l = self.lado as f32;
        let no_anel = |volta: f32| {
            let a = volta * std::f32::consts::TAU;
            (0.5 + RAIO * a.sin(), 0.5 - RAIO * a.cos())
        };
        let pontas = [no_anel(matiz - MEIO_CORTE), no_anel(matiz + MEIO_CORTE)];
        let (centro, cor_do_ponto) = (no_anel(matiz), espectro(matiz).map(|c| c as u8));
        for &(k, volta, traco, cor) in &self.pontos {
            let desvio = ((volta - matiz + 0.5).rem_euclid(1.0) - 0.5).abs();
            // Longe do corte so existe o anel, que ja esta medido.
            let (anel, ponto) = if desvio >= 2.0 * MEIO_CORTE {
                (traco - MEIA_ESPESSURA, 1.0)
            } else {
                let (x, y) = (((k as usize % self.lado) as f32 + 0.5) / l, ((k as usize / self.lado) as f32 + 0.5) / l);
                let distancia = |p: (f32, f32)| (x - p.0).hypot(y - p.1);
                let anel = if desvio >= MEIO_CORTE { traco } else { distancia(pontas[0]).min(distancia(pontas[1])) } - MEIA_ESPESSURA;
                (anel, distancia(centro) - PONTO)
            };
            let cobertura = (0.5 - anel.min(ponto) * l).clamp(0.0, 1.0);
            if cobertura > 0.0 {
                pintar(k as usize, if ponto < anel { cor_do_ponto } else { cor }, cobertura);
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn centro_vazio_e_ponto_no_tom() {
        let n = 64;
        let im = rasterizar(n, 0.0);
        let px = |x: usize, y: usize| &im[(y * n + x) * 4..][..4];
        assert_eq!(im.len(), n * n * 4);
        assert_eq!(px(32, 32)[3], 0, "o miolo e transparente");
        assert_eq!(px(0, 0)[3], 0, "o canto e transparente");
        let topo = px(32, (n as f32 * (0.5 - RAIO)) as usize);
        assert!(topo[3] == 255 && topo[0] > 200 && topo[1] < 80, "ponto vermelho no topo: {topo:?}");
    }

    #[test]
    fn animado_e_o_mesmo_desenho() {
        for lado in [40, 108] {
            let a = Animado::novo(lado);
            for matiz in [0.0, 0.125, 0.5, 0.93] {
                let mut im = vec![0u8; lado * lado * 4];
                a.girar(matiz, |k, c, f| im[k * 4..][..4].copy_from_slice(&[c[0], c[1], c[2], (f * 255.0) as u8]));
                for (p, q) in im.as_chunks::<4>().0.iter().zip(rasterizar(lado, matiz).as_chunks::<4>().0) {
                    assert_eq!(p[3], q[3]);
                    assert!(p[3] == 0 || p[..3] == q[..3], "{p:?} {q:?}");
                }
            }
        }
    }

    #[test]
    fn matiz_invalido_nao_quebra() {
        assert_eq!(rasterizar(16, f32::NAN).len(), 16 * 16 * 4);
    }
}