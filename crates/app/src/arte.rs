//! Retrato de cada dispositivo com os LEDs acesos. O corpo fica quieto, em grafite; so a luz tem cor.
use crate::luz::{self, Luz, Pincel};
use eframe::egui::{pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind};
use crate::previa::Saida;
use matiz_nucleo::{Cor, Forma, InfoDispositivo, Led, Montagem, TipoDispositivo, TipoPeca};
use std::f32::consts::TAU;

const CORPO: Color32 = Color32::from_rgb(25, 28, 33);
const CORPO_ALTO: Color32 = Color32::from_rgb(33, 37, 43);
const TRACO: Color32 = Color32::from_rgb(58, 65, 74);
const DETALHE: Color32 = Color32::from_rgb(42, 47, 54);
const FURO: Color32 = Color32::from_rgb(14, 16, 19);
/// A partir daqui uma zona enderecavel e desenhada como anel de fan.
const LEDS_DE_ANEL: usize = 6;
/// Ate aqui, o anel e um difusor com um arco por LED; acima disso, pontos, que e como um anel denso aparece.
const LEDS_EM_ARCO: usize = 36;

/// Como uma peca ligada em uma saida aparece.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Jeito {
    /// Anel de luz. `giro` em voltas a partir do topo, como em `Montagem`.
    Anel { peca: TipoPeca, giro: f32, invertida: bool },
    Barra,
    Painel { colunas: usize, invertida: bool },
}

/// Uma peca: a zona de onde vem as cores e o trecho de LEDs dela.
struct Peca {
    jeito: Jeito,
    zona: usize,
    leds: std::ops::Range<usize>,
    /// A ordem dos LEDs e da direita para a esquerda.
    ao_contrario: bool,
}

impl Peca {
    fn grande(&self) -> bool {
        self.jeito != Jeito::Barra
    }

    fn cores(&self, cores: &[Vec<Cor>]) -> Vec<Cor> {
        let mut v = cores.get(self.zona).and_then(|c| c.get(self.leds.clone())).unwrap_or_default().to_vec();
        if self.ao_contrario {
            v.reverse();
        }
        v
    }
}

fn pecas_da_montagem(m: &Montagem, zona: usize, v: &mut Vec<Peca>) {
    let n = usize::from(m.leds_por_peca.max(1));
    let total = usize::from(m.total());
    let inicio = v.len();
    v.extend((0..usize::from(m.quantidade.max(1))).map(|k| k * n..((k + 1) * n).min(total)).filter(|r| !r.is_empty()).map(|leds| Peca {
        jeito: match m.forma {
            Forma::Anel => Jeito::Anel { peca: m.peca, giro: m.giro, invertida: m.invertida },
            Forma::Linha => Jeito::Barra,
            Forma::Matriz { colunas } => Jeito::Painel { colunas: usize::from(colunas.max(1)).min(n), invertida: m.invertida },
        },
        zona,
        leds,
        ao_contrario: m.invertida && m.forma == Forma::Linha,
    }));
    // Invertida, a primeira do fio fica na ponta direita.
    if m.invertida {
        v[inicio..].reverse();
    }
}

fn pecas(info: &InfoDispositivo, saidas: &[Saida]) -> Vec<Peca> {
    let mut v = Vec::new();
    for (zona, z) in info.zonas.iter().enumerate() {
        let saida = saidas.get(zona);
        let n = z.leds.len();
        match saida.and_then(|s| s.montagem.as_ref()) {
            _ if saida.is_some_and(|s| s.vazia) || n == 0 => {}
            Some(m) => pecas_da_montagem(m, zona, &mut v),
            // Sem montagem, muitos LEDs em uma saida quase sempre sao um anel de fan.
            None => {
                let jeito = if n >= LEDS_DE_ANEL { Jeito::Anel { peca: TipoPeca::Fan, giro: 0.5 / n as f32, invertida: false } } else { Jeito::Barra };
                v.push(Peca { jeito, zona, leds: 0..n, ao_contrario: false });
            }
        }
    }
    v
}

/// Placas mostram o que esta ligado nelas; um controlador cadastrado tambem, quando a forma e conhecida.
fn por_pecas(info: &InfoDispositivo, saidas: &[Saida]) -> bool {
    let com_forma = |s: &Saida| s.montagem.as_ref().is_some_and(|m| m.forma != Forma::Linha);
    info.tipo == TipoDispositivo::PlacaMae || matches!(info.tipo, TipoDispositivo::Fita | TipoDispositivo::Outro) && saidas.iter().any(com_forma)
}

