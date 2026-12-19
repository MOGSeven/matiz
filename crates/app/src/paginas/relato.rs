//! Relatar um problema ou pedir suporte a uma peca. O Matiz nao envia nada: mostra o texto, e a pessoa decide se abre a
//! pagina publica, copia ou salva.
use super::ladrilho;
use crate::app::Nucleo;
use crate::componentes::{self, campo, nota, pilulas, segmentos, Botao, Estilo};
use crate::icones::{self, Icone};
use crate::{tema, verificacao, win};
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, CursorIcon, Id, Layout, Margin, Rect, Role, Sense, Stroke, Ui, WidgetInfo};
use matiz_nucleo::relato::Assunto;
use matiz_nucleo::{Forma, Montagem, Suporte, TipoDispositivo, TipoPeca};

pub struct Relato {
    assunto: Assunto,
    /// O que a pessoa escreveu: vai so no titulo da pagina, nunca no relatorio.
    titulo: String,
    texto: String,
    editado: bool,
    abriu: bool,
    /// De qual estado o texto foi feito, para nao refazer a cada quadro.
    feito_de: Option<(u64, usize, Assunto)>,
}

impl Relato {
    pub fn problema() -> Self {
        Self { assunto: Assunto::Problema, titulo: String::new(), texto: String::new(), editado: false, abriu: false, feito_de: None }
    }

    pub fn dispositivo(modelo: &str) -> Self {
        Self { assunto: Assunto::Dispositivo, titulo: modelo.trim().into(), ..Self::problema() }
    }
}

const LARGURA: f32 = 620.0;

pub fn mostrar(ui: &Ui, n: &mut Nucleo) {
    let Some(mut r) = n.paginas.relato.take() else { return };
    n.pedir_inventario();
    let agora = Some((n.modelo.revisao, n.inventario().len(), r.assunto));
    if r.editado {
        r.feito_de = None;
    } else if r.feito_de != agora {
        r.feito_de = agora;
        let windows = win::versao_do_windows();
        r.texto = n.estado().map_or_else(|| verificacao::relatorio_sem_servico(&windows), |e| verificacao::relatorio(e, n.inventario(), r.assunto, &windows));
    }
    let tela = ui.ctx().content_rect();
    let moldura = egui::Frame::new().fill(tema::SUPERFICIE).stroke(Stroke::new(1.0, tema::LINHA_FORTE)).corner_radius(10).inner_margin(Margin::same(22)).shadow(ui.visuals().window_shadow);
    let m = egui::Modal::new(Id::unique("relato")).backdrop_color(Color32::from_black_alpha(170)).frame(moldura).show(ui.ctx(), |ui| {
        ui.set_width(LARGURA.min(tela.width() - 84.0));
        ui.spacing_mut().item_spacing.y = 10.0;
        conteudo(ui, n, &mut r, tela.height())
    });
    if !(m.inner || m.should_close()) {
        n.paginas.relato = Some(r);
    }
}

