//! A janela. O trabalho roda em outra linha de execucao e manda o andamento por um canal.
use crate::ambiente::{self, Ambiente, VERSAO};
use crate::desinstalar::{self, Relatorio};
use crate::erro::{Erro, Res};
use crate::instalar::{self, Instalador, Opcoes};
use crate::plano::{self, Etapa};
use crate::seguranca::Regras;
use crate::tema::{self, Botao};
use crate::usuario::Usuario;
use crate::{icone, pasta, win};
use eframe::egui::{self, Align, Layout, Rect, ScrollArea, TextEdit, Ui, UiBuilder, pos2, vec2};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

const TAMANHO: egui::Vec2 = vec2(720.0, 480.0);
const LATERAL: f32 = 224.0;

#[derive(Clone, Debug)]
pub enum Tela {
    Inicio,
    /// A explicacao do que sera removido; `true` = apagar tambem as configuracoes.
    ConfirmarRemocao { apagar_dados: bool },
    Instalando,
    Removendo,
    Instalado { avisos: Vec<String> },
    Removido(Relatorio),
    Falha { titulo: String, erro: Erro, pendencias: Vec<String>, detalhes: String, removendo: bool },
}

enum Aviso {
    Andamento { passo: usize, fracao: f32, detalhe: String },
    Fim(Box<Tela>),
}

pub struct Janela {
    tela: Tela,
    ambiente: Ambiente,
    tem_carga: bool,
    caminho: String,
    op: Opcoes,
    /// Resultado da ultima conferencia de `caminho`.
    pasta: Res<PathBuf>,
    passo: usize,
    fracao: f32,
    detalhe: String,
    canal: Option<Receiver<Aviso>>,
    copiado: bool,
    erro_ao_abrir: Option<String>,
    /// Telas de demonstracao nao executam nada.
    previa: bool,
    capturar: Option<PathBuf>,
    quadros: u32,
}

pub fn executar(tela: Tela, ambiente: Ambiente, tem_carga: bool, previa: bool, capturar: Option<PathBuf>) -> eframe::Result {
    let remover = matches!(tela, Tela::ConfirmarRemocao { .. });
    let titulo = if remover { "Remover o Matiz" } else { "Instalador do Matiz" };
    let lado = 64;
    let opcoes = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(titulo)
            .with_inner_size(TAMANHO)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(egui::IconData { rgba: icone::desenhar(lado), width: lado, height: lado }),
        centered: true,
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        titulo,
        opcoes,
        Box::new(move |cc| {
            tema::instalar(&cc.egui_ctx);
            win::escurecer_barra_de_titulo(tema::TRILHO.to_array());
            Ok(Box::new(Janela::nova(tela, ambiente, tem_carga, previa, capturar)))
        }),
    )
}

impl Janela {
    fn nova(tela: Tela, ambiente: Ambiente, tem_carga: bool, previa: bool, capturar: Option<PathBuf>) -> Self {
        let raiz = ambiente.instalado.as_ref().map_or_else(|| PathBuf::from(pasta::PADRAO), |i| i.pasta.clone());
        let mut j = Self {
            op: Opcoes {
                pasta: raiz.clone(),
                iniciar_com_windows: ambiente.iniciar_com_windows,
                atalho_area: ambiente.atalho_area,
                atalho_menu: ambiente.atalho_menu,
                bloquear_signalrgb: false,
            },
            caminho: raiz.display().to_string(),
            pasta: Ok(raiz),
            tela,
            ambiente,
            tem_carga,
            passo: 0,
            fracao: 0.0,
            detalhe: String::new(),
            canal: None,
            copiado: false,
            erro_ao_abrir: None,
            previa,
            capturar,
            quadros: 0,
        };
        if previa {
            (j.passo, j.fracao) = match j.tela {
                Tela::Instalando => (2, 0.41),
                Tela::Removendo => (3, 0.55),
                _ => (0, 0.0),
            };
        } else {
            j.conferir_pasta();
        }
        j
    }

    fn conferir_pasta(&mut self) {
        let existe = self.ambiente.instalado.is_some();
        self.pasta = pasta::interpretar(&self.caminho, &ambiente::sistema()).and_then(|p| instalar::validar_pasta(&p, existe).map(|_| p));
    }

