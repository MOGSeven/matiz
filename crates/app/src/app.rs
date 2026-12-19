//! Janela principal: navegacao, conexao, avisos e ritmo de repintura.
use crate::captura::{Captura, Opcoes};
use crate::componentes::{self, anel_de_foco, Botao, Estilo};
use crate::comunicacao::{Aviso, Canal, Conexao, Ordem};
use crate::estudio::Saida;
use crate::icones::{self, Icone};
use crate::luz::Luz;
use crate::modelo::Modelo;
use crate::paginas::{self, Assistente, Pagina, Teste};
use crate::previa::Previa;
use crate::simulacao::{Cena, Simulacao};
use crate::tema::{self, destaque, Destaque};
use crate::verificacao::{self, Sessao};
use crate::atualizador::Origem;
use crate::telinha::{self, Destino};
use crate::{barra, logo, win};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, ColorImage, CornerRadius, CursorIcon, Id, Layout, Margin, Order, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, WidgetInfo, Role};
use matiz_nucleo::atualizacao::Atualizacao;
use matiz_nucleo::efeitos::{self, Contexto, Ponto};
use matiz_nucleo::relato::Assunto;
use matiz_nucleo::{presets, ConfigDispositivo, Cor, Encontrado, Estado, Iluminacao, Pedido, Preset, Resposta};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Sem foco por este tempo, a previa para: ninguem esta olhando de perto e o hardware segue sozinho.
const SEM_FOCO: Duration = Duration::from_secs(10);

pub fn executar(mut opcoes: Opcoes) -> eframe::Result {
    // Previa e captura podem conviver com a interface de verdade.
    let _instancia = if opcoes.previa || opcoes.captura.is_some() {
        None
    } else {
        let Some(i) = win::InstanciaUnica::obter(r"Local\MatizInterface") else {
            win::mostrar_janela_existente();
            if opcoes.atualizar {
                win::atualizar_pela_janela_existente();
            }
            return Ok(());
        };
        Some(i)
    };
    // Antes de qualquer outra janela. Recem-atualizado nao procura de novo: se a versao nova tiver um defeito, isso nao vira
    // um laco.
    if opcoes.captura.is_none() && !opcoes.atualizado {
        let origem = if opcoes.atualizar { Origem::Clique } else { Origem::AoAbrir };
        match telinha::executar(origem, opcoes.previa.then_some(opcoes.cena)) {
            Destino::Encerrar => return Ok(()),
            Destino::Abrir { atualizado: false } => {}
            Destino::Abrir { atualizado: true } => (opcoes.atualizado, opcoes.cena) = (true, Cena::Normal),
        }
    }
    const LADO: usize = 64;
    let icone = egui::IconData { rgba: logo::rasterizar(LADO, logo::MATIZ_PADRAO), width: LADO as u32, height: LADO as u32 };
    let mut janela = egui::ViewportBuilder::default()
        .with_title(win::TITULO)
        .with_icon(icone)
        .with_inner_size(opcoes.tamanho.unwrap_or([1240.0, 800.0]))
        .with_min_inner_size([880.0, 560.0]);
    if opcoes.captura.is_some() {
        // Fora da area visivel e sem roubar o foco de quem esta usando o PC.
        janela = janela.with_active(false).with_taskbar(false).with_position(pos2(-12000.0, -12000.0)).with_clamp_size_to_monitor_size(false);
    }
    let nativas = eframe::NativeOptions { viewport: janela, centered: opcoes.captura.is_none(), persist_window: false, ..Default::default() };
    eframe::run_native(win::TITULO, nativas, Box::new(move |cc| Ok(Box::new(Matiz::novo(&cc.egui_ctx, opcoes)))))
}

pub struct Flutuante {
    texto: String,
    erro: bool,
    ate: Instant,
}

/// Cores de uma miniatura parada, guardadas para nao recalcular a cada quadro.
#[derive(Default)]
pub struct Miniaturas {
    pontos: Vec<Ponto>,
    paradas: HashMap<String, (Iluminacao, Vec<Cor>)>,
    viva: Vec<Cor>,
}

impl Miniaturas {
    /// Um instante em que o efeito se mostra bem: respiracao acesa, cometa no meio do caminho.
    fn parada(&mut self, nome: &str, i: &Iluminacao) -> &[Cor] {
        if self.paradas.get(nome).is_none_or(|(antes, _)| antes != i) {
            let mut melhor = (f32::MIN, Vec::new());
            let ctx = Contexto { temperatura_c: Some(62.0) };
            for k in 0..24 {
                let mut cores = Vec::new();
                efeitos::calcular(i, 0.4 + k as f64 * 0.37, &self.pontos, &ctx, &mut cores);
                let n = cores.len().max(1) as f32;
                let forca = |c: &Cor| c.r.max(c.g).max(c.b) as f32;
                // A luz no meio da imagem vale mais que a mesma luz cortada na borda.
                let nota = cores.iter().zip(&self.pontos).map(|(c, p)| forca(c) * (2.0 - 2.0 * (p.x - 0.6).abs())).sum::<f32>() / n;
                if nota > melhor.0 {
                    melhor = (nota, cores);
                }
            }
            self.paradas.insert(nome.to_owned(), (i.clone(), melhor.1));
        }
        self.paradas.get(nome).map_or(&[], |(_, c)| c.as_slice())
    }
}

