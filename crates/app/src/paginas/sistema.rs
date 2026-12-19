//! Sistema: inicio com o Windows, preferencias, resumo do PC e avisos.
use super::{cabecalho, coluna, com_painel, dispositivos::grade_de_dados};
use crate::app::Nucleo;
use crate::componentes::{self, alavanca, alavanca_de, cartao, deslizante, divisoria, linha_de_ajuste, nota, secao, segmentos, Botao, Estilo};
use crate::icones::{self, Icone};
use crate::luz::cor32;
use crate::{seletor_cor, tema};
use eframe::egui::{self, vec2, Align, Color32, CornerRadius, CursorIcon, Margin, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, Role};
use matiz_nucleo::atualizacao::{Atualizacao, ModoAtualizacao};
use matiz_nucleo::{AlivioJogo, MetricasGpu, ModoJogo, Pedido, Preferencias, ResumoSistema, VERSAO};

pub fn mostrar(ui: &mut Ui, n: &mut Nucleo) {
    let Some(mut p) = n.estado().map(|e| e.config.preferencias.clone()) else { return };
    let antes = p.clone();
    let area = cabecalho(ui, "Sistema", "Como o Matiz se comporta neste PC.", 0.0, |_| {});
    let (esquerda, direita) = com_painel(area, (area.width() * 0.38).clamp(300.0, 420.0));

    coluna(ui, esquerda, "preferencias", |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        iniciar_com_windows(ui, &mut p.iniciar_com_windows);
        verificacao(ui, n);
        let ativo = n.estado().is_some_and(|e| e.modo_jogo_ativo);
        let custosas = n.estado().is_some_and(|e| e.dispositivos.iter().any(|d| d.info.capacidades.envio_custoso));
        let no_chip = n.estado().is_some_and(|e| e.dispositivos.iter().any(|d| d.info.capacidades.evita_quadro_a_quadro || d.info.zonas.iter().any(|z| !z.efeitos_firmware.is_empty())));
        cartao(ui, |ui| modo_de_jogo(ui, &mut p, ativo, custosas, no_chip));
        cartao(ui, |ui| atualizacoes(ui, n, &mut p));
        cartao(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            secao(ui, "Ao desligar e suspender");
            cor_ao_desligar(ui, &mut p.cor_ao_desligar);
            divisoria(ui);
            linha_de_ajuste(ui, "Apagar na suspensão", "Apaga as luzes quando o PC dorme e volta igual quando ele acorda.", 38.0, |ui| {
                alavanca(ui, &mut p.apagar_na_suspensao, "Apagar na suspensão");
            });
            divisoria(ui);
            linha_de_ajuste(ui, "Apagar junto com a tela", "As luzes apagam quando a tela apaga sozinha ou o monitor é desligado, e voltam com ela.", 38.0, |ui| {
                alavanca(ui, &mut p.apagar_com_tela, "Apagar junto com a tela");
            });
        });
        cartao(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            secao(ui, "Controle das luzes");
            linha_de_ajuste(ui, "Pausar quando outro programa de RGB estiver aberto", "Evita que dois programas mandem cores ao mesmo tempo para o mesmo hardware.", 38.0, |ui| {
                alavanca(ui, &mut p.pausar_em_conflito, "Pausar quando outro programa de RGB estiver aberto");
            });
            divisoria(ui);
            let mut v = (p.fps as f32 - 5.0) / 55.0;
            let texto = format!("{} quadros/s", p.fps);
            if deslizante(ui, "Fluidez das animações", &mut v, 25.0 / 55.0, &texto).changed() {
                p.fps = inteiro(v, p.fps, 5, 60);
            }
            componentes::paragrafo(ui, "Mais quadros deixam o movimento mais suave e usam um pouco mais de CPU. Cor fixa não usa nada.", 12.0, tema::TEXTO_3);
            divisoria(ui);
            linha_de_ajuste(ui, "Ponte com o OpenRGB", "Para peças que o Matiz ainda não conhece: usa o servidor do OpenRGB aberto neste PC. Nada sai para a internet.", 38.0, |ui| {
                alavanca(ui, &mut p.ponte_openrgb, "Ponte com o OpenRGB");
            });
        });
        cartao(ui, |ui| baterias(ui, &mut p));
    });

    let Some(e) = n.estado() else { return };
    let (sistema, avisos, versao, simulado) = (e.sistema.clone(), e.avisos.iter().filter(|a| !crate::verificacao::coberto(a)).cloned().collect::<Vec<_>>(), e.versao.clone(), e.simulado);
    coluna(ui, direita, "resumo", |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        if !avisos.is_empty() {
            cartao(ui, |ui| {
                secao(ui, "Avisos");
                for a in &avisos {
                    nota(ui, Icone::Alerta, tema::AVISO, a);
                }
            });
        }
        cartao(ui, |ui| resumo(ui, &sistema));
        cartao(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            secao(ui, "Dispositivos");
            componentes::paragrafo(ui, "Ligou ou trocou uma peça e ela não apareceu? Procure de novo.", 12.5, tema::TEXTO_2);
            if Botao::novo("Procurar dispositivos").icone(Icone::Atualizar).largura(ui.available_width()).mostrar(ui).clicked() {
                n.pedir(Pedido::Redetectar);
                n.avisar("Procurando dispositivos…");
            }
        });
        cartao(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            secao(ui, "Primeiros passos");
            componentes::paragrafo(ui, "Veja de novo o que foi encontrado, os ajustes recomendados e o que está ligado na placa.", 12.5, tema::TEXTO_2);
            if Botao::novo("Abrir os primeiros passos").largura(ui.available_width()).mostrar(ui).clicked() {
                n.abrir_assistente();
            }
        });
        cartao(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            secao(ui, "Ajuda");
            componentes::paragrafo(ui, "Algo não funcionou, ou uma peça sua não aparece? Conte para quem cuida do Matiz.", 12.5, tema::TEXTO_2);
            if Botao::novo("Relatar problema ou pedir suporte").icone(Icone::Inseto).largura(ui.available_width()).mostrar(ui).clicked() {
                n.paginas.relato = Some(super::Relato::problema());
            }
        });
        let mut texto = format!("Matiz {VERSAO}");
        if versao != VERSAO {
            texto += &format!(", serviço {versao}");
        }
        if simulado {
            texto += ", modo simulado";
        }
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                componentes::rotulo(ui, &texto, tema::fonte(12.0), tema::TEXTO_3);
                componentes::paragrafo(ui, "Programa livre, GPL versão 3 ou posterior, sem garantia.", 12.0, tema::TEXTO_3);
            });
        });
    });
    if p != antes {
        n.pedir(Pedido::DefinirPreferencias(p));
    }
}

