//! "Primeiros passos": ocupa a janela inteira, um assunto por tela, e sempre da para pular. A mesma moldura serve para
//! descobrir o que esta ligado em um dispositivo so.
use super::descobrir::{self, Descoberta};
use super::ladrilho;
use crate::app::{contorno_de_escolha, Nucleo};
use crate::componentes::{self, alavanca, cartao, divisoria, linha_de_ajuste, secao, Botao, Estilo};
use crate::icones::{self, Icone};
use crate::tema;
use eframe::egui::{self, pos2, vec2, Align, CornerRadius, CursorIcon, Layout, Margin, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo};
use matiz_nucleo::atualizacao::ModoAtualizacao;
use matiz_nucleo::{Estado, ModoJogo, Pedido, Situacao, Suporte};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Passo {
    Encontrado,
    Recomendado,
    Saidas,
    Pronto,
}

pub struct Assistente {
    passos: Vec<Passo>,
    atual: usize,
    descoberta: Option<Descoberta>,
    /// Aberto so para uma saida ou dispositivo, fora dos primeiros passos.
    avulso: bool,
    /// Um passo novo comeca do topo.
    subir: bool,
}

impl Assistente {
    pub fn novo(e: &Estado) -> Self {
        let descoberta = e.dispositivos.iter().filter(|d| disponivel(e, &d.info.id)).find_map(|d| Descoberta::nova(d, None));
        let mut passos = vec![Passo::Encontrado, Passo::Recomendado, Passo::Saidas, Passo::Pronto];
        passos.retain(|p| *p != Passo::Saidas || descoberta.is_some());
        Self { passos, atual: 0, descoberta, avulso: false, subir: true }
    }

    pub fn so_descobrir(e: &Estado, id: &str, zona: Option<&str>) -> Option<Self> {
        let d = e.dispositivos.iter().find(|d| d.info.id == id)?;
        Some(Self { passos: vec![Passo::Saidas], atual: 0, descoberta: Some(Descoberta::nova(d, zona)?), avulso: true, subir: true })
    }

    fn passo(&self) -> Passo {
        self.passos.get(self.atual).copied().unwrap_or(Passo::Pronto)
    }
}

/// Controlado agora: um modelo a confirmar ou desativado nao recebe testes.
fn disponivel(e: &Estado, id: &str) -> bool {
    e.dispositivos.iter().any(|d| d.info.id == id && !matches!(d.situacao, Situacao::AguardandoConfirmacao | Situacao::Desativado))
}

enum Saida {
    Fica,
    Fecha,
}

/// Desenha por cima de tudo enquanto houver um assistente aberto.
pub fn mostrar(ui: &mut Ui, n: &mut Nucleo) {
    let Some(mut a) = n.paginas.assistente.take() else { return };
    let saida = if a.descoberta.as_ref().is_some_and(|d| a.passo() == Passo::Saidas && !n.estado().is_some_and(|e| e.dispositivos.iter().any(|x| x.info.id == d.id))) {
        n.avisar("O dispositivo foi desconectado.");
        Saida::Fecha
    } else {
        moldura(ui, n, &mut a)
    };
    match saida {
        Saida::Fica => n.paginas.assistente = Some(a),
        Saida::Fecha if !a.avulso => {
            if n.estado().is_some_and(|e| !e.config.assistente_visto) {
                n.pedir(Pedido::AssistenteVisto);
            }
        }
        Saida::Fecha => {}
    }
}

const TOPO: f32 = 62.0;
const RODAPE: f32 = 68.0;

