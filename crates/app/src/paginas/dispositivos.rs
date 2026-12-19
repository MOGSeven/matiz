//! Tabela de dispositivos e o painel com tudo que se pode ajustar em um deles.
use super::{apelido, cabecalho, coluna, com_efeito_proprio, com_painel, descobrir, dialogo_com, ladrilho, relato::Adicionar, resumo, vazio, Dialogo, Escolha, Relato};
use crate::app::Nucleo;
use crate::componentes::{self, alavanca, anel_de_foco, cartao, deslizante, deslizante_colorido, linha_de_ajuste, nota, porcento, segmentos, Botao, Estilo};
use crate::editor::{self, Modo};
use crate::icones::{self, Icone};
use crate::luz::cor32;
use crate::{arte, bateria, previa, seletor_cor, tema};
use eframe::egui::{self, pos2, vec2, Align, Color32, CornerRadius, CursorIcon, Id, Key, Margin, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, Role};
use matiz_nucleo::efeitos as motor;
use matiz_nucleo::{ConfigDispositivo, ConfigZona, Cor, Encontrado, EstadoDispositivo, Pedido, Situacao, Suporte, TipoDispositivo};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Aba {
    #[default]
    Efeito,
    Zonas,
    Ajustes,
    Detalhes,
}

pub fn mostrar(ui: &mut Ui, n: &mut Nucleo) {
    let Some(e) = n.estado() else { return };
    let total = e.dispositivos.len();
    let dispositivos = e.dispositivos.clone();
    let leds: usize = dispositivos.iter().map(|d| d.info.total_leds()).sum();
    let aberto = n.paginas.dispositivo.clone().and_then(|id| dispositivos.iter().find(|d| d.info.id == id).cloned());
    let texto = match total {
        0 => "Nada encontrado ainda.".to_string(),
        1 => format!("1 dispositivo, {leds} LEDs"),
        _ => format!("{total} dispositivos, {leds} LEDs"),
    };
    n.pedir_inventario();
    let proprios = com_efeito_proprio(n) > 0;
    let area = cabecalho(ui, "Dispositivos", &texto, 392.0, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if Botao::novo("Adicionar").icone(Icone::Mais).estilo(Estilo::Principal).mostrar(ui).on_hover_text("Fan ou fita na placa-mãe, WLED, Arduino, ou pedir suporte").clicked() {
            n.paginas.manual = None;
            n.paginas.adicionar = Some(Adicionar::Caminhos);
        }
        ui.add_enabled_ui(proprios, |ui| {
            let r = Botao::novo("Sincronizar tudo").icone(Icone::Atualizar).mostrar(ui);
            if r.on_hover_text("Todos passam a seguir o efeito geral").on_disabled_hover_text("Todos já seguem o efeito geral").clicked() {
                n.pedir(Pedido::SincronizarTudo);
            }
        });
    });
    // O aberto pode ter sido desconectado. Antes da tabela, que e quem escolhe o proximo.
    if aberto.is_none() {
        n.paginas.dispositivo = None;
    }
    let com_painel_aberto = aberto.is_some() || n.paginas.manual.is_some() || n.paginas.adicionar.is_some();
    let (esquerda, direita) = if com_painel_aberto { com_painel(area, (area.width() * 0.40).clamp(348.0, 440.0)) } else { (area, area) };
    coluna(ui, esquerda, "tabela", |ui| {
        if total > 0 {
            tabela(ui, n, &dispositivos);
        } else {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 180.0), Sense::hover());
            vazio(ui, r, "Nenhum dispositivo encontrado", "Confira os cabos e procure de novo em Sistema.");
        }
        sem_fio(ui, n);
        tambem_neste_pc(ui, n);
    });
    let fechar = ui.input(|i| i.key_pressed(Key::Escape)) && !ui.ctx().any_popup_open() && n.paginas.confirmar_gravacao.is_none() && n.paginas.confirmar_modelo.is_none() && n.paginas.excluir_manual.is_none() && n.paginas.relato.is_none();
    if n.paginas.adicionar.is_some() {
        coluna(ui, direita, "adicionar", |ui| super::relato::adicionar(ui, n));
        if fechar {
            n.paginas.adicionar = None;
        }
        return;
    }
    if n.paginas.manual.is_some() {
        coluna(ui, direita, "manual", |ui| super::manual::painel(ui, n));
        if fechar {
            n.paginas.manual = None;
        }
        return;
    }
    let Some(d) = aberto else { return };
    painel(ui, n, &d, direita);
    if fechar {
        n.paginas.dispositivo = None;
    }
    confirmar_gravacao(ui, n, &d);
    confirmar_modelo(ui, n, &d);
}

