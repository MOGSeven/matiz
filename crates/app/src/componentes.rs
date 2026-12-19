//! Controles do Matiz. Todos aceitam Tab, setas, Enter e Espaco, e mostram o foco quando ele vem do teclado.
use crate::bateria::{self, Faixa};
use crate::icones::{self, Icone};
use crate::luz;
use crate::tema::{self, destaque, forte, fonte, tingir};
use eframe::egui::epaint::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FocusDirection, FontId, Galley, Id, Key, Layout, Margin, Mesh, Painter, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, Role};
use matiz_nucleo::{Bateria, Cor, EstadoBateria};
use std::sync::Arc;

/// Texto de uma linha, cortado com reticencias quando nao cabe.
pub fn cortar(p: &Painter, texto: &str, f: FontId, cor: Color32, largura: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_format(texto.to_owned(), TextFormat::simple(f, cor));
    job.wrap = TextWrapping { max_width: largura.max(1.0), max_rows: 1, break_anywhere: true, ..Default::default() };
    job.break_on_newline = false;
    p.layout_job(job)
}

/// Escreve dentro de `r`, centralizado na vertical. Devolve a largura usada.
pub fn escrever(p: &Painter, r: Rect, alinhar: Align, texto: &str, f: FontId, cor: Color32) -> f32 {
    let g = cortar(p, texto, f, cor, r.width());
    let tamanho = g.size();
    let x = match alinhar {
        Align::Min => r.left(),
        Align::Center => r.center().x - tamanho.x / 2.0,
        Align::Max => r.right() - tamanho.x,
    };
    p.galley(pos2(x, r.center().y - tamanho.y / 2.0), g, cor);
    tamanho.x
}

/// Rotulo que ocupa a largura disponivel e mostra o texto inteiro ao passar o mouse quando foi cortado.
pub fn rotulo(ui: &mut Ui, texto: &str, f: FontId, cor: Color32) -> Response {
    let g = cortar(ui.painter(), texto, f, cor, ui.available_width());
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    let cortado = g.elided;
    ui.painter().galley(r.min, g, cor);
    if cortado { resp.on_hover_text(texto) } else { resp }
}

pub fn paragrafo(ui: &mut Ui, texto: &str, tamanho: f32, cor: Color32) -> Response {
    ui.add(egui::Label::new(egui::RichText::new(texto).font(fonte(tamanho)).color(cor)).wrap())
}

/// Texto curto que ocupa so o proprio tamanho, para linhas com mais coisas.
pub fn rotulo_curto(ui: &mut Ui, texto: &str, cor: Color32) {
    ui.label(egui::RichText::new(texto).font(fonte(12.5)).color(cor));
}

pub fn secao(ui: &mut Ui, texto: &str) {
    rotulo(ui, texto, forte(14.0), tema::TEXTO);
}

/// Foco vindo do teclado. Um clique tambem foca o controle, mas ai o anel so atrapalharia.
fn foco_de_teclado(r: &Response) -> bool {
    r.has_focus() && !matches!(r.focused_via(), None | Some(FocusDirection::None))
}

pub fn anel_de_foco(ui: &Ui, r: &Response, area: Rect, raio: u8) {
    if foco_de_teclado(r) {
        let p = ui.painter().with_clip_rect(ui.clip_rect().expand(4.0));
        p.rect_stroke(area.expand(2.5), CornerRadius::same(raio.saturating_add(3)), Stroke::new(1.6, tema::TEXTO), StrokeKind::Middle);
        r.scroll_to_me(None);
    }
}

fn animar(ui: &Ui, id: Id, ligado: bool) -> f32 {
    ui.ctx().animate_bool_with_time(id, ligado, ui.style().animation_time)
}

fn realce(ui: &Ui, r: &Response) -> f32 {
    animar(ui, r.id.with("realce"), r.hovered() || foco_de_teclado(r))
}

pub fn alavanca(ui: &mut Ui, valor: &mut bool, nome: &str) -> Response {
    alavanca_de(ui, valor, nome, vec2(38.0, 22.0))
}

