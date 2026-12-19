//! Aparencia da janela: as mesmas cores e fontes da interface do Matiz, e os poucos componentes que ela usa.
use crate::icone;
use eframe::egui::epaint::text::{FontTweak, VariationCoords};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Key, Mesh, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextStyle, Ui, pos2,
    vec2,
};
use std::f32::consts::TAU;
use std::sync::Arc;

pub const FUNDO: Color32 = Color32::from_rgb(14, 16, 19);
pub const TRILHO: Color32 = Color32::from_rgb(10, 12, 14);
pub const POCO: Color32 = Color32::from_rgb(9, 10, 12);
pub const SUPERFICIE: Color32 = Color32::from_rgb(21, 24, 28);
pub const CONTROLE: Color32 = Color32::from_rgb(31, 35, 41);
pub const CONTROLE_ALTO: Color32 = Color32::from_rgb(41, 46, 54);
pub const LINHA: Color32 = Color32::from_rgb(33, 38, 44);
pub const LINHA_FORTE: Color32 = Color32::from_rgb(54, 61, 70);
pub const TEXTO: Color32 = Color32::from_rgb(234, 237, 240);
pub const TEXTO_2: Color32 = Color32::from_rgb(166, 174, 184);
pub const TEXTO_3: Color32 = Color32::from_rgb(132, 141, 152);
pub const AVISO: Color32 = Color32::from_rgb(240, 184, 92);
pub const ERRO: Color32 = Color32::from_rgb(255, 128, 118);
pub const NEUTRO: Color32 = Color32::from_rgb(201, 207, 214);

pub fn fonte(t: f32) -> FontId {
    FontId::new(t, FontFamily::Proportional)
}

pub fn forte(t: f32) -> FontId {
    FontId::new(t, FontFamily::Name("forte".into()))
}

pub fn titulo(t: f32) -> FontId {
    FontId::new(t, FontFamily::Name("titulo".into()))
}

/// Segoe UI Variable (Windows 11), Segoe UI (Windows 10) ou a fonte embutida do egui.
fn fontes() -> FontDefinitions {
    let ler = |nome: &str| std::fs::read(crate::win::pasta_do_windows().join("Fonts").join(nome)).ok().map(FontData::from_owned);
    let mut f = FontDefinitions::default();
    let reserva = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let variavel = ler("SegUIVar.ttf");
    let peso = |peso: f32, optico: f32, alternativa: &str| match &variavel {
        Some(v) => Some(v.clone().tweak(FontTweak { coords: VariationCoords::new([("wght", peso), ("opsz", optico)]), ..Default::default() })),
        None => ler(alternativa),
    };
    for (familia, dados) in [
        (FontFamily::Proportional, peso(400.0, 10.5, "segoeui.ttf")),
        (FontFamily::Name("forte".into()), peso(600.0, 10.5, "seguisb.ttf")),
        (FontFamily::Name("titulo".into()), peso(600.0, 30.0, "seguisb.ttf")),
    ] {
        let mut lista = reserva.clone();
        if let Some(d) = dados {
            let nome = format!("segoe-{familia}");
            f.font_data.insert(nome.clone(), Arc::new(d));
            lista.insert(0, nome);
        }
        f.families.insert(familia, lista);
    }
    f
}

pub fn instalar(ctx: &egui::Context) {
    ctx.set_fonts(fontes());
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, fonte(12.0)),
            (TextStyle::Body, fonte(13.5)),
            (TextStyle::Button, fonte(13.5)),
            (TextStyle::Heading, titulo(24.0)),
            (TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 0.0);
        s.spacing.scroll.floating = true;
        s.spacing.scroll.bar_width = 8.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.override_text_color = None;
        v.panel_fill = FUNDO;
        v.extreme_bg_color = POCO;
        v.selection.bg_fill = Color32::from_rgb(62, 72, 86);
        v.selection.stroke = Stroke::new(1.0, NEUTRO);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(6);
            w.bg_stroke = Stroke::new(1.0, LINHA_FORTE);
            w.fg_stroke = Stroke::new(1.0, TEXTO);
        }
    });
}

pub fn texto(ui: &mut Ui, t: impl Into<String>, f: FontId, cor: Color32) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(t).font(f).color(cor)).wrap())
}