fn proporcao_das_pecas(pecas: &[Peca]) -> f32 {
    let grandes = pecas.iter().filter(|p| p.grande()).count();
    if grandes == 0 {
        return 1.5;
    }
    let (colunas, linhas) = grade(grandes);
    let faixa = if grandes < pecas.len() { 0.2 } else { 0.0 };
    colunas as f32 / (linhas as f32 + faixa)
}

/// Largura dividida pela altura que cada desenho prefere.
pub fn proporcao(info: &InfoDispositivo, saidas: &[Saida]) -> f32 {
    if por_pecas(info, saidas) {
        return proporcao_das_pecas(&pecas(info, saidas));
    }
    match info.tipo {
        TipoDispositivo::PlacaMae => 1.5,
        TipoDispositivo::Memoria => 4.1,
        TipoDispositivo::PlacaVideo => 2.5,
        TipoDispositivo::Teclado => {
            let g = principal(info).map_or(GradeDeTeclas { dx: 1.0 / 14.0, dy: 0.25 }, |z| GradeDeTeclas::de(&z.leds));
            ((1.0 / g.dx + 1.5) / (1.0 / g.dy + 1.8)).clamp(1.2, 6.0)
        }
        TipoDispositivo::Mouse => 0.6,
        TipoDispositivo::Headset => 1.05,
        TipoDispositivo::Fita => 9.0,
        TipoDispositivo::Outro => 1.4,
    }
}

fn grade(n: usize) -> (usize, usize) {
    let colunas = match n {
        4 => 2,
        0..=9 => n.clamp(1, 3),
        _ => 4,
    };
    (colunas, n.div_ceil(colunas).max(1))
}

fn principal(info: &InfoDispositivo) -> Option<&matiz_nucleo::Zona> {
    info.zonas.iter().max_by_key(|z| z.leds.len())
}

/// Maior retangulo com a proporcao pedida, centralizado.
pub fn encaixar(area: Rect, proporcao: f32) -> Rect {
    let l = area.width().min(area.height() * proporcao);
    Rect::from_center_size(area.center(), vec2(l, l / proporcao))
}

struct Tela<'a> {
    p: &'a Painter,
    halos: Pincel,
    corpos: Pincel,
    segmentos: Vec<Shape>,
    fino: Stroke,
}

/// So as pecas de uma montagem, para o assistente e o cadastro.
pub fn montagem(p: &Painter, luz: &Luz, area: Rect, m: &Montagem, cores: &[Cor]) {
    let mut lista = Vec::new();
    pecas_da_montagem(m, 0, &mut lista);
    let grandes = lista.iter().any(Peca::grande);
    let cores = [cores.to_vec()];
    let r = if grandes { encaixar(area, proporcao_das_pecas(&lista)) } else { area };
    let mut t = Tela { p, halos: luz.pincel(), corpos: luz.pincel(), segmentos: Vec::new(), fino: Stroke::new(1.4, TRACO) };
    if grandes {
        t.pecas(r, &lista, &cores);
    } else {
        let altura = (r.height() / lista.len().max(1) as f32).min(44.0);
        let topo = r.center().y - altura * lista.len() as f32 / 2.0;
        for (i, q) in lista.iter().enumerate() {
            let faixa = Rect::from_min_size(pos2(r.left(), topo + i as f32 * altura), vec2(r.width(), altura));
            t.barra(Rect::from_center_size(faixa.center(), vec2(faixa.width() - 8.0, (altura * 0.4).min(14.0))), &q.cores(&cores), 2.0);
        }
    }
    t.terminar();
}

pub fn desenhar(p: &Painter, luz: &Luz, area: Rect, info: &InfoDispositivo, saidas: &[Saida], cores: &[Vec<Cor>]) {
    let r = encaixar(area, proporcao(info, saidas));
    if r.width() < 4.0 || r.height() < 4.0 {
        return;
    }
    let espessura = (r.height().max(r.width() * 0.4) / 190.0).clamp(1.0, 2.4);
    let mut t = Tela { p, halos: luz.pincel(), corpos: luz.pincel(), segmentos: Vec::new(), fino: Stroke::new(espessura, TRACO) };
    match info.tipo {
        _ if por_pecas(info, saidas) => t.pecas(r, &pecas(info, saidas), cores),
        TipoDispositivo::PlacaMae => {}
        TipoDispositivo::Memoria => t.memoria(r, cores),
        TipoDispositivo::PlacaVideo => t.video(r, cores),
        TipoDispositivo::Teclado => t.teclado(r, info, cores),
        TipoDispositivo::Mouse => t.mouse(r, cores),
        TipoDispositivo::Headset => t.headset(r, cores),
        TipoDispositivo::Fita => t.fita(r, cores),
        TipoDispositivo::Outro => t.outro(r, info, cores),
    }
    t.terminar();
}

