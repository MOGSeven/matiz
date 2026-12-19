//! Acesso ao hardware. Cada controlador implementa `Controlador`; `descobrir` encontra o que existe.
pub mod barramento;
pub mod bateria;
pub mod hid;
pub mod inventario;
pub mod manual;
pub mod openrgb;
pub mod placas;
pub mod simulado;
pub mod sistema;

use matiz_nucleo::{Cor, Estatistica, Iluminacao, InfoDispositivo, Quadro};
use std::fmt;

#[derive(Clone, PartialEq, Debug)]
pub enum ErroHw {
    /// Falta privilegio (ex.: SMBus fora do servico).
    AcessoNegado,
    Desconectado,
    /// Barramento ocupado por outro programa; vale tentar de novo.
    Ocupado,
    /// Recusado por uma trava de seguranca do proprio Matiz.
    Recusado(String),
    NaoSuportado,
    Falha(String),
}

impl fmt::Display for ErroHw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AcessoNegado => f.write_str("acesso negado"),
            Self::Desconectado => f.write_str("dispositivo desconectado"),
            Self::Ocupado => f.write_str("barramento ocupado"),
            Self::Recusado(m) => write!(f, "bloqueado por segurança: {m}"),
            Self::NaoSuportado => f.write_str("não suportado por este dispositivo"),
            Self::Falha(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ErroHw {}

pub type Resultado<T> = Result<T, ErroHw>;

/// Um dispositivo aberto. Cada um vive na propria thread do servico, entao pode bloquear por alguns ms.
///
/// Regras: `descobrir` e `info` nunca escrevem cor; nenhum metodo alem de `gravar_inicializacao`
/// grava em memoria permanente do dispositivo.
pub trait Controlador: Send {
    fn info(&self) -> &InfoDispositivo;

    /// Coloca o dispositivo em modo controlado por software. Chamado antes do primeiro envio,
    /// depois de suspensao e depois de erro.
    fn iniciar(&mut self) -> Resultado<()>;

    /// Envia o quadro. Quadro igual ao anterior nao gera trafego; devolve `true` se algo foi enviado.
    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool>;

    /// Executa um efeito no chip, um por zona, na ordem de `info().zonas`. So recebe efeitos de
    /// `capacidades.efeitos_firmware`. Repetir o mesmo pedido nao gera trafego.
    fn aplicar_firmware(&mut self, _zonas: &[Iluminacao]) -> Resultado<bool> {
        Err(ErroHw::NaoSuportado)
    }

    /// Executa no chip o efeito de uma zona com `efeitos_firmware`. Repetir o mesmo pedido nao gera trafego.
    /// O servico espera a escolha do usuario assentar, porque alguns chips guardam este ajuste em memoria permanente.
    fn aplicar_zona_firmware(&mut self, _zona: usize, _i: &Iluminacao) -> Resultado<bool> {
        Err(ErroHw::NaoSuportado)
    }

    /// Alguns dispositivos voltam ao efeito salvo quando param de receber cores. Com `Some`, o servico chama
    /// `manter` nesse intervalo enquanto o quadro estiver parado.
    fn intervalo_manter(&self) -> Option<std::time::Duration> {
        None
    }

    /// Reenvia o ultimo quadro, se houver. So chamado com `intervalo_manter`.
    fn manter(&mut self) -> Resultado<()> {
        Ok(())
    }

    /// O que o chip mostrava antes da ultima chamada de `iniciar`, em texto curto para o registro. Logo depois de
    /// ligar o PC, e a prova do que ficou gravado.
    fn encontrado(&self) -> Option<String> {
        None
    }

    /// Grava no chip a cor mostrada antes do Windows. Gasta flash: so por acao do usuario.
    /// Depois dela o servico chama `iniciar` e reenvia o estado atual.
    fn gravar_inicializacao(&mut self, _cor: Cor) -> Resultado<()> {
        Err(ErroHw::NaoSuportado)
    }

    /// Ajusta a quantidade de LEDs de uma zona redimensionavel e atualiza `info`.
    fn redimensionar(&mut self, _zona: &str, _leds: u16) -> Resultado<()> {
        Err(ErroHw::NaoSuportado)
    }

    /// Estatisticas proprias do dispositivo, so leitura e baratas (chamado cerca de 1 vez por segundo
    /// e apenas com a interface aberta).
    fn estatisticas(&mut self) -> Vec<Estatistica> {
        Vec::new()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Opcoes {
    /// Usa apenas os dispositivos simulados.
    pub simular: bool,
    pub openrgb: bool,
}

#[derive(Default)]
pub struct Descoberta {
    pub controladores: Vec<Box<dyn Controlador>>,
    pub avisos: Vec<String>,
}

/// Procura dispositivos. So leitura, exceto pelas consultas que cada protocolo exige para se identificar.
pub fn descobrir(op: Opcoes) -> Descoberta {
    let mut d = Descoberta::default();
    if op.simular {
        d.controladores = simulado::criar();
        return d;
    }
    placas::descobrir_usb(&mut d);
    barramento::descobrir(&mut d);
    if op.openrgb {
        openrgb::descobrir(&mut d);
    }
    d
}

/// Impressao digital barata da lista de dispositivos USB/HID; muda quando algo e ligado ou removido.
pub fn assinatura_usb() -> u64 {
    hid::assinatura()
}