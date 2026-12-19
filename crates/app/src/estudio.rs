//! Regras do Estudio, sem tela: rascunho com historico, camadas, o que vai para as luzes e combinacoes ao acaso.
use crate::editor;
use matiz_nucleo::efeitos;
use matiz_nucleo::{Camada, Cor, Direcao, Iluminacao, Mistura, Preset, TipoEfeito};

const MAX_HISTORICO: usize = 100;

/// Nome e explicacao de cada mistura, para quem nunca abriu um editor de imagem.
pub const MISTURAS: [(Mistura, &str, &str); 5] = [
    (Mistura::Somar, "Somar luz", "Acende por cima do que já existe. Onde a camada é preta, nada muda."),
    (Mistura::Normal, "Cobrir", "Fica na frente e esconde o que está embaixo, conforme a opacidade."),
    (Mistura::Clarear, "Clarear", "Em cada LED, vence a luz mais forte."),
    (Mistura::Multiplicar, "Tingir", "Colore o que está embaixo, como uma folha transparente colorida."),
    (Mistura::Mascara, "Recortar", "Só deixa ver o que está embaixo onde esta camada acende."),
];

pub fn nome_da_mistura(m: Mistura) -> &'static str {
    MISTURAS.iter().find(|x| x.0 == m).map_or("", |x| x.1)
}

/// O editor de efeito trabalha com `Iluminacao`; a opacidade ocupa o lugar do brilho.
pub fn como_efeito(c: &Camada) -> Iluminacao {
    Iluminacao { efeito: c.efeito, cores: c.cores.clone(), velocidade: c.velocidade, brilho: c.opacidade, tamanho: c.tamanho, direcao: c.direcao, camadas: Vec::new() }
}

pub fn de_efeito(i: Iluminacao, c: &mut Camada) {
    (c.efeito, c.cores, c.velocidade, c.opacidade, c.tamanho, c.direcao) = (i.efeito, i.cores, i.velocidade, i.brilho, i.tamanho, i.direcao);
}

#[derive(Clone, PartialEq, Debug)]
struct Passo {
    iluminacao: Iluminacao,
    selecionada: usize,
}

/// Para onde o usuario queria ir quando ainda havia algo sem salvar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Saida<P> {
    Pagina(P),
    Fechar,
    /// O Matiz vai fechar para se atualizar.
    Atualizar,
}

pub struct Estudio<P> {
    rascunho: Iluminacao,
    /// Cresce a cada mudanca; as previas comparam com o ultimo valor visto.
    pub versao: u64,
    /// 0 e a base; 1 em diante, as camadas, de baixo para cima.
    pub selecionada: usize,
    /// De onde partiu ou o que foi salvo por ultimo; diferente disso, ha algo a perder.
    referencia: Iluminacao,
    salvo: Option<Iluminacao>,
    /// Nome sugerido ao salvar.
    pub nome: String,
    passado: Vec<Passo>,
    futuro: Vec<Passo>,
    gesto: Option<u64>,
    mostrar: bool,
    /// As luzes de antes do Estudio, para devolver.
    anterior: Option<Iluminacao>,
    enviado: Option<Iluminacao>,
    pub saindo: Option<Saida<P>>,
}

impl<P: Copy> Estudio<P> {
    pub fn novo(mut i: Iluminacao, nome: impl Into<String>) -> Self {
        i.normalizar();
        Self {
            referencia: i.clone(),
            rascunho: i,
            versao: 0,
            selecionada: 0,
            salvo: None,
            nome: nome.into(),
            passado: Vec::new(),
            futuro: Vec::new(),
            gesto: None,
            mostrar: true,
            anterior: None,
            enviado: None,
            saindo: None,
        }
    }

    pub fn rascunho(&self) -> &Iluminacao {
        &self.rascunho
    }

    pub fn sujo(&self) -> bool {
        self.rascunho != self.referencia
    }

    pub fn mostrando(&self) -> bool {
        self.mostrar
    }

