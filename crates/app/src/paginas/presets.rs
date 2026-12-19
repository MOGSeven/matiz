//! Presets: busca, categorias, o menu de cada um, compartilhar e importar por codigo.
use super::{apelido, cabecalho, coluna, dialogo_com, Dialogo, Escolha, Pagina};
use crate::app::{contorno_de_escolha, Nucleo};
use crate::componentes::{self, anel_de_foco, Botao, Estilo};
use crate::estudio::{combina, contem, nome_livre, Estudio};
use crate::icones::{self, Icone};
use crate::tema;
use eframe::egui::{self, pos2, vec2, Align, CornerRadius, CursorIcon, Id, Rect, Role, Sense, Ui, WidgetInfo};
use matiz_nucleo::{compartilhar, Config, Iluminacao, Pedido, Preset};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Categoria {
    #[default]
    Todos,
    Meus,
    /// Grupo de fabrica, pela posicao em `presets::categorias()`.
    Grupo(usize),
    Camadas,
}

#[derive(Default)]
pub struct Memoria {
    pub busca: String,
    pub categoria: Categoria,
    /// Nome atual e o que esta sendo digitado.
    pub renomear: Option<(String, String)>,
    pub importar: Option<Importacao>,
}

#[derive(Default)]
pub struct Importacao {
    texto: String,
    lido: Option<Result<Preset, String>>,
    nome: String,
}