pub fn alavanca_de(ui: &mut Ui, valor: &mut bool, nome: &str, tamanho: Vec2) -> Response {
    let (r, mut resp) = ui.allocate_exact_size(tamanho, Sense::click());
    if resp.clicked() {
        *valor = !*valor;
        resp.mark_changed();
    }
    let ativo = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::Switch, ativo, *valor, nome));
    let t = animar(ui, resp.id, *valor);
    let d = destaque(ui);
    let raio = r.height() / 2.0;
    let h = realce(ui, &resp);
    let trilho = tingir(tingir(tema::CONTROLE_ALTO, tema::LINHA_FORTE, h), d.cor, t);
    ui.painter().rect_filled(r, CornerRadius::same(raio as u8), trilho);
    if t < 0.5 {
        ui.painter().rect_stroke(r, CornerRadius::same(raio as u8), Stroke::new(1.0, tema::TEXTO_3.gamma_multiply(0.7)), StrokeKind::Inside);
    }
    let folga = r.height() * 0.16;
    let x = egui::lerp(r.left() + raio..=r.right() - raio, t);
    ui.painter().circle_filled(pos2(x, r.center().y), raio - folga, tingir(tema::TEXTO_2, d.sobre, t));
    anel_de_foco(ui, &resp, r, raio as u8);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Estilo {
    /// A acao principal da tela.
    Principal,
    Normal,
    /// So texto, para acoes secundarias.
    Discreto,
    Perigo,
}

pub struct Botao<'a> {
    texto: &'a str,
    icone: Option<Icone>,
    estilo: Estilo,
    altura: f32,
    largura: Option<f32>,
}

impl<'a> Botao<'a> {
    pub fn novo(texto: &'a str) -> Self {
        Self { texto, icone: None, estilo: Estilo::Normal, altura: 32.0, largura: None }
    }

    pub fn icone(mut self, i: Icone) -> Self {
        self.icone = Some(i);
        self
    }

    pub fn estilo(mut self, e: Estilo) -> Self {
        self.estilo = e;
        self
    }

    pub fn largura(mut self, l: f32) -> Self {
        self.largura = Some(l);
        self
    }

    pub fn mostrar(self, ui: &mut Ui) -> Response {
        let d = destaque(ui);
        let cor_texto = match self.estilo {
            Estilo::Principal => d.sobre,
            Estilo::Normal => tema::TEXTO,
            Estilo::Discreto => tema::TEXTO_2,
            Estilo::Perigo => tema::ERRO,
        };
        let f = if self.estilo == Estilo::Principal { forte(13.5) } else { fonte(13.5) };
        let parte_icone = if self.icone.is_some() { if self.texto.is_empty() { 18.0 } else { 24.0 } } else { 0.0 };
        let folga = if self.texto.is_empty() { 7.0 } else if self.estilo == Estilo::Discreto { 8.0 } else { 14.0 };
        let max = self.largura.unwrap_or(f32::INFINITY).min(ui.available_width()) - 2.0 * folga - parte_icone;
        let g = cortar(ui.painter(), self.texto, f, cor_texto, max);
        let conteudo = g.size().x + parte_icone;
        let largura = self.largura.unwrap_or(conteudo + 2.0 * folga);
        let (r, resp) = ui.allocate_exact_size(vec2(largura, self.altura), Sense::click());
        let ativo = ui.is_enabled();
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, ativo, self.texto));
        let h = realce(ui, &resp);
        let aperto = if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 };
        let p = ui.painter();
        let raio = CornerRadius::same(tema::RAIO_CONTROLE);
        match self.estilo {
            Estilo::Principal => {
                p.rect_filled(r, raio, tingir(tingir(d.cor, Color32::WHITE, 0.16 * h), Color32::BLACK, 0.12 * aperto));
            }
            Estilo::Normal | Estilo::Perigo => {
                p.rect_filled(r, raio, tingir(tingir(tema::CONTROLE, tema::CONTROLE_ALTO, h), Color32::BLACK, 0.2 * aperto));
                p.rect_stroke(r, raio, Stroke::new(1.0, tingir(tema::LINHA_FORTE, tema::TEXTO_3, 0.4 * h)), StrokeKind::Inside);
            }
            Estilo::Discreto => {
                p.rect_filled(r, raio, tema::CONTROLE.gamma_multiply(h));
            }
        }
        let mut x = r.center().x - conteudo / 2.0;
        let cor_texto = if self.estilo == Estilo::Discreto { tingir(cor_texto, tema::TEXTO, h) } else { cor_texto };
        if let Some(i) = self.icone {
            icones::desenhar(p, i, pos2(x + 9.0, r.center().y), 18.0, cor_texto);
            x += parte_icone;
        }
        p.galley_with_override_text_color(pos2(x, r.center().y - g.size().y / 2.0), g, cor_texto);
        anel_de_foco(ui, &resp, r, tema::RAIO_CONTROLE);
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }
}