/// Tudo que as paginas leem e mudam.
pub struct Nucleo {
    pub modelo: Modelo,
    pub previa: Previa,
    pub luz: Luz,
    pub fabrica: Vec<Preset>,
    /// Os mesmos de `fabrica`, em grupos com nome.
    pub grupos: std::rc::Rc<Vec<(&'static str, Vec<Preset>)>>,
    pub miniaturas: Miniaturas,
    /// Instante das animacoes neste quadro.
    pub t: f64,
    /// Alguma coisa animada foi desenhada neste quadro.
    pub animou: bool,
    pub ir_para: Option<Pagina>,
    /// Fechar a janela depois de resolver o que estava sem salvar.
    pub fechar: bool,
    /// Presets salvos com nome novo; o antigo so sai quando o servico confirmar (numero do pedido, nome antigo).
    renomeando: Vec<(u64, String)>,
    pub paginas: paginas::Memoria,
    flutuantes: Vec<Flutuante>,
    canal: Canal,
    /// Teste de zona que o servico esta mostrando, e quando foi pedido.
    teste: Option<(String, Teste, Instant)>,
    /// O que a tela deste quadro quer mostrar. Sem ninguem pedir, o teste acaba.
    teste_do_quadro: Option<(String, Teste)>,
    inventario: Option<Vec<Encontrado>>,
    portas: Option<Vec<String>>,
    /// `None` na previa: nada do PC de verdade entra nela, nem e gravado.
    sessao: Sessao,
    dispensados: HashSet<String>,
    previa_apenas: bool,
    /// Comecar a atualizacao assim que nada na tela precisar de uma resposta antes.
    pub atualizar: bool,
    /// Resultado de salvar o relatorio: `Ok(false)` quando a pessoa cancelou.
    salvamento: Option<std::sync::mpsc::Receiver<std::io::Result<bool>>>,
    ctx: egui::Context,
}

/// Bem antes de `VALIDADE_TESTE`, para o teste nao sumir enquanto a pessoa olha as luzes.
const RENOVAR_TESTE: Duration = Duration::from_secs(40);

impl Nucleo {
    pub fn estado(&self) -> Option<&Estado> {
        self.modelo.estado.as_ref()
    }

    pub fn pedir(&mut self, pedido: Pedido) -> u64 {
        let seq = self.modelo.mudar(&pedido);
        self.canal.ordenar(Ordem::Pedir { seq, pedido });
        seq
    }

    pub fn renomear_preset(&mut self, antigo: &str, novo: &str) {
        let achado = self.estado().and_then(|e| e.config.presets.iter().find(|p| p.nome == antigo)).map(|p| p.iluminacao.clone());
        if let Some(iluminacao) = achado {
            let seq = self.pedir(Pedido::SalvarPreset { nome: novo.to_owned(), iluminacao });
            self.renomeando.push((seq, antigo.to_owned()));
        }
    }

    pub fn definir_global(&mut self, i: Iluminacao) {
        self.pedir(Pedido::DefinirGlobal(i));
    }

    pub fn definir_dispositivo(&mut self, id: &str, config: ConfigDispositivo) {
        self.pedir(Pedido::DefinirDispositivo { id: id.to_owned(), config });
    }

    /// Escolher um preset com as luzes apagadas tambem as acende: e o que se espera ver.
    pub fn aplicar_preset(&mut self, i: Iluminacao) {
        self.definir_global(i);
        if self.estado().is_some_and(|e| !e.config.ligado) {
            self.pedir(Pedido::Ligar(true));
        }
    }

    /// Precisa ser chamado em todo quadro enquanto o teste deve aparecer.
    pub fn mostrar_teste(&mut self, id: &str, teste: Teste) {
        self.teste_do_quadro = Some((id.to_owned(), teste));
    }

    /// Envia o teste que mudou, renova o que dura e encerra o que a tela deixou de pedir: sair, cancelar ou trocar de
    /// pagina nao precisam lembrar disso.
    fn conciliar_teste(&mut self) -> Option<Duration> {
        match (self.teste_do_quadro.take(), &self.teste) {
            (Some((id, t)), Some((i, a, quando))) if *i == id && *a == t && quando.elapsed() < RENOVAR_TESTE => {}
            (Some((id, t)), _) => {
                self.pedir(Pedido::TestarZona { id: id.clone(), zona: t.zona.clone(), leds: t.leds, cores: t.cores.clone() });
                self.teste = Some((id, t, Instant::now()));
            }
            (None, Some(_)) => self.encerrar_teste(),
            (None, None) => {}
        }
        self.teste.as_ref().map(|t| RENOVAR_TESTE.saturating_sub(t.2.elapsed()))
    }

    fn encerrar_teste(&mut self) {
        if self.teste.take().is_some() {
            self.pedir(Pedido::EncerrarTeste);
        }
    }

    /// Pede a lista uma vez; ela chega depois.
    pub fn pedir_inventario(&mut self) {
        if self.inventario.is_none() {
            self.inventario = Some(Vec::new());
            self.pedir(Pedido::Inventario);
        }
    }

    pub fn inventario(&self) -> &[Encontrado] {
        self.inventario.as_deref().unwrap_or_default()
    }

    pub fn portas(&mut self) -> &[String] {
        if self.portas.is_none() {
            self.reler_portas();
        }
        self.portas.as_deref().unwrap_or_default()
    }

    pub fn reler_portas(&mut self) {
        self.portas.get_or_insert_default();
        self.pedir(Pedido::PortasSeriais);
    }

    /// O que vale conferir neste PC, sem o que o usuario dispensou.
    pub fn itens_da_verificacao(&self) -> Vec<verificacao::Item> {
        self.todos_os_itens().filter(|i| !self.dispensados.contains(&i.chave)).collect()
    }

    fn todos_os_itens(&self) -> impl Iterator<Item = verificacao::Item> {
        self.estado().map(|e| verificacao::itens(e, self.sessao)).unwrap_or_default().into_iter()
    }

    pub fn dispensados(&self) -> usize {
        self.todos_os_itens().filter(|i| self.dispensados.contains(&i.chave)).count()
    }

    pub fn dispensar(&mut self, chave: &str) {
        self.dispensados.insert(chave.to_owned());
        if !self.previa_apenas {
            win::dispensar(chave, true);
        }
    }

    pub fn mostrar_dispensados(&mut self) {
        let chaves: Vec<String> = self.todos_os_itens().map(|i| i.chave).filter(|c| self.dispensados.contains(c)).collect();
        for c in chaves {
            self.dispensados.remove(&c);
            if !self.previa_apenas {
                win::dispensar(&c, false);
            }
        }
    }