/// O que tem luz mas nao e controlado, com o motivo, e o relatorio para pedir suporte.
fn tambem_neste_pc(ui: &mut Ui, n: &mut Nucleo) {
    let outros: Vec<(Encontrado, String)> = n.inventario().iter().filter_map(|x| if let Suporte::SemSuporte(m) = &x.suporte { Some((x.clone(), m.clone())) } else { None }).collect();
    ui.add_space(20.0);
    ui.horizontal(|ui| {
        componentes::secao(ui, "Também neste PC");
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if Botao::novo("Ver relatório").icone(Icone::Duplicar).estilo(Estilo::Discreto).mostrar(ui).on_hover_text("Modelos e identificação técnica deste PC, para ler, copiar ou salvar").clicked() {
                n.paginas.relato = Some(Relato::dispositivo(""));
            }
        });
    });
    if outros.is_empty() {
        componentes::paragrafo(ui, "Nenhuma outra peça com luz foi reconhecida.", 12.5, tema::TEXTO_3);
    }
    for (x, motivo) in &outros {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
        let nome = format!("{} {}", x.fabricante, x.nome);
        let nome = nome.trim();
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{nome}. {motivo}")));
        let p = ui.painter();
        p.rect_stroke(r, CornerRadius::same(tema::RAIO), Stroke::new(1.0, tema::LINHA), StrokeKind::Inside);
        ladrilho(ui, pos2(r.left() + 34.0, r.center().y), 38.0, icones::do_tipo(x.tipo), tema::TEXTO_3);
        let botao = Rect::from_center_size(pos2(r.right() - 16.0 - 62.0, r.center().y), vec2(124.0, 32.0));
        let textos = Rect::from_min_max(pos2(r.left() + 66.0, r.top() + 11.0), pos2(botao.left() - 12.0, r.bottom() - 11.0));
        componentes::escrever(p, textos.with_max_y(textos.center().y), Align::Min, nome, tema::fonte(13.5), tema::TEXTO_2);
        componentes::escrever(p, textos.with_min_y(textos.center().y + 1.0), Align::Min, motivo, tema::fonte(12.0), tema::TEXTO_3);
        resp.on_hover_text(format!("{motivo}\n{}", x.tecnico));
        let mut filho = ui.new_child(UiBuilder::new().id_salt(("suporte", nome)).max_rect(botao));
        if Botao::novo("Pedir suporte").largura(botao.width()).mostrar(&mut filho).clicked() {
            n.paginas.relato = Some(Relato::dispositivo(nome));
        }
    }
}
fn situacao(s: &Situacao) -> (&str, Color32) {
    match s {
        Situacao::Funcionando => ("Funcionando", tema::TEXTO_2),
        Situacao::Desativado => ("Desativado", tema::TEXTO_3),
        Situacao::AguardandoConfirmacao => ("Precisa da sua confirmação", tema::AVISO),
        Situacao::Pausado => ("Pausado", tema::AVISO),
        Situacao::Erro(m) => (m, tema::ERRO),
    }
}

/// Larguras das colunas para o espaco disponivel. Sem espaco, tipo, conexao e LEDs descem para a segunda linha do nome.
struct Colunas {
    nome: f32,
    tipo: f32,
    conexao: f32,
    leds: f32,
    efeito: f32,
    situacao: f32,
    sincronizado: f32,
    ativo: f32,
}

impl Colunas {
    fn para(largura: f32) -> Self {
        let larga = largura >= 960.0;
        let media = largura >= 620.0;
        let se = |c: bool, v: f32| if c { v } else { 0.0 };
        let mut c = Self {
            nome: 0.0,
            tipo: se(larga, 126.0),
            conexao: se(larga, 92.0),
            leds: se(larga, 48.0),
            efeito: if larga { 170.0 } else if media { 136.0 } else { 116.0 },
            situacao: se(media, 104.0),
            sincronizado: 88.0,
            ativo: se(media, 60.0),
        };
        c.nome = largura - c.tipo - c.conexao - c.leds - c.efeito - c.situacao - c.sincronizado - c.ativo;
        c
    }
}

fn tabela(ui: &mut Ui, n: &mut Nucleo, dispositivos: &[EstadoDispositivo]) {
    let largura = ui.available_width();
    let c = Colunas::para(largura);
    let (topo, _) = ui.allocate_exact_size(vec2(largura, 24.0), Sense::hover());
    let mut x = topo.left();
    for (nome, l, centro) in [("Dispositivo", c.nome, false), ("Tipo", c.tipo, false), ("Conexão", c.conexao, false), ("LEDs", c.leds, false), ("Efeito", c.efeito, false), ("Situação", c.situacao, false), ("Sincronizado", c.sincronizado, true), ("Ativo", c.ativo, true)] {
        if l > 0.0 {
            let r = Rect::from_min_max(pos2(x + if centro { 0.0 } else { 14.0 }, topo.top()), pos2(x + l, topo.bottom()));
            componentes::escrever(ui.painter(), r, if centro { Align::Center } else { Align::Min }, nome, tema::fonte(12.0), tema::TEXTO_3);
            x += l;
        }
    }
    ui.spacing_mut().item_spacing.y = 6.0;
    for d in dispositivos {
        linha(ui, n, d, &c);
    }
}

