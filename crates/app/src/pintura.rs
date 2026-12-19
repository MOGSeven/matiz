//! Desenho por software, suave em qualquer escala, para o que aparece fora da janela: menu, icone e avisos da bandeja.
//! Cada forma e uma distancia ate a borda; a cobertura do pixel sai dela, sem biblioteca grafica nem OpenGL.
use crate::icones::{self, Caneta, Icone};

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub l: f32,
    pub a: f32,
}

impl Area {
    pub fn nova(x: f32, y: f32, l: f32, a: f32) -> Self {
        Self { x, y, l, a }
    }

    pub fn encolher(self, v: f32) -> Self {
        Self { x: self.x + v, y: self.y + v, l: self.l - 2.0 * v, a: self.a - 2.0 * v }
    }
}

/// Imagem BGRA sem premultiplicar, de cima para baixo: o formato que o GDI e os icones esperam.
pub struct Tela<'a> {
    pub largura: usize,
    pub altura: usize,
    pub pixels: &'a mut [[u8; 4]],
}

fn distancia_da_caixa(px: f32, py: f32, r: Area, raio: f32) -> f32 {
    let raio = raio.min(r.l / 2.0).min(r.a / 2.0);
    let qx = (px - r.x - r.l / 2.0).abs() - r.l / 2.0 + raio;
    let qy = (py - r.y - r.a / 2.0).abs() - r.a / 2.0 + raio;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - raio
}

fn distancia_do_segmento(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let n = dx * dx + dy * dy;
    let t = if n > 0.0 { (((px - a.0) * dx + (py - a.1) * dy) / n).clamp(0.0, 1.0) } else { 0.0 };
    (px - a.0 - t * dx).hypot(py - a.1 - t * dy)
}