    fn trabalhando(&self) -> bool {
        matches!(self.tela, Tela::Instalando | Tela::Removendo)
    }

    fn instalar(&mut self, ctx: &egui::Context) {
        self.conferir_pasta();
        let Ok(raiz) = self.pasta.clone() else { return };
        self.op.pasta = raiz;
        let (op, existe) = (self.op.clone(), self.ambiente.instalado.is_some());
        self.comecar(ctx, Tela::Instalando, move |envio| {
            let origem = match instalar::abrir_carga() {
                Ok(o) => o,
                Err(e) => return falha("A instalação não começou", Erro::novo(maiuscula(&e.to_string())), vec![], vec![], false),
            };
            let mut i = Instalador::novo(op, Regras::producao(), origem, existe);
            let etapas = plano::montar(true);
            let r = plano::conduzir(&etapas, &mut i, &mut |p| {
                let passo = etapas.iter().position(|e| *e == p.etapa).unwrap_or(0);
                envio(Aviso::Andamento { passo, fracao: p.fracao, detalhe: p.detalhe.into() });
            });
            if r.is_ok() {
                i.limpar();
            }
            i.guardar_registro();
            match r {
                Ok(()) => Tela::Instalado { avisos: std::mem::take(&mut i.avisos) },
                Err(f) => {
                    let titulo = if f.pendencias.is_empty() { "Não deu certo, mas nada mudou" } else { "A instalação falhou no meio do caminho" };
                    falha(titulo, f.erro, f.pendencias, i.linhas().to_vec(), false)
                }
            }
        });
    }

    fn remover(&mut self, ctx: &egui::Context, apagar_dados: bool) {
        self.comecar(ctx, Tela::Removendo, move |envio| {
            let total = desinstalar::PASSOS.len() as f32;
            let r = desinstalar::localizar()
                .ok_or_else(|| Erro::novo("O Matiz não está instalado neste computador."))
                .and_then(|raiz| desinstalar::executar(&raiz, !apagar_dados, &mut |n| envio(Aviso::Andamento { passo: n, fracao: n as f32 / total, detalhe: String::new() })));
            match r {
                Ok(r) => Tela::Removido(r),
                Err(e) => falha("O Matiz não foi removido", e, vec![], vec![], true),
            }
        });
    }

    fn comecar(&mut self, ctx: &egui::Context, tela: Tela, trabalho: impl FnOnce(&dyn Fn(Aviso)) -> Tela + Send + 'static) {
        (self.passo, self.fracao, self.copiado) = (0, 0.0, false);
        self.detalhe.clear();
        if self.previa {
            return;
        }
        self.tela = tela;
        let (envio, canal): (Sender<Aviso>, _) = channel();
        self.canal = Some(canal);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mandar = |a| {
                let _ = envio.send(a);
                ctx.request_repaint();
            };
            mandar(Aviso::Fim(Box::new(trabalho(&mandar))));
        });
    }

    fn receber(&mut self) {
        let Some(canal) = self.canal.take() else { return };
        loop {
            match canal.try_recv() {
                Ok(Aviso::Andamento { passo, fracao, detalhe }) => (self.passo, self.fracao, self.detalhe) = (passo, fracao, detalhe),
                Ok(Aviso::Fim(t)) => {
                    self.tela = *t;
                    self.ambiente = ambiente::detectar();
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.tela = falha("Algo inesperado interrompeu o trabalho", Erro::novo("Feche esta janela e abra o instalador de novo."), vec![], vec![], false);
                    return;
                }
            }
        }
        self.canal = Some(canal);
    }

    fn abrir_matiz(&mut self, ctx: &egui::Context) {
        if self.previa {
            return;
        }
        let exe = self.op.pasta.join(pasta::PROGRAMA).join("Matiz.exe");
        match Usuario::da_area_de_trabalho().and_then(|u| u.abrir(&exe, "")) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.erro_ao_abrir = Some(e.texto),
        }
    }
}

