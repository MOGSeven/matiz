//! Placas de video MSI com GeForce RTX 50. Fatos: plugin MSI_GPU_Blackwell do SignalRGB e MSIGPUv2 do OpenRGB.
//!
//! Incerteza para o primeiro teste real: o bloco 0x04 vai sem byte de tamanho. E assim que o OpenRGB escreve os blocos
//! 0x27-0x29 que o SignalRGB manda com a mesma funcao, mas nenhum dos dois documenta o 0x04.
use super::nvapi::{self, I2cGpu, IdsPci};
use super::{achatar, Envio, Historico, Limite};
use crate::sistema::nvml;
use crate::{simulado::linha, Controlador, Descoberta, Resultado};
use matiz_nucleo::{Capacidades, Cor, Estatistica, InfoDispositivo, Quadro, TipoDispositivo, Zona};
use std::time::Duration;

const REG_CORES: u8 = 0x04;
const REG_ZONA_UNICA: u8 = 0x06;
const REG_LED_A_LED: u8 = 0x20;
const REG_MODO: u8 = 0x22;
const REG_EFEITO: u8 = 0x2E;
const REG_COR: u8 = 0x30;
const REG_BRILHO: u8 = 0x36;
const REG_VELOCIDADE: u8 = 0x38;
const REG_SOFTWARE: u8 = 0x46;

const MODO_ESTATICO: u8 = 0x13;
const MODO_PARADO: u8 = 0x1C;
const BRILHO_MAXIMO: u8 = 0x64;

const FPS_MAX: u8 = 20;

/// Pausa entre comandos de configuracao, igual a dos fontes.
const PAUSA: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 20 });

#[derive(Clone, Copy, PartialEq, Debug)]
enum Desenho {
    Trio,
    Suprim,
    Vanguard,
}

/// Ordem fisica dos LEDs de cada zona: (id, nome, indices no chip).
type ZonaFixa = (&'static str, &'static str, &'static [u8]);

impl Desenho {
    fn zonas(self) -> &'static [ZonaFixa] {
        match self {
            Self::Trio => &[("logo", "Logo", &[0, 1, 2]), ("fans", "Faixa dos fans", &[3, 4, 5])],
            Self::Suprim => &[("logo", "Logo", &[0, 1, 2, 3]), ("fans", "Faixa dos fans", &[4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14])],
            Self::Vanguard => &[
                ("logo", "Logo", &[0, 1, 2, 3, 4, 5, 6, 7]),
                ("lateral", "Logo lateral", &[11, 12]),
                ("fans", "Faixa dos fans", &[13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 8, 9, 10]),
            ],
        }
    }
}

/// Placas aceitas: ids PCI do chip e do subsistema MSI (1462). Fora desta lista nada e escrito.
const PLACAS: [(u16, u16, &str, Desenho); 17] = [
    (0x2D05, 0x5372, "RTX 5060 Gaming Trio", Desenho::Trio),
    (0x2D04, 0x5353, "RTX 5060 Ti Gaming Trio", Desenho::Trio),
    (0x2D04, 0x5360, "RTX 5060 Ti Gaming Trio OC", Desenho::Trio),
    (0x2D04, 0x5361, "RTX 5060 Ti Gaming OC", Desenho::Trio),
    (0x2D04, 0x5354, "RTX 5060 Ti Gaming OC 16G", Desenho::Trio),
    (0x2D04, 0x5352, "RTX 5060 Ti Vanguard SOC", Desenho::Vanguard),
    (0x2F04, 0x5322, "RTX 5070 Gaming Trio", Desenho::Trio),
    (0x2F04, 0x5321, "RTX 5070 Vanguard SOC", Desenho::Vanguard),
    (0x2C05, 0x5315, "RTX 5070 Ti Gaming Trio", Desenho::Trio),
    (0x2C05, 0x5318, "RTX 5070 Ti MLG Edition", Desenho::Trio),
    (0x2C05, 0x5314, "RTX 5070 Ti Vanguard SOC", Desenho::Vanguard),
    (0x2C02, 0x5315, "RTX 5080 Gaming Trio", Desenho::Trio),
    (0x2C02, 0x5314, "RTX 5080 Vanguard SOC", Desenho::Vanguard),
    (0x2C02, 0x5313, "RTX 5080 Suprim SOC", Desenho::Suprim),
    (0x2B85, 0x5303, "RTX 5090 Gaming Trio", Desenho::Trio),
    (0x2B85, 0x5301, "RTX 5090 Suprim SOC", Desenho::Suprim),
    (0x2B85, 0x5302, "RTX 5090 Vanguard", Desenho::Vanguard),
];