impl Importacao {
    /// Chamado quando o texto muda. Nome repetido ja vem trocado por um livre.
    fn ler<'a>(&mut self, usados: impl Iterator<Item = &'a str> + Clone) {
        self.lido = (!self.texto.trim().is_empty()).then(|| compartilhar::decodificar(&self.texto));
        if let Some(Ok(p)) = &self.lido {
            self.nome = nome_livre(&p.nome, usados);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Acao {
    Aplicar,
    Editar,
    Duplicar,
    Renomear,
    Compartilhar,
    Excluir,
}

/// Nomes que ja significam alguma coisa: os do usuario e os de fabrica.
pub fn nomes(n: &Nucleo) -> Vec<String> {
    let meus = n.estado().map(|e| e.config.presets.iter().map(|p| p.nome.clone()).collect::<Vec<_>>()).unwrap_or_default();
    meus.into_iter().chain(n.fabrica.iter().map(|p| p.nome.clone())).collect()
}

fn existe(n: &Nucleo, nome: &str) -> bool {
    nomes(n).iter().any(|x| x.to_lowercase() == nome.trim().to_lowercase())
}

/// Meus presets primeiro, depois os de fabrica.
pub fn todos(n: &Nucleo) -> Vec<(Preset, bool)> {
    let meus = n.estado().map(|e| e.config.presets.clone()).unwrap_or_default();
    meus.into_iter().map(|p| (p, true)).chain(n.fabrica.iter().cloned().map(|p| (p, false))).collect()
}

pub fn abrir_no_estudio(n: &mut Nucleo, nome: &str, i: Iluminacao) {
    n.paginas.estudio = Some(Estudio::novo(i, nome));
    n.ir_para = Some(Pagina::Estudio);
}

pub fn executar(ui: &Ui, n: &mut Nucleo, acao: Acao, p: &Preset, do_usuario: bool) {
    match acao {
        Acao::Aplicar => aplicar(n, p.iluminacao.clone()),
        Acao::Editar => {
            // O de fabrica nao muda: a edicao dele nasce com outro nome.
            let nome = if do_usuario { p.nome.clone() } else { nome_livre(&p.nome, nomes(n).iter().map(String::as_str)) };
            abrir_no_estudio(n, &nome, p.iluminacao.clone());
        }
        Acao::Duplicar => {
            let nome = nome_livre(&p.nome, nomes(n).iter().map(String::as_str));
            n.pedir(Pedido::SalvarPreset { nome, iluminacao: p.iluminacao.clone() });
        }
        Acao::Renomear => n.paginas.presets.renomear = Some((p.nome.clone(), p.nome.clone())),
        Acao::Compartilhar => {
            ui.ctx().copy_text(compartilhar::codificar(p));
            n.avisar("Código copiado. Cole onde quiser. Ele leva só o nome, as cores e os ajustes.");
        }
        Acao::Excluir => n.paginas.excluir_preset = Some(p.nome.clone()),
    }
}

/// No alvo escolhido na pagina: tudo ou um dispositivo, que deixa de seguir o efeito geral.
fn aplicar(n: &mut Nucleo, i: Iluminacao) {
    let Some(id) = n.paginas.alvo.clone() else { return n.aplicar_preset(i) };
    if let Some(mut c) = n.modelo.dispositivo(&id) {
        c.iluminacao = i;
        c.sincronizado = false;
        n.definir_dispositivo(&id, c);
    }
}

fn iluminacao_do_alvo(n: &Nucleo) -> Iluminacao {
    match &n.paginas.alvo {
        Some(id) => n.modelo.dispositivo(id).map(|c| if c.sincronizado { n.modelo.global() } else { c.iluminacao }).unwrap_or_default(),
        None => n.modelo.global(),
    }
}

pub fn mostrar(ui: &mut Ui, n: &mut Nucleo) {
    let Some(e) = n.estado() else { return };
    let alvos: Vec<(Option<String>, String)> = std::iter::once((None, "Tudo".to_string())).chain(e.dispositivos.iter().map(|d| (Some(d.info.id.clone()), apelido(d, n)))).collect();
    // O dispositivo escolhido pode ter sido desconectado.
    if !alvos.iter().any(|a| a.0 == n.paginas.alvo) {
        n.paginas.alvo = None;
    }
    let mut alvo = n.paginas.alvo.clone();
    let lista = todos(n);
    let meus = lista.iter().filter(|p| p.1).count();
    let resumo = match meus {
        0 => format!("{} prontos. Os seus aparecem aqui quando você salvar.", lista.len()),
        1 => format!("1 seu e {} prontos", lista.len() - 1),
        _ => format!("{meus} seus e {} prontos", lista.len() - meus),
    };
    let mut importar = false;
    let area = cabecalho(ui, "Presets", &resumo, 412.0, |ui| {
        importar = Botao::novo("Importar").icone(Icone::Importar).mostrar(ui).on_hover_text("Usar um código que alguém compartilhou").clicked();
        ui.add_space(6.0);
        ui.scope(|ui| {
            ui.set_max_width(190.0);
            componentes::lista(ui, "alvo", "Aplicar em", &mut alvo, &alvos);
        });
        ui.label(egui::RichText::new("Aplicar em").size(13.0).color(tema::TEXTO_2));
    });
    n.paginas.alvo = alvo;
    if importar {
        n.paginas.presets.importar = Some(Importacao::default());
    }

    // Busca e categorias ficam paradas; so a grade rola.
    let filtros = area.with_max_y(area.top() + 34.0);
    let campo = filtros.with_max_x(filtros.left() + 220.0_f32.min(filtros.width() * 0.34));
    let mut f = ui.new_child(egui::UiBuilder::new().id_salt("busca").max_rect(campo));
    componentes::campo(&mut f, "busca", &mut n.paginas.presets.busca, "Buscar preset", 40);
    if n.paginas.presets.busca.is_empty() {
        icones::desenhar(ui.painter(), Icone::Busca, pos2(campo.right() - 18.0, campo.top() + 17.0), 16.0, tema::TEXTO_3);
    }
    let mut f = ui.new_child(egui::UiBuilder::new().id_salt("categorias").max_rect(Rect::from_min_max(pos2(campo.right() + 12.0, filtros.top()), pos2(filtros.right(), area.bottom()))));
    let grupos = n.grupos.clone();
    let mut fichas = vec![(Categoria::Todos, "Todos"), (Categoria::Meus, "Meus presets")];
    fichas.extend(grupos.iter().enumerate().map(|(k, g)| (Categoria::Grupo(k), g.0)));
    fichas.push((Categoria::Camadas, "Com camadas"));
    componentes::pilulas(&mut f, "categorias", &mut n.paginas.presets.categoria, &fichas);
    let topo = f.min_rect().bottom().max(filtros.bottom()) + 16.0;

    let atual = iluminacao_do_alvo(n);
    let Memoria { busca, categoria, .. } = &n.paginas.presets;
    let (buscando, categoria) = (!busca.trim().is_empty(), *categoria);
    let serve = |p: &Preset| combina(p, busca) && (categoria != Categoria::Camadas || com_camadas(p));
    let meus: Vec<_> = match categoria {
        Categoria::Grupo(_) => Vec::new(),
        _ => lista.into_iter().filter(|(p, u)| *u && serve(p)).collect(),
    };
    // Cada grupo vira uma secao; procurar por "neon" tambem acha o grupo com esse nome.
    let secoes: Vec<(&str, Vec<(Preset, bool)>)> = grupos
        .iter()
        .enumerate()
        .filter(|(k, _)| match categoria {
            Categoria::Meus => false,
            Categoria::Grupo(g) => g == *k,
            _ => true,
        })
        .map(|(_, (nome, lista))| (*nome, lista.iter().filter(|p| serve(p) || buscando && contem(nome, busca)).map(|p| (p.clone(), false)).collect()))
        .filter(|(_, l): &(&str, Vec<_>)| !l.is_empty())
        .collect();
    coluna(ui, area.with_min_y(topo), "grade", |ui| {
        let mostrar_meus = !meus.is_empty() || matches!(categoria, Categoria::Todos | Categoria::Meus) && !buscando;
        if secoes.is_empty() && !mostrar_meus {
            return nada_encontrado(ui, n);
        }
        if mostrar_meus {
            componentes::secao(ui, "Meus presets");
            ui.add_space(2.0);
            if grade(ui, n, &meus, &atual, CARTAO, !buscando) {
                let i = n.modelo.global();
                abrir_no_estudio(n, "", i);
            }
            ui.add_space(16.0);
        }
        for (nome, lista) in &secoes {
            componentes::secao(ui, nome);
            ui.add_space(2.0);
            grade(ui, n, lista, &atual, CARTAO, false);
            ui.add_space(16.0);
        }
    });
}

fn com_camadas(p: &Preset) -> bool {
    p.iluminacao.camadas.iter().any(|c| c.ativa)
}

fn nada_encontrado(ui: &mut Ui, n: &mut Nucleo) {
    ui.add_space(40.0);
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new("Nenhum preset com esse filtro").font(tema::forte(15.0)));
        componentes::paragrafo(ui, "Tente outra palavra ou veja todos de novo.", 13.0, tema::TEXTO_2);
        ui.add_space(6.0);
        if componentes::botao(ui, "Limpar filtros").clicked() {
            n.paginas.presets.busca.clear();
            n.paginas.presets.categoria = Categoria::Todos;
        }
    });
}

