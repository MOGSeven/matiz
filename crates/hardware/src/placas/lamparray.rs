//! LampArray: o padrao aberto "HID Lighting and Illumination", o mesmo da Iluminacao Dinamica do Windows.
//!
//! Posicao e tamanho de cada campo vem do descritor do dispositivo; nada aqui supoe um fabricante.
use super::{conferir_quadro, Repeticao};
use crate::hid::{Campo, InterfaceHid, Transporte};
use crate::{Controlador, ErroHw, Resultado};
use matiz_nucleo::{Capacidades, Cor, InfoDispositivo, Led, Quadro, TipoDispositivo, Zona};

/// Acima disto a consulta inicial, lampada por lampada, atrasaria demais a descoberta.
const MAX_LAMPADAS: u32 = 512;
const TENTATIVAS: usize = 3;

// Usages da pagina 0x59 (HID Usage Tables). As colecoes identificam os relatorios.
const ATRIBUTOS: u16 = 0x02;
const PEDIDO: u16 = 0x20;
const RESPOSTA: u16 = 0x22;
const VARIAS: u16 = 0x50;
const FAIXA: u16 = 0x60;
const CONTROLE: u16 = 0x70;

const QUANTIDADE: u16 = 0x03;
const LARGURA: u16 = 0x04;
const ALTURA: u16 = 0x05;
const TIPO: u16 = 0x07;
const INTERVALO_US: u16 = 0x08;
const ID_LAMPADA: u16 = 0x21;
const POS_X: u16 = 0x23;
const POS_Y: u16 = 0x24;
const NIVEIS_INTENSIDADE: u16 = 0x2B;
/// Vermelho, verde, azul e intensidade.
const CANAIS: [u16; 4] = [0x51, 0x52, 0x53, 0x54];
const SINALIZADORES: u16 = 0x55;
const INICIO: u16 = 0x61;
const FIM: u16 = 0x62;
const AUTONOMO: u16 = 0x71;

/// Sinalizador que manda mostrar tudo o que foi enviado ate aqui.
const CONCLUIR: u32 = 1;

/// Campos e tamanhos declarados dos relatorios.
struct Mapa(Vec<Campo>, Vec<(u8, usize)>);

impl Mapa {
    fn achar(&self, colecao: u16, usage: u16, indice: usize) -> Option<&Campo> {
        self.0.iter().filter(|c| c.colecao == colecao && c.usage == usage && (1..=32).contains(&c.bits)).nth(indice)
    }

    fn quantos(&self, colecao: u16, usage: u16) -> usize {
        self.0.iter().filter(|c| c.colecao == colecao && c.usage == usage).count()
    }

    /// Relatorio zerado, com o id, do tamanho declarado. Sem essa informacao, do tamanho que os campos ocupam.
    fn relatorio(&self, colecao: u16) -> Option<Vec<u8>> {
        let id = self.0.iter().find(|c| c.colecao == colecao)?.relatorio;
        let fim = self.0.iter().filter(|c| c.relatorio == id).map(|c| c.bit + c.bits).max()?;
        let declarado = self.1.iter().find(|(i, _)| *i == id).map_or(0, |(_, n)| *n);
        let mut v = vec![0u8; fim.div_ceil(8).max(declarado).max(1)];
        v[0] = id;
        Some(v)
    }

    fn ler(&self, r: &[u8], colecao: u16, usage: u16) -> Option<u32> {
        let c = self.achar(colecao, usage, 0)?;
        if r.first() != Some(&c.relatorio) {
            return None;
        }
        (0..c.bits).try_fold(0u32, |v, i| {
            let b = c.bit + i;
            Some(v | u32::from(r.get(b / 8)? >> (b % 8) & 1) << i)
        })
    }

    fn gravar(&self, r: &mut [u8], colecao: u16, usage: u16, indice: usize, valor: u32) -> Option<()> {
        let c = self.achar(colecao, usage, indice)?;
        for i in 0..c.bits {
            let b = c.bit + i;
            let byte = r.get_mut(b / 8)?;
            *byte = *byte & !(1 << (b % 8)) | ((valor >> i & 1) as u8) << (b % 8);
        }
        Some(())
    }
}

