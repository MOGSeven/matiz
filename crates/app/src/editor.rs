//! Editor de um efeito, usado no Inicio, no painel do dispositivo, nas zonas e na pagina Efeitos.
use crate::componentes::{self, deslizante, lista, porcento, Botao, Estilo};
use crate::icones::{self, Icone};
use crate::luz::cor32;
use crate::seletor_cor;
use crate::tema::{self, destaque};
use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, CursorIcon, Key, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, Role};
use matiz_nucleo::efeitos::{self, TODOS};
use matiz_nucleo::{presets, Cor, Direcao, Iluminacao, TipoEfeito};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    /// Lista suspensa de efeitos; o seletor de cor abre ao tocar em uma cor.
    Compacto,
    /// O efeito e escolhido fora do editor; a ultima barra e o brilho do conjunto.
    Base,
    /// Como a base, mas a ultima barra e a opacidade da camada.
    Camada,
}

fn paleta_do_preset(efeito: TipoEfeito) -> Option<Vec<Cor>> {
    presets::de_fabrica().into_iter().find(|p| p.iluminacao.efeito == efeito).map(|p| p.iluminacao.cores)
}

/// Uma cor que combina com a ultima da paleta: tom vizinho, ou um azul claro quando nao ha tom.
fn vizinha(cores: &[Cor]) -> Cor {
    let (h, s, v) = cores.last().copied().unwrap_or_default().para_hsv();
    if v < 0.05 {
        return Cor::nova(0, 160, 255);
    }
    if s < 0.12 {
        return Cor::de_hsv(0.58, 0.55, v);
    }
    let passo = if cores.len() % 2 == 1 { 0.11 } else { 0.09 };
    Cor::de_hsv(h + passo, s.max(0.6), v.max(0.6))
}

/// Troca o efeito mantendo o que o usuario escolheu e completando o que o novo efeito exige.
pub fn trocar_efeito(i: &mut Iluminacao, novo: TipoEfeito, mexeu_na_paleta: bool) {
    let antes = i.efeito;
    i.efeito = novo;
    let unica = i.cores.len() <= 1 || efeitos::parametros(antes).cores_max <= 1;
    if !mexeu_na_paleta && unica && matches!(novo, TipoEfeito::Fogo | TipoEfeito::Temperatura) {
        if let Some(p) = paleta_do_preset(novo) {
            i.cores = p;
        }
    }
    completar_paleta(i);
    i.normalizar();
}

pub fn completar_paleta(i: &mut Iluminacao) {
    while i.cores.len() < efeitos::parametros(i.efeito).cores_min {
        let c = vizinha(&i.cores);
        i.cores.push(c);
    }
}

fn nome_do_tamanho(e: TipoEfeito) -> &'static str {
    match e {
        TipoEfeito::OndaArcoIris | TipoEfeito::OndaCores => "Largura da onda",
        TipoEfeito::Cometa => "Cauda",
        TipoEfeito::Varredura => "Largura da faixa",
        TipoEfeito::Faiscas => "Quantidade de faíscas",
        TipoEfeito::Fogo => "Tamanho das chamas",
        TipoEfeito::Alternar => "Largura das faixas",
        TipoEfeito::Chuva => "Quantidade de gotas",
        TipoEfeito::Vagalumes => "Quantidade",
        TipoEfeito::RodaCores | TipoEfeito::Espiral => "Largura das cores",
        TipoEfeito::Mare => "Suavidade da borda",
        TipoEfeito::Perseguicao | TipoEfeito::Empilhar => "Tamanho dos blocos",
        _ => "Tamanho",
    }
}

#[derive(Clone, Copy, Default)]
struct Memoria {
    escolhida: Option<usize>,
    mexeu: bool,
}

/// Usado pela escolha de efeitos, que fica fora do editor.
pub fn mexeu_na_paleta(ui: &Ui, sal: &str) -> bool {
    ui.data(|d| d.get_temp::<Memoria>(chave(sal))).is_some_and(|m| m.mexeu)
}

fn chave(sal: &str) -> egui::Id {
    egui::Id::unique(("editor", sal))
}