fn relativo(r: Rect, x: f32, y: f32) -> Pos2 {
    pos2(r.left() + r.width() * x, r.top() + r.height() * y)
}

fn parte(r: Rect, x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(relativo(r, x0, y0), relativo(r, x1, y1))
}

fn raio(v: f32) -> CornerRadius {
    CornerRadius::same(v.round().clamp(0.0, 255.0) as u8)
}

fn todas(cores: &[Vec<Cor>]) -> Vec<Cor> {
    cores.iter().flatten().copied().collect()
}

impl Tela<'_> {
    /// A luz vaza sobre o corpo do aparelho, mas o LED vem por cima: somar o halo nele mudaria a cor de verdade.
    fn terminar(self) {
        self.halos.pintar(self.p);
        self.p.extend(self.segmentos);
        self.corpos.pintar(self.p);
    }

    fn caixa(&self, r: Rect, canto: f32, cor: Color32) {
        self.p.rect(r, raio(canto), cor, self.fino, StrokeKind::Inside);
    }

    /// Barra difusora dividida em um segmento por LED.
    fn barra(&mut self, r: Rect, cores: &[Cor], vao: f32) {
        self.segmentos.push(Shape::rect_filled(r.expand(1.0), raio(r.height() / 2.0 + 1.0), FURO));
        let n = cores.len();
        if n == 0 {
            return;
        }
        let passo = r.width() / n as f32;
        let vao = if passo > vao * 3.0 { vao } else { 0.0 };
        let canto = (r.height() * 0.5).min(passo * 0.35).min(12.0).round() as u8;
        for (i, cor) in cores.iter().enumerate() {
            let s = Rect::from_min_max(pos2(r.left() + i as f32 * passo + vao / 2.0, r.top()), pos2(r.left() + (i + 1) as f32 * passo - vao / 2.0, r.bottom()));
            let (e, d) = (if i == 0 || vao > 0.0 { canto } else { 0 }, if i + 1 == n || vao > 0.0 { canto } else { 0 });
            self.segmentos.push(Shape::rect_filled(s, CornerRadius { nw: e, sw: e, ne: d, se: d }, luz::corpo(*cor)));
            // Varios halos por segmento longo, para a luz ser uma faixa e nao bolas.
            let alcance = r.height() * 3.2;
            let k = (passo / alcance * 2.0).ceil().clamp(1.0, 64.0) as usize;
            for j in 0..k {
                let x = s.left() + s.width() * (j as f32 + 0.5) / k as f32;
                self.halos.halo(pos2(x, s.center().y), alcance, *cor, 0.42 * (passo / k as f32 / (alcance * 0.5)).min(1.0));
            }
        }
    }

    fn helice(&self, c: Pos2, r: f32, pas: usize) {
        self.p.circle(c, r, FURO, Stroke::new(self.fino.width, DETALHE));
        let s = Stroke::new((r * 0.05).max(1.0), DETALHE);
        for k in 0..pas {
            let base = k as f32 / pas as f32 * TAU;
            let pontos = (0..=14)
                .map(|i| {
                    let f = i as f32 / 14.0;
                    let (a, d) = (base + 0.62 * f * f, r * (0.28 + 0.66 * f));
                    c + vec2(a.cos(), a.sin()) * d
                })
                .collect();
            self.p.add(Shape::line(pontos, s));
        }
        self.p.circle(c, r * 0.27, CORPO_ALTO, Stroke::new(self.fino.width, TRACO));
    }

    /// `onde`: angulo do LED `i`.
    fn anel(&mut self, c: Pos2, r: f32, cores: &[Cor], onde: impl Fn(usize) -> f32) {
        let n = cores.len();
        if n == 0 {
            return;
        }
        let vao = TAU * r / n as f32;
        self.halos.halo(c, r * 1.25, luz::media(cores), 0.16);
        if n <= LEDS_EM_ARCO {
            return self.anel_de_arcos(c, r, cores, onde);
        }
        let led = (vao * 0.55).clamp(1.2, r * 0.085);
        let alcance = r * 0.30;
        let forca = (0.95 * vao / alcance).clamp(0.05, 0.5);
        for (i, cor) in cores.iter().enumerate() {
            let a = onde(i);
            let q = c + vec2(a.cos(), a.sin()) * r;
            self.corpos.disco(q, led, *cor);
            self.halos.halo(q, alcance, *cor, forca);
        }
    }

    fn anel_de_arcos(&mut self, c: Pos2, r: f32, cores: &[Cor], onde: impl Fn(usize) -> f32) {
        let passo = TAU / cores.len() as f32;
        let espessura = r * 0.085;
        // As pontas redondas avancam meia espessura: o vao desconta isso.
        let folga = (espessura * 1.35 / r).min(passo * 0.4);
        let no = |a: f32| c + vec2(a.cos(), a.sin()) * r;
        let alcance = r * 0.26;
        for (i, cor) in cores.iter().enumerate() {
            let inicio = onde(i) - passo / 2.0 + folga / 2.0;
            let arco = passo - folga;
            let corpo = luz::corpo(*cor);
            let partes = (arco * 12.0).ceil().max(3.0) as usize;
            let pontos: Vec<Pos2> = (0..=partes).map(|k| no(inicio + arco * k as f32 / partes as f32)).collect();
            for p in [pontos[0], pontos[partes]] {
                self.segmentos.push(Shape::circle_filled(p, espessura / 2.0, corpo));
            }
            self.segmentos.push(Shape::line(pontos, Stroke::new(espessura, corpo)));
            let luzes = (passo * r / (alcance * 0.35)).ceil().clamp(1.0, 12.0) as usize;
            for k in 0..luzes {
                let q = no(inicio + arco * (k as f32 + 0.5) / luzes as f32);
                self.halos.halo(q, alcance, *cor, (0.95 * passo * r / luzes as f32 / alcance).min(0.5));
            }
        }
    }

    fn pecas(&mut self, r: Rect, lista: &[Peca], cores: &[Vec<Cor>]) {
        let total = lista.iter().filter(|p| p.grande()).count();
        let menores: Vec<Vec<Cor>> = lista.iter().filter(|p| !p.grande()).map(|p| p.cores(cores)).collect();
        if total == 0 {
            // Placa sem fans enderecaveis: a placa em si, com as saidas em barras.
            self.caixa(r, r.height() * 0.05, CORPO);
            self.caixa(parte(r, 0.30, 0.16, 0.52, 0.48), 3.0, CORPO_ALTO);
            for x in [0.60, 0.64, 0.68, 0.72] {
                self.caixa(parte(r, x, 0.12, x + 0.022, 0.52), 1.0, CORPO_ALTO);
            }
            for y in [0.62, 0.74] {
                self.caixa(parte(r, 0.14, y, 0.66, y + 0.035), 1.0, CORPO_ALTO);
            }
            for (i, c) in menores.iter().enumerate().take(4) {
                let y = 0.60 + 0.09 * i as f32;
                self.barra(parte(r, 0.74, y, 0.94, y + 0.04), c, 2.0);
            }
            return;
        }
        let (colunas, linhas) = grade(total);
        let lado = r.width() / colunas as f32;
        for (i, peca) in lista.iter().filter(|p| p.grande()).enumerate() {
            let q = Rect::from_min_size(r.min + vec2((i % colunas) as f32, (i / colunas) as f32) * lado, vec2(lado, lado)).shrink(lado * 0.035);
            let c = peca.cores(cores);
            match peca.jeito {
                Jeito::Anel { peca, giro, invertida } => self.redonda(q, lado, peca, &c, |i| {
                    let volta = i as f32 / c.len().max(1) as f32;
                    (giro + if invertida { -volta } else { volta }) * TAU - TAU / 4.0
                }),
                Jeito::Painel { colunas, invertida } => self.painel(q, &c, colunas, invertida),
                Jeito::Barra => {}
            }
        }
        if !menores.is_empty() {
            let topo = r.top() + linhas as f32 * lado;
            let passo = r.width() / menores.len() as f32;
            let altura = (r.bottom() - topo) * 0.34;
            for (i, c) in menores.iter().enumerate() {
                let x = r.left() + i as f32 * passo;
                let meio = (topo + r.bottom()) / 2.0;
                self.barra(Rect::from_min_max(pos2(x + lado * 0.05, meio - altura / 2.0), pos2(x + passo - lado * 0.05, meio + altura / 2.0)), c, 2.0);
            }
        }
    }

    /// Fan, cooler ou bomba vistos de frente, com o anel de luz em volta.
    fn redonda(&mut self, q: Rect, lado: f32, peca: TipoPeca, cores: &[Cor], onde: impl Fn(usize) -> f32) {
        let raio_anel = q.width() * 0.435;
        let pas = match peca {
            TipoPeca::Fan => 9,
            TipoPeca::Cooler => 7,
            _ => 0,
        };
        if pas > 0 {
            self.caixa(q, lado * 0.07, CORPO);
            for (x, y) in [(0.07, 0.07), (0.93, 0.07), (0.07, 0.93), (0.93, 0.93)] {
                self.p.circle(relativo(q, x, y), lado * 0.018, FURO, Stroke::new(1.0, DETALHE));
            }
        } else {
            self.p.circle(q.center(), q.width() * 0.5, CORPO, self.fino);
        }
        self.p.circle_filled(q.center(), raio_anel + q.width() * 0.035, FURO);
        let dentro = raio_anel - q.width() * 0.045;
        if pas > 0 {
            self.helice(q.center(), dentro, pas);
        } else {
            self.p.circle(q.center(), dentro, CORPO_ALTO, Stroke::new(self.fino.width, DETALHE));
            self.p.circle_stroke(q.center(), dentro * 0.55, Stroke::new(self.fino.width, DETALHE));
        }
        self.anel(q.center(), raio_anel, cores, onde);
    }

    fn painel(&mut self, q: Rect, cores: &[Cor], colunas: usize, invertida: bool) {
        self.caixa(q, q.width() * 0.06, CORPO);
        let linhas = cores.len().div_ceil(colunas).max(1);
        let passo = (q.width() * 0.9 / colunas as f32).min(q.height() * 0.9 / linhas as f32);
        let canto = q.center() - vec2(colunas as f32 - 1.0, linhas as f32 - 1.0) * passo / 2.0;
        for (i, cor) in cores.iter().enumerate() {
            let x = if invertida { colunas - 1 - i % colunas } else { i % colunas };
            let c = canto + vec2(x as f32, (i / colunas) as f32) * passo;
            self.corpos.disco(c, passo * 0.34, *cor);
            self.halos.halo(c, passo * 1.1, *cor, 0.25);
        }
    }

    fn memoria(&mut self, r: Rect, cores: &[Vec<Cor>]) {
        let contatos = parte(r, 0.03, 0.82, 0.97, 0.97);
        self.p.rect_filled(contatos, raio(1.0), CORPO);
        let passo = (r.width() / 60.0).max(3.0);
        let mut x = contatos.left() + passo;
        while x < contatos.right() - passo * 0.5 {
            if (x - relativo(r, 0.54, 0.0).x).abs() > passo * 1.4 {
                self.p.vline(x, contatos.center().y..=contatos.bottom(), Stroke::new(passo * 0.45, DETALHE));
            }
            x += passo;
        }
        let dissipador: Vec<Pos2> = [(0.0, 0.16), (1.0, 0.16), (1.0, 0.66), (0.965, 0.86), (0.035, 0.86), (0.0, 0.66)].iter().map(|&(x, y)| relativo(r, x, y)).collect();
        self.p.add(Shape::convex_polygon(dissipador, CORPO, self.fino));
        for (a, b) in [((0.06, 0.40), (0.36, 0.40)), ((0.36, 0.40), (0.44, 0.70)), ((0.44, 0.70), (0.94, 0.70))] {
            self.p.line_segment([relativo(r, a.0, a.1), relativo(r, b.0, b.1)], Stroke::new(self.fino.width, DETALHE));
        }
        self.barra(parte(r, 0.012, 0.03, 0.988, 0.21), &todas(cores), 1.5);
    }

    fn video(&mut self, r: Rect, cores: &[Vec<Cor>]) {
        self.p.rect_filled(parte(r, 0.0, 0.02, 0.014, 0.98), raio(1.0), TRACO);
        self.p.rect_filled(parte(r, 0.16, 0.86, 0.52, 0.95), raio(1.0), DETALHE);
        let corpo = parte(r, 0.022, 0.09, 1.0, 0.88);
        self.caixa(corpo, r.height() * 0.07, CORPO);
        let fan = (corpo.height() * 0.40).min(corpo.width() * 0.145);
        for x in [0.175, 0.5, 0.825] {
            let c = relativo(corpo, x, 0.47);
            self.helice(c, fan, 11);
        }
        for x in [0.3375, 0.6625] {
            self.p.line_segment([relativo(corpo, x - 0.022, 0.12), relativo(corpo, x + 0.022, 0.80)], Stroke::new(self.fino.width, DETALHE));
        }
        for (i, c) in cores.iter().enumerate().take(3) {
            let barra = match i {
                0 => parte(r, 0.68, 0.035, 0.95, 0.095),
                1 => parte(r, 0.07, 0.815, 0.95, 0.865),
                _ => parte(r, 0.07, 0.035, 0.50, 0.095),
            };
            self.barra(barra, c, 3.0);
        }
    }

    fn teclado(&mut self, r: Rect, info: &InfoDispositivo, cores: &[Vec<Cor>]) {
        self.caixa(r, r.height() * 0.06, CORPO);
        let Some(teclas) = principal(info) else { return };
        let outras: Vec<&Vec<Cor>> = info.zonas.iter().zip(cores).filter(|(z, _)| z.id != teclas.id).map(|(_, c)| c).collect();
        let g = GradeDeTeclas::de(&teclas.leds);
        let borda = r.height() * 0.06;
        let faixa = if outras.is_empty() { 0.0 } else { r.height() * 0.09 };
        let area = Rect::from_min_max(r.min + vec2(borda, borda + faixa), r.max - vec2(borda, borda));
        let celula = vec2(area.width() * g.dx / (1.0 + g.dx), area.height() * g.dy / (1.0 + g.dy));
        let folga = (celula.x.min(celula.y) * 0.10).max(0.8);
        let canto = raio((celula.y * 0.16).min(6.0));
        if let Some((_, cores)) = info.zonas.iter().zip(cores).find(|(z, _)| z.id == teclas.id) {
            for (led, cor) in teclas.leds.iter().zip(cores) {
                let c = area.min + vec2(celula.x * (0.5 + led.x / g.dx), celula.y * (0.5 + led.y / g.dy));
                let tecla = Rect::from_center_size(c, celula).shrink(folga);
                self.segmentos.push(Shape::rect_filled(tecla, canto, luz::corpo(*cor)));
                // Capa da tecla: sombra leve embaixo, para parecer relevo e nao um quadriculado.
                self.segmentos.push(Shape::rect_filled(tecla.with_min_y(tecla.bottom() - celula.y * 0.16), CornerRadius { nw: 0, ne: 0, ..canto }, Color32::from_black_alpha(58)));
                self.halos.halo(c, celula.x.max(celula.y) * 1.5, *cor, 0.13);
            }
        }
        let largura = area.width() / outras.len().max(1) as f32;
        for (i, c) in outras.iter().enumerate() {
            let x = area.left() + i as f32 * largura;
            let y = r.top() + borda * 0.75;
            self.barra(Rect::from_min_max(pos2(x + 2.0, y), pos2(x + largura - 2.0, y + faixa * 0.45)), c, 2.0);
        }
    }

    fn mouse(&mut self, r: Rect, cores: &[Vec<Cor>]) {
        let contorno: Vec<Pos2> = (0..48)
            .map(|i| {
                let a = i as f32 / 48.0 * TAU;
                let f = |v: f32| v.signum() * v.abs().powf(0.78);
                let cintura = 1.0 - 0.07 * (a.sin() * 2.0).cos().max(0.0);
                pos2(r.center().x + f(a.cos()) * r.width() * 0.5 * cintura, r.center().y + f(a.sin()) * r.height() * 0.5)
            })
            .collect();
        self.p.add(Shape::convex_polygon(contorno.clone(), CORPO, self.fino));
        self.p.line_segment([relativo(r, 0.5, 0.01), relativo(r, 0.5, 0.40)], Stroke::new(self.fino.width, DETALHE));
        self.p.line_segment([relativo(r, 0.04, 0.42), relativo(r, 0.96, 0.42)], Stroke::new(self.fino.width, DETALHE));
        for (i, c) in cores.iter().enumerate() {
            match (i, c.len()) {
                (0, ..=4) => {
                    let m = 0.14 * r.width();
                    for (k, cor) in c.iter().enumerate() {
                        let q = relativo(r, 0.5, 0.72) + vec2((k as f32 - (c.len() as f32 - 1.0) / 2.0) * m * 1.3, 0.0);
                        self.corpos.disco(q, m * 0.6, *cor);
                        self.halos.halo(q, m * 3.2, *cor, 0.5);
                    }
                }
                (1, ..=4) => self.barra(parte(r, 0.43, 0.12, 0.57, 0.32), c, 1.0),
                _ => {
                    for (k, cor) in c.iter().enumerate() {
                        let q = contorno[(k * contorno.len() / c.len().max(1) + 4) % contorno.len()];
                        self.corpos.disco(q, r.width() * 0.035, *cor);
                        self.halos.halo(q, r.width() * 0.18, *cor, 0.4);
                    }
                }
            }
        }
    }

    fn headset(&mut self, r: Rect, cores: &[Vec<Cor>]) {
        let arco = |d: f32| -> Vec<Pos2> {
            (0..=24)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 24.0);
                    relativo(r, 0.5 + d * a.cos(), 0.52 + d * 1.06 * a.sin())
                })
                .collect()
        };
        self.p.add(Shape::line(arco(0.40), Stroke::new(r.width() * 0.075, CORPO_ALTO)));
        self.p.add(Shape::line(arco(0.435), self.fino));
        self.p.add(Shape::line(arco(0.365), self.fino));
        let luzes = todas(cores);
        for (lado, x) in [(0, 0.12), (1, 0.88)] {
            let concha = Rect::from_center_size(relativo(r, x, 0.66), vec2(r.width() * 0.23, r.height() * 0.44));
            self.caixa(concha, r.width() * 0.10, CORPO);
            let meus: Vec<Cor> = match luzes.len() {
                0 => vec![Cor::PRETO],
                1 => luzes.clone(),
                _ => luzes.iter().skip(lado).step_by(2).copied().collect(),
            };
            for (k, cor) in meus.iter().enumerate() {
                let a = k as f32 / meus.len() as f32 * TAU;
                let d = if meus.len() == 1 { 0.0 } else { 0.07 * r.width() };
                let q = concha.center() + vec2(a.cos(), a.sin()) * d;
                let led = if meus.len() == 1 { 0.045 } else { 0.016 } * r.width();
                self.corpos.disco(q, led, *cor);
                self.halos.halo(q, r.width() * 0.16, *cor, 0.5 / (meus.len() as f32).sqrt());
            }
        }
    }

    fn fita(&mut self, r: Rect, cores: &[Vec<Cor>]) {
        self.caixa(r, r.height() * 0.2, CORPO);
        let luzes = todas(cores);
        let passo = r.width() * 0.96 / luzes.len().max(1) as f32;
        for (i, cor) in luzes.iter().enumerate() {
            let q = pos2(r.left() + r.width() * 0.02 + (i as f32 + 0.5) * passo, r.center().y);
            self.corpos.disco(q, (passo * 0.4).min(r.height() * 0.24), *cor);
            self.halos.halo(q, r.height() * 1.1, *cor, (0.9 * passo / r.height()).clamp(0.08, 0.5));
        }
    }

    fn outro(&mut self, r: Rect, info: &InfoDispositivo, cores: &[Vec<Cor>]) {
        self.caixa(r, r.height() * 0.1, CORPO);
        let dentro = r.shrink(r.height() * 0.16);
        let linhas = info.zonas.len().max(1) as f32;
        for (i, (zona, cores)) in info.zonas.iter().zip(cores).enumerate() {
            let faixa = Rect::from_min_size(dentro.min + vec2(0.0, i as f32 / linhas * dentro.height()), vec2(dentro.width(), dentro.height() / linhas));
            let led = (dentro.width() / zona.leds.len().max(6) as f32 * 0.4).min(faixa.height() * 0.3);
            for (l, cor) in zona.leds.iter().zip(cores) {
                let q = relativo(faixa, l.x, l.y);
                self.corpos.disco(q, led, *cor);
                self.halos.halo(q, led * 4.0, *cor, 0.35);
            }
        }
    }
}