const NVIDIA: u32 = 0x10DE;
const MSI: u32 = 0x1462;

/// A unica placa vista funcionando.
fn conferida(ids: IdsPci) -> bool {
    (ids.dispositivo >> 16, ids.subsistema >> 16) == (0x2C05, 0x5315)
}

fn reconhecer(ids: IdsPci) -> Option<(&'static str, Desenho)> {
    let (chip, placa) = ((ids.dispositivo >> 16) as u16, (ids.subsistema >> 16) as u16);
    if ids.dispositivo & 0xFFFF != NVIDIA || ids.subsistema & 0xFFFF != MSI {
        return None;
    }
    PLACAS.iter().find(|p| (p.0, p.1) == (chip, placa)).map(|p| (p.2, p.3))
}

pub(super) fn descobrir(d: &mut Descoberta) {
    static GRAVACOES: Limite = Limite::novo();
    for (i, placa) in nvapi::placas().into_iter().enumerate() {
        let ids = placa.ids;
        if let Some((modelo, desenho)) = reconhecer(ids) {
            let i2c = I2cGpu::novo(Box::new(placa), &GRAVACOES, i as u32);
            d.controladores.push(Box::new(MsiGpu::nova(i2c, i, ids, modelo, desenho)));
        } else if ids.subsistema & 0xFFFF == MSI {
            d.avisos.push(format!("Placa de vídeo MSI ainda não suportada (PCI {:04X}/{:04X})", ids.dispositivo >> 16, ids.subsistema >> 16));
        }
    }
}

struct MsiGpu {
    i2c: I2cGpu,
    ids: IdsPci,
    desenho: Desenho,
    info: InfoDispositivo,
    historico: Historico,
}

impl MsiGpu {
    fn nova(i2c: I2cGpu, indice: usize, ids: IdsPci, modelo: &str, desenho: Desenho) -> Self {
        let zonas = desenho.zonas().iter().map(|(id, nome, leds)| Zona { id: (*id).into(), nome: (*nome).into(), leds: linha(leds.len() as u16), redimensionavel: None, ..Default::default() }).collect();
        let info = InfoDispositivo {
            id: format!("msi-gpu:{indice}:{:04x}{:04x}", ids.dispositivo >> 16, ids.subsistema >> 16),
            nome: format!("MSI {modelo}"),
            fabricante: "MSI".into(),
            modelo: modelo.into(),
            tipo: TipoDispositivo::PlacaVideo,
            conexao: "I2C da GPU".into(),
            firmware: None,
            zonas,
            capacidades: Capacidades { fps_max: FPS_MAX, grava_inicializacao: true, testado: conferida(ids), exige_confirmacao: !conferida(ids), ..Default::default() },
        };
        Self { i2c, ids, desenho, info, historico: Historico::default() }
    }

    fn configurar(&mut self, passos: &[(u8, u8)]) -> Resultado<()> {
        for (registrador, valor) in passos {
            self.i2c.escrever(*registrador, &[*valor])?;
            std::thread::sleep(PAUSA);
        }
        Ok(())
    }

    /// Bloco completo: 1, depois (indice, r, g, b, 1) para cada LED na ordem do chip.
    fn bloco(&self, cores: &[Cor]) -> Vec<u8> {
        let mut b = vec![0; 1 + cores.len() * 5];
        b[0] = 1;
        let indices = self.desenho.zonas().iter().flat_map(|z| z.2);
        for (i, c) in indices.zip(cores) {
            let em = 1 + *i as usize * 5;
            b[em..em + 5].copy_from_slice(&[*i, c.r, c.g, c.b, 1]);
        }
        b
    }
}

impl Controlador for MsiGpu {
    fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    fn iniciar(&mut self) -> Resultado<()> {
        self.historico.esquecer();
        self.configurar(&[(REG_SOFTWARE, 1), (REG_ZONA_UNICA, 0), (REG_LED_A_LED, 0)])
    }

    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool> {
        let bloco = self.bloco(&achatar(&self.info, quadro)?);
        if self.historico.decidir(&bloco) == Envio::Nada {
            return Ok(false);
        }
        if let Err(e) = self.i2c.escrever(REG_CORES, &bloco) {
            self.historico.esquecer();
            return Err(e);
        }
        self.historico.enviado(bloco);
        Ok(true)
    }

