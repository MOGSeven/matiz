//! De onde vem os dispositivos e as metricas. Trocavel nos testes; nada alem deste arquivo chama a deteccao real.
use matiz_hardware::bateria::{self, Medidor};
use matiz_hardware::{barramento, inventario, manual, openrgb, placas, simulado, sistema, Controlador, Descoberta, ErroHw, Resultado};
use matiz_nucleo::{montagem, Capacidades, DispositivoManual, Encontrado, InfoDispositivo, Led, Ligacao, MetricasGpu, Quadro, ResumoSistema, Suporte, TipoDispositivo, Zona};
use std::time::Instant;

/// Cada fonte e procurada em separado, para uma lenta nao segurar as outras.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Fonte {
    Usb,
    Barramento,
    OpenRgb,
    Simulado,
    /// Cadastrados pelo usuario. Nao ha o que procurar: cada cadastro vira um dispositivo.
    Manual,
}

pub trait Hardware: Send + Sync {
    fn fontes(&self) -> Vec<Fonte>;
    /// `existentes`: o que as fontes nativas ja controlam, para a ponte OpenRGB nao escrever no mesmo hardware.
    fn descobrir(&self, fonte: Fonte, existentes: Vec<InfoDispositivo>) -> Descoberta;
    fn assinatura_usb(&self) -> u64;
    fn conflitos(&self) -> Vec<String>;
    /// Os monitores dizem que foram desligados no botao? `None` = nao se sabe. Pode levar algumas dezenas de ms.
    fn monitor_desligado(&self) -> Option<bool> {
        None
    }
    /// Monitores que o Windows enxerga; `None` = nao se sabe.
    fn monitores(&self) -> Option<usize> {
        None
    }
    /// Muda tambem quando um Bluetooth conecta, o que a lista USB nao mostra.
    fn assinatura_baterias(&self) -> u64 {
        self.assinatura_usb()
    }
    /// Monta o dispositivo cadastrado sem falar com ele.
    fn criar_manual(&self, _m: &DispositivoManual) -> Resultado<Box<dyn Controlador>> {
        Err(ErroHw::NaoSuportado)
    }
    /// Tudo que parece ter luz, inclusive o que nao da para controlar. Pode demorar.
    fn inventario(&self, _controlados: &[InfoDispositivo]) -> Vec<Encontrado> {
        Vec::new()
    }
    fn portas_seriais(&self) -> Vec<String> {
        Vec::new()
    }
    /// Perifericos com bateria; independe das luzes e de conflitos.
    fn baterias(&self) -> Vec<Box<dyn Medidor>>;
    /// Criado e usado na thread de metricas, so quando alguem precisa.
    fn metricas(&self) -> Box<dyn Metricas>;
}

pub trait Metricas {
    fn ler(&mut self) -> ResumoSistema;
    fn temperatura_gpu(&mut self) -> Option<f32>;
}

pub struct Real;

impl Hardware for Real {
    fn fontes(&self) -> Vec<Fonte> {
        vec![Fonte::Usb, Fonte::Barramento, Fonte::OpenRgb]
    }

    fn descobrir(&self, fonte: Fonte, existentes: Vec<InfoDispositivo>) -> Descoberta {
        let mut d = Descoberta::default();
        match fonte {
            Fonte::Usb => placas::descobrir_usb(&mut d),
            Fonte::Barramento => barramento::descobrir(&mut d),
            Fonte::OpenRgb => {
                let quantos = existentes.len();
                d.controladores.extend(existentes.into_iter().map(|i| Box::new(Presente(i)) as Box<dyn Controlador>));
                openrgb::descobrir(&mut d);
                d.controladores.drain(..quantos);
            }
            Fonte::Simulado | Fonte::Manual => (),
        }
        d
    }

    fn assinatura_usb(&self) -> u64 {
        matiz_hardware::assinatura_usb()
    }

    fn criar_manual(&self, m: &DispositivoManual) -> Resultado<Box<dyn Controlador>> {
        manual::criar(m)
    }

    fn inventario(&self, controlados: &[InfoDispositivo]) -> Vec<Encontrado> {
        inventario::listar(controlados)
    }

    fn portas_seriais(&self) -> Vec<String> {
        manual::portas_seriais()
    }

    fn monitores(&self) -> Option<usize> {
        sistema::monitores()
    }

    fn monitor_desligado(&self) -> Option<bool> {
        matiz_hardware::barramento::monitor_desligado()
    }

    fn conflitos(&self) -> Vec<String> {
        sistema::conflitos()
    }

    fn assinatura_baterias(&self) -> u64 {
        bateria::assinatura()
    }
    fn baterias(&self) -> Vec<Box<dyn Medidor>> {
        bateria::descobrir()
    }

    fn metricas(&self) -> Box<dyn Metricas> {
        Box::new(sistema::Coletor::novo())
    }
}

/// Descricao de um cadastro quando o driver nao pode dar a dele.
pub fn info_do_cadastro(m: &DispositivoManual) -> InfoDispositivo {
    let leds = montagem::desenhar(&m.montagem).into_iter().enumerate().map(|(i, (x, y))| Led { nome: format!("LED {}", i + 1), x, y }).collect();
    InfoDispositivo {
        id: id_manual(&m.chave),
        nome: m.nome.clone(),
        fabricante: String::new(),
        modelo: String::new(),
        tipo: m.tipo,
        conexao: match m.ligacao {
            Ligacao::Wled { .. } => "WLED".into(),
            Ligacao::Serial { .. } => "Serial".into(),
        },
        firmware: None,
        zonas: vec![Zona { id: "leds".into(), nome: "LEDs".into(), leds, ..Default::default() }],
        capacidades: Capacidades { fps_max: 30, ..Default::default() },
    }
}

