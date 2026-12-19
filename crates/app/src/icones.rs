//! Icones de traco, desenhados em uma grade de 24 x 24 com a mesma espessura.
use eframe::egui::{vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use matiz_nucleo::TipoDispositivo;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icone {
    Inicio,
    Dispositivos,
    Mapa,
    Sistema,
    Energia,
    Mais,
    Menos,
    Fechar,
    Lixeira,
    Confere,
    Alerta,
    Info,
    Localizar,
    Atualizar,
    Baixo,
    Esquerda,
    Direita,
    Cima,
    Expandir,
    Contrair,
    Organizar,
    PlacaMae,
    Memoria,
    PlacaVideo,
    Teclado,
    Mouse,
    Headset,
    Fita,
    Outro,
    /// Carregando.
    Raio,
    /// Ponta de seta de submenu.
    Adiante,
    Presets,
    Estudio,
    Olho,
    OlhoFechado,
    Opcoes,
    Pegador,
    Dado,
    Desfazer,
    Refazer,
    Compartilhar,
    Importar,
    Busca,
    Duplicar,
    Lapis,
    Jogo,
    Inseto,
}

pub fn do_tipo(t: TipoDispositivo) -> Icone {
    match t {
        TipoDispositivo::PlacaMae => Icone::PlacaMae,
        TipoDispositivo::Memoria => Icone::Memoria,
        TipoDispositivo::PlacaVideo => Icone::PlacaVideo,
        TipoDispositivo::Teclado => Icone::Teclado,
        TipoDispositivo::Mouse => Icone::Mouse,
        TipoDispositivo::Headset => Icone::Headset,
        TipoDispositivo::Fita => Icone::Fita,
        TipoDispositivo::Outro => Icone::Outro,
    }
}

/// Onde o icone e riscado, em coordenadas da grade. A janela usa o egui; a bandeja, a pintura por software.
pub trait Caneta {
    fn linha(&mut self, pontos: &[(f32, f32)]);
    fn fechada(&mut self, pontos: &[(f32, f32)]);
    fn caixa(&mut self, x: f32, y: f32, l: f32, a: f32, raio: f32);
    fn circulo(&mut self, x: f32, y: f32, r: f32);
    fn cheio(&mut self, x: f32, y: f32, r: f32);

    /// Arco em voltas; 0 no topo, sentido horario.
    fn arco(&mut self, x: f32, y: f32, r: f32, de: f32, ate: f32) {
        let v: Vec<(f32, f32)> = (0..=20)
            .map(|i| {
                let a = (de + (ate - de) * i as f32 / 20.0) * std::f32::consts::TAU;
                (x + r * a.sin(), y - r * a.cos())
            })
            .collect();
        self.linha(&v);
    }
}

struct Traco<'a> {
    p: &'a Painter,
    origem: Pos2,
    escala: f32,
    s: Stroke,
}

impl Traco<'_> {
    fn ponto(&self, x: f32, y: f32) -> Pos2 {
        self.origem + vec2(x, y) * self.escala
    }
}

impl Caneta for Traco<'_> {
    fn linha(&mut self, pontos: &[(f32, f32)]) {
        let v: Vec<Pos2> = pontos.iter().map(|&(x, y)| self.ponto(x, y)).collect();
        // Pontas arredondadas, como no resto do desenho.
        for p in [v.first(), v.last()].into_iter().flatten() {
            self.p.circle_filled(*p, self.s.width * 0.48, self.s.color);
        }
        self.p.add(Shape::line(v, self.s));
    }

    fn fechada(&mut self, pontos: &[(f32, f32)]) {
        self.p.add(Shape::closed_line(pontos.iter().map(|&(x, y)| self.ponto(x, y)).collect(), self.s));
    }

    fn caixa(&mut self, x: f32, y: f32, l: f32, a: f32, raio: f32) {
        let r = Rect::from_min_size(self.ponto(x, y), vec2(l, a) * self.escala);
        self.p.rect_stroke(r, CornerRadius::same((raio * self.escala).round() as u8), self.s, StrokeKind::Middle);
    }

    fn circulo(&mut self, x: f32, y: f32, r: f32) {
        self.p.circle_stroke(self.ponto(x, y), r * self.escala, self.s);
    }

    fn cheio(&mut self, x: f32, y: f32, r: f32) {
        self.p.circle_filled(self.ponto(x, y), r * self.escala, self.s.color);
    }
}

/// Espessura do traco na grade de 24.
pub const ESPESSURA: f32 = 1.6;

pub fn desenhar(p: &Painter, icone: Icone, centro: Pos2, lado: f32, cor: Color32) {
    let escala = lado / 24.0;
    tracar(&mut Traco { p, origem: centro - vec2(lado, lado) / 2.0, escala, s: Stroke::new((ESPESSURA * escala).max(1.2), cor) }, icone);
}