fn moldura(ui: &mut Ui, n: &mut Nucleo, a: &mut Assistente) -> Saida {
    let tela = ui.max_rect();
    let mut saida = Saida::Fica;
    let largura = (tela.width() - 72.0).min(880.0);
    let coluna = Rect::from_center_size(tela.center(), vec2(largura, tela.height()));

    // Topo: onde se esta e a saida.
    let topo = coluna.with_max_y(tela.top() + TOPO);
    let mut t = ui.new_child(UiBuilder::new().id_salt("topo").max_rect(topo).layout(Layout::right_to_left(Align::Center)));
    let (fechar, dica) = if a.avulso { ("Cancelar", "As luzes voltam ao que eram") } else { ("Pular", "Dá para abrir de novo em Sistema") };
    if a.passo() != Passo::Pronto && Botao::novo(fechar).estilo(Estilo::Discreto).mostrar(&mut t).on_hover_text(dica).clicked() {
        saida = Saida::Fecha;
    }
    let nome = if a.avulso { "Descobrir o que está ligado" } else { "Primeiros passos" };
    let usado = componentes::escrever(ui.painter(), topo, Align::Min, nome, tema::forte(14.0), tema::TEXTO_2);
    if a.passos.len() > 1 {
        marcas(ui, pos2(topo.left() + usado + 22.0, topo.center().y), a.atual, a.passos.len());
    }

    // Rodape: voltar e seguir sempre no mesmo lugar.
    let rodape = coluna.with_min_y(tela.bottom() - RODAPE);
    ui.painter().hline(tela.x_range(), rodape.top(), Stroke::new(1.0, tema::LINHA));
    let em_saidas = a.passo() == Passo::Saidas;
    let principal = match a.passo() {
        Passo::Pronto => Some(("Abrir o Matiz", true)),
        Passo::Saidas => a.descoberta.as_ref().and_then(descobrir::principal).map(|(t, v)| if t == "Concluir" && !a.avulso { ("Continuar", v) } else { (t, v) }),
        _ => Some(("Continuar", true)),
    };
    let mut r = ui.new_child(UiBuilder::new().id_salt("rodape").max_rect(rodape).layout(Layout::right_to_left(Align::Center)));
    let mut seguir = false;
    if let Some((texto, pode)) = principal {
        seguir = r.add_enabled_ui(pode, |ui| Botao::novo(texto).estilo(if pode { Estilo::Principal } else { Estilo::Normal }).mostrar(ui).clicked()).inner;
        // Enter segue quando nada esta em foco; com foco, ele e do controle focado.
        seguir |= pode && ui.memory(|m| m.focused().is_none()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
    }
    let terminou = a.descoberta.as_ref().is_some_and(Descoberta::terminou);
    if em_saidas && !a.avulso && !terminou && Botao::novo("Deixar para depois").estilo(Estilo::Discreto).mostrar(&mut r).on_hover_text("As luzes voltam ao que eram. Você encontra isto em Dispositivos, aba Zonas").clicked() {
        a.atual += 1;
        a.subir = true;
        return saida;
    }
    let mut esquerda = ui.new_child(UiBuilder::new().id_salt("voltar").max_rect(rodape).layout(Layout::left_to_right(Align::Center)));
    let mut voltar = false;
    let na_primeira = a.atual == 0 && !em_saidas || a.avulso && terminou;
    if !na_primeira {
        voltar = Botao::novo("Voltar").icone(Icone::Esquerda).estilo(Estilo::Discreto).mostrar(&mut esquerda).clicked();
    }

    // Meio: titulo, uma frase e o conteudo do passo.
    let (titulo, frase) = match a.passo() {
        Passo::Encontrado => titulo_do_encontrado(n),
        Passo::Recomendado => ("O que já vem ligado".into(), "É o que recomendamos para a maioria dos PCs. Mude o que quiser, agora ou depois em Sistema.".into()),
        Passo::Saidas => a.descoberta.as_ref().map(descobrir::titulo).unwrap_or_default(),
        Passo::Pronto => ("Tudo pronto".into(), "Escolha um preset para começar. Há muitos outros em Presets, e em Estúdio você cria o seu.".into()),
    };
    let meio = Rect::from_min_max(pos2(coluna.left(), topo.bottom()), pos2(coluna.right(), rodape.top()));
    let mut filho = ui.new_child(UiBuilder::new().id_salt(("passo", a.atual)).max_rect(meio.expand2(vec2(8.0, 0.0))).layout(Layout::top_down(Align::Min)));
    let mut rolagem = egui::ScrollArea::vertical().id_salt("passo").auto_shrink([false, false]).content_margin(Margin { left: 8, right: 8, top: 10, bottom: 0 });
    if std::mem::take(&mut a.subir) {
        rolagem = rolagem.vertical_scroll_offset(0.0);
    }
    rolagem.show(&mut filho, |ui| {
        ui.set_width(largura);
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let t = ui.add(egui::Label::new(egui::RichText::new(&titulo).font(tema::titulo(24.0))).wrap());
        t.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &titulo));
        componentes::paragrafo(ui, &frase, 13.5, tema::TEXTO_2);
        ui.add_space(12.0);
        match a.passo() {
            Passo::Encontrado => encontrado(ui, n),
            Passo::Recomendado => recomendado(ui, n),
            Passo::Saidas => {
                if let Some(d) = &mut a.descoberta {
                    descobrir::mostrar(ui, n, d);
                }
            }
            Passo::Pronto => pronto(ui, n),
        }
        ui.add_space(24.0);
    });

    if seguir {
        a.subir = true;
        match &mut a.descoberta {
            Some(d) if em_saidas && !d.terminou() => descobrir::avancar(d, n),
            _ if a.atual + 1 < a.passos.len() => a.atual += 1,
            _ => saida = Saida::Fecha,
        }
    }
    if voltar {
        a.subir = true;
        let dentro = em_saidas && a.descoberta.as_mut().is_some_and(Descoberta::voltar);
        if !dentro {
            if a.atual == 0 {
                saida = Saida::Fecha;
            } else {
                a.atual -= 1;
            }
        }
    }
    saida
}

