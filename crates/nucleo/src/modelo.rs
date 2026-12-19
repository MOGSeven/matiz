use crate::Cor;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TipoDispositivo {
    PlacaMae,
    Memoria,
    PlacaVideo,
    Teclado,
    Mouse,
    Headset,
    Fita,
    Outro,
}

impl TipoDispositivo {
    pub fn nome(self) -> &'static str {
        match self {
            Self::PlacaMae => "Placa-mãe e fans",
            Self::Memoria => "Memória RAM",
            Self::PlacaVideo => "Placa de vídeo",
            Self::Teclado => "Teclado",
            Self::Mouse => "Mouse",
            Self::Headset => "Headset",
            Self::Fita => "Fita de LED",
            Self::Outro => "Outro",
        }
    }
}

/// LED na posicao normalizada (0..=1) dentro da zona.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Led {
    pub nome: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Zona {
    /// Identificador estavel dentro do dispositivo (ex.: "jrainbow1").
    pub id: String,
    pub nome: String,
    pub leds: Vec<Led>,
    /// Presente quando o usuario pode informar quantos LEDs estao ligados na saida (minimo, maximo).
    pub redimensionavel: Option<(u16, u16)>,
    /// Nao vazio quando esta zona so aceita efeitos do proprio chip (ex.: faixa superior de um teclado cujas teclas
    /// sao animadas quadro a quadro). O servico a controla por `aplicar_zona_firmware` e o quadro dela e ignorado.
    #[serde(default)]
    pub efeitos_firmware: Vec<TipoEfeito>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum TipoEfeito {
    Fixo,
    Gradiente,
    Respiracao,
    CicloCores,
    OndaArcoIris,
    OndaCores,
    Cometa,
    Varredura,
    Faiscas,
    Fogo,
    Aurora,
    Batimento,
    Alternar,
    Temperatura,
    Chuva,
    Ondulacao,
    RodaCores,
    Espiral,
    Plasma,
    Vagalumes,
    Relampago,
    Perseguicao,
    Empilhar,
    Mare,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Capacidades {
    /// Maximo de quadros por segundo que o dispositivo aceita com folga.
    pub fps_max: u8,
    /// Efeitos que o proprio controlador executa, com um unico envio.
    pub efeitos_firmware: Vec<TipoEfeito>,
    /// Verdadeiro quando o envio continuo causa defeito visual (ex.: hub de fans que pisca branco).
    /// Nesse caso o servico usa os efeitos de firmware, a menos que o usuario ligue `quadro_a_quadro`.
    pub evita_quadro_a_quadro: bool,
    /// Cada quadro ocupa o processador de verdade (ex.: memorias, por um barramento lento). O Modo de Jogo pausa primeiro estes.
    #[serde(default)]
    pub envio_custoso: bool,
    /// Consegue gravar no chip a cor que aparece antes do Windows.
    pub grava_inicializacao: bool,
    /// Verdadeiro so para hardware conferido de verdade; o resto aparece como "compativel, nao testado".
    pub testado: bool,
    /// O protocolo e conhecido, mas este modelo nunca foi conferido e um engano poderia prejudicar a peca. O servico nao
    /// escreve nada nele ate o usuario confirmar (`ConfigDispositivo::confirmado`).
    #[serde(default)]
    pub exige_confirmacao: bool,
}

/// O que esta ligado em uma saida de LEDs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum TipoPeca {
    Fan,
    #[default]
    Fita,
    /// Bomba ou bloco de water cooler.
    Bomba,
    /// Cooler de processador, sem agua.
    Cooler,
    /// Suporte de placa de video, capa de cabo e similares.
    Barra,
    Outro,
}

/// Como os LEDs de cada peca estao distribuidos.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Forma {
    #[default]
    Linha,
    Anel,
    /// Linhas com esta quantidade de colunas, todas da esquerda para a direita.
    Matriz { colunas: u8 },
}

/// Situacao de algo encontrado no PC, controlado ou nao.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Suporte {
    Controlado,
    /// O Matiz sabe controlar, mas espera a confirmacao do usuario.
    AguardandoConfirmacao,
    /// Reconhecido, mas sem driver; o texto diz por que, pronto para mostrar.
    SemSuporte(String),
}

/// Uma linha do inventario: o que o leitor de dispositivos encontrou.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Encontrado {
    pub nome: String,
    pub fabricante: String,
    pub tipo: TipoDispositivo,
    pub conexao: String,
    /// Identificacao tecnica sem numero de serie (ex.: "USB 1B1C:0C1C, pagina FF42").
    pub tecnico: String,
    pub suporte: Suporte,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct InfoDispositivo {
    /// Estavel entre reinicios (ex.: "msi-placa:7E2700000001", "ene-ram:0:71").
    pub id: String,
    pub nome: String,
    pub fabricante: String,
    pub modelo: String,
    pub tipo: TipoDispositivo,
    /// Texto curto para a tabela: "USB", "SMBus", "I2C da GPU", "OpenRGB", "Simulado".
    pub conexao: String,
    pub firmware: Option<String>,
    pub zonas: Vec<Zona>,
    pub capacidades: Capacidades,
}

impl InfoDispositivo {
    pub fn total_leds(&self) -> usize {
        self.zonas.iter().map(|z| z.leds.len()).sum()
    }
}

/// Linha pronta para a tabela de estatisticas.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Estatistica {
    pub rotulo: String,
    pub valor: String,
}

impl Estatistica {
    pub fn nova(rotulo: &str, valor: impl Into<String>) -> Self {
        Self { rotulo: rotulo.into(), valor: valor.into() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum EstadoBateria {
    Descarregando,
    Carregando,
    /// No cabo e cheia.
    Completa,
    /// Desligado, dormindo ou fora de alcance; `nivel` guarda a ultima leitura, se houver.
    SemResposta,
}

/// Bateria de um periferico sem fio. Independe da iluminacao: o periferico pode nao ter nenhum LED.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Bateria {
    /// Estavel entre reinicios (ex.: "logitech:0000000000A1:1", "mchose-v9:0123456789AB").
    pub id: String,
    pub nome: String,
    pub tipo: TipoDispositivo,
    /// 0 a 100; `None` enquanto nao houver leitura confiavel.
    pub nivel: Option<u8>,
    pub estado: EstadoBateria,
    /// Segundos desde a ultima leitura valida.
    pub idade_s: Option<u32>,
}

/// Cores de um instante: `zonas[i][j]` e o LED `j` da zona `i`, na ordem de `InfoDispositivo::zonas`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Quadro {
    pub zonas: Vec<Vec<Cor>>,
}

impl Quadro {
    pub fn uniforme(info: &InfoDispositivo, cor: Cor) -> Self {
        Self { zonas: info.zonas.iter().map(|z| vec![cor; z.leds.len()]).collect() }
    }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct MetricasGpu {
    pub nome: String,
    pub temperatura_c: Option<f32>,
    /// Porcentagem, de 0 a 100.
    pub uso: Option<f32>,
    /// Porcentagem, de 0 a 100.
    pub fan: Option<f32>,
    pub potencia_w: Option<f32>,
    pub vram_usada_mb: Option<u32>,
    pub vram_total_mb: Option<u32>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct ResumoSistema {
    pub placa_mae: String,
    pub bios: String,
    pub cpu: String,
    /// Porcentagem do processador inteiro, de 0 a 100.
    pub uso_cpu: Option<f32>,
    pub ram_usada_mb: u64,
    pub ram_total_mb: u64,
    pub gpus: Vec<MetricasGpu>,
}