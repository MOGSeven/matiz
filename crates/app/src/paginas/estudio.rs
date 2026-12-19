//! Estudio: monta um efeito proprio empilhando camadas, com a previa ao vivo.
use super::{aviso_do_chip, cabecalho, coluna, com_efeito_proprio, com_painel, dialogo_com, frase_do_jogo, palco_de, presets, Dialogo, Escolha, Pagina};
use crate::app::{contorno_de_escolha, Nucleo};
use crate::componentes::{self, alavanca, anel_de_foco, cartao, Botao, Estilo};
use crate::editor::{self, Modo};
use crate::estudio::{self, como_efeito, de_efeito, nome_da_mistura, nome_livre, Estudio, Saida, MISTURAS};
use crate::icones::{self, Icone};
use crate::previa::{self, Previa};
use crate::{arte, modelo, tema};
use eframe::egui::{self, pos2, vec2, Align, CornerRadius, CursorIcon, Id, Key, Layout, Modifiers, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo};
use matiz_nucleo::efeitos::{self as motor, Ponto, TODOS};
use matiz_nucleo::{Camada, Capacidades, Cor, Iluminacao, InfoDispositivo, Led, Pedido, TipoDispositivo, TipoEfeito, Zona};
use std::sync::LazyLock;

pub type Rascunho = Estudio<Pagina>;

/// O que a pagina guarda alem do rascunho.
#[derive(Default)]
pub struct Memoria {
    generico: bool,
    previa: Previa,
    vista: Option<(u64, u64)>,
    /// Nome sendo digitado no dialogo de salvar.
    pub salvando: Option<String>,
}

const ALTURA_DA_LINHA: f32 = 54.0;

pub fn mostrar(ui: &mut Ui, n: &mut Nucleo) {
    if n.estado().is_none() {
        return;
    }
    let global = n.modelo.global();
    let mut e = n.paginas.estudio.take().unwrap_or_else(|| Estudio::novo(global.clone(), ""));
    atalhos(ui, &mut e);

    let explicacao = if e.sujo() { "Mudanças ainda não salvas." } else { "Empilhe efeitos e crie o seu." };
    let area = cabecalho(ui, "Estúdio", explicacao, 520.0, |ui| barra(ui, n, &mut e));
    let (esquerda, direita) = com_painel(area, (area.width() * 0.33).clamp(304.0, 384.0));

    // As camadas aparecem inteiras sempre que couber; a previa fica com o resto.
    let linhas = e.rascunho().camadas.len() as f32 + 1.0;
    let lista = linhas * (ALTURA_DA_LINHA + 6.0) + 70.0;
    let altura = (esquerda.height() - 48.0 - lista).min(esquerda.width() * 0.56).max((esquerda.height() * 0.34).max(190.0));
    let quadro = Rect::from_min_size(esquerda.min, vec2(esquerda.width(), altura));
    pintar_previa(ui, n, &e, quadro);
    let controles = Rect::from_min_size(pos2(quadro.left(), quadro.bottom() + 8.0), vec2(quadro.width(), 34.0));
    controles_da_previa(ui, n, &mut e, controles);
    coluna(ui, Rect::from_min_max(pos2(esquerda.left(), controles.bottom() + 12.0), esquerda.max), "camadas", |ui| camadas(ui, n, &mut e));
    coluna(ui, direita, "ajustes", |ui| ajustes(ui, n, &mut e));

    if let Some(i) = e.para_as_luzes(&n.modelo.global()) {
        n.definir_global(i);
    }
    n.paginas.estudio = Some(e);
    salvar(ui, n);
    sair_sem_salvar(ui, n);
}

/// Pode trocar de pagina ou fechar? Quando nao, o aviso fica na tela e decide.
pub fn pedir_saida(n: &mut Nucleo, destino: Saida<Pagina>) -> bool {
    let Some(e) = &mut n.paginas.estudio else { return true };
    if e.sujo() {
        e.saindo = Some(destino);
        return false;
    }
    encerrar(n);
    true
}