    fn ler_sessao(&mut self) {
        if self.previa_apenas {
            return;
        }
        self.sessao = Sessao { iluminacao_dinamica: win::iluminacao_dinamica() };
        let novos: Vec<String> = self.todos_os_itens().map(|i| i.chave).filter(|c| !self.dispensados.contains(c) && win::dispensado(c)).collect();
        self.dispensados.extend(novos);
    }

    pub fn resolver(&mut self, acao: verificacao::Acao) {
        use verificacao::Acao;
        match acao {
            Acao::Instrucao => {}
            Acao::Descobrir { id } => self.descobrir(&id, None),
            Acao::Dispositivo { id } => {
                self.paginas.manual = None;
                self.paginas.dispositivo = Some(id);
                self.ir_para = Some(Pagina::Dispositivos);
            }
            Acao::AbrirNoWindows => {
                if self.previa_apenas || !win::abrir_iluminacao_dinamica() {
                    self.avisar("No Windows, abra Configurações, Personalização, Iluminação Dinâmica.");
                }
            }
            Acao::PausarEmConflito => {
                if let Some(mut p) = self.estado().map(|e| e.config.preferencias.clone()) {
                    p.pausar_em_conflito = true;
                    self.pedir(Pedido::DefinirPreferencias(p));
                }
            }
        }
    }

    pub fn endereco_do_relato(&self, assunto: Assunto, titulo: &str) -> Option<String> {
        matiz_nucleo::relato::endereco(assunto, titulo, &win::versao_do_windows())
    }

    pub fn abrir_pagina(&self, endereco: &str) -> bool {
        self.previa_apenas || win::abrir_github(endereco)
    }

    pub fn salvando(&self) -> bool {
        self.salvamento.is_some()
    }

    /// A pergunta do Windows roda em outra thread, para a janela continuar viva.
    pub fn salvar_relatorio(&mut self, texto: String) {
        let (enviar, receber) = std::sync::mpsc::channel();
        let (dona, ctx) = (win::janela_principal() as usize, self.ctx.clone());
        let t = std::thread::Builder::new().name("salvar".into()).spawn(move || {
            let r = match win::escolher_onde_salvar(dona, "relatorio-matiz.txt") {
                // O Bloco de Notas antigo precisa do CR; o BOM garante os acentos em qualquer leitor.
                Some(arquivo) => std::fs::write(arquivo, format!("\u{feff}{}", texto.replace("\r\n", "\n").replace('\n', "\r\n"))).map(|_| true),
                None => Ok(false),
            };
            let _ = enviar.send(r);
            ctx.request_repaint();
        });
        self.salvamento = t.ok().map(|_| receber);
    }

    fn conferir_salvamento(&mut self) {
        let Some(r) = &self.salvamento else { return };
        match r.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Ok(Ok(true)) => self.avisar("Relatório salvo. Anexe o arquivo na mensagem e conte o que aconteceu."),
            Ok(Err(e)) => self.flutuar(format!("Não foi possível salvar o arquivo: {e}"), true),
            Ok(Ok(false)) | Err(_) => {}
        }
        self.salvamento = None;
    }

    pub fn descobrir(&mut self, id: &str, zona: Option<&str>) {
        self.paginas.assistente = self.estado().and_then(|e| Assistente::so_descobrir(e, id, zona));
    }

    pub fn abrir_assistente(&mut self) {
        self.paginas.assistente = self.estado().map(Assistente::novo);
    }

    pub fn avisar(&mut self, texto: impl Into<String>) {
        self.flutuar(texto.into(), false);
    }

    fn flutuar(&mut self, texto: String, erro: bool) {
        self.flutuantes.retain(|f| f.texto != texto);
        self.flutuantes.push(Flutuante { texto, erro, ate: Instant::now() + Duration::from_secs(if erro { 8 } else { 4 }) });
        if self.flutuantes.len() > 3 {
            self.flutuantes.remove(0);
        }
    }

    fn atualizar_previa(&mut self) {
        if let Some(e) = &self.modelo.estado {
            self.previa.atualizar(e, self.modelo.revisao);
            self.previa.calcular(self.t);
        }
    }

    /// Miniatura de um efeito; so se mexe quando `viva`.
    pub fn miniatura(&mut self, ui: &Ui, r: Rect, nome: &str, i: &Iluminacao, viva: bool) {
        if !ui.is_rect_visible(r) {
            return;
        }
        let m = &mut self.miniaturas;
        if m.pontos.is_empty() {
            m.pontos = crate::arte::pontos_da_matriz();
        }
        if viva && efeitos::animado(i) {
            self.animou = true;
            let ctx = self.modelo.estado.as_ref().map(crate::previa::contexto).unwrap_or_default();
            efeitos::calcular(i, self.t, &m.pontos, &ctx, &mut m.viva);
            crate::arte::matriz(ui.painter(), &self.luz, r, &m.viva);
        } else {
            crate::arte::matriz(ui.painter(), &self.luz, r, m.parada(nome, i));
        }
    }
}

pub struct Matiz {
    nucleo: Nucleo,
    conexao: Conexao,
    pagina: Pagina,
    trocou_em: f64,
    destaque: Destaque,
    logo: (u32, f32, TextureHandle),
    ultimo_uso: Instant,
    captura: Option<Captura>,
    pintou_barra: bool,
    /// O assistente ja abriu sozinho nesta janela.
    ofereceu: bool,
    /// Ainda falta contar que a versao mudou.
    atualizado: bool,
    cena: Cena,
}

