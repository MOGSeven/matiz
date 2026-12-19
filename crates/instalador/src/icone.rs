//! Simbolo do Matiz: anel com o espectro, cortado no tom atual, onde fica o ponto. Mesma geometria de `app::logo`.
//! Tambem incluido pela `ferramenta`, que gera o matiz.ico.

// Em fracoes do lado da imagem: raio do centro do traco, meia espessura, raio do ponto.
pub const RAIO: f32 = 0.350;
pub const MEIA_ESPESSURA: f32 = 0.088;
pub const PONTO: f32 = 0.120;
/// Metade do corte, em voltas.
pub const MEIO_CORTE: f32 = 0.118;
/// Posicao do ponto, em voltas a partir do topo, no sentido horario.
pub const MARCADOR: f32 = 0.125;

/// Cor do espectro em sRGB (0..=1). `volta` 0 = vermelho no topo.
pub fn espectro(volta: f32) -> [f32; 3] {
    let h = volta.rem_euclid(1.0) * 6.0;
    [0.0, 4.0, 2.0].map(|desvio: f32| 1.0 - 0.86 * (1.0 - (((h + desvio).rem_euclid(6.0) - 3.0).abs() - 1.0).clamp(0.0, 1.0)))
}

/// RGBA sem alfa pre-multiplicado, `lado` x `lado`. Pequeno: so o simbolo, ocupando tudo. Grande: sobre grafite.
pub fn desenhar(lado: u32) -> Vec<u8> {
    let (escala, fundo) = if lado <= 32 { (1.04, false) } else { (0.80, true) };
    let amostras = if lado <= 64 { 16 } else { 6 };
    let mut saida = Vec::with_capacity((lado * lado * 4) as usize);
    for y in 0..lado {
        for x in 0..lado {
            let (mut soma, mut cobertura) = ([0f32; 3], 0f32);
            for sy in 0..amostras {
                for sx in 0..amostras {
                    let pos = |p: u32, s: u32| (p as f32 + (s as f32 + 0.5) / amostras as f32) / lado as f32 - 0.5;
                    let (px, py) = (pos(x, sx), pos(y, sy));
                    if let Some(cor) = simbolo(px / escala, py / escala).or_else(|| if fundo { grafite(px, py) } else { None }) {
                        cobertura += 1.0;
                        for (s, c) in soma.iter_mut().zip(cor) {
                            *s += linear(c);
                        }
                    }
                }
            }
            for s in soma {
                saida.push(if cobertura > 0.0 { (codificado(s / cobertura) * 255.0).round() as u8 } else { 0 });
            }
            saida.push((cobertura / (amostras * amostras) as f32 * 255.0).round() as u8);
        }
    }
    saida
}

fn simbolo(x: f32, y: f32) -> Option<[f32; 3]> {
    let no_anel = |volta: f32| {
        let a = volta * std::f32::consts::TAU;
        (x - RAIO * a.sin()).hypot(y + RAIO * a.cos())
    };
    if no_anel(MARCADOR) <= PONTO {
        return Some(espectro(MARCADOR));
    }
    let volta = (x.atan2(-y) / std::f32::consts::TAU).rem_euclid(1.0);
    let desvio = (volta - MARCADOR + 0.5).rem_euclid(1.0) - 0.5;
    let distancia = if desvio.abs() >= MEIO_CORTE {
        (x.hypot(y) - RAIO).abs()
    } else {
        // Pontas arredondadas.
        no_anel(MARCADOR - MEIO_CORTE).min(no_anel(MARCADOR + MEIO_CORTE))
    };
    (distancia <= MEIA_ESPESSURA).then(|| espectro(volta))
}

/// Quadrado de cantos redondos com leve luz vinda de cima.
fn grafite(x: f32, y: f32) -> Option<[f32; 3]> {
    const MEIO: f32 = 0.485;
    const CANTO: f32 = 0.21;
    let (dx, dy) = ((x.abs() - (MEIO - CANTO)).max(0.0), (y.abs() - (MEIO - CANTO)).max(0.0));
    let luz = (0.5 - y) * 0.035;
    (dx.hypot(dy) <= CANTO).then_some([0.062 + luz, 0.070 + luz, 0.083 + luz])
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn codificado(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn espectro_comeca_no_vermelho_e_segue_a_ordem() {
        let maior = |v: f32| {
            let c = espectro(v);
            (0..3).max_by(|a, b| c[*a].total_cmp(&c[*b])).unwrap()
        };
        assert_eq!([maior(0.0), maior(1.0 / 3.0), maior(2.0 / 3.0)], [0, 1, 2]);
        assert_eq!(espectro(0.0), espectro(1.0));
    }

    #[test]
    fn centro_vazado_no_pequeno_e_preenchido_no_grande() {
        let alfa = |lado: u32, x: u32, y: u32| desenhar(lado)[((y * lado + x) * 4 + 3) as usize];
        assert_eq!(alfa(16, 8, 8), 0);
        assert_eq!(alfa(64, 32, 32), 255);
        assert_eq!(alfa(64, 0, 0), 0);
    }
}