/// Largura minima e altura.
pub type Tamanho = (f32, f32);
const CARTAO: Tamanho = (164.0, 112.0);
pub const CARTAO_PEQUENO: Tamanho = (138.0, 98.0);
pub const VAO: f32 = 10.0;

pub fn colunas(largura: f32, t: Tamanho) -> usize {
    ((largura + VAO) / (t.0 + VAO)).floor().max(2.0) as usize
}

/// Cartoes em grade. Com `criar`, o ultimo lugar abre o Estudio; devolve se ele foi clicado.
pub fn grade(ui: &mut Ui, n: &mut Nucleo, lista: &[(Preset, bool)], atual: &Iluminacao, t: Tamanho, criar: bool) -> bool {
    let largura = ui.available_width();
    let colunas = colunas(largura, t);
    let tamanho = vec2((largura - VAO * (colunas as f32 - 1.0)) / colunas as f32, t.1);
    let total = lista.len() + criar as usize;
    let mut clicou = false;
    ui.spacing_mut().item_spacing = vec2(VAO, VAO);
    for inicio in (0..total).step_by(colunas) {
        let (_, linha) = ui.allocate_space(vec2(largura, tamanho.y));
        // Linha fora da vista nao custa nada, nem o calculo da miniatura.
        if !ui.is_rect_visible(linha) {
            continue;
        }
        for k in inicio..(inicio + colunas).min(total) {
            let r = Rect::from_min_size(linha.min + vec2((k - inicio) as f32 * (tamanho.x + VAO), 0.0), tamanho);
            match lista.get(k) {
                Some((p, do_usuario)) => {
                    if let Some(a) = cartao(ui, n, r, p, *do_usuario, p.iluminacao == *atual) {
                        executar(ui, n, a, p, *do_usuario);
                    }
                }
                None => clicou |= cartao_de_criar(ui, r),
            }
        }
    }
    clicou
}