pub fn editar(ui: &mut Ui, sal: &str, i: &mut Iluminacao, modo: Modo) -> bool {
    ui.push_id(sal, |ui| {
        let mut m = ui.data(|d| d.get_temp::<Memoria>(chave(sal))).unwrap_or_default();
        let mut mudou = false;
        ui.spacing_mut().item_spacing.y = 12.0;
        if modo == Modo::Compacto {
            let opcoes: Vec<(TipoEfeito, String)> = TODOS.iter().map(|e| (*e, efeitos::nome(*e).to_string())).collect();
            let mut novo = i.efeito;
            if lista(ui, "efeito", "Efeito", &mut novo, &opcoes) {
                trocar_efeito(i, novo, m.mexeu);
                // Escolher um efeito simples e trocar tudo; camada que sobrasse apareceria sem explicacao.
                i.camadas.clear();
                m.escolhida = None;
                mudou = true;
            }
        }
        let p = efeitos::parametros(i.efeito);
        if p.cores_max > 0 {
            mudou |= paleta(ui, i, p, &mut m);
        }
        if p.velocidade {
            let t = porcento(i.velocidade);
            mudou |= deslizante(ui, "Velocidade", &mut i.velocidade, 0.5, &t).changed();
        }
        if p.tamanho {
            let t = porcento(i.tamanho);
            mudou |= deslizante(ui, nome_do_tamanho(i.efeito), &mut i.tamanho, 0.5, &t).changed();
        }
        let t = porcento(i.brilho);
        let nome = match modo {
            Modo::Compacto => "Brilho",
            Modo::Base => "Brilho do conjunto",
            Modo::Camada => "Opacidade",
        };
        mudou |= deslizante(ui, nome, &mut i.brilho, 1.0, &t).changed();
        if p.direcao {
            mudou |= direcao(ui, &mut i.direcao);
        }
        ui.data_mut(|d| d.insert_temp(chave(sal), m));
        mudou
    })
    .inner
}

