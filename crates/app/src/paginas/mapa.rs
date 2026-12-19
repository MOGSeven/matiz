//! Mapa comum: onde cada dispositivo fica, para uma onda atravessar o PC na ordem certa.
use super::{apelido, cabecalho, no_desenho, vazio};
use crate::app::Nucleo;
use crate::componentes::{self, anel_de_foco, Botao, Estilo};
use crate::icones::Icone;
use crate::luz::cor32;
use crate::{previa, tema};
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, CursorIcon, EventFilter, Id, Key, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, Role};
use matiz_nucleo::efeitos::{self as motor, Ponto};
use matiz_nucleo::{Cor, Iluminacao, Posicao, TipoEfeito};

const MENOR: f32 = 0.04;
/// Distancia, em pontos da tela, em que uma borda gruda na vizinha.
const IMA: f32 = 7.0;

pub fn mostrar(ui: &mut Ui, n: &mut Nucleo) {
    let Some(e) = n.estado() else { return };
    let global = e.config.global.clone();
    // Cor fixa e efeitos uniformes nao mostram ordem nenhuma: ai a onda de teste ja vem ligada.
    let tem_desenho = motor::parametros(global.efeito).direcao;
    let mut teste = n.paginas.onda_de_teste.unwrap_or(!tem_desenho);
    let area = cabecalho(ui, "Mapa", "Arraste cada peça para o lugar dela na sua mesa. As ondas seguem este desenho.", 330.0, |ui| {
        if Botao::novo("Organizar").icone(Icone::Organizar).mostrar(ui).on_hover_text("Espalha tudo sem sobrepor: gabinete em cima, mesa embaixo").clicked() {
            organizar(n);
        }
        ui.add_space(8.0);
        if componentes::alavanca(ui, &mut teste, "Onda de teste").changed() {
            n.paginas.onda_de_teste = Some(teste);
        }
        ui.label(egui::RichText::new("Onda de teste").size(13.0).color(tema::TEXTO_2)).on_hover_text("Só aparece nesta tela; as luzes não mudam");
    });
    let quadro = area.with_max_y(area.bottom() - 62.0);
    let iluminacao = if teste { Iluminacao { efeito: TipoEfeito::OndaArcoIris, velocidade: 0.35, tamanho: 0.75, ..Default::default() } } else { global };

    ui.painter().rect_filled(quadro, CornerRadius::same(10), tema::POCO);
    if n.estado().is_none_or(|e| e.dispositivos.is_empty()) {
        vazio(ui, quadro, "Nenhum dispositivo no mapa", "Quando o Matiz encontrar dispositivos, eles aparecem aqui.");
        return;
    }
    campo_de_luz(ui, n, quadro, &iluminacao);
    pecas(ui, n, quadro, &iluminacao);
    rodape(ui, n, Rect::from_min_max(pos2(area.left(), quadro.bottom() + 10.0), pos2(area.right(), area.bottom() - 10.0)));
}

fn organizar(n: &mut Nucleo) {
    let Some(e) = n.estado() else { return };
    let novas: Vec<_> = e.dispositivos.iter().map(|d| d.info.id.clone()).zip(previa::organizar(&e.dispositivos)).collect();
    for (id, posicao) in novas {
        if let Some(mut c) = n.modelo.dispositivo(&id).filter(|c| c.posicao != posicao) {
            c.posicao = posicao;
            n.definir_dispositivo(&id, c);
        }
    }
    n.avisar("Peças organizadas no mapa.");
}

