//! Ordem das etapas e desfazimento. Sem Win32: o executor real fica em `instalar`, e os testes usam um falso.
use crate::erro::{Erro, Res};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Etapa {
    Conferir,
    Proteger,
    Copiar,
    Parar,
    Trocar,
    Dados,
    Servico,
    Registro,
    Atalhos,
    Iniciar,
    Abrir,
}

impl Etapa {
    pub fn titulo(self) -> &'static str {
        match self {
            Etapa::Conferir => "Conferindo a pasta e os arquivos",
            Etapa::Proteger => "Protegendo a pasta",
            Etapa::Copiar => "Copiando o programa",
            Etapa::Parar => "Fechando a versão em uso",
            Etapa::Trocar => "Colocando a versão nova no lugar",
            Etapa::Dados => "Preparando as configurações",
            Etapa::Servico => "Configurando o serviço",
            Etapa::Registro => "Registrando no Windows",
            Etapa::Atalhos => "Criando atalhos",
            Etapa::Iniciar => "Ligando o serviço",
            Etapa::Abrir => "Abrindo o Matiz",
        }
    }

    /// Fatia da barra de progresso, proporcional ao tempo tipico da etapa.
    fn peso(self) -> f32 {
        match self {
            Etapa::Copiar => 6.0,
            Etapa::Conferir | Etapa::Parar | Etapa::Iniciar => 2.0,
            _ => 1.0,
        }
    }
}

/// A pasta e trancada ANTES de receber os binarios: enquanto um usuario comum puder escrever nela, poderia trocar o
/// executavel que o servico (SYSTEM) vai abrir. O programa so para depois que a copia nova ja esta pronta e conferida.
pub fn montar(iniciar_agora: bool) -> Vec<Etapa> {
    use Etapa::*;
    let mut e = vec![Conferir, Proteger, Copiar, Parar, Trocar, Dados, Servico, Registro, Atalhos];
    if iniciar_agora {
        e.extend([Iniciar, Abrir]);
    }
    e
}

pub struct Progresso<'a> {
    pub etapa: Etapa,
    /// 0..=1 do total.
    pub fracao: f32,
    pub detalhe: &'a str,
}

pub trait Executor {
    /// Cada efeito que esta execucao causa no computador e descrito por um destes.
    type Acao: std::fmt::Debug;
    /// Deve empilhar a acao que desfaz cada efeito ANTES (ou imediatamente apos) causa-lo, nunca so no fim.
    fn executar(&mut self, etapa: Etapa, diario: &mut Vec<Self::Acao>, avanco: &mut dyn FnMut(f32, &str)) -> Res<()>;
    fn desfazer(&mut self, acao: &Self::Acao) -> Res<()>;
    fn registrar(&mut self, linha: &str);
}

#[derive(Debug, Clone)]
pub struct Falha {
    pub etapa: Etapa,
    pub erro: Erro,
    /// O que nao deu para desfazer. Vazio = o computador voltou a ser como era.
    pub pendencias: Vec<String>,
}