impl Matiz {
    pub fn novo(ctx: &egui::Context, opcoes: Opcoes) -> Self {
        tema::instalar(ctx, opcoes.captura.is_some() || win::animacoes_desligadas());
        if let Some(e) = opcoes.escala {
            ctx.set_pixels_per_point(e);
        }
        let c = ctx.clone();
        let repintar = move || c.request_repaint();
        let canal = match (opcoes.previa, opcoes.cena) {
            (true, Cena::SemServico) => Canal::abrir(
                Box::new(|_| Err(std::io::ErrorKind::NotFound.into())),
                || Err("O serviço do Matiz não está instalado neste PC. Rode o instalador de novo.".into()),
                repintar,
            ),
            (true, cena) => Canal::abrir(Box::new(move |_| Ok(Box::new(Simulacao::nova(cena)))), || Ok(()), repintar),
            (false, _) => Canal::real(repintar),
        };
        Self {
            nucleo: Nucleo {
                modelo: Modelo::default(),
                previa: Previa::default(),
                luz: Luz::nova(ctx),
                fabrica: presets::de_fabrica(),
                grupos: std::rc::Rc::new(presets::categorias()),
                miniaturas: Miniaturas::default(),
                t: 0.0,
                animou: false,
                ir_para: None,
                fechar: false,
                renomeando: Vec::new(),
                paginas: paginas::Memoria::default(),
                flutuantes: Vec::new(),
                canal,
                teste: None,
                teste_do_quadro: None,
                inventario: None,
                portas: None,
                sessao: Sessao { iluminacao_dinamica: matches!(opcoes.cena, Cena::Verificar) },
                dispensados: HashSet::new(),
                previa_apenas: opcoes.previa,
                atualizar: false,
                salvamento: None,
                ctx: ctx.clone(),
            },
            ofereceu: false,
            atualizado: opcoes.atualizado,
            cena: opcoes.cena,
            conexao: Conexao::Conectando,
            pagina: opcoes.pagina.unwrap_or(Pagina::Inicio),
            trocou_em: f64::NEG_INFINITY,
            destaque: Destaque::de(None),
            logo: (0, f32::NAN, textura_do_logo(ctx, 36, logo::MATIZ_PADRAO)),
            ultimo_uso: Instant::now(),
            captura: opcoes.captura.map(|a| Captura::nova(a, opcoes.roteiro)),
            pintou_barra: false,
        }
    }

    fn receber(&mut self) {
        while let Ok(aviso) = self.nucleo.canal.avisos.try_recv() {
            match aviso {
                Aviso::Estado { estado, ate } => {
                    self.nucleo.modelo.receber(*estado, ate);
                    self.nucleo.ler_sessao();
                    if self.cena == Cena::Relato && !self.ofereceu {
                        self.nucleo.paginas.relato = Some(paginas::Relato::problema());
                    }
                    if std::mem::take(&mut self.atualizado) {
                        self.nucleo.avisar(format!("Matiz atualizado para {}.", matiz_nucleo::VERSAO));
                    }
                    if !std::mem::replace(&mut self.ofereceu, true) && self.nucleo.estado().is_some_and(|e| !e.config.assistente_visto) {
                        self.nucleo.abrir_assistente();
                    }
                }
                Aviso::Respondido { seq, pedido, erro: Some(mensagem), .. } => {
                    if let (Pedido::SalvarManual(_), Some(f)) = (&pedido, &mut self.nucleo.paginas.manual) {
                        f.enviado = false;
                    }
                    self.nucleo.renomeando.retain(|r| r.0 != seq);
                    self.nucleo.modelo.recusado(seq);
                    self.nucleo.flutuar(mensagem, true);
                }
                Aviso::Respondido { seq, .. } if self.nucleo.renomeando.iter().any(|r| r.0 == seq) => {
                    let antigos: Vec<_> = self.nucleo.renomeando.extract_if(.., |r| r.0 == seq).collect();
                    for (_, nome) in antigos {
                        self.nucleo.pedir(Pedido::ExcluirPreset { nome });
                    }
                }
                Aviso::Respondido { pedido: Pedido::Inventario | Pedido::PortasSeriais, dados, .. } => match dados.map(|d| *d) {
                    Some(Resposta::Inventario(lista)) => self.nucleo.inventario = Some(lista),
                    Some(Resposta::PortasSeriais(lista)) => self.nucleo.portas = Some(lista),
                    _ => {}
                },
                Aviso::Respondido { pedido, .. } => match pedido {
                    Pedido::SalvarManual(m) => {
                        self.nucleo.paginas.manual = None;
                        self.nucleo.avisar(format!("“{}” salvo.", m.nome));
                    }
                    Pedido::GravarInicializacao { .. } => self.nucleo.avisar("Cor gravada no chip. Ela aparece na próxima vez que o PC ligar."),
                    Pedido::Redetectar => {
                        self.nucleo.inventario = None;
                        self.nucleo.avisar("Busca por dispositivos concluída.");
                    }
                    Pedido::SalvarPreset { nome, .. } => self.nucleo.avisar(format!("Preset “{}” salvo.", nome.trim())),
                    Pedido::SincronizarTudo => self.nucleo.avisar("Todos os dispositivos seguem o efeito geral."),
                    _ => {}
                },
                Aviso::Conexao(c) => self.conexao = c,
            }
        }
    }

    fn acompanhar_luzes(&mut self, ctx: &egui::Context) {
        let cor = self.nucleo.estado().and_then(|e| tema::cor_das_luzes(e.config.ligado, &e.config.global, self.nucleo.t));
        let novo = Destaque::de(cor);
        if novo != self.destaque {
            self.destaque = novo;
            tema::definir_destaque(ctx, novo);
        }
        let matiz = cor.map(Cor::para_hsv).filter(|(_, s, v)| *s > 0.1 && *v > 0.04).map_or(logo::MATIZ_PADRAO, |c| c.0);
        let lado = (36.0 * ctx.pixels_per_point()).round() as u32;
        if (self.logo.0, self.logo.1) != (lado, matiz) {
            self.logo.2.set(imagem_do_logo(lado as usize, matiz), TextureOptions::LINEAR);
            (self.logo.0, self.logo.1) = (lado, matiz);
        }
    }

