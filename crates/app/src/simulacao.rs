//! Servico de mentira, em memoria, para o modo `--previa`. Mesmo formato do PC de referencia; nao toca em hardware.
use crate::comunicacao::Servico;
use crate::modelo::{aplicar, linha_de_leds};
use matiz_nucleo::atualizacao::{Atualizacao, ModoAtualizacao};
use matiz_nucleo::montagem;
use matiz_nucleo::*;
use std::io;
use std::time::{Duration, Instant};

/// Situacoes que a interface precisa mostrar bem e que nao acontecem sozinhas na previa.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cena {
    #[default]
    Normal,
    Conflito,
    /// Nenhum dispositivo encontrado.
    Vazio,
    /// O servico nao existe.
    SemServico,
    /// Variacoes das baterias.
    Carregando,
    Fraca,
    Completa,
    Desligado,
    /// Um jogo em tela cheia.
    Jogo,
    JogoMaximo,
    /// PC recem-instalado: nada configurado, o assistente abre sozinho.
    PrimeiroUso,
    /// O mesmo PC, com o assistente ja dispensado: ha o que conferir.
    Verificar,
    /// Placa de video de um modelo nunca conferido.
    NaoTestado,
    /// Um WLED e uma fita serial cadastrados.
    Wled,
    /// Janela de relato aberta.
    Relato,
    /// A telinha segue ate o fim: baixa, instala e "reabre".
    Atualizar,
    /// Para na busca, no download ou na instalacao.
    BuscaLenta,
    Baixando,
    Instalando,
    AtualizacaoFalhou,
    /// Ha um jogo aberto: o servico recusa.
    AtualizacaoRecusada,
    /// O usuario so quer ser avisado: a seta aparece na barra de titulo depois de uns segundos.
    Seta,
}

impl Cena {
    pub fn de_nome(nome: &str) -> Self {
        match nome {
            "conflito" => Cena::Conflito,
            "vazio" => Cena::Vazio,
            "sem-servico" => Cena::SemServico,
            "carregando" => Cena::Carregando,
            "fraca" => Cena::Fraca,
            "completa" => Cena::Completa,
            "desligado" => Cena::Desligado,
            "jogo" => Cena::Jogo,
            "jogo-maximo" => Cena::JogoMaximo,
            "primeiro-uso" => Cena::PrimeiroUso,
            "verificar" => Cena::Verificar,
            "nao-testado" => Cena::NaoTestado,
            "wled" => Cena::Wled,
            "relato" => Cena::Relato,
            "atualizar" => Cena::Atualizar,
            "busca-lenta" => Cena::BuscaLenta,
            "baixando" => Cena::Baixando,
            "instalando" => Cena::Instalando,
            "atualizacao-falhou" => Cena::AtualizacaoFalhou,
            "atualizacao-recusada" => Cena::AtualizacaoRecusada,
            "seta" => Cena::Seta,
            _ => Cena::Normal,
        }
    }
}

fn baterias(cena: Cena) -> Vec<Bateria> {
    use EstadoBateria::*;
    let (mouse, headset) = match cena {
        Cena::Vazio => return Vec::new(),
        Cena::Carregando => ((42, Carregando, 4), (97, Carregando, 4)),
        Cena::Fraca => ((20, Descarregando, 12), (8, Descarregando, 40)),
        // Termina de carregar na segunda consulta, para o aviso aparecer na bandeja.
        Cena::Completa => ((99, Carregando, 3), (99, Carregando, 3)),
        Cena::Desligado => ((71, SemResposta, 5 * 3600), (60, SemResposta, 26 * 60)),
        _ => ((89, Descarregando, 12), (60, Carregando, 40)),
    };
    let nova = |id: &str, nome: &str, tipo, (nivel, estado, idade): (u8, EstadoBateria, u32)| Bateria { id: id.into(), nome: nome.into(), tipo, nivel: Some(nivel), estado, idade_s: Some(idade) };
    vec![nova("simulado:mouse", "PRO X 2", TipoDispositivo::Mouse, mouse), nova("simulado:headset", "MCHOSE V9 PRO", TipoDispositivo::Headset, headset)]
}