pub fn botao(ui: &mut Ui, texto: &str) -> Response {
    Botao::novo(texto).mostrar(ui)
}

pub fn botao_icone(ui: &mut Ui, icone: Icone, dica: &str) -> Response {
    let r = Botao::novo("").icone(icone).estilo(Estilo::Discreto).mostrar(ui);
    let ativo = ui.is_enabled();
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ativo, dica));
    r.on_hover_text(dica)
}

/// Controle deslizante de 0 a 1 com rotulo e valor. Setas andam 1%, Page Up e Page Down 10%, duplo clique volta ao padrao.
pub fn deslizante(ui: &mut Ui, nome: &str, valor: &mut f32, padrao: f32, texto_do_valor: &str) -> Response {
    deslizante_colorido(ui, nome, valor, padrao, texto_do_valor, None)
}

pub fn deslizante_colorido(ui: &mut Ui, nome: &str, valor: &mut f32, padrao: f32, texto_do_valor: &str, cor: Option<Color32>) -> Response {
    const PUXADOR: f32 = 7.5;
    let largura = ui.available_width();
    let (r, mut resp) = ui.allocate_exact_size(vec2(largura, 42.0), Sense::click_and_drag());
    let antes = *valor;
    let trilho = Rect::from_min_max(pos2(r.left(), r.bottom() - 13.0), pos2(r.right(), r.bottom() - 9.0));
    // O puxador para rente as pontas do trilho, sem sair dele.
    let curso = trilho.x_range().shrink(PUXADOR);
    if let Some(p) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
            *valor = ((p.x - curso.min) / curso.span()).clamp(0.0, 1.0);
        }
    }
    if resp.double_clicked() {
        *valor = padrao;
    }
    if resp.has_focus() {
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
        let passo = ui.input(|i| {
            let n = |k| i.num_presses(k) as f32;
            n(Key::ArrowRight) - n(Key::ArrowLeft) + 10.0 * (n(Key::PageUp) - n(Key::PageDown))
        });
        if passo != 0.0 {
            *valor = ((*valor * 100.0).round() / 100.0 + passo * 0.01).clamp(0.0, 1.0);
        }
    }
    if *valor != antes {
        resp.mark_changed();
    }
    let (ativo, v) = (ui.is_enabled(), *valor as f64);
    resp.widget_info(|| WidgetInfo::slider(ativo, v, nome));
    let h = animar(ui, resp.id.with("realce"), resp.hovered() || resp.dragged() || foco_de_teclado(&resp));
    let cor = cor.unwrap_or(destaque(ui).cor);
    let p = ui.painter();
    let linha = Rect::from_min_size(r.min, vec2(r.width(), 18.0));
    let usado = escrever(p, linha, Align::Max, texto_do_valor, fonte(12.5), tema::TEXTO_2);
    escrever(p, linha.with_max_x(linha.right() - usado - 8.0), Align::Min, nome, fonte(13.0), tema::TEXTO);
    let raio = CornerRadius::same(2);
    p.rect_filled(trilho, raio, tema::CONTROLE_ALTO);
    let x = egui::lerp(curso.min..=curso.max, *valor);
    p.rect_filled(trilho.with_max_x(x), raio, cor);
    let c = pos2(x, trilho.center().y);
    p.circle_filled(c, PUXADOR - 1.0 + h, tema::TEXTO);
    p.circle_filled(c, 2.5 + 0.5 * h, tema::FUNDO);
    anel_de_foco(ui, &resp, r.expand2(vec2(2.0, 0.0)), tema::RAIO_CONTROLE);
    resp.on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal)
}

