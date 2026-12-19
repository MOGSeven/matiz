use crate::atualizacao::ModoAtualizacao;
use crate::{Cor, Forma, TipoDispositivo, TipoEfeito, TipoPeca};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Direcao {
    #[default]
    Direita,
    Esquerda,
    Cima,
    Baixo,
    /// Do centro para fora.
    Expandir,
    /// De fora para o centro.
    Contrair,
}

/// Um efeito com todos os seus ajustes. Os campos f32 vao de 0 a 1.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Iluminacao {
    pub efeito: TipoEfeito,
    /// 1 a 8 cores; efeitos que nao usam cor ignoram.
    pub cores: Vec<Cor>,
    pub velocidade: f32,
    pub brilho: f32,
    /// Largura da onda, da cauda ou densidade, conforme o efeito.
    pub tamanho: f32,
    pub direcao: Direcao,
    /// Efeitos empilhados por cima do principal, de baixo para cima. E o que o Estudio monta.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub camadas: Vec<Camada>,
}

/// Como uma camada se combina com o que esta embaixo dela.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Mistura {
    /// Cobre, conforme a opacidade.
    Normal,
    /// Soma as luzes; o preto da camada nao altera nada.
    #[default]
    Somar,
    /// Fica o mais claro de cada canal.
    Clarear,
    /// Multiplica: a camada colore e escurece o que esta embaixo.
    Multiplicar,
    /// O brilho da camada revela o que esta embaixo; onde ela e preta, apaga.
    Mascara,
}

/// Um efeito empilhado sobre outro. Os campos f32 vao de 0 a 1.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Camada {
    pub ativa: bool,
    pub efeito: TipoEfeito,
    pub cores: Vec<Cor>,
    pub velocidade: f32,
    pub tamanho: f32,
    pub direcao: Direcao,
    pub opacidade: f32,
    pub mistura: Mistura,
}

impl Default for Camada {
    fn default() -> Self {
        Self { ativa: true, efeito: TipoEfeito::Faiscas, cores: vec![Cor::BRANCO], velocidade: 0.5, tamanho: 0.5, direcao: Direcao::Direita, opacidade: 1.0, mistura: Mistura::Somar }
    }
}

impl Default for Iluminacao {
    fn default() -> Self {
        Self::fixa(Cor::nova(255, 0, 0))
    }
}

impl Iluminacao {
    pub const MAX_CORES: usize = 8;
    pub const MAX_CAMADAS: usize = 4;

    pub fn fixa(cor: Cor) -> Self {
        Self { efeito: TipoEfeito::Fixo, cores: vec![cor], velocidade: 0.5, brilho: 1.0, tamanho: 0.5, direcao: Direcao::Direita, camadas: Vec::new() }
    }

    /// Corrige valores fora de faixa; nada vindo do disco ou do pipe e usado sem passar aqui.
    pub fn normalizar(&mut self) {
        let f = |v: f32, padrao: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { padrao };
        self.velocidade = f(self.velocidade, 0.5);
        self.brilho = f(self.brilho, 1.0);
        self.tamanho = f(self.tamanho, 0.5);
        self.cores.truncate(Self::MAX_CORES);
        if self.cores.is_empty() {
            self.cores.push(Cor::nova(255, 0, 0));
        }
        self.camadas.truncate(Self::MAX_CAMADAS);
        for c in &mut self.camadas {
            c.velocidade = f(c.velocidade, 0.5);
            c.tamanho = f(c.tamanho, 0.5);
            c.opacidade = f(c.opacidade, 1.0);
            c.cores.truncate(Self::MAX_CORES);
            if c.cores.is_empty() {
                c.cores.push(Cor::BRANCO);
            }
        }
    }

    pub fn cor_principal(&self) -> Cor {
        self.cores.first().copied().unwrap_or_default()
    }
}

/// Retangulo do dispositivo no mapa comum (0..=1), usado para uma onda atravessar o PC inteiro.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Posicao {
    pub x: f32,
    pub y: f32,
    pub largura: f32,
    pub altura: f32,
}

impl Default for Posicao {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, largura: 1.0, altura: 1.0 }
    }
}