pub struct Simulacao {
    estado: Estado,
    inicio: Instant,
    cena: Cena,
    consultas: u32,
    em_jogo: bool,
    cadastrados: u32,
    /// Quando "comecou" a baixar.
    baixando: Option<Instant>,
}

const VERSAO_NOVA: &str = "1.5.1";
const TAMANHO: u64 = 13_631_488;

fn disponivel() -> Atualizacao {
    let novidades = ["As fans voltam a animar depois da suspensão.", "Novo efeito Maré nas fitas de LED.", "O menu da bandeja abre mais rápido."].map(String::from).to_vec();
    Atualizacao::Disponivel { versao: VERSAO_NOVA.into(), novidades }
}

impl Simulacao {
    pub fn nova(cena: Cena) -> Self {
        let mut estado = estado_inicial();
        match cena {
            Cena::Conflito => {
                estado.conflitos = vec!["SignalRgb.exe".into()];
                estado.dispositivos.iter_mut().for_each(|d| d.situacao = Situacao::Pausado);
            }
            Cena::Vazio => {
                estado.dispositivos.clear();
                estado.avisos = vec!["PawnIO não encontrado: memórias RAM indisponíveis.".into()];
            }
            Cena::PrimeiroUso | Cena::Verificar => {
                estado.config.assistente_visto = cena == Cena::Verificar;
                if cena == Cena::Verificar {
                    estado.dispositivos.retain(|d| d.info.tipo != TipoDispositivo::Memoria);
                    estado.avisos = vec!["Memórias RAM: o driver PawnIO não está instalado".into()];
                }
                let placa = &mut estado.dispositivos[0];
                placa.info.zonas[..2].iter_mut().for_each(|z| z.leds = linha_de_leds(60));
                placa.estatisticas.push(Estatistica::nova("LEDs na BIOS", if cena == Cena::Verificar { "desligados" } else { "ligados" }));
                if let Some(c) = estado.config.dispositivos.get_mut(&placa.info.id) {
                    c.zonas.clear();
                }
            }
            Cena::NaoTestado => {
                let d = &mut estado.dispositivos[1];
                (d.info.nome, d.info.modelo) = ("MSI RTX 4070 Gaming X".into(), "RTX 4070".into());
                (d.info.capacidades.testado, d.info.capacidades.exige_confirmacao) = (false, true);
                d.situacao = Situacao::AguardandoConfirmacao;
            }
            Cena::Wled => {
                let anel = Montagem { peca: TipoPeca::Outro, forma: Forma::Anel, leds_por_peca: 24, ..Default::default() };
                let fita = Montagem { leds_por_peca: 120, ..Default::default() };
                let novos = [
                    DispositivoManual { chave: String::new(), nome: "Luminária da mesa".into(), tipo: TipoDispositivo::Outro, ligacao: Ligacao::Wled { endereco: [192, 168, 0, 50].into() }, montagem: anel },
                    DispositivoManual { chave: String::new(), nome: "Fita do monitor".into(), tipo: TipoDispositivo::Fita, ligacao: Ligacao::Serial { porta: "COM3".into(), velocidade: 115_200 }, montagem: fita },
                ];
                for (k, m) in novos.into_iter().enumerate() {
                    cadastrar(&mut estado, DispositivoManual { chave: format!("sim{k}"), ..m });
                }
            }
            Cena::BuscaLenta => estado.atualizacao = Atualizacao::Desconhecida,
            Cena::Atualizar | Cena::Baixando | Cena::Instalando | Cena::AtualizacaoFalhou | Cena::AtualizacaoRecusada => estado.atualizacao = disponivel(),
            Cena::Seta => estado.config.preferencias.atualizacoes = ModoAtualizacao::Avisar,
            Cena::JogoMaximo => estado.config.preferencias.alivio_jogo = AlivioJogo::Maximo,
            _ => {}
        }
        estado.baterias = baterias(cena);
        Self { estado, inicio: Instant::now(), cena, consultas: 0, em_jogo: matches!(cena, Cena::Jogo | Cena::JogoMaximo), cadastrados: 0, baixando: matches!(cena, Cena::Baixando | Cena::Instalando).then(Instant::now) }
    }