/// Fecha o Estudio e devolve as luzes, se for o caso.
fn encerrar(n: &mut Nucleo) {
    if let Some(mut e) = n.paginas.estudio.take() {
        if let Some(i) = e.sair(&n.modelo.global()) {
            n.definir_global(i);
        }
    }
    n.paginas.palco_do_estudio = Memoria::default();
}

fn seguir(n: &mut Nucleo, destino: Saida<Pagina>) {
    encerrar(n);
    match destino {
        Saida::Pagina(p) => n.ir_para = Some(p),
        Saida::Fechar => n.fechar = true,
        Saida::Atualizar => n.atualizar = true,
    }
}

fn atalhos(ui: &Ui, e: &mut Rascunho) {
    // Dentro de um campo de texto, Ctrl+Z e do texto.
    if ui.ctx().text_edit_focused() || e.saindo.is_some() {
        return;
    }
    let (desfazer, refazer) = ui.input_mut(|i| {
        let refazer = i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y);
        (i.consume_key(Modifiers::COMMAND, Key::Z), refazer)
    });
    if desfazer {
        e.desfazer();
    }
    if refazer {
        e.refazer();
    }
}

/// Enquanto o mouse esta apertado, todas as mudancas sao um gesto so.
fn gesto(ui: &Ui) -> Option<u64> {
    ui.input(|i| i.pointer.any_down().then(|| i.pointer.press_start_time()).flatten().map(f64::to_bits))
}

fn barra(ui: &mut Ui, n: &mut Nucleo, e: &mut Rascunho) {
    ui.spacing_mut().item_spacing.x = 6.0;
    if Botao::novo("Salvar preset").estilo(Estilo::Principal).mostrar(ui).clicked() {
        let usados = presets::nomes(n);
        let nome = if e.nome.is_empty() { nome_livre("", usados.iter().map(String::as_str)) } else { e.nome.clone() };
        n.paginas.palco_do_estudio.salvando = Some(nome);
    }
    let r = Botao::novo("Começar de").mostrar(ui);
    egui::Popup::menu(&r).width(250.0).gap(4.0).show(|ui| comecar(ui, n, e));
    if Botao::novo("Surpreenda-me").icone(Icone::Dado).mostrar(ui).on_hover_text("Uma combinação pronta, ao acaso. Não gostou? Desfaça ou tente outra").clicked() {
        let semente = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
        e.mudar(estudio::surpresa(semente), None);
        e.selecionada = 0;
    }
    ui.add_enabled_ui(e.pode_refazer(), |ui| {
        if componentes::botao_icone(ui, Icone::Refazer, "Refazer (Ctrl+Y)").clicked() {
            e.refazer();
        }
    });
    ui.add_enabled_ui(e.pode_desfazer(), |ui| {
        if componentes::botao_icone(ui, Icone::Desfazer, "Desfazer (Ctrl+Z)").clicked() {
            e.desfazer();
        }
    });
}

fn comecar(ui: &mut Ui, n: &Nucleo, e: &mut Rascunho) {
    ui.spacing_mut().item_spacing.y = 2.0;
    if componentes::item_de_menu(ui, "Vazio", false).clicked() {
        e.comecar_de(Iluminacao::fixa(Cor::PRETO), "");
    }
    if componentes::item_de_menu(ui, "Efeito das luzes agora", false).clicked() {
        e.comecar_de(n.modelo.global(), "");
    }
    ui.add_space(3.0);
    componentes::divisoria(ui);
    ui.add_space(3.0);
    egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
        for (p, do_usuario) in presets::todos(n) {
            if componentes::item_de_menu(ui, &p.nome, false).clicked() {
                let usados = presets::nomes(n);
                let nome = if do_usuario { p.nome.clone() } else { nome_livre(&p.nome, usados.iter().map(String::as_str)) };
                e.comecar_de(p.iluminacao, &nome);
            }
        }
    });
}

