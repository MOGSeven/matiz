//! Copia fiel do formato do PC de referencia, sem tocar em hardware. Serve para testes e para a interface.
use crate::{Controlador, ErroHw, Resultado};
use matiz_nucleo::{Capacidades, Cor, Estatistica, Iluminacao, InfoDispositivo, Led, Quadro, TipoDispositivo, TipoEfeito, Zona};

pub struct Simulado {
    info: InfoDispositivo,
    ultimo: Option<Quadro>,
    firmware: Option<Vec<Iluminacao>>,
    faixas: std::collections::HashMap<String, Iluminacao>,
}

/// LEDs em linha, com x de 0 a 1.
pub fn linha(quantidade: u16) -> Vec<Led> {
    (0..quantidade).map(|i| Led { nome: format!("LED {}", i + 1), x: if quantidade > 1 { i as f32 / (quantidade - 1) as f32 } else { 0.5 }, y: 0.5 }).collect()
}

/// Efeitos que o chip da placa-mae MSI executa sozinho.
const CHIP: [TipoEfeito; 13] = [
    TipoEfeito::Fixo,
    TipoEfeito::Respiracao,
    TipoEfeito::OndaArcoIris,
    TipoEfeito::Cometa,
    TipoEfeito::RodaCores,
    TipoEfeito::Batimento,
    TipoEfeito::CicloCores,
    TipoEfeito::OndaCores,
    TipoEfeito::Perseguicao,
    TipoEfeito::Varredura,
    TipoEfeito::Empilhar,
    TipoEfeito::Fogo,
    TipoEfeito::Relampago,
];

/// Efeitos que a faixa superior do AULA executa sozinha.
const FAIXA: [TipoEfeito; 5] = [TipoEfeito::Fixo, TipoEfeito::OndaArcoIris, TipoEfeito::CicloCores, TipoEfeito::Respiracao, TipoEfeito::Varredura];

fn zona(id: &str, nome: &str, leds: u16, redimensionavel: Option<(u16, u16)>) -> Zona {
    Zona { id: id.into(), nome: nome.into(), leds: linha(leds), redimensionavel, ..Default::default() }
}

pub fn criar() -> Vec<Box<dyn Controlador>> {
    let base = |id: &str, nome: &str, fabricante: &str, modelo: &str, tipo, zonas, capacidades| InfoDispositivo {
        id: id.into(),
        nome: nome.into(),
        fabricante: fabricante.into(),
        modelo: modelo.into(),
        tipo,
        conexao: "Simulado".into(),
        firmware: Some("0.0".into()),
        zonas,
        capacidades,
    };
    let comum = Capacidades { fps_max: 30, grava_inicializacao: true, testado: true, ..Default::default() };
    let mut lista = vec![
        base(
            "simulado:placa",
            "MSI PRO B650M-P",
            "MSI",
            "PRO B650M-P (MS-7E27)",
            TipoDispositivo::PlacaMae,
            vec![
                zona("jrainbow1", "Fans (JRAINBOW1)", 60, Some((1, 200))),
                zona("jrainbow2", "JRAINBOW2", 60, Some((1, 200))),
                zona("jrgb1", "Fita 12 V (JRGB1)", 1, None),
                zona("jrgb2", "Fita 12 V (JRGB2)", 1, None),
            ],
            Capacidades {
                evita_quadro_a_quadro: true,
                efeitos_firmware: CHIP.to_vec(),
                ..comum.clone()
            },
        ),
        base("simulado:gpu", "MSI RTX 5070 Ti Gaming Trio", "MSI", "RTX 5070 Ti", TipoDispositivo::PlacaVideo, vec![zona("logo", "Logo", 3, None), zona("fans", "Faixa dos fans", 3, None)], comum.clone()),
    ];
    for (i, slot) in ["A2", "B2"].iter().enumerate() {
        lista.push(base(&format!("simulado:ram{i}"), &format!("XPG Lancer RGB ({slot})"), "ADATA", "AX5U6000C3016G", TipoDispositivo::Memoria, vec![zona("pente", "Pente", 8, None)], Capacidades { fps_max: 12, envio_custoso: true, ..comum.clone() }));
    }
    let teclas: Vec<Led> = (0..5).flat_map(|l| (0..15).map(move |c| Led { nome: format!("Tecla {}", l * 15 + c + 1), x: c as f32 / 14.0, y: l as f32 / 4.0 })).take(68).collect();
    lista.push(base(
        "simulado:teclado",
        "AULA Hero 68 HE",
        "AULA",
        "HERO 68 HE",
        TipoDispositivo::Teclado,
        vec![Zona { id: "teclas".into(), nome: "Teclas".into(), leds: teclas, ..Default::default() }, Zona { efeitos_firmware: FAIXA.to_vec(), ..zona("faixa", "Faixa superior", 1, None) }],
        comum,
    ));
    lista.into_iter().map(|info| Box::new(Simulado { info, ultimo: None, firmware: None, faixas: Default::default() }) as Box<dyn Controlador>).collect()
}

impl Controlador for Simulado {
    fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    fn iniciar(&mut self) -> Resultado<()> {
        self.ultimo = None;
        self.firmware = None;
        Ok(())
    }

    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool> {
        let ok = quadro.zonas.len() == self.info.zonas.len() && quadro.zonas.iter().zip(&self.info.zonas).all(|(q, z)| q.len() == z.leds.len());
        if !ok {
            return Err(ErroHw::Falha("quadro com tamanho errado".into()));
        }
        if self.ultimo.as_ref() == Some(quadro) {
            return Ok(false);
        }
        self.firmware = None;
        self.ultimo = Some(quadro.clone());
        Ok(true)
    }

    fn aplicar_firmware(&mut self, zonas: &[Iluminacao]) -> Resultado<bool> {
        let suportados = &self.info.capacidades.efeitos_firmware;
        if zonas.len() != self.info.zonas.len() || zonas.iter().any(|z| !suportados.contains(&z.efeito)) {
            return Err(ErroHw::NaoSuportado);
        }
        if self.firmware.as_deref() == Some(zonas) {
            return Ok(false);
        }
        self.ultimo = None;
        self.firmware = Some(zonas.to_vec());
        Ok(true)
    }

    fn aplicar_zona_firmware(&mut self, zona: usize, i: &Iluminacao) -> Resultado<bool> {
        let z = self.info.zonas.get(zona).filter(|z| z.efeitos_firmware.contains(&i.efeito)).ok_or(ErroHw::NaoSuportado)?;
        Ok(self.faixas.insert(z.id.clone(), i.clone()).as_ref() != Some(i))
    }

    fn gravar_inicializacao(&mut self, _cor: Cor) -> Resultado<()> {
        if self.info.capacidades.grava_inicializacao {
            Ok(())
        } else {
            Err(ErroHw::NaoSuportado)
        }
    }

    fn redimensionar(&mut self, zona: &str, leds: u16) -> Resultado<()> {
        let z = self.info.zonas.iter_mut().find(|z| z.id == zona).ok_or(ErroHw::NaoSuportado)?;
        let (min, max) = z.redimensionavel.ok_or(ErroHw::NaoSuportado)?;
        z.leds = linha(leds.clamp(min, max));
        self.ultimo = None;
        self.firmware = None;
        Ok(())
    }

    fn estatisticas(&mut self) -> Vec<Estatistica> {
        vec![Estatistica::nova("Modo", "simulado")]
    }
}