    /// Como o servico conta a propria historia, acelerada.
    fn avancar_atualizacao(&mut self) {
        let desde = self.inicio.elapsed();
        if self.cena == Cena::Seta && self.estado.atualizacao == Atualizacao::EmDia && desde > Duration::from_secs(2) {
            self.estado.atualizacao = disponivel();
        }
        let Some(t) = self.baixando.map(|b| b.elapsed().as_secs_f32()) else { return };
        let versao = VERSAO_NOVA.to_string();
        let parte = if self.cena == Cena::Baixando { 0.42 } else { t / 4.0 };
        self.estado.atualizacao = if self.cena == Cena::AtualizacaoFalhou && parte > 0.5 {
            self.baixando = None;
            Atualizacao::Falhou { texto: "O download parou no meio. Confira a internet e tente de novo.".into(), versao: Some(versao) }
        } else if parte < 1.0 && self.cena != Cena::Instalando {
            Atualizacao::Baixando { versao, recebidos: (TAMANHO as f32 * parte) as u64, total: TAMANHO }
        } else if t < 8.0 || self.cena == Cena::Instalando {
            Atualizacao::Instalando { versao }
        } else {
            self.baixando = None;
            Atualizacao::EmDia
        };
    }
}

/// Cria ou refaz o dispositivo de um cadastro, como o servico faria.
fn cadastrar(estado: &mut Estado, m: DispositivoManual) {
    let (conexao, fps_max) = match &m.ligacao {
        Ligacao::Wled { .. } => ("WLED", 30),
        Ligacao::Serial { velocidade, .. } => ("Serial", (velocidade / 10 / (u32::from(m.montagem.total()) * 3 + 6)).clamp(1, 60) as u8),
    };
    let leds = montagem::desenhar(&m.montagem).into_iter().enumerate().map(|(i, (x, y))| Led { nome: format!("LED {}", i + 1), x, y }).collect();
    let id = crate::modelo::id_manual(&m.chave);
    let (mut info, estatisticas) = novo((&id, &m.nome, "", "", m.tipo, conexao), vec![Zona { id: "leds".into(), nome: "LEDs".into(), leds, ..Default::default() }], Capacidades { fps_max, testado: true, ..Default::default() });
    info.firmware = None;
    let novo = EstadoDispositivo { info, situacao: Situacao::Funcionando, usando_firmware: false, estatisticas };
    match estado.dispositivos.iter_mut().find(|d| d.info.id == id) {
        Some(d) => *d = novo,
        None => estado.dispositivos.push(novo),
    }
    estado.config.dispositivos.entry(id).or_insert_with(|| ConfigDispositivo { posicao: Posicao { x: 0.6, y: 0.06, largura: 0.12, altura: 0.12 }, ..Default::default() });
    match estado.config.manuais.iter_mut().find(|a| a.chave == m.chave) {
        Some(a) => *a = m,
        None => estado.config.manuais.push(m),
    }
}

fn inventario(estado: &Estado, cena: Cena) -> Vec<Encontrado> {
    let dele = |d: &EstadoDispositivo| Encontrado {
        nome: d.info.nome.clone(),
        fabricante: d.info.fabricante.clone(),
        tipo: d.info.tipo,
        conexao: d.info.conexao.clone(),
        tecnico: format!("{}, simulado", d.info.modelo),
        suporte: if d.situacao == Situacao::AguardandoConfirmacao { Suporte::AguardandoConfirmacao } else { Suporte::Controlado },
    };
    let sem = |nome: &str, fabricante: &str, tipo, tecnico: &str, motivo: &str| Encontrado { nome: nome.into(), fabricante: fabricante.into(), tipo, conexao: "USB".into(), tecnico: tecnico.into(), suporte: Suporte::SemSuporte(motivo.into()) };
    let mut v: Vec<Encontrado> = estado.dispositivos.iter().map(dele).collect();
    if matches!(cena, Cena::PrimeiroUso | Cena::Verificar | Cena::NaoTestado | Cena::Wled | Cena::Relato) {
        v.push(sem("K70 RGB MK.2", "Corsair", TipoDispositivo::Teclado, "USB 1B1C:1B55, página FF42", "O Matiz ainda não sabe falar com este modelo."));
        v.push(sem("Hub de fans L-Connect", "Lian Li", TipoDispositivo::Outro, "USB 0CF2:A102, página FF72", "Reconhecido, mas ainda sem driver no Matiz."));
    }
    v
}