/// O que vale conferir neste PC. Sem pendencia, uma linha so.
fn verificacao(ui: &mut Ui, n: &mut Nucleo) {
    let (itens, dispensados) = (n.itens_da_verificacao(), n.dispensados());
    cartao(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 12.0;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let (icone, cor, titulo) = match itens.len() {
            0 => (Icone::Confere, tema::BOM, "Verificação: tudo certo".to_string()),
            1 => (Icone::Alerta, tema::AVISO, "1 coisa para conferir".into()),
            q => (Icone::Alerta, tema::AVISO, format!("{q} coisas para conferir")),
        };
        icones::desenhar(ui.painter(), icone, egui::pos2(r.left() + 10.0, r.center().y), 19.0, cor);
        componentes::escrever(ui.painter(), r.with_min_x(r.left() + 30.0), Align::Min, &titulo, tema::forte(14.0), tema::TEXTO);
        for (k, i) in itens.iter().enumerate() {
            if k > 0 {
                divisoria(ui);
            }
            ui.push_id(&i.chave, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    componentes::paragrafo(ui, &i.titulo, 13.5, tema::TEXTO);
                    componentes::paragrafo(ui, &i.texto, 12.5, tema::TEXTO_2);
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if i.acao.rotulo().is_some_and(|t| Botao::novo(t).mostrar(ui).clicked()) {
                            n.resolver(i.acao.clone());
                        }
                        if Botao::novo("Dispensar").estilo(Estilo::Discreto).mostrar(ui).on_hover_text("Não mostrar mais este aviso").clicked() {
                            n.dispensar(&i.chave);
                        }
                    });
                });
            });
        }
        if dispensados > 0 {
            let texto = if dispensados == 1 { "Mostrar 1 aviso dispensado".to_string() } else { format!("Mostrar {dispensados} avisos dispensados") };
            if Botao::novo(&texto).estilo(Estilo::Discreto).mostrar(ui).clicked() {
                n.mostrar_dispensados();
            }
        }
    });
}