/// Um ponto por passo; o atual e mais largo.
fn marcas(ui: &Ui, canto: egui::Pos2, atual: usize, total: usize) {
    let mut x = canto.x;
    let cor = tema::destaque(ui).cor;
    for k in 0..total {
        let l = if k == atual { 22.0 } else { 7.0 };
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, canto.y - 3.5), vec2(l, 7.0)), CornerRadius::same(4), if k <= atual { cor } else { tema::CONTROLE_ALTO });
        x += l + 6.0;
    }
    componentes::escrever(ui.painter(), Rect::from_min_size(pos2(x + 6.0, canto.y - 10.0), vec2(80.0, 20.0)), Align::Min, &format!("{} de {total}", atual + 1), tema::fonte(12.0), tema::TEXTO_3);
}

// ---------------------------------------------------------------- (a) o que foi encontrado

fn titulo_do_encontrado(n: &Nucleo) -> (String, String) {
    let total = n.estado().map_or(0, |e| e.dispositivos.len());
    let frase = match total {
        0 => "Nada com luz por enquanto. Você pode seguir e procurar de novo depois, em Sistema.",
        _ => "O Matiz já conversa com estas peças. Não é preciso instalar mais nada.",
    };
    let titulo = match total {
        0 => "Ainda não achamos nenhuma luz".into(),
        1 => "Achamos 1 dispositivo".into(),
        _ => format!("Achamos {total} dispositivos"),
    };
    (titulo, frase.into())
}

