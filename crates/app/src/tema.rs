//! Cores, fontes e medidas. O unico destaque da interface e a cor das luzes do usuario.
use eframe::egui::epaint::text::{FontTweak, VariationCoords};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, TextStyle};
use matiz_nucleo::{efeitos, Cor, Iluminacao};
use std::sync::Arc;

pub const FUNDO: Color32 = Color32::from_rgb(14, 16, 19);
pub const TRILHO: Color32 = Color32::from_rgb(10, 12, 14);
/// Rebaixo: palco, campos de texto e trilhos de controle.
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
pub const BOM: Color32 = Color32::from_rgb(74, 203, 126);
pub const CRITICO: Color32 = Color32::from_rgb(255, 107, 94);
pub const NEUTRO: Color32 = Color32::from_rgb(201, 207, 214);

pub const RAIO: u8 = 8;
pub const RAIO_CONTROLE: u8 = 6;

pub fn fonte(t: f32) -> FontId {
    FontId::new(t, FontFamily::Proportional)
}

/// Peso 600 para rotulos e titulos de secao.
pub fn forte(t: f32) -> FontId {
    FontId::new(t, FontFamily::Name("forte".into()))
}

/// Desenho optico para tamanhos grandes.
pub fn titulo(t: f32) -> FontId {
    FontId::new(t, FontFamily::Name("titulo".into()))
}

fn ler(nome: &str) -> Option<Vec<u8>> {
    let pasta = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    std::fs::read(pasta.join("Fonts").join(nome)).ok()
}

/// Segoe UI Variable (Windows 11), Segoe UI (Windows 10) ou a fonte embutida do egui.
fn fontes() -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let reserva = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut por = |nome: &str, familia: FontFamily, dados: Option<FontData>| {
        let mut lista = Vec::new();
        if let Some(d) = dados {
            f.font_data.insert(nome.into(), Arc::new(d));
            lista.push(nome.to_string());
        }
        lista.extend(reserva.iter().cloned());
        f.families.insert(familia, lista);
    };
    let forte = FontFamily::Name("forte".into());
    let titulo = FontFamily::Name("titulo".into());
    if let Some(variavel) = ler("SegUIVar.ttf") {
        // Os tres pesos dividem os mesmos bytes do arquivo.
        let base = FontData::from_owned(variavel);
        let pesos = |peso: f32, optico: f32| {
            let coords = VariationCoords::new([("wght", peso), ("opsz", optico)]);
            Some(base.clone().tweak(FontTweak { coords, ..Default::default() }))
        };
        por("segoe", FontFamily::Proportional, pesos(400.0, 10.5));
        por("segoe-forte", forte, pesos(600.0, 10.5));
        por("segoe-titulo", titulo, pesos(600.0, 30.0));
    } else {
        let (normal, semi) = (ler("segoeui.ttf").map(FontData::from_owned), ler("seguisb.ttf").map(FontData::from_owned));
        por("segoe", FontFamily::Proportional, normal);
        por("segoe-forte", forte, semi.clone());
        por("segoe-titulo", titulo, semi);
    }
    f
}

pub fn instalar(ctx: &egui::Context, sem_animacao: bool) {
    ctx.set_fonts(fontes());
    ctx.set_theme(egui::Theme::Dark);
    ctx.options_mut(|o| o.zoom_with_keyboard = true);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.animation_time = if sem_animacao { 0.0 } else { 0.14 };
        s.text_styles = [
            (TextStyle::Small, fonte(12.0)),
            (TextStyle::Body, fonte(13.5)),
            (TextStyle::Button, fonte(13.5)),
            (TextStyle::Heading, titulo(24.0)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.window_margin = Margin::same(12);
        s.spacing.menu_margin = Margin::same(6);
        s.spacing.scroll.floating = true;
        s.spacing.scroll.bar_width = 8.0;
        s.spacing.scroll.floating_allocated_width = 0.0;
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.35;
        let v = &mut s.visuals;
        v.override_text_color = Some(TEXTO);
        v.panel_fill = FUNDO;
        v.window_fill = SUPERFICIE;
        v.window_stroke = Stroke::new(1.0, LINHA_FORTE);
        v.window_corner_radius = CornerRadius::same(RAIO);
        v.menu_corner_radius = CornerRadius::same(RAIO);
        v.extreme_bg_color = POCO;
        v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(120) };
        v.window_shadow = v.popup_shadow;
        v.disabled_alpha = 0.45;
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(RAIO_CONTROLE);
            w.bg_fill = CONTROLE_ALTO;
            w.weak_bg_fill = CONTROLE;
            w.bg_stroke = Stroke::new(1.0, LINHA);
            w.fg_stroke = Stroke::new(1.0, TEXTO_2);
        }
        v.widgets.active.fg_stroke.color = TEXTO;
        v.widgets.hovered.fg_stroke.color = TEXTO;
    });
    definir_destaque(ctx, Destaque::de(None));
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Destaque {
    pub cor: Color32,
    /// Texto e icones por cima da cor.
    pub sobre: Color32,
}

fn luminancia(c: Color32) -> f32 {
    let f = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
}