/// Baterias. Ficam a parte da tabela porque o periferico pode nao ter luz nenhuma para controlar.
fn sem_fio(ui: &mut Ui, n: &Nucleo) {
    let lista = super::baterias(n);
    if lista.is_empty() {
        return;
    }
    let nivel = n.estado().map_or(20, |e| e.config.preferencias.nivel_bateria_fraca);
    ui.add_space(20.0);
    componentes::secao(ui, "Periféricos sem fio");
    for b in &lista {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::hover());
        let (estado, idade) = (bateria::texto_do_estado(b), bateria::texto_da_idade(b.idade_s));
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("{}: {} {estado}. {idade}", b.nome, bateria::texto_do_nivel(b).unwrap_or_default())));
        let p = ui.painter();
        p.rect_filled(r, CornerRadius::same(tema::RAIO), tema::SUPERFICIE);
        ladrilho(ui, pos2(r.left() + 34.0, r.center().y), 40.0, icones::do_tipo(b.tipo), if bateria::responde(b) { tema::TEXTO } else { tema::TEXTO_3 });
        componentes::medidor_de_bateria(p, r.with_max_x(r.right() - 20.0), b, nivel, tema::SUPERFICIE);
        let fim = r.right() - 128.0;
        let larga = r.width() >= 760.0;
        let nome_ate = if larga { r.left() + r.width() * 0.36 } else { fim };
        let textos = Rect::from_min_max(pos2(r.left() + 66.0, r.top() + 12.0), pos2(nome_ate, r.bottom() - 12.0));
        componentes::escrever(p, textos.with_max_y(textos.center().y), Align::Min, &b.nome, tema::forte(14.0), tema::TEXTO);
        let embaixo = if larga { b.tipo.nome().to_string() } else { format!("{estado}. {idade}") };
        componentes::escrever(p, textos.with_min_y(textos.center().y + 1.0), Align::Min, &embaixo, tema::fonte(12.0), tema::TEXTO_3);
        if larga {
            let meio = nome_ate + (fim - nome_ate) * 0.60;
            componentes::escrever(p, Rect::from_min_max(pos2(nome_ate + 14.0, r.top()), pos2(meio, r.bottom())), Align::Min, &estado, tema::fonte(13.0), tema::TEXTO_2);
            componentes::escrever(p, Rect::from_min_max(pos2(meio + 14.0, r.top()), pos2(fim, r.bottom())), Align::Min, &idade, tema::fonte(13.0), tema::TEXTO_3);
        }
    }
}

fn linha(ui: &mut Ui, n: &mut Nucleo, d: &EstadoDispositivo, c: &Colunas) {
    let id = &d.info.id;
    let Some(mut cfg) = n.modelo.dispositivo(id) else { return };
    let (_, r) = ui.allocate_space(vec2(ui.available_width(), 66.0));
    let resp = ui.interact(r, Id::unique(("linha", id)), Sense::click());
    let aberto = n.paginas.dispositivo.as_ref() == Some(id);
    let nome = apelido(d, n);
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, aberto, &nome));
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
    let fundo = if aberto { tema::CONTROLE } else { tema::tingir(tema::SUPERFICIE, tema::CONTROLE, 0.6 * h) };
    ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), fundo);
    if aberto {
        ui.painter().rect_filled(Rect::from_min_size(r.min + vec2(0.0, 16.0), vec2(3.0, r.height() - 32.0)), CornerRadius::same(2), tema::destaque(ui).cor);
    }
    anel_de_foco(ui, &resp, r.shrink(1.0), tema::RAIO);
    let apagado = !cfg.ativo;
    let (forte, fraco) = if apagado { (tema::TEXTO_3, tema::TEXTO_3) } else { (tema::TEXTO, tema::TEXTO_2) };
    let celula = |x: f32, l: f32| Rect::from_min_max(pos2(x + 14.0, r.top()), pos2(x + l - 4.0, r.bottom()));

    // Nome, com o que nao coube em coluna propria na segunda linha.
    ladrilho(ui, pos2(r.left() + 34.0, r.center().y), 40.0, icones::do_tipo(d.info.tipo), if apagado { tema::TEXTO_3 } else { tema::TEXTO });
    let textos = Rect::from_min_max(pos2(r.left() + 66.0, r.top() + 12.0), pos2(r.left() + c.nome - 4.0, r.bottom() - 12.0));
    let mut fim = textos.right();
    if !d.info.capacidades.testado {
        let selo = if c.tipo > 0.0 {
            componentes::selo(ui.painter(), pos2(textos.right() - 72.0, textos.top() + 1.0), "não testado", tema::AVISO)
        } else {
            let r = Rect::from_center_size(pos2(textos.right() - 10.0, textos.top() + 10.0), vec2(18.0, 18.0));
            icones::desenhar(ui.painter(), Icone::Alerta, r.center(), 15.0, tema::AVISO);
            r
        };
        ui.interact(selo, resp.id.with("selo"), Sense::hover()).on_hover_text("Não testado: compatível pelo protocolo, mas ainda não conferido em um aparelho de verdade.");
        fim = selo.left() - 8.0;
    }
    componentes::escrever(ui.painter(), Rect::from_min_max(textos.min, pos2(fim, textos.center().y)), Align::Min, &nome, tema::forte(14.0), forte);
    let detalhe = if c.tipo > 0.0 { super::relato::detalhe(&d.info) } else { format!("{}, {}, {} LEDs", d.info.tipo.nome(), d.info.conexao, d.info.total_leds()) };
    componentes::escrever(ui.painter(), textos.with_min_y(textos.center().y + 1.0), Align::Min, &detalhe, tema::fonte(12.0), tema::TEXTO_3);

    let mut x = r.left() + c.nome;
    for (texto, l) in [(d.info.tipo.nome().to_string(), c.tipo), (d.info.conexao.clone(), c.conexao), (d.info.total_leds().to_string(), c.leds)] {
        if l > 0.0 {
            componentes::escrever(ui.painter(), celula(x, l), Align::Min, &texto, tema::fonte(13.0), fraco);
            x += l;
        }
    }
    if d.situacao == Situacao::AguardandoConfirmacao {
        // Sem efeito nem chaves enquanto nada e enviado: o convite ocupa o lugar deles.
        let s = celula(x, r.right() - x);
        let c = pos2(s.left() + 8.0, s.center().y);
        icones::desenhar(ui.painter(), Icone::Alerta, c, 16.0, tema::AVISO);
        componentes::escrever(ui.painter(), s.with_min_x(s.left() + 24.0), Align::Min, situacao(&d.situacao).0, tema::fonte(13.0), tema::AVISO);
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            abrir_ou_fechar(n, id, aberto);
        }
        return;
    }
    let (efeito, cores) = efeito_atual(n, d, &cfg);
    let e = celula(x, c.efeito);
    let amostra = Rect::from_min_size(pos2(e.left(), e.center().y + 5.0), vec2((e.width() - 6.0).min(86.0), 7.0));
    componentes::escrever(ui.painter(), Rect::from_min_max(pos2(e.left(), e.center().y - 21.0), pos2(e.right(), e.center().y - 1.0)), Align::Min, &efeito, tema::fonte(13.0), fraco);
    if cfg.ativo && n.estado().is_some_and(|e| e.config.ligado) {
        componentes::amostra(ui.painter(), amostra, &cores);
    } else {
        ui.painter().rect_filled(amostra, CornerRadius::same(3), tema::CONTROLE_ALTO);
    }
    x += c.efeito;
    if c.situacao > 0.0 {
        let (texto, cor) = situacao(&d.situacao);
        let s = celula(x, c.situacao);
        let usado = componentes::escrever(ui.painter(), s, Align::Min, texto, tema::fonte(13.0), cor);
        if matches!(d.situacao, Situacao::Erro(_)) {
            ui.interact(s.with_max_x(s.left() + usado), resp.id.with("situacao"), Sense::hover()).on_hover_text(texto);
        }
        x += c.situacao;
    }
    let mut mudou = false;
    let mut chave = |ui: &mut Ui, x: f32, l: f32, valor: &mut bool, nome: &str, ativo: bool| {
        let area = Rect::from_center_size(pos2(x + l / 2.0, r.center().y), vec2(38.0, 22.0));
        let mut filho = ui.new_child(UiBuilder::new().id_salt((nome, id)).max_rect(area));
        filho.add_enabled_ui(ativo, |ui| mudou |= alavanca(ui, valor, nome).changed());
    };
    chave(ui, x, c.sincronizado, &mut cfg.sincronizado, "Sincronizado", cfg.ativo);
    x += c.sincronizado;
    if c.ativo > 0.0 {
        chave(ui, x, c.ativo, &mut cfg.ativo, "Ativo", true);
    }
    if mudou {
        n.definir_dispositivo(id, cfg);
    }
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        abrir_ou_fechar(n, id, aberto);
    }
}