fn falha(titulo: &str, erro: Erro, pendencias: Vec<String>, linhas: Vec<String>, removendo: bool) -> Tela {
    let mut detalhes = format!("Matiz {VERSAO}\r\n{erro}\r\n");
    if !pendencias.is_empty() {
        detalhes += &format!("Não desfeito: {}\r\n", pendencias.join("; "));
    }
    detalhes += &linhas.join("\r\n");
    Tela::Falha { titulo: titulo.into(), erro, pendencias, detalhes, removendo }
}

fn maiuscula(t: &str) -> String {
    let mut c = t.chars();
    c.next().map(|p| p.to_uppercase().chain(c).collect::<String>() + ".").unwrap_or_default()
}

impl eframe::App for Janela {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.receber();
        let ctx = ui.ctx().clone();
        if self.trabalhando() && !self.previa && ctx.input(|i| i.viewport().close_requested()) {
            // Fechar no meio deixaria a instalacao pela metade, sem ninguem para desfazer.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let tudo = ui.max_rect();
        ui.painter().rect_filled(tudo, 0, tema::FUNDO);
        self.lateral(ui, Rect::from_min_max(tudo.min, pos2(tudo.left() + LATERAL, tudo.bottom())));
        let direita = Rect::from_min_max(pos2(tudo.left() + LATERAL, tudo.top()), tudo.max);
        let miolo = Rect::from_min_max(direita.min + vec2(32.0, 26.0), direita.max - vec2(32.0, 70.0));
        let rodape = Rect::from_min_max(pos2(direita.left() + 32.0, direita.bottom() - 56.0), direita.max - vec2(32.0, 22.0));
        ui.scope_builder(UiBuilder::new().max_rect(miolo), |ui| self.conteudo(ui));
        ui.scope_builder(UiBuilder::new().max_rect(rodape).layout(Layout::right_to_left(Align::Center)), |ui| self.botoes(ui));
        if let Some(destino) = self.capturar.clone() {
            self.quadros += 1;
            ctx.request_repaint();
            // Alguns quadros antes, para as fontes e animacoes assentarem.
            if self.quadros == 30 {
                let ctx2 = ctx.clone();
                ctx.request_screenshot(move |img| {
                    let bytes: Vec<u8> = img.pixels().iter().flat_map(|p| p.to_array()).collect();
                    let _ = std::fs::write(&destino, crate::png::codificar(img.resolution()[0] as u32, img.resolution()[1] as u32, &bytes));
                    ctx2.send_viewport_cmd(egui::ViewportCommand::Close);
                });
            }
        }
    }
}

impl Janela {
    fn lateral(&self, ui: &mut Ui, area: Rect) {
        let p = ui.painter_at(area);
        p.rect_filled(area, 0, tema::TRILHO);
        p.vline(area.right() - 0.5, area.y_range(), egui::Stroke::new(1.0, tema::LINHA));
        let centro = pos2(area.center().x, area.top() + 172.0);
        let progresso = self.trabalhando().then(|| ui.ctx().animate_value_with_time(egui::Id::unique("progresso"), self.fracao, 0.35));
        tema::anel(&p, centro, 178.0, progresso);
        if let Some(f) = progresso {
            p.text(centro, egui::Align2::CENTER_CENTER, format!("{:.0}%", f * 100.0), tema::titulo(22.0), tema::TEXTO);
        }
        p.text(pos2(centro.x, area.top() + 292.0), egui::Align2::CENTER_CENTER, "Matiz", tema::titulo(27.0), tema::TEXTO);
        p.text(pos2(centro.x, area.top() + 319.0), egui::Align2::CENTER_CENTER, format!("versão {VERSAO}"), tema::fonte(12.0), tema::TEXTO_3);
    }

