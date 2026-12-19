//! Seletor de cor: anel de matiz com o quadrado de saturacao e brilho dentro, campo hexadecimal e cores recentes.
use crate::componentes::{self, anel_de_foco};
use crate::luz::cor32;
use crate::tema;
use eframe::egui::{self, pos2, vec2, Color32, ColorImage, CornerRadius, CursorIcon, EventFilter, Id, Key, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, WidgetInfo, Role};
use matiz_nucleo::Cor;
use std::f32::consts::TAU;

const ESPESSURA: f32 = 16.0;
const MAX_RECENTES: usize = 9;

#[derive(Clone)]
struct Memoria {
    cor: Cor,
    /// Guardado a parte: em preto ou cinza o tom se perderia na ida e volta para RGB.
    hsv: (f32, f32, f32),
    hex: String,
}

impl Memoria {
    fn de(cor: Cor) -> Self {
        Self { cor, hsv: cor.para_hsv(), hex: cor.hex() }
    }

    fn por_hsv(&mut self) {
        self.cor = Cor::de_hsv(self.hsv.0, self.hsv.1, self.hsv.2);
        self.hex = self.cor.hex();
    }
}

fn id_recentes() -> Id {
    Id::unique("cores recentes")
}

pub fn recentes(ctx: &egui::Context) -> Vec<Cor> {
    ctx.data(|d| d.get_temp(id_recentes())).unwrap_or_default()
}

pub fn lembrar(ctx: &egui::Context, cor: Cor) {
    let mut lista = recentes(ctx);
    incluir(&mut lista, cor);
    ctx.data_mut(|d| d.insert_temp(id_recentes(), lista));
}

fn incluir(lista: &mut Vec<Cor>, cor: Cor) {
    lista.retain(|c| *c != cor);
    lista.insert(0, cor);
    lista.truncate(MAX_RECENTES);
}

fn anel_de_matiz(ctx: &egui::Context) -> TextureHandle {
    let id = Id::unique("anel de matiz");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    const N: usize = 384;
    let (fora, dentro) = (N as f32 / 2.0 - 1.0, N as f32 / 2.0 - 1.0 - ESPESSURA / DIAMETRO * N as f32);
    let pixels = (0..N * N)
        .map(|i| {
            let (x, y) = ((i % N) as f32 + 0.5 - N as f32 / 2.0, (i / N) as f32 + 0.5 - N as f32 / 2.0);
            let r = x.hypot(y);
            let a = (fora - r + 0.5).clamp(0.0, 1.0) * (r - dentro + 0.5).clamp(0.0, 1.0);
            let c = Cor::de_hsv(x.atan2(-y) / TAU, 1.0, 1.0);
            Color32::from_rgba_unmultiplied(c.r, c.g, c.b, (a * 255.0) as u8)
        })
        .collect();
    let t = ctx.load_texture("anel", ColorImage::new([N, N], pixels), TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

const DIAMETRO: f32 = 196.0;

fn setas(ui: &Ui, r: &Response) -> (f32, f32) {
    if !r.has_focus() {
        return (0.0, 0.0);
    }
    ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    ui.input(|i| {
        let n = |k| i.num_presses(k) as f32;
        (n(Key::ArrowRight) - n(Key::ArrowLeft), n(Key::ArrowUp) - n(Key::ArrowDown))
    })
}

/// Devolve verdadeiro quando a cor mudou neste quadro.
pub fn mostrar(ui: &mut Ui, sal: &str, cor: &mut Cor) -> bool {
    let id = ui.scope_id().with(("seletor", sal));
    let mut m = ui.data(|d| d.get_temp::<Memoria>(id)).filter(|m| m.cor == *cor).unwrap_or_else(|| Memoria::de(*cor));
    let antes = m.cor;
    let mut terminou = false;

    let lado = DIAMETRO.min(ui.available_width());
    let (linha, _) = ui.allocate_exact_size(vec2(ui.available_width(), lado), Sense::hover());
    let anel = Rect::from_center_size(linha.center(), vec2(lado, lado));
    let centro = anel.center();
    let raio = lado / 2.0 - ESPESSURA / 2.0;

    let r_anel = ui.interact(anel, id.with("anel"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Crosshair);
    r_anel.widget_info(|| WidgetInfo::slider(true, (m.hsv.0 * 360.0) as f64, "Matiz"));
    let area = Rect::from_center_size(centro, egui::Vec2::splat((raio - ESPESSURA / 2.0 - 9.0) * std::f32::consts::SQRT_2));
    let r_area = ui.interact(area.expand(3.0), id.with("area"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Crosshair);
    r_area.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "Saturação e brilho"));

    if let Some(p) = r_anel.interact_pointer_pos().filter(|_| r_anel.is_pointer_button_down_on() || r_anel.dragged() || r_anel.clicked()) {
        let v = p - centro;
        m.hsv.0 = (v.x.atan2(-v.y) / TAU).rem_euclid(1.0);
        // Escolher um tom com a cor em cinza nao faria diferenca nenhuma na tela.
        if m.hsv.1 < 0.02 {
            m.hsv.1 = 1.0;
        }
        if m.hsv.2 < 0.02 {
            m.hsv.2 = 1.0;
        }
        m.por_hsv();
    }
    if let Some(p) = r_area.interact_pointer_pos().filter(|_| r_area.is_pointer_button_down_on() || r_area.dragged() || r_area.clicked()) {
        m.hsv.1 = ((p.x - area.left()) / area.width()).clamp(0.0, 1.0);
        m.hsv.2 = ((area.bottom() - p.y) / area.height()).clamp(0.0, 1.0);
        m.por_hsv();
    }
    let (h, v) = setas(ui, &r_anel);
    if h + v != 0.0 {
        m.hsv.0 = (m.hsv.0 + (h + v) / 120.0).rem_euclid(1.0);
        m.por_hsv();
        terminou = true;
    }
    let (s, v) = setas(ui, &r_area);
    if s != 0.0 || v != 0.0 {
        m.hsv.1 = (m.hsv.1 + s * 0.02).clamp(0.0, 1.0);
        m.hsv.2 = (m.hsv.2 + v * 0.02).clamp(0.0, 1.0);
        m.por_hsv();
        terminou = true;
    }
    terminou |= r_anel.drag_stopped() || r_area.drag_stopped() || r_anel.clicked() || r_area.clicked();

    let textura = anel_de_matiz(ui.ctx());
    let p = ui.painter();
    p.image(textura.id(), anel, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    pintar_area(ui, area, m.hsv.0);
    let a = m.hsv.0 * TAU;
    puxador(ui, centro + vec2(a.sin(), -a.cos()) * raio, ESPESSURA / 2.0 + 1.0, Cor::de_hsv(m.hsv.0, 1.0, 1.0));
    puxador(ui, pos2(egui::lerp(area.left()..=area.right(), m.hsv.1), egui::lerp(area.bottom()..=area.top(), m.hsv.2)), 7.0, m.cor);
    if r_anel.has_focus() {
        anel_de_foco(ui, &r_anel, anel, (lado / 2.0) as u8);
    }
    anel_de_foco(ui, &r_area, area, 3);

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO_CONTROLE), cor32(m.cor));
        ui.painter().rect_stroke(r, CornerRadius::same(tema::RAIO_CONTROLE), Stroke::new(1.0, Color32::from_white_alpha(36)), StrokeKind::Inside);
        ui.scope(|ui| {
            ui.set_max_width(112.0);
            let r = componentes::campo(ui, "hex", &mut m.hex, "#rrggbb", 7);
            if r.changed() {
                if let Some(c) = Cor::de_hex(&m.hex) {
                    let texto = std::mem::take(&mut m.hex);
                    m = Memoria { hex: texto, ..Memoria::de(c) };
                }
            }
            if r.lost_focus() {
                terminou |= Cor::de_hex(&m.hex).is_some();
                m.hex = m.cor.hex();
            }
        });
        ui.add_space(2.0);
        ui.label(egui::RichText::new(format!("{}  {}  {}", m.cor.r, m.cor.g, m.cor.b)).size(12.0).color(tema::TEXTO_3)).on_hover_text("Vermelho, verde e azul");
    });
    let lista = recentes(ui.ctx());
    if !lista.is_empty() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for c in lista {
                let r = bolinha(ui, c, 20.0, false).on_hover_text(c.hex());
                if r.clicked() {
                    m = Memoria::de(c);
                    terminou = true;
                }
            }
        });
    }

    let mudou = m.cor != antes;
    *cor = m.cor;
    if terminou {
        lembrar(ui.ctx(), m.cor);
    }
    ui.data_mut(|d| d.insert_temp(id, m));
    mudou
}