// ---------------------------------------------------------------- previa

/// Um teclado e uma fita comuns, para quem quer ver o efeito alem das proprias pecas.
static GENERICOS: LazyLock<[InfoDispositivo; 2]> = LazyLock::new(|| {
    let novo = |tipo, leds: Vec<Led>| InfoDispositivo {
        id: String::new(),
        nome: String::new(),
        fabricante: String::new(),
        modelo: String::new(),
        tipo,
        conexao: String::new(),
        firmware: None,
        zonas: vec![Zona { id: "leds".into(), leds, ..Default::default() }],
        capacidades: Capacidades::default(),
    };
    let teclas = (0..6).flat_map(|y| (0..18).map(move |x| Led { nome: String::new(), x: x as f32 / 17.0, y: y as f32 / 5.0 })).collect();
    [novo(TipoDispositivo::Teclado, teclas), novo(TipoDispositivo::Fita, modelo::linha_de_leds(54))]
});

fn pintar_previa(ui: &mut Ui, n: &mut Nucleo, e: &Rascunho, r: Rect) {
    let Some(estado) = n.modelo.estado.as_ref() else { return };
    n.animou |= motor::animado(e.rascunho());
    let m = &mut n.paginas.palco_do_estudio;
    if m.generico {
        let p = ui.painter_at(r);
        p.rect_filled(r, CornerRadius::same(10), tema::POCO);
        let dentro = r.shrink2(vec2(34.0, 22.0));
        let corte = dentro.top() + dentro.height() * 0.80;
        let ctx = previa::contexto(estado);
        for (info, area) in GENERICOS.iter().zip([dentro.with_max_y(corte - 12.0), dentro.with_min_y(corte + 6.0)]) {
            let pontos: Vec<Ponto> = info.zonas[0].leds.iter().map(|l| Ponto { x: l.x, y: l.y }).collect();
            let mut cores = vec![Vec::new()];
            motor::calcular(e.rascunho(), n.t, &pontos, &ctx, &mut cores[0]);
            arte::desenhar(&p, &n.luz, area, info, &[], &cores);
        }
        return;
    }
    // O PC como ele ficaria, mesmo com a alavanca desligada: o estado real, com o rascunho no lugar do efeito geral.
    let agora = (n.modelo.revisao, e.versao);
    if m.vista != Some(agora) {
        m.vista = Some(agora);
        let mut futuro = estado.clone();
        futuro.config.global = e.rascunho().clone();
        futuro.config.ligado = true;
        // Aqui se cria: a tela continua viva mesmo com as luzes pausadas por um jogo.
        futuro.modo_jogo_ativo = false;
        m.previa.atualizar(&futuro, n.modelo.revisao.wrapping_mul(1 << 20).wrapping_add(e.versao));
    }
    m.previa.calcular(n.t);
    palco_de(ui, &n.luz, &m.previa, estado, r, None);
}

fn controles_da_previa(ui: &mut Ui, n: &mut Nucleo, e: &mut Rascunho, r: Rect) {
    let mut esquerda = ui.new_child(UiBuilder::new().id_salt("palco").max_rect(r.with_max_x(r.left() + (r.width() * 0.5).min(270.0))));
    componentes::segmentos(&mut esquerda, "palco", &mut n.paginas.palco_do_estudio.generico, &[(false, "Seu PC"), (true, "Teclado e fita")]);
    let mut direita = ui.new_child(UiBuilder::new().id_salt("ao vivo").max_rect(r).layout(Layout::right_to_left(Align::Center)));
    let mut vivo = e.mostrando();
    if alavanca(&mut direita, &mut vivo, "Mostrar nas luzes").changed() {
        if let Some(i) = e.definir_mostrar(vivo, &n.modelo.global()) {
            n.definir_global(i);
        }
    }
    let apagadas = n.estado().is_some_and(|e| !e.config.ligado);
    let dica = if vivo { "Cada mudança aparece no PC na hora. Ao sair sem salvar, as luzes voltam a ser como antes." } else { "Você vê só na tela; as luzes do PC não mudam." };
    direita.label(egui::RichText::new("Mostrar nas luzes").size(13.0).color(tema::TEXTO_2)).on_hover_text(dica);
    if vivo && apagadas && Botao::novo("Acender").icone(Icone::Energia).mostrar(&mut direita).on_hover_text("As luzes estão apagadas").clicked() {
        n.pedir(Pedido::Ligar(true));
    }
}