pub struct Lampadas {
    t: Box<dyn Transporte>,
    mapa: Mapa,
    info: InfoDispositivo,
    /// Intensidade maxima de cada lampada.
    intensidade: Vec<u32>,
    ultimo: Option<Quadro>,
    repeticao: Repeticao,
}

pub fn interessa(i: &InterfaceHid) -> bool {
    i.caps.usage_page == 0x59 && i.caps.usage == 0x01
}

fn tipo(especie: u32) -> (TipoDispositivo, &'static str) {
    match especie {
        1 => (TipoDispositivo::Teclado, "Teclado"),
        2 => (TipoDispositivo::Mouse, "Mouse"),
        5 => (TipoDispositivo::Fita, "Iluminação de ambiente"),
        7 => (TipoDispositivo::Outro, "Gabinete"),
        11 => (TipoDispositivo::Headset, "Headset"),
        _ => (TipoDispositivo::Outro, "Dispositivo com luz"),
    }
}

impl Lampadas {
    /// Pergunta ao dispositivo quantas lampadas tem e onde ficam. `None` se os dados nao fizerem sentido: alguns
    /// receptores sem fio anunciam o protocolo com zero lampadas.
    pub fn consultar(mut t: Box<dyn Transporte>, i: &InterfaceHid) -> Option<Self> {
        let m = Mapa(i.campos.clone(), i.caps.features.clone());
        let vagas = m.quantos(VARIAS, ID_LAMPADA);
        let completo = vagas > 0 && CANAIS.iter().all(|c| m.quantos(VARIAS, *c) >= vagas) && m.achar(CONTROLE, AUTONOMO, 0).is_some() && m.achar(PEDIDO, ID_LAMPADA, 0).is_some();
        let tamanho = t.caps().feature;
        let atributos = m.relatorio(ATRIBUTOS)?;
        if !completo || atributos.len() > tamanho {
            return None;
        }
        let a = t.ler_feature(atributos[0], tamanho).ok()?;
        let total = m.ler(&a, ATRIBUTOS, QUANTIDADE).filter(|n| (1..=MAX_LAMPADAS).contains(n))?;
        let medida = |u| m.ler(&a, ATRIBUTOS, u).unwrap_or(0);
        let (largura, altura) = (medida(LARGURA), medida(ALTURA));
        let (tipo, nome) = tipo(medida(TIPO));
        let fps_max = 1_000_000u32.checked_div(medida(INTERVALO_US)).unwrap_or(30).clamp(1, 30) as u8;

        let (mut leds, mut intensidade) = (Vec::new(), Vec::new());
        for n in 0..total {
            let r = Self::atributos_da_lampada(t.as_mut(), &m, n, tamanho)?;
            let normal = |u, max: u32| m.ler(&r, RESPOSTA, u).filter(|_| max > 0).map_or(0.5, |v| (v as f32 / max as f32).clamp(0.0, 1.0));
            leds.push(Led { nome: format!("Lâmpada {}", n + 1), x: normal(POS_X, largura), y: normal(POS_Y, altura) });
            intensidade.push(if m.ler(&r, RESPOSTA, NIVEIS_INTENSIDADE) == Some(1) { 1 } else { 255 });
        }
        let produto = if i.produto.is_empty() { nome.to_string() } else { i.produto.clone() };
        let info = InfoDispositivo {
            id: format!("lamparray:{:04x}:{:04x}:{}", i.vid, i.pid, i.chave()),
            nome: produto.clone(),
            fabricante: format!("USB {:04X}", i.vid),
            modelo: produto,
            tipo,
            conexao: "USB (LampArray)".into(),
            firmware: Some(format!("{:x}.{:02x}", i.versao >> 8, i.versao & 0xFF)),
            zonas: vec![Zona { id: "lampadas".into(), nome: "LEDs".into(), leds, redimensionavel: None, ..Default::default() }],
            capacidades: Capacidades { fps_max, ..Default::default() },
        };
        Some(Self { t, mapa: m, info, intensidade, ultimo: None, repeticao: Repeticao::default() })
    }