/// Escolher uma linha vale mais que um cadastro pela metade no painel ao lado.
fn abrir_ou_fechar(n: &mut Nucleo, id: &str, aberto: bool) {
    let ocupado = n.paginas.manual.take().is_some() | n.paginas.adicionar.take().is_some();
    n.paginas.dispositivo = (!aberto || ocupado).then(|| id.to_owned());
}

/// O efeito que o usuario ve: se as zonas divergem diz isso, e se o chip troca o efeito mostra o do chip.
fn efeito_atual(n: &Nucleo, d: &EstadoDispositivo, cfg: &ConfigDispositivo) -> (String, Vec<Cor>) {
    let Some(e) = n.estado() else { return Default::default() };
    let zonas: Vec<_> = d.info.zonas.iter().map(|z| previa::iluminacao_da_zona(&e.config, cfg, &z.id)).collect();
    let Some(primeira) = zonas.first() else { return Default::default() };
    if zonas.iter().any(|z| z != primeira) {
        return ("Por zona".into(), zonas.iter().flat_map(|z| resumo(z).1.first().copied()).take(8).collect());
    }
    let chip = previa::no_chip(&d.info, cfg, primeira);
    let (nome, cores) = resumo(chip.as_ref().unwrap_or(primeira));
    (nome.into(), cores.to_vec())
}