/// Escolha entre poucas opcoes sempre visiveis.
pub fn segmentos<T: PartialEq + Copy>(ui: &mut Ui, sal: &str, atual: &mut T, opcoes: &[(T, &str)]) -> bool {
    let (total, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    let id = ui.scope_id().with(sal);
    let d = destaque(ui);
    ui.painter().rect_filled(total, CornerRadius::same(tema::RAIO_CONTROLE + 1), tema::POCO);
    let passo = (total.width() - 4.0) / opcoes.len().max(1) as f32;
    let celula = |i: f32| Rect::from_min_size(total.min + vec2(2.0 + i * passo, 2.0), vec2(passo, 28.0));
    let escolhido = opcoes.iter().position(|o| o.0 == *atual);
    if let Some(i) = escolhido {
        let onde = ui.ctx().animate_value_with_time(id.with("onde"), i as f32, ui.style().animation_time);
        let r = celula(onde);
        ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO_CONTROLE), tema::CONTROLE_ALTO);
        let marca = Rect::from_center_size(pos2(r.center().x, r.bottom() - 2.0), vec2(16.0, 2.0));
        ui.painter().rect_filled(marca, CornerRadius::same(1), d.cor);
    }
    let mut mudou = false;
    for (i, (valor, nome)) in opcoes.iter().enumerate() {
        let r = celula(i as f32);
        let resp = ui.interact(r, id.with(i), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let (sel, ativo) = (escolhido == Some(i), ui.is_enabled());
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ativo, sel, *nome));
        let cor = if sel { tema::TEXTO } else { tingir(tema::TEXTO_3, tema::TEXTO, realce(ui, &resp)) };
        escrever(ui.painter(), r.shrink2(vec2(6.0, 0.0)), Align::Center, nome, if sel { forte(12.5) } else { fonte(12.5) }, cor);
        anel_de_foco(ui, &resp, r.shrink(2.0), 4);
        if resp.clicked() && !sel {
            *atual = *valor;
            mudou = true;
        }
    }
    mudou
}

/// Lista suspensa. `pintar` desenha a amostra opcional a esquerda de cada item.
pub fn lista<T: PartialEq + Clone>(ui: &mut Ui, sal: &str, nome: &str, atual: &mut T, opcoes: &[(T, String)]) -> bool {
    let texto = opcoes.iter().find(|o| o.0 == *atual).map_or("Escolha", |o| o.1.as_str());
    let (r, resp) = ui.push_id(sal, |ui| ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click())).inner;
    let ativo = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::labeled(Role::ComboBox, ativo, format!("{nome}: {texto}")));
    let h = realce(ui, &resp);
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(tema::RAIO_CONTROLE), tingir(tema::CONTROLE, tema::CONTROLE_ALTO, h));
    p.rect_stroke(r, CornerRadius::same(tema::RAIO_CONTROLE), Stroke::new(1.0, tema::LINHA_FORTE), StrokeKind::Inside);
    escrever(p, r.shrink2(vec2(12.0, 0.0)).with_max_x(r.right() - 32.0), Align::Min, texto, fonte(13.5), tema::TEXTO);
    icones::desenhar(p, Icone::Baixo, pos2(r.right() - 17.0, r.center().y), 16.0, tema::TEXTO_2);
    anel_de_foco(ui, &resp, r, tema::RAIO_CONTROLE);
    let mut mudou = false;
    egui::Popup::menu(&resp).width(r.width()).gap(4.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        egui::ScrollArea::vertical().max_height(456.0).show(ui, |ui| {
            for (valor, rotulo) in opcoes {
                if item_de_menu(ui, rotulo, valor == atual).clicked() {
                    mudou = valor != atual;
                    *atual = valor.clone();
                }
            }
        });
    });
    resp.on_hover_cursor(CursorIcon::PointingHand);
    mudou
}

/// Opcao de escolha unica com explicacao, para quando o nome sozinho nao basta.
pub fn opcao(ui: &mut Ui, escolhida: bool, nome: &str, texto: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let ativo = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ativo, escolhida, format!("{nome}. {texto}")));
    let (h, d, p) = (realce(ui, &resp), destaque(ui), ui.painter());
    p.rect_filled(r, CornerRadius::same(tema::RAIO), if escolhida { tema::CONTROLE } else { tingir(tema::SUPERFICIE, tema::CONTROLE, 0.6 * h) });
    let borda = if escolhida { Stroke::new(1.5, d.cor) } else { Stroke::new(1.0, tema::LINHA) };
    p.rect_stroke(r, CornerRadius::same(tema::RAIO), borda, StrokeKind::Inside);
    let c = pos2(r.left() + 22.0, r.center().y);
    p.circle_stroke(c, 8.0, Stroke::new(1.5, if escolhida { d.cor } else { tema::TEXTO_3 }));
    if escolhida {
        p.circle_filled(c, 4.2, d.cor);
    }
    let t = Rect::from_min_max(pos2(r.left() + 44.0, r.top() + 8.0), pos2(r.right() - 12.0, r.bottom() - 8.0));
    escrever(p, t.with_max_y(t.center().y), Align::Min, nome, forte(13.0), tema::TEXTO);
    escrever(p, t.with_min_y(t.center().y), Align::Min, texto, fonte(12.0), tema::TEXTO_2);
    anel_de_foco(ui, &resp, r, tema::RAIO);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Resposta de um clique a uma pergunta sobre cores: as amostras e o texto. `marcada` quando se pode escolher mais de uma.