fn paleta(ui: &mut Ui, i: &mut Iluminacao, p: efeitos::Parametros, m: &mut Memoria) -> bool {
    const LADO: f32 = 30.0;
    let mut mudou = false;
    let visiveis = i.cores.len().min(p.cores_max);
    m.escolhida = m.escolhida.filter(|k| *k < visiveis);

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let rotulo = match (p.cores_max, i.efeito) {
            (1, _) => "Cor",
            (2, _) => "Luz e fundo",
            (_, TipoEfeito::Temperatura) => "Do frio ao quente",
            _ => "Cores",
        };
        componentes::rotulo(ui, rotulo, tema::fonte(13.0), tema::TEXTO);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let mut mover = None;
            let lugar = ui.unique_id().with("arrasto");
            for k in 0..visiveis {
                let (_, r) = ui.allocate_space(vec2(LADO, LADO));
                let resp = ui.interact(r, lugar.with(k), Sense::click_and_drag());
                let sel = m.escolhida == Some(k);
                let cor = i.cores[k];
                resp.widget_info(|| WidgetInfo::selected(Role::ColorWell, true, sel, format!("Cor {}: {}", k + 1, cor.hex())));
                let pintor = ui.painter();
                let canto = CornerRadius::same(tema::RAIO_CONTROLE);
                pintor.rect_filled(r, canto, cor32(cor));
                let contorno = if sel { Stroke::new(2.0, tema::TEXTO) } else { Stroke::new(1.0, Color32::from_white_alpha(if resp.hovered() { 130 } else { 40 })) };
                pintor.rect_stroke(r, canto, contorno, if sel { StrokeKind::Outside } else { StrokeKind::Inside });
                componentes::anel_de_foco(ui, &resp, r, tema::RAIO_CONTROLE);
                if resp.clicked() {
                    m.escolhida = if sel { None } else { Some(k) };
                }
                if resp.dragged() {
                    // Passou do meio da vizinha: trocam de lugar, e o arrasto continua na nova posicao.
                    if let Some(x) = resp.interact_pointer_pos().map(|p| p.x) {
                        if x > r.right() + LADO * 0.4 && k + 1 < visiveis {
                            mover = Some((k, k + 1));
                        } else if x < r.left() - LADO * 0.4 && k > 0 {
                            mover = Some((k, k - 1));
                        }
                    }
                }
                let dica = if visiveis > 1 { "Clique para editar, arraste para mudar a ordem" } else { "Clique para editar" };
                let resp = resp.on_hover_text(dica).on_hover_cursor(CursorIcon::PointingHand);
                if resp.has_focus() && ui.input(|e| e.key_pressed(Key::Delete)) && visiveis > p.cores_min.max(1) {
                    i.cores.remove(k);
                    m.escolhida = None;
                    (mudou, m.mexeu) = (true, true);
                    break;
                }
            }
            if let Some((de, para)) = mover {
                i.cores.swap(de, para);
                m.escolhida = Some(para);
                (mudou, m.mexeu) = (true, true);
                // O arrasto pertence ao lugar; segue com a cor que o usuario esta segurando.
                ui.ctx().set_dragged_id(lugar.with(para));
            }
            let visiveis = i.cores.len().min(p.cores_max);
            if visiveis < p.cores_max {
                let (r, resp) = ui.allocate_exact_size(vec2(LADO, LADO), Sense::click());
                resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Adicionar cor"));
                let cor = if resp.hovered() { tema::TEXTO } else { tema::TEXTO_2 };
                ui.painter().rect_stroke(r, CornerRadius::same(tema::RAIO_CONTROLE), Stroke::new(1.0, tema::LINHA_FORTE), StrokeKind::Inside);
                icones::desenhar(ui.painter(), Icone::Mais, r.center(), 16.0, cor);
                componentes::anel_de_foco(ui, &resp, r, tema::RAIO_CONTROLE);
                if resp.clicked() {
                    i.cores.truncate(visiveis);
                    let c = vizinha(&i.cores);
                    i.cores.push(c);
                    m.escolhida = Some(i.cores.len() - 1);
                    (mudou, m.mexeu) = (true, true);
                }
                resp.on_hover_text("Adicionar cor").on_hover_cursor(CursorIcon::PointingHand);
            }
        });
        if matches!(i.efeito, TipoEfeito::RodaCores | TipoEfeito::CicloCores) && i.cores.len() == 1 {
            componentes::paragrafo(ui, "Com uma cor só, este efeito mostra o arco-íris inteiro.", 12.0, tema::TEXTO_3);
        }
        if i.efeito == TipoEfeito::Fogo && i.cores.len() == 1 && Botao::novo("Usar cores de fogo").estilo(Estilo::Discreto).mostrar(ui).clicked() {
            if let Some(p) = paleta_do_preset(TipoEfeito::Fogo) {
                i.cores = p;
                mudou = true;
            }
        }
        let visiveis = i.cores.len().min(p.cores_max);
        if let Some(k) = m.escolhida.filter(|k| *k < visiveis) {
            egui::Frame::new().fill(tema::FUNDO).corner_radius(tema::RAIO).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if p.cores_max > 1 {
                    ui.horizontal(|ui| {
                        componentes::rotulo(ui, &nome_da_cor(i.efeito, k, visiveis), tema::fonte(12.5), tema::TEXTO_2);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let pode = visiveis > p.cores_min.max(1);
                            ui.add_enabled_ui(pode, |ui| {
                                if componentes::botao_icone(ui, Icone::Lixeira, "Remover esta cor").clicked() {
                                    i.cores.remove(k);
                                    m.escolhida = Some(k.saturating_sub(1));
                                    (mudou, m.mexeu) = (true, true);
                                }
                            });
                            for (icone, dica, pode, para) in [(Icone::Direita, "Mover para depois", k + 1 < visiveis, k + 1), (Icone::Esquerda, "Mover para antes", k > 0, k.wrapping_sub(1))] {
                                ui.add_enabled_ui(pode, |ui| {
                                    if componentes::botao_icone(ui, icone, dica).clicked() && para < i.cores.len() && k < i.cores.len() {
                                        i.cores.swap(k, para);
                                        m.escolhida = Some(para);
                                        (mudou, m.mexeu) = (true, true);
                                    }
                                });
                            }
                        });
                    });
                }
                if let Some(cor) = m.escolhida.and_then(|k| i.cores.get_mut(k)) {
                    if seletor_cor::mostrar(ui, "paleta", cor) {
                        (mudou, m.mexeu) = (true, true);
                    }
                }
            });
        }
    });
    mudou
}

fn nome_da_cor(e: TipoEfeito, k: usize, total: usize) -> String {
    match (e, k) {
        (TipoEfeito::Cometa | TipoEfeito::Varredura, 0) => "Cor da luz".into(),
        (TipoEfeito::Cometa | TipoEfeito::Varredura, _) => "Cor do fundo".into(),
        _ => format!("Cor {} de {total}", k + 1),
    }
}