/// Uma frase para cada situacao, e se ela merece destaque.
fn situacao_da_atualizacao(a: &Atualizacao) -> (String, egui::Color32) {
    match a {
        Atualizacao::Desconhecida => ("Ainda não procuramos por novidades.".into(), tema::TEXTO_2),
        Atualizacao::Procurando => ("Procurando…".into(), tema::TEXTO_2),
        Atualizacao::EmDia => ("Você está com a versão mais nova.".into(), tema::BOM),
        Atualizacao::Disponivel { versao, .. } => (format!("A versão {versao} está pronta para instalar."), tema::TEXTO),
        Atualizacao::Baixando { versao, recebidos, total } => (format!("Baixando a versão {versao}: {}%.", (recebidos * 100).checked_div(*total).unwrap_or(0)), tema::TEXTO_2),
        Atualizacao::Instalando { versao } => (format!("Instalando a versão {versao}. O Matiz fecha e volta sozinho."), tema::TEXTO_2),
        Atualizacao::Falhou { texto, .. } => (texto.clone(), tema::AVISO),
    }
}

fn atualizacoes(ui: &mut Ui, n: &mut Nucleo, p: &mut Preferencias) {
    ui.spacing_mut().item_spacing.y = 12.0;
    let Some(a) = n.estado().map(|e| e.atualizacao.clone()) else { return };
    secao(ui, "Atualizações");
    let pronta = a.disponivel().map(str::to_owned);
    let ocupado = matches!(a, Atualizacao::Procurando | Atualizacao::Baixando { .. } | Atualizacao::Instalando { .. });
    let (frase, cor) = situacao_da_atualizacao(&a);
    let botao = if pronta.is_some() { "Atualizar agora" } else { "Procurar agora" };
    ui.horizontal(|ui| {
        let largura = (ui.available_width() - 150.0).max(120.0);
        ui.allocate_ui_with_layout(vec2(largura, 0.0), egui::Layout::top_down(Align::Min), |ui| {
            ui.set_width(largura);
            ui.spacing_mut().item_spacing.y = 3.0;
            componentes::rotulo(ui, &format!("Versão {VERSAO}"), tema::forte(13.5), tema::TEXTO);
            componentes::paragrafo(ui, &frase, 12.5, cor);
        });
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled_ui(!ocupado, |ui| {
                let estilo = if pronta.is_some() { Estilo::Principal } else { Estilo::Normal };
                if Botao::novo(botao).estilo(estilo).mostrar(ui).clicked() {
                    if pronta.is_some() {
                        n.atualizar = true;
                    } else {
                        n.pedir(Pedido::ProcurarAtualizacao);
                    }
                }
            });
        });
    });
    if let Atualizacao::Disponivel { novidades, .. } = &a {
        for t in novidades.iter().take(6) {
            componentes::paragrafo(ui, &format!("•  {t}"), 12.5, tema::TEXTO_2);
        }
    }
    divisoria(ui);
    for (modo, nome, texto) in [
        (ModoAtualizacao::Automatico, "Atualizar sozinho ao abrir", "Recomendado. Leva poucos segundos, só quando há versão nova."),
        (ModoAtualizacao::Avisar, "Só avisar", "Uma seta verde aparece no alto da janela, e você escolhe a hora."),
        (ModoAtualizacao::Desligado, "Não procurar", "O Matiz não usa a internet para isso. Procure quando quiser, aqui."),
    ] {
        if componentes::opcao(ui, p.atualizacoes == modo, nome, texto).clicked() {
            p.atualizacoes = modo;
        }
    }
    componentes::paragrafo(ui, "Para procurar, o Matiz acessa o GitHub. Nada sobre você ou o seu PC é enviado além do endereço de internet, que todo site vê.", 12.0, tema::TEXTO_3);
}