pub fn resposta(ui: &mut Ui, largura: f32, cores: &[Cor], texto: &str, marcada: Option<bool>) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(largura, 112.0), Sense::click());
    let (ativo, sel) = (ui.is_enabled(), marcada == Some(true));
    resp.widget_info(|| match marcada {
        Some(sel) => WidgetInfo::selected(Role::CheckBox, ativo, sel, texto),
        None => WidgetInfo::labeled(Role::Button, ativo, texto),
    });
    let (h, p) = (realce(ui, &resp), ui.painter());
    p.rect_filled(r, CornerRadius::same(tema::RAIO), tingir(tema::CONTROLE, tema::CONTROLE_ALTO, if sel { 1.0 } else { h }));
    let borda = if sel { Stroke::new(1.8, tema::TEXTO) } else { Stroke::new(1.0, tingir(tema::LINHA_FORTE, tema::TEXTO_3, 0.5 * h)) };
    p.rect_stroke(r, CornerRadius::same(tema::RAIO), borda, StrokeKind::Inside);
    let bola = if cores.len() > 3 { 14.0 } else { 17.0 };
    let passo = bola * 2.0 + 7.0;
    let meio = r.top() + 44.0;
    for (i, c) in cores.iter().enumerate() {
        let x = r.center().x + (i as f32 - (cores.len() as f32 - 1.0) / 2.0) * passo;
        p.circle(pos2(x, meio), bola, luz::cor32(*c), Stroke::new(1.0, Color32::from_white_alpha(60)));
    }
    if cores.is_empty() {
        p.circle_stroke(pos2(r.center().x, meio), bola, Stroke::new(1.5, tema::TEXTO_3));
        p.line_segment([pos2(r.center().x - 12.0, meio + 12.0), pos2(r.center().x + 12.0, meio - 12.0)], Stroke::new(1.5, tema::TEXTO_3));
    }
    if sel {
        let c = r.right_top() + vec2(-15.0, 15.0);
        icones::desenhar(p, Icone::Confere, c, 15.0, tema::TEXTO);
    }
    escrever(p, Rect::from_min_max(pos2(r.left() + 8.0, r.top() + 76.0), pos2(r.right() - 8.0, r.bottom() - 12.0)), Align::Center, texto, fonte(13.0), tema::TEXTO);
    anel_de_foco(ui, &resp, r, tema::RAIO);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Caixa de marcar com texto que quebra de linha; o texto tambem marca.
pub fn caixa_de_marcar(ui: &mut Ui, valor: &mut bool, texto: &str) -> Response {
    let g = ui.painter().layout(texto.to_owned(), fonte(13.0), tema::TEXTO, ui.available_width() - 32.0);
    let (r, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y.max(20.0)), Sense::click());
    if resp.clicked() {
        *valor = !*valor;
        resp.mark_changed();
    }
    let ativo = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ativo, *valor, texto));
    let (h, d, p) = (realce(ui, &resp), destaque(ui), ui.painter());
    let c = Rect::from_min_size(r.min + vec2(0.0, 0.5), vec2(19.0, 19.0));
    p.rect(c, CornerRadius::same(4), if *valor { d.cor } else { tingir(tema::CONTROLE, tema::CONTROLE_ALTO, h) }, Stroke::new(1.0, if *valor { d.cor } else { tema::TEXTO_3 }), StrokeKind::Inside);
    if *valor {
        icones::desenhar(p, Icone::Confere, c.center(), 16.0, d.sobre);
    }
    p.galley(pos2(r.left() + 30.0, r.top() + if g.rows.len() == 1 { 1.5 } else { 0.0 }), g, tema::TEXTO);
    anel_de_foco(ui, &resp, r, 4);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Numero inteiro com botoes de mais e menos. So muda ao confirmar a digitacao.
