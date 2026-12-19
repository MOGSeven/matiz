//! Dispositivos cadastrados pelo usuario: WLED na rede local e Adalight em porta serial.
mod serial;
mod wled;

use crate::barramento::{achatar, Envio, Historico};
use crate::{Controlador, ErroHw, Resultado};
use matiz_nucleo::{montagem, Capacidades, DispositivoManual, Estatistica, InfoDispositivo, Led, Ligacao, Quadro, Zona};
use std::time::Duration;

pub use serial::portas_seriais;

/// O caminho ate o dispositivo. So `abrir` comeca a conversa.
trait Canal: Send {
    fn abrir(&mut self) -> Resultado<()>;
    /// Cores em RGB, 3 bytes por LED.
    fn enviar(&mut self, rgb: &[u8]) -> Resultado<()>;
    fn detalhes(&self) -> Vec<Estatistica>;

    fn firmware(&self) -> Option<String> {
        None
    }
}

/// Monta o controlador sem falar com o dispositivo; a conversa comeca em `iniciar`.
pub fn criar(m: &DispositivoManual) -> Resultado<Box<dyn Controlador>> {
    m.ligacao.valida().map_err(ErroHw::Recusado)?;
    let mut forma = m.montagem.clone();
    forma.normalizar();
    let leds = forma.total();
    let (canal, conexao, modelo, fps_max, manter): (Box<dyn Canal>, _, _, _, _) = match &m.ligacao {
        Ligacao::Wled { endereco } => (Box::new(wled::Wled::novo(*endereco, leds)), "WLED", "Controlador WLED", 30, wled::MANTER),
        Ligacao::Serial { porta, velocidade } => (Box::new(serial::Adalight::novo(porta, *velocidade, leds)), "Serial", "Adalight", serial::fps_max(*velocidade, leds), serial::MANTER),
    };
    let zona = Zona {
        id: "leds".into(),
        nome: "LEDs".into(),
        leds: montagem::desenhar(&forma).into_iter().enumerate().map(|(i, (x, y))| Led { nome: format!("LED {}", i + 1), x, y }).collect(),
        ..Default::default()
    };
    let info = InfoDispositivo {
        id: format!("manual:{}", m.chave),
        nome: m.nome.clone(),
        fabricante: String::new(),
        modelo: modelo.into(),
        tipo: m.tipo,
        conexao: conexao.into(),
        firmware: None,
        zonas: vec![zona],
        // Sem `exige_confirmacao`: foi o proprio usuario quem cadastrou.
        capacidades: Capacidades { fps_max, ..Default::default() },
    };
    Ok(Box::new(Manual { info, canal, manter, historico: Historico::default(), ultimo: Vec::new() }))
}

struct Manual {
    info: InfoDispositivo,
    canal: Box<dyn Canal>,
    manter: Duration,
    historico: Historico,
    /// Ultimo quadro que chegou ao dispositivo; vazio se nenhum.
    ultimo: Vec<u8>,
}

impl Manual {
    fn esquecer(&mut self) {
        self.historico.esquecer();
        self.ultimo.clear();
    }

    fn enviar(&mut self, rgb: Vec<u8>) -> Resultado<()> {
        if let Err(e) = self.canal.enviar(&rgb) {
            self.esquecer();
            return Err(e);
        }
        self.ultimo = rgb;
        Ok(())
    }
}

impl Controlador for Manual {
    fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    fn iniciar(&mut self) -> Resultado<()> {
        self.esquecer();
        self.canal.abrir()?;
        self.info.firmware = self.canal.firmware();
        Ok(())
    }

    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool> {
        let rgb: Vec<u8> = achatar(&self.info, quadro)?.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
        if self.historico.decidir(&rgb) == Envio::Nada {
            return Ok(false);
        }
        self.enviar(rgb.clone())?;
        self.historico.enviado(rgb);
        Ok(true)
    }

    /// Os dois protocolos tem prazo: sem dados, o WLED volta ao proprio efeito e muitos programas de Arduino apagam.
    fn intervalo_manter(&self) -> Option<Duration> {
        Some(self.manter)
    }

    fn manter(&mut self) -> Resultado<()> {
        if self.ultimo.is_empty() {
            return Ok(());
        }
        let rgb = std::mem::take(&mut self.ultimo);
        self.enviar(rgb)
    }