fn encontrado(ui: &mut Ui, n: &mut Nucleo) {
    n.pedir_inventario();
    let Some(e) = n.estado() else { return };
    let colunas = if ui.available_width() >= 640.0 { 2 } else { 1 };
    let vao = 10.0;
    let largura = (ui.available_width() - vao * (colunas as f32 - 1.0)) / colunas as f32;
    type Cartao = (Icone, String, String, &'static str, Option<Icone>, egui::Color32);
    let cartoes: Vec<Cartao> = e
        .dispositivos
        .iter()
        .map(|d| {
            let leds = d.info.total_leds();
            let leds = if leds == 1 { "1 LED".into() } else { format!("{leds} LEDs") };
            let (texto, icone, cor) = match &d.situacao {
                Situacao::AguardandoConfirmacao => ("Precisa da sua confirmação", Some(Icone::Alerta), tema::AVISO),
                Situacao::Erro(_) => ("Com erro", Some(Icone::Alerta), tema::ERRO),
                Situacao::Pausado => ("Pausado", None, tema::AVISO),
                Situacao::Desativado => ("Desativado", None, tema::TEXTO_3),
                Situacao::Funcionando => ("Pronto", Some(Icone::Confere), tema::BOM),
            };
            (icones::do_tipo(d.info.tipo), super::apelido(d, n), format!("{}, {leds}", d.info.tipo.nome()), texto, icone, cor)
        })
        .collect();
    let linhas = cartoes.len().div_ceil(colunas);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), linhas as f32 * (66.0 + vao)), Sense::hover());
    for (k, (icone, nome, detalhe, texto, marca, cor)) in cartoes.iter().enumerate() {
        let r = Rect::from_min_size(area.min + vec2((k % colunas) as f32 * (largura + vao), (k / colunas) as f32 * (66.0 + vao)), vec2(largura, 66.0));
        let resp = ui.interact(r, ui.scope_id().with(("achado", k)), Sense::hover());
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{nome}. {detalhe}. {texto}")));
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(tema::RAIO), tema::SUPERFICIE);
        ladrilho(ui, pos2(r.left() + 34.0, r.center().y), 40.0, *icone, tema::TEXTO);
        let linha = r.shrink2(vec2(16.0, 12.0)).with_min_x(r.left() + 66.0);
        // A situacao curta fica a direita; a longa, embaixo, no lugar do detalhe.
        let longa = *cor == tema::AVISO && texto.len() > 12;
        let mut fim = linha.right();
        if !longa {
            let usado = componentes::escrever(p, linha, Align::Max, texto, tema::fonte(12.5), *cor);
            fim -= usado + 8.0;
            if let Some(i) = marca {
                icones::desenhar(p, *i, pos2(fim - 6.0, r.center().y), 15.0, *cor);
                fim -= 22.0;
            }
        }
        componentes::escrever(p, linha.with_max_x(fim).with_max_y(linha.center().y), Align::Min, nome, tema::forte(13.5), tema::TEXTO);
        let (embaixo, cor) = if longa { (*texto, *cor) } else { (detalhe.as_str(), tema::TEXTO_3) };
        componentes::escrever(p, linha.with_max_x(fim).with_min_y(linha.center().y + 1.0), Align::Min, embaixo, tema::fonte(12.0), cor);
    }
    let outros: Vec<(String, String)> = n.inventario().iter().filter_map(|x| if let Suporte::SemSuporte(m) = &x.suporte { Some((format!("{} {}", x.fabricante, x.nome), m.clone())) } else { None }).collect();
    if !outros.is_empty() {
        ui.add_space(10.0);
        secao(ui, "Também vimos, mas ainda não dá para controlar");
        cartao(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            for (nome, motivo) in &outros {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    componentes::rotulo(ui, nome.trim(), tema::fonte(13.5), tema::TEXTO);
                    componentes::paragrafo(ui, motivo, 12.0, tema::TEXTO_3);
                });
            }
        });
    }
}

// ---------------------------------------------------------------- (b) recomendados