impl Tela<'_> {
    pub fn limpar(&mut self, cor: Rgb) {
        self.pixels.fill([cor[2], cor[1], cor[0], 255]);
    }

    /// Pinta onde a distancia e negativa, so dentro de `limites`.
    fn forma(&mut self, limites: Area, cor: Rgb, distancia: impl Fn(f32, f32) -> f32) {
        let faixa = |de: f32, ate: f32, max: usize| (de.floor().max(0.0) as usize).min(max)..(ate.ceil().max(0.0) as usize).min(max);
        for y in faixa(limites.y - 1.0, limites.y + limites.a + 1.0, self.altura) {
            for x in faixa(limites.x - 1.0, limites.x + limites.l + 1.0, self.largura) {
                let c = (0.5 - distancia(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
                if c > 0.0 {
                    self.misturar(x, y, cor, c);
                }
            }
        }
    }

    fn misturar(&mut self, x: usize, y: usize, cor: Rgb, c: f32) {
        let Some(p) = self.pixels.get_mut(y * self.largura + x) else { return };
        let fundo = p[3] as f32 / 255.0;
        let alfa = c + fundo * (1.0 - c);
        for (canal, novo) in p.iter_mut().zip([cor[2], cor[1], cor[0]]) {
            *canal = ((novo as f32 * c + *canal as f32 * fundo * (1.0 - c)) / alfa).round() as u8;
        }
        p[3] = (alfa * 255.0).round() as u8;
    }

    pub fn caixa(&mut self, r: Area, raio: f32, cor: Rgb) {
        self.forma(r, cor, |x, y| distancia_da_caixa(x, y, r, raio));
    }

    pub fn contorno(&mut self, r: Area, raio: f32, espessura: f32, cor: Rgb) {
        let meio = espessura / 2.0;
        self.forma(r, cor, |x, y| (distancia_da_caixa(x, y, r, raio) + meio).abs() - meio);
    }

    pub fn disco(&mut self, cx: f32, cy: f32, raio: f32, cor: Rgb) {
        self.forma(Area::nova(cx - raio, cy - raio, 2.0 * raio, 2.0 * raio), cor, |x, y| (x - cx).hypot(y - cy) - raio);
    }

    /// Deixa transparente um circulo; serve para separar um selo do que esta embaixo.
    pub fn furar(&mut self, cx: f32, cy: f32, raio: f32) {
        for y in 0..self.altura {
            for x in 0..self.largura {
                let fora = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) - raio + 0.5).clamp(0.0, 1.0);
                let p = &mut self.pixels[y * self.largura + x];
                p[3] = (p[3] as f32 * fora) as u8;
            }
        }
    }

    /// O mesmo icone da interface, com a espessura proporcional ao tamanho.
    pub fn icone(&mut self, icone: Icone, r: Area, cor: Rgb) {
        self.icone_com_traco(icone, r, icones::ESPESSURA, cor);
    }

    /// `traco` na grade de 24.
    pub fn icone_com_traco(&mut self, icone: Icone, r: Area, traco: f32, cor: Rgb) {
        let mut risco = Risco { origem: (r.x, r.y), escala: r.l / 24.0, ..Default::default() };
        icones::tracar(&mut risco, icone);
        let meio = (traco * risco.escala).max(1.1) / 2.0;
        // Uma distancia so para o icone inteiro: traco sobre traco nao escurece a emenda.
        self.forma(Area::nova(r.x, r.y, r.l, r.l).encolher(-meio), cor, |x, y| risco.distancia(x, y, meio));
    }

    /// Pilha deitada com o polo a direita. `nivel` ausente desenha so o contorno.
    pub fn pilha(&mut self, r: Area, nivel: Option<u8>, carga: Rgb, contorno: Rgb) {
        let s = r.a / 13.0;
        let corpo = Area { l: r.l - 2.6 * s, ..r };
        self.contorno(corpo, 3.6 * s, 1.3 * s, contorno);
        self.caixa(Area::nova(corpo.x + corpo.l + 0.9 * s, r.y + r.a * 0.31, 1.7 * s, r.a * 0.38), 0.8 * s, contorno);
        if let Some(n) = nivel {
            let dentro = corpo.encolher(2.5 * s);
            // Um fio de carga continua visivel em 1%.
            let l = (dentro.l * n.min(100) as f32 / 100.0).max(1.6 * s);
            self.caixa(Area { l, ..dentro }, 1.6 * s, carga);
        }
    }

    /// Raio centrado na pilha, com um vao da cor do fundo em volta para ler sobre qualquer carga.
    pub fn raio_de_carga(&mut self, pilha: Area, cor: Rgb, fundo: Rgb) {
        let lado = pilha.a * 1.15;
        let r = Area::nova(pilha.x + (pilha.l - 2.6 * pilha.a / 13.0 - lado) / 2.0, pilha.y + (pilha.a - lado) / 2.0, lado, lado);
        self.icone_com_traco(Icone::Raio, r, 8.0, fundo);
        self.icone_com_traco(Icone::Raio, r, 3.0, cor);
    }
}

#[derive(Default)]
struct Risco {
    origem: (f32, f32),
    escala: f32,
    segmentos: Vec<((f32, f32), (f32, f32))>,
    caixas: Vec<(Area, f32)>,
    circulos: Vec<(f32, f32, f32)>,
    cheios: Vec<(f32, f32, f32)>,
}

impl Risco {
    fn ponto(&self, p: (f32, f32)) -> (f32, f32) {
        (self.origem.0 + p.0 * self.escala, self.origem.1 + p.1 * self.escala)
    }

    fn distancia(&self, x: f32, y: f32, meio: f32) -> f32 {
        let s = self.segmentos.iter().map(|(a, b)| distancia_do_segmento(x, y, *a, *b));
        let c = self.caixas.iter().map(|(r, raio)| distancia_da_caixa(x, y, *r, *raio).abs());
        let o = self.circulos.iter().map(|(cx, cy, r)| ((x - cx).hypot(y - cy) - r).abs());
        let linhas = s.chain(c).chain(o).fold(f32::INFINITY, f32::min) - meio;
        self.cheios.iter().map(|(cx, cy, r)| (x - cx).hypot(y - cy) - r).fold(linhas, f32::min)
    }
}