fn modo_de_jogo(ui: &mut Ui, p: &mut Preferencias, ativo: bool, custosas: bool, no_chip: bool) {
    ui.spacing_mut().item_spacing.y = 12.0;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
    icones::desenhar(ui.painter(), Icone::Jogo, egui::pos2(r.left() + 10.0, r.center().y), 20.0, tema::TEXTO_2);
    let usado = componentes::escrever(ui.painter(), r.with_min_x(r.left() + 30.0), Align::Min, "Modo de Jogo", tema::forte(14.0), tema::TEXTO);
    if ativo {
        componentes::selo(ui.painter(), egui::pos2(r.left() + 30.0 + usado + 10.0, r.top()), "Ativo agora", tema::BOM);
    }
    componentes::paragrafo(ui, "Enquanto você joga, as luzes gastam menos processador.", 12.5, tema::TEXTO_2);
    segmentos(ui, "modo de jogo", &mut p.modo_jogo, &[(ModoJogo::Desligado, "Desligado"), (ModoJogo::Automatico, "Automático"), (ModoJogo::Sempre, "Sempre")]);
    let explica = match p.modo_jogo {
        ModoJogo::Desligado => "As luzes animam do mesmo jeito, com ou sem jogo aberto.",
        ModoJogo::Automatico => "Liga sozinho quando um jogo ocupa a tela inteira e desliga quando você sai. Quem percebe é o ícone perto do relógio.",
        ModoJogo::Sempre => "Vale o tempo todo. Bom para PCs mais fracos.",
    };
    componentes::paragrafo(ui, explica, 12.0, tema::TEXTO_3);
    if p.modo_jogo == ModoJogo::Desligado {
        return;
    }
    divisoria(ui);
    let leve = if custosas { "Pausa só as memórias e suaviza o resto." } else { "Suaviza as animações, sem pausar nada." };
    let maximo = if no_chip { "Pausa todas as animações, menos as que rodam no chip da peça e não pesam." } else { "Pausa todas as animações na cena do momento." };
    for (nivel, nome, texto) in [(AlivioJogo::Leve, "Leve", leve), (AlivioJogo::Maximo, "Máximo", maximo)] {
        if componentes::opcao(ui, p.alivio_jogo == nivel, nome, texto).clicked() {
            p.alivio_jogo = nivel;
        }
    }
}

fn baterias(ui: &mut Ui, p: &mut Preferencias) {
    ui.spacing_mut().item_spacing.y = 14.0;
    secao(ui, "Baterias");
    linha_de_ajuste(ui, "Mostrar a bateria dos periféricos sem fio", "Mouse e headset aparecem no Início e no menu do ícone perto do relógio.", 38.0, |ui| {
        alavanca(ui, &mut p.mostrar_baterias, "Mostrar a bateria dos periféricos sem fio");
    });
    divisoria(ui);
    ui.add_enabled_ui(p.mostrar_baterias, |ui| {
        linha_de_ajuste(ui, "Avisar quando a bateria estiver fraca", "Uma vez ao chegar no nível abaixo e outra em 10%.", 38.0, |ui| {
            alavanca(ui, &mut p.avisar_bateria_fraca, "Avisar quando a bateria estiver fraca");
        });
        ui.add_enabled_ui(p.avisar_bateria_fraca, |ui| {
            let mut v = (p.nivel_bateria_fraca as f32 - 5.0) / 45.0;
            let texto = format!("{}%", p.nivel_bateria_fraca);
            if deslizante(ui, "Nível do aviso", &mut v, 15.0 / 45.0, &texto).changed() {
                p.nivel_bateria_fraca = inteiro(v, p.nivel_bateria_fraca, 5, 50);
            }
        });
        divisoria(ui);
        linha_de_ajuste(ui, "Avisar quando terminar de carregar", "Um lembrete para tirar do cabo.", 38.0, |ui| {
            alavanca(ui, &mut p.avisar_bateria_cheia, "Avisar quando terminar de carregar");
        });
    });
}

