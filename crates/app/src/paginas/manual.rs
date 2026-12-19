//! Cadastro de dispositivos que o Matiz nao acha sozinho: WLED na rede e fitas ligadas em um Arduino.
use super::{descobrir, dialogo_com, Dialogo, Escolha};
use crate::app::Nucleo;
use crate::componentes::{self, campo, cartao, divisoria, lista, nota, secao, segmentos, Botao, Estilo};
use crate::icones::Icone;
use crate::{arte, tema};
use eframe::egui::{vec2, Align, CornerRadius, Layout, Sense, Ui};
use matiz_nucleo::{Cor, DispositivoManual, EstadoDispositivo, Forma, Ligacao, Montagem, Pedido, TipoDispositivo, TipoPeca};

#[derive(Clone, PartialEq, Debug)]
pub struct Formulario {
    chave: String,
    nome: String,
    wled: bool,
    endereco: String,
    porta: String,
    velocidade: u32,
    montagem: Montagem,
    /// Os erros so aparecem depois da primeira tentativa.
    tentou: bool,
    /// O servico ainda nao respondeu.
    pub enviado: bool,
}

impl Default for Formulario {
    fn default() -> Self {
        Self {
            chave: String::new(),
            nome: String::new(),
            wled: true,
            endereco: String::new(),
            porta: String::new(),
            velocidade: Ligacao::VELOCIDADES[0],
            montagem: Montagem { peca: TipoPeca::Fita, leds_por_peca: 60, ..Default::default() },
            tentou: false,
            enviado: false,
        }
    }
}

impl Formulario {
    pub fn de(m: &DispositivoManual) -> Self {
        let mut f = Self { chave: m.chave.clone(), nome: m.nome.clone(), montagem: m.montagem.clone(), ..Default::default() };
        match &m.ligacao {
            Ligacao::Wled { endereco } => f.endereco = endereco.to_string(),
            Ligacao::Serial { porta, velocidade } => (f.wled, f.porta, f.velocidade) = (false, porta.clone(), *velocidade),
        }
        f
    }

    /// Pronto para enviar, ou o que falta, em uma frase.
    fn montar(&self) -> Result<DispositivoManual, String> {
        let nome = self.nome.trim();
        if nome.is_empty() {
            return Err("Dê um nome ao dispositivo.".into());
        }
        let ligacao = if self.wled {
            Ligacao::Wled { endereco: self.endereco.trim().parse().map_err(|_| "O endereço do WLED tem quatro números, como 192.168.0.50.".to_string())? }
        } else {
            Ligacao::Serial { porta: self.porta.clone(), velocidade: self.velocidade }
        };
        ligacao.valida()?;
        let mut montagem = self.montagem.clone();
        montagem.normalizar();
        let tipo = if montagem.peca == TipoPeca::Fita && montagem.forma == Forma::Linha { TipoDispositivo::Fita } else { TipoDispositivo::Outro };
        Ok(DispositivoManual { chave: self.chave.clone(), nome: nome.into(), tipo, ligacao, montagem })
    }
}

/// Quadros por segundo que cabem na porta: 10 bits por byte, 3 bytes por LED e o cabecalho do Adalight.
fn quadros_na_porta(velocidade: u32, leds: u16) -> u32 {
    velocidade / 10 / (u32::from(leds) * 3 + 6)
}

/// Abaixo disto a animacao aparece aos saltos.
pub const FPS_BAIXO: u32 = 20;

pub fn aviso_de_ritmo(fps: u32, velocidade: u32) -> Option<String> {
    let ha_maior = Ligacao::VELOCIDADES.iter().any(|v| *v > velocidade);
    let saida = if ha_maior { "Uma velocidade maior, igual no programa da placa, deixa o movimento mais suave." } else { "Menos LEDs na mesma porta deixariam o movimento mais suave." };
    (fps < FPS_BAIXO).then(|| format!("Nesta velocidade cabem {} por segundo. {saida}", if fps <= 1 { "1 quadro".into() } else { format!("{fps} quadros") }))
}