    fn conteudo(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 0.0;
        match self.tela.clone() {
            Tela::Inicio => self.inicio(ui),
            Tela::ConfirmarRemocao { apagar_dados } => {
                let mut apagar = apagar_dados;
                let raiz = self.ambiente.instalado.as_ref().map(|i| i.pasta.clone()).or_else(desinstalar::localizar).unwrap_or_default();
                cabecalho(ui, "Remover o Matiz", "As luzes passam para a cor de desligar, até outro programa assumir.");
                tema::quadro(ui, tema::LINHA_FORTE, |ui| {
                    item(ui, "Serão removidos", "O programa, o serviço, os atalhos e o início com o Windows.");
                    ui.add_space(10.0);
                    item(ui, "Pasta", &raiz.display().to_string());
                });
                ui.add_space(16.0);
                tema::marcar(ui, &mut apagar, "Apagar também minhas configurações", "Cores, efeitos salvos e ajustes de cada dispositivo. Não dá para desfazer.");
                self.tela = Tela::ConfirmarRemocao { apagar_dados: apagar };
            }
            Tela::Instalando => {
                let titulo = if self.ambiente.instalado.is_some() { "Atualizando o Matiz" } else { "Instalando o Matiz" };
                tema::texto(ui, titulo, tema::titulo(24.0), tema::TEXTO);
                ui.add_space(18.0);
                let nomes: Vec<&str> = plano::montar(true).into_iter().map(Etapa::titulo).collect();
                tema::etapas(ui, &nomes, self.passo);
                ui.add_space(12.0);
                tema::texto(ui, self.detalhe.clone(), tema::fonte(12.0), tema::TEXTO_3);
            }
            Tela::Removendo => {
                tema::texto(ui, "Removendo o Matiz", tema::titulo(24.0), tema::TEXTO);
                ui.add_space(18.0);
                tema::etapas(ui, &desinstalar::PASSOS, self.passo);
            }
            Tela::Instalado { avisos } => {
                cabecalho(ui, "Tudo pronto", "O serviço está ligado e o ícone do Matiz já está perto do relógio.");
                for a in avisos.iter().chain(&self.erro_ao_abrir) {
                    tema::quadro(ui, tema::AVISO, |ui| {
                        tema::texto(ui, a.clone(), tema::fonte(13.0), tema::TEXTO_2);
                    });
                    ui.add_space(8.0);
                }
                if self.ambiente.signalrgb.aberto {
                    tema::quadro(ui, tema::AVISO, |ui| item(ui, "O SignalRGB está aberto", "Feche-o para o Matiz assumir as luzes. Enquanto os dois estiverem abertos, o Matiz espera."));
                    ui.add_space(8.0);
                }
                tema::quadro(ui, tema::LINHA_FORTE, |ui| {
                    item(ui, "Onde fica", &self.op.pasta.display().to_string());
                    ui.add_space(10.0);
                    let inicio = if self.op.iniciar_com_windows { "O Matiz liga junto com o Windows. Dá para mudar na página Sistema." } else { "O Matiz só liga quando você abrir. Dá para mudar na página Sistema." };
                    item(ui, "Início com o Windows", inicio);
                });
            }
            Tela::Removido(r) => {
                let titulo = if r.avisos.is_empty() { "Matiz removido" } else { "Matiz removido, com ressalvas" };
                let frase = if r.reiniciar { "O último arquivo em uso some quando você reiniciar o computador." } else { "Obrigado por ter usado o Matiz." };
                cabecalho(ui, titulo, frase);
                ScrollArea::vertical().show(ui, |ui| {
                    for a in &r.avisos {
                        tema::quadro(ui, tema::AVISO, |ui| {
                            tema::texto(ui, a.clone(), tema::fonte(13.0), tema::TEXTO_2);
                        });
                        ui.add_space(8.0);
                    }
                });
            }
            Tela::Falha { titulo, erro, pendencias, mut detalhes, .. } => {
                cabecalho(ui, &titulo, "");
                tema::quadro(ui, tema::ERRO, |ui| {
                    tema::texto(ui, erro.texto, tema::fonte(13.5), tema::TEXTO);
                    for p in &pendencias {
                        ui.add_space(6.0);
                        tema::texto(ui, format!("Não deu para desfazer: {p}"), tema::fonte(12.5), tema::TEXTO_2);
                    }
                });
                ui.add_space(16.0);
                tema::texto(ui, "Detalhes técnicos", tema::forte(12.5), tema::TEXTO_2);
                ui.add_space(6.0);
                let altura = ui.available_height();
                egui::Frame::new().fill(tema::POCO).corner_radius(8).inner_margin(12).show(ui, |ui| {
                    ScrollArea::vertical().max_height(altura - 24.0).auto_shrink(false).show(ui, |ui| {
                        let largura = ui.available_width();
                        ui.add(TextEdit::multiline(&mut detalhes).font(egui::TextStyle::Monospace).text_color(tema::TEXTO_2).frame(egui::Frame::NONE).interactive(false).desired_width(largura));
                    });
                });
            }
        }
    }

