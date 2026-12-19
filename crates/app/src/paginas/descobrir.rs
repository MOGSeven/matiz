//! "Descobrir o que esta ligado": acende cores nas saidas de LED e pergunta o que a pessoa ve. Nada muda na configuracao
//! ate a ultima pergunta de cada saida, e o teste termina sozinho quando esta tela deixa de ser desenhada.
use crate::app::Nucleo;
use crate::componentes::{self, cartao, contador, pilulas, resposta, secao, segmentos, Botao, Estilo};
use crate::contagem::{self, de_teste, Andamento, Contagem, Pintura, CORES};
use crate::icones::Icone;
use crate::verificacao::nome_da_saida;
use crate::{arte, tema};
use eframe::egui::{vec2, CornerRadius, Rect, Sense, Ui};
use matiz_nucleo::{Cor, EstadoDispositivo, Forma, Montagem, TipoPeca};
use std::time::{Duration, Instant};

/// Quanto cada saida fica acesa no rodizio.
const VEZ: Duration = Duration::from_millis(1800);

const PECAS: [(TipoPeca, &str); 6] = [
    (TipoPeca::Fan, "Fan"),
    (TipoPeca::Fita, "Fita de LED"),
    (TipoPeca::Bomba, "Bomba de water cooler"),
    (TipoPeca::Cooler, "Cooler do processador"),
    (TipoPeca::Barra, "Barra ou suporte"),
    (TipoPeca::Outro, "Outra coisa"),
];

#[derive(Clone, Debug, PartialEq)]
struct Saida {
    id: String,
    nome: String,
    /// Quantos LEDs cabem, quando a quantidade e livre. As fitas de 12 V tem uma cor so e nao se contam.
    max: Option<u16>,
    leds: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Repeticao {
    Uma,
    Iguais,
    Sequencia,
}

#[derive(Clone, PartialEq, Debug)]
enum Etapa {
    Convite,
    /// Cada saida acende a sua cor, uma de cada vez.
    Rodizio { vistas: [bool; CORES.len()], nenhuma: bool },
    NaoVistas { indices: Vec<usize>, vazias: Vec<bool> },
    Contar(Contagem),
    SemLuz,
    Numero(u16),
    Pecas,
    Ajuste,
    Fim,
}

pub struct Descoberta {
    pub id: String,
    saidas: Vec<Saida>,
    etapa: Etapa,
    anteriores: Vec<Etapa>,
    /// Saidas ainda por contar; a primeira e a atual.
    fila: Vec<usize>,
    montagem: Montagem,
    total: u16,
    repeticao: Repeticao,
    /// LED levado ao topo do anel.
    topo: u16,
    inicio: Instant,
    /// Uma frase por saida resolvida, para o resumo.
    feitas: Vec<(String, Option<Montagem>)>,
}

/// O que mostrar em uma zona agora.
#[derive(Clone, PartialEq, Debug)]
pub struct Teste {
    pub zona: String,
    pub leds: u16,
    pub cores: Vec<Cor>,
}

impl Descoberta {
    /// `zona`: so aquela saida. `None`: todas as do dispositivo, comecando por descobrir quais tem algo.
    pub fn nova(d: &EstadoDispositivo, zona: Option<&str>) -> Option<Self> {
        let mut saidas: Vec<Saida> = d.info.zonas.iter().filter(|z| zona.map_or(z.redimensionavel.is_some() || z.id.starts_with("jrgb"), |q| z.id == q)).map(|z| Saida { id: z.id.clone(), nome: nome_da_saida(&z.nome).into(), max: z.redimensionavel.map(|r| r.1), leds: z.leds.len() as u16 }).collect();
        saidas.retain(|s| zona.is_none() || s.max.is_some());
        // Uma cor por saida; nenhuma placa conhecida passa disso nas enderecaveis.
        saidas.truncate(CORES.len());
        let fila = if saidas.len() == 1 { vec![0] } else { Vec::new() };
        saidas.iter().any(|s| s.max.is_some()).then(|| Self {
            id: d.info.id.clone(),
            saidas,
            etapa: Etapa::Convite,
            anteriores: Vec::new(),
            fila,
            montagem: Montagem::default(),
            total: 0,
            repeticao: Repeticao::Uma,
            topo: 0,
            inicio: Instant::now(),
            feitas: Vec::new(),
        })
    }

    fn atual(&self) -> Option<&Saida> {
        self.saidas.get(*self.fila.first()?)
    }