    fn trilho(&mut self, ui: &mut Ui) {
        let p = ui.painter().clone();
        let r = ui.max_rect();
        p.rect_filled(r, CornerRadius::ZERO, tema::TRILHO);
        p.vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, tema::LINHA));
        let onde = Rect::from_center_size(pos2(r.center().x, r.top() + 40.0), vec2(36.0, 36.0));
        p.image(self.logo.2.id(), onde, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let pronto = self.nucleo.estado().is_some() && !matches!(self.conexao, Conexao::Indisponivel(_));
        let d = destaque(ui);
        ui.add_enabled_ui(pronto, |ui| {
            for (i, pagina) in Pagina::TODAS.iter().enumerate() {
                let item = Rect::from_min_size(pos2(r.left() + 8.0, r.top() + 80.0 + i as f32 * 60.0), vec2(r.width() - 16.0, 56.0));
                let resp = ui.interact(item, Id::unique(("nav", i)), Sense::click());
                let sel = *pagina == self.pagina;
                resp.widget_info(|| WidgetInfo::selected(Role::Button, pronto, sel, pagina.nome()));
                let h = ui.ctx().animate_bool_with_time(resp.id, sel || resp.hovered(), ui.style().animation_time);
                let p = ui.painter();
                p.rect_filled(item, CornerRadius::same(tema::RAIO), if sel { tema::CONTROLE } else { tema::SUPERFICIE.gamma_multiply(h) });
                let cor = if sel { tema::TEXTO } else { tema::tingir(tema::TEXTO_3, tema::TEXTO, h * 0.7) };
                icones::desenhar(p, pagina.icone(), pos2(item.center().x, item.top() + 21.0), 21.0, if sel { d.cor } else { cor });
                componentes::texto_central(p, Rect::from_min_max(pos2(item.left(), item.top() + 34.0), item.max - vec2(0.0, 5.0)), pagina.nome(), tema::fonte(11.0), cor);
                anel_de_foco(ui, &resp, item.shrink(1.0), tema::RAIO);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.nucleo.ir_para = Some(*pagina);
                }
            }
            let ligado = self.nucleo.estado().is_some_and(|e| e.config.ligado);
            let botao = Rect::from_center_size(pos2(r.center().x, r.bottom() - 40.0), vec2(44.0, 44.0));
            let resp = ui.interact(botao, Id::unique("energia"), Sense::click());
            resp.widget_info(|| WidgetInfo::selected(Role::Switch, pronto, ligado, "Luzes"));
            let t = ui.ctx().animate_bool_with_time(resp.id.with("ligado"), ligado, ui.style().animation_time);
            let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), ui.style().animation_time);
            let fundo = tema::tingir(tema::CONTROLE, d.cor, t);
            ui.painter().circle_filled(botao.center(), 21.0, tema::tingir(fundo, Color32::WHITE, 0.12 * h));
            icones::desenhar(ui.painter(), Icone::Energia, botao.center(), 20.0, tema::tingir(tema::TEXTO_2, d.sobre, t));
            anel_de_foco(ui, &resp, botao, 22);
            if resp.on_hover_text(if ligado { "Apagar as luzes" } else { "Acender as luzes" }).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.nucleo.pedir(Pedido::Ligar(!ligado));
            }
        });
    }

    fn sem_conexao(&mut self, ui: &mut Ui) {
        let r = ui.max_rect();
        let caixa = Rect::from_center_size(r.center(), vec2(440.0_f32.min(r.width() - 48.0), 320.0));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(caixa).layout(Layout::top_down(Align::Center)));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.y = 12.0;
        let (marca, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
        let falhou = if let Conexao::Indisponivel(m) = &self.conexao { Some(m.clone()) } else { None };
        roda(ui, &self.nucleo.luz, marca.center(), 30.0, falhou.is_none());
        ui.add_space(8.0);
        if let Some(motivo) = falhou {
            ui.label(egui::RichText::new("O serviço do Matiz não responde").font(tema::titulo(22.0)));
            componentes::paragrafo(ui, &motivo, 13.5, tema::TEXTO_2);
            componentes::paragrafo(ui, "É ele que controla as luzes. Sem o serviço, as cores ficam como estão.", 12.5, tema::TEXTO_3);
            ui.add_space(8.0);
            if Botao::novo("Iniciar o serviço").icone(Icone::Energia).estilo(Estilo::Principal).mostrar(ui).clicked() {
                self.conexao = Conexao::IniciandoServico;
                self.nucleo.canal.ordenar(Ordem::Iniciar);
            }
        } else {
            let texto = if self.conexao == Conexao::IniciandoServico { "Iniciando o serviço" } else { "Conectando" };
            ui.label(egui::RichText::new(texto).font(tema::titulo(22.0)));
            componentes::paragrafo(ui, "Isso leva poucos segundos.", 13.5, tema::TEXTO_2);
            self.nucleo.animou = true;
        }
    }

    fn faixas(&mut self, ui: &mut Ui) {
        let Some(e) = self.nucleo.estado() else { return };
        if matches!(self.conexao, Conexao::Conectando | Conexao::IniciandoServico) {
            faixa(ui, Icone::Atualizar, "Reconectando ao serviço. As mudanças voltam a valer em instantes.");
        }
        if let Atualizacao::Baixando { versao, .. } | Atualizacao::Instalando { versao } = &e.atualizacao {
            faixa(ui, Icone::Importar, &format!("Atualizando o Matiz para {versao}. Ele fecha e volta sozinho."));
        }
        if !e.conflitos.is_empty() {
            faixa(ui, Icone::Alerta, &texto_do_conflito(&e.conflitos, e.config.preferencias.pausar_em_conflito));
        }
    }

    fn flutuantes(&mut self, ctx: &egui::Context) {
        let agora = Instant::now();
        self.nucleo.flutuantes.retain(|f| f.ate > agora);
        let Some(proximo) = self.nucleo.flutuantes.iter().map(|f| f.ate).min() else { return };
        ctx.request_repaint_after(proximo - agora);
        let mut fechar = None;
        egui::Area::new(Id::unique("flutuantes")).order(Order::Foreground).anchor(Align2::CENTER_BOTTOM, vec2(38.0, -22.0)).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for (i, f) in self.nucleo.flutuantes.iter().enumerate() {
                let cor = if f.erro { tema::ERRO } else { destaque(ui).cor };
                egui::Frame::new().fill(tema::CONTROLE).stroke(Stroke::new(1.0, tema::LINHA_FORTE)).corner_radius(tema::RAIO).inner_margin(Margin::symmetric(14, 10)).shadow(ui.visuals().popup_shadow).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        icones::desenhar(ui.painter(), if f.erro { Icone::Alerta } else { Icone::Confere }, r.center(), 17.0, cor);
                        ui.scope(|ui| {
                            ui.set_max_width(460.0);
                            ui.add(egui::Label::new(egui::RichText::new(&f.texto).size(13.0)).wrap());
                        });
                        if f.erro && componentes::botao_icone(ui, Icone::Fechar, "Fechar o aviso").clicked() {
                            fechar = Some(i);
                        }
                    });
                });
            }
        });
        if let Some(i) = fechar {
            self.nucleo.flutuantes.remove(i);
        }
    }
}