fn cartao_de_criar(ui: &mut Ui, r: Rect) -> bool {
    let resp = ui.interact(r, Id::unique("criar preset"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Criar no Estúdio"));
    let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
    ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::tingir(tema::FUNDO, tema::SUPERFICIE, h));
    contorno_de_escolha(ui, r, false, 1.0);
    icones::desenhar(ui.painter(), Icone::Mais, r.center() - vec2(0.0, 12.0), 22.0, tema::tingir(tema::TEXTO_2, tema::TEXTO, h));
    componentes::escrever(ui.painter(), Rect::from_center_size(r.center() + vec2(0.0, 16.0), vec2(r.width() - 16.0, 18.0)), Align::Center, "Criar no Estúdio", tema::fonte(13.0), tema::TEXTO);
    anel_de_foco(ui, &resp, r, tema::RAIO);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// Cartao com a miniatura, animada so sob o mouse ou com foco. O menu tambem abre com o botao direito.
fn cartao(ui: &mut Ui, n: &mut Nucleo, r: Rect, p: &Preset, do_usuario: bool, escolhido: bool) -> Option<Acao> {
    let id = Id::unique(("preset", &p.nome, do_usuario));
    let resp = ui.interact(r, id, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, escolhido, &p.nome));
    let canto = Rect::from_center_size(pos2(r.right() - 18.0, r.bottom() - 17.0), vec2(28.0, 26.0));
    // Interage depois do cartao para ficar por cima dele.
    let menu = ui.interact(canto, id.with("menu"), Sense::click());
    menu.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Opções de {}", p.nome)));
    let vivo = resp.hovered() || resp.has_focus() || menu.hovered();
    let h = ui.ctx().animate_bool_with_time(id, vivo, ui.style().animation_time);
    ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::tingir(tema::SUPERFICIE, tema::CONTROLE, h));
    let faixa = Rect::from_min_max(r.min + vec2(6.0, 6.0), pos2(r.right() - 6.0, r.bottom() - 33.0));
    ui.painter().rect_filled(faixa, CornerRadius::same(5), tema::POCO);
    n.miniatura(ui, faixa.shrink(4.0), &chave(&p.nome, do_usuario), &p.iluminacao, vivo);
    contorno_de_escolha(ui, r, escolhido, h);
    let mut inicio = r.left() + 11.0;
    if com_camadas(p) {
        icones::desenhar(ui.painter(), Icone::Estudio, pos2(inicio + 7.0, r.bottom() - 17.0), 14.0, tema::TEXTO_2);
        inicio += 20.0;
    }
    let texto = Rect::from_min_max(pos2(inicio, r.bottom() - 32.0), pos2(canto.left(), r.bottom() - 3.0));
    componentes::escrever(ui.painter(), texto, Align::Min, &p.nome, if escolhido { tema::forte(12.5) } else { tema::fonte(12.5) }, tema::TEXTO);
    if menu.hovered() {
        ui.painter().rect_filled(canto, CornerRadius::same(5), tema::CONTROLE_ALTO);
    }
    icones::desenhar(ui.painter(), Icone::Opcoes, canto.center(), 16.0, if vivo { tema::TEXTO } else { tema::TEXTO_3 });
    anel_de_foco(ui, &resp, r, tema::RAIO);
    anel_de_foco(ui, &menu, canto, 5);

    let mut acao = None;
    egui::Popup::menu(&menu).width(190.0).gap(4.0).show(|ui| opcoes(ui, do_usuario, &mut acao));
    egui::Popup::context_menu(&resp).id(id.with("contexto")).width(190.0).show(|ui| opcoes(ui, do_usuario, &mut acao));
    menu.on_hover_cursor(CursorIcon::PointingHand);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        acao = Some(Acao::Aplicar);
    }
    acao
}