    fn ir(&mut self, etapa: Etapa) {
        let antes = std::mem::replace(&mut self.etapa, etapa);
        self.anteriores.push(antes);
        self.inicio = Instant::now();
    }

    /// Falso quando ja esta no comeco.
    pub fn voltar(&mut self) -> bool {
        if let Etapa::Contar(c) = &mut self.etapa {
            if c.voltar() {
                return true;
            }
        }
        match self.anteriores.pop() {
            Some(e) => {
                self.etapa = e;
                self.inicio = Instant::now();
                true
            }
            None => false,
        }
    }

    pub fn terminou(&self) -> bool {
        self.etapa == Etapa::Fim
    }

    fn vez(&self) -> usize {
        (self.inicio.elapsed().as_millis() / VEZ.as_millis()) as usize % self.saidas.len().max(1)
    }

    /// O que as luzes devem mostrar nesta etapa.
    pub fn teste(&self) -> Option<Teste> {
        let s = self.atual();
        let em = |s: &Saida, leds: u16, cores: Vec<Cor>| Some(Teste { zona: s.id.clone(), leds, cores });
        match &self.etapa {
            Etapa::Rodizio { .. } => {
                let k = self.vez();
                let s = self.saidas.get(k)?;
                let leds = s.max.unwrap_or(s.leds).max(1);
                em(s, leds, vec![de_teste(k); leds.into()])
            }
            Etapa::Contar(c) => {
                let (s, max) = (s?, s?.max?);
                let mut cores = c.pintura().leds();
                cores.truncate(max.into());
                em(s, max, cores)
            }
            Etapa::Pecas => em(s?, self.total, self.cores_das_pecas()),
            Etapa::Ajuste => em(s?, self.montagem.total(), self.cores_do_ajuste()),
            _ => None,
        }
    }

    /// Uma cor por peca em sequencia; nos outros casos, metade e metade, para mostrar se o hub repete o sinal.
    fn cores_das_pecas(&self) -> Vec<Cor> {
        let n = usize::from(self.total.max(1));
        let parte = if self.repeticao == Repeticao::Sequencia { usize::from(self.montagem.leds_por_peca.max(1)) } else { n.div_ceil(2) };
        (0..n).map(|i| de_teste(i / parte)).collect()
    }

    /// Dois LEDs por peca: vermelho no que deve ficar no topo (ou na ponta) e azul no que diz o sentido.
    fn cores_do_ajuste(&self) -> Vec<Cor> {
        let n = self.montagem.leds_por_peca.max(1);
        let (a, b) = match self.montagem.forma {
            Forma::Anel => (self.topo, contagem::um_quarto_depois(self.topo, n)),
            Forma::Linha => (0, n - 1),
            Forma::Matriz { colunas } => (0, u16::from(colunas).min(n) - 1),
        };
        (0..self.montagem.total())
            .map(|i| match i % n {
                i if i == a => CORES[0].1,
                i if i == b => CORES[1].1,
                _ => Cor::PRETO,
            })
            .collect()
    }

    /// Quem tem LEDs o bastante para a posicao e o sentido fazerem diferenca.
    fn precisa_de_ajuste(&self) -> bool {
        self.montagem.leds_por_peca >= 3
    }

    fn proxima_saida(&mut self) {
        self.anteriores.clear();
        self.etapa = match self.fila.first().and_then(|k| self.saidas.get(*k)).and_then(|s| s.max) {
            Some(max) => Etapa::Contar(Contagem::nova(max)),
            None => Etapa::Fim,
        };
        self.inicio = Instant::now();
    }

    fn contou(&mut self, n: u16) {
        self.total = n;
        self.repeticao = Repeticao::Uma;
        // Um anel de fan e o caso mais comum; poucas luzes ou muitas costumam ser uma fita.
        self.montagem = Montagem { leds_por_peca: n, quantidade: 1, ..Montagem::default() };
        self.escolher_peca(if (6..=48).contains(&n) { TipoPeca::Fan } else { TipoPeca::Fita });
        self.ir(Etapa::Pecas);
    }

    fn escolher_peca(&mut self, peca: TipoPeca) {
        self.montagem.peca = peca;
        self.montagem.forma = forma_comum(peca);
    }