/// Passo entre teclas vizinhas, em fracao da area das teclas.
struct GradeDeTeclas {
    dx: f32,
    dy: f32,
}

impl GradeDeTeclas {
    fn de(leds: &[Led]) -> Self {
        let passo = |valores: Vec<f32>, min: f32, padrao: f32| {
            let mut v = valores;
            v.sort_by(f32::total_cmp);
            let menor = v.windows(2).map(|p| p[1] - p[0]).filter(|d| *d > 0.02).fold(f32::INFINITY, f32::min);
            if menor.is_finite() { menor.max(min) } else { padrao }
        };
        let primeira = leds.first().map_or(0.0, |l| l.y);
        let linha = leds.iter().filter(|l| (l.y - primeira).abs() < 0.01).map(|l| l.x).collect();
        Self { dx: passo(linha, 1.0 / 23.0, 1.0 / 14.0), dy: passo(leds.iter().map(|l| l.y).collect(), 1.0 / 8.0, 1.0) }
    }
}

/// LEDs de uma zona em linha, para editar e conferir a ordem.
pub fn tira(p: &Painter, luz: &Luz, r: Rect, cores: &[Cor]) {
    p.rect_filled(r, raio(6.0), FURO);
    if cores.is_empty() {
        return;
    }
    let dentro = r.shrink2(vec2(10.0, 0.0));
    let passo = dentro.width() / cores.len() as f32;
    let led = (passo * 0.36).clamp(1.2, r.height() * 0.2);
    let (mut halos, mut corpos) = (luz.pincel(), luz.pincel());
    for (i, cor) in cores.iter().enumerate() {
        let q = pos2(dentro.left() + (i as f32 + 0.5) * passo, r.center().y);
        corpos.disco(q, led, *cor);
        halos.halo(q, r.height() * 0.55, *cor, (passo / r.height()).clamp(0.08, 0.5));
    }
    halos.pintar(&p.with_clip_rect(r.intersect(p.clip_rect())));
    corpos.pintar(p);
}