impl Caneta for Risco {
    fn linha(&mut self, pontos: &[(f32, f32)]) {
        for p in pontos.windows(2) {
            let s = (self.ponto(p[0]), self.ponto(p[1]));
            self.segmentos.push(s);
        }
    }

    fn fechada(&mut self, pontos: &[(f32, f32)]) {
        self.linha(pontos);
        if let (Some(a), Some(b)) = (pontos.last(), pontos.first()) {
            self.linha(&[*a, *b]);
        }
    }

    fn caixa(&mut self, x: f32, y: f32, l: f32, a: f32, raio: f32) {
        let (px, py) = self.ponto((x, y));
        self.caixas.push((Area::nova(px, py, l * self.escala, a * self.escala), raio * self.escala));
    }

    fn circulo(&mut self, x: f32, y: f32, r: f32) {
        let (px, py) = self.ponto((x, y));
        self.circulos.push((px, py, r * self.escala));
    }

    fn cheio(&mut self, x: f32, y: f32, r: f32) {
        let (px, py) = self.ponto((x, y));
        self.cheios.push((px, py, r * self.escala));
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn nova(l: usize, a: usize) -> Vec<[u8; 4]> {
        vec![[0; 4]; l * a]
    }

    #[test]
    fn caixa_cobre_o_miolo_e_nao_vaza() {
        let mut px = nova(20, 10);
        let mut t = Tela { largura: 20, altura: 10, pixels: &mut px };
        t.caixa(Area::nova(5.0, 2.0, 10.0, 6.0), 2.0, [255, 0, 0]);
        assert_eq!(px[5 * 20 + 10], [0, 0, 255, 255]);
        assert_eq!(px[5 * 20 + 2][3], 0);
        assert_eq!(px[0][3], 0);
    }

    #[test]
    fn desenhar_fora_da_imagem_nao_quebra() {
        let mut px = nova(8, 8);
        let mut t = Tela { largura: 8, altura: 8, pixels: &mut px };
        t.disco(-20.0, -20.0, 5.0, [1, 2, 3]);
        t.caixa(Area::nova(6.0, 6.0, 50.0, 50.0), 3.0, [1, 2, 3]);
        t.pilha(Area::nova(0.0, 0.0, 8.0, 4.0), Some(255), [0, 255, 0], [9, 9, 9]);
    }

    #[test]
    fn pilha_enche_conforme_o_nivel() {
        let acesos = |nivel| {
            let mut px = nova(60, 26);
            Tela { largura: 60, altura: 26, pixels: &mut px }.pilha(Area::nova(0.0, 0.0, 60.0, 26.0), nivel, [0, 255, 0], [90, 90, 90]);
            px.iter().filter(|p| p[1] > 200 && p[2] < 40).count()
        };
        let (nada, pouco, meio, tudo) = (acesos(None), acesos(Some(1)), acesos(Some(50)), acesos(Some(100)));
        assert!(nada == 0 && pouco > 0 && meio > 3 * pouco && tudo * 10 > meio * 17, "{nada} {pouco} {meio} {tudo}");
    }

    #[test]
    fn todo_icone_cabe_no_quadro() {
        use matiz_nucleo::TipoDispositivo::*;
        for tipo in [PlacaMae, Memoria, PlacaVideo, Teclado, Mouse, Headset, Fita, Outro] {
            let mut px = nova(48, 48);
            Tela { largura: 48, altura: 48, pixels: &mut px }.icone(icones::do_tipo(tipo), Area::nova(0.0, 0.0, 48.0, 48.0), [255; 3]);
            assert!(px.iter().filter(|p| p[3] > 128).count() > 60, "{tipo:?}");
            assert!((0..48).all(|i| px[i][3] < 200 && px[47 * 48 + i][3] < 200), "{tipo:?} encosta na borda");
        }
    }
}