    fn dividir(&mut self, quantidade: u8) {
        self.montagem.quantidade = quantidade.max(1);
        self.montagem.leds_por_peca = if self.repeticao == Repeticao::Sequencia { (self.total / u16::from(self.montagem.quantidade)).max(1) } else { self.total };
    }
}

pub fn forma_comum(peca: TipoPeca) -> Forma {
    match peca {
        TipoPeca::Fan | TipoPeca::Bomba | TipoPeca::Cooler => Forma::Anel,
        _ => Forma::Linha,
    }
}

pub fn nome_da_peca(p: TipoPeca) -> &'static str {
    PECAS.iter().find(|x| x.0 == p).map_or("Outra coisa", |x| x.1)
}

/// "Fan, anel de 16 LEDs", para resumos.
pub fn descrever(m: &Montagem) -> String {
    let forma = match m.forma {
        Forma::Anel => "anel",
        Forma::Linha => "linha",
        Forma::Matriz { .. } => "matriz",
    };
    let leds = if m.leds_por_peca == 1 { "1 LED".to_string() } else { format!("{} LEDs", m.leds_por_peca) };
    let base = format!("{}, {forma} de {leds}", nome_da_peca(m.peca));
    if m.quantidade > 1 { format!("{base}, {} em sequência", m.quantidade) } else { base }
}

fn gravar(n: &mut Nucleo, id: &str, zona: &str, montagem: Option<&Montagem>, vazia: bool) {
    let Some(mut cfg) = n.modelo.dispositivo(id) else { return };
    let z = cfg.zonas.entry(zona.to_owned()).or_default();
    z.vazia = vazia;
    z.montagem = montagem.cloned();
    if let Some(m) = montagem {
        z.leds = Some(m.total());
    }
    n.definir_dispositivo(id, cfg);
}

/// Texto do botao principal e se ele pode ser usado. `None`: as respostas na tela ja avancam.
pub fn principal(e: &Descoberta) -> Option<(&'static str, bool)> {
    match &e.etapa {
        Etapa::Convite => Some(("Começar", true)),
        Etapa::Rodizio { vistas, nenhuma } => Some(("Continuar", *nenhuma || vistas.contains(&true))),
        Etapa::NaoVistas { .. } | Etapa::Numero(_) => Some(("Continuar", true)),
        Etapa::Contar(_) | Etapa::SemLuz => None,
        Etapa::Pecas if e.precisa_de_ajuste() => Some(("Continuar", true)),
        Etapa::Pecas | Etapa::Ajuste => Some(("Salvar", true)),
        Etapa::Fim => Some(("Concluir", true)),
    }
}

pub fn avancar(e: &mut Descoberta, n: &mut Nucleo) {
    match e.etapa.clone() {
        Etapa::Convite if e.fila.is_empty() => e.ir(Etapa::Rodizio { vistas: Default::default(), nenhuma: false }),
        Etapa::Convite => {
            e.proxima_saida();
            e.anteriores.push(Etapa::Convite);
        }
        Etapa::Rodizio { vistas, .. } => {
            let (com_luz, sem_luz): (Vec<usize>, Vec<usize>) = (0..e.saidas.len()).partition(|k| vistas[*k]);
            for k in &com_luz {
                // Uma fita de 12 V tem uma cor so: ver a luz ja basta.
                if e.saidas[*k].max.is_none() {
                    gravar(n, &e.id, &e.saidas[*k].id, None, false);
                }
            }
            e.fila = com_luz.into_iter().filter(|k| e.saidas[*k].max.is_some()).collect();
            if sem_luz.is_empty() {
                let antes = e.etapa.clone();
                e.proxima_saida();
                e.anteriores.push(antes);
            } else {
                let vazias = vec![true; sem_luz.len()];
                e.ir(Etapa::NaoVistas { indices: sem_luz, vazias });
            }
        }
        Etapa::NaoVistas { indices, vazias } => {
            for (k, vazia) in indices.into_iter().zip(vazias) {
                if vazia {
                    gravar(n, &e.id, &e.saidas[k].id, None, true);
                    e.feitas.push((e.saidas[k].nome.clone(), None));
                }
            }
            e.proxima_saida();
        }
        Etapa::Numero(v) => e.contou(v),
        Etapa::Pecas if e.precisa_de_ajuste() => {
            e.topo = 0;
            e.montagem.invertida = false;
            e.ir(Etapa::Ajuste);
        }
        Etapa::Pecas | Etapa::Ajuste => {
            if e.montagem.forma == Forma::Anel {
                e.montagem.giro = contagem::giro_com_topo(e.topo, e.montagem.leds_por_peca, e.montagem.invertida);
            }
            e.montagem.normalizar();
            if let Some(s) = e.atual().cloned() {
                gravar(n, &e.id, &s.id, Some(&e.montagem), false);
                e.feitas.push((s.nome, Some(e.montagem.clone())));
            }
            if !e.fila.is_empty() {
                e.fila.remove(0);
            }
            e.proxima_saida();
        }
        Etapa::Contar(_) | Etapa::SemLuz | Etapa::Fim => {}
    }
}