/// O efeito pintado no mapa inteiro, bem escuro, para dar a direcao sem competir com as pecas.
fn campo_de_luz(ui: &Ui, n: &mut Nucleo, quadro: Rect, i: &Iluminacao) {
    const C: usize = 44;
    const L: usize = 20;
    let pontos: Vec<Ponto> = (0..=L).flat_map(|y| (0..=C).map(move |x| Ponto { x: x as f32 / C as f32, y: y as f32 / L as f32 })).collect();
    let mut cores = Vec::new();
    let ctx = n.estado().map(previa::contexto).unwrap_or_default();
    motor::calcular(i, n.t, &pontos, &ctx, &mut cores);
    n.animou |= motor::animado(i);
    let mut m = Mesh::default();
    let dentro = quadro.shrink(1.0);
    for (p, c) in pontos.iter().zip(&cores) {
        m.colored_vertex(dentro.min + vec2(p.x, p.y) * dentro.size(), tema::tingir(tema::POCO, cor32(*c), 0.24));
    }
    let linha = C as u32 + 1;
    for y in 0..L as u32 {
        for x in 0..C as u32 {
            let a = y * linha + x;
            m.add_triangle(a, a + 1, a + linha);
            m.add_triangle(a + 1, a + linha + 1, a + linha);
        }
    }
    ui.painter().add(Shape::mesh(m));
    // Moldura da cor do fundo por cima dos cantos retos do mesh.
    ui.painter().rect_stroke(quadro.expand(3.0), CornerRadius::same(13), Stroke::new(4.0, tema::FUNDO), StrokeKind::Inside);
    ui.painter().rect_stroke(quadro, CornerRadius::same(10), Stroke::new(1.0, tema::LINHA), StrokeKind::Inside);
}

#[derive(Clone, Copy, PartialEq)]
enum Pega {
    Mover,
    /// Canto: -1 ou 1 em cada eixo.
    Canto(f32, f32),
}

#[derive(Clone, Copy)]
struct Arrasto {
    inicio: Posicao,
    pega: Pega,
}

/// Nova posicao a partir do inicio do arrasto, sempre dentro do mapa e com tamanho minimo.
fn arrastar(a: Posicao, pega: Pega, d: Vec2) -> Posicao {
    let mut p = a;
    match pega {
        Pega::Mover => {
            p.x = (a.x + d.x).clamp(0.0, 1.0 - a.largura);
            p.y = (a.y + d.y).clamp(0.0, 1.0 - a.altura);
        }
        Pega::Canto(h, v) => {
            let eixo = |inicio: f32, tamanho: f32, lado: f32, d: f32| {
                let fim = inicio + tamanho;
                if lado > 0.0 {
                    (inicio, (fim + d).clamp((inicio + MENOR).min(1.0), 1.0) - inicio)
                } else {
                    let novo = (inicio + d).clamp(0.0, (fim - MENOR).max(0.0));
                    (novo, fim - novo)
                }
            };
            (p.x, p.largura) = eixo(a.x, a.largura, h, d.x);
            (p.y, p.altura) = eixo(a.y, a.altura, v, d.y);
        }
    }
    p
}