    fn gravar_inicializacao(&mut self, cor: Cor) -> Resultado<()> {
        self.i2c.pode_gravar()?;
        self.historico.esquecer();
        self.configurar(&[
            (REG_SOFTWARE, 1),
            (REG_ZONA_UNICA, 1),
            (REG_EFEITO, 0),
            (REG_MODO, MODO_PARADO),
            (REG_COR, cor.r),
            (REG_COR + 1, cor.g),
            (REG_COR + 2, cor.b),
            (REG_BRILHO, BRILHO_MAXIMO),
            (REG_VELOCIDADE, 0),
            (REG_MODO, MODO_ESTATICO),
        ])?;
        self.i2c.gravar_permanente()?;
        // Os fontes nao dizem quanto a gravacao demora; esta pausa evita falar com o chip no meio dela.
        std::thread::sleep(PAUSA * 10);
        Ok(())
    }

    fn estatisticas(&mut self) -> Vec<Estatistica> {
        let Some(m) = nvml().and_then(|n| n.por_pci(self.ids.dispositivo, self.ids.subsistema)) else { return Vec::new() };
        let vram = m.vram_usada_mb.zip(m.vram_total_mb).map(|(u, t)| format!("{:.1} de {} GB", u as f32 / 1024.0, (t as f32 / 1024.0).round()).replace('.', ","));
        [
            ("Temperatura", m.temperatura_c.map(|v| format!("{v:.0} °C"))),
            ("Uso", m.uso.map(|v| format!("{v:.0}%"))),
            ("Fans", m.fan.map(|v| format!("{v:.0}%"))),
            ("Potência", m.potencia_w.map(|v| format!("{v:.0} W"))),
            ("Memória", vram),
        ]
        .into_iter()
        .filter_map(|(rotulo, valor)| Some(Estatistica::nova(rotulo, valor?)))
        .collect()
    }
}

#[cfg(test)]
mod testes {
    use super::nvapi::{TransporteGpu, MAX_LEDS};
    use super::*;
    use crate::ErroHw;
    use std::sync::{Arc, Mutex};

    type Escritas = Vec<(u8, Vec<u8>)>;

    #[derive(Clone, Default)]
    struct Falsa {
        escritas: Arc<Mutex<Escritas>>,
        falhas: Arc<Mutex<u32>>,
    }

    impl TransporteGpu for Falsa {
        fn enviar(&mut self, registrador: u8, dados: &[u8]) -> Resultado<()> {
            let mut f = self.falhas.lock().unwrap();
            if *f > 0 {
                *f -= 1;
                return Err(ErroHw::Falha("teste".into()));
            }
            self.escritas.lock().unwrap().push((registrador, dados.to_vec()));
            Ok(())
        }
    }

    impl Falsa {
        fn tirar(&self) -> Escritas {
            std::mem::take(&mut self.escritas.lock().unwrap())
        }
    }

    const IDS: IdsPci = IdsPci { dispositivo: 0x2C05_10DE, subsistema: 0x5315_1462 };

    fn gpu(desenho: Desenho) -> (Falsa, MsiGpu) {
        let f = Falsa::default();
        let i2c = I2cGpu::novo(Box::new(f.clone()), Box::leak(Box::new(Limite::novo())), 0);
        (f, MsiGpu::nova(i2c, 0, IDS, "RTX 5070 Ti Gaming Trio", desenho))
    }

    #[test]
    fn so_placas_da_lista() {
        assert_eq!(reconhecer(IDS), Some(("RTX 5070 Ti Gaming Trio", Desenho::Trio)));
        for (dispositivo, subsistema) in [(0x2C05_10DE, 0x5315_1043), (0x2C05_1002, 0x5315_1462), (0x2C05_10DE, 0x5316_1462), (0x2704_10DE, 0x5110_1462), (0, 0)] {
            assert_eq!(reconhecer(IdsPci { dispositivo, subsistema }), None);
        }
    }