fn imagem_do_logo(lado: usize, matiz: f32) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([lado, lado], &logo::rasterizar(lado, matiz))
}

fn textura_do_logo(ctx: &egui::Context, lado: usize, matiz: f32) -> TextureHandle {
    ctx.load_texture("logo", imagem_do_logo(lado, matiz), TextureOptions::LINEAR)
}

pub fn nome_do_programa(processo: &str) -> String {
    let base = match processo.len().checked_sub(4).and_then(|n| processo.split_at_checked(n)) {
        Some((nome, fim)) if fim.eq_ignore_ascii_case(".exe") => nome,
        _ => processo,
    };
    match base.to_ascii_lowercase().as_str() {
        "signalrgb" => "SignalRGB".into(),
        "openrgb" => "OpenRGB".into(),
        _ => base.to_owned(),
    }
}

fn texto_do_conflito(processos: &[String], pausado: bool) -> String {
    let nomes: Vec<String> = processos.iter().map(|p| nome_do_programa(p)).collect();
    let (varios, lista) = (nomes.len() > 1, nomes.join(", "));
    let abertos = if varios { "estão abertos" } else { "está aberto" };
    if pausado {
        let outros = if varios { "os outros programas" } else { "o outro programa" };
        format!("{lista} {abertos}; o Matiz está pausado para não brigar pelo hardware. Feche {outros} para voltar.")
    } else {
        let podem = if varios { "podem" } else { "pode" };
        format!("{lista} {abertos} e {podem} disputar as luzes com o Matiz. Se as cores piscarem, deixe só um deles aberto.")
    }
}

/// O anel do logotipo em pontos de luz; gira enquanto espera e fica apagado quando falhou.
fn roda(ui: &Ui, luz: &Luz, centro: egui::Pos2, raio: f32, girando: bool) {
    const N: usize = 18;
    let (mut corpos, mut halos) = (luz.pincel(), luz.pincel());
    let frente = (ui.input(|i| i.time) / 1.6).rem_euclid(1.0) as f32;
    for i in 0..N {
        let v = i as f32 / N as f32;
        let a = v * std::f32::consts::TAU;
        let q = centro + vec2(a.sin(), -a.cos()) * raio;
        let forca = if girando { (1.0 - (frente - v).rem_euclid(1.0) * 1.15).max(0.0) } else { 0.0 };
        let cor = Cor::de_hsv(v, 0.8, 1.0).escalar(forca);
        corpos.disco(q, 3.4, cor);
        halos.halo(q, 13.0, cor, 0.5);
    }
    halos.pintar(ui.painter());
    corpos.pintar(ui.painter());
}

fn faixa(ui: &mut Ui, icone: Icone, texto: &str) {
    egui::Frame::new().fill(tema::tingir(tema::FUNDO, tema::AVISO, 0.13)).inner_margin(Margin::symmetric(28, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icones::desenhar(ui.painter(), icone, r.center(), 18.0, tema::AVISO);
            ui.add(egui::Label::new(egui::RichText::new(texto).size(13.0).color(tema::TEXTO)).wrap());
        });
    });
}