/// Miniatura de um efeito em uma matriz de pontos, como um painel de LEDs.
pub const MATRIZ: (usize, usize) = (16, 5);

pub fn pontos_da_matriz() -> Vec<matiz_nucleo::efeitos::Ponto> {
    let (c, l) = MATRIZ;
    (0..c * l).map(|i| matiz_nucleo::efeitos::Ponto { x: (i % c) as f32 / (c - 1) as f32, y: (i / c) as f32 / (l - 1) as f32 }).collect()
}

pub fn matriz(p: &Painter, luz: &Luz, r: Rect, cores: &[Cor]) {
    let (colunas, linhas) = MATRIZ;
    let passo = (r.width() / (colunas as f32 + 0.6)).min(r.height() / (linhas as f32 + 0.6));
    let canto = r.center() - vec2(colunas as f32 - 1.0, linhas as f32 - 1.0) * passo / 2.0;
    let mut corpos = luz.pincel();
    let mut halos = luz.pincel();
    for (i, cor) in cores.iter().enumerate() {
        let q = canto + vec2((i % colunas) as f32, (i / colunas) as f32) * passo;
        corpos.disco(q, passo * 0.33, *cor);
        halos.halo(q, passo * 1.1, *cor, 0.22);
    }
    halos.pintar(&p.with_clip_rect(r.intersect(p.clip_rect())));
    corpos.pintar(p);
}
#[cfg(test)]
mod testes {
    use super::*;
    use crate::previa;
    use crate::simulacao::estado_inicial;