pub fn titulo(e: &Descoberta) -> (String, String) {
    let nome = e.atual().map_or("", |s| s.nome.as_str());
    let (t, x) = match &e.etapa {
        Etapa::Convite if e.fila.is_empty() => ("O que está ligado na placa?".into(), "Fique de frente para o PC, com as fans e as fitas à vista. O Matiz acende cores e você diz o que vê."),
        Etapa::Convite => (format!("O que está ligado em {nome}?"), "Fique de frente para o PC, com as fans e as fitas à vista. O Matiz acende cores e você diz o que vê."),
        Etapa::Rodizio { .. } => ("Quais destas cores acenderam nas fans e fitas?".into(), "Cada saída da placa acende uma cor, uma de cada vez, e o ciclo se repete. Pode marcar mais de uma."),
        Etapa::NaoVistas { .. } => ("Estas saídas não acenderam nada".into(), "Se não há nada ligado nelas, marque como vazias: elas somem dos desenhos do PC."),
        Etapa::Contar(c) if c.pergunta() == 1 => (format!("Quais cores aparecem em {nome}?"), "Conte só as cores que você vê acesas. Se várias peças mostram a mesma coisa, olhe uma delas."),
        Etapa::Contar(_) => ("E agora, quais cores aparecem?".into(), "Desta vez acendem só os LEDs que faltam conferir; o resto fica apagado."),
        Etapa::SemLuz => (format!("Nada acendeu em {nome}"), "Pode ser uma saída sem nada ligado, ou um cabo solto."),
        Etapa::Numero(_) => ("Quantos LEDs há nesta saída?".into(), "Some os LEDs de todas as peças ligadas em sequência. Se um hub repete a mesma luz em todas, conte os de uma só."),
        Etapa::Pecas => (format!("{} em {nome}. O que é?", if e.total == 1 { "Achamos 1 LED".into() } else { format!("Achamos {} LEDs", e.total) }), "Isso dá ao efeito o formato certo."),
        Etapa::Ajuste => ("Último ajuste: a posição".into(), "Duas luzes estão acesas em cada peça, uma vermelha e uma azul. O desenho precisa ficar igual ao que você vê."),
        Etapa::Fim => ("Pronto".into(), "As luzes voltaram ao normal, agora com o formato certo."),
    };
    (t, x.into())
}

pub fn mostrar(ui: &mut Ui, n: &mut Nucleo, e: &mut Descoberta) {
    if let Some(t) = e.teste() {
        n.mostrar_teste(&e.id, t);
    }
    match e.etapa.clone() {
        Etapa::Convite => convite(ui),
        Etapa::Rodizio { mut vistas, mut nenhuma } => {
            let (vez, quantas) = (e.vez(), e.saidas.len());
            ui.ctx().request_repaint_after(Duration::from_millis(200));
            let largura = largura_das_respostas(ui, quantas + 1);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                for k in 0..quantas {
                    let mut nome = maiuscula(CORES[k].0);
                    if k == vez {
                        nome += ", acesa agora";
                    }
                    if resposta(ui, largura, &[CORES[k].1], &nome, Some(vistas[k])).clicked() {
                        vistas[k] = !vistas[k];
                        nenhuma = false;
                    }
                }
                if resposta(ui, largura, &[], "Nenhuma", Some(nenhuma)).clicked() {
                    nenhuma = !nenhuma;
                    vistas = Default::default();
                }
            });
            e.etapa = Etapa::Rodizio { vistas, nenhuma };
        }
        Etapa::NaoVistas { indices, mut vazias } => {
            cartao(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                for (j, k) in indices.iter().enumerate() {
                    if j > 0 {
                        componentes::divisoria(ui);
                    }
                    let nome = e.saidas[*k].nome.clone();
                    componentes::linha_de_ajuste(ui, &format!("Nada ligado em {nome}"), &format!("Cor do teste: {}.", CORES[*k].0), 38.0, |ui| {
                        componentes::alavanca(ui, &mut vazias[j], &format!("Nada ligado em {nome}"));
                    });
                }
            });
            ui.add_space(4.0);
            componentes::paragrafo(ui, "Se você ligar algo depois, é só voltar em Dispositivos, aba Zonas.", 12.5, tema::TEXTO_3);
            e.etapa = Etapa::NaoVistas { indices, vazias };
        }
        Etapa::Contar(c) => contar(ui, n, e, c),
        Etapa::SemLuz => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if Botao::novo("Marcar como vazia").estilo(Estilo::Principal).mostrar(ui).clicked() {
                    if let Some(s) = e.atual().cloned() {
                        gravar(n, &e.id, &s.id, None, true);
                        e.feitas.push((s.nome, None));
                        e.fila.remove(0);
                        e.proxima_saida();
                    }
                }
                if Botao::novo("Tentar de novo").icone(Icone::Atualizar).mostrar(ui).clicked() {
                    e.voltar();
                }
            });
        }
        Etapa::Numero(mut v) => {
            let max = e.atual().and_then(|s| s.max).unwrap_or(1);
            cartao(ui, |ui| contador(ui, "LEDs nesta saída", &mut v, (1, max), "Clique e digite, ou arraste"));
            e.etapa = Etapa::Numero(v);
        }
        Etapa::Pecas => pecas(ui, n, e),
        Etapa::Ajuste => ajuste(ui, n, e),
        Etapa::Fim => fim(ui, n, e),
    }
}