    fn inicio(&mut self, ui: &mut Ui) {
        match self.ambiente.instalado.clone() {
            None => cabecalho(ui, "Instalar o Matiz", "As luzes do seu PC em um lugar só, sem internet e sem conta."),
            Some(i) if self.tem_carga => {
                let frase = if i.versao == VERSAO {
                    format!("A versão {VERSAO} já está em {}. Reparar recoloca os arquivos e mantém suas configurações.", i.pasta.display())
                } else {
                    format!("A versão {} está em {}. Atualizar mantém suas configurações.", i.versao, i.pasta.display())
                };
                cabecalho(ui, "O Matiz já está instalado", &frase);
            }
            Some(i) => cabecalho(ui, "O Matiz está instalado", &i.pasta.display().to_string()),
        }
        ScrollArea::vertical().show(ui, |ui| {
            if self.ambiente.instalado.is_none() {
                let rotulo = tema::texto(ui, "Pasta", tema::forte(12.5), tema::TEXTO_2);
                ui.add_space(5.0);
                let campo = TextEdit::singleline(&mut self.caminho).margin(vec2(10.0, 7.0)).desired_width(f32::INFINITY).char_limit(160);
                if ui.add(campo).labelled_by(rotulo.id).changed() && !self.previa {
                    self.conferir_pasta();
                }
                if let Err(e) = &self.pasta {
                    ui.add_space(5.0);
                    tema::texto(ui, e.texto.clone(), tema::fonte(12.5), tema::ERRO);
                }
                ui.add_space(8.0);
            }
            tema::marcar(ui, &mut self.op.iniciar_com_windows, "Iniciar com o Windows", "As luzes assumem suas cores antes mesmo do login.");
            ui.columns(2, |c| {
                tema::marcar(&mut c[0], &mut self.op.atalho_area, "Atalho na Área de Trabalho", "");
                tema::marcar(&mut c[1], &mut self.op.atalho_menu, "Atalho no Menu Iniciar", "");
            });
            let s = &self.ambiente.signalrgb;
            if s.presente() {
                ui.add_space(8.0);
                let abre = s.abre_com_windows;
                tema::quadro(ui, tema::AVISO, |ui| {
                    item(ui, "O SignalRGB está neste computador", "Os dois disputam as mesmas luzes. Feche-o para usar o Matiz.");
                    if abre {
                        ui.add_space(5.0);
                        tema::marcar(ui, &mut self.op.bloquear_signalrgb, "Impedir que o SignalRGB abra com o Windows", "Volta ao normal se você remover o Matiz.");
                    }
                });
            }
            if !self.ambiente.pawnio {
                ui.add_space(8.0);
                tema::quadro(ui, tema::AVISO, |ui| {
                    item(ui, "Falta o PawnIO", "As luzes das memórias RAM dependem dele. Site oficial: pawnio.eu");
                });
            }
        });
    }