pub fn id_manual(chave: &str) -> String {
    format!("manual:{chave}")
}

/// Cadastro que nem chegou a virar controlador: aparece na lista com o motivo, em vez de sumir.
pub struct Indisponivel(pub InfoDispositivo, pub ErroHw);

impl Controlador for Indisponivel {
    fn info(&self) -> &InfoDispositivo {
        &self.0
    }

    fn iniciar(&mut self) -> Resultado<()> {
        Err(self.1.clone())
    }

    fn aplicar(&mut self, _: &Quadro) -> Resultado<bool> {
        Err(self.1.clone())
    }
}

/// Cadastro no modo simulado: aceita tudo e nao fala com ninguem.
struct Virtual(InfoDispositivo);

impl Controlador for Virtual {
    fn info(&self) -> &InfoDispositivo {
        &self.0
    }

    fn iniciar(&mut self) -> Resultado<()> {
        Ok(())
    }

    fn aplicar(&mut self, _: &Quadro) -> Resultado<bool> {
        Ok(true)
    }
}

/// Representa, na lista que a ponte consulta, um dispositivo que esta com a propria thread. Nao controla nada.
struct Presente(InfoDispositivo);

impl Controlador for Presente {
    fn info(&self) -> &InfoDispositivo {
        &self.0
    }

    fn iniciar(&mut self) -> Resultado<()> {
        Err(ErroHw::NaoSuportado)
    }

    fn aplicar(&mut self, _: &Quadro) -> Resultado<bool> {
        Err(ErroHw::NaoSuportado)
    }
}

impl Metricas for sistema::Coletor {
    fn ler(&mut self) -> ResumoSistema {
        sistema::Coletor::ler(self)
    }

    fn temperatura_gpu(&mut self) -> Option<f32> {
        sistema::Coletor::temperatura_gpu(self)
    }
}

/// Sem hardware: um SignalRGB aberto nao disputa nada com dispositivos de mentira, entao nao ha conflitos.
pub struct Simulado;

impl Hardware for Simulado {
    fn fontes(&self) -> Vec<Fonte> {
        vec![Fonte::Simulado]
    }

    fn descobrir(&self, _: Fonte, _: Vec<InfoDispositivo>) -> Descoberta {
        Descoberta { controladores: simulado::criar(), avisos: Vec::new() }
    }

    fn assinatura_usb(&self) -> u64 {
        0
    }

    fn conflitos(&self) -> Vec<String> {
        Vec::new()
    }

    fn criar_manual(&self, m: &DispositivoManual) -> Resultado<Box<dyn Controlador>> {
        Ok(Box::new(Virtual(info_do_cadastro(m))))
    }

    /// Nunca olha o PC de verdade: os controlados e um exemplo do que fica de fora.
    fn inventario(&self, controlados: &[InfoDispositivo]) -> Vec<Encontrado> {
        let linha = |i: &InfoDispositivo| Encontrado {
            nome: i.nome.clone(),
            fabricante: i.fabricante.clone(),
            tipo: i.tipo,
            conexao: i.conexao.clone(),
            tecnico: i.modelo.clone(),
            suporte: if i.capacidades.exige_confirmacao { Suporte::AguardandoConfirmacao } else { Suporte::Controlado },
        };
        let fora = Encontrado {
            nome: "Headset simulado".into(),
            fabricante: "Exemplo".into(),
            tipo: TipoDispositivo::Headset,
            conexao: "Simulado".into(),
            tecnico: "USB 0000:0000".into(),
            suporte: Suporte::SemSuporte("O Matiz ainda não sabe controlar este modelo.".into()),
        };
        controlados.iter().map(linha).chain([fora]).collect()
    }

    fn portas_seriais(&self) -> Vec<String> {
        vec!["COM3".into(), "COM7".into()]
    }

    fn baterias(&self) -> Vec<Box<dyn Medidor>> {
        bateria::simulados()
    }

    fn metricas(&self) -> Box<dyn Metricas> {
        Box::new(MetricasSimuladas(Instant::now()))
    }
}

struct MetricasSimuladas(Instant);

impl Metricas for MetricasSimuladas {
    fn ler(&mut self) -> ResumoSistema {
        let onda = (self.0.elapsed().as_secs_f32() / 10.0).sin();
        ResumoSistema {
            placa_mae: "Placa simulada".into(),
            bios: "0.0".into(),
            cpu: "Processador simulado".into(),
            uso_cpu: Some(20.0 + 10.0 * onda),
            ram_usada_mb: 12_000,
            ram_total_mb: 32_000,
            gpus: vec![MetricasGpu {
                nome: "GPU simulada".into(),
                temperatura_c: self.temperatura_gpu(),
                uso: Some(50.0 + 40.0 * onda),
                fan: Some(30.0),
                potencia_w: Some(120.0 + 60.0 * onda),
                vram_usada_mb: Some(4_000),
                vram_total_mb: Some(16_000),
            }],
        }
    }

    fn temperatura_gpu(&mut self) -> Option<f32> {
        Some((55.0 + 20.0 * (self.0.elapsed().as_secs_f32() / 10.0).sin()).round())
    }
}