fn painel(ui: &mut Ui, n: &mut Nucleo, d: &EstadoDispositivo, area: Rect) {
    let id = d.info.id.clone();
    let nome = apelido(d, n);
    coluna(ui, area, "painel", |ui| {
        cartao(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            ui.horizontal(|ui| {
                let largura = ui.available_width() - 34.0 - 8.0;
                ui.allocate_ui_with_layout(vec2(largura, 40.0), egui::Layout::top_down(Align::Min), |ui| {
                    ui.set_width(largura);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    componentes::rotulo(ui, &nome, tema::forte(16.0), tema::TEXTO);
                    componentes::rotulo(ui, &super::relato::detalhe(&d.info), tema::fonte(12.5), tema::TEXTO_3);
                });
                if componentes::botao_icone(ui, Icone::Fechar, "Fechar o painel").clicked() {
                    n.paginas.dispositivo = None;
                }
            });
            let saidas = n.estado().map(|e| previa::saidas(&e.config, &d.info)).unwrap_or_default();
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), retrato(d, &saidas, ui.available_width())), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::POCO);
            n.animou |= n.previa.animada;
            arte::desenhar(&ui.painter_at(r), &n.luz, r.shrink(14.0), &d.info, &saidas, n.previa.cores(&id).unwrap_or_default());
            if let Situacao::Erro(m) = &d.situacao {
                nota(ui, Icone::Alerta, tema::ERRO, m);
            }
            if d.situacao == Situacao::AguardandoConfirmacao {
                return modelo_nao_testado(ui, n, &id);
            }
            let mut opcoes = vec![(Aba::Efeito, "Efeito")];
            if d.info.zonas.len() > 1 || d.info.zonas.iter().any(|z| z.redimensionavel.is_some()) {
                opcoes.push((Aba::Zonas, "Zonas"));
            }
            opcoes.extend([(Aba::Ajustes, "Ajustes"), (Aba::Detalhes, "Detalhes")]);
            if !opcoes.iter().any(|o| o.0 == n.paginas.aba) {
                n.paginas.aba = Aba::Efeito;
            }
            segmentos(ui, "abas", &mut n.paginas.aba, &opcoes);
            ui.add_space(2.0);
            match n.paginas.aba {
                Aba::Efeito => aba_efeito(ui, n, d),
                Aba::Zonas => aba_zonas(ui, n, d),
                Aba::Ajustes => aba_ajustes(ui, n, d),
                Aba::Detalhes => aba_detalhes(ui, n, d),
            }
        });
    });
}

fn modelo_nao_testado(ui: &mut Ui, n: &mut Nucleo, id: &str) {
    nota(ui, Icone::Alerta, tema::AVISO, "Nada foi enviado a esta peça até agora.");
    componentes::secao(ui, "Este modelo nunca foi conferido");
    componentes::paragrafo(ui, "O Matiz conhece o jeito de falar com peças parecidas, mas ninguém confirmou que ele vale para este modelo.", 13.0, tema::TEXTO_2);
    componentes::paragrafo(ui, "Pode funcionar bem. Se o modelo for diferente, um engano pode atrapalhar a luz da peça: cor errada, luz travada até desligar o PC ou, em casos raros, um ajuste que só o programa do fabricante corrige.", 13.0, tema::TEXTO_2);
    ui.add_space(4.0);
    if Botao::novo("Controlar mesmo assim…").largura(ui.available_width()).mostrar(ui).clicked() {
        n.paginas.confirmar_modelo = Some((id.to_owned(), false));
    }
    if Botao::novo("Deixar como está").estilo(Estilo::Discreto).largura(ui.available_width()).mostrar(ui).on_hover_text("O Matiz continua sem enviar nada a ela").clicked() {
        n.dispensar(&format!("confirmar:{id}"));
        n.paginas.dispositivo = None;
    }
}

fn confirmar_modelo(ui: &Ui, n: &mut Nucleo, d: &EstadoDispositivo) {
    let Some((id, mut ciente)) = n.paginas.confirmar_modelo.clone().filter(|(id, _)| *id == d.info.id) else { return };
    let titulo = format!("Controlar {}?", d.info.nome);
    let r = dialogo_com(ui, Dialogo { titulo: &titulo, confirmar: "Controlar", estilo: Estilo::Principal, outra: None, pode: ciente }, |ui| {
        componentes::paragrafo(ui, "O Matiz vai começar a mandar cores para ela agora. Se algo parecer errado, desligue “Controlar com o Matiz” na aba Ajustes.", 13.5, tema::TEXTO_2);
        componentes::caixa_de_marcar(ui, &mut ciente, "Entendi que este modelo não foi testado e que a luz da peça pode se comportar mal.");
    });
    n.paginas.confirmar_modelo = match r {
        None => Some((id, ciente)),
        Some(Escolha::Confirmar) => {
            if let Some(mut cfg) = n.modelo.dispositivo(&id) {
                cfg.confirmado = true;
                cfg.ativo = true;
                n.definir_dispositivo(&id, cfg);
            }
            None
        }
        Some(_) => None,
    };
}

fn retrato(d: &EstadoDispositivo, saidas: &[previa::Saida], largura: f32) -> f32 {
    ((largura - 28.0) / arte::proporcao(&d.info, saidas) + 28.0).clamp(92.0, 190.0)
}

fn nota_do_chip(ui: &mut Ui, d: &EstadoDispositivo, cfg: &ConfigDispositivo, i: &matiz_nucleo::Iluminacao) {
    if let Some(chip) = previa::no_chip(&d.info, cfg, i) {
        nota(ui, Icone::Info, tema::TEXTO_2, &format!("O chip não tem {}; vai mostrar {}.", motor::nome(i.efeito), motor::nome(chip.efeito)));
    }
}

