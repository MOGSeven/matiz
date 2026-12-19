//! Paginas da interface e o que elas tem em comum.
mod assistente;
mod descobrir;
mod dispositivos;
mod estudio;
mod inicio;
mod manual;
mod mapa;
mod presets;
mod relato;
mod sistema;

pub use assistente::{mostrar as assistente, Assistente};
pub use descobrir::Teste;
pub use estudio::pedir_saida;
pub use relato::{mostrar as relato, Relato};

use crate::app::Nucleo;
use crate::componentes::{self, anel_de_foco, Botao, Estilo};
use crate::icones::{self, Icone};
use crate::{arte, bateria, previa, tema};
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, CursorIcon, Id, Layout, Margin, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, Role};
use matiz_nucleo::efeitos as motor;
use matiz_nucleo::{AlivioJogo, Bateria, Cor, Estado, EstadoDispositivo, Iluminacao, Pedido, Posicao};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pagina {
    Inicio,
    Presets,
    Estudio,
    Dispositivos,
    Mapa,
    Sistema,
}

impl Pagina {
    /// Escolher (Presets) e criar (Estudio) vem antes do que se ajusta uma vez.
    pub const TODAS: [Pagina; 6] = [Pagina::Inicio, Pagina::Presets, Pagina::Estudio, Pagina::Dispositivos, Pagina::Mapa, Pagina::Sistema];

    pub fn nome(self) -> &'static str {
        match self {
            Pagina::Inicio => "Início",
            Pagina::Dispositivos => "Dispositivos",
            Pagina::Presets => "Presets",
            Pagina::Estudio => "Estúdio",
            Pagina::Mapa => "Mapa",
            Pagina::Sistema => "Sistema",
        }
    }

    pub fn icone(self) -> Icone {
        match self {
            Pagina::Inicio => Icone::Inicio,
            Pagina::Dispositivos => Icone::Dispositivos,
            Pagina::Presets => Icone::Presets,
            Pagina::Estudio => Icone::Estudio,
            Pagina::Mapa => Icone::Mapa,
            Pagina::Sistema => Icone::Sistema,
        }
    }

    pub fn de_nome(nome: &str) -> Option<Self> {
        let simples = |t: &str| t.to_lowercase().replace('í', "i").replace('ú', "u");
        Self::TODAS.into_iter().find(|p| simples(p.nome()) == simples(nome))
    }
}

/// O que cada pagina lembra enquanto a janela esta aberta.
#[derive(Default)]
pub struct Memoria {
    pub dispositivo: Option<String>,
    pub aba: dispositivos::Aba,
    /// Onde os presets sao aplicados; `None` = em tudo.
    pub alvo: Option<String>,
    pub presets: presets::Memoria,
    pub estudio: Option<estudio::Rascunho>,
    pub palco_do_estudio: estudio::Memoria,
    pub excluir_preset: Option<String>,
    /// Cor escolhida para gravar em cada dispositivo, e o pedido de confirmacao aberto.
    pub cor_de_inicio: HashMap<String, Cor>,
    pub confirmar_gravacao: Option<(String, Cor)>,
    pub no_mapa: Option<String>,
    pub onda_de_teste: Option<bool>,
    /// Enquanto o campo do apelido esta em edicao.
    pub apelido: Option<(String, String)>,
    /// Aberto por cima de tudo: primeiros passos ou a descoberta de uma saida.
    pub assistente: Option<Assistente>,
    /// Cadastro ou edicao em andamento.
    pub manual: Option<manual::Formulario>,
    /// Chave e nome.
    pub excluir_manual: Option<(String, String)>,
    /// Dispositivo e a caixa de ciencia.
    pub confirmar_modelo: Option<(String, bool)>,
    /// Zona com a montagem aberta para editar a mao.
    pub montando: Option<(String, String)>,
    pub rolar_ate_a_montagem: bool,
    pub adicionar: Option<relato::Adicionar>,
    /// Janela de relato, por cima de qualquer tela.
    pub relato: Option<Relato>,
}