    /// O Windows pode estar fazendo a mesma consulta; por isso a resposta so vale se for da lampada pedida.
    fn atributos_da_lampada(t: &mut dyn Transporte, m: &Mapa, n: u32, tamanho: usize) -> Option<Vec<u8>> {
        let mut pedido = m.relatorio(PEDIDO)?;
        m.gravar(&mut pedido, PEDIDO, ID_LAMPADA, 0, n)?;
        let id = m.relatorio(RESPOSTA)?[0];
        (0..TENTATIVAS).find_map(|_| {
            t.enviar_feature(&pedido).ok()?;
            let r = t.ler_feature(id, tamanho).ok()?;
            (m.ler(&r, RESPOSTA, ID_LAMPADA) == Some(n)).then_some(r)
        })
    }

    fn gravar_cor(&self, r: &mut [u8], colecao: u16, vaga: usize, cor: Cor, intensidade: u32) -> Option<()> {
        for (canal, v) in CANAIS.into_iter().zip([cor.r.into(), cor.g.into(), cor.b.into(), intensidade]) {
            self.mapa.gravar(r, colecao, canal, vaga, v)?;
        }
        Some(())
    }

    /// Uma cor em tudo, com um unico pacote.
    fn pacote_faixa(&self, cor: Cor) -> Option<Vec<u8>> {
        let mut r = self.mapa.relatorio(FAIXA)?;
        self.mapa.gravar(&mut r, FAIXA, SINALIZADORES, 0, CONCLUIR)?;
        self.mapa.gravar(&mut r, FAIXA, INICIO, 0, 0)?;
        self.mapa.gravar(&mut r, FAIXA, FIM, 0, self.intensidade.len() as u32 - 1)?;
        self.gravar_cor(&mut r, FAIXA, 0, cor, *self.intensidade.iter().min()?)?;
        Some(r)
    }

    fn pacotes(&self, cores: &[Cor]) -> Option<Vec<Vec<u8>>> {
        let uniforme = cores.first().filter(|c| cores.iter().all(|o| o == *c) && self.intensidade.windows(2).all(|w| w[0] == w[1]));
        if let Some(p) = uniforme.and_then(|c| self.pacote_faixa(*c)) {
            return Some(vec![p]);
        }
        let vagas = self.mapa.quantos(VARIAS, ID_LAMPADA);
        let blocos = cores.len().div_ceil(vagas);
        cores
            .chunks(vagas)
            .enumerate()
            .map(|(b, cores)| {
                let mut r = self.mapa.relatorio(VARIAS)?;
                self.mapa.gravar(&mut r, VARIAS, QUANTIDADE, 0, cores.len() as u32)?;
                // So o ultimo pacote manda mostrar, para o quadro inteiro trocar de uma vez.
                self.mapa.gravar(&mut r, VARIAS, SINALIZADORES, 0, if b + 1 == blocos { CONCLUIR } else { 0 })?;
                for (vaga, cor) in cores.iter().enumerate() {
                    let n = b * vagas + vaga;
                    self.mapa.gravar(&mut r, VARIAS, ID_LAMPADA, vaga, n as u32)?;
                    self.gravar_cor(&mut r, VARIAS, vaga, *cor, *self.intensidade.get(n)?)?;
                }
                Some(r)
            })
            .collect()
    }
}

