//! Opcoes de linha de comando e captura de tela para conferir o visual sem servico e sem hardware.
use crate::paginas::Pagina;
use crate::simulacao::Cena;
use eframe::egui::{self, pos2, Event, Modifiers, PointerButton, Pos2};
use eframe::icon_data::IconDataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct Opcoes {
    /// Roda com um servico simulado em memoria.
    pub previa: bool,
    pub cena: Cena,
    pub captura: Option<PathBuf>,
    pub pagina: Option<Pagina>,
    pub tamanho: Option<[f32; 2]>,
    pub escala: Option<f32>,
    pub roteiro: Vec<Passo>,
    /// O instalador reabriu o Matiz depois de trocar a versao.
    pub atualizado: bool,
    /// A bandeja pediu para atualizar.
    pub atualizar: bool,
    /// Fotografa a telinha de atualizacao neste estado, em vez da interface.
    pub telinha: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Passo {
    Mover(Pos2),
    Clicar(Pos2),
    Apertar(Pos2),
    Soltar(Pos2),
    Tecla(egui::Key),
    Rolar(f32),
    Esperar(u32),
    Colar(String),
    /// Ctrl com uma tecla.
    Ctrl(egui::Key),
}

impl Opcoes {
    pub fn ler(argumentos: &[String]) -> Self {
        let valor = |nome: &str| argumentos.iter().position(|a| a == nome).and_then(|i| argumentos.get(i + 1)).map(String::as_str);
        let captura = valor("--captura").map(PathBuf::from);
        Self {
            previa: argumentos.iter().any(|a| a == "--previa"),
            cena: valor("--cena").map(Cena::de_nome).unwrap_or_default(),
            pagina: valor("--pagina").and_then(Pagina::de_nome),
            tamanho: valor("--tamanho").and_then(|t| {
                let (l, a) = t.split_once('x')?;
                Some([l.parse().ok()?, a.parse().ok()?])
            }),
            escala: valor("--escala").and_then(|e| e.parse().ok()).filter(|e| (0.5..=4.0).contains(e)),
            roteiro: if captura.is_some() { valor("--roteiro").map(ler_roteiro).unwrap_or_default() } else { Vec::new() },
            captura,
            atualizado: argumentos.iter().any(|a| a == "--atualizado"),
            atualizar: argumentos.iter().any(|a| a == "--atualizar"),
            telinha: valor("--telinha").map(str::to_owned),
        }
    }
}

/// "clicar 300,200; esperar 10; tecla Tab"
fn ler_roteiro(texto: &str) -> Vec<Passo> {
    let ponto = |t: &str| {
        let (x, y) = t.split_once(',')?;
        Some(pos2(x.trim().parse().ok()?, y.trim().parse().ok()?))
    };
    let passo = |linha: &str| {
        let (verbo, resto) = linha.trim().split_once(' ')?;
        let resto = resto.trim();
        Some(match verbo {
            "mover" => Passo::Mover(ponto(resto)?),
            "clicar" => Passo::Clicar(ponto(resto)?),
            "apertar" => Passo::Apertar(ponto(resto)?),
            "soltar" => Passo::Soltar(ponto(resto)?),
            "tecla" => Passo::Tecla(egui::Key::from_name(resto)?),
            "rolar" => Passo::Rolar(resto.parse().ok()?),
            "colar" => Passo::Colar(resto.into()),
            "ctrl" => Passo::Ctrl(egui::Key::from_name(resto)?),
            "esperar" => Passo::Esperar(resto.parse().ok()?),
            _ => return None,
        })
    };
    texto.split(';').filter_map(passo).collect()
}

/// Executa o roteiro e, no fim, fotografa a janela e a fecha.
pub struct Captura {
    arquivo: PathBuf,
    roteiro: std::collections::VecDeque<Passo>,
    espera: u32,
    pedida: bool,
    inicio: Instant,
}

/// Da tempo de os efeitos que acendem devagar aparecerem na foto.
const ANTES_DA_FOTO: Duration = Duration::from_millis(2300);

impl Captura {
    pub fn nova(arquivo: PathBuf, roteiro: Vec<Passo>) -> Self {
        Self { arquivo, roteiro: roteiro.into(), espera: 14, pedida: false, inicio: Instant::now() }
    }

    pub fn entrada(&mut self, entrada: &mut egui::RawInput) {
        entrada.focused = true;
        // O mouse de verdade nao participa da foto.
        entrada.events.retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerGone | Event::PointerButton { .. } | Event::MouseWheel { .. } | Event::WindowFocused(false)));
        if self.espera > 0 {
            self.espera -= 1;
            return;
        }
        let Some(passo) = self.roteiro.pop_front() else { return };
        let botao = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.espera = 2;
        match passo {
            Passo::Mover(p) => entrada.events.push(Event::PointerMoved(p)),
            Passo::Apertar(p) => entrada.events.extend([Event::PointerMoved(p), botao(p, true)]),
            Passo::Soltar(p) => entrada.events.extend([Event::PointerMoved(p), botao(p, false)]),
            Passo::Clicar(p) => {
                entrada.events.extend([Event::PointerMoved(p), botao(p, true)]);
                self.roteiro.push_front(Passo::Soltar(p));
            }
            Passo::Tecla(key) => {
                for pressed in [true, false] {
                    entrada.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
                }
            }
            Passo::Rolar(y) => entrada.events.push(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, y), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Modifiers::NONE }),
            Passo::Colar(t) => entrada.events.push(Event::Paste(t)),
            Passo::Ctrl(key) => {
                entrada.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL | Modifiers::COMMAND });
            }
            Passo::Esperar(n) => self.espera = n,
        }
    }

    pub fn quadro(&mut self, ctx: &egui::Context, pronto: bool) {
        ctx.request_repaint();
        if self.pedida || !pronto || self.inicio.elapsed() < ANTES_DA_FOTO || self.espera > 0 || !self.roteiro.is_empty() {
            return;
        }
        self.pedida = true;
        let (arquivo, contexto) = (self.arquivo.clone(), ctx.clone());
        ctx.request_screenshot(move |imagem| {
            if salvar(&arquivo, &imagem).is_err() {
                std::process::exit(1);
            }
            contexto.send_viewport_cmd(egui::ViewportCommand::Close);
        });
    }
}