pub fn mostrar(pagina: Pagina, ui: &mut Ui, n: &mut Nucleo) {
    match pagina {
        Pagina::Inicio => inicio::mostrar(ui, n),
        Pagina::Dispositivos => dispositivos::mostrar(ui, n),
        Pagina::Presets => presets::mostrar(ui, n),
        Pagina::Estudio => estudio::mostrar(ui, n),
        Pagina::Mapa => mapa::mostrar(ui, n),
        Pagina::Sistema => sistema::mostrar(ui, n),
    }
    manual::confirmar_exclusao(ui, n);
    presets::dialogos(ui, n);
    confirmar_exclusao(ui, n);
}

const MARGEM: f32 = 28.0;

/// Titulo da pagina com controles a direita. Devolve a area que sobra para o conteudo, ja com margens.
fn cabecalho(ui: &mut Ui, titulo: &str, explicacao: &str, largura_direita: f32, direita: impl FnOnce(&mut Ui)) -> Rect {
    let tudo = ui.available_rect_before_wrap();
    let area = Rect::from_min_max(tudo.min + vec2(MARGEM, 22.0), tudo.max - vec2(MARGEM, 0.0));
    let topo = area.with_max_y(area.top() + 50.0);
    let textos = topo.with_max_x((topo.right() - largura_direita - 16.0).max(topo.left() + 60.0));
    componentes::escrever(ui.painter(), textos.with_max_y(topo.top() + 30.0), Align::Min, titulo, tema::titulo(24.0), tema::TEXTO);
    componentes::escrever(ui.painter(), textos.with_min_y(topo.top() + 31.0), Align::Min, explicacao, tema::fonte(13.0), tema::TEXTO_2);
    let canto = topo.with_min_x(topo.right() - largura_direita);
    direita(&mut ui.new_child(UiBuilder::new().id_salt("cabecalho").max_rect(canto).layout(Layout::right_to_left(Align::Center))));
    Rect::from_min_max(pos2(area.left(), topo.bottom() + 18.0), area.max)
}

/// Coluna com rolagem propria. O respiro no fim evita conteudo colado na borda da janela.
fn coluna(ui: &mut Ui, area: Rect, sal: &str, conteudo: impl FnOnce(&mut Ui)) {
    // A folga lateral deixa o anel de foco e a barra de rolagem fora do conteudo.
    let mut filho = ui.new_child(UiBuilder::new().id_salt(sal).max_rect(Rect::from_min_max(area.min - vec2(6.0, 4.0), area.max + vec2(6.0, 0.0))).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt(sal).auto_shrink([false, false]).content_margin(Margin { left: 6, right: 6, top: 4, bottom: 0 }).show(&mut filho, |ui| {
        ui.set_width(area.width());
        conteudo(ui);
        ui.add_space(24.0);
    });
}

/// Divide em conteudo e painel lateral.
fn com_painel(area: Rect, painel: f32) -> (Rect, Rect) {
    let corte = area.right() - painel;
    (area.with_max_x(corte - 20.0), area.with_min_x(corte))
}

fn apelido(d: &EstadoDispositivo, n: &Nucleo) -> String {
    let apelido = n.estado().and_then(|e| e.config.dispositivos.get(&d.info.id)).and_then(|c| c.apelido.clone());
    apelido.unwrap_or_else(|| d.info.nome.clone())
}

/// Perifericos para mostrar; vazio quando nao ha nenhum ou o usuario desligou.
fn baterias(n: &Nucleo) -> Vec<Bateria> {
    n.estado().filter(|e| e.config.preferencias.mostrar_baterias).map(|e| e.baterias.clone()).unwrap_or_default()
}

const ALTURA_DA_BATERIA: f32 = 56.0;

fn linhas_de_baterias(largura: f32, quantas: usize) -> usize {
    quantas.div_ceil(((largura + 10.0) / 250.0).floor().clamp(1.0, 4.0) as usize)
}

/// Faixa do Inicio: um cartao por periferico, lado a lado.
fn faixa_de_baterias(ui: &mut Ui, area: Rect, lista: &[Bateria], nivel_fraco: u8) {
    let linhas = linhas_de_baterias(area.width(), lista.len()).max(1);
    let colunas = lista.len().div_ceil(linhas);
    let largura = (area.width() - 10.0 * (colunas as f32 - 1.0)) / colunas as f32;
    for (k, b) in lista.iter().enumerate() {
        let canto = area.min + vec2((k % colunas) as f32 * (largura + 10.0), (k / colunas) as f32 * (ALTURA_DA_BATERIA + 10.0));
        let r = Rect::from_min_size(canto, vec2(largura, ALTURA_DA_BATERIA));
        let resp = ui.interact(r, Id::unique(("bateria", &b.id)), Sense::hover());
        let texto = bateria::texto_do_estado(b);
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {} {texto}", b.nome, bateria::texto_do_nivel(b).unwrap_or_default())));
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(tema::RAIO), tema::SUPERFICIE);
        let vivo = bateria::responde(b);
        icones::desenhar(p, icones::do_tipo(b.tipo), pos2(r.left() + 28.0, r.center().y), 26.0, if vivo { tema::TEXTO } else { tema::TEXTO_3 });
        let usado = componentes::medidor_de_bateria(p, r.shrink2(vec2(16.0, 0.0)), b, nivel_fraco, tema::SUPERFICIE);
        let textos = Rect::from_min_max(pos2(r.left() + 52.0, r.top() + 9.0), pos2(r.right() - 16.0 - usado - 12.0, r.bottom() - 9.0));
        componentes::escrever(p, textos.with_max_y(textos.center().y), Align::Min, &b.nome, tema::forte(13.5), tema::TEXTO);
        componentes::escrever(p, textos.with_min_y(textos.center().y), Align::Min, &texto, tema::fonte(12.0), tema::TEXTO_2);
        resp.on_hover_text(format!("{texto}\n{}", bateria::texto_da_idade(b.idade_s)));
    }
}