/// A primeira coisa da pagina: cartao inteiro clicavel, com a alavanca grande.
fn iniciar_com_windows(ui: &mut Ui, valor: &mut bool) {
    let d = tema::destaque(ui);
    let t = ui.ctx().animate_bool_with_time(ui.scope_id().with("inicio com windows"), *valor, ui.style().animation_time);
    egui::Frame::new().fill(tema::tingir(tema::SUPERFICIE, d.cor, 0.10 * t)).stroke(Stroke::new(1.0, tema::tingir(tema::LINHA, d.cor, 0.45 * t))).corner_radius(10).inner_margin(Margin::symmetric(20, 20)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(10), tema::tingir(tema::CONTROLE, d.cor, t));
            icones::desenhar(ui.painter(), Icone::Energia, r.center(), 24.0, tema::tingir(tema::TEXTO_2, d.sobre, t));
            ui.add_space(8.0);
            let largura = (ui.available_width() - 64.0 - 20.0).max(80.0);
            ui.allocate_ui_with_layout(vec2(largura, 44.0), egui::Layout::top_down(Align::Min), |ui| {
                ui.set_width(largura);
                ui.spacing_mut().item_spacing.y = 4.0;
                componentes::rotulo(ui, "Iniciar com o Windows", tema::forte(16.0), tema::TEXTO);
                let texto = if *valor { "As luzes acendem do seu jeito assim que o PC liga." } else { "O Matiz só roda quando você abrir. Até lá, cada peça mostra a cor dela." };
                componentes::paragrafo(ui, texto, 13.0, tema::TEXTO_2);
            });
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                alavanca_de(ui, valor, "Iniciar com o Windows", vec2(60.0, 32.0));
            });
        });
    });
}

fn cor_ao_desligar(ui: &mut Ui, cor: &mut matiz_nucleo::Cor) {
    linha_de_ajuste(ui, "Cor ao desligar o PC", "Enviada quando o Windows desliga ou reinicia. Preto deixa tudo apagado.", 104.0, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(104.0, 32.0), Sense::click());
        let nome = if *cor == matiz_nucleo::Cor::PRETO { "Apagado".to_string() } else { cor.hex() };
        resp.widget_info(|| WidgetInfo::labeled(Role::ColorWell, true, format!("Cor ao desligar: {nome}")));
        let p = ui.painter();
        p.rect(r, CornerRadius::same(tema::RAIO_CONTROLE), if resp.hovered() { tema::CONTROLE_ALTO } else { tema::CONTROLE }, Stroke::new(1.0, tema::LINHA_FORTE), StrokeKind::Inside);
        let amostra = Rect::from_center_size(egui::pos2(r.left() + 18.0, r.center().y), vec2(18.0, 18.0));
        p.rect(amostra, CornerRadius::same(4), cor32(*cor), Stroke::new(1.0, Color32::from_white_alpha(60)), StrokeKind::Inside);
        componentes::escrever(p, r.with_min_x(amostra.right() + 8.0), Align::Min, &nome, tema::fonte(12.5), tema::TEXTO);
        componentes::anel_de_foco(ui, &resp, r, tema::RAIO_CONTROLE);
        egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).gap(6.0).show(|ui| {
            egui::Frame::new().inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_width(228.0);
                seletor_cor::mostrar(ui, "desligar", cor);
                if *cor != matiz_nucleo::Cor::PRETO && Botao::novo("Deixar apagado").largura(ui.available_width()).mostrar(ui).clicked() {
                    *cor = matiz_nucleo::Cor::PRETO;
                }
            });
        });
        resp.on_hover_cursor(CursorIcon::PointingHand);
    });
}

/// Posicao do controle em numero inteiro. Um passo do teclado, menor que uma unidade, ainda anda uma.
fn inteiro(v: f32, antes: u8, min: u8, max: u8) -> u8 {
    let exato = min as f32 + v * (max - min) as f32;
    let novo = exato.round() as u8;
    if novo != antes {
        novo.clamp(min, max)
    } else if exato > antes as f32 {
        (antes + 1).min(max)
    } else {
        antes.saturating_sub(1).max(min)
    }
}

/// As metricas do servico ja chegam de 0 a 100, ao contrario dos controles, que vao de 0 a 1.
fn por_cento(v: f32) -> String {
    format!("{:.0}%", v.clamp(0.0, 100.0))
}

fn gb(mb: u64) -> String {
    format!("{:.1}", mb as f64 / 1024.0).replace('.', ",")
}

