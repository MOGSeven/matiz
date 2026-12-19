//! Decide se a tela esta apagada. O Windows avisa quando ele mesmo a apaga; o botao do monitor se percebe perguntando a
//! ele, ou porque alguns monitores somem da lista de telas. Na duvida, a tela conta como acesa.
use std::time::{Duration, Instant};

/// Trocar de resolucao ou reiniciar o driver de video tira o monitor da lista por um instante.
const SUMIU: Duration = Duration::from_secs(4);
/// Recem-acesa, a tela ainda pode responder que esta desligada.
const ACORDANDO: Duration = Duration::from_secs(5);
/// As faixas controladas pelo chip guardam a cor em memoria permanente (no AULA, conferido). Duas escritas por ausencia
/// cabem com folga em um chip de 100 mil ciclos; a espera so evita gasta-las quando a tela apaga e volta em seguida.
const FAIXAS: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Escuro {
    #[default]
    Nao,
    /// Tudo apagado, menos as faixas do chip.
    Luzes,
    Tudo,
}

#[derive(Default)]
pub struct Tela {
    apagada_em: Option<Instant>,
    /// So vale depois de ver um monitor: um PC sem tela nenhuma nao pode ficar sem luz.
    ja_viu: bool,
    sumiu_em: Option<Instant>,
    /// O proprio monitor respondeu que foi desligado.
    botao_em: Option<Instant>,
    acendeu_em: Option<Instant>,
}

impl Tela {
    /// Aviso do Windows.
    pub fn avisar(&mut self, apagada: bool, agora: Instant) {
        if apagada {
            self.apagada_em.get_or_insert(agora);
        } else {
            self.acender();
            self.acendeu_em = Some(agora);
        }
    }

    /// Contagem periodica; `None` = nao deu para saber.
    pub fn contar(&mut self, monitores: Option<usize>, agora: Instant) {
        match monitores {
            Some(0) if self.ja_viu => _ = self.sumiu_em.get_or_insert(agora),
            Some(0) => (),
            Some(_) => (self.ja_viu, self.sumiu_em) = (true, None),
            None => self.sumiu_em = None,
        }
    }

    /// Vale perguntar ao monitor agora? Com a tela apagada pelo Windows, a resposta nao acrescenta nada.
    pub fn perguntar(&self, agora: Instant) -> bool {
        self.apagada_em.is_none() && self.acendeu_em.is_none_or(|a| agora >= a + ACORDANDO)
    }

    /// Resposta do monitor; `None` = nao respondeu, e continua valendo a ultima.
    pub fn responder(&mut self, desligado: Option<bool>, agora: Instant) {
        match desligado {
            Some(true) => _ = self.botao_em.get_or_insert(agora),
            Some(false) => self.botao_em = None,
            None => (),
        }
    }

    /// Alguem esta usando o Matiz: a tela esta acesa, diga o Windows o que disser.
    pub fn acender(&mut self) {
        (self.apagada_em, self.sumiu_em, self.botao_em) = (None, None, None);
    }

    pub fn escuro(&self, agora: Instant) -> Escuro {
        let sumiu = self.sumiu_em.map(|s| s + SUMIU).filter(|s| agora >= *s);
        match self.apagada_em.into_iter().chain(self.botao_em).chain(sumiu).min() {
            None => Escuro::Nao,
            Some(d) if agora.saturating_duration_since(d) < FAIXAS => Escuro::Luzes,
            Some(_) => Escuro::Tudo,
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn aviso_do_windows_vale_na_hora_e_as_faixas_esperam() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let mut tela = Tela::default();
        assert_eq!(tela.escuro(t), Escuro::Nao);
        tela.avisar(true, t);
        tela.avisar(true, t + s(5));
        assert_eq!((tela.escuro(t), tela.escuro(t + s(9)), tela.escuro(t + s(10))), (Escuro::Luzes, Escuro::Luzes, Escuro::Tudo));
        tela.avisar(false, t + s(400));
        assert_eq!(tela.escuro(t + s(400)), Escuro::Nao);
    }

    #[test]
    fn botao_do_monitor_vale_na_hora_e_silencio_nao_muda_nada() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let mut tela = Tela::default();
        tela.responder(None, t);
        assert_eq!(tela.escuro(t), Escuro::Nao);
        tela.responder(Some(true), t);
        tela.responder(None, t + s(3));
        tela.responder(Some(true), t + s(6));
        assert_eq!((tela.escuro(t + s(6)), tela.escuro(t + s(300))), (Escuro::Luzes, Escuro::Tudo));
        tela.responder(Some(false), t + s(301));
        assert_eq!(tela.escuro(t + s(301)), Escuro::Nao);
        // O Windows apagou: ninguem pergunta, nem logo depois de acender.
        assert!(tela.perguntar(t + s(301)));
        tela.avisar(true, t + s(310));
        assert!(!tela.perguntar(t + s(311)));
        tela.avisar(false, t + s(320));
        assert_eq!((tela.perguntar(t + s(324)), tela.perguntar(t + s(325))), (false, true));
    }

    #[test]
    fn monitor_sumido_espera_e_nunca_visto_nao_conta() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let mut tela = Tela::default();
        tela.contar(Some(0), t);
        assert_eq!(tela.escuro(t + s(900)), Escuro::Nao, "PC sem monitor");
        tela.contar(Some(1), t);
        tela.contar(Some(0), t + s(10));
        tela.contar(Some(0), t + s(13));
        assert_eq!((tela.escuro(t + s(13)), tela.escuro(t + s(14))), (Escuro::Nao, Escuro::Luzes));
        // O driver reiniciou e o monitor voltou antes do prazo, ou a lista falhou.
        for volta in [Some(1), None] {
            tela.contar(Some(0), t + s(20));
            tela.contar(volta, t + s(22));
            assert_eq!(tela.escuro(t + s(60)), Escuro::Nao);
        }
        tela.contar(Some(0), t + s(70));
        tela.acender();
        assert_eq!(tela.escuro(t + s(90)), Escuro::Nao);
    }
}