pub fn painel(ui: &mut Ui, n: &mut Nucleo) {
    let Some(mut f) = n.paginas.manual.take() else { return };
    let mut fechar = false;
    cartao(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        ui.horizontal(|ui| {
            let largura = ui.available_width() - 42.0;
            ui.allocate_ui_with_layout(vec2(largura, 32.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(largura);
                componentes::rotulo(ui, if f.chave.is_empty() { "Adicionar dispositivo" } else { "Editar dispositivo" }, tema::forte(16.0), tema::TEXTO);
            });
            fechar = componentes::botao_icone(ui, Icone::Fechar, "Fechar sem salvar").clicked();
        });
        segmentos(ui, "ligacao", &mut f.wled, &[(true, "WLED (Wi-Fi)"), (false, "Arduino (USB)")]);
        let texto = if f.wled {
            "Um controlador WLED na mesma rede do PC. Nele, “Receive UDP realtime” precisa estar ligado; já vem assim de fábrica."
        } else {
            "Uma placa com um programa Adalight gravado nela. A placa pode reiniciar quando o Matiz abre a porta; espere até 3 segundos para acender."
        };
        componentes::paragrafo(ui, texto, 12.5, tema::TEXTO_2);

        componentes::rotulo(ui, "Nome", tema::fonte(13.0), tema::TEXTO);
        campo(ui, "nome", &mut f.nome, "Luminária da mesa", 60);
        if f.wled {
            componentes::rotulo(ui, "Endereço na sua rede", tema::fonte(13.0), tema::TEXTO);
            campo(ui, "endereco", &mut f.endereco, "192.168.0.50", 15);
            componentes::paragrafo(ui, "Aparece no aplicativo do WLED ou na página do seu roteador. O brilho ajustado no WLED continua valendo. Quando o PC desliga ou dorme, em cerca de 5 segundos ele volta ao efeito dele.", 12.0, tema::TEXTO_3);
        } else {
            porta_serial(ui, n, &mut f);
        }
        divisoria(ui);
        secao(ui, "O que está ligado nele");
        descobrir::editar_montagem(ui, &mut f.montagem, Montagem::MAX_LEDS);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(tema::RAIO), tema::POCO);
        let total = f.montagem.total();
        // Do vermelho ao azul, na ordem do fio: deixa ver onde comeca e para que lado vai.
        let cores: Vec<Cor> = (0..total).map(|i| Cor::de_hsv(0.66 * f32::from(i) / f32::from(total), 0.85, 1.0)).collect();
        arte::montagem(&ui.painter_at(r), &n.luz, r.shrink(12.0), &f.montagem, &cores);
        if !f.wled {
            if let Some(t) = aviso_de_ritmo(quadros_na_porta(f.velocidade, total), f.velocidade) {
                nota(ui, Icone::Info, tema::AVISO, &t);
            }
        }
        let pronto = f.montar();
        if let Err(m) = pronto.as_ref().map_err(|m| m.as_str()) {
            if f.tentou {
                nota(ui, Icone::Alerta, tema::ERRO, m);
            }
        }
        ui.add_enabled_ui(!f.enviado, |ui| {
            let rotulo = match (f.enviado, f.chave.is_empty()) {
                (true, _) => "Salvando…",
                (_, true) => "Adicionar",
                _ => "Salvar",
            };
            if Botao::novo(rotulo).estilo(Estilo::Principal).largura(ui.available_width()).mostrar(ui).clicked() {
                f.tentou = true;
                if let Ok(m) = pronto {
                    f.enviado = true;
                    n.pedir(Pedido::SalvarManual(m));
                }
            }
        });
    });
    if !fechar {
        n.paginas.manual = Some(f);
    }
}

fn porta_serial(ui: &mut Ui, n: &mut Nucleo, f: &mut Formulario) {
    let portas = n.portas().to_vec();
    // A porta do cadastro continua na lista mesmo com a placa desligada.
    let mut opcoes: Vec<(String, String)> = portas.iter().map(|p| (p.clone(), p.clone())).collect();
    if !f.porta.is_empty() && !portas.contains(&f.porta) {
        opcoes.push((f.porta.clone(), format!("{} (desconectada)", f.porta)));
    }
    componentes::rotulo(ui, "Porta", tema::fonte(13.0), tema::TEXTO);
    if opcoes.is_empty() {
        nota(ui, Icone::Info, tema::TEXTO_2, "Nenhuma porta serial encontrada. Ligue a placa em uma entrada USB e procure de novo.");
    } else {
        lista(ui, "porta", "Porta", &mut f.porta, &opcoes);
    }
    if Botao::novo("Procurar portas").icone(Icone::Atualizar).estilo(Estilo::Discreto).mostrar(ui).clicked() {
        n.reler_portas();
    }
    componentes::rotulo(ui, "Velocidade", tema::fonte(13.0), tema::TEXTO);
    let velocidades: Vec<(u32, String)> = Ligacao::VELOCIDADES.iter().map(|v| (*v, milhar(*v))).collect();
    lista(ui, "velocidade", "Velocidade", &mut f.velocidade, &velocidades);
    componentes::paragrafo(ui, "Precisa ser a mesma do programa da placa. Se vermelho e verde saírem trocados, o ajuste também é nele.", 12.0, tema::TEXTO_3);
}