fn aba_efeito(ui: &mut Ui, n: &mut Nucleo, d: &EstadoDispositivo) {
    let id = &d.info.id;
    let Some(mut cfg) = n.modelo.dispositivo(id) else { return };
    let global = n.modelo.global();
    let antes = cfg.clone();
    ui.add_enabled_ui(cfg.ativo, |ui| {
        let mut sincronizado = cfg.sincronizado;
        if segmentos(ui, "seguir", &mut sincronizado, &[(true, "Seguir o geral"), (false, "Efeito próprio")]) {
            cfg.sincronizado = sincronizado;
            // Nunca configurado: parte do que esta aceso agora, para nada saltar de repente.
            if !sincronizado && cfg.iluminacao == ConfigDispositivo::default().iluminacao {
                cfg.iluminacao = global.clone();
            }
        }
        if cfg.sincronizado {
            let (nome, cores) = resumo(&global);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(64.0, 10.0), Sense::hover());
                componentes::amostra(ui.painter(), r, cores);
                componentes::rotulo(ui, nome, tema::fonte(13.5), tema::TEXTO);
            });
            nota_do_chip(ui, d, &cfg, &global);
            componentes::paragrafo(ui, "Para mudar, edite o efeito geral em Início ou escolha um efeito próprio.", 12.5, tema::TEXTO_3);
        } else {
            nota_do_chip(ui, d, &cfg, &cfg.iluminacao);
            editor::editar(ui, &format!("dispositivo {id}"), &mut cfg.iluminacao, Modo::Compacto);
        }
    });
    if !cfg.ativo {
        componentes::paragrafo(ui, "O Matiz não controla este dispositivo. Ligue o controle em Ajustes.", 12.5, tema::TEXTO_2);
    }
    if cfg != antes {
        n.definir_dispositivo(id, cfg);
    }
}

fn aba_zonas(ui: &mut Ui, n: &mut Nucleo, d: &EstadoDispositivo) {
    let id = &d.info.id;
    let Some(mut cfg) = n.modelo.dispositivo(id) else { return };
    let antes = cfg.clone();
    ui.add_enabled_ui(cfg.ativo, |ui| {
        for (k, z) in d.info.zonas.iter().enumerate() {
            if k > 0 {
                componentes::divisoria(ui);
            }
            ui.push_id(&z.id, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
                    let vazia = cfg.zonas.get(&z.id).is_some_and(|c| c.vazia);
                    let leds = if vazia { "vazia".to_string() } else if z.leds.len() == 1 { "1 LED".to_string() } else { format!("{} LEDs", z.leds.len()) };
                    let usado = componentes::escrever(ui.painter(), r, Align::Max, &leds, tema::fonte(12.5), tema::TEXTO_3);
                    componentes::escrever(ui.painter(), r.with_max_x(r.right() - usado - 8.0), Align::Min, &z.nome, tema::forte(13.5), tema::TEXTO);
                });
                let zona = cfg.zonas.entry(z.id.clone()).or_default();
                let livre = z.redimensionavel.is_some() || z.id.starts_with("jrgb");
                if livre {
                    o_que_esta_ligado(ui, n, id, z, zona);
                }
                if zona.vazia {
                    return;
                }
                let (tira, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                let cores = n.previa.cores(id).and_then(|c| c.get(k)).map(Vec::as_slice).unwrap_or_default();
                arte::tira(ui.painter(), &n.luz, tira, cores);
                let mut propria = zona.iluminacao.is_some();
                if segmentos(ui, "zona", &mut propria, &[(false, "Igual ao dispositivo"), (true, "Efeito próprio")]) {
                    let base = if cfg.sincronizado { n.modelo.global() } else { cfg.iluminacao.clone() };
                    zona.iluminacao = propria.then_some(base);
                }
                let vale = zona.iluminacao.clone().unwrap_or_else(|| if cfg.sincronizado { n.modelo.global() } else { cfg.iluminacao.clone() });
                if let Some(chip) = previa::na_zona(z, &vale) {
                    let quem = if z.nome.starts_with("Faixa") { "A faixa" } else { "Esta zona" };
                    nota(ui, Icone::Info, tema::TEXTO_2, &format!("{quem} não tem {}; vai mostrar {}.", motor::nome(vale.efeito), motor::nome(chip.efeito)));
                }
                if let Some(i) = &mut zona.iluminacao {
                    editor::editar(ui, &format!("zona {id} {}", z.id), i, Modo::Compacto);
                }
                if let Some(i) = cfg.zonas.get(&z.id).and_then(|z| z.iluminacao.clone()).filter(|_| z.efeitos_firmware.is_empty()) {
                    nota_do_chip(ui, d, &cfg, &i);
                }
            });
        }
    });
    // Zona sem nada definido nao precisa ocupar a configuracao.
    cfg.zonas.retain(|k, z| z.vazia || z.montagem.is_some() || z.leds.is_some() || z.iluminacao.is_some() || antes.zonas.contains_key(k));
    if cfg != antes {
        n.definir_dispositivo(id, cfg);
    }
}