impl Controlador for Lampadas {
    fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    /// Desliga o efeito proprio do dispositivo. Ele volta sozinho quando o dispositivo e religado.
    fn iniciar(&mut self) -> Resultado<()> {
        self.ultimo = None;
        self.repeticao.concluir();
        let mut r = self.mapa.relatorio(CONTROLE).ok_or(ErroHw::NaoSuportado)?;
        self.mapa.gravar(&mut r, CONTROLE, AUTONOMO, 0, 0).ok_or(ErroHw::NaoSuportado)?;
        self.t.enviar_feature(&r)
    }

    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool> {
        conferir_quadro(&self.info, quadro)?;
        let agora = self.t.agora();
        let igual = self.ultimo.as_ref() == Some(quadro);
        if igual && !self.repeticao.vencida(agora) {
            return Ok(false);
        }
        self.ultimo = None;
        let cores = quadro.zonas.first().map_or(&[][..], Vec::as_slice);
        for p in self.pacotes(cores).ok_or(ErroHw::NaoSuportado)? {
            self.t.enviar_feature(&p)?;
        }
        self.ultimo = Some(quadro.clone());
        if igual {
            self.repeticao.concluir();
        } else {
            self.repeticao.armar(agora);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::hid::falso::Falso;
    use crate::hid::Caps;

    const VERDE: Cor = Cor::nova(0, 255, 0);

    /// Leiaute do exemplo publico da especificacao: relatorios 1 a 6 e 8 lampadas por pacote.
    fn leiaute() -> Vec<Campo> {
        let mut v = Vec::new();
        let mut por = |relatorio: u8, colecao: u16, campos: &[(u16, usize)]| {
            let mut bit = 8;
            for &(usage, bits) in campos {
                v.push(Campo { relatorio, colecao, usage, bit, bits });
                bit += bits;
            }
        };
        por(1, ATRIBUTOS, &[(QUANTIDADE, 16), (LARGURA, 32), (ALTURA, 32), (0x06, 32), (TIPO, 32), (INTERVALO_US, 32)]);
        por(2, PEDIDO, &[(ID_LAMPADA, 16)]);
        por(3, RESPOSTA, &[(ID_LAMPADA, 16), (POS_X, 32), (POS_Y, 32), (0x25, 32), (0x27, 32), (0x26, 32), (0x28, 8), (0x29, 8), (0x2A, 8), (NIVEIS_INTENSIDADE, 8), (0x2C, 8), (0x2D, 8)]);
        let mut varias = vec![(QUANTIDADE, 8), (SINALIZADORES, 8)];
        varias.extend([(ID_LAMPADA, 16); 8]);
        varias.extend((0..8).flat_map(|_| CANAIS.map(|c| (c, 8))));
        por(4, VARIAS, &varias);
        por(5, FAIXA, &[(SINALIZADORES, 8), (INICIO, 16), (FIM, 16), (CANAIS[0], 8), (CANAIS[1], 8), (CANAIS[2], 8), (CANAIS[3], 8)]);
        por(6, CONTROLE, &[(AUTONOMO, 8)]);
        v
    }

    fn interface() -> InterfaceHid {
        InterfaceHid { vid: 0x046D, pid: 0xC54D, serie: "L1".into(), caps: Caps { usage_page: 0x59, usage: 1, feature: 51, features: vec![(1, 23), (2, 3), (3, 29), (4, 51), (5, 10), (6, 2)], ..Default::default() }, campos: leiaute(), ..Default::default() }
    }

    fn resposta(n: u16, x: u32, niveis: u8) -> Vec<u8> {
        let mut r = vec![3];
        r.extend(n.to_le_bytes());
        r.extend(x.to_le_bytes());
        r.resize(1 + 2 + 20, 0);
        r.extend([255, 255, 255, niveis, 1, 0]);
        r
    }

    fn falso(total: u16, niveis: u8) -> Falso {
        let f = Falso::novo(interface().caps);
        let mut a = vec![1];
        a.extend(total.to_le_bytes());
        for v in [1000u32, 0, 0, 1, 50_000] {
            a.extend(v.to_le_bytes());
        }
        f.estado().features.insert(1, a);
        f.estado().reacao = Some(Box::new(move |d| {
            (d[0] == 2).then(|| {
                let n = u16::from_le_bytes([d[1], d[2]]);
                (3, resposta(n, u32::from(n) * 100, niveis))
            })
        }));
        f
    }

    fn criar(total: u16) -> (Lampadas, Falso) {
        let f = falso(total, 255);
        let l = Lampadas::consultar(Box::new(f.clone()), &interface()).unwrap();
        f.tomar();
        (l, f)
    }

    #[test]
    fn le_atributos_e_posicoes() {
        let (l, _) = criar(10);
        let i = l.info();
        assert_eq!((i.tipo, i.zonas[0].leds.len(), i.capacidades.fps_max, i.capacidades.testado), (TipoDispositivo::Teclado, 10, 20, false));
        assert_eq!(i.id, "lamparray:046d:c54d:L1");
        assert_eq!((i.zonas[0].leds[3].x, i.zonas[0].leds[3].y), (0.3, 0.5));
    }

    #[test]
    fn dados_incoerentes_sao_ignorados() {
        let tentar = |f: Falso, i: &InterfaceHid| Lampadas::consultar(Box::new(f), i).is_none();
        assert!(tentar(falso(0, 255), &interface()));
        assert!(tentar(falso(60_000, 255), &interface()));
        let f = falso(4, 255);
        f.estado().features.insert(1, vec![1, 4]);
        assert!(tentar(f, &interface()));
        // Resposta sempre da lampada errada.
        let f = falso(4, 255);
        f.estado().reacao = Some(Box::new(|d| (d[0] == 2).then(|| (3, resposta(9, 0, 255)))));
        assert!(tentar(f, &interface()));
        assert!(tentar(Falso::novo(interface().caps), &interface()));
        let mut i = interface();
        i.campos.clear();
        assert!(tentar(falso(4, 255), &i));
        i.campos = leiaute().into_iter().filter(|c| c.colecao != CONTROLE).collect();
        assert!(tentar(falso(4, 255), &i));
    }

    #[test]
    fn iniciar_desliga_o_modo_autonomo() {
        let (mut l, f) = criar(4);
        l.iniciar().unwrap();
        assert_eq!(f.escritas(), [vec![6, 0]]);
    }

    #[test]
    fn cor_unica_usa_um_pacote_de_faixa() {
        let (mut l, f) = criar(10);
        let q = Quadro::uniforme(l.info(), VERDE);
        assert_eq!(l.aplicar(&q), Ok(true));
        let p = vec![5, 1, 0, 0, 9, 0, 0, 255, 0, 255];
        assert_eq!(f.escritas(), std::slice::from_ref(&p));
        assert_eq!(l.aplicar(&q), Ok(false));
        f.avancar(1000);
        assert_eq!(l.aplicar(&q), Ok(true));
        assert_eq!(f.escritas(), [p]);
        f.avancar(9000);
        assert_eq!(l.aplicar(&q), Ok(false));
    }

    #[test]
    fn cores_diferentes_vao_em_blocos() {
        let (mut l, f) = criar(10);
        let cor = |n: usize| Cor::nova(n as u8 + 1, 0, 200);
        l.aplicar(&Quadro { zonas: vec![(0..10).map(cor).collect()] }).unwrap();
        let bloco = |ids: std::ops::Range<usize>, sinal: u8| {
            let mut v = vec![4, ids.len() as u8, sinal];
            ids.clone().for_each(|n| v.extend((n as u16).to_le_bytes()));
            v.resize(3 + 16, 0);
            ids.for_each(|n| v.extend([n as u8 + 1, 0, 200, 255]));
            v.resize(51, 0);
            v
        };
        assert_eq!(f.escritas(), [bloco(0..8, 0), bloco(8..10, 1)]);
    }

    #[test]
    fn intensidade_de_um_nivel_e_erro_de_envio() {
        let f = falso(2, 1);
        let mut l = Lampadas::consultar(Box::new(f.clone()), &interface()).unwrap();
        f.tomar();
        let q = Quadro::uniforme(l.info(), VERDE);
        f.estado().falha = Some(ErroHw::Desconectado);
        assert_eq!(l.aplicar(&q), Err(ErroHw::Desconectado));
        assert_eq!(l.aplicar(&q), Ok(true));
        assert_eq!(f.escritas(), [vec![5, 1, 0, 0, 1, 0, 0, 255, 0, 1]]);
    }
}