impl Servico for Simulacao {
    fn pedir(&mut self, pedido: &Pedido) -> io::Result<Resposta> {
        if matches!(pedido, Pedido::Estado | Pedido::Baterias) {
            self.avancar_atualizacao();
            self.consultas += 1;
            if self.cena == Cena::Completa && self.consultas == 2 {
                for b in &mut self.estado.baterias {
                    (b.nivel, b.estado) = (Some(100), EstadoBateria::Completa);
                }
            }
        }
        match pedido {
            Pedido::Baterias => Ok(Resposta::Baterias { lista: self.estado.baterias.clone(), preferencias: self.estado.config.preferencias.clone(), ligado: self.estado.config.ligado, atualizacao: self.estado.atualizacao.clone() }),
            Pedido::Estado => {
                let t = self.inicio.elapsed().as_secs_f64();
                self.estado.relogio = t;
                self.estado.modo_jogo_ativo = match self.estado.config.preferencias.modo_jogo {
                    ModoJogo::Desligado => false,
                    ModoJogo::Automatico => self.em_jogo,
                    ModoJogo::Sempre => true,
                };
                self.estado.sistema.uso_cpu = Some(7.0 + 4.0 * (t / 3.0).sin() as f32);
                if let Some(g) = self.estado.sistema.gpus.first_mut() {
                    g.temperatura_c = Some((46.0 + 3.0 * (t / 9.0).sin() as f32).round());
                }
                Ok(Resposta::Estado(Box::new(self.estado.clone())))
            }
            Pedido::EmJogo(v) => {
                self.em_jogo = *v;
                Ok(Resposta::Ok)
            }
            Pedido::GravarInicializacao { .. } => {
                std::thread::sleep(Duration::from_millis(400));
                Ok(Resposta::Ok)
            }
            Pedido::InstalarAtualizacao if self.cena == Cena::AtualizacaoRecusada => Ok(Resposta::Erro("Há um jogo aberto. Feche o jogo e tente de novo.".into())),
            Pedido::InstalarAtualizacao => {
                self.baixando = Some(Instant::now());
                Ok(Resposta::Ok)
            }
            Pedido::ProcurarAtualizacao => {
                self.estado.atualizacao = if self.cena == Cena::BuscaLenta { Atualizacao::Procurando } else { Atualizacao::EmDia };
                Ok(Resposta::Ok)
            }
            Pedido::Inventario => Ok(Resposta::Inventario(inventario(&self.estado, self.cena))),
            Pedido::PortasSeriais => Ok(Resposta::PortasSeriais(vec!["COM3".into(), "COM5".into()])),
            Pedido::SalvarManual(m) => {
                if let Err(e) = m.ligacao.valida() {
                    return Ok(Resposta::Erro(e));
                }
                let mut m = m.clone();
                if m.chave.is_empty() {
                    self.cadastrados += 1;
                    m.chave = format!("novo{}", self.cadastrados);
                }
                cadastrar(&mut self.estado, m);
                Ok(Resposta::Ok)
            }
            outro => {
                aplicar(&mut self.estado, outro);
                Ok(Resposta::Ok)
            }
        }
    }
}