    fn estatisticas(&mut self) -> Vec<Estatistica> {
        self.canal.detalhes()
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::{Cor, Forma, Montagem, TipoDispositivo};
    use std::sync::{Arc, Mutex};

    fn cadastro(ligacao: Ligacao, leds_por_peca: u16, quantidade: u8) -> DispositivoManual {
        DispositivoManual { chave: "a1".into(), nome: "Fita da mesa".into(), tipo: TipoDispositivo::Fita, ligacao, montagem: Montagem { forma: Forma::Anel, leds_por_peca, quantidade, ..Default::default() } }
    }

    fn wled() -> Ligacao {
        Ligacao::Wled { endereco: [192, 168, 0, 50].into() }
    }

    fn com(porta: &str, velocidade: u32) -> Ligacao {
        Ligacao::Serial { porta: porta.into(), velocidade }
    }

    #[test]
    fn criar_descreve_o_cadastro_sem_falar_com_ninguem() {
        // Nem 192.168.0.50 nem COM3 precisam existir: nada e aberto aqui.
        let c = criar(&cadastro(wled(), 8, 3)).unwrap();
        let i = c.info();
        assert_eq!((i.id.as_str(), i.nome.as_str(), i.tipo, i.conexao.as_str()), ("manual:a1", "Fita da mesa", TipoDispositivo::Fita, "WLED"));
        assert_eq!((i.zonas.len(), i.zonas[0].id.as_str(), i.zonas[0].leds.len(), i.capacidades.fps_max), (1, "leds", 24, 30));
        assert!((i.zonas[0].leds[0].x - 1.0 / 6.0).abs() < 1e-4 && i.zonas[0].leds[0].y.abs() < 1e-4, "topo do primeiro anel");
        assert!(!i.capacidades.testado && !i.capacidades.exige_confirmacao && !i.capacidades.grava_inicializacao);
        let s = criar(&cadastro(com("COM3", 115_200), 60, 1)).unwrap();
        assert_eq!((s.info().conexao.as_str(), s.info().capacidades.fps_max), ("Serial", 44));
    }

    #[test]
    fn limites_de_leds() {
        assert_eq!(criar(&cadastro(wled(), 0, 0)).unwrap().info().total_leds(), 1);
        assert_eq!(criar(&cadastro(wled(), 600, 1)).unwrap().info().total_leds(), 600);
        assert!(criar(&cadastro(wled(), u16::MAX, u8::MAX)).unwrap().info().total_leds() <= 600);
    }

    #[test]
    fn destino_invalido_e_recusado() {
        let fora = [[8, 8, 8, 8], [127, 0, 0, 1], [169, 254, 1, 1], [0, 0, 0, 0], [192, 169, 0, 1], [224, 0, 0, 1]].map(|e| Ligacao::Wled { endereco: e.into() });
        let portas = [com(r"COM3\..\x", 115_200), com("CON", 115_200), com("COM03", 115_200), com("COM3", 9600), com("", 115_200), com(r"\\.\PhysicalDrive0", 115_200)];
        for l in fora.into_iter().chain(portas) {
            assert!(matches!(criar(&cadastro(l.clone(), 1, 1)), Err(ErroHw::Recusado(_))), "{l:?}");
        }
    }

    /// O que foi enviado e o erro que o proximo envio deve dar.
    type Registro = (Vec<Vec<u8>>, Option<ErroHw>);

    #[derive(Clone, Default)]
    struct Falso(Arc<Mutex<Registro>>);

    impl Canal for Falso {
        fn abrir(&mut self) -> Resultado<()> {
            Ok(())
        }

        fn enviar(&mut self, rgb: &[u8]) -> Resultado<()> {
            let mut f = self.0.lock().unwrap();
            if let Some(e) = &f.1 {
                return Err(e.clone());
            }
            f.0.push(rgb.to_vec());
            Ok(())
        }

        fn detalhes(&self) -> Vec<Estatistica> {
            Vec::new()
        }

        fn firmware(&self) -> Option<String> {
            Some("1".into())
        }
    }

    #[test]
    fn quadro_igual_so_volta_por_manter() {
        let f = Falso::default();
        let info = criar(&cadastro(wled(), 2, 1)).unwrap().info().clone();
        let mut m = Manual { info, canal: Box::new(f.clone()), manter: wled::MANTER, historico: Historico::default(), ultimo: Vec::new() };
        let enviados = || f.0.lock().unwrap().0.len();
        m.iniciar().unwrap();
        assert_eq!(m.info().firmware.as_deref(), Some("1"));
        m.manter().unwrap();
        assert_eq!(enviados(), 0, "nada a manter antes do primeiro quadro");
        let q = Quadro::uniforme(m.info(), Cor::nova(1, 2, 3));
        assert_eq!((m.aplicar(&q), m.aplicar(&q)), (Ok(true), Ok(false)));
        m.manter().unwrap();
        m.manter().unwrap();
        assert_eq!(f.0.lock().unwrap().0, vec![vec![1, 2, 3, 1, 2, 3]; 3]);

        f.0.lock().unwrap().1 = Some(ErroHw::Desconectado);
        assert_eq!(m.manter(), Err(ErroHw::Desconectado));
        f.0.lock().unwrap().1 = None;
        m.iniciar().unwrap();
        m.manter().unwrap();
        assert_eq!(enviados(), 3, "depois da queda, so um quadro novo");
        assert_eq!(m.aplicar(&q), Ok(true));
        assert!(m.aplicar(&Quadro::default()).is_err());
    }
}
