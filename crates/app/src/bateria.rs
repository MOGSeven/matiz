//! Regras das baterias, sem tela e sem Win32: textos, faixas de cor e quando avisar.
use matiz_nucleo::{Bateria, EstadoBateria, Preferencias, TipoDispositivo};
use std::collections::HashMap;

/// Abaixo disto o aviso se repete e a cor vira vermelha.
pub const CRITICO: u8 = 10;
/// Quanto a carga precisa subir alem do limite para o aviso poder valer de novo.
const FOLGA: u8 = 3;
/// Abaixo disto, chegar a 100% volta a ser novidade.
const REARMAR_CHEIA: u8 = 95;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Faixa {
    Boa,
    Fraca,
    Critica,
    /// Desligado ou ainda sem leitura.
    Apagada,
}

pub fn responde(b: &Bateria) -> bool {
    b.estado != EstadoBateria::SemResposta && b.nivel.is_some()
}

pub fn faixa(b: &Bateria, nivel_fraco: u8) -> Faixa {
    match b.nivel {
        Some(n) if responde(b) => match n {
            n if n <= CRITICO => Faixa::Critica,
            n if n <= nivel_fraco => Faixa::Fraca,
            _ => Faixa::Boa,
        },
        _ => Faixa::Apagada,
    }
}

/// Pior faixa entre os que estao gastando a bateria agora; quem esta no cabo ja esta sendo cuidado.
pub fn pior(lista: &[Bateria], nivel_fraco: u8) -> Faixa {
    let gastando = lista.iter().filter(|b| b.estado == EstadoBateria::Descarregando).map(|b| faixa(b, nivel_fraco));
    gastando.fold(Faixa::Boa, |pior, f| match (pior, f) {
        (Faixa::Critica, _) | (_, Faixa::Critica) => Faixa::Critica,
        (Faixa::Fraca, _) | (_, Faixa::Fraca) => Faixa::Fraca,
        _ => Faixa::Boa,
    })
}

pub fn texto_do_estado(b: &Bateria) -> String {
    match (b.estado, b.nivel) {
        (EstadoBateria::SemResposta, Some(n)) => format!("Desligado, última leitura: {n}%"),
        (EstadoBateria::SemResposta, None) => "Desligado".into(),
        (_, None) => "Lendo a bateria".into(),
        (EstadoBateria::Descarregando, _) => "Descarregando".into(),
        (EstadoBateria::Carregando, _) => "Carregando".into(),
        (EstadoBateria::Completa, _) => "Carga completa".into(),
    }
}

/// Porcentagem de agora; desligado nao tem uma.
pub fn texto_do_nivel(b: &Bateria) -> Option<String> {
    b.nivel.filter(|_| responde(b)).map(|n| format!("{n}%"))
}

pub fn texto_da_idade(idade_s: Option<u32>) -> String {
    match idade_s {
        None => "Ainda sem leitura".into(),
        Some(s) if s < 90 => "Lida agora".into(),
        Some(s) if s < 3600 => format!("Lida há {} min", s / 60),
        Some(s) if s < 86_400 => format!("Lida há {} h", s / 3600),
        Some(s) if s < 2 * 86_400 => "Lida há 1 dia".into(),
        Some(s) => format!("Lida há {} dias", s / 86_400),
    }
}