pub fn contraste(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminancia(a), luminancia(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

impl Destaque {
    /// Clareia a cor das luzes ate ela ser legivel sobre as superficies. Sem cor ou sem luz: cinza claro.
    pub fn de(cor: Option<Cor>) -> Self {
        let neutro = Self { cor: NEUTRO, sobre: FUNDO };
        let Some(c) = cor else { return neutro };
        let (h, s, v) = c.para_hsv();
        if v < 0.04 || s < 0.10 {
            return neutro;
        }
        // Luz fraca ainda tem tom: usa a cor cheia e so depois acerta a legibilidade.
        let cheia = Cor::de_hsv(h, s, v.max(0.92));
        let alvo = |t: f32| {
            let m = cheia.misturar(Cor::BRANCO, t);
            Color32::from_rgb(m.r, m.g, m.b)
        };
        let cor = (0..=20).map(|i| alvo(i as f32 / 20.0)).find(|c| contraste(*c, CONTROLE) >= 4.5).unwrap_or(NEUTRO);
        Self { cor, sobre: if contraste(FUNDO, cor) >= 4.5 { FUNDO } else { Color32::WHITE } }
    }
}

/// Cor que representa as luzes agora. Efeitos que passeiam por todos os tons giram bem devagar, para a interface nao piscar junto.
pub fn cor_das_luzes(ligado: bool, i: &Iluminacao, relogio: f64) -> Option<Cor> {
    if !ligado || i.brilho <= 0.0 {
        return None;
    }
    let p = efeitos::parametros(i.efeito);
    if p.cores_max == 0 {
        const VOLTA: f64 = 90.0;
        return Some(Cor::de_hsv(((relogio / VOLTA).rem_euclid(1.0) * 48.0).floor() as f32 / 48.0, 0.75, 1.0));
    }
    // A cor mais viva da paleta: o fundo escuro de um cometa nao representa as luzes.
    let peso = |c: &Cor| {
        let (_, s, v) = c.para_hsv();
        s * v + 0.2 * v
    };
    let usadas = &i.cores[..i.cores.len().min(p.cores_max)];
    let principal = i.cor_principal();
    if peso(&principal) > 0.35 {
        return Some(principal);
    }
    usadas.iter().copied().max_by(|a, b| peso(a).total_cmp(&peso(b)))
}

pub fn definir_destaque(ctx: &egui::Context, d: Destaque) {
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        let v = &mut s.visuals;
        v.selection.bg_fill = d.cor;
        v.selection.stroke = Stroke::new(1.0, d.sobre);
        v.hyperlink_color = d.cor;
        v.text_cursor.stroke.color = d.cor;
    });
}

pub fn destaque(ui: &egui::Ui) -> Destaque {
    let s = &ui.visuals().selection;
    Destaque { cor: s.bg_fill, sobre: s.stroke.color }
}

/// Mistura para fundos tingidos, sempre opaca, para o contraste ser previsivel.
pub fn tingir(base: Color32, cor: Color32, t: f32) -> Color32 {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(m(base.r(), cor.r()), m(base.g(), cor.g()), m(base.b(), cor.b()))
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::TipoEfeito;

    #[test]
    fn destaque_sempre_legivel() {
        for r in (0..=255).step_by(51) {
            for g in (0..=255).step_by(51) {
                for b in (0..=255).step_by(51) {
                    let d = Destaque::de(Some(Cor::nova(r as u8, g as u8, b as u8)));
                    assert!(contraste(d.cor, CONTROLE) >= 4.5, "{r} {g} {b}");
                    assert!(contraste(d.cor, d.sobre) >= 4.5, "{r} {g} {b}");
                }
            }
        }
        assert_eq!(Destaque::de(Some(Cor::PRETO)).cor, NEUTRO);
        assert_eq!(Destaque::de(Some(Cor::BRANCO)).cor, NEUTRO);
    }

    #[test]
    fn textos_passam_no_contraste_aa() {
        for fundo in [FUNDO, TRILHO, POCO, SUPERFICIE] {
            for texto in [TEXTO, TEXTO_2, TEXTO_3, AVISO, ERRO] {
                assert!(contraste(texto, fundo) >= 4.5, "{texto:?} em {fundo:?}: {}", contraste(texto, fundo));
            }
        }
        assert!(contraste(TEXTO_2, CONTROLE_ALTO) >= 4.5);
    }

    #[test]
    fn cor_das_luzes_ignora_fundo_escuro_e_apagado() {
        let cometa = Iluminacao { efeito: TipoEfeito::Cometa, cores: vec![Cor::nova(0, 0, 12), Cor::nova(0, 160, 255)], ..Default::default() };
        assert_eq!(cor_das_luzes(true, &cometa, 0.0), Some(Cor::nova(0, 160, 255)));
        assert_eq!(cor_das_luzes(false, &cometa, 0.0), None);
        let iris = Iluminacao { efeito: TipoEfeito::OndaArcoIris, ..Default::default() };
        assert_eq!(cor_das_luzes(true, &iris, 10.0), cor_das_luzes(true, &iris, 10.5), "gira devagar, em passos");
    }
}