pub fn contador(ui: &mut Ui, nome: &str, valor: &mut u16, (min, max): (u16, u16), dica: &str) -> bool {
    let antes = *valor;
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::left_to_right(Align::Center), |ui| {
        let rotulo = ui.label(egui::RichText::new(nome).size(13.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mais = ui.add_enabled_ui(antes < max, |ui| botao_icone(ui, Icone::Mais, "Um a mais").clicked()).inner;
            let r = ui.add_sized([54.0, 30.0], egui::DragValue::new(valor).range(min..=max).speed(0.25).update_while_editing(false)).labelled_by(rotulo.id);
            let menos = ui.add_enabled_ui(antes > min, |ui| botao_icone(ui, Icone::Menos, "Um a menos").clicked()).inner;
            if !dica.is_empty() {
                r.on_hover_text(dica);
            }
            if mais {
                *valor = antes.saturating_add(1);
            }
            if menos {
                *valor = antes.saturating_sub(1);
            }
            *valor = (*valor).clamp(min, max);
        });
    });
    *valor != antes
}

/// Opcoes em fichas que quebram de linha; para listas curtas de nomes com tamanhos diferentes.
pub fn pilulas<T: PartialEq + Copy>(ui: &mut Ui, sal: &str, atual: &mut T, opcoes: &[(T, &str)]) -> bool {
    let id = ui.scope_id().with(sal);
    let mut mudou = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (i, (valor, nome)) in opcoes.iter().enumerate() {
            let sel = valor == atual;
            let g = ui.painter().layout_no_wrap((*nome).to_owned(), if sel { forte(12.5) } else { fonte(12.5) }, tema::TEXTO);
            let (_, r) = ui.allocate_space(vec2(g.size().x + 22.0, 30.0));
            let resp = ui.interact(r, id.with(i), Sense::click());
            let ativo = ui.is_enabled();
            resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, ativo, sel, *nome));
            let h = realce(ui, &resp);
            let p = ui.painter();
            p.rect_filled(r, CornerRadius::same(15), if sel { tema::CONTROLE_ALTO } else { tingir(tema::SUPERFICIE, tema::CONTROLE, h) });
            let borda = if sel { Stroke::new(1.5, destaque(ui).cor) } else { Stroke::new(1.0, tema::LINHA) };
            p.rect_stroke(r, CornerRadius::same(15), borda, StrokeKind::Inside);
            p.galley_with_override_text_color(r.center() - g.size() / 2.0, g, if sel { tema::TEXTO } else { tingir(tema::TEXTO_2, tema::TEXTO, h) });
            anel_de_foco(ui, &resp, r, 15);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !sel {
                *atual = *valor;
                mudou = true;
            }
        }
    });
    mudou
}

pub fn item_com_icone(ui: &mut Ui, icone: Icone, texto: &str, perigo: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let ativo = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::labeled(Role::MenuItem, ativo, texto));
    let cor = if perigo { tema::ERRO } else { tema::TEXTO };
    ui.painter().rect_filled(r, CornerRadius::same(4), tema::CONTROLE_ALTO.gamma_multiply(realce(ui, &resp)));
    icones::desenhar(ui.painter(), icone, pos2(r.left() + 19.0, r.center().y), 16.0, if perigo { cor } else { tema::TEXTO_2 });
    escrever(ui.painter(), r.with_min_x(r.left() + 36.0), Align::Min, texto, fonte(13.0), cor);
    anel_de_foco(ui, &resp, r.shrink(2.0), 3);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn item_de_menu(ui: &mut Ui, texto: &str, escolhido: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let ativo = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::Button, ativo, escolhido, texto));
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(4), tema::CONTROLE_ALTO.gamma_multiply(realce(ui, &resp)));
    escrever(p, r.shrink2(vec2(10.0, 0.0)).with_max_x(r.right() - 28.0), Align::Min, texto, if escolhido { forte(13.0) } else { fonte(13.0) }, tema::TEXTO);
    if escolhido {
        icones::desenhar(p, Icone::Confere, pos2(r.right() - 15.0, r.center().y), 15.0, destaque(ui).cor);
    }
    anel_de_foco(ui, &resp, r.shrink(2.0), 3);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn cartao<R>(ui: &mut Ui, conteudo: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(tema::SUPERFICIE)
        .corner_radius(tema::RAIO)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            conteudo(ui)
        })
        .inner
}