// ---------------------------------------------------------------- camadas

fn camadas(ui: &mut Ui, n: &mut Nucleo, e: &mut Rascunho) {
    ui.spacing_mut().item_spacing.y = 6.0;
    // A nova entra no topo da pilha: o convite fica onde ela vai aparecer.
    if e.pode_adicionar() && convite(ui, e.rascunho().camadas.is_empty()) {
        e.selecionada = e.rascunho().camadas.len();
        e.adicionar();
    }
    // De cima para baixo, como uma pilha vista de lado: a ultima da lista e a base.
    let mut acao = None;
    for k in (0..=e.rascunho().camadas.len()).rev() {
        if let Some(a) = linha(ui, n, e, k) {
            acao = Some((k, a));
        }
    }
    match acao {
        Some((k, Acao::Escolher)) => e.selecionada = k,
        Some((k, Acao::Alternar)) => e.alternar(k),
        Some((k, Acao::Duplicar)) => e.duplicar(k),
        Some((k, Acao::Excluir)) => e.excluir(k),
        Some((k, Acao::Mover { para_cima, arrastando })) => {
            let nova = e.mover(k, para_cima, if arrastando { gesto(ui) } else { None });
            if nova != k {
                // O arrasto e o foco pertencem ao lugar; seguem com a camada.
                let id = id_da_linha(nova);
                if arrastando {
                    ui.ctx().set_dragged_id(id);
                } else {
                    ui.memory_mut(|m| m.request_focus(id));
                }
            }
        }
        None => {}
    }
}

fn convite(ui: &mut Ui, primeira: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if primeira { ALTURA_DA_LINHA } else { 38.0 }), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Adicionar camada"));
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
    ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::tingir(tema::FUNDO, tema::SUPERFICIE, h));
    contorno_de_escolha(ui, r, false, 1.0);
    let cor = tema::tingir(tema::TEXTO_2, tema::TEXTO, h);
    icones::desenhar(ui.painter(), Icone::Mais, pos2(r.left() + 24.0, r.center().y), 18.0, cor);
    let texto = r.with_min_x(r.left() + 46.0).shrink2(vec2(8.0, if primeira { 8.0 } else { 0.0 }));
    if primeira {
        componentes::escrever(ui.painter(), texto.with_max_y(texto.center().y), Align::Min, "Adicionar camada", tema::fonte(13.5), tema::TEXTO);
        componentes::escrever(ui.painter(), texto.with_min_y(texto.center().y), Align::Min, "Faíscas sobre uma onda, um cometa que cruza o PC, uma respiração por cima.", tema::fonte(12.0), tema::TEXTO_3);
    } else {
        componentes::escrever(ui.painter(), texto, Align::Min, "Adicionar camada", tema::fonte(13.0), cor);
    }
    anel_de_foco(ui, &resp, r, tema::RAIO);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[derive(Clone, Copy, PartialEq)]
enum Acao {
    Escolher,
    Alternar,
    Duplicar,
    Excluir,
    Mover { para_cima: bool, arrastando: bool },
}

fn id_da_linha(k: usize) -> Id {
    Id::unique(("camada do estudio", k))
}