fn maiuscula(t: &str) -> String {
    let mut c = t.chars();
    c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn largura_das_respostas(ui: &Ui, quantas: usize) -> f32 {
    let colunas = quantas.min(if ui.available_width() >= 700.0 { 5 } else { 3 }) as f32;
    ((ui.available_width() - 10.0 * (colunas - 1.0)) / colunas).floor() - 0.5
}

fn convite(ui: &mut Ui) {
    cartao(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        for (k, (titulo, texto)) in [("Achar o que acende", "Cada saída mostra uma cor e você diz quais viu."), ("Contar os LEDs", "De uma a cinco perguntas de um clique. Se você já sabe o número, é só digitar."), ("Dizer o que é", "Fan, fita ou outra peça, e onde fica o topo.")].into_iter().enumerate() {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 14.0, tema::CONTROLE_ALTO);
                componentes::texto_central(ui.painter(), r, &(k + 1).to_string(), tema::forte(13.0), tema::TEXTO);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    componentes::rotulo(ui, titulo, tema::forte(13.5), tema::TEXTO);
                    componentes::paragrafo(ui, texto, 12.5, tema::TEXTO_2);
                });
            });
        }
    });
    ui.add_space(4.0);
    componentes::paragrafo(ui, "É só um teste de cores: nada fica gravado nas peças, e ao sair as luzes voltam ao que eram.", 12.5, tema::TEXTO_3);
}

fn texto_da_resposta(k: usize) -> String {
    let nomes: Vec<&str> = CORES[..k].iter().map(|c| c.0).collect();
    match nomes.as_slice() {
        [] => "Nenhuma".into(),
        [um] => format!("Só {um}"),
        _ if k == CORES.len() => "As quatro".into(),
        [inicio @ .., ultimo] => maiuscula(&format!("{} e {ultimo}", inicio.join(", "))),
    }
}

fn contar(ui: &mut Ui, n: &mut Nucleo, e: &mut Descoberta, mut c: Contagem) {
    let Pintura { cores, .. } = c.pintura();
    let largura = largura_das_respostas(ui, cores + 1);
    let mut vistas = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        for k in (1..=cores).chain([0]) {
            let amostras: Vec<Cor> = CORES[..k].iter().map(|c| c.1).collect();
            if resposta(ui, largura, &amostras, &texto_da_resposta(k), None).clicked() {
                vistas = Some(k);
            }
        }
    });
    ui.add_space(8.0);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), eframe::egui::Layout::left_to_right(eframe::egui::Align::Center), |ui| {
        componentes::rotulo_curto(ui, &format!("Pergunta {}", c.pergunta()), tema::TEXTO_3);
        if Botao::novo("Já sei o número").estilo(Estilo::Discreto).mostrar(ui).clicked() {
            let v = e.atual().map_or(1, |s| s.leds.max(1));
            e.ir(Etapa::Numero(v));
        }
    });
    let Some(vistas) = vistas else { return };
    match c.responder(vistas) {
        Andamento::Continua => e.etapa = Etapa::Contar(c),
        Andamento::Achou(total) => e.contou(total),
        Andamento::Nada => e.ir(Etapa::SemLuz),
        Andamento::Incoerente => {
            e.etapa = Etapa::Contar(c);
            n.avisar("Essa resposta não combina com as anteriores. Vamos contar de novo.");
        }
    }
}

