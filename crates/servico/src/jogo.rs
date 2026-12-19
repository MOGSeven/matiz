//! Decide se o Modo de Jogo esta valendo. A bandeja avisa; aqui so se guarda o aviso, nunca em disco.
use matiz_nucleo::{AlivioJogo, ModoJogo, Preferencias, VALIDADE_JOGO};
use std::time::{Duration, Instant};

/// Alt+Tab rapido nao deve ligar e desligar a animacao.
const DEMORA_PARA_SAIR: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Jogo {
    visto_em: Option<Instant>,
    saiu_em: Option<Instant>,
}

impl Jogo {
    pub fn avisar(&mut self, em_jogo: bool, agora: Instant) {
        if em_jogo {
            (self.visto_em, self.saiu_em) = (Some(agora), None);
        } else if self.visto_em.is_some() {
            self.saiu_em.get_or_insert(agora);
        }
    }

    /// Ate quando o ultimo aviso vale. Sem renovacao, vence sozinho: a bandeja pode ter fechado.
    pub fn fim(&self) -> Option<Instant> {
        let validade = self.visto_em? + VALIDADE_JOGO;
        Some(self.saiu_em.map_or(validade, |s| validade.min(s + DEMORA_PARA_SAIR)))
    }

    pub fn alivio(&self, p: &Preferencias, agora: Instant) -> Option<AlivioJogo> {
        let vale = match p.modo_jogo {
            ModoJogo::Desligado => false,
            ModoJogo::Automatico => self.fim().is_some_and(|f| agora < f),
            ModoJogo::Sempre => true,
        };
        vale.then_some(p.alivio_jogo)
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn liga_na_hora_vence_sozinho_e_demora_a_sair() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let auto = Preferencias { alivio_jogo: AlivioJogo::Maximo, ..Default::default() };
        let mut j = Jogo::default();
        let ativo = |j: &Jogo, d| j.alivio(&auto, t + s(d)) == Some(AlivioJogo::Maximo);
        j.avisar(false, t);
        assert!(!ativo(&j, 0));
        j.avisar(true, t);
        assert!(ativo(&j, 0) && ativo(&j, 29) && !ativo(&j, 30), "a bandeja sumiu");
        j.avisar(true, t + s(25));
        assert!(ativo(&j, 54) && !ativo(&j, 55), "renovado");
        // Saiu aos 40; avisos repetidos de "fora do jogo" nao esticam a espera.
        j.avisar(false, t + s(40));
        j.avisar(false, t + s(42));
        assert!(ativo(&j, 42) && !ativo(&j, 43));
        // Alt+Tab: voltou antes dos 3 s e nunca desligou.
        j.avisar(true, t + s(60));
        j.avisar(false, t + s(61));
        j.avisar(true, t + s(63));
        assert!((60..93).all(|d| ativo(&j, d)) && !ativo(&j, 93));
        // Saida no fim da validade nao a prorroga.
        j.avisar(false, t + s(92));
        assert!(!ativo(&j, 93));
    }

    #[test]
    fn preferencia_manda() {
        let t = Instant::now();
        let mut j = Jogo::default();
        let p = |modo_jogo| Preferencias { modo_jogo, ..Default::default() };
        assert_eq!(j.alivio(&p(ModoJogo::Sempre), t), Some(AlivioJogo::Leve));
        j.avisar(true, t);
        assert_eq!(j.alivio(&p(ModoJogo::Desligado), t), None);
    }
}
