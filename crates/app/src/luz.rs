//! Desenho de LEDs acesos: um disco nitido e um halo suave, todos no mesmo mesh e na mesma textura.
use eframe::egui::{self, pos2, vec2, Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape, TextureFilter, TextureHandle, TextureOptions};
use matiz_nucleo::Cor;

const LADO: usize = 64;
/// LED apagado: visivel, mas claramente sem luz.
pub const APAGADO: Color32 = Color32::from_rgb(38, 43, 49);

#[derive(Clone)]
pub struct Luz {
    textura: TextureHandle,
}

pub fn cor32(c: Cor) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

fn intensidade(c: Cor) -> f32 {
    c.r.max(c.g).max(c.b) as f32 / 255.0
}

impl Luz {
    pub fn nova(ctx: &egui::Context) -> Self {
        // Metade esquerda: disco com borda suave. Metade direita: halo gaussiano que chega a zero na borda.
        let mut pixels = Vec::with_capacity(LADO * LADO * 2);
        let meio = LADO as f32 / 2.0;
        for y in 0..LADO {
            for x in 0..LADO * 2 {
                let r = ((x % LADO) as f32 + 0.5 - meio).hypot(y as f32 + 0.5 - meio);
                let a = if x < LADO {
                    (meio - 2.0 - r + 0.5).clamp(0.0, 1.0)
                } else {
                    let n = (r / (meio - 1.0)).min(1.0);
                    ((-4.5 * n * n).exp() * (1.0 - n)).max(0.0)
                };
                pixels.push(Color32::from_white_alpha((a * 255.0).round() as u8));
            }
        }
        let imagem = ColorImage::new([LADO * 2, LADO], pixels);
        Self { textura: ctx.load_texture("luz", imagem, TextureOptions { mipmap_mode: Some(TextureFilter::Linear), ..TextureOptions::LINEAR }) }
    }

    pub fn pincel(&self) -> Pincel {
        Pincel { mesh: Mesh::with_texture(self.textura.id()) }
    }
}

pub struct Pincel {
    mesh: Mesh,
}

impl Pincel {
    /// Halo aditivo: soma luz ao que esta embaixo, como luz de verdade.
    pub fn halo(&mut self, centro: Pos2, raio: f32, cor: Cor, forca: f32) {
        if intensidade(cor) < 0.02 || raio <= 0.0 {
            return;
        }
        let f = |v: u8| (v as f32 * forca).min(255.0) as u8;
        let tom = Color32::from_rgba_premultiplied(f(cor.r), f(cor.g), f(cor.b), 0);
        self.mesh.add_rect_with_uv(Rect::from_center_size(centro, vec2(raio, raio) * 2.0), Rect::from_min_max(pos2(0.5, 0.0), pos2(1.0, 1.0)), tom);
    }

    /// Corpo do LED. `clarear` puxa o centro para o branco, como um LED forte visto de frente.
    pub fn disco(&mut self, centro: Pos2, raio: f32, cor: Cor) {
        self.mesh.add_rect_with_uv(Rect::from_center_size(centro, vec2(raio, raio) * 2.0), Rect::from_min_max(pos2(0.0, 0.0), pos2(0.5, 1.0)), corpo(cor));
    }

    pub fn pintar(self, painter: &Painter) {
        if !self.mesh.is_empty() {
            painter.add(Shape::mesh(self.mesh));
        }
    }
}

/// Cor do corpo do LED: apagado vira grafite e cor fraca continua legivel sobre o fundo.
pub fn corpo(cor: Cor) -> Color32 {
    let i = intensidade(cor);
    let base = [APAGADO.r(), APAGADO.g(), APAGADO.b()];
    let alvo = cor.misturar(Cor::BRANCO, 0.14 * i);
    let t = (i * 3.0).min(1.0);
    let m = |b: u8, a: u8| (b as f32 + (a as f32 - b as f32) * t) as u8;
    Color32::from_rgb(m(base[0], alvo.r), m(base[1], alvo.g), m(base[2], alvo.b))
}

pub fn media(cores: &[Cor]) -> Cor {
    if cores.is_empty() {
        return Cor::PRETO;
    }
    let soma = cores.iter().fold([0u32; 3], |s, c| [s[0] + c.r as u32, s[1] + c.g as u32, s[2] + c.b as u32]);
    let n = cores.len() as u32;
    Cor::nova((soma[0] / n) as u8, (soma[1] / n) as u8, (soma[2] / n) as u8)
}