fn linha(ui: &mut Ui, n: &mut Nucleo, e: &Rascunho, k: usize) -> Option<Acao> {
    let base = k == 0;
    let c: Option<Camada> = k.checked_sub(1).and_then(|c| e.rascunho().camadas.get(c)).cloned();
    let sozinha = c.as_ref().map_or_else(|| Iluminacao { camadas: Vec::new(), ..e.rascunho().clone() }, |c| Iluminacao { brilho: 1.0, ..como_efeito(c) });
    let ativa = c.as_ref().is_none_or(|c| c.ativa);
    let nome = motor::nome(sozinha.efeito);
    let detalhe = match &c {
        None => "Base".to_string(),
        Some(c) if !c.ativa => "Desativada".into(),
        Some(c) => format!("{}, {}", nome_da_mistura(c.mistura), componentes::porcento(c.opacidade)),
    };
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), ALTURA_DA_LINHA));
    let resp = ui.interact(r, id_da_linha(k), if base { Sense::click() } else { Sense::click_and_drag() });
    let sel = e.selecionada == k;
    resp.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, sel, format!("{nome}. {detalhe}")));
    let mut acao = resp.clicked().then_some(Acao::Escolher);
    if resp.clicked() {
        // Com o foco aqui, os atalhos valem para a camada clicada.
        resp.request_focus();
    }

    let h = ui.ctx().animate_bool_with_time(resp.id.with("realce"), resp.hovered(), ui.style().animation_time);
    ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), if sel || resp.dragged() { tema::CONTROLE } else { tema::tingir(tema::SUPERFICIE, tema::CONTROLE, 0.6 * h) });
    contorno_de_escolha(ui, r, sel, h);
    if !base {
        icones::desenhar(ui.painter(), Icone::Pegador, pos2(r.left() + 16.0, r.center().y), 18.0, tema::tingir(tema::TEXTO_3, tema::TEXTO, h));
    }
    let mini = Rect::from_min_size(pos2(r.left() + 32.0, r.top() + 7.0), vec2(104.0, r.height() - 14.0));
    ui.painter().rect_filled(mini, CornerRadius::same(5), tema::POCO);
    if ativa {
        n.miniatura(ui, mini.shrink(3.0), &format!("camada {k}"), &sozinha, sel || resp.hovered());
    } else {
        icones::desenhar(ui.painter(), Icone::OlhoFechado, mini.center(), 18.0, tema::TEXTO_3);
    }
    let botoes = r.right() - if base { 42.0 } else { 76.0 };
    let textos = Rect::from_min_max(pos2(mini.right() + 14.0, r.top() + 8.0), pos2(botoes - 6.0, r.bottom() - 8.0));
    componentes::escrever(ui.painter(), textos.with_max_y(textos.center().y), Align::Min, nome, tema::forte(13.5), if ativa { tema::TEXTO } else { tema::TEXTO_3 });
    componentes::escrever(ui.painter(), textos.with_min_y(textos.center().y), Align::Min, &detalhe, tema::fonte(12.0), tema::TEXTO_2);
    anel_de_foco(ui, &resp, r.shrink(1.0), tema::RAIO);

    if resp.dragged() {
        // Passou do meio da vizinha: trocam de lugar.
        if let Some(y) = resp.interact_pointer_pos().map(|p| p.y) {
            if y < r.top() - ALTURA_DA_LINHA * 0.35 {
                acao = Some(Acao::Mover { para_cima: true, arrastando: true });
            } else if y > r.bottom() + ALTURA_DA_LINHA * 0.35 {
                acao = Some(Acao::Mover { para_cima: false, arrastando: true });
            }
        }
    }
    if resp.has_focus() {
        let teclas = ui.input_mut(|i| {
            [
                (i.consume_key(Modifiers::ALT, Key::ArrowUp), Acao::Mover { para_cima: true, arrastando: false }),
                (i.consume_key(Modifiers::ALT, Key::ArrowDown), Acao::Mover { para_cima: false, arrastando: false }),
                (i.consume_key(Modifiers::COMMAND, Key::D), Acao::Duplicar),
                (!base && i.consume_key(Modifiers::NONE, Key::Delete), Acao::Excluir),
            ]
        });
        acao = teclas.into_iter().find(|t| t.0).map(|t| t.1).or(acao);
    }

    let mut b = ui.new_child(UiBuilder::new().id_salt(("botoes", k)).max_rect(Rect::from_min_max(pos2(botoes, r.top()), r.max - vec2(6.0, 0.0))).layout(Layout::right_to_left(Align::Center)));
    b.spacing_mut().item_spacing.x = 2.0;
    let menu = componentes::botao_icone(&mut b, Icone::Opcoes, "Mais opções");
    egui::Popup::menu(&menu).width(216.0).gap(4.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let topo = e.rascunho().camadas.len();
        let itens = [
            (Icone::Duplicar, if base { "Copiar para uma camada" } else { "Duplicar" }, e.pode_adicionar(), Acao::Duplicar),
            (Icone::Cima, "Mover para cima", !base && k < topo, Acao::Mover { para_cima: true, arrastando: false }),
            (Icone::Baixo, "Mover para baixo", k > 1, Acao::Mover { para_cima: false, arrastando: false }),
            (Icone::Lixeira, "Excluir camada", !base, Acao::Excluir),
        ];
        for (icone, texto, pode, a) in itens {
            if pode && componentes::item_com_icone(ui, icone, texto, a == Acao::Excluir).clicked() {
                acao = Some(a);
            }
        }
    });
    if !base {
        let (icone, dica) = if ativa { (Icone::Olho, "Desativar esta camada") } else { (Icone::OlhoFechado, "Ativar esta camada") };
        if componentes::botao_icone(&mut b, icone, dica).clicked() {
            acao = Some(Acao::Alternar);
        }
    }
    if !base {
        resp.on_hover_cursor(CursorIcon::Grab);
    }
    acao
}