/// Efeitos que o chip da placa MSI executa.
const PLACA: [TipoEfeito; 13] = {
    use TipoEfeito::*;
    [Fixo, Respiracao, Relampago, Cometa, RodaCores, Batimento, CicloCores, OndaCores, Perseguicao, OndaArcoIris, Varredura, Empilhar, Fogo]
};

/// Efeitos que a faixa superior do AULA executa sozinha.
const FAIXA: [TipoEfeito; 5] = [TipoEfeito::Fixo, TipoEfeito::OndaArcoIris, TipoEfeito::CicloCores, TipoEfeito::Respiracao, TipoEfeito::Varredura];

fn zona(id: &str, nome: &str, leds: u16, redimensionavel: Option<(u16, u16)>) -> Zona {
    Zona { id: id.into(), nome: nome.into(), leds: linha_de_leds(leds), redimensionavel, ..Default::default() }
}

pub fn estado_inicial() -> Estado {
    let comum = Capacidades { fps_max: 30, grava_inicializacao: true, testado: true, ..Default::default() };
    let teclas = (0..5).flat_map(|l| (0..15).map(move |c| Led { nome: format!("Tecla {}", l * 15 + c + 1), x: c as f32 / 14.0, y: l as f32 / 4.0 })).take(68).collect();
    let placa = Capacidades {
        evita_quadro_a_quadro: true,
        efeitos_firmware: PLACA.to_vec(),
        ..comum.clone()
    };
    let faixas = Some((1, 200));
    let linhas: Vec<(InfoDispositivo, Vec<Estatistica>)> = vec![
        novo(
            ("simulado:placa", "MSI PRO B650M-P", "MSI", "PRO B650M-P (MS-7E27)", TipoDispositivo::PlacaMae, "USB"),
            vec![zona("jrainbow1", "Fans e fitas (JRAINBOW1)", 1, faixas), zona("jrainbow2", "JRAINBOW2", 16, faixas), zona("jrgb1", "Fita 12 V (JRGB1)", 1, None), zona("jrgb2", "Fita 12 V (JRGB2)", 1, None)],
            placa,
        ),
        novo(("simulado:gpu", "MSI RTX 5070 Ti Gaming Trio", "MSI", "RTX 5070 Ti", TipoDispositivo::PlacaVideo, "I2C da GPU"), vec![zona("logo", "Logo", 3, None), zona("fans", "Faixa dos fans", 3, None)], comum.clone()),
        novo(("simulado:ram0", "XPG Lancer RGB (A2)", "ADATA", "AX5U6000C3016G", TipoDispositivo::Memoria, "SMBus"), vec![zona("pente", "Pente", 8, None)], Capacidades { fps_max: 12, envio_custoso: true, ..comum.clone() }),
        novo(("simulado:ram1", "XPG Lancer RGB (B2)", "ADATA", "AX5U6000C3016G", TipoDispositivo::Memoria, "SMBus"), vec![zona("pente", "Pente", 8, None)], Capacidades { fps_max: 12, envio_custoso: true, testado: false, ..comum.clone() }),
        novo(
            ("simulado:teclado", "AULA Hero 68 HE", "AULA", "HERO 68 HE", TipoDispositivo::Teclado, "USB"),
            vec![Zona { id: "teclas".into(), nome: "Teclas".into(), leds: teclas, redimensionavel: None, ..Default::default() }, Zona { efeitos_firmware: FAIXA.to_vec(), ..zona("faixa", "Faixa superior", 1, None) }],
            comum,
        ),
    ];
    let dispositivos: Vec<EstadoDispositivo> = linhas
        .into_iter()
        .map(|(info, estatisticas)| EstadoDispositivo { usando_firmware: info.capacidades.evita_quadro_a_quadro, info, situacao: Situacao::Funcionando, estatisticas })
        .collect();
    let mut config = Config {
        global: Iluminacao { efeito: TipoEfeito::OndaCores, cores: vec![Cor::nova(0, 190, 255), Cor::nova(20, 60, 255), Cor::nova(0, 255, 170)], velocidade: 0.4, ..Iluminacao::default() },
        assistente_visto: true,
        presets: vec![Preset { nome: "Madrugada".into(), iluminacao: Iluminacao { brilho: 0.35, ..Iluminacao::fixa(Cor::nova(255, 90, 20)) } }],
        ..Default::default()
    };
    for (i, d) in dispositivos.iter().enumerate() {
        let iguais = dispositivos[..i].iter().filter(|o| o.info.tipo == d.info.tipo).count();
        let posicao = posicao_padrao(d.info.tipo, iguais);
        config.dispositivos.insert(d.info.id.clone(), ConfigDispositivo { posicao, quadro_a_quadro: d.info.capacidades.evita_quadro_a_quadro, ..Default::default() });
    }
    // Como o PC de referencia ficou: uma fan em anel na segunda saida e nada na primeira.
    if let Some(c) = config.dispositivos.get_mut("simulado:placa") {
        let anel = Montagem { peca: TipoPeca::Fan, forma: Forma::Anel, leds_por_peca: 16, ..Default::default() };
        c.zonas.insert("jrainbow1".into(), ConfigZona { vazia: true, ..Default::default() });
        c.zonas.insert("jrainbow2".into(), ConfigZona { leds: Some(16), montagem: Some(anel), ..Default::default() });
    }
    Estado {
        versao: VERSAO.into(),
        config,
        dispositivos,
        conflitos: Vec::new(),
        avisos: Vec::new(),
        sistema: ResumoSistema {
            placa_mae: "MSI PRO B650M-P (MS-7E27)".into(),
            bios: "1.L0".into(),
            cpu: "AMD Ryzen 7 9800X3D 8-Core Processor".into(),
            uso_cpu: Some(7.0),
            ram_usada_mb: 12_480,
            ram_total_mb: 32_768,
            gpus: vec![MetricasGpu {
                nome: "NVIDIA GeForce RTX 5070 Ti".into(),
                temperatura_c: Some(46.0),
                uso: Some(4.0),
                fan: Some(0.0),
                potencia_w: Some(31.0),
                vram_usada_mb: Some(1430),
                vram_total_mb: Some(16_303),
            }],
        },
        baterias: baterias(Cena::Normal),
        relogio: 0.0,
        modo_jogo_ativo: false,
        atualizacao: Atualizacao::EmDia,
        simulado: true,
    }
}