    fn passo(&self) -> Passo {
        Passo { iluminacao: self.rascunho.clone(), selecionada: self.selecionada }
    }

    fn por(&mut self, p: Passo) {
        self.rascunho = p.iluminacao;
        self.selecionada = p.selecionada.min(self.rascunho.camadas.len());
        self.versao += 1;
    }

    /// Troca o rascunho. Mudancas do mesmo `gesto` (um arrasto) viram um passo so no historico.
    pub fn mudar(&mut self, mut novo: Iluminacao, gesto: Option<u64>) {
        novo.normalizar();
        if novo == self.rascunho {
            return;
        }
        if gesto.is_none() || gesto != self.gesto {
            self.passado.push(self.passo());
            if self.passado.len() > MAX_HISTORICO {
                self.passado.remove(0);
            }
        }
        self.gesto = gesto;
        self.futuro.clear();
        self.por(Passo { iluminacao: novo, selecionada: self.selecionada });
    }

    pub fn pode_desfazer(&self) -> bool {
        !self.passado.is_empty()
    }

    pub fn pode_refazer(&self) -> bool {
        !self.futuro.is_empty()
    }

    pub fn desfazer(&mut self) {
        if let Some(p) = self.passado.pop() {
            self.futuro.push(self.passo());
            self.gesto = None;
            self.por(p);
        }
    }

    pub fn refazer(&mut self) {
        if let Some(p) = self.futuro.pop() {
            self.passado.push(self.passo());
            self.gesto = None;
            self.por(p);
        }
    }

    /// Recomeca de outro ponto. Da para desfazer, entao nao precisa perguntar.
    pub fn comecar_de(&mut self, i: Iluminacao, nome: &str) {
        self.mudar(i, None);
        self.selecionada = 0;
        self.referencia = self.rascunho.clone();
        self.nome = nome.to_owned();
    }

    pub fn pode_adicionar(&self) -> bool {
        self.rascunho.camadas.len() < Iluminacao::MAX_CAMADAS
    }

    /// Entra logo acima da selecionada e passa a ser a selecionada.
    fn inserir(&mut self, c: Camada) {
        if self.pode_adicionar() {
            let mut i = self.rascunho.clone();
            let onde = self.selecionada.min(i.camadas.len());
            i.camadas.insert(onde, c);
            self.mudar(i, None);
            self.selecionada = onde + 1;
        }
    }

    pub fn adicionar(&mut self) {
        self.inserir(Camada::default());
    }

    pub fn duplicar(&mut self, k: usize) {
        if !self.pode_adicionar() {
            return;
        }
        let copia = match k.checked_sub(1) {
            Some(c) => self.rascunho.camadas.get(c).cloned(),
            None => {
                let mut c = Camada { mistura: Mistura::Normal, opacidade: 0.5, ..Default::default() };
                de_efeito(Iluminacao { brilho: 0.5, ..self.rascunho.clone() }, &mut c);
                Some(c)
            }
        };
        if let Some(c) = copia {
            self.selecionada = k;
            self.inserir(c);
        }
    }

    pub fn excluir(&mut self, k: usize) {
        if k == 0 || k > self.rascunho.camadas.len() {
            return;
        }
        let mut i = self.rascunho.clone();
        i.camadas.remove(k - 1);
        let antes = self.selecionada;
        self.mudar(i, None);
        self.selecionada = if antes >= k { antes - 1 } else { antes };
    }

    pub fn alternar(&mut self, k: usize) {
        let mut i = self.rascunho.clone();
        if let Some(c) = k.checked_sub(1).and_then(|c| i.camadas.get_mut(c)) {
            c.ativa = !c.ativa;
            self.mudar(i, None);
        }
    }