/// O que a pessoa ligou nesta saida: descobrir com perguntas, dizer a mao ou marcar como vazia.
fn o_que_esta_ligado(ui: &mut Ui, n: &mut Nucleo, id: &str, z: &matiz_nucleo::Zona, zona: &mut ConfigZona) {
    linha_de_ajuste(ui, "Nada ligado aqui", "A saída some dos desenhos do PC.", 38.0, |ui| {
        alavanca(ui, &mut zona.vazia, "Nada ligado aqui");
    });
    let Some((min, max)) = z.redimensionavel.filter(|_| !zona.vazia) else { return };
    let resumo = match &zona.montagem {
        Some(m) => descobrir::descrever(m),
        None => "Ainda não sabemos o que é. Com o formato certo, o efeito cabe inteiro na peça.".into(),
    };
    componentes::paragrafo(ui, &resumo, 12.5, if zona.montagem.is_some() { tema::TEXTO } else { tema::TEXTO_3 });
    let chave = (id.to_owned(), z.id.clone());
    let montando = n.paginas.montando.as_ref() == Some(&chave);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if Botao::novo(if zona.montagem.is_some() { "Descobrir de novo" } else { "Descobrir" }).icone(Icone::Localizar).mostrar(ui).on_hover_text("O Matiz acende cores e você diz o que vê").clicked() {
            n.descobrir(id, Some(&z.id));
        }
        if Botao::novo(if montando { "Fechar os campos" } else { "Dizer à mão" }).estilo(Estilo::Discreto).mostrar(ui).clicked() {
            n.paginas.montando = (!montando).then_some(chave);
        }
    });
    if montando {
        let mut m = zona.montagem.clone().unwrap_or_else(|| super::relato::montagem_inicial((z.leds.len() as u16).clamp(min, max)));
        let quadro = egui::Frame::new().fill(tema::FUNDO).corner_radius(tema::RAIO).inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if descobrir::editar_montagem(ui, &mut m, max) {
                m.normalizar();
                zona.leds = Some(m.total());
                zona.montagem = Some(m);
            }
        });
        if std::mem::take(&mut n.paginas.rolar_ate_a_montagem) {
            quadro.response.scroll_to_me(Some(Align::Center));
        }
    }
}
fn aba_ajustes(ui: &mut Ui, n: &mut Nucleo, d: &EstadoDispositivo) {
    let id = &d.info.id;
    let Some(mut cfg) = n.modelo.dispositivo(id) else { return };
    let antes = cfg.clone();
    super::manual::ajustes(ui, n, d);
    linha_de_ajuste(ui, "Controlar com o Matiz", "Desligado, o Matiz não envia nada para este dispositivo.", 38.0, |ui| {
        alavanca(ui, &mut cfg.ativo, "Controlar com o Matiz");
    });
    componentes::divisoria(ui);
    let t = porcento(cfg.brilho);
    deslizante(ui, "Limite de brilho", &mut cfg.brilho, 1.0, &t);
    componentes::divisoria(ui);
    componentes::rotulo(ui, "Correção de cor", tema::fonte(13.5), tema::TEXTO);
    componentes::paragrafo(ui, "Iguale o tom entre peças diferentes. Comece com a cor branca e baixe o canal que sobra.", 12.0, tema::TEXTO_3);
    for (k, (canal, cor)) in [("Vermelho", Color32::from_rgb(255, 84, 76)), ("Verde", Color32::from_rgb(74, 214, 120)), ("Azul", Color32::from_rgb(92, 142, 255))].into_iter().enumerate() {
        let t = porcento(cfg.correcao[k]);
        deslizante_colorido(ui, canal, &mut cfg.correcao[k], 1.0, &t, Some(cor));
    }
    if cfg.correcao != [1.0; 3] && Botao::novo("Voltar à cor original").estilo(Estilo::Discreto).mostrar(ui).clicked() {
        cfg.correcao = [1.0; 3];
    }
    componentes::divisoria(ui);
    componentes::rotulo(ui, "Apelido", tema::fonte(13.5), tema::TEXTO);
    let editando = n.paginas.apelido.take().filter(|(dono, _)| dono == id);
    let mut texto = editando.map_or_else(|| cfg.apelido.clone().unwrap_or_default(), |(_, t)| t);
    let r = componentes::campo(ui, "apelido", &mut texto, &d.info.nome, 60);
    if r.lost_focus() {
        let novo = texto.trim().to_owned();
        cfg.apelido = (!novo.is_empty()).then_some(novo);
    } else if r.has_focus() || r.changed() {
        n.paginas.apelido = Some((id.clone(), texto));
    }
    if d.info.capacidades.evita_quadro_a_quadro {
        componentes::divisoria(ui);
        linha_de_ajuste(ui, "Sincronia nas fans", "As fans animam em sincronia com o resto. Se elas piscarem, desligue aqui: o chip da placa assume com efeitos próprios.", 38.0, |ui| {
            alavanca(ui, &mut cfg.quadro_a_quadro, "Sincronia nas fans");
        });
    }
    if cfg != antes {
        n.definir_dispositivo(id, cfg);
    }
}