impl Posicao {
    pub fn normalizar(&mut self) {
        let f = |v: f32, min: f32, p: f32| if v.is_finite() { v.clamp(min, 1.0) } else { p };
        self.largura = f(self.largura, 0.02, 1.0);
        self.altura = f(self.altura, 0.02, 1.0);
        self.x = f(self.x, 0.0, 0.0).min(1.0 - self.largura);
        self.y = f(self.y, 0.0, 0.0).min(1.0 - self.altura);
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigZona {
    /// Quantidade de LEDs informada pelo usuario, quando a zona e redimensionavel.
    pub leds: Option<u16>,
    /// Efeito proprio da zona. `None` = segue o dispositivo.
    pub iluminacao: Option<Iluminacao>,
    /// O que esta ligado aqui. Quando presente, manda em `leds`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub montagem: Option<Montagem>,
    /// Nao ha nada ligado nesta saida: ela recebe o minimo de dados e some da previa.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub vazia: bool,
}

/// Pecas ligadas em sequencia na mesma saida.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Montagem {
    pub peca: TipoPeca,
    pub forma: Forma,
    pub leds_por_peca: u16,
    /// Pecas em sequencia. Se um hub repete o mesmo sinal para todas, e 1.
    pub quantidade: u8,
    /// O primeiro LED fica do outro lado.
    pub invertida: bool,
    /// Onde fica o primeiro LED do anel, em voltas a partir do topo (0..1, sentido horario).
    pub giro: f32,
}

impl Default for Montagem {
    fn default() -> Self {
        Self { peca: TipoPeca::default(), forma: Forma::default(), leds_por_peca: 1, quantidade: 1, invertida: false, giro: 0.0 }
    }
}

impl Montagem {
    pub const MAX_PECAS: u8 = 16;
    pub const MAX_LEDS: u16 = 600;

    pub fn total(&self) -> u16 {
        self.leds_por_peca.saturating_mul(self.quantidade.into()).clamp(1, Self::MAX_LEDS)
    }

    pub fn normalizar(&mut self) {
        self.quantidade = self.quantidade.clamp(1, Self::MAX_PECAS);
        self.leds_por_peca = self.leds_por_peca.clamp(1, Self::MAX_LEDS / u16::from(self.quantidade));
        self.giro = if self.giro.is_finite() { self.giro.rem_euclid(1.0) } else { 0.0 };
        if let Forma::Matriz { colunas } = &mut self.forma {
            *colunas = (*colunas).max(1);
        }
    }
}

/// Como falar com um dispositivo que o usuario cadastrou.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Ligacao {
    /// Controlador WLED na rede local. So enderecos IPv4 privados.
    Wled { endereco: std::net::Ipv4Addr },
    /// Arduino e similares com o protocolo Adalight. Porta "COM3" e bits por segundo.
    Serial { porta: String, velocidade: u32 },
}

impl Ligacao {
    pub const VELOCIDADES: [u32; 6] = [115_200, 230_400, 250_000, 460_800, 500_000, 1_000_000];

    /// O servico e SYSTEM: so aceita destinos que fazem sentido para luzes.
    pub fn valida(&self) -> Result<(), String> {
        match self {
            Self::Wled { endereco } if endereco.is_private() => Ok(()),
            Self::Wled { .. } => Err("Use o endereço do WLED na sua rede, como 192.168.0.50.".into()),
            Self::Serial { porta, velocidade } => {
                let numero = porta.strip_prefix("COM").filter(|n| !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse::<u16>().ok());
                match numero {
                    Some(1..=256) if Self::VELOCIDADES.contains(velocidade) => Ok(()),
                    Some(1..=256) => Err("Escolha uma das velocidades da lista.".into()),
                    _ => Err("Escolha uma porta como COM3.".into()),
                }
            }
        }
    }
}

/// Dispositivo cadastrado pelo usuario. O `id` em `Config::dispositivos` e "manual:" + `chave`.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct DispositivoManual {
    /// Letras minusculas e numeros, criada pelo servico.
    #[serde(default)]
    pub chave: String,
    pub nome: String,
    pub tipo: TipoDispositivo,
    pub ligacao: Ligacao,
    pub montagem: Montagem,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigDispositivo {
    /// Falso = o Matiz nao envia nada para este dispositivo.
    pub ativo: bool,
    /// O usuario leu o aviso e aceitou controlar um modelo nao testado (`Capacidades::exige_confirmacao`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub confirmado: bool,
    /// Verdadeiro = segue a iluminacao global; falso = usa `iluminacao`.
    pub sincronizado: bool,
    pub iluminacao: Iluminacao,
    pub zonas: BTreeMap<String, ConfigZona>,
    /// Limite de brilho do dispositivo, aplicado por cima do efeito (0..=1).
    pub brilho: f32,
    /// Correcao de cor por canal (R, G, B), 0..=1, para igualar o tom entre pecas.
    pub correcao: [f32; 3],
    pub quadro_a_quadro: bool,
    pub apelido: Option<String>,
    pub posicao: Posicao,
}

impl Default for ConfigDispositivo {
    fn default() -> Self {
        Self {
            ativo: true,
            confirmado: false,
            sincronizado: true,
            iluminacao: Iluminacao::default(),
            zonas: BTreeMap::new(),
            brilho: 1.0,
            correcao: [1.0; 3],
            quadro_a_quadro: false,
            apelido: None,
            posicao: Posicao::default(),
        }
    }
}

impl ConfigDispositivo {
    pub fn normalizar(&mut self) {
        self.iluminacao.normalizar();
        self.posicao.normalizar();
        for v in self.correcao.iter_mut().chain([&mut self.brilho]) {
            *v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 };
        }
        while self.zonas.len() > 64 {
            self.zonas.pop_last();
        }
        for z in self.zonas.values_mut() {
            if let Some(i) = &mut z.iluminacao {
                i.normalizar();
            }
            if let Some(m) = &mut z.montagem {
                m.normalizar();
            }
        }
        self.apelido = self.apelido.take().map(|a| a.trim().chars().take(60).collect::<String>()).filter(|a| !a.is_empty());
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub nome: String,
    pub iluminacao: Iluminacao,
}