fn recomendado(ui: &mut Ui, n: &mut Nucleo) {
    let Some(mut p) = n.estado().map(|e| e.config.preferencias.clone()) else { return };
    let antes = p.clone();
    let total = ui.available_width();
    let lado = if total >= 700.0 { 296.0 } else { 0.0 };
    let mut ajustes = |ui: &mut Ui| {
        cartao(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            let chave = |ui: &mut Ui, nome: &str, texto: &str, v: &mut bool, ultima: bool| {
                linha_de_ajuste(ui, nome, texto, 38.0, |ui| {
                    alavanca(ui, v, nome);
                });
                if !ultima {
                    divisoria(ui);
                }
            };
            chave(ui, "Iniciar com o Windows", "As luzes acendem do seu jeito assim que o PC liga.", &mut p.iniciar_com_windows, false);
            chave(ui, "Apagar junto com a tela", "A tela apagou, as luzes apagam. Ela voltou, elas voltam.", &mut p.apagar_com_tela, false);
            chave(ui, "Apagar na suspensão", "Nada fica aceso enquanto o PC dorme.", &mut p.apagar_na_suspensao, false);
            let mut jogo = p.modo_jogo != ModoJogo::Desligado;
            let era = jogo;
            chave(ui, "Modo de Jogo automático", "Com um jogo em tela cheia, as luzes gastam menos processador.", &mut jogo, false);
            if jogo != era {
                p.modo_jogo = if jogo { ModoJogo::Automatico } else { ModoJogo::Desligado };
            }
            chave(ui, "Pausar com outro programa de RGB aberto", "Evita que os dois briguem pelas mesmas luzes.", &mut p.pausar_em_conflito, false);
            let mut sozinho = p.atualizacoes == ModoAtualizacao::Automatico;
            let era = sozinho;
            chave(ui, "Atualizar sozinho ao abrir", "Só quando há versão nova. Para saber, o Matiz acessa o GitHub e não envia nada sobre você.", &mut sozinho, false);
            if sozinho != era {
                p.atualizacoes = if sozinho { ModoAtualizacao::Automatico } else { ModoAtualizacao::Avisar };
            }
            let mut avisos = p.mostrar_baterias && (p.avisar_bateria_fraca || p.avisar_bateria_cheia);
            let era = avisos;
            chave(ui, "Avisos de bateria", "Um lembrete quando o mouse ou o headset sem fio está acabando, e quando termina de carregar.", &mut avisos, true);
            if avisos != era {
                (p.avisar_bateria_fraca, p.avisar_bateria_cheia) = (avisos, avisos);
                p.mostrar_baterias |= avisos;
            }
        });
    };
    if lado > 0.0 {
        ui.horizontal_top(|ui| {
            let l = total - lado - 14.0;
            ui.allocate_ui_with_layout(vec2(l, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(l);
                ajustes(ui);
            });
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(vec2(lado, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(lado);
                nao_faz(ui);
            });
        });
    } else {
        ajustes(ui);
        nao_faz(ui);
    }
    if p != antes {
        n.pedir(Pedido::DefinirPreferencias(p));
    }
}

/// Os limites do app, ditos antes de qualquer surpresa.
fn nao_faz(ui: &mut Ui) {
    egui::Frame::new().stroke(Stroke::new(1.0, tema::LINHA_FORTE)).corner_radius(tema::RAIO).inner_margin(Margin::same(18)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 12.0;
        secao(ui, "O Matiz nunca faz sozinho");
        for (nome, texto) in [
            ("Gravar no chip das peças", "Só quando você pede e confirma, porque gasta a memória delas."),
            ("Mexer na BIOS", "Se algo depender dela, o Matiz explica e quem muda é você."),
            ("Controlar um modelo não testado", "Ele espera a sua confirmação e não envia nada até lá."),
            ("Remover outros programas", "Ele avisa do conflito. Fechar ou desinstalar é com você."),
        ] {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icones::desenhar(ui.painter(), Icone::Fechar, r.center(), 16.0, tema::TEXTO_3);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    componentes::paragrafo(ui, nome, 13.0, tema::TEXTO);
                    componentes::paragrafo(ui, texto, 12.0, tema::TEXTO_3);
                });
            });
        }
    });
}

// ---------------------------------------------------------------- (d) pronto

/// Um de cada clima, para mostrar o que da para fazer.
const SUGESTOES: usize = 6;