/// Dica do icone. O Windows aceita 127 unidades UTF-16; nome comprido e encurtado para caber o numero de todos.
pub fn dica(lista: &[Bateria]) -> String {
    const LIMITE: usize = 127;
    let montar = |max_nome: usize| {
        let mut t = String::from("Matiz");
        for b in lista {
            let mut nome: String = b.nome.chars().take(max_nome).collect();
            if nome.len() < b.nome.len() {
                nome = format!("{}…", nome.trim_end());
            }
            let resto = match (texto_do_nivel(b), b.estado) {
                (Some(n), EstadoBateria::Carregando) => format!("{n}, carregando"),
                (Some(n), EstadoBateria::Completa) => format!("{n}, completa"),
                (Some(n), _) => n,
                (None, EstadoBateria::SemResposta) => "desligado".into(),
                (None, _) => "lendo".into(),
            };
            t += &format!("\n{nome}: {resto}");
        }
        t
    };
    for max_nome in [40, 24, 16, 10, 6] {
        let t = montar(max_nome);
        if t.encode_utf16().count() <= LIMITE {
            return t;
        }
    }
    // Muitos perifericos: linhas inteiras ate onde couber.
    let mut t = montar(10);
    while t.encode_utf16().count() > LIMITE {
        match t.rfind('\n') {
            Some(i) => t.truncate(i),
            None => break,
        }
    }
    t
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Motivo {
    Fraca,
    Critica,
    Cheia,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Alerta {
    pub motivo: Motivo,
    pub nome: String,
    pub tipo: TipoDispositivo,
    pub nivel: u8,
}

impl Alerta {
    pub fn titulo(&self) -> String {
        match self.motivo {
            Motivo::Cheia => format!("{} carregado", self.nome),
            _ => format!("{} com {}% de bateria", self.nome, self.nivel),
        }
    }

    pub fn texto(&self) -> &'static str {
        match self.motivo {
            Motivo::Fraca => "Coloque para carregar quando puder.",
            Motivo::Critica => "Coloque para carregar agora para não ficar sem.",
            Motivo::Cheia => "Já pode tirar do cabo.",
        }
    }
}

/// O que ja foi avisado sobre um periferico. Cabe em um numero para atravessar um reinicio da bandeja.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Avisado {
    fraca: bool,
    critica: bool,
    cheia: bool,
}

impl Avisado {
    pub fn para_bits(self) -> u32 {
        self.fraca as u32 | (self.critica as u32) << 1 | (self.cheia as u32) << 2
    }

    pub fn de_bits(b: u32) -> Self {
        Self { fraca: b & 1 != 0, critica: b & 2 != 0, cheia: b & 4 != 0 }
    }
}

/// Decide quando avisar. Cada periferico tem a propria memoria, pelo id.
#[derive(Default)]
pub struct Vigia {
    memoria: HashMap<String, Avisado>,
}

impl Vigia {
    /// `lembrar` traz o que uma bandeja anterior desta sessao ja avisou.
    pub fn observar(&mut self, lista: &[Bateria], p: &Preferencias, lembrar: impl Fn(&str) -> Option<Avisado>) -> Vec<Alerta> {
        if !p.mostrar_baterias {
            return Vec::new();
        }
        let mut alertas = Vec::new();
        for b in lista {
            let Some(nivel) = b.nivel.filter(|_| responde(b)) else { continue };
            let no_cabo = b.estado != EstadoBateria::Descarregando;
            let cheia = b.estado == EstadoBateria::Completa || no_cabo && nivel >= 100;
            // Ja estava cheia quando a bandeja abriu: nao e novidade.
            let m = self.memoria.entry(b.id.clone()).or_insert_with(|| lembrar(&b.id).unwrap_or(Avisado { cheia, ..Default::default() }));
            let mut avisar = |motivo| alertas.push(Alerta { motivo, nome: b.nome.clone(), tipo: b.tipo, nivel });

            // Com o aviso ajustado para 10% ou menos, os dois seriam o mesmo.
            let critico = if p.nivel_bateria_fraca > CRITICO { CRITICO } else { 0 };
            if nivel > critico.saturating_add(FOLGA) {
                m.critica = false;
            }
            if nivel > p.nivel_bateria_fraca.saturating_add(FOLGA) {
                m.fraca = false;
            }
            if nivel < REARMAR_CHEIA {
                m.cheia = false;
            }
            if !no_cabo && p.avisar_bateria_fraca {
                if nivel <= critico {
                    if !m.critica {
                        avisar(Motivo::Critica);
                    }
                    (m.critica, m.fraca) = (true, true);
                } else if nivel <= p.nivel_bateria_fraca {
                    if !m.fraca {
                        avisar(Motivo::Fraca);
                    }
                    m.fraca = true;
                }
            }
            if cheia {
                if !m.cheia && p.avisar_bateria_cheia {
                    avisar(Motivo::Cheia);
                }
                m.cheia = true;
            }
        }
        alertas
    }