/// Formulario a esquerda e desenho a direita; em janela estreita, um embaixo do outro.
fn lado_a_lado(ui: &mut Ui, formulario: impl FnOnce(&mut Ui), desenho: impl FnOnce(&mut Ui, Rect)) {
    let total = ui.available_width();
    let lado = 230.0_f32.min(total * 0.36);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(total - lado - 16.0, 0.0), eframe::egui::Layout::top_down(eframe::egui::Align::Min), |ui| {
            ui.set_width(total - lado - 16.0);
            cartao(ui, formulario);
        });
        ui.add_space(6.0);
        let (r, _) = ui.allocate_exact_size(vec2(lado, lado), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(10), tema::POCO);
        desenho(ui, r.shrink(16.0));
    });
}

fn pecas(ui: &mut Ui, n: &mut Nucleo, e: &mut Descoberta) {
    let cores = e.cores_das_pecas();
    let m = e.montagem.clone();
    lado_a_lado(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            let mut peca = e.montagem.peca;
            if pilulas(ui, "peca", &mut peca, &PECAS) {
                e.escolher_peca(peca);
            }
            componentes::divisoria(ui);
            editar_forma(ui, &mut e.montagem);
            componentes::divisoria(ui);
            secao(ui, "Quantas peças?");
            if e.total > 1 {
                componentes::paragrafo(ui, if e.repeticao == Repeticao::Sequencia { "Cada peça deve estar de uma cor só. Se não estiver, mude a quantidade." } else { "Agora, metade dos LEDs está vermelha e metade azul. Se cada peça mostra as duas metades, um hub repete o mesmo sinal para todas: escolha “Várias iguais”." }, 12.5, tema::TEXTO_2);
            }
            if pilulas(ui, "repeticao", &mut e.repeticao, &[(Repeticao::Uma, "Uma"), (Repeticao::Iguais, "Várias iguais"), (Repeticao::Sequencia, "Várias em sequência")]) {
                e.dividir(if e.repeticao == Repeticao::Sequencia { 2 } else { 1 });
            }
            if e.repeticao == Repeticao::Sequencia {
                let mut q = u16::from(e.montagem.quantidade);
                if contador(ui, "Peças em sequência", &mut q, (2, e.total.clamp(2, Montagem::MAX_PECAS.into())), "") {
                    e.dividir(q as u8);
                }
                if e.montagem.total() != e.total {
                    componentes::nota(ui, Icone::Info, tema::AVISO, &format!("{} LEDs não se dividem por {} peças. Confira a quantidade ou volte e conte de novo.", e.total, e.montagem.quantidade));
                }
            }
        },
        |ui, r| arte::montagem(ui.painter(), &n.luz, r, &m, &cores),
    );
}

/// Formato e, na matriz, as colunas.
fn editar_forma(ui: &mut Ui, m: &mut Montagem) {
    #[derive(Clone, Copy, PartialEq)]
    enum F {
        Anel,
        Linha,
        Matriz,
    }
    let mut f = match m.forma {
        Forma::Anel => F::Anel,
        Forma::Linha => F::Linha,
        Forma::Matriz { .. } => F::Matriz,
    };
    if segmentos(ui, "forma", &mut f, &[(F::Anel, "Anel"), (F::Linha, "Linha"), (F::Matriz, "Matriz")]) {
        m.forma = match f {
            F::Anel => Forma::Anel,
            F::Linha => Forma::Linha,
            F::Matriz => Forma::Matriz { colunas: f32::from(m.leds_por_peca).sqrt().ceil() as u8 },
        };
    }
    if let Forma::Matriz { colunas } = &mut m.forma {
        let mut c = u16::from(*colunas);
        if contador(ui, "LEDs por linha", &mut c, (1, m.leds_por_peca.clamp(1, 255)), "") {
            *colunas = c as u8;
        }
    }
}