// ---------------------------------------------------------------- ajustes

fn ajustes(ui: &mut Ui, n: &mut Nucleo, e: &mut Rascunho) {
    let k = e.selecionada;
    let mut novo = e.rascunho().clone();
    let camada = k.checked_sub(1).filter(|c| *c < novo.camadas.len());
    let mut i = match camada {
        Some(c) => como_efeito(&novo.camadas[c]),
        None => Iluminacao { camadas: Vec::new(), ..novo.clone() },
    };
    cartao(ui, |ui| {
        componentes::secao(ui, if camada.is_some() { "Camada" } else { "Base" });
        if camada.is_none() {
            componentes::paragrafo(ui, "O fundo de tudo. As camadas entram por cima dela.", 12.5, tema::TEXTO_3);
        }
        let sal = format!("estudio {}", if camada.is_some() { "camada" } else { "base" });
        if let Some(efeito) = escolher_efeito(ui, n, &i) {
            let mexeu = editor::mexeu_na_paleta(ui, &sal);
            editor::trocar_efeito(&mut i, efeito, mexeu);
        }
        if let Some(c) = camada {
            mistura(ui, &mut novo.camadas[c]);
        }
        ui.add_space(2.0);
        editor::editar(ui, &sal, &mut i, if camada.is_some() { Modo::Camada } else { Modo::Base });
    });
    match camada {
        Some(c) => de_efeito(i, &mut novo.camadas[c]),
        None => novo = Iluminacao { camadas: novo.camadas, ..i },
    }
    e.mudar(novo, gesto(ui));

    ui.add_space(10.0);
    let rascunho = e.rascunho().clone();
    aviso_do_chip(ui, n, None, &rascunho);
    if let Some(m) = n.estado().filter(|_| e.mostrando()).and_then(frase_do_jogo) {
        componentes::nota(ui, Icone::Jogo, tema::TEXTO_2, &format!("{m}. Aqui na tela o efeito continua se mexendo."));
    }
    let proprios = com_efeito_proprio(n);
    if e.mostrando() && proprios > 0 {
        let quem = if proprios == 1 { "1 dispositivo usa um efeito próprio".to_string() } else { format!("{proprios} dispositivos usam efeitos próprios") };
        componentes::nota(ui, Icone::Info, tema::TEXTO_2, &format!("{quem} e não muda com o Estúdio. Para incluir tudo, use Sincronizar tudo em Dispositivos."));
    }
}