impl eframe::App for Matiz {
    fn logic(&mut self, ctx: &egui::Context, _quadro: &mut eframe::Frame) {
        self.receber();
        let minimizada = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        if !minimizada && ctx.input(|i| i.focused || !i.events.is_empty()) {
            self.ultimo_uso = Instant::now();
        }
        // Durante um teste a pessoa olha as luzes, nao a janela; e o servico encerra o teste de quem para de perguntar.
        let testando = self.nucleo.teste.is_some() && !minimizada;
        let visivel = self.captura.is_some() || testando || (!minimizada && self.ultimo_uso.elapsed() < SEM_FOCO);
        if self.nucleo.canal.visivel.swap(visivel, Ordering::Relaxed) != visivel && visivel {
            self.nucleo.canal.ordenar(Ordem::Atualizar);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _quadro: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.pintou_barra {
            self.pintou_barra = true;
            let c = |c: Color32| [c.r(), c.g(), c.b()];
            win::pintar_barra_de_titulo(c(tema::TRILHO), c(tema::TEXTO_2));
            if self.captura.is_none() {
                let ctx = ctx.clone();
                barra::instalar(win::janela_principal(), move || ctx.request_repaint());
            }
        }
        let tempo = ctx.input(|i| i.time);
        self.nucleo.t = self.nucleo.modelo.relogio();
        self.nucleo.animou = false;
        self.acompanhar_luzes(&ctx);

        let tela = ui.max_rect();
        ui.painter().rect_filled(tela, CornerRadius::ZERO, tema::FUNDO);
        const TRILHO: f32 = 84.0;
        let conectado = self.nucleo.modelo.estado.is_some() && !matches!(self.conexao, Conexao::Indisponivel(_));
        if conectado && self.nucleo.paginas.assistente.is_some() {
            paginas::assistente(&mut ui.new_child(UiBuilder::new().id_salt("assistente").max_rect(tela)), &mut self.nucleo);
            return self.terminar_quadro(ui);
        }
        self.trilho(&mut ui.new_child(UiBuilder::new().id_salt("trilho").max_rect(tela.with_max_x(tela.left() + TRILHO))));
        let mut area = ui.new_child(UiBuilder::new().id_salt("area").max_rect(tela.with_min_x(tela.left() + TRILHO)).layout(Layout::top_down(Align::Min)));
        area.spacing_mut().item_spacing.y = 0.0;

        if let Some(nova) = self.nucleo.ir_para.take() {
            if nova != self.pagina && (self.pagina != Pagina::Estudio || paginas::pedir_saida(&mut self.nucleo, Saida::Pagina(nova))) {
                self.pagina = nova;
                self.trocou_em = tempo;
            }
        }
        let trocando = matches!(self.nucleo.estado().map(|e| &e.atualizacao), Some(Atualizacao::Instalando { .. }));
        if self.pagina == Pagina::Estudio && !trocando && !self.nucleo.fechar && self.captura.is_none() && ctx.input(|i| i.viewport().close_requested()) && !paginas::pedir_saida(&mut self.nucleo, Saida::Fechar) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.nucleo.modelo.estado.is_none() || matches!(self.conexao, Conexao::Indisponivel(_)) {
            self.sem_conexao(&mut area);
        } else {
            self.faixas(&mut area);
            let duracao = ctx.global_style().animation_time.max(0.001) as f64;
            let entrada = egui::emath::easing::cubic_out((((tempo - self.trocou_em) / duracao) as f32).clamp(0.0, 1.0));
            if entrada < 1.0 {
                area.set_opacity(entrada);
                ctx.request_repaint();
            }
            let resto = area.available_rect_before_wrap().translate(vec2(0.0, 6.0 * (1.0 - entrada)));
            let mut dentro = area.new_child(UiBuilder::new().id_salt(self.pagina.nome()).max_rect(resto).layout(Layout::top_down(Align::Min)));
            self.nucleo.atualizar_previa();
            dentro.spacing_mut().item_spacing = vec2(8.0, 8.0);
            paginas::mostrar(self.pagina, &mut dentro, &mut self.nucleo);
        }
        self.terminar_quadro(ui);
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, entrada: &mut egui::RawInput) {
        if let Some(c) = &mut self.captura {
            c.entrada(entrada);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        tema::FUNDO.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.nucleo.encerrar_teste();
        self.nucleo.canal.encerrar();
    }
}

impl Matiz {
    /// Abre a telinha por cima desta janela. Daqui em diante o instalador pode encerrar tudo: nada fica pela metade.
    fn comecar_atualizacao(&mut self) {
        self.nucleo.encerrar_teste();
        self.nucleo.paginas.assistente = None;
        let cena = match self.cena {
            Cena::AtualizacaoFalhou | Cena::AtualizacaoRecusada | Cena::Baixando | Cena::Instalando => self.cena,
            _ => Cena::Atualizar,
        };
        telinha::por_clique(win::janela_principal(), self.nucleo.previa_apenas.then_some(cena));
    }

    /// Avisos, teste de zona, captura e ritmo: vale para qualquer tela.
    fn terminar_quadro(&mut self, ui: &Ui) {
        let ctx = &ui.ctx().clone();
        match barra::clicado() {
            Some(barra::Botao::Relatar) if self.nucleo.paginas.relato.is_none() => self.nucleo.paginas.relato = Some(paginas::Relato::problema()),
            Some(barra::Botao::Atualizar) => self.nucleo.atualizar = true,
            _ => {}
        }
        // Um rascunho sem salvar no Estudio pergunta antes; a resposta volta a ligar `atualizar`.
        if std::mem::take(&mut self.nucleo.atualizar) && (self.pagina != Pagina::Estudio || paginas::pedir_saida(&mut self.nucleo, Saida::Atualizar)) {
            self.comecar_atualizacao();
        }
        let pronta = self.nucleo.estado().and_then(|e| e.atualizacao.disponivel()).filter(|_| !telinha::aberta()).map(str::to_owned);
        barra::definir_atualizacao(pronta.as_deref());
        paginas::relato(ui, &mut self.nucleo);
        self.nucleo.conferir_salvamento();
        match (barra::sob_o_mouse(), pronta) {
            (Some(barra::Botao::Relatar), _) => dica_da_barra(ctx, -96.0, barra::DICA),
            (Some(barra::Botao::Atualizar), Some(v)) => dica_da_barra(ctx, -138.0, &format!("Atualização {v} pronta. Clique para atualizar")),
            _ => {}
        }
        if let Some(falta) = self.nucleo.conciliar_teste() {
            ctx.request_repaint_after(falta);
        }
        self.flutuantes(ctx);
        if self.nucleo.fechar {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        let dormindo = self.ultimo_uso.elapsed() >= SEM_FOCO;
        if let Some(c) = &mut self.captura {
            let pronto = self.nucleo.modelo.estado.is_some() || matches!(self.conexao, Conexao::Indisponivel(_));
            c.quadro(ctx, pronto);
        } else if self.nucleo.animou && !dormindo && self.nucleo.paginas.relato.is_none() {
            // Atras da janela de relato, a previa escurecida nao precisa se mexer.
            ctx.request_repaint_after(Duration::from_secs_f64(self.nucleo.previa.quadro()));
        } else if !dormindo && !ctx.input(|i| i.focused) {
            // Acorda uma vez para perceber que o prazo sem foco acabou.
            ctx.request_repaint_after(SEM_FOCO);
        }
    }
}

/// A dica do botao da barra de titulo aparece logo abaixo dele, ja dentro da janela.
fn dica_da_barra(ctx: &egui::Context, x: f32, texto: &str) {
    egui::Area::new(Id::unique("dica da barra")).order(Order::Tooltip).anchor(Align2::RIGHT_TOP, vec2(x, 6.0)).interactable(false).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| ui.add(egui::Label::new(texto).extend()));
    });
}

/// Contorno do item escolhido em grades e cartoes.
pub fn contorno_de_escolha(ui: &Ui, r: Rect, escolhido: bool, realce: f32) {
    let s = if escolhido { Stroke::new(1.5, destaque(ui).cor) } else { Stroke::new(1.0, tema::tingir(tema::LINHA, tema::LINHA_FORTE, realce)) };
    ui.painter().rect_stroke(r, CornerRadius::same(tema::RAIO), s, StrokeKind::Inside);
}