/// As miniaturas paradas sao guardadas por nome; um preset do usuario pode ter o nome de um de fabrica.
pub fn chave(nome: &str, do_usuario: bool) -> String {
    format!("{}{nome}", if do_usuario { "u:" } else { "f:" })
}

fn opcoes(ui: &mut Ui, do_usuario: bool, acao: &mut Option<Acao>) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for (a, icone, texto, so_meus) in [
        (Acao::Aplicar, Icone::Confere, "Aplicar", false),
        (Acao::Editar, Icone::Estudio, "Editar no Estúdio", false),
        (Acao::Duplicar, Icone::Duplicar, "Duplicar", false),
        (Acao::Compartilhar, Icone::Compartilhar, "Compartilhar", false),
        (Acao::Renomear, Icone::Lapis, "Renomear", true),
        (Acao::Excluir, Icone::Lixeira, "Excluir", true),
    ] {
        if so_meus && !do_usuario {
            continue;
        }
        if componentes::item_com_icone(ui, icone, texto, a == Acao::Excluir).clicked() {
            *acao = Some(a);
        }
    }
}

// ---------------------------------------------------------------- dialogos

pub fn dialogos(ui: &Ui, n: &mut Nucleo) {
    renomear(ui, n);
    importar(ui, n);
}

fn renomear(ui: &Ui, n: &mut Nucleo) {
    let Some((antigo, mut novo)) = n.paginas.presets.renomear.take() else { return };
    let limpo = novo.trim().to_owned();
    let repetido = limpo.to_lowercase() != antigo.to_lowercase() && existe(n, &limpo);
    let pode = !limpo.is_empty() && limpo != antigo && !repetido;
    let r = dialogo_com(ui, Dialogo { titulo: "Renomear preset", confirmar: "Renomear", estilo: Estilo::Principal, outra: None, pode }, |ui| {
        componentes::campo(ui, "novo nome", &mut novo, "Nome do preset", 40).request_focus();
        if repetido {
            componentes::nota(ui, Icone::Alerta, tema::AVISO, "Já existe um preset com esse nome.");
        }
    });
    match r {
        None => n.paginas.presets.renomear = Some((antigo, novo)),
        // Salva com o nome novo e so apaga o antigo depois que o servico confirmar.
        Some(Escolha::Confirmar) => n.renomear_preset(&antigo, &limpo),
        Some(_) => {}
    }
}