pub fn salvar(arquivo: &Path, imagem: &egui::ColorImage) -> std::io::Result<()> {
    let [l, a] = imagem.resolution();
    let bmp = arquivo.extension().is_some_and(|e| e.eq_ignore_ascii_case("bmp"));
    let bytes = if bmp {
        let corpo: Vec<u8> = imagem.pixels().iter().flat_map(|p| [p.b(), p.g(), p.r(), 255]).collect();
        let mut b = b"BM".to_vec();
        b.extend(((54 + corpo.len()) as u32).to_le_bytes());
        b.extend([0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
        b.extend((l as i32).to_le_bytes());
        // Altura negativa: linhas de cima para baixo.
        b.extend((-(a as i32)).to_le_bytes());
        b.extend([1, 0, 32, 0]);
        b.extend([0; 24]);
        b.extend(corpo);
        b
    } else {
        let rgba = imagem.pixels().iter().flat_map(|p| [p.r(), p.g(), p.b(), 255]).collect();
        egui::IconData { rgba, width: l as u32, height: a as u32 }.to_png_bytes().map_err(std::io::Error::other)?
    };
    std::fs::write(arquivo, bytes)
}

#[cfg(test)]
mod testes {
    use super::*;

    fn ler(t: &str) -> Opcoes {
        Opcoes::ler(&t.split('|').map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn argumentos() {
        let o = ler("--previa|--captura|a.png|--pagina|mapa|--tamanho|1000x680|--escala|1.5|--roteiro|clicar 10,20; tecla Tab; lixo; esperar 4");
        assert!(o.previa && o.pagina == Some(Pagina::Mapa) && o.tamanho == Some([1000.0, 680.0]) && o.escala == Some(1.5));
        assert_eq!(o.roteiro, [Passo::Clicar(pos2(10.0, 20.0)), Passo::Tecla(egui::Key::Tab), Passo::Esperar(4)]);
        let o = ler("--pagina|nada|--escala|99|--tamanho|x");
        assert!(!o.previa && o.pagina.is_none() && o.escala.is_none() && o.tamanho.is_none() && o.captura.is_none());
    }
}