#[cfg(test)]
mod testes {
    use super::*;

    /// A janela inteira com o servico simulado, sem tela.
    fn janela(cena: Cena) -> (egui::Context, Matiz) {
        let ctx = egui::Context::default();
        let mut m = Matiz::novo(&ctx, Opcoes { previa: true, cena, ..Default::default() });
        let limite = Instant::now() + Duration::from_secs(5);
        while m.nucleo.estado().is_none() && Instant::now() < limite {
            m.receber();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(m.nucleo.estado().is_some());
        (ctx, m)
    }

    fn quadro(ctx: &egui::Context, m: &mut Matiz, pagina: Pagina, eventos: Vec<egui::Event>) {
        let entrada = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1156.0, 800.0))), events: eventos, focused: true, ..Default::default() };
        let mut saida = ctx.run_ui(entrada, |ui| {
            m.receber();
            m.nucleo.atualizar_previa();
            if m.nucleo.paginas.assistente.is_some() {
                paginas::assistente(ui, &mut m.nucleo);
            } else {
                paginas::mostrar(pagina, ui, &mut m.nucleo);
            }
            m.terminar_quadro(ui);
        });
        // Sem placa de video no teste: as texturas sao descartadas de proposito, e o epaint exige dizer isso.
        saida.textures_delta.clear();
    }

    fn clique(p: egui::Pos2) -> [Vec<egui::Event>; 2] {
        let botao = |pressed| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        [vec![egui::Event::PointerMoved(p), botao(true)], vec![botao(false)]]
    }

    #[test]
    fn toda_pagina_desenha_em_toda_cena() {
        for cena in [Cena::Normal, Cena::Vazio, Cena::PrimeiroUso, Cena::Verificar, Cena::NaoTestado, Cena::Wled, Cena::Relato, Cena::Seta, Cena::Baixando, Cena::AtualizacaoFalhou] {
            let (ctx, mut m) = janela(cena);
            assert_eq!(m.nucleo.paginas.assistente.is_some(), cena == Cena::PrimeiroUso, "so abre sozinho no primeiro uso");
            for pagina in Pagina::TODAS {
                for _ in 0..2 {
                    quadro(&ctx, &mut m, pagina, Vec::new());
                }
            }
            m.nucleo.paginas.assistente = None;
            quadro(&ctx, &mut m, Pagina::Dispositivos, Vec::new());
        }
    }

    #[test]
    fn linha_da_tabela_abre_o_painel_mesmo_com_um_cadastro_aberto() {
        let (ctx, mut m) = janela(Cena::NaoTestado);
        m.nucleo.paginas.manual = Some(Default::default());
        quadro(&ctx, &mut m, Pagina::Dispositivos, Vec::new());
        for e in clique(pos2(250.0, 226.0)) {
            quadro(&ctx, &mut m, Pagina::Dispositivos, e);
        }
        quadro(&ctx, &mut m, Pagina::Dispositivos, Vec::new());
        assert_eq!(m.nucleo.paginas.dispositivo.as_deref(), Some("simulado:gpu"));
        assert!(m.nucleo.paginas.manual.is_none());
    }

    #[test]
    fn teste_de_cores_sempre_termina() {
        use crate::comunicacao::Servico;
        use std::sync::{Arc, Mutex};
        struct Gravador(Simulacao, Arc<Mutex<Vec<Pedido>>>);
        impl Servico for Gravador {
            fn pedir(&mut self, p: &Pedido) -> std::io::Result<Resposta> {
                if matches!(p, Pedido::TestarZona { .. } | Pedido::EncerrarTeste) {
                    self.1.lock().unwrap().push(p.clone());
                }
                self.0.pedir(p)
            }
        }
        let (_ctx, mut m) = janela(Cena::PrimeiroUso);
        let vistos = Arc::new(Mutex::new(Vec::new()));
        let v = vistos.clone();
        m.nucleo.canal = Canal::abrir(Box::new(move |_| Ok(Box::new(Gravador(Simulacao::nova(Cena::PrimeiroUso), v.clone())))), || Ok(()), || {});
        let teste = |n: u16| Teste { zona: "jrainbow1".into(), leds: n, cores: vec![Cor::BRANCO; n.into()] };
        let espera = || std::thread::sleep(Duration::from_millis(90));
        for n in [4, 4, 4, 9] {
            m.nucleo.mostrar_teste("simulado:placa", teste(n));
            assert!(m.nucleo.conciliar_teste().is_some());
            espera();
        }
        // A tela deixou de pedir: cancelar, sair ou trocar de pagina.
        assert!(m.nucleo.conciliar_teste().is_none());
        m.nucleo.conciliar_teste();
        espera();
        // Fechar a janela no meio de outro teste.
        m.nucleo.mostrar_teste("simulado:placa", teste(2));
        m.nucleo.conciliar_teste();
        espera();
        m.nucleo.encerrar_teste();
        m.nucleo.canal.encerrar();
        let tipos: Vec<u16> = vistos.lock().unwrap().iter().map(|p| if let Pedido::TestarZona { leds, .. } = p { *leds } else { 0 }).collect();
        assert_eq!(tipos, [4, 9, 0, 2, 0], "sem repetir e sem deixar aceso");
    }

    #[test]
    fn conflito_fala_o_nome_do_programa() {
        let t = texto_do_conflito(&["SignalRgb.exe".into()], true);
        assert!(t.starts_with("SignalRGB está aberto; o Matiz está pausado"), "{t}");
        assert!(texto_do_conflito(&["A.exe".into(), "é".into()], false).starts_with("A, é estão abertos e podem"));
    }

    #[test]
    fn miniatura_parada_mostra_luz_em_todos_os_presets() {
        let mut m = Miniaturas { pontos: crate::arte::pontos_da_matriz(), ..Default::default() };
        for p in presets::de_fabrica() {
            let acesos = m.parada(&p.nome, &p.iluminacao).iter().filter(|c| c.r.max(c.g).max(c.b) > 60).count();
            assert!(acesos >= 8, "{} quase apagado na miniatura: {acesos}", p.nome);
        }
    }
}