fn foco(ui: &Ui, r: &Response, area: Rect, raio: u8) {
    if r.has_focus() {
        ui.painter().rect_stroke(area.expand(2.5), CornerRadius::same(raio + 2), Stroke::new(1.5, NEUTRO), StrokeKind::Middle);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Botao {
    Principal,
    Comum,
    /// Remove algo: mesma forma do comum, com a cor de erro no texto.
    Perigo,
}

pub fn botao(ui: &mut Ui, rotulo: &str, tipo: Botao) -> bool {
    let galley = ui.painter().layout_no_wrap(rotulo.into(), forte(13.5), TEXTO);
    let (area, r) = ui.allocate_exact_size(vec2((galley.size().x + 36.0).max(104.0), 34.0), Sense::click());
    let alto = r.hovered() || r.is_pointer_button_down_on();
    let (fundo, cor) = match tipo {
        Botao::Principal => (if alto { Color32::WHITE } else { NEUTRO }, FUNDO),
        Botao::Comum => (if alto { CONTROLE_ALTO } else { CONTROLE }, TEXTO),
        Botao::Perigo => (if alto { CONTROLE_ALTO } else { CONTROLE }, ERRO),
    };
    ui.painter().rect_filled(area, CornerRadius::same(6), fundo);
    ui.painter().galley_with_override_text_color(area.center() - galley.size() / 2.0, galley, cor);
    foco(ui, &r, area, 6);
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Linha inteira clicavel, com explicacao opcional embaixo do rotulo.
pub fn marcar(ui: &mut Ui, ligado: &mut bool, rotulo: &str, explicacao: &str) {
    let largura = ui.available_width();
    let recuo = 28.0;
    let p = ui.painter();
    let nome = p.layout(rotulo.into(), fonte(13.5), TEXTO, largura - recuo);
    let extra = (!explicacao.is_empty()).then(|| p.layout(explicacao.into(), fonte(12.0), TEXTO_3, largura - recuo));
    let altura = nome.size().y + extra.as_ref().map_or(0.0, |g| g.size().y + 1.0) + 9.0;
    let (area, r) = ui.allocate_exact_size(vec2(largura, altura), Sense::click());
    if r.clicked() {
        *ligado = !*ligado;
    }
    let caixa = Rect::from_min_size(area.min + vec2(0.0, 5.0), vec2(17.0, 17.0));
    let p = ui.painter();
    let (fundo, linha) = if *ligado { (NEUTRO, NEUTRO) } else { (POCO, if r.hovered() { TEXTO_3 } else { LINHA_FORTE }) };
    p.rect(caixa, CornerRadius::same(4), fundo, Stroke::new(1.0, linha), StrokeKind::Inside);
    if *ligado {
        visto(p, caixa.center(), 1.0, FUNDO);
    }
    let y = area.top() + 4.0;
    let depois = y + nome.size().y + 1.0;
    p.galley(pos2(area.left() + recuo, y), nome, TEXTO);
    if let Some(g) = extra {
        p.galley(pos2(area.left() + recuo, depois), g, TEXTO_3);
    }
    foco(ui, &r, caixa, 4);
    r.on_hover_cursor(egui::CursorIcon::PointingHand);
}

pub fn visto(p: &Painter, c: Pos2, escala: f32, cor: Color32) {
    let pontos = [vec2(-4.0, 0.2), vec2(-1.2, 3.0), vec2(4.2, -3.0)].map(|v| c + v * escala);
    p.line(pontos.to_vec(), Stroke::new(1.8 * escala, cor));
}

/// Quadro de aviso com uma barra de cor a esquerda.
pub fn quadro(ui: &mut Ui, cor: Color32, conteudo: impl FnOnce(&mut Ui)) {
    let r = egui::Frame::new().fill(SUPERFICIE).corner_radius(8).inner_margin(egui::Margin { left: 16, right: 14, top: 10, bottom: 11 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        conteudo(ui);
    });
    let area = r.response.rect;
    let barra = Rect::from_min_max(area.min + vec2(5.0, 12.0), pos2(area.left() + 8.0, area.bottom() - 12.0));
    ui.painter().rect_filled(barra, CornerRadius::same(2), cor);
}

fn cor_do_espectro(volta: f32, forca: f32) -> Color32 {
    let alvo = [TRILHO.r(), TRILHO.g(), TRILHO.b()];
    let c = icone::espectro(volta);
    let m = |i: usize| (c[i] * 255.0 * forca + f32::from(alvo[i]) * (1.0 - forca)).round() as u8;
    Color32::from_rgb(m(0), m(1), m(2))
}

/// O simbolo da marca. Com `progresso`, o ponto percorre o anel e acende o que ja passou.
pub fn anel(p: &Painter, centro: Pos2, lado: f32, progresso: Option<f32>) {
    let raio = lado * icone::RAIO;
    let meia = lado * icone::MEIA_ESPESSURA;
    let no_anel = |volta: f32| centro + raio * vec2((volta * TAU).sin(), -(volta * TAU).cos());
    let ponto = progresso.unwrap_or(icone::MARCADOR);
    let corte = icone::MEIO_CORTE;
    let trecho = |de: f32, ate: f32, forca: f32| {
        if ate <= de {
            return;
        }
        // Malha com borda transparente de um pixel: o egui so suaviza formas de cor unica.
        let passos = ((ate - de) * 220.0).ceil().max(2.0) as u32;
        let suave = 1.0 / p.pixels_per_point();
        let mut malha = Mesh::default();
        for i in 0..=passos {
            let volta = de + (ate - de) * i as f32 / passos as f32;
            let direcao = vec2((volta * TAU).sin(), -(volta * TAU).cos());
            let cor = cor_do_espectro(volta, forca);
            for (r, c) in [(raio - meia - suave / 2.0, Color32::TRANSPARENT), (raio - meia + suave / 2.0, cor), (raio + meia - suave / 2.0, cor), (raio + meia + suave / 2.0, Color32::TRANSPARENT)] {
                malha.colored_vertex(centro + direcao * r, c);
            }
            if i > 0 {
                let b = i * 4;
                for k in 0..3 {
                    malha.add_triangle(b - 4 + k, b - 3 + k, b + k);
                    malha.add_triangle(b - 3 + k, b + k, b + 1 + k);
                }
            }
        }
        // As pontas redondas vao por baixo: so a metade de fora aparece, sem emenda no degrade.
        for v in [de, ate] {
            p.circle_filled(no_anel(v), meia, cor_do_espectro(v, forca));
        }
        p.add(Shape::mesh(malha));
    };
    match progresso {
        None => trecho(ponto + corte, ponto + 1.0 - corte, 1.0),
        Some(_) => {
            // O comeco e o fim se encontram no topo: cada um cede lugar ao ponto quando ele passa por la.
            trecho(ponto + corte, 1.0 - (corte - ponto).max(0.0), 0.16);
            trecho((ponto + corte - 1.0).max(0.0), ponto - corte, 1.0);
        }
    }
    p.circle_filled(no_anel(ponto), lado * icone::PONTO, cor_do_espectro(ponto, 1.0));
}

/// Lista de etapas: concluidas, atual e por vir.
pub fn etapas(ui: &mut Ui, nomes: &[&str], atual: usize) {
    for (i, nome) in nomes.iter().enumerate() {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0), Sense::hover());
        let c = pos2(area.left() + 8.0, area.center().y);
        let p = ui.painter();
        let (f, cor) = match i.cmp(&atual) {
            std::cmp::Ordering::Less => {
                visto(p, c, 0.95, TEXTO_3);
                (fonte(13.5), TEXTO_3)
            }
            std::cmp::Ordering::Equal => {
                p.circle_filled(c, 4.0, cor_do_espectro(i as f32 / nomes.len() as f32, 1.0));
                (forte(13.5), TEXTO)
            }
            std::cmp::Ordering::Greater => {
                p.circle_filled(c, 2.0, LINHA_FORTE);
                (fonte(13.5), TEXTO_3)
            }
        };
        p.text(pos2(area.left() + 26.0, area.center().y), Align2::LEFT_CENTER, *nome, f, cor);
    }
}

/// Enter aciona o botao principal, desde que nenhum outro controle esteja com o foco.
pub fn enter(ui: &Ui) -> bool {
    ui.ctx().memory(|m| m.focused().is_none()) && ui.input(|i| i.key_pressed(Key::Enter))
}
