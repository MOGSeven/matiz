//! Descobre, com perguntas sobre cores, o que esta ligado em uma saida de LEDs. So contas: nada aqui fala com o servico.
//!
//! A ideia: pintar blocos de LEDs em cores diferentes e perguntar quais aparecem. Como os LEDs existentes sao sempre os
//! primeiros do fio, as cores vistas formam um comeco da sequencia, e cada resposta corta o intervalo possivel.
use matiz_nucleo::Cor;

/// Poucas cores, bem diferentes entre si mesmo em LEDs baratos, na ordem em que sao usadas.
pub const CORES: [(&str, Cor); 4] = [("vermelho", Cor { r: 255, g: 0, b: 0 }), ("azul", Cor { r: 0, g: 40, b: 255 }), ("verde", Cor { r: 0, g: 230, b: 30 }), ("amarelo", Cor { r: 255, g: 190, b: 0 })];

const BLOCO_INICIAL: u16 = 8;

/// Cor de teste como vai para os LEDs: abaixo do maximo, porque ainda nao se sabe quantos ha nem o que a saida aguenta.
pub fn de_teste(k: usize) -> Cor {
    CORES[k % CORES.len()].1.escalar(0.7)
}

/// O que foi pintado em uma pergunta: `apagados` LEDs pretos e depois `cores` blocos de `bloco` LEDs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pintura {
    pub apagados: u16,
    pub bloco: u16,
    pub cores: usize,
}

impl Pintura {
    pub fn leds(&self) -> Vec<Cor> {
        let mut v = vec![Cor::PRETO; usize::from(self.apagados)];
        for k in 0..self.cores {
            v.extend(std::iter::repeat_n(de_teste(k), usize::from(self.bloco)));
        }
        v
    }
}

/// Contagem em andamento: o total esta em `depois_de + 1 ..= ate`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Contagem {
    passos: Vec<(u16, u16)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Andamento {
    Continua,
    Achou(u16),
    /// Nenhuma cor logo na primeira pergunta: nao ha LED nesta saida.
    Nada,
    /// A resposta contradiz as anteriores. A contagem voltou ao inicio.
    Incoerente,
}

impl Contagem {
    pub fn nova(max: u16) -> Self {
        Self { passos: vec![(0, max.max(1))] }
    }

    fn atual(&self) -> (u16, u16) {
        self.passos.last().copied().unwrap_or((0, 1))
    }

    pub fn pergunta(&self) -> usize {
        self.passos.len()
    }

    pub fn pintura(&self) -> Pintura {
        let (depois_de, ate) = self.atual();
        let faltam = ate - depois_de;
        let mut bloco = faltam.div_ceil(CORES.len() as u16).max(1);
        if self.passos.len() == 1 {
            bloco = bloco.min(BLOCO_INICIAL);
        }
        Pintura { apagados: depois_de, bloco, cores: usize::from(faltam.div_ceil(bloco)).min(CORES.len()) }
    }

    /// `vistas`: quantas das cores aparecem, contando do comeco.
    pub fn responder(&mut self, vistas: usize) -> Andamento {
        let (depois_de, ate) = self.atual();
        let p = self.pintura();
        if vistas == 0 || vistas > p.cores {
            let primeira = self.passos.len() == 1 && vistas == 0;
            self.passos.truncate(1);
            return if primeira { Andamento::Nada } else { Andamento::Incoerente };
        }
        let antes = depois_de + p.bloco * (vistas as u16 - 1);
        // Viu todas: pode haver mais LEDs depois do ultimo bloco.
        let novo_ate = if vistas == p.cores { ate } else { antes + p.bloco };
        if novo_ate - antes == 1 {
            return Andamento::Achou(novo_ate);
        }
        self.passos.push((antes, novo_ate));
        Andamento::Continua
    }

    pub fn voltar(&mut self) -> bool {
        let pode = self.passos.len() > 1;
        if pode {
            self.passos.pop();
        }
        pode
    }
}

/// Giro da montagem quando o LED `topo` de um anel de `n` esta no ponto mais alto.
pub fn giro_com_topo(topo: u16, n: u16, invertida: bool) -> f32 {
    let v = f32::from(topo % n.max(1)) / f32::from(n.max(1));
    if invertida { v } else { (1.0 - v).rem_euclid(1.0) }
}