/// As mesmas posicoes que o servico da a um dispositivo novo.
fn posicao_padrao(tipo: TipoDispositivo, indice: usize) -> Posicao {
    let (x, y, largura, altura) = match tipo {
        TipoDispositivo::PlacaMae => (0.02, 0.06, 0.18, 0.88),
        TipoDispositivo::Memoria => (0.24 + 0.16 * indice as f32, 0.06, 0.15, 0.12),
        TipoDispositivo::PlacaVideo => (0.24, 0.4, 0.31, 0.14),
        TipoDispositivo::Teclado => (0.6, 0.68, 0.26, 0.26),
        _ => (0.89, 0.74, 0.09, 0.2),
    };
    Posicao { x, y, largura, altura }
}

type Identidade<'a> = (&'a str, &'a str, &'a str, &'a str, TipoDispositivo, &'a str);

fn novo((id, nome, fabricante, modelo, tipo, conexao): Identidade, zonas: Vec<Zona>, capacidades: Capacidades) -> (InfoDispositivo, Vec<Estatistica>) {
    let estatisticas = vec![
        Estatistica::nova("Envios por segundo", if capacidades.evita_quadro_a_quadro { "0" } else { "24" }),
        Estatistica::nova("Latência média", "1,8 ms"),
        Estatistica::nova("Erros", "0"),
        Estatistica::nova("Modo", "simulado"),
    ];
    let info = InfoDispositivo {
        id: id.into(),
        nome: nome.into(),
        fabricante: fabricante.into(),
        modelo: modelo.into(),
        tipo,
        conexao: conexao.into(),
        firmware: Some("2.14".into()),
        zonas,
        capacidades,
    };
    (info, estatisticas)
}