/// Verdadeiro para fechar.
fn conteudo(ui: &mut Ui, n: &mut Nucleo, r: &mut Relato, altura: f32) -> bool {
    let mut fechar = false;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Relatar problema ou pedir suporte").font(tema::forte(17.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| fechar = componentes::botao_icone(ui, Icone::Fechar, "Fechar").clicked());
    });
    if segmentos(ui, "assunto", &mut r.assunto, &[(Assunto::Problema, "Algo não funcionou"), (Assunto::Dispositivo, "Meu dispositivo não aparece ou não é controlado")]) {
        (r.titulo, r.editado, r.abriu) = (String::new(), false, false);
    }
    let dispositivo = r.assunto == Assunto::Dispositivo;
    let (pergunta, exemplo) = if dispositivo { ("Qual é a marca e o modelo?", "Corsair K70 RGB") } else { ("O que aconteceu, em poucas palavras?", "As fans piscam quando abro um jogo") };
    ui.label(egui::RichText::new(pergunta).size(13.0));
    campo(ui, "titulo", &mut r.titulo, exemplo, 120);
    if dispositivo {
        let achados: Vec<String> = n.inventario().iter().filter(|x| matches!(x.suporte, Suporte::SemSuporte(_))).map(|x| format!("{} {}", x.fabricante, x.nome).trim().to_string()).take(6).collect();
        if !achados.is_empty() {
            let opcoes: Vec<(usize, &str)> = achados.iter().map(String::as_str).enumerate().collect();
            let mut atual = achados.iter().position(|a| *a == r.titulo).unwrap_or(usize::MAX);
            ui.horizontal_wrapped(|ui| {
                componentes::rotulo_curto(ui, "Vimos neste PC:", tema::TEXTO_3);
            });
            if pilulas(ui, "achados", &mut atual, &opcoes) {
                if let Some(a) = achados.get(atual) {
                    r.titulo = a.clone();
                }
            }
        }
    }
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Relatório técnico").size(13.0));
        if r.editado && Botao::novo("Desfazer as mudanças").estilo(Estilo::Discreto).mostrar(ui).clicked() {
            r.editado = false;
        }
    });
    componentes::paragrafo(ui, "É só isto que sai daqui, e só se você quiser. Pode apagar ou mudar o que preferir. Nada de número de série, nome, endereço ou porta.", 12.0, tema::TEXTO_3);
    let caixa = (altura - if dispositivo { 470.0 } else { 410.0 }).clamp(90.0, 260.0);
    egui::Frame::new().fill(tema::POCO).stroke(Stroke::new(1.0, tema::LINHA)).corner_radius(tema::RAIO_CONTROLE).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("relatorio").max_height(caixa).min_scrolled_height(caixa).auto_shrink([false, false]).show(ui, |ui| {
            let t = ui.add(egui::TextEdit::multiline(&mut r.texto).id(Id::unique("texto do relatorio")).frame(egui::Frame::NONE).margin(Margin::ZERO).font(egui::FontId::monospace(12.0)).text_color(tema::TEXTO_2).desired_width(f32::INFINITY).desired_rows(6));
            r.editado |= t.changed();
        });
    });
    let endereco = n.endereco_do_relato(r.assunto, &r.titulo);
    if endereco.is_some() {
        let texto = if r.abriu { "Relatório copiado. Na página que abriu no navegador, clique no campo do relatório e cole com Ctrl+V. Depois revise e publique." } else { "O botão copia o relatório e abre uma página pública no navegador. É preciso ter uma conta gratuita no GitHub; lá, cole o relatório com Ctrl+V." };
        nota(ui, if r.abriu { Icone::Confere } else { Icone::Info }, if r.abriu { tema::BOM } else { tema::TEXTO_2 }, texto);
    } else {
        componentes::paragrafo(ui, "Mande o arquivo para quem cuida do Matiz e conte na mensagem o que aconteceu. Aqui nada é enviado.", 12.5, tema::TEXTO_2);
    }
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let escreveu = !r.titulo.trim().is_empty();
        if let Some(url) = &endereco {
            let b = ui.add_enabled_ui(escreveu, |ui| Botao::novo("Continuar no GitHub").estilo(if escreveu { Estilo::Principal } else { Estilo::Normal }).mostrar(ui)).inner;
            if b.on_disabled_hover_text(pergunta).clicked() {
                ui.ctx().copy_text(r.texto.clone());
                r.abriu = true;
                if !n.abrir_pagina(url) {
                    n.avisar("Não foi possível abrir o navegador. O relatório está copiado.");
                }
            }
        }
        let principal = endereco.is_none();
        ui.add_enabled_ui(!n.salvando(), |ui| {
            if Botao::novo("Salvar em arquivo…").estilo(if principal { Estilo::Principal } else { Estilo::Normal }).mostrar(ui).clicked() {
                n.salvar_relatorio(r.texto.clone());
            }
        });
        if Botao::novo("Copiar").icone(Icone::Duplicar).estilo(Estilo::Discreto).mostrar(ui).clicked() {
            ui.ctx().copy_text(r.texto.clone());
            n.avisar("Relatório copiado.");
        }
    });
    fechar
}