/// Ajuste que leva alguma borda de `minhas` ate uma borda vizinha, se estiver perto. Devolve tambem a guia a desenhar.
fn grudar(minhas: &[f32], vizinhas: &[f32], alcance: f32) -> Option<(f32, f32)> {
    let pares = minhas.iter().flat_map(|m| vizinhas.iter().map(move |v| (v - m, *v)));
    pares.filter(|(d, _)| d.abs() <= alcance).min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

fn pecas(ui: &mut Ui, n: &mut Nucleo, quadro: Rect, i: &Iluminacao) {
    let Some(e) = n.modelo.estado.clone() else { return };
    let posicoes = previa::posicoes(&e);
    // Pecas grandes primeiro: a memoria fica por cima da placa, para ver e para clicar.
    let mut ordem: Vec<usize> = (0..posicoes.len()).collect();
    ordem.sort_by(|a, b| (posicoes[*b].largura * posicoes[*b].altura).total_cmp(&(posicoes[*a].largura * posicoes[*a].altura)));
    if let Some(k) = ordem.iter().position(|k| Some(&e.dispositivos[*k].info.id) == n.paginas.no_mapa.as_ref()) {
        let escolhido = ordem.remove(k);
        ordem.push(escolhido);
    }
    let fundo = ui.interact(quadro, Id::unique("fundo do mapa"), Sense::CLICK);
    if fundo.clicked() {
        n.paginas.no_mapa = None;
    }
    let ctx = previa::contexto(&e);
    let mut guias: Vec<[Pos2; 2]> = Vec::new();
    for k in ordem {
        let d = &e.dispositivos[k];
        let id = Id::unique(("mapa", &d.info.id));
        let r = no_desenho(quadro, &posicoes[k]);
        let nome = apelido(d, n);
        let resp = ui.interact(r, id, Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &nome));
        if resp.has_focus() || resp.clicked() || resp.drag_started() {
            n.paginas.no_mapa = Some(d.info.id.clone());
        }
        let sel = n.paginas.no_mapa.as_ref() == Some(&d.info.id);

        pintar_peca(ui, quadro, r, &nome, sel, resp.hovered());
        let mut cores = Vec::new();
        let cfg = e.config.dispositivos.get(&d.info.id);
        for (z, _) in d.info.zonas.iter().zip(previa::saidas(&e.config, &d.info)).filter(|(_, s)| !s.vazia) {
            let leds = matiz_nucleo::montagem::posicoes(z, cfg.and_then(|c| c.zonas.get(&z.id)));
            let pontos: Vec<Ponto> = leds.into_iter().map(|(x, y)| previa::no_mapa(&posicoes[k], x, y)).collect();
            motor::calcular(i, n.t, &pontos, &ctx, &mut cores);
            luzes(ui, n, quadro, r, &pontos, &cores);
        }
        anel_de_foco(ui, &resp, r, 6);

        let mut nova = None;
        let mut ouvir = |resp: &egui::Response, pega: Pega| {
            if resp.drag_started() {
                ui.data_mut(|m| m.insert_temp(id, Arrasto { inicio: posicoes[k], pega }));
            }
            if let (true, Some(a), Some(total)) = (resp.dragged(), ui.data(|m| m.get_temp::<Arrasto>(id)), resp.total_drag_delta()) {
                let mut p = arrastar(a.inicio, a.pega, total / quadro.size());
                if !ui.input(|i| i.modifiers.alt) {
                    ima(&mut p, a.pega, &posicoes, k, quadro, &mut guias);
                }
                nova = Some(p);
            }
        };
        ouvir(&resp, Pega::Mover);
        if sel {
            for (h, v) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let c = pos2(if h < 0.0 { r.left() } else { r.right() }, if v < 0.0 { r.top() } else { r.bottom() });
                let cursor = if h == v { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw };
                let canto = ui.interact(Rect::from_center_size(c, vec2(18.0, 18.0)), id.with((h as i32, v as i32)), Sense::DRAG).on_hover_and_drag_cursor(cursor);
                ui.painter().circle(c, if canto.hovered() || canto.dragged() { 5.5 } else { 4.5 }, tema::TEXTO, Stroke::new(1.5, tema::FUNDO));
                ouvir(&canto, Pega::Canto(h, v));
            }
        }
        if let Some(p) = nova.or_else(|| pelo_teclado(ui, &resp, posicoes[k])) {
            if let Some(mut c) = n.modelo.dispositivo(&d.info.id).filter(|c| c.posicao != p) {
                c.posicao = p;
                n.definir_dispositivo(&d.info.id, c);
            }
        }
        resp.on_hover_and_drag_cursor(CursorIcon::Move);
    }
    for g in guias {
        ui.painter().line_segment(g, Stroke::new(1.0, tema::destaque(ui).cor));
    }
}