/// O inverso: qual LED esta no topo com este giro.
pub fn topo_do_giro(giro: f32, n: u16, invertida: bool) -> u16 {
    let v = if invertida { giro } else { 1.0 - giro };
    (v.rem_euclid(1.0) * f32::from(n)).round() as u16 % n.max(1)
}

/// LED um quarto de volta depois de `topo`, para perguntar o sentido.
pub fn um_quarto_depois(topo: u16, n: u16) -> u16 {
    (topo + (n + 2) / 4).checked_rem(n).unwrap_or(0)
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::{montagem, Forma, Montagem, TipoPeca};

    /// Quem olha para uma fita de `n` LEDs: quantas cores diferentes ve.
    fn ver(p: &Pintura, n: u16) -> usize {
        let leds = p.leds();
        let mut vistas: Vec<Cor> = leds.iter().take(n.into()).copied().filter(|c| *c != Cor::PRETO).collect();
        vistas.dedup();
        vistas.len()
    }

    #[test]
    fn acha_de_1_a_200_em_poucas_perguntas() {
        for max in [200, 120, 33, 9, 2] {
            for n in 1..=max {
                let mut c = Contagem::nova(max);
                let mut perguntas = 0;
                let achado = loop {
                    perguntas += 1;
                    assert!(perguntas <= 5, "{n} de {max}: perguntas demais");
                    let p = c.pintura();
                    assert!(p.leds().len() <= usize::from(max) + usize::from(p.bloco) && p.cores >= 1 && p.cores <= CORES.len());
                    match c.responder(ver(&p, n)) {
                        Andamento::Continua => {}
                        outro => break outro,
                    }
                };
                assert_eq!(achado, Andamento::Achou(n), "de {max}");
                if n <= 24 && max == 200 {
                    assert!(perguntas <= 3, "{n}: o caso comum precisa ser rapido, levou {perguntas}");
                }
            }
        }
    }

    #[test]
    fn comeca_com_blocos_de_oito_e_segue_com_pares() {
        let mut c = Contagem::nova(200);
        assert_eq!(c.pintura(), Pintura { apagados: 0, bloco: 8, cores: 4 });
        assert_eq!(c.responder(2), Andamento::Continua);
        assert_eq!(c.pintura(), Pintura { apagados: 8, bloco: 2, cores: 4 });
        assert_eq!(c.responder(4), Andamento::Continua);
        assert_eq!(c.pintura(), Pintura { apagados: 14, bloco: 1, cores: 2 });
        assert_eq!(c.responder(2), Andamento::Achou(16));
    }

    #[test]
    fn nada_e_contradicao() {
        let mut c = Contagem::nova(200);
        assert_eq!(c.responder(0), Andamento::Nada);
        c.responder(1);
        assert_eq!(c.pergunta(), 2);
        assert_eq!(c.responder(0), Andamento::Incoerente, "ja tinha visto luz");
        assert_eq!(c.pergunta(), 1, "recomeca");
        assert_eq!(c.responder(9), Andamento::Incoerente);
        c.responder(3);
        assert!(c.voltar() && !c.voltar());
        assert_eq!(c.pintura().bloco, 8);
        assert_eq!(Contagem::nova(1).responder(1), Andamento::Achou(1));
    }

    #[test]
    fn led_escolhido_fica_no_topo_do_desenho() {
        for n in [3u16, 12, 16, 17, 60] {
            for invertida in [false, true] {
                for topo in 0..n {
                    let giro = giro_com_topo(topo, n, invertida);
                    assert_eq!(topo_do_giro(giro, n, invertida), topo);
                    let m = Montagem { peca: TipoPeca::Fan, forma: Forma::Anel, leds_por_peca: n, invertida, giro, ..Default::default() };
                    let p = montagem::desenhar(&m);
                    let (x, y) = p[usize::from(topo)];
                    assert!((x - 0.5).abs() < 1e-3 && y < 1e-3, "{n} {topo} {invertida}: {x} {y}");
                    let depois = p[usize::from(um_quarto_depois(topo, n))].0;
                    assert_eq!(depois < 0.5, invertida, "o seguinte fica a direita, ou a esquerda se for invertida");
                }
            }
        }
    }
}
