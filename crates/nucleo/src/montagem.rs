//! Onde fica cada LED de uma saida, conforme o que o usuario disse que esta ligado nela.
use crate::{ConfigZona, Forma, Montagem, Zona};

/// Posicoes (0..=1) dos LEDs da zona, na ordem do fio. Sem montagem, valem as que o driver informou. O resultado tem
/// sempre `zona.leds.len()` itens, mesmo que a montagem ainda nao tenha sido aplicada ao dispositivo.
pub fn posicoes(zona: &Zona, cfg: Option<&ConfigZona>) -> Vec<(f32, f32)> {
    let driver = || zona.leds.iter().map(|l| (l.x, l.y)).collect();
    match cfg.and_then(|c| c.montagem.as_ref()).filter(|m| usize::from(m.total()) == zona.leds.len()) {
        Some(m) => desenhar(m),
        None => driver(),
    }
}

/// Pecas lado a lado, cada uma na propria fatia horizontal.
pub fn desenhar(m: &Montagem) -> Vec<(f32, f32)> {
    let (n, pecas) = (usize::from(m.leds_por_peca.max(1)), usize::from(m.quantidade.max(1)));
    let fracao = |i: usize, de: usize| if de > 1 { i as f32 / (de - 1) as f32 } else { 0.5 };
    let mut v = Vec::with_capacity(n * pecas);
    for p in 0..pecas {
        let peca = if m.invertida { pecas - 1 - p } else { p };
        for i in 0..n {
            let (x, y) = match m.forma {
                Forma::Linha => (fracao(if m.invertida { n - 1 - i } else { i }, n), 0.5),
                Forma::Anel => {
                    let volta = i as f32 / n as f32;
                    let a = (m.giro + if m.invertida { -volta } else { volta }) * std::f32::consts::TAU;
                    (0.5 + 0.5 * a.sin(), 0.5 - 0.5 * a.cos())
                }
                Forma::Matriz { colunas } => {
                    let c = usize::from(colunas.max(1)).min(n);
                    let (coluna, linha) = (i % c, i / c);
                    (fracao(if m.invertida { c - 1 - coluna } else { coluna }, c), fracao(linha, n.div_ceil(c)))
                }
            };
            v.push(((peca as f32 + x) / pecas as f32, y));
        }
    }
    v.truncate(usize::from(m.total()));
    v
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::{Led, TipoPeca};

    fn perto(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4
    }

    #[test]
    fn anel_comeca_no_topo_e_gira() {
        let m = Montagem { peca: TipoPeca::Fan, forma: Forma::Anel, leds_por_peca: 16, ..Default::default() };
        let p = desenhar(&m);
        assert_eq!(p.len(), 16);
        assert!(perto(p[0], (0.5, 0.0)) && perto(p[4], (1.0, 0.5)) && perto(p[8], (0.5, 1.0)) && perto(p[12], (0.0, 0.5)));
        assert!(perto(desenhar(&Montagem { invertida: true, ..m.clone() })[4], (0.0, 0.5)));
        assert!(perto(desenhar(&Montagem { giro: 0.25, ..m.clone() })[0], (1.0, 0.5)));
        let duas = desenhar(&Montagem { quantidade: 2, ..m });
        assert_eq!(duas.len(), 32);
        assert!(perto(duas[0], (0.25, 0.0)) && perto(duas[16], (0.75, 0.0)));
    }

    #[test]
    fn tudo_dentro_do_quadro_e_com_o_tamanho_certo() {
        for forma in [Forma::Linha, Forma::Anel, Forma::Matriz { colunas: 8 }, Forma::Matriz { colunas: 0 }] {
            for (leds_por_peca, quantidade) in [(1, 1), (8, 3), (60, 1), (600, 16), (0, 0)] {
                for invertida in [false, true] {
                    let mut m = Montagem { forma, leds_por_peca, quantidade, invertida, giro: f32::NAN, ..Default::default() };
                    m.normalizar();
                    let p = desenhar(&m);
                    assert_eq!(p.len(), usize::from(m.total()));
                    assert!(p.iter().all(|(x, y)| (-1e-4..=1.0001).contains(x) && (-1e-4..=1.0001).contains(y)), "{m:?}");
                }
            }
        }
    }

    #[test]
    fn montagem_de_outro_tamanho_nao_vale() {
        let zona = Zona { leds: vec![Led { nome: "a".into(), x: 0.1, y: 0.2 }], ..Default::default() };
        let cfg = ConfigZona { montagem: Some(Montagem { leds_por_peca: 9, ..Default::default() }), ..Default::default() };
        assert_eq!(posicoes(&zona, Some(&cfg)), [(0.1, 0.2)]);
        assert_eq!(posicoes(&zona, None), [(0.1, 0.2)]);
    }
}