//! Inicio: interruptor geral, o PC ao vivo, presets e ajuste rapido do efeito geral.
use super::{aviso_do_chip, baterias, cabecalho, coluna, com_efeito_proprio, com_painel, descrever, faixa_de_baterias, frase_do_jogo, linhas_de_baterias, palco, presets, Pagina, ALTURA_DA_BATERIA};
use crate::app::Nucleo;
use crate::componentes::{self, cartao, Botao, Estilo};
use crate::editor::{self, Modo};
use crate::icones::{self, Icone};
use crate::tema;
use crate::verificacao::Item;
use eframe::egui::{pos2, vec2, Align, CornerRadius, CursorIcon, Layout, Rect, Role, Sense, Ui, WidgetInfo};
use matiz_nucleo::Pedido;

/// Etiqueta ao lado do interruptor, para ninguem achar que as luzes travaram. Leva ao ajuste.
fn aviso_do_jogo(ui: &mut Ui, frase: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let p = ui.painter();
    let g = componentes::cortar(p, frase, tema::fonte(12.5), tema::TEXTO_2, r.width() - ICONE_E_BORDAS);
    let r = r.with_min_x(r.right() - g.size().x - ICONE_E_BORDAS);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, frase));
    p.rect_filled(r, CornerRadius::same(15), if resp.hovered() { tema::CONTROLE_ALTO } else { tema::CONTROLE });
    icones::desenhar(p, Icone::Jogo, pos2(r.left() + 19.0, r.center().y), 17.0, tema::TEXTO_2);
    p.galley(pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, tema::TEXTO_2);
    componentes::anel_de_foco(ui, &resp, r, 15);
    resp.on_hover_text("Para o processador ficar livre para o jogo. Ajuste em Sistema").on_hover_cursor(CursorIcon::PointingHand).clicked()
}

const ICONE_E_BORDAS: f32 = 48.0;
/// So aparece quando ha algo: o primeiro item e quantos mais. Os detalhes ficam em Sistema.
fn convite_para_conferir(ui: &mut Ui, itens: &[Item]) -> bool {
    let Some(primeiro) = itens.first() else { return false };
    let titulo = if itens.len() == 1 { "1 coisa para conferir".to_string() } else { format!("{} coisas para conferir", itens.len()) };
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{titulo}. {}", primeiro.titulo)));
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(tema::RAIO), tema::tingir(tema::SUPERFICIE, tema::AVISO, 0.08 + 0.05 * h));
    icones::desenhar(p, Icone::Alerta, pos2(r.left() + 25.0, r.center().y), 20.0, tema::AVISO);
    icones::desenhar(p, Icone::Adiante, pos2(r.right() - 20.0, r.center().y), 16.0, tema::TEXTO_2);
    let textos = Rect::from_min_max(pos2(r.left() + 48.0, r.top() + 11.0), pos2(r.right() - 36.0, r.bottom() - 11.0));
    componentes::escrever(p, textos.with_max_y(textos.center().y), Align::Min, &titulo, tema::forte(13.5), tema::TEXTO);
    componentes::escrever(p, textos.with_min_y(textos.center().y), Align::Min, &primeiro.titulo, tema::fonte(12.0), tema::TEXTO_2);
    componentes::anel_de_foco(ui, &resp, r, tema::RAIO);
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    ui.add_space(6.0);
    resp.clicked()
}

/// No Inicio ficam os primeiros; a pagina Presets tem todos.
const PRESETS_A_VISTA: usize = 20;