fn mistura(ui: &mut Ui, c: &mut Camada) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        componentes::rotulo(ui, "Como se mistura", tema::fonte(13.0), tema::TEXTO);
        let opcoes: Vec<_> = MISTURAS.iter().map(|m| (m.0, m.1)).collect();
        componentes::pilulas(ui, "mistura", &mut c.mistura, &opcoes);
        let frase = MISTURAS.iter().find(|m| m.0 == c.mistura).map_or("", |m| m.2);
        componentes::paragrafo(ui, frase, 12.0, tema::TEXTO_2);
    });
}

/// Botao com o efeito atual; abre a grade com todos, desenhados com as cores desta camada.
fn escolher_efeito(ui: &mut Ui, n: &mut Nucleo, atual: &Iluminacao) -> Option<TipoEfeito> {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("Efeito: {}", motor::nome(atual.efeito))));
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
    ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::tingir(tema::CONTROLE, tema::CONTROLE_ALTO, h));
    contorno_de_escolha(ui, r, false, 1.0);
    let mini = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(96.0, r.height() - 12.0));
    ui.painter().rect_filled(mini, CornerRadius::same(5), tema::POCO);
    n.miniatura(ui, mini.shrink(3.0), "efeito escolhido", &Iluminacao { brilho: 1.0, ..atual.clone() }, true);
    let texto = Rect::from_min_max(pos2(mini.right() + 12.0, r.top() + 6.0), pos2(r.right() - 30.0, r.bottom() - 6.0));
    componentes::escrever(ui.painter(), texto, Align::Min, motor::nome(atual.efeito), tema::forte(14.0), tema::TEXTO);
    icones::desenhar(ui.painter(), Icone::Baixo, pos2(r.right() - 18.0, r.center().y), 16.0, tema::TEXTO_2);
    anel_de_foco(ui, &resp, r, tema::RAIO);

    let mut escolhido = None;
    egui::Popup::menu(&resp).width(430.0).gap(6.0).show(|ui| {
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            let vao = 8.0;
            let l = (430.0 - 2.0 * vao - 8.0) / 3.0;
            ui.spacing_mut().item_spacing = vec2(vao, vao);
            for trio in TODOS.chunks(3) {
                ui.horizontal(|ui| {
                    for &efeito in trio {
                        let (_, r) = ui.allocate_space(vec2(l, 78.0));
                        let resp = ui.interact(r, Id::unique(("efeito do estudio", efeito)), Sense::click());
                        let sel = efeito == atual.efeito;
                        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, sel, motor::nome(efeito)));
                        let vivo = resp.hovered() || resp.has_focus();
                        ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), if vivo { tema::CONTROLE_ALTO } else { tema::CONTROLE });
                        let faixa = Rect::from_min_max(r.min + vec2(4.0, 4.0), r.max - vec2(4.0, 25.0));
                        ui.painter().rect_filled(faixa, CornerRadius::same(5), tema::POCO);
                        let mut exemplo = Iluminacao { brilho: 1.0, velocidade: 0.5, tamanho: 0.5, ..atual.clone() };
                        editor::trocar_efeito(&mut exemplo, efeito, false);
                        n.miniatura(ui, faixa.shrink(3.0), motor::nome(efeito), &exemplo, vivo);
                        if sel {
                            contorno_de_escolha(ui, r, true, 1.0);
                        }
                        componentes::escrever(ui.painter(), Rect::from_min_max(pos2(r.left() + 9.0, r.bottom() - 24.0), r.max - vec2(6.0, 2.0)), Align::Min, motor::nome(efeito), tema::fonte(12.5), tema::TEXTO);
                        anel_de_foco(ui, &resp, r, tema::RAIO);
                        if resp.on_hover_text(motor::descricao(efeito)).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            escolhido = (!sel).then_some(efeito);
                            ui.close();
                        }
                    }
                });
            }
        });
    });
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(motor::descricao(atual.efeito));
    escolhido
}