fn ajuste(ui: &mut Ui, n: &mut Nucleo, e: &mut Descoberta) {
    let cores = e.cores_do_ajuste();
    let anel = e.montagem.forma == Forma::Anel;
    if anel {
        e.montagem.giro = contagem::giro_com_topo(e.topo, e.montagem.leds_por_peca, e.montagem.invertida);
    }
    let m = e.montagem.clone();
    lado_a_lado(
        ui,
        |ui| {
            ui.spacing_mut().item_spacing.y = 12.0;
            if anel {
                secao(ui, "1. Leve a luz vermelha para o topo");
                componentes::paragrafo(ui, "Clique até a luz vermelha ficar no ponto mais alto da peça.", 12.5, tema::TEXTO_2);
                let por_peca = e.montagem.leds_por_peca;
                let mut andar = |passo: u16| e.topo = (e.topo + passo) % por_peca;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if Botao::novo("Um LED para trás").icone(Icone::Desfazer).mostrar(ui).clicked() {
                        andar(por_peca - 1);
                    }
                    if Botao::novo("Um LED para a frente").icone(Icone::Refazer).mostrar(ui).clicked() {
                        andar(1);
                    }
                });
                componentes::divisoria(ui);
                secao(ui, "2. De que lado está a azul?");
                segmentos(ui, "sentido", &mut e.montagem.invertida, &[(true, "À esquerda"), (false, "À direita")]);
            } else {
                secao(ui, "De que lado está a luz vermelha?");
                componentes::paragrafo(ui, "Em uma peça de pé, a ponta de cima vale como esquerda.", 12.5, tema::TEXTO_2);
                segmentos(ui, "sentido", &mut e.montagem.invertida, &[(false, "À esquerda"), (true, "À direita")]);
            }
            componentes::divisoria(ui);
            componentes::paragrafo(ui, "Quando o desenho estiver igual à peça, salve. Na dúvida, salve assim mesmo: dá para refazer quando quiser.", 12.5, tema::TEXTO_3);
        },
        |ui, r| arte::montagem(ui.painter(), &n.luz, r, &m, &cores),
    );
}

fn fim(ui: &mut Ui, n: &mut Nucleo, e: &Descoberta) {
    if e.feitas.is_empty() {
        componentes::paragrafo(ui, "Nada foi mudado.", 13.5, tema::TEXTO_2);
        return;
    }
    cartao(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 14.0;
        for (k, (nome, m)) in e.feitas.iter().enumerate() {
            if k > 0 {
                componentes::divisoria(ui);
            }
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(64.0, 56.0), Sense::hover());
                if let Some(m) = m {
                    let cores: Vec<Cor> = (0..m.total()).map(|i| Cor::de_hsv(f32::from(i % m.leds_por_peca) / f32::from(m.leds_por_peca), 0.75, 1.0)).collect();
                    arte::montagem(ui.painter(), &n.luz, r, m, &cores);
                } else {
                    componentes::texto_central(ui.painter(), r, "vazia", tema::fonte(12.5), tema::TEXTO_3);
                }
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.add_space(8.0);
                    componentes::rotulo(ui, nome, tema::forte(14.0), tema::TEXTO);
                    componentes::rotulo(ui, &m.as_ref().map_or("Nada ligado".into(), descrever), tema::fonte(12.5), tema::TEXTO_2);
                });
            });
        }
    });
}