fn medidor(ui: &mut Ui, rotulo: &str, valor: &str, fracao: Option<f32>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let linha = r.with_max_y(r.top() + 18.0);
    let usado = componentes::escrever(ui.painter(), linha, Align::Max, valor, tema::fonte(12.5), tema::TEXTO);
    componentes::escrever(ui.painter(), linha.with_max_x(linha.right() - usado - 8.0), Align::Min, rotulo, tema::fonte(12.5), tema::TEXTO_2);
    if let Some(f) = fracao {
        let trilho = Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 6.0), egui::pos2(r.right(), r.bottom() - 2.0));
        ui.painter().rect_filled(trilho, CornerRadius::same(2), tema::CONTROLE_ALTO);
        ui.painter().rect_filled(trilho.with_max_x(trilho.left() + trilho.width() * f.clamp(0.0, 1.0)), CornerRadius::same(2), tema::TEXTO_3);
    }
}

fn resumo(ui: &mut Ui, s: &ResumoSistema) {
    ui.spacing_mut().item_spacing.y = 10.0;
    secao(ui, "Seu PC");
    if s.cpu.is_empty() && s.gpus.is_empty() && s.ram_total_mb == 0 {
        componentes::paragrafo(ui, "Lendo as informações do PC.", 12.5, tema::TEXTO_2);
        return;
    }
    let titulo = |ui: &mut Ui, texto: &str| {
        if !texto.is_empty() {
            componentes::rotulo(ui, texto, tema::forte(13.0), tema::TEXTO);
        }
    };
    titulo(ui, &s.cpu);
    if let Some(u) = s.uso_cpu {
        medidor(ui, "Uso da CPU", &por_cento(u), Some(u / 100.0));
    }
    if s.ram_total_mb > 0 {
        medidor(ui, "Memória RAM", &format!("{} de {} GB", gb(s.ram_usada_mb), gb(s.ram_total_mb)), Some(s.ram_usada_mb as f32 / s.ram_total_mb as f32));
    }
    for g in &s.gpus {
        divisoria(ui);
        titulo(ui, &g.nome);
        gpu(ui, g);
    }
    if !s.placa_mae.is_empty() {
        divisoria(ui);
        titulo(ui, &s.placa_mae);
        if !s.bios.is_empty() {
            componentes::rotulo(ui, &format!("BIOS {}", s.bios), tema::fonte(12.5), tema::TEXTO_2);
        }
    }
}

fn gpu(ui: &mut Ui, g: &MetricasGpu) {
    let mut dados: Vec<(&str, String)> = Vec::new();
    dados.extend(g.temperatura_c.map(|t| ("Temperatura", format!("{t:.0} °C"))));
    dados.extend(g.uso.map(|u| ("Uso", por_cento(u))));
    dados.extend(g.fan.map(|f| ("Fans", if f <= 0.0 { "paradas".into() } else { por_cento(f) })));
    dados.extend(g.potencia_w.map(|w| ("Consumo", format!("{w:.0} W"))));
    grade_de_dados(ui, &dados);
    if let (Some(u), Some(t)) = (g.vram_usada_mb, g.vram_total_mb.filter(|t| *t > 0)) {
        medidor(ui, "Memória de vídeo", &format!("{} de {} GB", gb(u as u64), gb(t as u64)), Some(u as f32 / t as f32));
    }
}

#[cfg(test)]
mod testes {
    #[test]
    fn passo_do_teclado_sempre_anda() {
        for antes in 5..50u8 {
            let v = ((antes - 5) as f32 / 45.0 * 100.0).round() / 100.0 + 0.01;
            assert!(super::inteiro(v, antes, 5, 50) > antes, "{antes}");
        }
        assert_eq!((super::inteiro(0.0, 6, 5, 50), super::inteiro(1.0, 49, 5, 50)), (5, 50));
    }

    #[test]
    fn metricas_ja_sao_porcentagem() {
        assert_eq!((super::por_cento(5.23), super::por_cento(100.0), super::por_cento(523.0)), ("5%".into(), "100%".into(), "100%".into()));
    }

    #[test]
    fn gigabytes_com_virgula() {
        assert_eq!(super::gb(32_768), "32,0");
        assert_eq!(super::gb(12_480), "12,2");
    }
}