/// Titulo e explicacao a esquerda, controle a direita.
pub fn linha_de_ajuste(ui: &mut Ui, titulo: &str, explicacao: &str, largura_controle: f32, controle: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let texto = (ui.available_width() - largura_controle - 20.0).max(80.0);
        ui.allocate_ui_with_layout(vec2(texto, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(texto);
            ui.spacing_mut().item_spacing.y = 3.0;
            rotulo(ui, titulo, fonte(13.5), tema::TEXTO);
            if !explicacao.is_empty() {
                paragrafo(ui, explicacao, 12.0, tema::TEXTO_3);
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), controle);
    });
}

pub fn divisoria(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::ZERO, tema::LINHA);
}

/// Etiqueta curta. Devolve o retangulo para quem precisar alinhar.
pub fn selo(p: &Painter, canto: egui::Pos2, texto: &str, cor: Color32) -> Rect {
    let g = p.layout_no_wrap(texto.to_owned(), fonte(11.0), cor);
    let r = Rect::from_min_size(canto, g.size() + vec2(12.0, 4.0));
    p.rect_filled(r, CornerRadius::same(4), tingir(tema::SUPERFICIE, cor, 0.13));
    p.galley(r.min + vec2(6.0, 2.0), g, cor);
    r
}

pub fn campo(ui: &mut Ui, sal: &str, texto: &mut String, dica: &str, max: usize) -> Response {
    let id = ui.scope_id().with(sal);
    let focado = ui.memory(|m| m.has_focus(id));
    let borda = if focado { destaque(ui).cor } else { tema::LINHA_FORTE };
    egui::Frame::new()
        .fill(tema::POCO)
        .stroke(Stroke::new(1.0, borda))
        .corner_radius(tema::RAIO_CONTROLE)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            let edicao = egui::TextEdit::singleline(texto).id(id).char_limit(max).frame(egui::Frame::NONE).margin(Margin::ZERO).font(fonte(13.5)).desired_width(ui.available_width());
            ui.add(edicao.hint_text(egui::RichText::new(dica).color(tema::TEXTO_3)))
        })
        .inner
}

/// Amostra da paleta em uma pilula, com transicao suave entre as cores. Sem cores, mostra o arco-iris.
pub fn amostra(p: &Painter, r: Rect, cores: &[Cor]) {
    let raio = r.height() / 2.0;
    let iris: Vec<Cor>;
    let cores = if cores.is_empty() {
        iris = (0..=6).map(|i| Cor::de_hsv(i as f32 / 6.0, 0.85, 1.0)).collect();
        &iris
    } else {
        cores
    };
    let cor_em = |t: f32| {
        let pos = t.clamp(0.0, 1.0) * (cores.len() - 1) as f32;
        let k = pos as usize;
        luz::cor32(cores[k].misturar(cores[(k + 1).min(cores.len() - 1)], pos.fract()))
    };
    if cores.len() == 1 {
        p.rect_filled(r, CornerRadius::same(raio as u8), luz::cor32(cores[0]));
    } else {
        let mut m = Mesh::default();
        let dentro = r.shrink2(vec2(raio, 0.0));
        p.circle_filled(pos2(dentro.left(), r.center().y), raio, cor_em(0.0));
        p.circle_filled(pos2(dentro.right(), r.center().y), raio, cor_em(1.0));
        let passos = (cores.len() - 1) * 4;
        for i in 0..=passos {
            let t = i as f32 / passos as f32;
            let x = egui::lerp(dentro.left()..=dentro.right(), t);
            m.colored_vertex(pos2(x, r.top()), cor_em(t));
            m.colored_vertex(pos2(x, r.bottom()), cor_em(t));
            if i > 0 {
                let n = m.vertices.len() as u32;
                m.add_triangle(n - 4, n - 3, n - 2);
                m.add_triangle(n - 2, n - 3, n - 1);
            }
        }
        p.add(Shape::mesh(m));
    }
    p.rect_stroke(r, CornerRadius::same(raio as u8), Stroke::new(1.0, Color32::from_white_alpha(28)), StrokeKind::Inside);
}