/// Todos os campos de uma montagem, para quem ja sabe o que tem.
pub fn editar_montagem(ui: &mut Ui, m: &mut Montagem, max: u16) -> bool {
    let antes = m.clone();
    ui.spacing_mut().item_spacing.y = 10.0;
    let mut peca = m.peca;
    if pilulas(ui, "peca", &mut peca, &PECAS) {
        (m.peca, m.forma) = (peca, forma_comum(peca));
    }
    editar_forma(ui, m);
    contador(ui, "LEDs em cada peça", &mut m.leds_por_peca, (1, (max / u16::from(m.quantidade.max(1))).max(1)), "Clique e digite, ou arraste");
    let mut q = u16::from(m.quantidade);
    if contador(ui, "Peças em sequência", &mut q, (1, (max / m.leds_por_peca.max(1)).clamp(1, Montagem::MAX_PECAS.into())), "Se um hub repete a mesma luz em todas, deixe 1") {
        m.quantidade = q as u8;
    }
    if m.forma == Forma::Anel && m.leds_por_peca > 2 {
        let n = m.leds_por_peca;
        let mut topo = contagem::topo_do_giro(m.giro, n, m.invertida) + 1;
        let invertida = m.invertida;
        if contador(ui, "LED que fica no topo", &mut topo, (1, n), "") {
            m.giro = contagem::giro_com_topo(topo - 1, n, invertida);
        }
        if segmentos(ui, "sentido", &mut m.invertida, &[(false, "Sentido horário"), (true, "Anti-horário")]) {
            m.giro = contagem::giro_com_topo(topo - 1, n, m.invertida);
        }
    } else if m.leds_por_peca > 1 {
        segmentos(ui, "sentido", &mut m.invertida, &[(false, "Começa à esquerda"), (true, "Começa à direita")]);
    }
    *m != antes
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::simulacao::{estado_inicial, Cena, Simulacao};
    use crate::comunicacao::Servico;
    use matiz_nucleo::{Pedido, Resposta};

    fn placa() -> EstadoDispositivo {
        match Simulacao::nova(Cena::PrimeiroUso).pedir(&Pedido::Estado) {
            Ok(Resposta::Estado(e)) => e.dispositivos[0].clone(),
            _ => panic!("sem estado"),
        }
    }

    #[test]
    fn so_dispositivos_com_saida_livre_tem_o_que_descobrir() {
        let e = estado_inicial();
        assert!(Descoberta::nova(&e.dispositivos[0], None).is_some());
        assert!(Descoberta::nova(&e.dispositivos[1], None).is_none(), "placa de video tem LEDs fixos");
        assert!(Descoberta::nova(&e.dispositivos[0], Some("jrgb1")).is_none(), "12 V nao se conta");
        assert_eq!(Descoberta::nova(&e.dispositivos[0], Some("jrainbow2")).unwrap().saidas.len(), 1);
    }

    #[test]
    fn teste_so_existe_nas_etapas_que_perguntam() {
        let mut d = Descoberta::nova(&placa(), None).unwrap();
        assert_eq!(d.teste(), None, "o convite nao mexe nas luzes");
        d.ir(Etapa::Rodizio { vistas: Default::default(), nenhuma: false });
        let t = d.teste().unwrap();
        assert_eq!((t.zona.as_str(), t.leds, t.cores.len()), ("jrainbow1", 200, 200));
        assert!(t.cores.iter().all(|c| *c == de_teste(0)));
        d.inicio = Instant::now() - VEZ * 3;
        let t = d.teste().unwrap();
        assert_eq!((t.zona.as_str(), t.leds), ("jrgb2", 1), "cada saida tem a sua vez");
        d.etapa = Etapa::Fim;
        assert_eq!(d.teste(), None);
    }

    #[test]
    fn caminho_completo_de_uma_fan_de_16() {
        let mut d = Descoberta::nova(&placa(), Some("jrainbow2")).unwrap();
        d.proxima_saida();
        let Etapa::Contar(mut c) = d.etapa.clone() else { panic!() };
        for vistas in [2, 4] {
            assert_eq!(c.responder(vistas), Andamento::Continua);
        }
        assert_eq!(c.responder(2), Andamento::Achou(16));
        d.contou(16);
        assert_eq!((d.montagem.peca, d.montagem.forma), (TipoPeca::Fan, Forma::Anel));
        let t = d.teste().unwrap();
        assert_eq!((t.leds, t.cores[7], t.cores[8]), (16, de_teste(0), de_teste(1)), "metade e metade");
        d.repeticao = Repeticao::Sequencia;
        d.dividir(4);
        let t = d.teste().unwrap();
        assert_eq!([t.cores[0], t.cores[4], t.cores[8], t.cores[12]], [de_teste(0), de_teste(1), de_teste(2), de_teste(3)], "uma cor por peca");
        d.repeticao = Repeticao::Iguais;
        d.dividir(1);
        d.ir(Etapa::Ajuste);
        d.topo = 3;
        let t = d.teste().unwrap();
        let acesos: Vec<usize> = (0..16).filter(|i| t.cores[*i] != Cor::PRETO).collect();
        assert_eq!(acesos, [3, 7], "o do topo e um quarto de volta depois");
        assert!(d.voltar() && d.etapa == Etapa::Pecas);
    }

    #[test]
    fn divisao_que_nao_fecha_fica_visivel() {
        let mut d = Descoberta::nova(&placa(), Some("jrainbow2")).unwrap();
        d.contou(16);
        d.repeticao = Repeticao::Sequencia;
        d.dividir(3);
        assert_eq!((d.montagem.leds_por_peca, d.montagem.total()), (5, 15));
        assert_ne!(d.montagem.total(), d.total, "a tela avisa");
        d.dividir(16);
        assert_eq!(d.montagem.total(), 16);
    }

    #[test]
    fn respostas_falam_as_cores() {
        assert_eq!((0..=4).map(texto_da_resposta).collect::<Vec<_>>(), ["Nenhuma", "Só vermelho", "Vermelho e azul", "Vermelho, azul e verde", "As quatro"]);
    }
}