fn milhar(v: u32) -> String {
    let t = v.to_string();
    let mut s = String::new();
    for (i, c) in t.chars().enumerate() {
        if i > 0 && (t.len() - i).is_multiple_of(3) {
            s.push('.');
        }
        s.push(c);
    }
    s
}

/// No painel de um dispositivo cadastrado: como ele esta ligado, editar e excluir.
pub fn ajustes(ui: &mut Ui, n: &mut Nucleo, d: &EstadoDispositivo) {
    let Some(m) = n.estado().and_then(|e| e.config.manuais.iter().find(|m| crate::modelo::id_manual(&m.chave) == d.info.id)).cloned() else { return };
    let (onde, velocidade) = match &m.ligacao {
        Ligacao::Wled { endereco } => (format!("WLED em {endereco}"), None),
        Ligacao::Serial { porta, velocidade } => (format!("{porta}, {} bits por segundo", milhar(*velocidade)), Some(*velocidade)),
    };
    componentes::rotulo(ui, "Cadastro", tema::fonte(13.5), tema::TEXTO);
    componentes::paragrafo(ui, &format!("{onde}. {}.", descobrir::descrever(&m.montagem)), 12.5, tema::TEXTO_2);
    if let Some(t) = velocidade.and_then(|v| aviso_de_ritmo(d.info.capacidades.fps_max.into(), v)) {
        nota(ui, Icone::Info, tema::AVISO, &t);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if Botao::novo("Editar").icone(Icone::Lapis).mostrar(ui).clicked() {
            n.paginas.manual = Some(Formulario::de(&m));
        }
        if Botao::novo("Excluir").icone(Icone::Lixeira).estilo(Estilo::Perigo).mostrar(ui).clicked() {
            n.paginas.excluir_manual = Some((m.chave.clone(), m.nome.clone()));
        }
    });
    divisoria(ui);
}

pub fn confirmar_exclusao(ui: &Ui, n: &mut Nucleo) {
    let Some((chave, nome)) = n.paginas.excluir_manual.clone() else { return };
    let titulo = format!("Excluir “{nome}”?");
    let r = dialogo_com(ui, Dialogo { titulo: &titulo, confirmar: "Excluir dispositivo", estilo: Estilo::Perigo, outra: None, pode: true }, |ui| {
        componentes::paragrafo(ui, "O Matiz esquece o cadastro e os ajustes dele. O aparelho em si não muda, e você pode adicionar de novo.", 13.5, tema::TEXTO_2);
    });
    if let Some(r) = r {
        n.paginas.excluir_manual = None;
        if r == Escolha::Confirmar {
            n.paginas.dispositivo = None;
            n.pedir(Pedido::ExcluirManual { chave });
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn formulario_explica_o_que_falta() {
        let mut f = Formulario::default();
        assert!(f.montar().unwrap_err().contains("nome"));
        f.nome = "  Mesa  ".into();
        for ruim in ["", "wled.local", "192.168.0", "8.8.8.8"] {
            f.endereco = ruim.into();
            assert!(f.montar().unwrap_err().contains("192.168.0.50"), "{ruim}");
        }
        f.endereco = " 192.168.0.50 ".into();
        let m = f.montar().unwrap();
        assert_eq!((m.nome.as_str(), m.tipo), ("Mesa", TipoDispositivo::Fita));
        assert_eq!(Formulario::de(&m).montar().unwrap(), m, "editar parte do que foi salvo");
        f.wled = false;
        assert!(f.montar().unwrap_err().contains("COM3"));
        f.porta = "COM7".into();
        let m = f.montar().unwrap();
        assert_eq!(Formulario::de(&m).montar().unwrap(), m);
    }

    #[test]
    fn ritmo_baixo_sugere_saida_possivel() {
        assert!(aviso_de_ritmo(quadros_na_porta(115_200, 60), 115_200).is_none(), "60 LEDs cabem com folga");
        assert!(aviso_de_ritmo(quadros_na_porta(115_200, 300), 115_200).unwrap().contains("velocidade maior"));
        assert!(aviso_de_ritmo(5, 1_000_000).unwrap().contains("Menos LEDs"));
        assert_eq!((milhar(115_200), milhar(1_000_000)), ("115.200".into(), "1.000.000".into()));
    }
}