/// Nome do efeito e cores que ele usa, para textos e amostras.
fn resumo(i: &Iluminacao) -> (&'static str, &[Cor]) {
    let max = motor::parametros(i.efeito).cores_max;
    (motor::nome(i.efeito), &i.cores[..i.cores.len().min(max)])
}

/// O que o Modo de Jogo esta fazendo agora; nada quando ele nao esta valendo.
fn frase_do_jogo(e: &Estado) -> Option<&'static str> {
    let custosas = e.dispositivos.iter().any(|d| d.info.capacidades.envio_custoso);
    e.modo_jogo_ativo.then_some(match e.config.preferencias.alivio_jogo {
        AlivioJogo::Maximo => "Modo de Jogo ativo: animações pausadas",
        AlivioJogo::Leve if custosas => "Modo de Jogo ativo: memórias paradas, o resto mais leve",
        AlivioJogo::Leve => "Modo de Jogo ativo: animações mais leves",
    })
}

/// Dispositivos que nao seguem o efeito geral, por efeito proprio ou de alguma zona.
fn com_efeito_proprio(n: &Nucleo) -> usize {
    let Some(e) = n.estado() else { return 0 };
    let proprio = |d: &&EstadoDispositivo| {
        let c = e.config.dispositivos.get(&d.info.id);
        c.is_some_and(|c| c.ativo && (!c.sincronizado || c.zonas.values().any(|z| z.iluminacao.is_some())))
    };
    e.dispositivos.iter().filter(proprio).count()
}

/// O PC inteiro com as luzes de agora. Clicar em um dispositivo devolve o id dele.
fn palco(ui: &mut Ui, n: &mut Nucleo, area: Rect) -> Option<String> {
    n.animou |= n.previa.animada;
    let e = n.modelo.estado.as_ref()?;
    palco_de(ui, &n.luz, &n.previa, e, area, Some("Confira os cabos e procure de novo em Sistema."))
}