    #[test]
    fn placa_nao_testada_exige_confirmacao_e_criar_nao_escreve() {
        for (chip, placa, modelo, desenho) in PLACAS {
            let f = Falsa::default();
            let i2c = I2cGpu::novo(Box::new(f.clone()), Box::leak(Box::new(Limite::novo())), 0);
            let ids = IdsPci { dispositivo: u32::from(chip) << 16 | NVIDIA, subsistema: u32::from(placa) << 16 | MSI };
            let g = MsiGpu::nova(i2c, 0, ids, modelo, desenho);
            assert_eq!(g.info().capacidades.exige_confirmacao, ids != IDS, "{modelo}");
            assert!(f.tirar().is_empty());
        }
    }
    #[test]
    fn indices_de_cada_desenho_sao_completos() {
        for d in [Desenho::Trio, Desenho::Suprim, Desenho::Vanguard] {
            let mut i: Vec<usize> = d.zonas().iter().flat_map(|z| z.2).map(|i| *i as usize).collect();
            i.sort();
            assert!(i.len() <= MAX_LEDS);
            assert_eq!(i, (0..i.len()).collect::<Vec<_>>(), "{d:?}");
            let (f, mut g) = gpu(d);
            g.aplicar(&Quadro::uniforme(g.info(), Cor::nova(1, 2, 3))).unwrap();
            assert_eq!(f.tirar()[0].1.len(), 1 + i.len() * 5);
        }
    }

    #[test]
    fn quadro_vira_um_bloco_so() {
        let (f, mut g) = gpu(Desenho::Trio);
        assert!(g.info().capacidades.testado);
        g.iniciar().unwrap();
        assert_eq!(f.tirar(), [(0x46, vec![1]), (0x06, vec![0]), (0x20, vec![0])]);
        let mut q = Quadro::uniforme(g.info(), Cor::nova(1, 2, 3));
        q.zonas[1][2] = Cor::nova(7, 8, 9);
        assert_eq!(g.aplicar(&q), Ok(true));
        let e = f.tirar();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].0, 0x04);
        assert_eq!(e[0].1.len(), 31);
        assert_eq!(e[0].1[..6], [1, 0, 1, 2, 3, 1]);
        assert_eq!(e[0].1[26..], [5, 7, 8, 9, 1]);
        assert_eq!(g.aplicar(&q), Ok(false));
        assert!(f.tirar().is_empty());
        assert!(g.aplicar(&Quadro::default()).is_err());
    }

    #[test]
    fn falha_isolada_e_repetida_e_falha_seguida_vira_erro() {
        let (f, mut g) = gpu(Desenho::Trio);
        let q = Quadro::uniforme(g.info(), Cor::nova(1, 2, 3));
        *f.falhas.lock().unwrap() = 1;
        assert_eq!(g.aplicar(&q), Ok(true));
        let q = Quadro::uniforme(g.info(), Cor::nova(4, 5, 6));
        *f.falhas.lock().unwrap() = 2;
        assert!(g.aplicar(&q).is_err());
        assert_eq!(g.aplicar(&q), Ok(true));
    }

    #[test]
    fn so_a_inicializacao_grava_na_placa() {
        let (f, mut g) = gpu(Desenho::Trio);
        g.iniciar().unwrap();
        for i in 0..=255 {
            g.aplicar(&Quadro::uniforme(g.info(), Cor::nova(i, i, i))).unwrap();
        }
        assert!(f.tirar().iter().all(|e| e.0 != 0x3F));
        assert!(matches!(g.i2c.escrever(0x3F, &[0]), Err(ErroHw::Recusado(_))));

        g.gravar_inicializacao(Cor::nova(10, 20, 30)).unwrap();
        let e: Vec<(u8, u8)> = f.tirar().iter().map(|(r, d)| (*r, d[0])).collect();
        assert_eq!(e, [(0x46, 1), (0x06, 1), (0x2E, 0), (0x22, 0x1C), (0x30, 10), (0x31, 20), (0x32, 30), (0x36, 0x64), (0x38, 0), (0x22, 0x13), (0x3F, 0)]);
        assert!(matches!(g.gravar_inicializacao(Cor::nova(1, 1, 1)), Err(ErroHw::Recusado(_))), "limite de 10 s");
        assert!(f.tirar().is_empty());
    }

    #[test]
    fn falha_na_configuracao_nao_grava() {
        let (f, mut g) = gpu(Desenho::Trio);
        *f.falhas.lock().unwrap() = 2;
        assert!(g.gravar_inicializacao(Cor::nova(10, 20, 30)).is_err());
        assert!(f.tirar().iter().all(|e| e.0 != 0x3F));
    }
}