/// Faixa de aviso dentro de uma secao.
pub fn nota(ui: &mut Ui, icone: Icone, cor: Color32, texto: &str) {
    egui::Frame::new().fill(tingir(tema::SUPERFICIE, cor, 0.09)).corner_radius(tema::RAIO_CONTROLE).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icones::desenhar(ui.painter(), icone, r.center(), 17.0, cor);
            paragrafo(ui, texto, 12.5, tema::TEXTO_2);
        });
    });
}

/// Pilha deitada, igual a do menu da bandeja.
fn pilha(p: &Painter, r: Rect, nivel: Option<u8>, carga: Color32, carregando: bool, fundo: Color32) {
    let s = r.height() / 13.0;
    let corpo = r.with_max_x(r.right() - 2.6 * s);
    let canto = |v: f32| CornerRadius::same((v * s).round() as u8);
    p.rect_stroke(corpo, canto(3.6), Stroke::new(1.3 * s, tema::TEXTO_3), StrokeKind::Inside);
    p.rect_filled(Rect::from_min_max(pos2(corpo.right() + 0.9 * s, r.top() + r.height() * 0.31), pos2(r.right(), r.bottom() - r.height() * 0.31)), canto(0.8), tema::TEXTO_3);
    if let Some(n) = nivel {
        let dentro = corpo.shrink(2.5 * s);
        p.rect_filled(dentro.with_max_x(dentro.left() + (dentro.width() * n.min(100) as f32 / 100.0).max(1.6 * s)), canto(1.6), carga);
    }
    if carregando {
        icones::raio_de_carga(p, corpo.center(), r.height() * 1.15, tema::TEXTO, fundo);
    }
}

/// Porcentagem e pilha encostadas a direita de `r`. Devolve quanto ocupou.
pub fn medidor_de_bateria(p: &Painter, r: Rect, b: &Bateria, nivel_fraco: u8, fundo: Color32) -> f32 {
    let faixa = bateria::faixa(b, nivel_fraco);
    let cor = match faixa {
        Faixa::Boa => tema::BOM,
        Faixa::Fraca => tema::AVISO,
        Faixa::Critica => tema::CRITICO,
        Faixa::Apagada => tema::TEXTO_3,
    };
    let caixa = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(32.0, 15.0));
    pilha(p, caixa, b.nivel.filter(|_| faixa != Faixa::Apagada), cor, b.estado == EstadoBateria::Carregando, fundo);
    match bateria::texto_do_nivel(b) {
        Some(t) => 42.0 + escrever(p, r.with_max_x(caixa.left() - 10.0), Align::Max, &t, forte(14.0), tema::TEXTO),
        None => 32.0,
    }
}

/// Aviso com um caminho para resolver, como um link na mesma caixa.
pub fn nota_com_acao(ui: &mut Ui, icone: Icone, cor: Color32, texto: &str, acao: &str, dica: &str) -> bool {
    egui::Frame::new().fill(tingir(tema::SUPERFICIE, cor, 0.09)).corner_radius(tema::RAIO_CONTROLE).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icones::desenhar(ui.painter(), icone, r.center(), 17.0, cor);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                paragrafo(ui, texto, 12.5, tema::TEXTO_2);
                let g = ui.painter().layout_no_wrap(acao.to_owned(), forte(12.5), destaque(ui).cor);
                let (r, resp) = ui.allocate_exact_size(g.size() + vec2(0.0, 4.0), Sense::click());
                let ativo = ui.is_enabled();
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, ativo, acao));
                let cor = tingir(destaque(ui).cor, Color32::WHITE, 0.35 * realce(ui, &resp));
                if resp.hovered() {
                    ui.painter().hline(r.x_range(), r.bottom() - 2.0, Stroke::new(1.0, cor));
                }
                ui.painter().galley_with_override_text_color(r.min, g, cor);
                anel_de_foco(ui, &resp, r, 2);
                resp.on_hover_text(dica).on_hover_cursor(CursorIcon::PointingHand).clicked()
            })
            .inner
        })
        .inner
    })
    .inner
}

pub fn porcento(v: f32) -> String {
    format!("{}%", (v * 100.0).round() as i32)
}

pub fn texto_central(p: &Painter, r: Rect, texto: &str, f: FontId, cor: Color32) {
    p.text(r.center(), Align2::CENTER_CENTER, texto, f, cor);
}