// ---------------------------------------------------------------- dialogos

fn salvar(ui: &Ui, n: &mut Nucleo) {
    let Some(mut nome) = n.paginas.palco_do_estudio.salvando.take() else { return };
    let Some(rascunho) = n.paginas.estudio.as_ref().map(|e| e.rascunho().clone()) else { return };
    let limpo = nome.trim().to_owned();
    let meu = n.estado().is_some_and(|e| e.config.presets.iter().any(|p| p.nome == limpo));
    let cheio = !meu && !presets::cabe_mais(n);
    let pode = !limpo.is_empty() && !cheio;
    let confirmar = if meu { "Substituir" } else { "Salvar" };
    let r = dialogo_com(ui, Dialogo { titulo: "Salvar preset", confirmar, estilo: Estilo::Principal, outra: None, pode }, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 90.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::POCO);
        n.miniatura(ui, r.shrink(10.0), "salvando", &rascunho, true);
        componentes::rotulo(ui, "Nome", tema::fonte(13.0), tema::TEXTO);
        let campo = componentes::campo(ui, "nome do preset", &mut nome, "Nome do preset", 40);
        if ui.memory(|m| m.focused().is_none()) {
            campo.request_focus();
        }
        if meu {
            componentes::nota(ui, Icone::Alerta, tema::AVISO, "Você já tem um preset com esse nome. Salvar vai trocar o antigo por este.");
        } else if cheio {
            componentes::nota(ui, Icone::Alerta, tema::AVISO, "Você chegou ao limite de presets. Exclua algum para salvar outro.");
        }
    });
    match r {
        None => n.paginas.palco_do_estudio.salvando = Some(nome),
        Some(Escolha::Confirmar) => {
            n.pedir(Pedido::SalvarPreset { nome: limpo.clone(), iluminacao: rascunho });
            if let Some(e) = &mut n.paginas.estudio {
                e.salvou(&limpo);
                // Estava saindo: salvou, pode ir.
                if let Some(destino) = e.saindo.take() {
                    seguir(n, destino);
                }
            }
        }
        Some(_) => {
            if let Some(e) = &mut n.paginas.estudio {
                e.saindo = None;
            }
        }
    }
}

fn sair_sem_salvar(ui: &Ui, n: &mut Nucleo) {
    if n.paginas.palco_do_estudio.salvando.is_some() {
        return;
    }
    let Some((destino, vivo, nome)) = n.paginas.estudio.as_ref().and_then(|e| Some((e.saindo?, e.mostrando(), e.nome.clone()))) else { return };
    let r = dialogo_com(ui, Dialogo { titulo: "Sair sem salvar?", confirmar: "Salvar preset", estilo: Estilo::Principal, outra: Some("Descartar"), pode: true }, |ui| {
        let texto = if vivo { "Seu efeito ainda não foi salvo. Se descartar, as luzes voltam a ser como antes." } else { "Seu efeito ainda não foi salvo e vai se perder." };
        componentes::paragrafo(ui, texto, 13.5, tema::TEXTO_2);
    });
    match r {
        None => {}
        Some(Escolha::Confirmar) => {
            let usados = presets::nomes(n);
            let nome = if nome.is_empty() { nome_livre("", usados.iter().map(String::as_str)) } else { nome };
            n.paginas.palco_do_estudio.salvando = Some(nome);
        }
        Some(Escolha::Outra) => seguir(n, destino),
        Some(Escolha::Cancelar) => {
            if let Some(e) = &mut n.paginas.estudio {
                e.saindo = None;
            }
        }
    }
}