    /// Troca a camada de lugar com a vizinha. A base nao sai do lugar. Devolve a nova posicao.
    pub fn mover(&mut self, k: usize, para_cima: bool, gesto: Option<u64>) -> usize {
        let outra = if para_cima { k + 1 } else { k.saturating_sub(1) };
        if k == 0 || outra == 0 || outra > self.rascunho.camadas.len() {
            return k;
        }
        let mut i = self.rascunho.clone();
        i.camadas.swap(k - 1, outra - 1);
        self.mudar(i, gesto);
        self.selecionada = if self.selecionada == k {
            outra
        } else if self.selecionada == outra {
            k
        } else {
            self.selecionada
        };
        outra
    }

    pub fn salvou(&mut self, nome: &str) {
        self.referencia = self.rascunho.clone();
        self.salvo = Some(self.rascunho.clone());
        self.nome = nome.to_owned();
    }

    // ------------------------------------------------------------ luzes

    /// O que mandar agora, se a alavanca estiver ligada e algo tiver mudado.
    pub fn para_as_luzes(&mut self, global: &Iluminacao) -> Option<Iluminacao> {
        if !self.mostrar {
            return None;
        }
        if self.anterior.is_none() {
            self.anterior = Some(global.clone());
            self.enviado = Some(global.clone());
        }
        if self.enviado.as_ref() == Some(&self.rascunho) {
            return None;
        }
        self.enviado = Some(self.rascunho.clone());
        self.enviado.clone()
    }

    /// Devolve o que restaurar. Se outra pessoa (a bandeja, por exemplo) trocou o efeito no meio, respeita a troca.
    fn devolver(&mut self, global: &Iluminacao) -> Option<Iluminacao> {
        let (anterior, enviado) = (self.anterior.take(), self.enviado.take());
        anterior.filter(|a| a != global && enviado.as_ref() == Some(global))
    }

    pub fn definir_mostrar(&mut self, v: bool, global: &Iluminacao) -> Option<Iluminacao> {
        if self.mostrar == v {
            return None;
        }
        self.mostrar = v;
        if v { self.para_as_luzes(global) } else { self.devolver(global) }
    }

    /// Ao sair: o que foi salvo continua nas luzes; o resto volta a ser como antes.
    pub fn sair(&mut self, global: &Iluminacao) -> Option<Iluminacao> {
        if self.salvo.as_ref() == Some(&self.rascunho) {
            return None;
        }
        self.devolver(global)
    }
}

/// "Neon" vira "Neon 2", "Neon 3"... ate achar um que nao exista, sem passar de 40 letras.
pub fn nome_livre<'a>(nome: &str, usados: impl Iterator<Item = &'a str> + Clone) -> String {
    let nome = nome.trim();
    let nome = if nome.is_empty() { "Meu efeito" } else { nome };
    let existe = |n: &str| usados.clone().any(|u| u.to_lowercase() == n.to_lowercase());
    let curto = |max: usize| nome.chars().take(max).collect::<String>().trim_end().to_owned();
    if !existe(&curto(40)) {
        return curto(40);
    }
    // "Neon 2" duplicado vira "Neon 3", e nao "Neon 2 2".
    let (raiz, inicio) = match nome.rsplit_once(' ').and_then(|(r, n)| Some((r, n.parse::<u32>().ok()?))) {
        Some((r, n)) if n < 1000 && !r.trim().is_empty() => (r.trim_end().to_owned(), n + 1),
        _ => (nome.to_owned(), 2),
    };
    (inicio..).map(|n| {
        let fim = format!(" {n}");
        let r: String = raiz.chars().take(40 - fim.len()).collect();
        format!("{}{fim}", r.trim_end())
    })
    .find(|n| !existe(n))
    .unwrap_or_default()
}

/// Busca sem diferenciar maiusculas nem acentos, com todas as palavras, no nome, no efeito e nas camadas.
pub fn combina(p: &Preset, busca: &str) -> bool {
    let camadas: String = p.iluminacao.camadas.iter().filter(|c| c.ativa).map(|c| format!(" {}", efeitos::nome(c.efeito))).collect();
    contem(&format!("{} {}{camadas}", p.nome, efeitos::nome(p.iluminacao.efeito)), busca)
}