fn pronto(ui: &mut Ui, n: &mut Nucleo) {
    let atual = n.modelo.global();
    let grupos = n.grupos.clone();
    // O mais vistoso de cada grupo, sem repetir clima; o primeiro grupo e de cores fixas e fica por ultimo.
    let lista: Vec<_> = grupos.iter().skip(1).chain(grupos.iter().take(1)).filter_map(|g| g.1.first()).take(SUGESTOES).cloned().collect();
    let colunas = 3;
    let vao = 12.0;
    let largura = (ui.available_width() - vao * (colunas as f32 - 1.0)) / colunas as f32;
    let altura = 118.0;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), lista.len().div_ceil(colunas) as f32 * (altura + vao)), Sense::hover());
    for (k, p) in lista.iter().enumerate() {
        let r = Rect::from_min_size(area.min + vec2((k % colunas) as f32 * (largura + vao), (k / colunas) as f32 * (altura + vao)), vec2(largura, altura));
        let resp = ui.interact(r, ui.scope_id().with(("sugestao", k)), Sense::click());
        let sel = p.iluminacao == atual;
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, sel, &p.nome));
        let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
        ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::tingir(tema::SUPERFICIE, tema::CONTROLE, h));
        let tela = Rect::from_min_max(r.min + vec2(7.0, 7.0), pos2(r.right() - 7.0, r.bottom() - 34.0));
        ui.painter().rect_filled(tela, CornerRadius::same(6), tema::POCO);
        n.miniatura(ui, tela.shrink(6.0), &p.nome, &p.iluminacao, true);
        componentes::escrever(ui.painter(), Rect::from_min_max(pos2(r.left() + 12.0, tela.bottom() + 4.0), pos2(r.right() - 12.0, r.bottom() - 4.0)), Align::Min, &p.nome, if sel { tema::forte(13.0) } else { tema::fonte(13.0) }, tema::TEXTO);
        contorno_de_escolha(ui, r, sel, h);
        componentes::anel_de_foco(ui, &resp, r, tema::RAIO);
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            n.aplicar_preset(p.iluminacao.clone());
        }
    }
    let pendentes = n.itens_da_verificacao().len();
    if pendentes > 0 {
        ui.add_space(6.0);
        let texto = if pendentes == 1 { "Ficou 1 coisa para conferir. Ela está em Início, quando você quiser." } else { "Ficaram algumas coisas para conferir. Elas estão em Início, quando você quiser." };
        componentes::nota(ui, Icone::Info, tema::TEXTO_2, texto);
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::comunicacao::Servico;
    use crate::simulacao::{estado_inicial, Cena, Simulacao};
    use matiz_nucleo::Resposta;

    fn cena(c: Cena) -> Estado {
        match Simulacao::nova(c).pedir(&Pedido::Estado) {
            Ok(Resposta::Estado(e)) => *e,
            _ => panic!("sem estado"),
        }
    }

    #[test]
    fn passo_das_saidas_so_com_saida_para_descobrir() {
        assert_eq!(Assistente::novo(&cena(Cena::PrimeiroUso)).passos.len(), 4);
        let mut e = estado_inicial();
        e.dispositivos.remove(0);
        assert_eq!(Assistente::novo(&e).passos, [Passo::Encontrado, Passo::Recomendado, Passo::Pronto]);
        let mut e = estado_inicial();
        e.dispositivos[0].situacao = Situacao::AguardandoConfirmacao;
        assert!(!Assistente::novo(&e).passos.contains(&Passo::Saidas), "nada e testado sem confirmacao");
    }

    #[test]
    fn descobrir_avulso_so_abre_no_que_existe() {
        let e = estado_inicial();
        assert!(Assistente::so_descobrir(&e, "simulado:placa", Some("jrainbow2")).is_some_and(|a| a.avulso && a.passos == [Passo::Saidas]));
        assert!(Assistente::so_descobrir(&e, "simulado:gpu", None).is_none());
        assert!(Assistente::so_descobrir(&e, "sumiu", None).is_none());
    }
}