    /// Da direita para a esquerda: o principal fica no canto.
    fn botoes(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let fechar = || ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        let principal = |ui: &mut Ui, rotulo: &str| tema::botao(ui, rotulo, Botao::Principal) || tema::enter(ui);
        match self.tela.clone() {
            Tela::Inicio => {
                let instalado = self.ambiente.instalado.clone();
                if self.tem_carga {
                    let rotulo = match &instalado {
                        None => "Instalar",
                        Some(i) if i.versao == VERSAO => "Reparar",
                        Some(_) => "Atualizar",
                    };
                    let pode = self.pasta.is_ok();
                    let clicou = ui.add_enabled_ui(pode, |ui| principal(ui, rotulo)).inner;
                    if clicou && pode {
                        self.instalar(&ctx);
                    }
                }
                if instalado.is_some() && tema::botao(ui, "Remover", Botao::Perigo) {
                    self.tela = Tela::ConfirmarRemocao { apagar_dados: false };
                }
            }
            Tela::ConfirmarRemocao { apagar_dados } => {
                if tema::botao(ui, "Remover", Botao::Perigo) {
                    self.remover(&ctx, apagar_dados);
                } else if tema::botao(ui, "Cancelar", Botao::Comum) {
                    if self.tem_carga { self.tela = Tela::Inicio } else { fechar() }
                }
            }
            Tela::Instalando | Tela::Removendo => {
                let _ = ui.label(egui::RichText::new("Não desligue o computador.").font(tema::fonte(12.5)).color(tema::TEXTO_3));
            }
            Tela::Instalado { .. } => {
                if principal(ui, "Abrir o Matiz") {
                    self.abrir_matiz(&ctx);
                }
                if tema::botao(ui, "Fechar", Botao::Comum) {
                    fechar();
                }
            }
            Tela::Removido(_) => {
                if principal(ui, "Fechar") {
                    fechar();
                }
            }
            Tela::Falha { detalhes, removendo, .. } => {
                if principal(ui, "Tentar de novo") {
                    self.tela = if removendo { Tela::ConfirmarRemocao { apagar_dados: false } } else { Tela::Inicio };
                    self.copiado = false;
                }
                if tema::botao(ui, "Fechar", Botao::Comum) {
                    fechar();
                }
                if tema::botao(ui, if self.copiado { "Copiado" } else { "Copiar detalhes" }, Botao::Comum) {
                    ctx.copy_text(detalhes);
                    self.copiado = true;
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
            }
        }
    }
}

fn cabecalho(ui: &mut Ui, titulo: &str, frase: &str) {
    tema::texto(ui, titulo, tema::titulo(24.0), tema::TEXTO);
    if !frase.is_empty() {
        ui.add_space(5.0);
        tema::texto(ui, frase, tema::fonte(13.5), tema::TEXTO_2);
    }
    ui.add_space(14.0);
}

fn item(ui: &mut Ui, nome: &str, valor: &str) {
    tema::texto(ui, nome, tema::forte(13.0), tema::TEXTO);
    ui.add_space(2.0);
    tema::texto(ui, valor, tema::fonte(12.5), tema::TEXTO_2);
}

/// Telas com dados inventados, para conferir a aparencia sem administrador.
pub fn previa(nome: &str) -> Option<(Tela, Ambiente, bool)> {
    let limpo = Ambiente { instalado: None, pawnio: true, signalrgb: Default::default(), iniciar_com_windows: true, atalho_area: true, atalho_menu: true };
    let com = |versao: &str| Ambiente { instalado: Some(ambiente::Instalado { pasta: Path::new(pasta::PADRAO).into(), versao: versao.into() }), ..limpo.clone() };
    let signal = ambiente::SignalRgb { aberto: true, servico: true, abre_com_windows: true };
    Some(match nome {
        "boas-vindas" => (Tela::Inicio, limpo, true),
        "avisos" => (Tela::Inicio, Ambiente { signalrgb: signal, pawnio: false, ..limpo }, true),
        "atualizar" => (Tela::Inicio, com("0.9.0"), true),
        "instalando" => (Tela::Instalando, limpo, true),
        "fim" => (Tela::Instalado { avisos: vec![] }, com(VERSAO), true),
        "fim-aviso" => (Tela::Instalado { avisos: vec![] }, Ambiente { signalrgb: signal, ..com(VERSAO) }, true),
        "falha" => {
            let erro = Erro::com("O serviço do Matiz ligou e fechou logo em seguida.", "código 1066 / 1");
            let linhas = plano::montar(true).iter().map(|e| format!("2026-12-16 18:00:00 {}", e.titulo())).chain((0..8).map(|i| format!("2026-12-16 18:00:01 desfeito: item {i}"))).collect();
            (falha("Não deu certo, mas nada mudou", erro, vec![], linhas, false), limpo, true)
        }
        "remover" => (Tela::ConfirmarRemocao { apagar_dados: false }, com(VERSAO), false),
        "removendo" => (Tela::Removendo, com(VERSAO), false),
        "removido" => (Tela::Removido(Relatorio::default()), limpo, false),
        _ => return None,
    })
}

pub const PREVIAS: &str = "boas-vindas, avisos, atualizar, instalando, fim, fim-aviso, falha, remover, removendo, removido";