/// O palco de uma previa qualquer. Sem `vazio_diz`, e so um desenho: as pecas nao respondem ao mouse.
fn palco_de(ui: &mut Ui, luz: &crate::luz::Luz, previa: &previa::Previa, e: &matiz_nucleo::Estado, area: Rect, vazio_diz: Option<&str>) -> Option<String> {
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::same(10), tema::POCO);
    if e.dispositivos.is_empty() {
        vazio(ui, area, "Nenhum dispositivo encontrado", vazio_diz.unwrap_or("Veja o efeito em Teclado e fita."));
        return None;
    }
    let dentro = area.shrink2(vec2((area.width() * 0.03).min(28.0), (area.height() * 0.045).min(20.0)));
    let mut clicado = None;
    for (d, posicao) in e.dispositivos.iter().zip(previa::posicoes_de_desenho(e)) {
        let r = no_desenho(dentro, &posicao);
        let folga = (r.width().min(r.height()) * 0.05).min(10.0);
        let cfg = e.config.dispositivos.get(&d.info.id);
        let nome = cfg.and_then(|c| c.apelido.as_deref()).unwrap_or(&d.info.nome);
        let saidas = previa::saidas(&e.config, &d.info);
        if vazio_diz.is_none() {
            arte::desenhar(&p, luz, r.shrink(folga), &d.info, &saidas, previa.cores(&d.info.id).unwrap_or_default());
            continue;
        }
        let resp = ui.interact(r, Id::unique(("palco", &d.info.id)), Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, nome));
        let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
        if h > 0.0 {
            p.rect_filled(r, CornerRadius::same(tema::RAIO), Color32::from_white_alpha((9.0 * h) as u8));
        }
        arte::desenhar(&p, luz, r.shrink(folga), &d.info, &saidas, previa.cores(&d.info.id).unwrap_or_default());
        anel_de_foco(ui, &resp, r.shrink(3.0), tema::RAIO);
        let i = cfg.map_or(&e.config.global, |c| if c.sincronizado { &e.config.global } else { &c.iluminacao });
        let dica = if cfg.is_some_and(|c| !c.ativo) { format!("{nome}\nFora do controle do Matiz") } else { format!("{nome}\n{}", motor::nome(i.efeito)) };
        if resp.on_hover_text(dica).on_hover_cursor(CursorIcon::PointingHand).clicked() {
            clicado = Some(d.info.id.clone());
        }
    }
    clicado
}

fn no_desenho(area: Rect, p: &Posicao) -> Rect {
    Rect::from_min_size(area.min + vec2(p.x, p.y) * area.size(), vec2(p.largura, p.altura) * area.size())
}

fn vazio(ui: &Ui, area: Rect, titulo: &str, texto: &str) {
    let p = ui.painter();
    let c = area.center();
    icones::desenhar(p, Icone::Dispositivos, c - vec2(0.0, 40.0), 34.0, tema::TEXTO_3);
    let linha = |y: f32| Rect::from_center_size(c + vec2(0.0, y), vec2(area.width() - 24.0, 22.0));
    componentes::escrever(p, linha(0.0), Align::Center, titulo, tema::forte(15.0), tema::TEXTO);
    componentes::escrever(p, linha(24.0), Align::Center, texto, tema::fonte(13.0), tema::TEXTO_2);
}

struct Dialogo<'a> {
    titulo: &'a str,
    confirmar: &'a str,
    estilo: Estilo,
    /// Terceiro caminho, entre cancelar e confirmar.
    outra: Option<&'a str>,
    /// Falso enquanto falta algo para confirmar.
    pode: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Escolha {
    Confirmar,
    Outra,
    Cancelar,
}

/// Dialogo no centro da janela. `None` enquanto esta aberto.
fn dialogo_com(ui: &Ui, d: Dialogo, conteudo: impl FnOnce(&mut Ui)) -> Option<Escolha> {
    let moldura = egui::Frame::new().fill(tema::SUPERFICIE).stroke(Stroke::new(1.0, tema::LINHA_FORTE)).corner_radius(10).inner_margin(Margin::same(22)).shadow(ui.visuals().window_shadow);
    let m = egui::Modal::new(Id::unique("dialogo")).backdrop_color(Color32::from_black_alpha(170)).frame(moldura).show(ui.ctx(), |ui| {
        ui.set_width(400.0);
        ui.spacing_mut().item_spacing.y = 12.0;
        ui.label(egui::RichText::new(d.titulo).font(tema::forte(17.0)));
        conteudo(ui);
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
            let sim = ui.add_enabled_ui(d.pode, |ui| Botao::novo(d.confirmar).estilo(if d.pode { d.estilo } else { Estilo::Normal }).mostrar(ui).clicked()).inner;
            let outra = d.outra.is_some_and(|t| Botao::novo(t).estilo(Estilo::Perigo).mostrar(ui).clicked());
            let nao = componentes::botao(ui, "Cancelar");
            // O foco comeca no botao que nao faz nada, a menos que o conteudo ja tenha pedido.
            if ui.memory(|m| m.focused().is_none()) {
                nao.request_focus();
            }
            let enter = d.pode && ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if sim || enter {
                Some(Escolha::Confirmar)
            } else if outra {
                Some(Escolha::Outra)
            } else {
                nao.clicked().then_some(Escolha::Cancelar)
            }
        })
        .inner
    });
    m.inner.or(m.should_close().then_some(Escolha::Cancelar))
}