fn ima(p: &mut Posicao, pega: Pega, posicoes: &[Posicao], eu: usize, quadro: Rect, guias: &mut Vec<[Pos2; 2]>) {
    let outros = || posicoes.iter().enumerate().filter(move |(j, _)| *j != eu).map(|(_, o)| o);
    let xs: Vec<f32> = outros().flat_map(|o| [o.x, o.x + o.largura]).chain([0.0, 1.0]).collect();
    let ys: Vec<f32> = outros().flat_map(|o| [o.y, o.y + o.altura]).chain([0.0, 1.0]).collect();
    let (ax, ay) = (IMA / quadro.width(), IMA / quadro.height());
    let antes = *p;
    let (gx, gy) = match pega {
        Pega::Mover => {
            let gx = grudar(&[p.x, p.x + p.largura], &xs, ax);
            let gy = grudar(&[p.y, p.y + p.altura], &ys, ay);
            p.x += gx.map_or(0.0, |g| g.0);
            p.y += gy.map_or(0.0, |g| g.0);
            (gx, gy)
        }
        Pega::Canto(h, v) => {
            let gx = grudar(&[if h > 0.0 { p.x + p.largura } else { p.x }], &xs, ax);
            let gy = grudar(&[if v > 0.0 { p.y + p.altura } else { p.y }], &ys, ay);
            *p = arrastar(*p, pega, vec2(gx.map_or(0.0, |g| g.0), gy.map_or(0.0, |g| g.0)));
            (gx, gy)
        }
    };
    p.normalizar();
    if *p == antes && gx.is_none() && gy.is_none() {
        return;
    }
    // Na borda do mapa a guia so faria barulho.
    let no_meio = |g: Option<(f32, f32)>| g.map(|g| g.1).filter(|v| *v > 0.0 && *v < 1.0);
    if let Some(x) = no_meio(gx) {
        let x = quadro.left() + x * quadro.width();
        guias.push([pos2(x, quadro.top()), pos2(x, quadro.bottom())]);
    }
    if let Some(y) = no_meio(gy) {
        let y = quadro.top() + y * quadro.height();
        guias.push([pos2(quadro.left(), y), pos2(quadro.right(), y)]);
    }
}

/// Setas movem 1%; com Shift, mudam o tamanho.
fn pelo_teclado(ui: &Ui, resp: &egui::Response, p: Posicao) -> Option<Posicao> {
    if !resp.has_focus() {
        return None;
    }
    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
    let (d, tamanho) = ui.input(|i| {
        let k = |k| i.num_presses(k) as f32;
        (vec2(k(Key::ArrowRight) - k(Key::ArrowLeft), k(Key::ArrowDown) - k(Key::ArrowUp)) * 0.01, i.modifiers.shift)
    });
    (d != Vec2::ZERO).then(|| arrastar(p, if tamanho { Pega::Canto(1.0, 1.0) } else { Pega::Mover }, d))
}

fn pintar_peca(ui: &Ui, quadro: Rect, r: Rect, nome: &str, sel: bool, sobre: bool) {
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(6), Color32::from_rgba_unmultiplied(13, 15, 18, if sel || sobre { 190 } else { 150 }));
    let borda = if sel { Stroke::new(1.5, tema::TEXTO) } else { Stroke::new(1.0, if sobre { tema::TEXTO_3 } else { tema::LINHA_FORTE }) };
    p.rect_stroke(r, CornerRadius::same(6), borda, StrokeKind::Inside);
    // O nome fica fora da peca, para nao cobrir as luzes; so entra quando nao ha espaco acima.
    let y = if r.top() - 17.0 > quadro.top() { r.top() - 16.0 } else { r.top() + 6.0 };
    let linha = Rect::from_min_size(pos2(r.left() + 8.0, y), vec2((r.width() - 12.0).max(90.0), 15.0));
    componentes::escrever(p, linha, Align::Min, nome, tema::fonte(11.5), if sel || sobre { tema::TEXTO } else { tema::TEXTO_2 });
}