/// Amostra redonda clicavel.
pub fn bolinha(ui: &mut Ui, cor: Cor, lado: f32, escolhida: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(lado, lado), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::ColorWell, true, escolhida, cor.hex()));
    let p = ui.painter();
    p.circle_filled(r.center(), lado / 2.0 - 1.0, cor32(cor));
    let contorno = if resp.hovered() { Color32::from_white_alpha(150) } else { Color32::from_white_alpha(36) };
    p.circle_stroke(r.center(), lado / 2.0 - 1.0, Stroke::new(1.0, contorno));
    anel_de_foco(ui, &resp, r, (lado / 2.0) as u8);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn puxador(ui: &Ui, c: Pos2, raio: f32, cor: Cor) {
    let p = ui.painter();
    p.circle_filled(c, raio + 1.5, Color32::from_black_alpha(90));
    p.circle_filled(c, raio, Color32::WHITE);
    p.circle_filled(c, raio - 2.5, cor32(cor));
}

fn pintar_area(ui: &Ui, r: Rect, matiz: f32) {
    const N: u32 = 16;
    let mut m = Mesh::default();
    for j in 0..=N {
        for i in 0..=N {
            let (s, v) = (i as f32 / N as f32, 1.0 - j as f32 / N as f32);
            m.colored_vertex(r.min + vec2(s, 1.0 - v) * r.size(), cor32(Cor::de_hsv(matiz, s, v)));
        }
    }
    for j in 0..N {
        for i in 0..N {
            let a = j * (N + 1) + i;
            m.add_triangle(a, a + 1, a + N + 1);
            m.add_triangle(a + 1, a + N + 2, a + N + 1);
        }
    }
    ui.painter().add(Shape::mesh(m));
    ui.painter().rect_stroke(r, CornerRadius::same(2), Stroke::new(1.0, tema::LINHA_FORTE), StrokeKind::Outside);
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn recentes_sem_repetir_e_com_limite() {
        let mut l = Vec::new();
        for i in 0..20 {
            incluir(&mut l, Cor::nova(i, 0, 0));
        }
        assert_eq!(l.len(), MAX_RECENTES);
        incluir(&mut l, Cor::nova(15, 0, 0));
        assert_eq!((l[0], l.len()), (Cor::nova(15, 0, 0), MAX_RECENTES));
        assert_eq!(l.iter().filter(|c| c.r == 15).count(), 1);
    }
}