// ---------------------------------------------------------------- adicionar

/// O que o painel de "Adicionar" esta mostrando.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Adicionar {
    Caminhos,
    Saidas,
}

/// Um caminho: icone, titulo, uma frase e a seta.
fn caminho(ui: &mut Ui, icone: Icone, titulo: &str, texto: &str) -> bool {
    let ativo = ui.is_enabled();
    let largura = ui.available_width();
    let g = ui.painter().layout(texto.to_owned(), tema::fonte(12.0), if ativo { tema::TEXTO_2 } else { tema::TEXTO_3 }, largura - 66.0 - 36.0);
    let altura = (g.size().y + 42.0).max(66.0);
    let (r, resp) = ui.allocate_exact_size(vec2(largura, altura), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, ativo, format!("{titulo}. {texto}")));
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(tema::RAIO), tema::tingir(tema::CONTROLE, tema::CONTROLE_ALTO, h));
    ladrilho(ui, pos2(r.left() + 34.0, r.center().y), 40.0, icone, if ativo { tema::TEXTO } else { tema::TEXTO_3 });
    let y = r.center().y - (g.size().y + 20.0) / 2.0;
    componentes::escrever(p, Rect::from_min_size(pos2(r.left() + 66.0, y), vec2(largura - 102.0, 17.0)), Align::Min, titulo, tema::forte(13.5), tema::TEXTO);
    p.galley(pos2(r.left() + 66.0, y + 20.0), g, tema::TEXTO_2);
    icones::desenhar(p, Icone::Adiante, pos2(r.right() - 20.0, r.center().y), 16.0, tema::TEXTO_2);
    componentes::anel_de_foco(ui, &resp, r, tema::RAIO);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Saidas de placa em que se pode dizer o que esta ligado: dispositivo, zona, nome e resumo.
fn saidas(n: &Nucleo) -> Vec<(String, String, String, String)> {
    let Some(e) = n.estado() else { return Vec::new() };
    let mut v = Vec::new();
    for d in e.dispositivos.iter().filter(|d| !matches!(d.situacao, matiz_nucleo::Situacao::AguardandoConfirmacao)) {
        let cfg = e.config.dispositivos.get(&d.info.id);
        for z in d.info.zonas.iter().filter(|z| z.redimensionavel.is_some()) {
            let c = cfg.and_then(|c| c.zonas.get(&z.id));
            let resumo = match c {
                Some(c) if c.vazia => "Marcada como vazia".into(),
                Some(c) if c.montagem.is_some() => c.montagem.as_ref().map(super::descobrir::descrever).unwrap_or_default(),
                _ => "Ainda sem nada informado".to_string(),
            };
            v.push((d.info.id.clone(), z.id.clone(), verificacao::nome_da_saida(&z.nome).to_string(), resumo));
        }
    }
    v
}

