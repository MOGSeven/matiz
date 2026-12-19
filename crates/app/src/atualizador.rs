//! Decide o que a tela de atualizacao mostra e quando ela sai da frente. So contas: quem procura, baixa, confere e instala
//! e o servico; aqui se le a situacao dele e, no maximo, se pede para comecar.
use matiz_nucleo::atualizacao::{Atualizacao, ModoAtualizacao};
use matiz_nucleo::Pedido;
use std::time::{Duration, Instant};

/// Quem so quer usar o Matiz nunca espera mais que isto por uma resposta da internet.
pub const ESPERA_DA_BUSCA: Duration = Duration::from_secs(3);
/// O servico pode levar um instante para trocar o estado depois do pedido.
const ESTADO_ANTIGO: Duration = Duration::from_secs(2);
const COMECO: Duration = Duration::from_secs(12);
const SILENCIO: Duration = Duration::from_secs(15);
/// O instalador fecha esta janela bem antes disto.
const INSTALACAO: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Origem {
    /// O Matiz esta abrindo.
    AoAbrir,
    /// O usuario clicou para atualizar.
    Clique,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Tela {
    Procurando,
    Preparando { versao: String },
    Baixando { versao: String, recebidos: u64, total: u64 },
    Instalando { versao: String },
    Falhou { texto: String, versao: Option<String> },
}

/// O que fazer agora, fora mudar a tela.
#[derive(Clone, PartialEq, Debug)]
pub enum Ordem {
    Pedir(Pedido),
    /// Sai da frente e abre (ou volta para) o Matiz.
    Abrir,
}

/// Uma leitura do servico; `None` quando ele nao respondeu.
pub type Leitura = Option<(ModoAtualizacao, Atualizacao)>;

pub struct Maquina {
    pub tela: Tela,
    pub novidades: Vec<String>,
    inicio: Instant,
    pediu_busca: bool,
    /// Quando foi pedida a instalacao, e como estava a situacao antes.
    pedido: Option<(Instant, Atualizacao)>,
    instalando: Option<Instant>,
    calado: Option<Instant>,
    /// O usuario clicou em "Tentar de novo".
    insistiu: bool,
}

impl Maquina {
    pub fn nova(agora: Instant) -> Self {
        Self { tela: Tela::Procurando, novidades: Vec::new(), inicio: agora, pediu_busca: false, pedido: None, instalando: None, calado: None, insistiu: false }
    }

    fn instalar(&mut self, versao: String, antes: Atualizacao, agora: Instant) -> Option<Ordem> {
        if let Atualizacao::Disponivel { novidades, .. } = &antes {
            self.novidades = novidades.clone();
        }
        self.tela = Tela::Preparando { versao };
        self.pedido = Some((agora, antes));
        Some(Ordem::Pedir(Pedido::InstalarAtualizacao))
    }

    fn falhar(&mut self, texto: &str, versao: Option<String>) -> Option<Ordem> {
        self.tela = Tela::Falhou { texto: texto.into(), versao };
        None
    }

    fn versao(&self) -> Option<String> {
        match &self.tela {
            Tela::Preparando { versao } | Tela::Baixando { versao, .. } | Tela::Instalando { versao } => Some(versao.clone()),
            Tela::Falhou { versao, .. } => versao.clone(),
            Tela::Procurando => None,
        }
    }

    pub fn ler(&mut self, origem: Origem, leitura: Leitura, agora: Instant) -> Option<Ordem> {
        let Some((modo, atual)) = leitura else { return self.sem_resposta(agora) };
        self.calado = None;
        match self.tela {
            // Daqui so se sai com o usuario.
            Tela::Falhou { .. } => None,
            Tela::Procurando => self.procurando(origem, modo, atual, agora),
            _ => self.atualizando(atual, agora),
        }
    }

    fn procurando(&mut self, origem: Origem, modo: ModoAtualizacao, atual: Atualizacao, agora: Instant) -> Option<Ordem> {
        let sozinho = origem == Origem::AoAbrir;
        match atual {
            Atualizacao::Baixando { versao, recebidos, total } => {
                self.tela = Tela::Baixando { versao, recebidos, total };
                None
            }
            Atualizacao::Instalando { versao } => {
                self.tela = Tela::Instalando { versao };
                self.instalando = Some(agora);
                None
            }
            Atualizacao::Disponivel { ref versao, .. } if !sozinho || modo == ModoAtualizacao::Automatico => self.instalar(versao.clone(), atual.clone(), agora),
            // Tentar de novo uma que falhou e sempre escolha do usuario; sozinho, viraria um laco a cada abertura.
            Atualizacao::Falhou { versao: Some(ref versao), .. } if !sozinho => self.instalar(versao.clone(), atual.clone(), agora),
            Atualizacao::Falhou { texto, versao } if !sozinho => self.falhar(&texto, versao),
            Atualizacao::Disponivel { .. } | Atualizacao::EmDia | Atualizacao::Falhou { .. } => Some(Ordem::Abrir),
            // Fora do automatico, esperar a busca nao mudaria nada: a novidade aparece na barra de titulo.
            Atualizacao::Desconhecida | Atualizacao::Procurando if sozinho && modo != ModoAtualizacao::Automatico => Some(Ordem::Abrir),
            Atualizacao::Desconhecida if !self.pediu_busca => {
                self.pediu_busca = true;
                Some(Ordem::Pedir(Pedido::ProcurarAtualizacao))
            }
            Atualizacao::Desconhecida | Atualizacao::Procurando => self.passar(agora),
        }
    }

    fn atualizando(&mut self, atual: Atualizacao, agora: Instant) -> Option<Ordem> {
        let desde_o_pedido = self.pedido.as_ref().map(|p| agora.saturating_duration_since(p.0));
        match atual {
            Atualizacao::Baixando { versao, recebidos, total } => self.tela = Tela::Baixando { versao, recebidos, total },
            Atualizacao::Instalando { versao } => {
                self.instalando.get_or_insert(agora);
                self.tela = Tela::Instalando { versao };
            }
            Atualizacao::Falhou { texto, versao } => {
                let antigo = self.pedido.as_ref().is_some_and(|(_, a)| matches!(a, Atualizacao::Falhou { texto: t, .. } if *t == texto)) && desde_o_pedido.is_some_and(|d| d < ESTADO_ANTIGO);
                if !antigo {
                    let versao = versao.or_else(|| self.versao());
                    return self.falhar(&texto, versao);
                }
            }
            // O servico novo ja respondeu e esta janela continua viva: nada mais a esperar.
            Atualizacao::EmDia | Atualizacao::Desconhecida if self.instalando.is_some() => return Some(Ordem::Abrir),
            _ if desde_o_pedido.is_some_and(|d| d > COMECO) && self.instalando.is_none() => {
                let versao = self.versao();
                return self.falhar("O serviço do Matiz não começou a atualização. Nada foi mudado.", versao);
            }
            _ => {}
        }
        self.passar(agora)
    }

    fn sem_resposta(&mut self, agora: Instant) -> Option<Ordem> {
        let desde = *self.calado.get_or_insert(agora);
        match self.tela {
            Tela::Falhou { .. } => None,
            Tela::Procurando => Some(Ordem::Abrir),
            // O instalador para o servico antigo antes de por o novo: o silencio e esperado.
            Tela::Instalando { .. } => self.passar(agora),
            _ if agora.saturating_duration_since(desde) > SILENCIO => {
                let versao = self.versao();
                self.falhar("O serviço do Matiz parou de responder no meio do caminho.", versao)
            }
            _ => None,
        }
    }

    /// So o tempo passou.
    pub fn passar(&mut self, agora: Instant) -> Option<Ordem> {
        match self.tela {
            Tela::Procurando if agora.saturating_duration_since(self.inicio) >= ESPERA_DA_BUSCA => Some(Ordem::Abrir),
            Tela::Instalando { .. } if self.instalando.is_some_and(|i| agora.saturating_duration_since(i) > INSTALACAO) => {
                let versao = self.versao();
                self.falhar("A instalação está demorando mais que o normal. Abra o Matiz e confira a versão em Sistema.", versao)
            }
            _ => None,
        }
    }

    /// O servico recusou instalar agora (ha um jogo aberto, por exemplo). Quem so estava abrindo o Matiz segue em frente:
    /// a seta continua na barra de titulo. Quem clicou precisa saber o motivo.
    pub fn recusado(&mut self, origem: Origem, texto: &str) -> Option<Ordem> {
        if origem == Origem::AoAbrir && !self.insistiu {
            return Some(Ordem::Abrir);
        }
        let versao = self.versao();
        self.falhar(texto, versao)
    }

    pub fn tentar_de_novo(&mut self, agora: Instant) -> Option<Ordem> {
        let Tela::Falhou { texto, versao } = self.tela.clone() else { return None };
        (self.instalando, self.calado, self.insistiu) = (None, None, true);
        match versao {
            Some(v) => self.instalar(v, Atualizacao::Falhou { texto, versao: None }, agora),
            None => {
                (self.tela, self.inicio, self.pediu_busca) = (Tela::Procurando, agora, true);
                Some(Ordem::Pedir(Pedido::ProcurarAtualizacao))
            }
        }
    }

    /// Esc ou fechar: da para sair agora? No meio da troca de versao, nao.
    pub fn pode_fechar(&self) -> bool {
        matches!(self.tela, Tela::Procurando | Tela::Falhou { .. })
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use Atualizacao::*;
    use ModoAtualizacao::*;

    const V: &str = "1.5.1";
    fn disponivel() -> Atualizacao {
        Disponivel { versao: V.into(), novidades: vec!["Corrige as fans.".into()] }
    }
    fn falhou(versao: Option<&str>) -> Atualizacao {
        Falhou { texto: "Sem internet.".into(), versao: versao.map(Into::into) }
    }
    fn s(t: Instant, n: f32) -> Instant {
        t + Duration::from_secs_f32(n)
    }
    fn ao_abrir(m: &mut Maquina, modo: ModoAtualizacao, a: Atualizacao, agora: Instant) -> Option<Ordem> {
        m.ler(Origem::AoAbrir, Some((modo, a)), agora)
    }

    #[test]
    fn quem_so_quer_usar_abre_na_hora() {
        let t = Instant::now();
        for (modo, a) in [(Automatico, EmDia), (Avisar, EmDia), (Avisar, disponivel()), (Avisar, Desconhecida), (Avisar, Procurando), (Desligado, Desconhecida), (Desligado, disponivel()), (Automatico, falhou(None)), (Automatico, falhou(Some(V)))] {
            assert_eq!(ao_abrir(&mut Maquina::nova(t), modo, a.clone(), t), Some(Ordem::Abrir), "{modo:?} {a:?}");
        }
        assert_eq!(Maquina::nova(t).ler(Origem::AoAbrir, None, t), Some(Ordem::Abrir), "sem servico, quem explica e a janela principal");
    }

    #[test]
    fn busca_espera_no_maximo_tres_segundos() {
        let t = Instant::now();
        let mut m = Maquina::nova(t);
        assert_eq!(ao_abrir(&mut m, Automatico, Desconhecida, t), Some(Ordem::Pedir(Pedido::ProcurarAtualizacao)));
        assert_eq!(ao_abrir(&mut m, Automatico, Desconhecida, s(t, 0.3)), None, "pede uma vez so");
        assert_eq!(ao_abrir(&mut m, Automatico, Procurando, s(t, 2.9)), None);
        assert_eq!(m.passar(s(t, 2.95)), None);
        assert_eq!(m.passar(s(t, 3.0)), Some(Ordem::Abrir), "mesmo sem resposta nenhuma");
        assert_eq!(ao_abrir(&mut m, Automatico, Procurando, s(t, 3.1)), Some(Ordem::Abrir));
    }

    #[test]
    fn automatico_instala_e_segue_ate_o_fim() {
        let t = Instant::now();
        let mut m = Maquina::nova(t);
        assert_eq!(ao_abrir(&mut m, Automatico, disponivel(), t), Some(Ordem::Pedir(Pedido::InstalarAtualizacao)));
        assert_eq!((m.tela.clone(), m.novidades.len(), m.pode_fechar()), (Tela::Preparando { versao: V.into() }, 1, false));
        assert_eq!(ao_abrir(&mut m, Automatico, disponivel(), s(t, 0.2)), None, "nao pede duas vezes");
        ao_abrir(&mut m, Automatico, Baixando { versao: V.into(), recebidos: 5, total: 10 }, s(t, 1.0));
        assert_eq!(m.tela, Tela::Baixando { versao: V.into(), recebidos: 5, total: 10 });
        ao_abrir(&mut m, Automatico, Instalando { versao: V.into() }, s(t, 4.0));
        assert!(!m.pode_fechar());
        // O servico para durante a troca: nao e erro.
        for k in 5..60 {
            assert_eq!(m.ler(Origem::AoAbrir, None, s(t, k as f32)), None);
        }
        assert!(matches!(m.tela, Tela::Instalando { .. }));
        assert_eq!(ao_abrir(&mut m, Automatico, EmDia, s(t, 61.0)), Some(Ordem::Abrir));
    }

    #[test]
    fn falha_nunca_vira_laco() {
        let t = Instant::now();
        let mut m = Maquina::nova(t);
        ao_abrir(&mut m, Automatico, disponivel(), t);
        assert_eq!(ao_abrir(&mut m, Automatico, falhou(Some(V)), s(t, 1.0)), None);
        assert!(matches!(m.tela, Tela::Falhou { .. }) && m.pode_fechar());
        assert_eq!(ao_abrir(&mut m, Automatico, disponivel(), s(t, 5.0)), None, "so o usuario tenta de novo");
        assert_eq!(m.tentar_de_novo(s(t, 6.0)), Some(Ordem::Pedir(Pedido::InstalarAtualizacao)));
        ao_abrir(&mut m, Automatico, falhou(Some(V)), s(t, 6.2));
        assert!(matches!(m.tela, Tela::Preparando { .. }), "a falha antiga ainda nao e resposta ao novo pedido");
        ao_abrir(&mut m, Automatico, falhou(Some(V)), s(t, 8.5));
        assert!(matches!(m.tela, Tela::Falhou { .. }));
    }

    #[test]
    fn clique_instala_em_qualquer_modo_e_tambem_o_que_falhou() {
        let t = Instant::now();
        for modo in [Automatico, Avisar, Desligado] {
            for a in [disponivel(), falhou(Some(V))] {
                assert_eq!(Maquina::nova(t).ler(Origem::Clique, Some((modo, a)), t), Some(Ordem::Pedir(Pedido::InstalarAtualizacao)));
            }
        }
        let mut m = Maquina::nova(t);
        assert_eq!(m.ler(Origem::Clique, Some((Avisar, falhou(None))), t), None);
        assert_eq!(m.tentar_de_novo(t), Some(Ordem::Pedir(Pedido::ProcurarAtualizacao)));
        assert_eq!(m.tela, Tela::Procurando);
    }

    #[test]
    fn travado_termina_em_explicacao() {
        let t = Instant::now();
        let mut m = Maquina::nova(t);
        ao_abrir(&mut m, Automatico, disponivel(), t);
        ao_abrir(&mut m, Automatico, disponivel(), s(t, 13.0));
        assert!(matches!(&m.tela, Tela::Falhou { texto, versao: Some(_) } if texto.contains("não começou")));

        let mut m = Maquina::nova(t);
        ao_abrir(&mut m, Automatico, Baixando { versao: V.into(), recebidos: 1, total: 2 }, t);
        assert_eq!(m.ler(Origem::AoAbrir, None, s(t, 1.0)), None);
        m.ler(Origem::AoAbrir, None, s(t, 17.0));
        assert!(matches!(&m.tela, Tela::Falhou { texto, .. } if texto.contains("parou de responder")));

        let mut m = Maquina::nova(t);
        ao_abrir(&mut m, Automatico, Instalando { versao: V.into() }, t);
        m.passar(s(t, 181.0));
        assert!(matches!(&m.tela, Tela::Falhou { texto, .. } if texto.contains("demorando")));
    }

    #[test]
    fn recusa_por_jogo_nao_segura_quem_abriu_mas_explica_a_quem_clicou() {
        let t = Instant::now();
        let texto = "Há um jogo aberto.";
        let mut m = Maquina::nova(t);
        ao_abrir(&mut m, Automatico, disponivel(), t);
        assert_eq!(m.recusado(Origem::AoAbrir, texto), Some(Ordem::Abrir));
        let mut m = Maquina::nova(t);
        m.ler(Origem::Clique, Some((Automatico, disponivel())), t);
        assert_eq!(m.recusado(Origem::Clique, texto), None);
        assert_eq!(m.tela, Tela::Falhou { texto: texto.into(), versao: Some(V.into()) });
        m.tentar_de_novo(t);
        assert_eq!(m.recusado(Origem::AoAbrir, texto), None, "quem insistiu tambem precisa saber");
    }
}