/// O nome de um grupo tem todas as palavras procuradas.
pub fn contem(texto: &str, busca: &str) -> bool {
    let alvo = simples(texto);
    simples(busca).split_whitespace().all(|p| alvo.contains(p))
}

fn simples(t: &str) -> String {
    t.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' => 'e',
            'í' | 'ì' => 'i',
            'ó' | 'ô' | 'õ' | 'ò' => 'o',
            'ú' | 'ü' | 'ù' => 'u',
            'ç' => 'c',
            '-' => ' ',
            c => c,
        })
        .collect()
}

// ---------------------------------------------------------------- surpresa

struct Acaso(u64);

impl Acaso {
    fn novo(semente: u64) -> Self {
        Self(semente ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn bits(&mut self) -> u64 {
        // SplitMix64: qualquer semente serve, inclusive zero.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn entre(&mut self, de: f32, ate: f32) -> f32 {
        de + (ate - de) * ((self.bits() >> 40) as f32 / (1u64 << 24) as f32)
    }

    fn um<T: Copy>(&mut self, de: &[T]) -> T {
        de[(self.bits() % de.len() as u64) as usize]
    }
}

/// Cores da base, sempre vizinhas (tons opostos se misturam em cinza no caminho), e uma cor de destaque para as camadas.
fn paleta(a: &mut Acaso) -> (Vec<Cor>, Cor) {
    let h = a.entre(0.0, 1.0);
    let s = a.entre(0.85, 1.0);
    let base = match a.bits() % 4 {
        // Um tom so, em tres intensidades.
        0 => vec![Cor::de_hsv(h, s, 1.0), Cor::de_hsv(h + 0.02, s * 0.65, 1.0), Cor::de_hsv(h - 0.02, s, 0.5)],
        k => {
            let passo = if k == 1 { a.entre(0.05, 0.08) } else { a.entre(0.09, 0.14) };
            vec![Cor::de_hsv(h, s, 1.0), Cor::de_hsv(h + passo, s, 1.0), Cor::de_hsv(h - passo, s, 0.9)]
        }
    };
    let destaque = if a.bits() % 5 < 2 { Cor::de_hsv(h + 0.5, 0.75, 1.0) } else { Cor::de_hsv(h + 0.03, 0.35, 1.0) };
    (base, destaque)
}

/// Combinacao pronta: uma base calma e uma ou duas camadas discretas, da mesma familia de cores.
pub fn surpresa(semente: u64) -> Iluminacao {
    use TipoEfeito::*;
    let a = &mut Acaso::novo(semente);
    let (cores, contraste) = paleta(a);
    let direcoes = [Direcao::Direita, Direcao::Esquerda, Direcao::Cima, Direcao::Expandir, Direcao::Contrair];
    let mut i = Iluminacao {
        efeito: a.um(&[OndaCores, OndaCores, Aurora, Plasma, Plasma, Espiral, Gradiente]),
        cores: cores.clone(),
        velocidade: a.entre(0.25, 0.5),
        brilho: 1.0,
        tamanho: a.entre(0.45, 0.85),
        direcao: a.um(&direcoes),
        camadas: Vec::new(),
    };
    let claro = cores[0].misturar(Cor::BRANCO, a.entre(0.55, 0.85));
    let mut opcoes = vec![
        Camada { efeito: Faiscas, cores: vec![claro], mistura: Mistura::Somar, opacidade: a.entre(0.5, 0.85), velocidade: a.entre(0.3, 0.6), tamanho: a.entre(0.2, 0.45), ..Default::default() },
        Camada { efeito: Cometa, cores: vec![claro, Cor::PRETO], mistura: Mistura::Somar, opacidade: a.entre(0.5, 0.8), velocidade: a.entre(0.3, 0.55), tamanho: a.entre(0.3, 0.6), direcao: i.direcao, ..Default::default() },
        Camada { efeito: Varredura, cores: vec![contraste, Cor::PRETO], mistura: Mistura::Clarear, opacidade: a.entre(0.6, 0.9), velocidade: a.entre(0.25, 0.5), tamanho: a.entre(0.3, 0.6), direcao: a.um(&direcoes), ..Default::default() },
        Camada { efeito: Vagalumes, cores: vec![claro, contraste], mistura: Mistura::Somar, opacidade: a.entre(0.6, 0.9), velocidade: a.entre(0.2, 0.45), tamanho: a.entre(0.3, 0.6), ..Default::default() },
        Camada { efeito: Chuva, cores: vec![claro], mistura: Mistura::Clarear, opacidade: a.entre(0.6, 0.9), velocidade: a.entre(0.25, 0.45), tamanho: a.entre(0.2, 0.45), ..Default::default() },
        Camada { efeito: Ondulacao, cores: vec![contraste], mistura: Mistura::Somar, opacidade: a.entre(0.4, 0.7), velocidade: a.entre(0.2, 0.4), tamanho: a.entre(0.4, 0.7), ..Default::default() },
        // Uma respiracao fraca por cima da vida sem apagar nada.
        Camada { efeito: Respiracao, cores: vec![Cor::BRANCO], mistura: Mistura::Multiplicar, opacidade: a.entre(0.25, 0.45), velocidade: a.entre(0.2, 0.4), ..Default::default() },
    ];
    let quantas = if a.bits() % 10 < 7 { 1 } else { 2 };
    for _ in 0..quantas {
        let k = (a.bits() % opcoes.len() as u64) as usize;
        i.camadas.push(opcoes.swap_remove(k));
    }
    // Tingir age sobre o que esta embaixo: vem antes das camadas que acendem.
    i.camadas.sort_by_key(|c| c.mistura != Mistura::Multiplicar);
    editor::completar_paleta(&mut i);
    i.normalizar();
    i
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::efeitos::{calcular, Contexto, Ponto};

    type E = Estudio<u8>;

    fn fixa(r: u8) -> Iluminacao {
        Iluminacao::fixa(Cor::nova(r, 0, 0))
    }

    fn camada(e: TipoEfeito) -> Camada {
        Camada { efeito: e, ..Default::default() }
    }

    fn com_tres() -> E {
        E::novo(Iluminacao { camadas: vec![camada(TipoEfeito::Faiscas), camada(TipoEfeito::Cometa), camada(TipoEfeito::Aurora)], ..fixa(1) }, "x")
    }

    fn ordem(e: &E) -> Vec<TipoEfeito> {
        e.rascunho().camadas.iter().map(|c| c.efeito).collect()
    }

    #[test]
    fn desfazer_e_refazer() {
        let mut e = E::novo(fixa(1), "");
        e.mudar(fixa(2), None);
        e.mudar(fixa(3), None);
        e.desfazer();
        assert_eq!(*e.rascunho(), fixa(2));
        e.desfazer();
        assert_eq!(*e.rascunho(), fixa(1));
        assert!(!e.pode_desfazer() && e.pode_refazer());
        e.desfazer();
        assert_eq!(*e.rascunho(), fixa(1), "sem passado, nada acontece");
        e.refazer();
        assert_eq!(*e.rascunho(), fixa(2));
        e.mudar(fixa(9), None);
        assert!(!e.pode_refazer(), "mudar depois de desfazer descarta o futuro");
    }

    #[test]
    fn um_arrasto_e_um_passo_so() {
        let mut e = E::novo(fixa(1), "");
        for r in 2..50 {
            e.mudar(fixa(r), Some(7));
        }
        e.mudar(fixa(60), Some(8));
        e.desfazer();
        assert_eq!(*e.rascunho(), fixa(49));
        e.desfazer();
        assert_eq!(*e.rascunho(), fixa(1));
    }

    #[test]
    fn historico_tem_limite_e_ignora_mudanca_igual() {
        let mut e = E::novo(fixa(1), "");
        e.mudar(fixa(1), None);
        assert!(!e.pode_desfazer());
        for k in 0..300u32 {
            e.mudar(Iluminacao { velocidade: (k % 101) as f32 / 101.0, ..fixa((k % 250) as u8) }, None);
        }
        assert_eq!(e.passado.len(), MAX_HISTORICO);
    }

    #[test]
    fn reordenar_leva_a_selecao_e_respeita_a_base() {
        use TipoEfeito::*;
        let mut e = com_tres();
        e.selecionada = 1;
        assert_eq!(e.mover(1, true, None), 2);
        assert_eq!((ordem(&e), e.selecionada), (vec![Cometa, Faiscas, Aurora], 2));
        assert_eq!(e.mover(3, true, None), 3, "ja esta no topo");
        assert_eq!(e.mover(1, false, None), 1, "nao passa para baixo da base");
        assert_eq!(e.mover(0, true, None), 0, "a base nao sai do lugar");
        assert_eq!(e.mover(3, false, None), 2);
        assert_eq!((ordem(&e), e.selecionada), (vec![Cometa, Aurora, Faiscas], 3), "a selecao segue a camada, nao o lugar");
        e.desfazer();
        e.desfazer();
        assert_eq!(ordem(&e), [Faiscas, Cometa, Aurora]);
    }

    #[test]
    fn camadas_tem_limite_e_a_base_nao_se_exclui() {
        let mut e = E::novo(fixa(1), "");
        for _ in 0..9 {
            e.adicionar();
        }
        assert_eq!(e.rascunho().camadas.len(), Iluminacao::MAX_CAMADAS);
        assert_eq!(e.selecionada, Iluminacao::MAX_CAMADAS);
        e.duplicar(1);
        assert_eq!(e.rascunho().camadas.len(), Iluminacao::MAX_CAMADAS);
        e.excluir(0);
        e.excluir(99);
        assert_eq!(e.rascunho().camadas.len(), Iluminacao::MAX_CAMADAS);
        e.excluir(4);
        assert_eq!(e.selecionada, 3);
        e.alternar(1);
        assert!(!e.rascunho().camadas[0].ativa);
        e.alternar(0);
        e.desfazer();
        assert!(e.rascunho().camadas[0].ativa, "alternar a base nao cria passo");
    }

    #[test]
    fn duplicar_poe_a_copia_logo_acima() {
        use TipoEfeito::*;
        let mut e = com_tres();
        e.duplicar(1);
        assert_eq!((ordem(&e), e.selecionada), (vec![Faiscas, Faiscas, Cometa, Aurora], 2));
        let mut e = E::novo(Iluminacao { efeito: OndaArcoIris, ..fixa(1) }, "");
        e.duplicar(0);
        assert_eq!(ordem(&e), [OndaArcoIris], "a base vira uma camada");
    }

    #[test]
    fn sair_sem_salvar_devolve_as_luzes() {
        let mut e = E::novo(fixa(1), "");
        assert_eq!(e.para_as_luzes(&fixa(1)), None, "entrar com o efeito atual nao manda nada");
        e.mudar(fixa(2), None);
        assert!(e.sujo());
        assert_eq!(e.para_as_luzes(&fixa(1)), Some(fixa(2)));
        assert_eq!(e.para_as_luzes(&fixa(2)), None, "nao repete");
        assert_eq!(e.sair(&fixa(2)), Some(fixa(1)));
    }

    #[test]
    fn salvar_mantem_nas_luzes() {
        let mut e = E::novo(fixa(1), "");
        e.para_as_luzes(&fixa(1));
        e.mudar(fixa(2), None);
        e.para_as_luzes(&fixa(1));
        e.salvou("Meu");
        assert!(!e.sujo());
        assert_eq!(e.sair(&fixa(2)), None);
        e.mudar(fixa(3), None);
        e.para_as_luzes(&fixa(2));
        assert!(e.sujo());
        assert_eq!(e.sair(&fixa(3)), Some(fixa(1)), "mudou depois de salvar");
    }

    #[test]
    fn editar_um_preset_mostra_e_depois_devolve() {
        let mut e = E::novo(fixa(5), "Preset");
        assert_eq!(e.para_as_luzes(&fixa(1)), Some(fixa(5)));
        assert!(!e.sujo(), "so olhar nao e mudanca");
        assert_eq!(e.sair(&fixa(5)), Some(fixa(1)));
    }

    #[test]
    fn troca_feita_por_fora_e_respeitada() {
        let mut e = E::novo(fixa(5), "");
        e.para_as_luzes(&fixa(1));
        assert_eq!(e.sair(&fixa(77)), None);
    }

    #[test]
    fn alavanca_desligada_nao_manda_e_devolve() {
        let mut e = E::novo(fixa(5), "");
        e.para_as_luzes(&fixa(1));
        assert_eq!(e.definir_mostrar(false, &fixa(5)), Some(fixa(1)));
        e.mudar(fixa(6), None);
        assert_eq!(e.para_as_luzes(&fixa(1)), None);
        assert_eq!(e.sair(&fixa(1)), None);
        assert_eq!(e.definir_mostrar(true, &fixa(1)), Some(fixa(6)));
    }

    #[test]
    fn recomecar_da_para_desfazer() {
        let mut e = com_tres();
        e.mudar(fixa(8), None);
        e.comecar_de(fixa(9), "Outro");
        assert!(!e.sujo() && e.nome == "Outro");
        e.desfazer();
        assert_eq!(*e.rascunho(), fixa(8));
        assert!(e.sujo());
    }

    #[test]
    fn nomes_livres() {
        let usados = ["Neon", "Neon 2", "neon 3", "Mar"];
        let n = |t: &str| nome_livre(t, usados.iter().copied());
        assert_eq!(n("Fogo"), "Fogo");
        assert_eq!(n("neon"), "neon 4");
        assert_eq!(n("Neon 2"), "Neon 4");
        assert_eq!(n("Mar"), "Mar 2");
        assert_eq!(n("   "), "Meu efeito");
        let longo = "é".repeat(60);
        let cortado: String = longo.chars().take(40).collect();
        let novo = nome_livre(&longo, [cortado.as_str()].into_iter());
        assert!(novo.chars().count() <= 40 && novo != cortado, "{novo}");
    }

    #[test]
    fn busca_ignora_acento_e_caixa() {
        let p = Preset { nome: "Arco-íris calmo".into(), iluminacao: fixa(1) };
        for b in ["", "ARCO", "iris", "calmo arco", "arco-iris", "cor fixa"] {
            assert!(combina(&p, b), "{b}");
        }
        assert!(!combina(&p, "neon"));
    }

    #[test]
    fn surpresa_e_valida_discreta_e_nunca_apagada() {
        let pontos: Vec<Ponto> = (0..40).map(|k| Ponto { x: (k % 10) as f32 / 9.0, y: (k / 10) as f32 / 3.0 }).collect();
        let mut diferentes = Vec::new();
        for s in 0..300 {
            let i = surpresa(s);
            assert_eq!(i, surpresa(s), "a mesma semente da o mesmo efeito");
            let mut normal = i.clone();
            normal.normalizar();
            assert_eq!(i, normal);
            assert!((1..=2).contains(&i.camadas.len()));
            let p = efeitos::parametros(i.efeito);
            assert!(i.cores.len() >= p.cores_min && i.cores.len() <= 3);
            for c in &i.camadas {
                assert!(c.cores.len() <= efeitos::parametros(c.efeito).cores_max && c.opacidade >= 0.2);
            }
            let mut saida = Vec::new();
            for k in 0..6 {
                calcular(&i, k as f64 * 1.7, &pontos, &Contexto::default(), &mut saida);
                let luz = saida.iter().map(|c| c.r.max(c.g).max(c.b) as u32).sum::<u32>() / saida.len() as u32;
                assert!(luz > 45, "semente {s} escura demais: {luz}");
            }
            if !diferentes.contains(&i) {
                diferentes.push(i);
            }
        }
        assert!(diferentes.len() > 290);
    }
}