    pub fn memoria(&self) -> impl Iterator<Item = (&str, Avisado)> {
        self.memoria.iter().map(|(k, v)| (k.as_str(), *v))
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use EstadoBateria::*;

    fn b(id: &str, nivel: impl Into<Option<u8>>, estado: EstadoBateria) -> Bateria {
        Bateria { id: id.into(), nome: id.to_uppercase(), tipo: TipoDispositivo::Mouse, nivel: nivel.into(), estado, idade_s: Some(0) }
    }

    struct Banco(Vigia, Preferencias);

    impl Banco {
        fn novo() -> Self {
            Self(Vigia::default(), Preferencias::default())
        }
        fn ver(&mut self, nivel: impl Into<Option<u8>>, estado: EstadoBateria) -> Vec<Motivo> {
            self.0.observar(&[b("m", nivel, estado)], &self.1, |_| None).into_iter().map(|a| a.motivo).collect()
        }
    }

    #[test]
    fn avisa_uma_vez_em_cada_cruzamento() {
        let mut v = Banco::novo();
        assert_eq!(v.ver(40, Descarregando), []);
        assert_eq!(v.ver(20, Descarregando), [Motivo::Fraca]);
        for n in [19, 15, 11] {
            assert_eq!(v.ver(n, Descarregando), [], "{n}");
        }
        assert_eq!(v.ver(10, Descarregando), [Motivo::Critica]);
        assert_eq!(v.ver(3, Descarregando), []);
    }

    #[test]
    fn queda_brusca_avisa_so_o_mais_grave() {
        let mut v = Banco::novo();
        v.ver(50, Descarregando);
        assert_eq!(v.ver(8, Descarregando), [Motivo::Critica]);
        assert_eq!(v.ver(12, Descarregando), [], "voltar um pouco nao vira aviso novo");
    }

    #[test]
    fn oscilar_no_limite_nao_repete() {
        let mut v = Banco::novo();
        assert_eq!(v.ver(20, Descarregando), [Motivo::Fraca]);
        for n in [21, 20, 23, 20, 22, 19] {
            assert_eq!(v.ver(n, Descarregando), [], "{n}");
        }
        assert_eq!(v.ver(10, Descarregando), [Motivo::Critica]);
        for n in [11, 10, 13, 9] {
            assert_eq!(v.ver(n, Descarregando), [], "{n}");
        }
        v.ver(24, Descarregando);
        assert_eq!(v.ver(20, Descarregando), [Motivo::Fraca], "subiu de verdade, vale de novo");
    }

    #[test]
    fn tirar_e_por_no_cabo_nao_repete() {
        let mut v = Banco::novo();
        assert_eq!(v.ver(18, Descarregando), [Motivo::Fraca]);
        assert_eq!(v.ver(19, Carregando), []);
        assert_eq!(v.ver(19, Descarregando), []);
    }

    #[test]
    fn sem_resposta_nunca_avisa_nem_muda_a_memoria() {
        let mut v = Banco::novo();
        assert_eq!(v.ver(5, SemResposta), []);
        assert_eq!(v.ver(None, SemResposta), []);
        assert_eq!(v.ver(None, Descarregando), []);
        assert_eq!(v.ver(15, Descarregando), [Motivo::Fraca]);
        assert_eq!(v.ver(100, SemResposta), []);
        assert_eq!(v.ver(15, Descarregando), [], "dormir e acordar nao repete");
    }

    #[test]
    fn carga_completa_uma_vez_por_carga() {
        let mut v = Banco::novo();
        assert_eq!(v.ver(80, Carregando), []);
        assert_eq!(v.ver(100, Carregando), [Motivo::Cheia]);
        assert_eq!(v.ver(100, Completa), []);
        assert_eq!(v.ver(99, Carregando), []);
        assert_eq!(v.ver(100, Completa), [], "99 e 100 alternando");
        v.ver(60, Descarregando);
        v.ver(99, Carregando);
        assert_eq!(v.ver(99, Completa), [Motivo::Cheia], "Completa vale mesmo sem marcar 100");
    }

    #[test]
    fn ja_cheia_ao_abrir_ou_fora_do_cabo_nao_e_novidade() {
        assert_eq!(Banco::novo().ver(100, Completa), []);
        let mut v = Banco::novo();
        v.ver(50, Descarregando);
        assert_eq!(v.ver(100, Descarregando), []);
    }

    #[test]
    fn reinicio_na_mesma_sessao_lembra_do_aviso() {
        let mut v = Banco::novo();
        v.ver(18, Descarregando);
        let guardado = v.0.memoria().next().unwrap().1.para_bits();
        let mut outra = Vigia::default();
        let lembrar = |_: &str| Some(Avisado::de_bits(guardado));
        assert!(outra.observar(&[b("m", 17, Descarregando)], &v.1, lembrar).is_empty());
        assert_eq!(outra.observar(&[b("m", 9, Descarregando)], &v.1, lembrar).len(), 1, "o critico ainda vale");
        assert_eq!(Banco::novo().ver(17, Descarregando), [Motivo::Fraca], "sessao nova avisa uma vez");
    }

    #[test]
    fn cada_periferico_tem_a_sua_memoria() {
        let (mut v, p) = (Vigia::default(), Preferencias::default());
        let ids = |a: Vec<Alerta>| a.into_iter().map(|a| a.nome).collect::<Vec<_>>();
        assert_eq!(ids(v.observar(&[b("a", 15, Descarregando), b("b", 90, Descarregando)], &p, |_| None)), ["A"]);
        assert_eq!(ids(v.observar(&[b("c", 15, Descarregando)], &p, |_| None)), ["C"], "trocou o mouse");
        assert_eq!(ids(v.observar(&[b("a", 14, Descarregando), b("b", 20, Descarregando)], &p, |_| None)), ["B"]);
    }

    #[test]
    fn preferencias_calam_os_avisos() {
        let mut v = Banco::novo();
        v.1.avisar_bateria_fraca = false;
        v.1.avisar_bateria_cheia = false;
        v.ver(50, Carregando);
        assert_eq!(v.ver(100, Completa), []);
        assert_eq!(v.ver(5, Descarregando), []);
        v.1.avisar_bateria_fraca = true;
        assert_eq!(v.ver(5, Descarregando), [Motivo::Critica], "ligou com a bateria ja baixa");
        let mut v = Banco::novo();
        v.1.mostrar_baterias = false;
        assert_eq!(v.ver(5, Descarregando), []);
    }

    #[test]
    fn nivel_baixo_junta_os_dois_avisos() {
        let mut v = Banco::novo();
        v.1.nivel_bateria_fraca = 8;
        assert_eq!(v.ver(10, Descarregando), []);
        assert_eq!(v.ver(8, Descarregando), [Motivo::Fraca]);
        assert_eq!(v.ver(2, Descarregando), []);
    }

    #[test]
    fn faixas_e_ponto_do_icone() {
        assert_eq!(faixa(&b("m", 21, Descarregando), 20), Faixa::Boa);
        assert_eq!(faixa(&b("m", 20, Descarregando), 20), Faixa::Fraca);
        assert_eq!(faixa(&b("m", 10, Carregando), 20), Faixa::Critica);
        assert_eq!(faixa(&b("m", 10, SemResposta), 20), Faixa::Apagada);
        assert_eq!(pior(&[b("a", 15, Descarregando), b("b", 5, Carregando), b("c", 5, SemResposta)], 20), Faixa::Fraca);
        assert_eq!(pior(&[], 20), Faixa::Boa);
    }

    #[test]
    fn textos() {
        assert_eq!(texto_do_estado(&b("m", 60, SemResposta)), "Desligado, última leitura: 60%");
        let a = Alerta { motivo: Motivo::Fraca, nome: "PRO X 2".into(), tipo: TipoDispositivo::Mouse, nivel: 20 };
        assert_eq!((a.titulo().as_str(), a.texto()), ("PRO X 2 com 20% de bateria", "Coloque para carregar quando puder."));
        assert_eq!(texto_da_idade(Some(125)), "Lida há 2 min");
        assert_eq!(texto_da_idade(Some(90_000)), "Lida há 1 dia");
    }

    #[test]
    fn dica_cabe_no_limite_do_windows() {
        assert_eq!(dica(&[]), "Matiz");
        assert_eq!(dica(&[b("pro x 2", 89, Descarregando), b("v9", 60, Carregando)]), "Matiz\nPRO X 2: 89%\nV9: 60%, carregando");
        let longo = "periférico com um nome comprido demais para caber";
        for n in 0..12 {
            let lista: Vec<_> = (0..n).map(|_| b(longo, 100, Carregando)).collect();
            let t = dica(&lista);
            assert!(t.encode_utf16().count() <= 127 && t.starts_with("Matiz"), "{n}: {t}");
        }
    }
}