/// Raio sobre a pilha, com um vao da cor do fundo em volta para ler sobre qualquer carga.
pub fn raio_de_carga(p: &Painter, centro: Pos2, lado: f32, cor: Color32, fundo: Color32) {
    for (traco, cor) in [(8.0, fundo), (3.0, cor)] {
        let escala = lado / 24.0;
        tracar(&mut Traco { p, origem: centro - vec2(lado, lado) / 2.0, escala, s: Stroke::new(traco * escala, cor) }, Icone::Raio);
    }
}

pub fn tracar(t: &mut impl Caneta, icone: Icone) {
    use Icone::*;
    match icone {
        Inicio => {
            t.linha(&[(3.5, 11.0), (12.0, 4.0), (20.5, 11.0)]);
            t.linha(&[(5.8, 9.5), (5.8, 19.5), (18.2, 19.5), (18.2, 9.5)]);
            t.linha(&[(12.0, 19.5), (12.0, 14.5)]);
        }
        Dispositivos => {
            t.caixa(3.5, 4.5, 9.0, 15.0, 1.5);
            t.circulo(8.0, 14.0, 2.4);
            t.linha(&[(6.5, 8.0), (9.5, 8.0)]);
            t.caixa(16.0, 9.5, 5.0, 10.0, 2.5);
            t.linha(&[(18.5, 12.0), (18.5, 13.5)]);
        }
        Mapa => {
            t.caixa(3.5, 3.5, 10.0, 8.0, 1.5);
            t.caixa(16.5, 3.5, 4.0, 8.0, 1.5);
            t.caixa(3.5, 14.5, 4.5, 6.0, 1.5);
            t.caixa(11.0, 14.5, 9.5, 6.0, 1.5);
        }
        Sistema => {
            for (y, x) in [(6.5, 15.0), (12.0, 8.0), (17.5, 13.0)] {
                t.linha(&[(3.5, y), (x - 2.4, y)]);
                t.circulo(x, y, 2.2);
                t.linha(&[(x + 2.4, y), (20.5, y)]);
            }
        }
        Energia => {
            t.arco(12.0, 12.5, 7.5, 0.11, 0.89);
            t.linha(&[(12.0, 3.5), (12.0, 11.0)]);
        }
        Mais => {
            t.linha(&[(12.0, 5.5), (12.0, 18.5)]);
            t.linha(&[(5.5, 12.0), (18.5, 12.0)]);
        }
        Menos => t.linha(&[(5.5, 12.0), (18.5, 12.0)]),
        Fechar => {
            t.linha(&[(6.5, 6.5), (17.5, 17.5)]);
            t.linha(&[(17.5, 6.5), (6.5, 17.5)]);
        }
        Lixeira => {
            t.linha(&[(4.5, 6.5), (19.5, 6.5)]);
            t.linha(&[(9.0, 6.0), (9.5, 3.8), (14.5, 3.8), (15.0, 6.0)]);
            t.linha(&[(6.2, 7.0), (7.2, 20.0), (16.8, 20.0), (17.8, 7.0)]);
            t.linha(&[(10.2, 10.5), (10.5, 16.5)]);
            t.linha(&[(13.8, 10.5), (13.5, 16.5)]);
        }
        Confere => t.linha(&[(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)]),
        Alerta => {
            t.fechada(&[(12.0, 4.0), (21.0, 19.5), (3.0, 19.5)]);
            t.linha(&[(12.0, 10.0), (12.0, 14.0)]);
            t.cheio(12.0, 16.8, 1.0);
        }
        Info => {
            t.circulo(12.0, 12.0, 8.5);
            t.linha(&[(12.0, 11.5), (12.0, 16.0)]);
            t.cheio(12.0, 8.3, 1.0);
        }
        Localizar => {
            t.circulo(12.0, 12.0, 6.0);
            t.cheio(12.0, 12.0, 1.8);
            for (a, b) in [((12.0, 2.5), (12.0, 6.0)), ((12.0, 18.0), (12.0, 21.5)), ((2.5, 12.0), (6.0, 12.0)), ((18.0, 12.0), (21.5, 12.0))] {
                t.linha(&[a, b]);
            }
        }
        Atualizar => {
            t.arco(12.0, 12.0, 7.5, 0.08, 0.80);
            t.linha(&[(4.6, 5.6), (4.9, 9.9), (9.0, 8.9)]);
        }
        Baixo => t.linha(&[(6.5, 9.5), (12.0, 15.0), (17.5, 9.5)]),
        Esquerda => {
            t.linha(&[(19.0, 12.0), (5.0, 12.0)]);
            t.linha(&[(10.5, 6.5), (5.0, 12.0), (10.5, 17.5)]);
        }
        Direita => {
            t.linha(&[(5.0, 12.0), (19.0, 12.0)]);
            t.linha(&[(13.5, 6.5), (19.0, 12.0), (13.5, 17.5)]);
        }
        Cima => {
            t.linha(&[(12.0, 19.0), (12.0, 5.0)]);
            t.linha(&[(6.5, 10.5), (12.0, 5.0), (17.5, 10.5)]);
        }
        Expandir | Contrair => {
            let (ponta, base) = if icone == Expandir { (3.5, 7.0) } else { (9.0, 5.5) };
            t.cheio(12.0, 12.0, 1.6);
            for sinal in [-1.0f32, 1.0] {
                let x = |v: f32| 12.0 + sinal * (12.0 - v);
                t.linha(&[(x(3.5), 12.0), (x(9.0), 12.0)]);
                t.linha(&[(x(base), 8.5), (x(ponta), 12.0), (x(base), 15.5)]);
            }
        }
        Organizar => {
            t.linha(&[(4.0, 3.5), (4.0, 20.5)]);
            t.caixa(7.0, 5.0, 13.5, 5.5, 1.5);
            t.caixa(7.0, 13.5, 8.0, 5.5, 1.5);
        }
        PlacaMae => {
            t.caixa(4.0, 3.0, 16.0, 18.0, 2.0);
            t.caixa(7.5, 6.5, 5.5, 5.5, 0.8);
            t.linha(&[(16.5, 6.5), (16.5, 12.0)]);
            t.linha(&[(7.5, 15.5), (16.5, 15.5)]);
            t.linha(&[(7.5, 18.0), (13.0, 18.0)]);
        }
        Memoria => {
            t.linha(&[(2.5, 15.5), (2.5, 8.0), (21.5, 8.0), (21.5, 15.5)]);
            t.linha(&[(2.5, 15.5), (10.5, 15.5)]);
            t.linha(&[(13.0, 15.5), (21.5, 15.5)]);
            for x in [6.5, 10.3, 14.1, 17.9] {
                t.linha(&[(x, 10.8), (x, 12.6)]);
            }
        }
        PlacaVideo => {
            t.linha(&[(2.5, 4.5), (2.5, 19.5)]);
            t.caixa(4.8, 7.0, 16.7, 9.5, 1.5);
            t.circulo(9.5, 11.75, 2.4);
            t.circulo(16.5, 11.75, 2.4);
        }
        Teclado => {
            t.caixa(2.5, 6.5, 19.0, 11.0, 2.0);
            for x in [6.2, 10.0, 14.0, 17.8] {
                t.cheio(x, 10.2, 0.95);
            }
            t.linha(&[(8.0, 14.0), (16.0, 14.0)]);
        }
        Mouse => {
            t.caixa(6.5, 3.0, 11.0, 18.0, 5.5);
            t.linha(&[(12.0, 6.8), (12.0, 10.0)]);
        }
        Headset => {
            t.arco(12.0, 12.5, 8.0, -0.25, 0.25);
            t.caixa(2.8, 12.5, 4.0, 7.0, 1.6);
            t.caixa(17.2, 12.5, 4.0, 7.0, 1.6);
        }
        Fita => {
            t.caixa(2.5, 8.5, 19.0, 7.0, 1.5);
            for x in [6.5, 12.0, 17.5] {
                t.cheio(x, 12.0, 1.3);
            }
        }
        Presets => {
            for (x, y) in [(3.5, 4.0), (13.5, 4.0), (3.5, 13.5), (13.5, 13.5)] {
                t.caixa(x, y, 7.0, 6.5, 1.5);
            }
        }
        Estudio => {
            t.fechada(&[(12.0, 3.5), (21.0, 8.3), (12.0, 13.1), (3.0, 8.3)]);
            t.linha(&[(3.0, 12.4), (12.0, 17.2), (21.0, 12.4)]);
            t.linha(&[(3.0, 16.3), (12.0, 21.1), (21.0, 16.3)]);
        }
        Olho | OlhoFechado => {
            t.linha(&[(2.5, 12.0), (5.2, 8.8), (8.4, 6.8), (12.0, 6.1), (15.6, 6.8), (18.8, 8.8), (21.5, 12.0)]);
            t.linha(&[(2.5, 12.0), (5.2, 15.2), (8.4, 17.2), (12.0, 17.9), (15.6, 17.2), (18.8, 15.2), (21.5, 12.0)]);
            if icone == Olho {
                t.circulo(12.0, 12.0, 2.8);
            } else {
                t.linha(&[(4.5, 20.0), (19.5, 4.0)]);
            }
        }
        Opcoes => {
            for x in [5.5, 12.0, 18.5] {
                t.cheio(x, 12.0, 1.6);
            }
        }
        Pegador => {
            for x in [9.0, 15.0] {
                for y in [6.5, 12.0, 17.5] {
                    t.cheio(x, y, 1.35);
                }
            }
        }
        Dado => {
            t.caixa(4.0, 4.0, 16.0, 16.0, 3.5);
            for (x, y) in [(8.5, 8.5), (15.5, 8.5), (12.0, 12.0), (8.5, 15.5), (15.5, 15.5)] {
                t.cheio(x, y, 1.4);
            }
        }
        Desfazer => {
            t.linha(&[(9.0, 4.5), (4.5, 9.0), (9.0, 13.5)]);
            t.linha(&[(4.5, 9.0), (14.5, 9.0), (17.6, 10.1), (19.2, 12.4), (19.2, 15.1), (17.6, 17.4), (14.5, 18.5), (9.5, 18.5)]);
        }
        Refazer => {
            t.linha(&[(15.0, 4.5), (19.5, 9.0), (15.0, 13.5)]);
            t.linha(&[(19.5, 9.0), (9.5, 9.0), (6.4, 10.1), (4.8, 12.4), (4.8, 15.1), (6.4, 17.4), (9.5, 18.5), (14.5, 18.5)]);
        }
        Compartilhar => {
            for (x, y) in [(6.0, 12.0), (17.5, 5.8), (17.5, 18.2)] {
                t.circulo(x, y, 2.6);
            }
            t.linha(&[(8.4, 10.8), (15.1, 7.1)]);
            t.linha(&[(8.4, 13.2), (15.1, 16.9)]);
        }
        Importar => {
            t.linha(&[(12.0, 3.5), (12.0, 14.5)]);
            t.linha(&[(7.0, 9.8), (12.0, 14.8), (17.0, 9.8)]);
            t.linha(&[(4.0, 15.5), (4.0, 20.0), (20.0, 20.0), (20.0, 15.5)]);
        }
        Busca => {
            t.circulo(10.5, 10.5, 6.2);
            t.linha(&[(15.2, 15.2), (20.0, 20.0)]);
        }
        Duplicar => {
            t.caixa(8.5, 8.5, 11.5, 11.5, 2.0);
            t.linha(&[(15.5, 4.2), (6.0, 4.2), (4.2, 6.0), (4.2, 15.5)]);
        }
        Lapis => {
            t.fechada(&[(4.0, 20.0), (5.0, 15.5), (16.0, 4.5), (19.5, 8.0), (8.5, 19.0)]);
            t.linha(&[(13.5, 7.0), (17.0, 10.5)]);
        }
        Jogo => {
            t.fechada(&[(7.2, 7.0), (16.8, 7.0), (19.0, 8.6), (21.3, 16.2), (20.2, 18.4), (18.0, 18.2), (15.2, 14.8), (8.8, 14.8), (6.0, 18.2), (3.8, 18.4), (2.7, 16.2), (5.0, 8.6)]);
            t.linha(&[(8.6, 9.2), (8.6, 12.4)]);
            t.linha(&[(7.0, 10.8), (10.2, 10.8)]);
            t.cheio(14.8, 12.0, 0.95);
            t.cheio(17.0, 9.7, 0.95);
        }
        Inseto => {
            t.caixa(7.5, 8.5, 9.0, 12.0, 4.5);
            t.linha(&[(12.0, 12.0), (12.0, 20.3)]);
            t.linha(&[(8.6, 8.8), (9.2, 6.4), (12.0, 5.0), (14.8, 6.4), (15.4, 8.8)]);
            for s in [-1.0f32, 1.0] {
                let x = |v: f32| 12.0 + s * v;
                t.linha(&[(x(2.6), 5.6), (x(4.6), 3.2)]);
                t.linha(&[(x(4.5), 12.0), (x(8.6), 9.6)]);
                t.linha(&[(x(4.5), 15.0), (x(9.2), 15.0)]);
                t.linha(&[(x(4.3), 17.8), (x(8.4), 20.6)]);
            }
        }
        Adiante => t.linha(&[(9.5, 6.5), (15.0, 12.0), (9.5, 17.5)]),
        Raio => t.linha(&[(13.6, 3.0), (6.8, 13.2), (16.8, 10.8), (10.2, 21.0)]),
        Outro => {
            t.circulo(12.0, 10.0, 5.5);
            t.linha(&[(9.5, 18.0), (14.5, 18.0)]);
            t.linha(&[(10.5, 20.8), (13.5, 20.8)]);
        }
    }
}