pub fn mostrar(ui: &mut Ui, n: &mut Nucleo) {
    let Some(e) = n.estado() else { return };
    let mut ligado = e.config.ligado;
    let total = e.dispositivos.len();
    let dispositivos = if total == 1 { "1 dispositivo".to_string() } else { format!("{total} dispositivos") };
    let titulo = if ligado { "Luzes acesas" } else { "Luzes apagadas" };
    let explicacao = if total == 0 { "Nenhum dispositivo encontrado ainda.".to_string() } else if ligado { format!("{} em {dispositivos}", descrever(&e.config.global)) } else { format!("{dispositivos} no escuro. O efeito volta igual quando você acender.") };
    let jogo = frase_do_jogo(e).filter(|_| ligado);
    let largura_do_aviso = jogo.map_or(0.0, |f| ui.painter().layout_no_wrap(f.into(), tema::fonte(12.5), tema::TEXTO_2).size().x + ICONE_E_BORDAS + 18.0);
    let area = cabecalho(ui, titulo, &explicacao, 86.0 + largura_do_aviso, |ui| {
        if componentes::alavanca_de(ui, &mut ligado, "Luzes", vec2(72.0, 38.0)).changed() {
            n.pedir(Pedido::Ligar(ligado));
        }
        if let Some(frase) = jogo {
            ui.add_space(10.0);
            if aviso_do_jogo(ui, frase) {
                n.ir_para = Some(Pagina::Sistema);
            }
        }
    });

    let (esquerda, direita) = com_painel(area, (area.width() * 0.30).clamp(296.0, 360.0));
    // O palco fica sempre a vista; so os presets rolam.
    let mut lista = presets::todos(n);
    lista.truncate(PRESETS_A_VISTA);
    let linhas = lista.len().div_ceil(presets::colunas(esquerda.width(), presets::CARTAO_PEQUENO));
    let sobra = esquerda.height() - linhas as f32 * (presets::CARTAO_PEQUENO.1 + presets::VAO) - 80.0;
    let baterias = baterias(n);
    let altura_baterias = linhas_de_baterias(esquerda.width(), baterias.len()) as f32 * (ALTURA_DA_BATERIA + 10.0);
    let altura = (esquerda.width() * 0.56).min((esquerda.height() * 0.60).max(sobra)).max(220.0 + altura_baterias) - altura_baterias;
    let quadro = Rect::from_min_size(esquerda.min, vec2(esquerda.width(), altura));
    if let Some(id) = palco(ui, n, quadro) {
        n.paginas.dispositivo = Some(id);
        n.ir_para = Some(Pagina::Dispositivos);
    }
    if !baterias.is_empty() {
        let nivel = n.estado().map_or(20, |e| e.config.preferencias.nivel_bateria_fraca);
        faixa_de_baterias(ui, Rect::from_min_max(pos2(esquerda.left(), quadro.bottom() + 10.0), esquerda.max), &baterias, nivel);
    }
    coluna(ui, Rect::from_min_max(pos2(esquerda.left(), quadro.bottom() + altura_baterias + 14.0), esquerda.max), "presets", |ui| {
        ui.horizontal(|ui| {
            componentes::secao(ui, "Presets");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Botao::novo("Ver todos").estilo(Estilo::Discreto).mostrar(ui).clicked() {
                    n.ir_para = Some(Pagina::Presets);
                }
            });
        });
        let atual = n.modelo.global();
        // Daqui, um preset vale sempre para o PC inteiro.
        n.paginas.alvo = None;
        presets::grade(ui, n, &lista, &atual, presets::CARTAO_PEQUENO, false);
    });

    coluna(ui, direita, "rapido", |ui| {
        let pendentes = n.itens_da_verificacao();
        if convite_para_conferir(ui, &pendentes) {
            n.ir_para = Some(Pagina::Sistema);
        }
        cartao(ui, |ui| {
            componentes::secao(ui, "Efeito geral");
            let mut i = n.modelo.global();
            if editor::editar(ui, "inicio", &mut i, Modo::Compacto) {
                n.definir_global(i.clone());
            }
            if i.camadas.iter().any(|c| c.ativa) {
                componentes::nota(ui, Icone::Estudio, tema::TEXTO_2, &format!("{}. Aqui você muda a base; as camadas ficam no Estúdio.", descrever(&i)));
            }
            aviso_do_chip(ui, n, None, &i);
            let proprios = com_efeito_proprio(n);
            if proprios > 0 {
                let (_, _) = ui.allocate_exact_size(vec2(0.0, 2.0), Sense::hover());
                componentes::divisoria(ui);
                let texto = if proprios == 1 { "1 dispositivo usa um efeito próprio e não segue este.".to_string() } else { format!("{proprios} dispositivos usam efeitos próprios e não seguem este.") };
                componentes::paragrafo(ui, &texto, 12.5, tema::TEXTO_2);
                if Botao::novo("Sincronizar tudo").icone(Icone::Atualizar).largura(ui.available_width()).mostrar(ui).clicked() {
                    n.pedir(Pedido::SincronizarTudo);
                }
            }
        });
        if Botao::novo("Abrir no Estúdio").icone(Icone::Estudio).estilo(Estilo::Discreto).largura(ui.available_width()).mostrar(ui).clicked() {
            let i = n.modelo.global();
            presets::abrir_no_estudio(n, "", i);
        }
    });
}