fn aba_detalhes(ui: &mut Ui, n: &mut Nucleo, d: &EstadoDispositivo) {
    let id = &d.info.id;
    if Botao::novo("Identificar").icone(Icone::Localizar).largura(ui.available_width()).mostrar(ui).on_hover_text("Pisca este dispositivo em branco por 2 segundos").clicked() {
        n.pedir(Pedido::Identificar { id: id.clone() });
    }
    if !d.info.capacidades.testado {
        nota(ui, Icone::Alerta, tema::AVISO, "Compatível, mas não testado: o protocolo é conhecido, só que ainda não foi conferido neste modelo.");
    }
    let (texto, _) = situacao(&d.situacao);
    let mut linhas: Vec<(&str, String)> = vec![("Situação", texto.to_string()), ("Tipo", d.info.tipo.nome().into()), ("Conexão", d.info.conexao.clone()), ("LEDs", d.info.total_leds().to_string())];
    linhas.extend(d.info.firmware.clone().map(|f| ("Firmware", f)));
    linhas.push(("Animação", if d.usando_firmware { "no chip".into() } else { format!("até {} quadros/s", d.info.capacidades.fps_max) }));
    linhas.extend(d.estatisticas.iter().map(|e| (e.rotulo.as_str(), e.valor.clone())));
    ui.add_space(2.0);
    grade_de_dados(ui, &linhas);
    if d.info.capacidades.grava_inicializacao {
        componentes::divisoria(ui);
        cor_de_inicio(ui, n, d);
    }
}

/// Pares de rotulo e valor em duas colunas.
pub fn grade_de_dados(ui: &mut Ui, linhas: &[(&str, String)]) {
    let vao = 16.0;
    let l = (ui.available_width() - vao) / 2.0;
    let altura = 42.0;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), linhas.len().div_ceil(2) as f32 * altura), Sense::hover());
    for (k, (rotulo, valor)) in linhas.iter().enumerate() {
        let c = Rect::from_min_size(r.min + vec2((k % 2) as f32 * (l + vao), (k / 2) as f32 * altura), vec2(l, altura));
        componentes::escrever(ui.painter(), c.with_max_y(c.top() + 17.0), Align::Min, rotulo, tema::fonte(12.0), tema::TEXTO_3);
        componentes::escrever(ui.painter(), Rect::from_min_max(pos2(c.left(), c.top() + 17.0), pos2(c.right(), c.top() + 36.0)), Align::Min, valor, tema::fonte(13.5), tema::TEXTO);
    }
}

fn cor_de_inicio(ui: &mut Ui, n: &mut Nucleo, d: &EstadoDispositivo) {
    let id = &d.info.id;
    componentes::rotulo(ui, "Cor antes do Windows", tema::fonte(13.5), tema::TEXTO);
    componentes::paragrafo(ui, "A cor que o dispositivo mostra sozinho, do botão de ligar até o Matiz assumir.", 12.0, tema::TEXTO_3);
    let padrao = n.modelo.global().cor_principal();
    let mut cor = *n.paginas.cor_de_inicio.entry(id.clone()).or_insert(padrao);
    egui::Frame::new().fill(tema::FUNDO).corner_radius(tema::RAIO).inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if seletor_cor::mostrar(ui, &format!("inicio {id}"), &mut cor) {
            n.paginas.cor_de_inicio.insert(id.clone(), cor);
        }
    });
    let pode = d.situacao == Situacao::Funcionando;
    ui.add_enabled_ui(pode, |ui| {
        let r = Botao::novo("Gravar no chip…").largura(ui.available_width()).mostrar(ui).on_disabled_hover_text("Disponível quando o dispositivo estiver funcionando");
        if r.clicked() {
            n.paginas.confirmar_gravacao = Some((id.clone(), cor));
        }
    });
}

fn confirmar_gravacao(ui: &Ui, n: &mut Nucleo, d: &EstadoDispositivo) {
    let Some((id, cor)) = n.paginas.confirmar_gravacao.clone().filter(|(id, _)| *id == d.info.id) else { return };
    let nome = apelido(d, n);
    let r = dialogo_com(ui, Dialogo { titulo: "Gravar esta cor no chip?", confirmar: "Gravar no chip", estilo: Estilo::Principal, outra: None, pode: true }, |ui| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            ui.painter().rect(r, CornerRadius::same(tema::RAIO), cor32(cor), Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                componentes::rotulo(ui, &nome, tema::forte(13.5), tema::TEXTO);
                componentes::rotulo(ui, &cor.hex(), tema::fonte(12.5), tema::TEXTO_2);
            });
        });
        let alvo = match d.info.tipo {
            TipoDispositivo::PlacaMae => "da placa-mãe",
            TipoDispositivo::PlacaVideo => "da placa de vídeo",
            TipoDispositivo::Memoria => "do pente de memória",
            TipoDispositivo::Teclado => "do teclado",
            _ => "do dispositivo",
        };
        componentes::paragrafo(ui, &format!("A cor vai para a memória permanente {alvo} e aparece toda vez que o PC ligar, antes do Windows."), 13.5, tema::TEXTO_2);
        nota(ui, Icone::Alerta, tema::AVISO, "Essa memória aguenta um número limitado de gravações. Use poucas vezes, só quando quiser mesmo trocar a cor.");
    });
    if let Some(r) = r {
        n.paginas.confirmar_gravacao = None;
        if r == Escolha::Confirmar {
            n.pedir(Pedido::GravarInicializacao { id, cor });
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn colunas_sempre_deixam_espaco_para_o_nome() {
        for l in [420.0, 480.0, 619.0, 620.0, 700.0, 959.0, 960.0, 1400.0, 3600.0] {
            let c = Colunas::para(l);
            assert!(c.nome >= 180.0, "{l}: {}", c.nome);
            let soma = c.nome + c.tipo + c.conexao + c.leds + c.efeito + c.situacao + c.sincronizado + c.ativo;
            assert!((soma - l).abs() < 0.01);
        }
    }
}