fn importar(ui: &Ui, n: &mut Nucleo) {
    let Some(mut im) = n.paginas.presets.importar.take() else { return };
    let usados = nomes(n);
    let limpo = im.nome.trim().to_owned();
    let repetido = existe(n, &limpo);
    let pode = matches!(im.lido, Some(Ok(_))) && !limpo.is_empty() && !repetido;
    let r = dialogo_com(ui, Dialogo { titulo: "Importar preset", confirmar: "Salvar em Meus presets", estilo: Estilo::Principal, outra: None, pode }, |ui| {
        componentes::paragrafo(ui, "Cole aqui o código que você recebeu. Ele contém só cores e ajustes, e nada é enviado pela internet.", 13.0, tema::TEXTO_2);
        let campo = componentes::campo(ui, "codigo", &mut im.texto, "MATIZ1-…", compartilhar::MAX_CODIGO + 1);
        if im.lido.is_none() && !campo.has_focus() && im.texto.is_empty() {
            campo.request_focus();
        }
        if campo.changed() {
            im.ler(usados.iter().map(String::as_str));
        }
        match &im.lido {
            Some(Ok(p)) => {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::POCO);
                n.miniatura(ui, r.shrink(10.0), "importado", &p.iluminacao, true);
                componentes::rotulo(ui, &super::descrever(&p.iluminacao), tema::fonte(12.5), tema::TEXTO_2);
                componentes::rotulo(ui, "Nome", tema::fonte(13.0), tema::TEXTO);
                componentes::campo(ui, "nome importado", &mut im.nome, "Nome do preset", 40);
                if repetido {
                    componentes::nota(ui, Icone::Alerta, tema::AVISO, "Já existe um preset com esse nome. Escolha outro.");
                } else if limpo.to_lowercase() != p.nome.trim().to_lowercase() && existe(n, &p.nome) {
                    componentes::nota(ui, Icone::Info, tema::TEXTO_2, &format!("Já existe “{}”; sugerimos outro nome.", p.nome));
                }
            }
            Some(Err(m)) => componentes::nota(ui, Icone::Alerta, tema::ERRO, m),
            None => {}
        }
    });
    match (r, im.lido.take()) {
        (None, lido) => {
            im.lido = lido;
            n.paginas.presets.importar = Some(im);
        }
        (Some(Escolha::Confirmar), Some(Ok(p))) => {
            n.paginas.presets.categoria = Categoria::Todos;
            n.paginas.presets.busca.clear();
            n.pedir(Pedido::SalvarPreset { nome: limpo, iluminacao: p.iluminacao });
        }
        _ => {}
    }
}

/// Cabe mais um? O servico tambem recusa; aqui a tela avisa antes.
pub fn cabe_mais(n: &Nucleo) -> bool {
    n.estado().is_some_and(|e| e.config.presets.len() < Config::MAX_PRESETS)
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::Cor;

    #[test]
    fn importar_aceita_codigo_bom_e_explica_o_ruim() {
        let p = Preset { nome: "Neon".into(), iluminacao: Iluminacao::fixa(Cor::nova(9, 8, 7)) };
        let mut im = Importacao { texto: compartilhar::codificar(&p), ..Default::default() };
        im.ler(["Neon"].into_iter());
        assert_eq!(im.lido, Some(Ok(p.clone())));
        assert_eq!(im.nome, "Neon 2", "nome repetido ganha outro");
        let bom = im.texto.clone();
        let metade: String = bom.chars().take(bom.len() / 2).collect();
        let trocado = bom.replacen('A', "B", 1);
        for lixo in ["oi", "MATIZ1-", "MATIZ1-@@@@-0000", metade.as_str(), "https://exemplo.com", "\u{0}\u{1F3A8}", &"A".repeat(20_000)] {
            im.texto = lixo.into();
            im.ler(std::iter::empty());
            let Some(Err(m)) = &im.lido else { panic!("aceitou {lixo:.30}") };
            assert!(m.len() > 10 && m.ends_with('.') || m.len() > 10, "mensagem curta demais: {m}");
        }
        if trocado != bom {
            im.texto = trocado;
            im.ler(std::iter::empty());
            assert!(matches!(im.lido, Some(Err(_))), "um caractere errado precisa ser percebido");
        }
        im.texto = "   \n ".into();
        im.ler(std::iter::empty());
        assert!(im.lido.is_none(), "vazio ainda nao e erro");
    }
}