fn direcao(ui: &mut Ui, atual: &mut Direcao) -> bool {
    const OPCOES: [(Direcao, Icone, &str); 6] = [
        (Direcao::Direita, Icone::Direita, "Para a direita"),
        (Direcao::Esquerda, Icone::Esquerda, "Para a esquerda"),
        (Direcao::Cima, Icone::Cima, "Para cima"),
        (Direcao::Baixo, Icone::Baixo, "Para baixo"),
        (Direcao::Expandir, Icone::Expandir, "Do centro para fora"),
        (Direcao::Contrair, Icone::Contrair, "De fora para o centro"),
    ];
    let mut mudou = false;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            let nome = OPCOES.iter().find(|o| o.0 == *atual).map_or("", |o| o.2);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
            let usado = componentes::escrever(ui.painter(), r, egui::Align::Max, nome, tema::fonte(12.5), tema::TEXTO_2);
            componentes::escrever(ui.painter(), r.with_max_x(r.right() - usado - 8.0), egui::Align::Min, "Direção", tema::fonte(13.0), tema::TEXTO);
        });
        let (total, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
        let vao = 4.0;
        let largura = (total.width() - vao * 5.0) / 6.0;
        for (i, (valor, icone, dica)) in OPCOES.iter().enumerate() {
            let r = Rect::from_min_size(pos2(total.left() + i as f32 * (largura + vao), total.top()), vec2(largura, total.height()));
            let resp = ui.interact(r, ui.scope_id().with(("direcao", i)), Sense::click());
            let sel = valor == atual;
            resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, sel, *dica));
            let fundo = if sel || resp.hovered() { tema::CONTROLE_ALTO } else { tema::CONTROLE };
            ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO_CONTROLE), fundo);
            if sel {
                ui.painter().rect_stroke(r, CornerRadius::same(tema::RAIO_CONTROLE), Stroke::new(1.5, destaque(ui).cor), StrokeKind::Inside);
            }
            let cor = if sel { tema::TEXTO } else { tema::TEXTO_2 };
            if *icone == Icone::Baixo {
                // O mesmo desenho do "para cima", espelhado.
                seta_para_baixo(ui, r.center(), cor);
            } else {
                icones::desenhar(ui.painter(), *icone, r.center(), 18.0, cor);
            }
            componentes::anel_de_foco(ui, &resp, r, tema::RAIO_CONTROLE);
            if resp.on_hover_text(*dica).on_hover_cursor(CursorIcon::PointingHand).clicked() && !sel {
                *atual = *valor;
                mudou = true;
            }
        }
    });
    mudou
}

fn seta_para_baixo(ui: &Ui, c: egui::Pos2, cor: Color32) {
    let s = Stroke::new(1.3, cor);
    let p = |x: f32, y: f32| c + vec2(x, y) * 0.75;
    ui.painter().line_segment([p(0.0, -7.0), p(0.0, 7.0)], s);
    ui.painter().line(vec![p(-5.5, 1.5), p(0.0, 7.0), p(5.5, 1.5)], s);
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn todo_efeito_fica_com_a_paleta_minima() {
        for de in TODOS {
            for para in TODOS {
                for cor in [Cor::nova(255, 0, 0), Cor::PRETO, Cor::BRANCO, Cor::nova(0, 80, 255)] {
                    for mexeu in [false, true] {
                        let mut i = Iluminacao { efeito: de, ..Iluminacao::fixa(cor) };
                        trocar_efeito(&mut i, para, mexeu);
                        let p = efeitos::parametros(para);
                        assert!(i.cores.len() >= p.cores_min.max(1));
                        assert!(p.cores_min < 2 || i.cores[0] != i.cores[1], "{para:?} precisa de cores diferentes");
                    }
                }
            }
        }
    }

    #[test]
    fn fogo_usa_paleta_quente_so_se_o_usuario_nao_mexeu() {
        let azul = Cor::nova(0, 80, 255);
        let mut i = Iluminacao::fixa(azul);
        trocar_efeito(&mut i, TipoEfeito::Fogo, true);
        assert_eq!(i.cores, [azul]);
        let mut i = Iluminacao::fixa(azul);
        trocar_efeito(&mut i, TipoEfeito::Fogo, false);
        assert_eq!(i.cores, paleta_do_preset(TipoEfeito::Fogo).unwrap());
    }

    #[test]
    fn ida_e_volta_preserva_a_paleta() {
        let cores = vec![Cor::nova(1, 200, 3), Cor::nova(4, 5, 200), Cor::nova(200, 8, 9)];
        let mut i = Iluminacao { efeito: TipoEfeito::OndaCores, cores: cores.clone(), ..Default::default() };
        trocar_efeito(&mut i, TipoEfeito::Cometa, true);
        trocar_efeito(&mut i, TipoEfeito::Aurora, true);
        assert_eq!(i.cores, cores);
    }
}