pub fn conduzir<E: Executor>(etapas: &[Etapa], exec: &mut E, avisar: &mut dyn FnMut(Progresso)) -> Result<(), Falha> {
    let total: f32 = etapas.iter().map(|e| e.peso()).sum();
    let mut feito = 0.0;
    let mut diario = Vec::new();
    for &etapa in etapas {
        exec.registrar(etapa.titulo());
        avisar(Progresso { etapa, fracao: feito / total, detalhe: "" });
        // Um panico no meio tambem precisa desfazer: senao o computador ficaria sem nenhuma das duas versoes.
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            exec.executar(etapa, &mut diario, &mut |parte, detalhe| {
                avisar(Progresso { etapa, fracao: (feito + etapa.peso() * parte.clamp(0.0, 1.0)) / total, detalhe });
            })
        }))
        .unwrap_or_else(|p| {
            let motivo = p.downcast_ref::<String>().map(String::as_str).or_else(|| p.downcast_ref::<&str>().copied()).unwrap_or("sem descrição");
            Err(Erro::com("O instalador encontrou um erro interno.", motivo))
        });
        if let Err(erro) = r {
            exec.registrar(&format!("FALHA: {erro}"));
            let mut pendencias = Vec::new();
            while let Some(acao) = diario.pop() {
                match exec.desfazer(&acao) {
                    Ok(()) => exec.registrar(&format!("desfeito: {acao:?}")),
                    Err(e) => {
                        exec.registrar(&format!("NAO desfeito: {acao:?}: {e}"));
                        pendencias.push(e.to_string());
                    }
                }
            }
            return Err(Falha { etapa, erro, pendencias });
        }
        feito += etapa.peso();
    }
    if let Some(&etapa) = etapas.last() {
        avisar(Progresso { etapa, fracao: 1.0, detalhe: "" });
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Cada etapa causa dois efeitos; a que falha causa um e quebra no meio.
    struct Falso {
        falhar: Option<Etapa>,
        panico: bool,
        efeitos: Vec<(Etapa, u8)>,
        emperrada: Option<(Etapa, u8)>,
    }

    impl Executor for Falso {
        type Acao = (Etapa, u8);
        fn executar(&mut self, e: Etapa, diario: &mut Vec<(Etapa, u8)>, avanco: &mut dyn FnMut(f32, &str)) -> Res<()> {
            for n in 0..2 {
                diario.push((e, n));
                self.efeitos.push((e, n));
                avanco((n + 1) as f32 / 2.0, "");
                assert!(!self.panico || self.falhar != Some(e), "estourou");
                if self.falhar == Some(e) {
                    return Err(Erro::novo("quebrou"));
                }
            }
            Ok(())
        }
        fn desfazer(&mut self, a: &(Etapa, u8)) -> Res<()> {
            assert_eq!(self.efeitos.pop(), Some(*a), "desfaz na ordem inversa");
            if self.emperrada == Some(*a) { Err(Erro::novo("emperrou")) } else { Ok(()) }
        }
        fn registrar(&mut self, _: &str) {}
    }

    fn falso(falhar: Option<Etapa>) -> Falso {
        Falso { falhar, panico: false, efeitos: vec![], emperrada: None }
    }

    #[test]
    fn falhar_em_qualquer_etapa_desfaz_tudo() {
        for etapa in montar(true) {
            let mut f = falso(Some(etapa));
            let falha = conduzir(&montar(true), &mut f, &mut |_| {}).unwrap_err();
            assert_eq!((falha.etapa, falha.pendencias.len(), f.efeitos.len()), (etapa, 0, 0));
        }
    }

    #[test]
    fn panico_tambem_desfaz() {
        let mut f = falso(Some(Etapa::Dados));
        f.panico = true;
        let falha = conduzir(&montar(true), &mut f, &mut |_| {}).unwrap_err();
        assert_eq!((falha.etapa, falha.erro.detalhe.as_str(), f.efeitos.len()), (Etapa::Dados, "estourou", 0));
    }

    #[test]
    fn o_que_nao_desfaz_e_relatado_e_nao_impede_o_resto() {
        let mut f = falso(Some(Etapa::Trocar));
        f.emperrada = Some((Etapa::Copiar, 1));
        let falha = conduzir(&montar(true), &mut f, &mut |_| {}).unwrap_err();
        assert_eq!((falha.pendencias, f.efeitos.len()), (vec!["emperrou".to_string()], 0));
    }
    #[test]
    fn progresso_so_cresce_e_termina_em_um() {
        let mut v = vec![];
        conduzir(&montar(true), &mut falso(None), &mut |p| v.push(p.fracao)).unwrap();
        assert!(v.windows(2).all(|p| p[0] <= p[1]), "{v:?}");
        assert_eq!((v[0], *v.last().unwrap()), (0.0, 1.0));
    }

    #[test]
    fn tranca_antes_de_copiar_e_copia_antes_de_parar() {
        let e = montar(false);
        let onde = |x| e.iter().position(|y| *y == x).unwrap();
        assert!(onde(Etapa::Proteger) < onde(Etapa::Copiar) && onde(Etapa::Copiar) < onde(Etapa::Parar) && onde(Etapa::Trocar) < onde(Etapa::Servico));
        assert!(!e.contains(&Etapa::Iniciar) && !e.contains(&Etapa::Abrir));
    }
}