/// Quando o Matiz alivia o processador.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum ModoJogo {
    Desligado,
    /// So enquanto houver um jogo em tela cheia; quem percebe e a bandeja.
    #[default]
    Automatico,
    Sempre,
}

/// O que o Modo de Jogo faz quando esta valendo.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum AlivioJogo {
    /// Pausa a animacao so dos dispositivos com `envio_custoso`; o resto anima a no maximo 15 quadros por segundo.
    #[default]
    Leve,
    /// Pausa a animacao de todos: as luzes ficam paradas na cena do momento.
    Maximo,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferencias {
    pub modo_jogo: ModoJogo,
    pub alivio_jogo: AlivioJogo,
    /// Cor enviada quando o Windows desliga, reinicia ou o servico para.
    pub cor_ao_desligar: Cor,
    /// Apaga tudo na suspensao e restaura na volta.
    pub apagar_na_suspensao: bool,
    /// Apaga as luzes enquanto a tela estiver apagada: por tempo, pelo Windows, ou pelo botao do monitor.
    pub apagar_com_tela: bool,
    /// Nao escreve no hardware enquanto outro programa de RGB estiver aberto.
    pub pausar_em_conflito: bool,
    /// Quadros por segundo das animacoes (5..=60); cada dispositivo ainda respeita o proprio limite.
    pub fps: u8,
    /// Le a bateria dos perifericos sem fio e mostra na bandeja e na interface.
    pub mostrar_baterias: bool,
    /// Avisa quando a bateria chega a `nivel_bateria_fraca` ou menos.
    pub avisar_bateria_fraca: bool,
    /// Porcentagem do aviso de bateria fraca (5..=50).
    pub nivel_bateria_fraca: u8,
    /// Avisa quando a carga chega a 100%.
    pub avisar_bateria_cheia: bool,
    /// Servico e icone da bandeja sobem com o Windows. Desligado: o Matiz so roda quando o usuario abre.
    pub iniciar_com_windows: bool,
    /// Usa um servidor OpenRGB local (127.0.0.1:6742), se houver, para hardware sem suporte nativo.
    pub ponte_openrgb: bool,
    pub atualizacoes: ModoAtualizacao,
}

impl Default for Preferencias {
    fn default() -> Self {
        Self {
            modo_jogo: ModoJogo::default(),
            alivio_jogo: AlivioJogo::default(),
            cor_ao_desligar: Cor::PRETO,
            apagar_na_suspensao: true,
            apagar_com_tela: true,
            pausar_em_conflito: true,
            fps: 30,
            mostrar_baterias: true,
            avisar_bateria_fraca: true,
            nivel_bateria_fraca: 20,
            avisar_bateria_cheia: true,
            iniciar_com_windows: true,
            ponte_openrgb: false,
            atualizacoes: ModoAtualizacao::default(),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub versao: u32,
    /// Interruptor geral das luzes.
    pub ligado: bool,
    pub global: Iluminacao,
    pub dispositivos: BTreeMap<String, ConfigDispositivo>,
    pub presets: Vec<Preset>,
    pub preferencias: Preferencias,
    /// Dispositivos que o usuario cadastrou.
    pub manuais: Vec<DispositivoManual>,
    /// O assistente de primeiros passos ja foi concluido ou dispensado.
    pub assistente_visto: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            versao: 1,
            ligado: true,
            global: Iluminacao::default(),
            dispositivos: BTreeMap::new(),
            presets: Vec::new(),
            preferencias: Preferencias::default(),
            manuais: Vec::new(),
            assistente_visto: false,
        }
    }
}

impl Config {
    pub const MAX_PRESETS: usize = 100;
    pub const MAX_MANUAIS: usize = 16;

    pub fn normalizar(&mut self) {
        self.versao = 1;
        self.global.normalizar();
        while self.dispositivos.len() > 256 {
            self.dispositivos.pop_last();
        }
        self.dispositivos.values_mut().for_each(ConfigDispositivo::normalizar);
        self.presets.truncate(Self::MAX_PRESETS);
        for p in &mut self.presets {
            p.nome = p.nome.trim().chars().take(40).collect();
            p.iluminacao.normalizar();
        }
        self.presets.retain(|p| !p.nome.is_empty());
        self.manuais.retain(|m| m.ligacao.valida().is_ok() && !m.chave.is_empty() && m.chave.len() <= 32 && m.chave.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
        self.manuais.truncate(Self::MAX_MANUAIS);
        for m in &mut self.manuais {
            m.nome = m.nome.trim().chars().take(60).collect();
            m.montagem.normalizar();
        }
        self.preferencias.fps = self.preferencias.fps.clamp(5, 60);
        self.preferencias.nivel_bateria_fraca = self.preferencias.nivel_bateria_fraca.clamp(5, 50);
    }
}