/// O chip de algumas placas so executa a base, e as vezes outro efeito parecido. Explica e oferece a saida.
fn aviso_do_chip(ui: &mut Ui, n: &mut Nucleo, alvo: Option<&str>, i: &Iluminacao) {
    let Some(e) = n.estado() else { return };
    let camadas = i.camadas.iter().any(|c| c.ativa);
    let achado = e.dispositivos.iter().filter_map(|d| {
        let cfg = n.modelo.dispositivo(&d.info.id)?;
        let segue = alvo.map_or(cfg.sincronizado && cfg.ativo, |id| id == d.info.id);
        let chip = previa::no_chip(&d.info, &cfg, i);
        chip.filter(|_| segue).map(|c| (d.info.id.clone(), apelido(d, n), motor::nome(c.efeito), cfg))
    });
    let Some((id, nome, mostra, mut cfg)) = achado.into_iter().next() else { return };
    let texto = if camadas { format!("Em {nome}, o chip faz um efeito só: mostra {mostra}, sem o resto.") } else { format!("Em {nome}, o chip não tem este efeito e mostra {mostra}.") };
    let dica = "As fans passam a mostrar tudo, junto com o resto do PC.\nSe piscarem, desligue em Dispositivos, aba Ajustes.";
    if componentes::nota_com_acao(ui, Icone::Info, tema::TEXTO_2, &texto, "Ligar a sincronia nas fans", dica) {
        cfg.quadro_a_quadro = true;
        n.definir_dispositivo(&id, cfg);
        n.avisar("Sincronia ligada. Se as fans piscarem, desligue em Dispositivos, aba Ajustes.");
    }
}

/// "Aurora com 2 camadas", para textos.
fn descrever(i: &Iluminacao) -> String {
    match i.camadas.iter().filter(|c| c.ativa).count() {
        0 => motor::nome(i.efeito).into(),
        1 => format!("{} com 1 camada", motor::nome(i.efeito)),
        q => format!("{} com {q} camadas", motor::nome(i.efeito)),
    }
}

fn confirmar_exclusao(ui: &Ui, n: &mut Nucleo) {
    let Some(nome) = n.paginas.excluir_preset.clone() else { return };
    let titulo = format!("Excluir “{nome}”?");
    let r = dialogo_com(ui, Dialogo { titulo: &titulo, confirmar: "Excluir preset", estilo: Estilo::Perigo, outra: None, pode: true }, |ui| {
        componentes::paragrafo(ui, "As luzes continuam como estão; só o preset salvo deixa de existir.", 13.5, tema::TEXTO_2);
    });
    if let Some(r) = r {
        n.paginas.excluir_preset = None;
        if r == Escolha::Confirmar {
            n.pedir(Pedido::ExcluirPreset { nome });
        }
    }
}

fn ladrilho(ui: &Ui, centro: egui::Pos2, lado: f32, icone: Icone, cor: Color32) {
    let r = Rect::from_center_size(centro, vec2(lado, lado));
    ui.painter().rect(r, CornerRadius::same(tema::RAIO), tema::FUNDO, Stroke::new(1.0, tema::LINHA), StrokeKind::Inside);
    icones::desenhar(ui.painter(), icone, centro, lado * 0.58, cor);
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn pagina_pelo_nome_com_ou_sem_acento() {
        for p in Pagina::TODAS {
            assert_eq!(Pagina::de_nome(p.nome()), Some(p));
        }
        assert_eq!(Pagina::de_nome("inicio"), Some(Pagina::Inicio));
        assert_eq!(Pagina::de_nome("x"), None);
    }
}