fn luzes(ui: &Ui, n: &Nucleo, quadro: Rect, r: Rect, pontos: &[Ponto], cores: &[Cor]) {
    let (mut corpos, mut halos) = (n.luz.pincel(), n.luz.pincel());
    // LED na borda exata da peca sairia dela: encolhe um pouco so no desenho.
    let folga = 6.0_f32.min(r.width() * 0.1).min(r.height() * 0.2);
    let dentro = r.shrink(folga);
    let raio = (dentro.width() / pontos.len().min(30) as f32 * 0.32).clamp(1.4, 4.0);
    for (p, c) in pontos.iter().zip(cores) {
        let q = quadro.min + vec2(p.x, p.y) * quadro.size();
        let q = q.clamp(dentro.min, dentro.max);
        corpos.disco(q, raio, *c);
        halos.halo(q, raio * 4.5, *c, 0.30);
    }
    halos.pintar(ui.painter());
    corpos.pintar(ui.painter());
}

fn rodape(ui: &mut Ui, n: &mut Nucleo, r: Rect) {
    let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("rodape").max_rect(r).layout(egui::Layout::left_to_right(Align::Center)));
    let ui = &mut ui;
    let escolhido = n.paginas.no_mapa.clone().and_then(|id| {
        let d = n.estado()?.dispositivos.iter().find(|d| d.info.id == id)?;
        Some((id, apelido(d, n)))
    });
    let Some((id, nome)) = escolhido else {
        componentes::rotulo(ui, "Clique em uma peça para mudar o tamanho pelos cantos. No teclado: Tab escolhe, setas movem, Shift com setas redimensiona.", tema::fonte(12.5), tema::TEXTO_3);
        return;
    };
    let Some(c) = n.modelo.dispositivo(&id) else { return };
    let p = c.posicao;
    let pc = componentes::porcento;
    if Botao::novo("Abrir dispositivo").estilo(Estilo::Discreto).mostrar(ui).clicked() {
        n.paginas.dispositivo = Some(id);
        n.ir_para = Some(super::Pagina::Dispositivos);
    }
    let aviso = if c.sincronizado { "" } else { "  Com efeito próprio, não segue o mapa." };
    componentes::rotulo(ui, &format!("{nome}:  {} da esquerda, {} do topo, {} de largura, {} de altura.{aviso}", pc(p.x), pc(p.y), pc(p.largura), pc(p.altura)), tema::fonte(12.5), tema::TEXTO_2);
}

#[cfg(test)]
mod testes {
    use super::*;

    const P: Posicao = Posicao { x: 0.2, y: 0.3, largura: 0.4, altura: 0.2 };

    #[test]
    fn arrasto_nunca_sai_do_mapa_nem_some() {
        for pega in [Pega::Mover, Pega::Canto(-1.0, -1.0), Pega::Canto(1.0, 1.0), Pega::Canto(1.0, -1.0)] {
            for d in [vec2(9.0, 9.0), vec2(-9.0, -9.0), vec2(0.1, -0.05), vec2(-9.0, 9.0)] {
                let p = arrastar(P, pega, d);
                assert!(p.x >= 0.0 && p.y >= 0.0 && p.x + p.largura <= 1.0001 && p.y + p.altura <= 1.0001, "{p:?}");
                assert!(p.largura >= MENOR - 1e-5 && p.altura >= MENOR - 1e-5, "{p:?}");
            }
        }
    }

    #[test]
    fn mover_preserva_o_tamanho_e_canto_preserva_o_lado_oposto() {
        let p = arrastar(P, Pega::Mover, vec2(0.1, 0.1));
        assert_eq!((p.largura, p.altura), (P.largura, P.altura));
        let p = arrastar(P, Pega::Canto(-1.0, -1.0), vec2(0.1, 0.05));
        assert!((p.x + p.largura - 0.6).abs() < 1e-5 && (p.y + p.altura - 0.5).abs() < 1e-5);
    }

    #[test]
    fn ima_escolhe_a_borda_mais_proxima() {
        assert_eq!(grudar(&[0.50, 0.70], &[0.0, 0.52, 0.695, 1.0], 0.03).map(|g| g.1), Some(0.695));
        assert_eq!(grudar(&[0.50], &[0.60], 0.03), None);
    }
}