    #[test]
    fn cada_peca_da_montagem_recebe_os_proprios_leds() {
        let cores: Vec<Cor> = (0..12).map(|i| Cor::nova(i, 0, 0)).collect();
        let pegar = |m: &Montagem| {
            let mut v = Vec::new();
            pecas_da_montagem(m, 0, &mut v);
            v.iter().map(|p| p.cores(std::slice::from_ref(&cores)).iter().map(|c| c.r).collect::<Vec<_>>()).collect::<Vec<_>>()
        };
        let tres = Montagem { forma: Forma::Anel, leds_por_peca: 4, quantidade: 3, ..Default::default() };
        assert_eq!(pegar(&tres), [[0, 1, 2, 3], [4, 5, 6, 7], [8, 9, 10, 11]]);
        assert_eq!(pegar(&Montagem { invertida: true, ..tres.clone() })[0], [8, 9, 10, 11], "a primeira do fio fica na outra ponta");
        assert_eq!(pegar(&Montagem { forma: Forma::Linha, invertida: true, ..tres })[2], [3, 2, 1, 0]);
    }

    #[test]
    fn saida_vazia_nao_ocupa_lugar_no_desenho() {
        let mut e = estado_inicial();
        let contar = |e: &matiz_nucleo::Estado| pecas(&e.dispositivos[0].info, &previa::saidas(&e.config, &e.dispositivos[0].info)).len();
        assert_eq!(contar(&e), 3, "a fan e as duas fitas de 12 V");
        let id = e.dispositivos[0].info.id.clone();
        e.config.dispositivos.get_mut(&id).unwrap().zonas.entry("jrgb1".into()).or_default().vazia = true;
        assert_eq!(contar(&e), 2);
    }
}