pub fn adicionar(ui: &mut Ui, n: &mut Nucleo) {
    let Some(onde) = n.paginas.adicionar else { return };
    let saidas = saidas(n);
    componentes::cartao(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        ui.horizontal(|ui| {
            let largura = ui.available_width() - 42.0;
            ui.allocate_ui_with_layout(vec2(largura, 32.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(largura);
                componentes::rotulo(ui, if onde == Adicionar::Caminhos { "O que você quer adicionar?" } else { "Em qual saída está ligado?" }, tema::forte(16.0), tema::TEXTO);
            });
            if componentes::botao_icone(ui, Icone::Fechar, "Fechar").clicked() {
                n.paginas.adicionar = None;
            }
        });
        match onde {
            Adicionar::Caminhos => {
                let tem = !saidas.is_empty();
                let texto = if tem { "Você diz o que é, o formato e quantos LEDs tem." } else { "Nenhuma placa-mãe com saída de LED controlada pelo Matiz foi encontrada." };
                let placa = ui.add_enabled_ui(tem, |ui| caminho(ui, Icone::PlacaMae, "Fan, fita ou bomba ligada na placa-mãe", texto)).inner;
                if placa {
                    match saidas.as_slice() {
                        [uma] => abrir_saida(n, &uma.0, &uma.1),
                        _ => n.paginas.adicionar = Some(Adicionar::Saidas),
                    }
                }
                if caminho(ui, Icone::Fita, "Fita com WLED ou Arduino", "Um controlador na sua rede ou uma placa na USB.") {
                    n.paginas.adicionar = None;
                    n.paginas.manual = Some(Default::default());
                }
                if caminho(ui, Icone::Inseto, "Meu dispositivo não está aqui", "Peça suporte ao modelo. O relatório já vem pronto.") {
                    n.paginas.adicionar = None;
                    n.paginas.relato = Some(Relato::dispositivo(""));
                }
            }
            Adicionar::Saidas => {
                componentes::paragrafo(ui, "O nome está escrito na placa, ao lado do encaixe. Se não souber, use Descobrir na aba Zonas.", 12.5, tema::TEXTO_2);
                for (id, zona, nome, resumo) in &saidas {
                    if caminho(ui, Icone::Fita, nome, resumo) {
                        abrir_saida(n, id, zona);
                    }
                }
                if Botao::novo("Voltar").icone(Icone::Esquerda).estilo(Estilo::Discreto).mostrar(ui).clicked() {
                    n.paginas.adicionar = Some(Adicionar::Caminhos);
                }
            }
        }
    });
}

/// Abre os campos da saida na aba Zonas, sem passar pelo teste de cores.
fn abrir_saida(n: &mut Nucleo, id: &str, zona: &str) {
    if let Some(mut cfg) = n.modelo.dispositivo(id) {
        let z = cfg.zonas.entry(zona.to_owned()).or_default();
        if z.vazia {
            z.vazia = false;
            n.definir_dispositivo(id, cfg);
        }
    }
    n.paginas.adicionar = None;
    n.paginas.dispositivo = Some(id.to_owned());
    n.paginas.aba = super::dispositivos::Aba::Zonas;
    n.paginas.montando = Some((id.to_owned(), zona.to_owned()));
    n.paginas.rolar_ate_a_montagem = true;
}

/// Ponto de partida dos campos quando ninguem disse nada ainda: uma fan do tamanho que a saida ja tem.
pub fn montagem_inicial(leds: u16) -> Montagem {
    Montagem { peca: TipoPeca::Fan, forma: Forma::Anel, leds_por_peca: leds.max(1), ..Default::default() }
}

/// Segunda linha de um dispositivo na tabela.
pub fn detalhe(info: &matiz_nucleo::InfoDispositivo) -> String {
    if info.id.starts_with("manual:") {
        return "Adicionado por você".into();
    }
    let t = format!("{} {}", info.fabricante, info.modelo);
    let t = t.trim();
    if t.is_empty() && info.tipo != TipoDispositivo::Outro { info.tipo.nome().into() } else { t.into() }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn pedido_de_suporte_ja_vem_com_o_modelo() {
        let r = Relato::dispositivo("  Corsair K70 ");
        assert_eq!((r.assunto, r.titulo.as_str(), r.editado), (Assunto::Dispositivo, "Corsair K70", false));
        assert_eq!(Relato::problema().assunto, Assunto::Problema);
    }

    #[test]
    fn cadastrado_nao_mostra_linha_vazia() {
        let e = crate::simulacao::estado_inicial();
        let mut i = e.dispositivos[0].info.clone();
        assert!(detalhe(&i).starts_with("MSI "));
        (i.id, i.fabricante, i.modelo) = ("manual:a1".into(), String::new(), String::new());
        assert_eq!(detalhe(&i), "Adicionado por você");
    }
}
