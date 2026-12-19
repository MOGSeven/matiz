//! Motor de efeitos: funcoes puras do tempo e da posicao, sem estado, iguais no servico e na previa.
use crate::{Camada, ConfigDispositivo, Cor, Direcao, Iluminacao, Mistura, TipoEfeito};
use std::cell::Cell;
use std::f32::consts::TAU;

/// Posicao no mapa comum (0..=1), ja com `Posicao` do dispositivo aplicada.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Ponto {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Contexto {
    /// Temperatura da GPU em graus Celsius, para o efeito Temperatura.
    pub temperatura_c: Option<f32>,
}

/// Quais ajustes cada efeito usa; a interface so mostra os que fazem diferenca.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Parametros {
    pub cores_min: usize,
    pub cores_max: usize,
    pub velocidade: bool,
    pub tamanho: bool,
    pub direcao: bool,
}

pub const TODOS: [TipoEfeito; 24] = [
    TipoEfeito::Fixo,
    TipoEfeito::Gradiente,
    TipoEfeito::Respiracao,
    TipoEfeito::CicloCores,
    TipoEfeito::OndaArcoIris,
    TipoEfeito::OndaCores,
    TipoEfeito::Cometa,
    TipoEfeito::Varredura,
    TipoEfeito::Faiscas,
    TipoEfeito::Fogo,
    TipoEfeito::Aurora,
    TipoEfeito::Batimento,
    TipoEfeito::Alternar,
    TipoEfeito::Temperatura,
    TipoEfeito::Chuva,
    TipoEfeito::Ondulacao,
    TipoEfeito::RodaCores,
    TipoEfeito::Espiral,
    TipoEfeito::Plasma,
    TipoEfeito::Vagalumes,
    TipoEfeito::Relampago,
    TipoEfeito::Perseguicao,
    TipoEfeito::Empilhar,
    TipoEfeito::Mare,
];

pub fn nome(e: TipoEfeito) -> &'static str {
    match e {
        TipoEfeito::Fixo => "Cor fixa",
        TipoEfeito::Gradiente => "Gradiente",
        TipoEfeito::Respiracao => "Respiração",
        TipoEfeito::CicloCores => "Ciclo de cores",
        TipoEfeito::OndaArcoIris => "Onda arco-íris",
        TipoEfeito::OndaCores => "Onda de cores",
        TipoEfeito::Cometa => "Cometa",
        TipoEfeito::Varredura => "Varredura",
        TipoEfeito::Faiscas => "Faíscas",
        TipoEfeito::Fogo => "Fogo",
        TipoEfeito::Aurora => "Aurora",
        TipoEfeito::Batimento => "Batimento",
        TipoEfeito::Alternar => "Alternar",
        TipoEfeito::Temperatura => "Temperatura",
        TipoEfeito::Chuva => "Chuva",
        TipoEfeito::Ondulacao => "Ondulação",
        TipoEfeito::RodaCores => "Roda de cores",
        TipoEfeito::Espiral => "Espiral",
        TipoEfeito::Plasma => "Plasma",
        TipoEfeito::Vagalumes => "Vaga-lumes",
        TipoEfeito::Relampago => "Relâmpago",
        TipoEfeito::Perseguicao => "Perseguição",
        TipoEfeito::Empilhar => "Empilhar",
        TipoEfeito::Mare => "Maré",
    }
}

pub fn descricao(e: TipoEfeito) -> &'static str {
    match e {
        TipoEfeito::Fixo => "Uma única cor, sem movimento.",
        TipoEfeito::Gradiente => "Transição parada entre as cores escolhidas.",
        TipoEfeito::Respiracao => "A luz acende e apaga devagar, uma cor de cada vez.",
        TipoEfeito::CicloCores => "Tudo muda de cor junto; com uma só cor, percorre o arco-íris.",
        TipoEfeito::OndaArcoIris => "Todas as cores do arco-íris em movimento.",
        TipoEfeito::OndaCores => "As cores escolhidas correm em onda.",
        TipoEfeito::Cometa => "Um ponto de luz com cauda; a segunda cor é o fundo.",
        TipoEfeito::Varredura => "Uma faixa de luz que vai e volta; a segunda cor é o fundo.",
        TipoEfeito::Faiscas => "Pontos de luz que acendem e apagam ao acaso.",
        TipoEfeito::Fogo => "Chamas que sobem, da cor mais escura à mais quente.",
        TipoEfeito::Aurora => "As cores se misturam lentamente, como uma aurora boreal.",
        TipoEfeito::Batimento => "Dois pulsos seguidos, como um coração.",
        TipoEfeito::Alternar => "Faixas que trocam de cor entre si.",
        TipoEfeito::Temperatura => "A cor acompanha a temperatura da placa de vídeo, de 35 a 85 °C.",
        TipoEfeito::Chuva => "Gotas que caem deixando um rastro de luz.",
        TipoEfeito::Ondulacao => "Anéis que nascem em pontos variados e se expandem, como pingos na água.",
        TipoEfeito::RodaCores => "A paleta gira em volta do centro; com uma só cor, mostra o arco-íris.",
        TipoEfeito::Espiral => "Braços de cor que giram do centro para fora.",
        TipoEfeito::Plasma => "Manchas de cor que se fundem como um fluido.",
        TipoEfeito::Vagalumes => "Poucos pontos suaves que vagam e respiram.",
        TipoEfeito::Relampago => "Céu escuro com clarões suaves e espaçados; a segunda cor é o céu.",
        TipoEfeito::Perseguicao => "Blocos de luz que correm um atrás do outro.",
        TipoEfeito::Empilhar => "Blocos chegam e se acumulam até encher tudo.",
        TipoEfeito::Mare => "Um nível de luz que sobe e desce; as cores vão do fundo à superfície.",
    }
}

pub fn parametros(e: TipoEfeito) -> Parametros {
    let (cores_min, cores_max, velocidade, tamanho, direcao) = match e {
        TipoEfeito::Fixo => (1, 1, false, false, false),
        TipoEfeito::Gradiente => (2, 8, false, false, true),
        TipoEfeito::Respiracao | TipoEfeito::CicloCores | TipoEfeito::Batimento => (1, 8, true, false, false),
        TipoEfeito::OndaArcoIris => (0, 0, true, true, true),
        TipoEfeito::OndaCores | TipoEfeito::Alternar => (2, 8, true, true, true),
        TipoEfeito::Cometa | TipoEfeito::Varredura => (1, 2, true, true, true),
        TipoEfeito::Faiscas | TipoEfeito::Fogo => (1, 8, true, true, false),
        TipoEfeito::Aurora => (2, 8, true, true, false),
        TipoEfeito::Temperatura => (2, 8, false, false, false),
        TipoEfeito::RodaCores => (0, 8, true, true, false),
        TipoEfeito::Plasma => (2, 8, true, true, false),
        TipoEfeito::Relampago => (1, 2, true, true, false),
        TipoEfeito::Chuva | TipoEfeito::Ondulacao | TipoEfeito::Espiral | TipoEfeito::Vagalumes | TipoEfeito::Mare => (1, 8, true, true, false),
        TipoEfeito::Perseguicao | TipoEfeito::Empilhar => (1, 8, true, true, true),
    };
    Parametros { cores_min, cores_max, velocidade, tamanho, direcao }
}

/// Falso quando a saida nao muda com o tempo; o servico entao envia uma vez e dorme.
pub fn animado(i: &Iluminacao) -> bool {
    let move_se = |e: TipoEfeito| !matches!(e, TipoEfeito::Fixo | TipoEfeito::Gradiente);
    unidade(i.brilho, 1.0) > 0.0 && (move_se(i.efeito) || visiveis(i).any(|c| move_se(c.efeito)))
}

fn visiveis(i: &Iluminacao) -> impl Iterator<Item = &Camada> {
    i.camadas.iter().take(Iluminacao::MAX_CAMADAS).filter(|c| c.ativa && unidade(c.opacidade, 1.0) > 0.0)
}

/// Cor em ponto flutuante (0..=255): arredondar so no fim evita degraus visiveis em luz baixa.
type Rgb = [f32; 3];

const PRETO: Rgb = [0.0; 3];
const FOGO_PADRAO: [Cor; 3] = [Cor::nova(255, 40, 0), Cor::nova(255, 110, 0), Cor::nova(255, 190, 40)];

fn rgb(c: Cor) -> Rgb {
    [c.r as f32, c.g as f32, c.b as f32]
}

fn escalar(c: Rgb, f: f32) -> Rgb {
    c.map(|v| v * f)
}

fn misturar(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}

fn somar(a: Rgb, b: Rgb) -> Rgb {
    std::array::from_fn(|k| a[k] + b[k])
}

fn arco_iris(volta: f32) -> Rgb {
    let h = volta.rem_euclid(1.0) * 6.0;
    [(h - 3.0).abs() - 1.0, 2.0 - (h - 2.0).abs(), 2.0 - (h - 4.0).abs()].map(|v| v.clamp(0.0, 1.0) * 255.0)
}

/// Valor de 0 a 1, com padrao para NaN e infinito.
fn unidade(v: f32, padrao: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        padrao
    }
}

/// Interpolacao geometrica: o meio do controle fica no meio do que se percebe.
fn escala(de: f32, ate: f32, v: f32) -> f32 {
    de * (ate / de).powf(v)
}

fn suave(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// Fracao do ciclo (0..1). A reducao e feita em f64 para nao perder precisao com o servico ligado por semanas.
fn fase(t: f64, periodo: f32) -> f32 {
    (t / periodo as f64).rem_euclid(1.0) as f32
}

/// Indice da cor da vez e fracao (0..=1) dentro dela, em uma sequencia de `n` cores.
fn etapa(t: f64, periodo: f32, n: usize) -> (usize, f32) {
    // rem_euclid pode devolver exatamente `n` por arredondamento, com t negativo minusculo.
    let pos = (t / periodo as f64).rem_euclid(n as f64);
    (pos as usize % n, pos.fract() as f32)
}

/// Bem mais barata que `hypot`, cuja protecao contra estouro nao faz falta com posicoes pequenas.
fn distancia(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// Numero do ciclo e fracao (0..=1) dentro dele, para sortear de novo a cada ciclo.
fn ciclo(pos: f64) -> (i64, f32) {
    let inteiro = pos.floor();
    (inteiro as i64, (pos - inteiro) as f32)
}

/// Pseudoaleatorio de 0 a 1, sempre igual para a mesma entrada.
fn acaso(a: i64, b: i64) -> f32 {
    let mut h = (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h = (h ^ (h >> 32)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    h = (h ^ (h >> 29)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Ruido de valor 2D, suave. O eixo y tem base inteira separada, para continuar exato com t grande.
fn ruido(x: f32, y: f32, base_y: i64) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (suave(x - xi), suave(y - yi));
    let (xi, yi) = (xi as i64, base_y.wrapping_add(yi as i64));
    let linha = |ly: i64| {
        let (a, b) = (acaso(xi, ly), acaso(xi.wrapping_add(1), ly));
        a + (b - a) * fx
    };
    let (a, b) = (linha(yi), linha(yi.wrapping_add(1)));
    a + (b - a) * fy
}

/// Paleta na pilha, para nao alocar por quadro.
struct Paleta {
    cores: [Rgb; Iluminacao::MAX_CORES + 1],
    n: usize,
}

impl Paleta {
    fn nova(cores: &[Cor]) -> Self {
        let mut p = Self { cores: [PRETO; Iluminacao::MAX_CORES + 1], n: 0 };
        for &c in cores.iter().take(Iluminacao::MAX_CORES) {
            p.incluir(rgb(c));
        }
        p
    }

    fn incluir(&mut self, c: Rgb) {
        if let Some(vaga) = self.cores.get_mut(self.n) {
            *vaga = c;
            self.n += 1;
        }
    }

    /// Com uma cor so, inclui uma versao dela com outra intensidade, para o movimento aparecer.
    fn com_par(mut self, intensidade: f32) -> Self {
        if self.n == 1 {
            self.incluir(escalar(self.cores[0], intensidade));
        }
        self
    }

    /// Da primeira (0) a ultima (1), sem voltar ao inicio.
    fn linear(&self, v: f32) -> Rgb {
        let pos = v.clamp(0.0, 1.0) * (self.n - 1) as f32;
        let k = (pos as usize).min(self.n - 1);
        misturar(self.cores[k], self.cores[(k + 1).min(self.n - 1)], pos - k as f32)
    }

    /// Uma das cores, escolhida por um sorteio uniforme de 0 a 1.
    fn sorteada(&self, sorte: f32) -> Rgb {
        self.cores[((sorte * self.n as f32) as usize).min(self.n - 1)]
    }

    /// Circular; `volta` inteira devolve a primeira cor.
    fn circular(&self, volta: f32) -> Rgb {
        let pos = volta.rem_euclid(1.0) * self.n as f32;
        let k = pos as usize;
        misturar(self.cores[k % self.n], self.cores[(k + 1) % self.n], pos - k as f32)
    }
}

/// Coordenada de 0 a 1 ao longo da direcao; os padroes sempre andam no sentido em que ela cresce.
fn ao_longo(d: Direcao, p: &Ponto) -> f32 {
    let do_centro = || (p.x - 0.5).hypot(p.y - 0.5) * std::f32::consts::SQRT_2;
    let u = match d {
        Direcao::Direita => p.x,
        Direcao::Esquerda => 1.0 - p.x,
        Direcao::Baixo => p.y,
        Direcao::Cima => 1.0 - p.y,
        Direcao::Expandir => do_centro(),
        Direcao::Contrair => 1.0 - do_centro(),
    };
    unidade(u, 0.5)
}

/// Retangulo ocupado pelos pontos recebidos. Usado por efeitos cujo desenho precisa caber inteiro em cada zona,
/// seja ela um teclado, uma fita ou um unico LED.
struct Area {
    x: (f32, f32),
    y: (f32, f32),
    /// Os pontos formam uma linha (ou sao um so): nao ha segunda dimensao para o desenho usar.
    fita: bool,
    leds: usize,
}

impl Area {
    fn nova(pontos: &[Ponto]) -> Self {
        let faixa = |f: fn(&Ponto) -> f32| {
            let (a, b) = pontos.iter().map(f).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), v| (a.min(v), b.max(v)));
            if a.is_finite() && b.is_finite() {
                (a, b - a)
            } else {
                (0.0, 1.0)
            }
        };
        let (x, y) = (faixa(|p| p.x), faixa(|p| p.y));
        Self { x, y, fita: x.1.min(y.1) <= 0.05 * x.1.max(y.1), leds: pontos.len().max(1) }
    }

    /// Posicao de 0 a 1 dentro da area; dimensao sem extensao fica no meio.
    fn dentro(&self, p: &Ponto) -> Ponto {
        let f = |v: f32, (inicio, tamanho): (f32, f32)| if tamanho > 1e-5 { unidade((v - inicio) / tamanho, 0.5) } else { 0.5 };
        Ponto { x: f(p.x, self.x), y: f(p.y, self.y) }
    }

    /// Posicao de 0 a 1 pelo lado mais comprido.
    fn comprido(&self, p: &Ponto) -> f32 {
        let d = self.dentro(p);
        if self.x.1 >= self.y.1 {
            d.x
        } else {
            d.y
        }
    }

    /// Como `ao_longo`, mas em uma fita a direcao atravessada acompanha a fita em vez de deixar tudo igual.
    fn ao_longo(&self, d: Direcao, p: &Ponto) -> f32 {
        if !self.fita {
            return ao_longo(d, &self.dentro(p));
        }
        let u = self.comprido(p);
        match d {
            Direcao::Direita | Direcao::Baixo => u,
            Direcao::Esquerda | Direcao::Cima => 1.0 - u,
            Direcao::Expandir => (2.0 * u - 1.0).abs(),
            Direcao::Contrair => 1.0 - (2.0 * u - 1.0).abs(),
        }
    }
}

/// Luz de um ponto a distancia `d` atras da frente (negativo = ainda nao chegou): sobe em `frente`, some ao longo de `cauda`.
fn rastro(d: f32, frente: f32, cauda: f32) -> f32 {
    if d < 0.0 {
        suave(1.0 + d / frente)
    } else {
        (1.0 - d / cauda).max(0.0).powi(2)
    }
}

fn finalizar(c: Rgb, brilho: f32) -> Cor {
    let [r, g, b] = c.map(|v| (v.min(255.0) * brilho).round().clamp(0.0, 255.0) as u8);
    Cor::nova(r, g, b)
}

/// O que o principal e as camadas tem em comum para desenhar.
struct Traco<'a> {
    efeito: TipoEfeito,
    cores: &'a [Cor],
    velocidade: f32,
    tamanho: f32,
    direcao: Direcao,
}

thread_local! {
    /// Areas de trabalho das camadas, reaproveitadas entre quadros.
    static AREAS: Cell<(Vec<Rgb>, Vec<Rgb>)> = const { Cell::new((Vec::new(), Vec::new())) };
}

/// Calcula a cor de cada ponto no instante `t` (segundos). `saida` e reutilizada e termina com `pontos.len()` itens.
/// Ja aplica `brilho` da iluminacao.
pub fn calcular(i: &Iluminacao, t: f64, pontos: &[Ponto], ctx: &Contexto, saida: &mut Vec<Cor>) {
    let brilho = unidade(i.brilho, 1.0);
    let principal = Traco { efeito: i.efeito, cores: &i.cores, velocidade: i.velocidade, tamanho: i.tamanho, direcao: i.direcao };
    if visiveis(i).next().is_none() {
        return desenhar(&principal, t, pontos, ctx, saida, |c| finalizar(c, brilho));
    }

    // Tambem troca NaN por 0, para um valor ruim nao contaminar as camadas de cima.
    let limitar = |c: Rgb| c.map(|v| if v.is_nan() { 0.0 } else { v.clamp(0.0, 255.0) });
    let (mut base, mut capa) = AREAS.take();
    desenhar(&principal, t, pontos, ctx, &mut base, limitar);
    for c in visiveis(i) {
        let traco = Traco { efeito: c.efeito, cores: &c.cores, velocidade: c.velocidade, tamanho: c.tamanho, direcao: c.direcao };
        desenhar(&traco, t, pontos, ctx, &mut capa, limitar);
        let opacidade = unidade(c.opacidade, 1.0);
        for (b, &cor) in base.iter_mut().zip(&capa) {
            *b = combinar(*b, cor, c.mistura, opacidade);
        }
    }
    saida.clear();
    saida.extend(base.iter().map(|&c| finalizar(c, brilho)));
    AREAS.set((base, capa));
}

/// Entradas de 0 a 255; a saida tambem fica nessa faixa.
fn combinar(base: Rgb, capa: Rgb, mistura: Mistura, opacidade: f32) -> Rgb {
    let cheia: Rgb = match mistura {
        Mistura::Normal => capa,
        Mistura::Somar => return std::array::from_fn(|k| (base[k] + capa[k] * opacidade).min(255.0)),
        Mistura::Clarear => std::array::from_fn(|k| base[k].max(capa[k])),
        Mistura::Multiplicar => std::array::from_fn(|k| base[k] * capa[k] / 255.0),
        Mistura::Mascara => escalar(base, capa[0].max(capa[1]).max(capa[2]) / 255.0),
    };
    misturar(base, cheia, opacidade)
}

/// Desenha um efeito sozinho, entregando cada cor por `converter`.
fn desenhar<T: Clone>(i: &Traco, t: f64, pontos: &[Ponto], ctx: &Contexto, saida: &mut Vec<T>, converter: impl Fn(Rgb) -> T) {
    let t = if t.is_finite() { t } else { 0.0 };
    let vel = unidade(i.velocidade, 0.5);
    let tam = unidade(i.tamanho, 0.5);
    let dir = i.direcao;
    let reserva: &[Cor] = if i.efeito == TipoEfeito::Fogo { &FOGO_PADRAO } else { &[Cor::nova(255, 0, 0)] };
    let paleta = Paleta::nova(if i.cores.is_empty() { reserva } else { i.cores });
    let n = paleta.n;

    saida.clear();
    macro_rules! uniforme {
        ($cor:expr) => {
            saida.resize(pontos.len(), converter($cor))
        };
    }
    macro_rules! por_ponto {
        ($f:expr) => {{
            let f = $f;
            saida.extend(pontos.iter().map(|p: &Ponto| converter(f(p))))
        }};
    }

    match i.efeito {
        TipoEfeito::Fixo => uniforme!(paleta.cores[0]),
        TipoEfeito::Gradiente => por_ponto!(|p: &Ponto| paleta.linear(ao_longo(dir, p))),
        TipoEfeito::Respiracao => {
            // A cor troca com a luz apagada, entao a emenda nao aparece.
            let (k, f) = etapa(t, escala(10.0, 1.5, vel), n);
            uniforme!(escalar(paleta.cores[k], (0.5 - 0.5 * (f * TAU).cos()).powf(1.5)))
        }
        TipoEfeito::CicloCores if n == 1 => uniforme!(arco_iris(fase(t, escala(60.0, 4.0, vel)))),
        TipoEfeito::CicloCores => {
            let (k, f) = etapa(t, escala(10.0, 1.0, vel), n);
            uniforme!(misturar(paleta.cores[k], paleta.cores[(k + 1) % n], suave(f)))
        }
        TipoEfeito::OndaArcoIris => {
            let (f, ciclos) = (fase(t, escala(24.0, 1.5, vel)), escala(3.0, 0.5, tam));
            por_ponto!(|p: &Ponto| arco_iris(ao_longo(dir, p) * ciclos - f))
        }
        TipoEfeito::OndaCores => {
            let paleta = paleta.com_par(0.1);
            // Mais cores, volta mais longa: senao cada LED trocaria de cor rapido demais.
            let periodo = escala(24.0, 1.5, vel) * (0.5 + paleta.n as f32 * 0.25);
            let (f, ciclos) = (fase(t, periodo), escala(3.0, 0.5, tam));
            por_ponto!(|p: &Ponto| paleta.circular(ao_longo(dir, p) * ciclos - f))
        }
        TipoEfeito::Cometa => {
            const FRENTE: f32 = 0.1;
            let cauda = escala(0.15, 1.0, tam);
            // Comeca antes da borda e so reinicia depois que a cauda inteira saiu.
            let cabeca = fase(t, escala(12.0, 1.2, vel)) * (1.0 + cauda + FRENTE) - FRENTE;
            let fundo = if n > 1 { paleta.cores[1] } else { PRETO };
            por_ponto!(|p: &Ponto| {
                let d = cabeca - ao_longo(dir, p);
                misturar(fundo, paleta.cores[0], rastro(d, FRENTE, cauda))
            })
        }
        TipoEfeito::Varredura => {
            let centro = 0.5 - 0.5 * (fase(t, escala(10.0, 1.6, vel)) * TAU).cos();
            let largura = escala(0.14, 0.5, tam);
            let fundo = if n > 1 { paleta.cores[1] } else { PRETO };
            por_ponto!(|p: &Ponto| {
                let luz = suave(1.0 - (ao_longo(dir, p) - centro).abs() / largura);
                misturar(fundo, paleta.cores[0], luz)
            })
        }
        TipoEfeito::Faiscas => {
            const SUBIDA: f32 = 0.2;
            let ritmo = t / escala(6.0, 0.9, vel) as f64;
            let densidade = escala(0.12, 0.85, tam);
            por_ponto!(|p: &Ponto| {
                let led = ((p.x * 4096.0).round() as i64) << 32 ^ ((p.y * 4096.0).round() as i64);
                let (k, f) = ciclo(ritmo + acaso(led, i64::MIN) as f64);
                let sorte = acaso(led, k);
                if sorte >= densidade {
                    return PRETO;
                }
                // Condicionado a `sorte < densidade`, o quociente ainda e uniforme e escolhe a cor.
                let cor = paleta.sorteada(sorte / densidade);
                let luz = if f < SUBIDA { suave(f / SUBIDA) } else { ((1.0 - f) / (1.0 - SUBIDA)).powi(2) };
                escalar(cor, luz)
            })
        }
        TipoEfeito::Fogo => {
            let mut brasas = Paleta { cores: [PRETO; Iluminacao::MAX_CORES + 1], n: 0 };
            brasas.incluir(escalar(paleta.cores[0], 0.05));
            if n == 1 {
                brasas.incluir(escalar(paleta.cores[0], 0.45));
            }
            paleta.cores[..n].iter().for_each(|&c| brasas.incluir(c));

            // Paleta que clareia e escurece varias vezes pisca mais com a mesma variacao de calor: sobe mais devagar.
            let oscilacao = (0..3).map(|c| brasas.cores[..brasas.n].windows(2).map(|p| (p[1][c] - p[0][c]).abs()).sum::<f32>() / 255.0).fold(1.0, f32::max);
            let subida = t * (escala(0.4, 1.8, vel) / oscilacao) as f64;
            let ((b1, f1), (b2, f2)) = (ciclo(subida), ciclo(subida * 1.9));
            let celulas = escala(10.0, 3.0, tam);
            por_ponto!(|p: &Ponto| {
                let (x, y) = (p.x * celulas, p.y * celulas * 0.5);
                let chama = 0.65 * ruido(x, y + f1, b1) + 0.35 * ruido(x * 2.1 + 17.0, y * 1.7 + f2, b2);
                // Mais quente embaixo; o ganho compensa o ruido somado, que se concentra no meio da faixa.
                brasas.linear(0.5 + (chama - 0.5) * 2.0 + (p.y - 0.5) * 0.4)
            })
        }
        TipoEfeito::Aurora => {
            let periodo = escala(40.0, 8.0, vel);
            // Periodos sem multiplo comum curto: o desenho demora a se repetir e cada seno emenda sozinho.
            let [f1, f2, f3, f4] = [1.0, 1.37, 1.71, 0.83].map(|k| fase(t, periodo * k) * TAU);
            let giro = fase(t, periodo * n as f32 * 0.5);
            let ondas = escala(1.8, 0.5, tam) * TAU;
            let alcance = 0.5 * n.min(3) as f32 / n as f32;
            por_ponto!(|p: &Ponto| {
                let (x, y) = (p.x * ondas, p.y * ondas);
                let mistura = 0.5 * (x + f1).sin() + 0.3 * (y * 0.7 - f2).sin() + 0.2 * ((x + y) * 1.6 + f3).sin();
                let luz = 0.65 + 0.35 * (x * 1.3 - y * 0.6 - f4).sin();
                escalar(paleta.circular(mistura * alcance + giro), luz)
            })
        }
        TipoEfeito::Batimento => {
            let (k, f) = etapa(t, escala(3.5, 1.2, vel), n);
            let pulso = |inicio: f32| {
                let d = f - inicio;
                if d < 0.1 {
                    suave(d / 0.1)
                } else {
                    (1.0 - (d - 0.1) / 0.24).max(0.0).powi(2)
                }
            };
            uniforme!(escalar(paleta.cores[k], pulso(0.0).max(0.7 * pulso(0.32))))
        }
        TipoEfeito::Alternar => {
            let paleta = paleta.com_par(0.0);
            let n = paleta.n;
            let (passo, f) = etapa(t, escala(5.0, 0.8, vel), n);
            let troca = suave((f - 0.6) / 0.4);
            let faixas = escala(8.0, 2.0, tam).round();
            por_ponto!(|p: &Ponto| {
                let faixa = (ao_longo(dir, p) * faixas).min(faixas - 1.0) as usize;
                let atual = (faixa + n - passo) % n;
                misturar(paleta.cores[atual], paleta.cores[(atual + n - 1) % n], troca)
            })
        }
        TipoEfeito::Temperatura => {
            let calor = ctx.temperatura_c.filter(|c| c.is_finite()).map_or(0.0, |c| (c - 35.0) / 50.0);
            uniforme!(paleta.linear(calor))
        }
        TipoEfeito::Chuva => {
            const FRENTE: f32 = 0.12;
            const COLUNAS: f32 = 16.0;
            let area = Area::nova(pontos);
            let chance = escala(0.45, 1.0, tam);
            let gota = |coluna: i64, altura: f32, periodo: f32, cauda: f32| {
                // Cada coluna cai no proprio ritmo; a gota so reaparece depois que o rastro inteiro saiu.
                let ritmo = 0.75 + 0.5 * acaso(coluna, i64::MIN);
                let (k, f) = ciclo(t / periodo as f64 * ritmo as f64 + acaso(coluna, i64::MAX) as f64);
                let sorte = acaso(coluna, k);
                if sorte >= chance {
                    return PRETO;
                }
                let frente = f * (1.0 + cauda + FRENTE) - FRENTE;
                escalar(paleta.sorteada(sorte / chance), rastro(frente - altura, FRENTE, cauda))
            };
            if area.fita {
                let periodo = escala(10.0, 2.7, vel);
                por_ponto!(|p: &Ponto| (0..4).fold(PRETO, |c, k| somar(c, gota(k, area.comprido(p), periodo, 0.3))))
            } else {
                let periodo = escala(6.0, 1.1, vel);
                por_ponto!(|p: &Ponto| {
                    let d = area.dentro(p);
                    gota((d.x * (COLUNAS - 1.0)).round() as i64, d.y, periodo, 0.6)
                })
            }
        }
        TipoEfeito::Ondulacao => {
            const ANEIS: i64 = 3;
            let area = Area::nova(pontos);
            let (alcance, largura) = (if area.fita { 1.1 } else { 1.4 }, escala(0.1, 0.4, tam));
            let ritmo = t / escala(12.0, 2.6, vel) as f64;
            let aneis: [(Ponto, Rgb, f32, f32); ANEIS as usize] = std::array::from_fn(|a| {
                let (k, f) = ciclo(ritmo + a as f64 / ANEIS as f64);
                let semente = k.wrapping_mul(ANEIS).wrapping_add(a as i64);
                let centro = Ponto { x: 0.1 + 0.8 * acaso(semente, 1), y: if area.fita { 0.5 } else { 0.1 + 0.8 * acaso(semente, 2) } };
                // Nasce e morre sem luz: a troca de centro nao aparece.
                let forca = suave(f / 0.12) * (1.0 - f).powf(0.8);
                (centro, paleta.cores[semente.rem_euclid(n as i64) as usize], f * (alcance + largura), forca)
            });
            por_ponto!(|p: &Ponto| {
                let d = if area.fita { Ponto { x: area.comprido(p), y: 0.5 } } else { area.dentro(p) };
                aneis.iter().fold(PRETO, |c, &(centro, cor, raio, forca)| {
                    let longe = distancia(d.x - centro.x, d.y - centro.y);
                    somar(c, escalar(cor, forca * suave(1.0 - (longe - raio).abs() / largura)))
                })
            })
        }
        TipoEfeito::RodaCores | TipoEfeito::Espiral => {
            let area = Area::nova(pontos);
            let espiral = i.efeito == TipoEfeito::Espiral;
            let paleta = if espiral { paleta.com_par(0.06) } else { paleta };
            // Precisa ser inteiro para a cor fechar a volta sem emenda.
            let voltas = (3.0 - (tam * 3.0).floor()).max(1.0);
            let torcao = escala(1.8, 0.6, tam);
            let f = fase(t, escala(24.0, 1.8, vel) * if paleta.n == 1 { 1.0 } else { 0.5 + paleta.n as f32 * 0.25 });
            por_ponto!(|p: &Ponto| {
                let pos = if area.fita && !espiral {
                    // Uma fita costuma ser um anel (fan): o fim encosta no comeco.
                    area.comprido(p) * (area.leds - 1) as f32 / area.leds as f32 * voltas
                } else {
                    let d = if area.fita { Ponto { x: area.comprido(p), y: 0.5 } } else { area.dentro(p) };
                    let (x, y) = (2.0 * d.x - 1.0, 2.0 * d.y - 1.0);
                    let braco = if espiral { distancia(x, y) * torcao } else { 0.0 };
                    y.atan2(x) / TAU * voltas + braco
                };
                if paleta.n == 1 {
                    arco_iris(pos - f)
                } else {
                    paleta.circular(pos - f)
                }
            })
        }
        TipoEfeito::Plasma => {
            let paleta = paleta.com_par(0.08);
            let n = paleta.n as f32;
            let periodo = escala(36.0, 6.5, vel);
            let [f1, f2, f3, f4, f5] = [1.0, 1.31, 0.87, 0.73, 2.3].map(|k| fase(t, periodo * k) * TAU);
            let giro = fase(t, periodo * n);
            let ondas = escala(2.6, 0.8, tam) * TAU;
            let centro = Ponto { x: 0.5 + 0.35 * f5.sin(), y: 0.5 + 0.35 * (f5 + 1.3).cos() };
            let alcance = 0.8 * n.min(3.0) / n;
            por_ponto!(|p: &Ponto| {
                let longe = distancia(p.x - centro.x, p.y - centro.y);
                let soma = (p.x * ondas + f1).sin() + (p.y * ondas * 0.9 - f2).sin() + ((p.x + p.y) * ondas * 0.6 + f3).sin() + (longe * ondas * 1.4 - f4).sin();
                paleta.circular(soma * 0.25 * alcance + giro)
            })
        }
        TipoEfeito::Vagalumes => {
            const MAX: usize = 9;
            let area = Area::nova(pontos);
            let quantos = escala(4.0, MAX as f32, tam).round() as usize;
            // Com poucos LEDs o brilho cresce, para nenhum vaga-lume passar despercebido entre dois deles.
            let dimensoes = if area.fita { 1.0 } else { 0.5 };
            let raio = (0.9 / (area.leds as f32).powf(dimensoes)).max(if area.fita { 0.09 } else { 0.24 });
            let (passeio, folego) = (escala(60.0, 11.0, vel), escala(9.0, 2.2, vel));
            let vivos: [(Ponto, Rgb); MAX] = std::array::from_fn(|k| {
                let sorte = |s: i64| acaso(k as i64 + 1, s);
                let onda = |s: i64, periodo: f32| ((fase(t, periodo * (1.0 + 0.6 * sorte(s))) + sorte(s + 1)) * TAU).sin();
                let lugar = |s: i64| 0.5 + 0.34 * onda(s, passeio) + 0.16 * onda(s + 2, passeio * 0.43);
                let luz = (0.5 + 0.5 * onda(20, folego)).powf(1.5);
                (Ponto { x: lugar(10), y: if area.fita { 0.5 } else { lugar(14) } }, escalar(paleta.cores[k % n], luz))
            });
            por_ponto!(|p: &Ponto| {
                let d = if area.fita { Ponto { x: area.comprido(p), y: 0.5 } } else { area.dentro(p) };
                vivos[..quantos].iter().fold(PRETO, |c, (lugar, cor)| {
                    somar(c, escalar(*cor, suave(1.0 - distancia(d.x - lugar.x, d.y - lugar.y) / raio)))
                })
            })
        }
        TipoEfeito::Relampago => {
            const SUBIDA: f32 = 0.1;
            const DESCIDA: f32 = 0.55;
            const REPIQUE: f32 = 0.45;
            const DURACAO: f32 = REPIQUE + SUBIDA + DESCIDA;
            let area = Area::nova(pontos);
            // O ceu fica escuro com qualquer paleta; sem isso o clarao some em um fundo vivo.
            let fundo = if n > 1 { escalar(paleta.cores[1], 0.2) } else { escalar(paleta.cores[0], 0.05) };
            // No maximo um clarao com repique por intervalo, sempre terminado antes do proximo.
            let intervalo = escala(8.0, 2.4, vel);
            let (k, f) = ciclo(t / intervalo as f64);
            let passado = f * intervalo - acaso(k, 1) * (intervalo - DURACAO);
            let clarao = |d: f32| rastro(d - SUBIDA, SUBIDA, DESCIDA);
            let luz = clarao(passado).max(0.65 * clarao(passado - REPIQUE));
            let (lugar, largura) = (acaso(k, 2), escala(0.2, 0.9, tam));
            por_ponto!(|p: &Ponto| {
                let perto = suave(1.0 - (area.comprido(p) - lugar).abs() / largura);
                misturar(fundo, paleta.cores[0], luz * (0.45 + 0.55 * perto))
            })
        }
        TipoEfeito::Perseguicao => {
            const CHEIO: f32 = 0.6;
            const BORDA: f32 = 0.14;
            let blocos = escala(7.0, 1.5, tam);
            let (inteiro, f) = etapa(t, escala(4.0, 0.5, vel), n);
            let avanco = inteiro as f32 + f;
            por_ponto!(|p: &Ponto| {
                let pos = ao_longo(dir, p) * blocos - avanco;
                let f = pos - pos.floor();
                escalar(paleta.cores[pos.floor().rem_euclid(n as f32) as usize % n], suave(f.min(CHEIO - f) / BORDA))
            })
        }
        TipoEfeito::Empilhar => {
            const MAX: usize = 8;
            const BORDA: f32 = 0.06;
            let area = Area::nova(pontos);
            let total = escala(MAX as f32, 3.0, tam).round() as usize;
            let largura = 1.0 / total as f32;
            // Um bloco por etapa, depois uma cheia e uma apagando.
            let (chegando, f) = etapa(t, escala(3.5, 0.9, vel), total + 2);
            let luz = if chegando > total { 1.0 - suave(f) } else { 1.0 };
            por_ponto!(|p: &Ponto| {
                // Meia borda de folga nas pontas, para o primeiro e o ultimo bloco chegarem a luz cheia.
                let u = BORDA * 0.5 + area.ao_longo(dir, p) * (1.0 - BORDA);
                let cheio = (0..total.min(chegando + 1)).fold(PRETO, |c, k| {
                    let destino = 1.0 - (k + 1) as f32 * largura;
                    let fora = -largura - BORDA;
                    let inicio = if k == chegando { fora + (destino - fora) * f } else { destino };
                    // Bordas lineares e complementares: blocos encostados somam luz cheia.
                    let entra = ((u - inicio) / BORDA + 0.5).clamp(0.0, 1.0);
                    let sai = ((inicio + largura - u) / BORDA + 0.5).clamp(0.0, 1.0);
                    somar(c, escalar(paleta.cores[k % n], entra * sai))
                });
                escalar(cheio, luz)
            })
        }
        TipoEfeito::Mare => {
            let area = Area::nova(pontos);
            let periodo = escala(26.0, 5.5, vel);
            let [f1, f2, f3] = [1.0, 2.7, 0.41].map(|k| fase(t, periodo * k) * TAU);
            let nivel = 0.56 - 0.42 * f1.cos() + 0.07 * f2.sin();
            let borda = escala(0.1, 0.6, tam);
            let mut agua = Paleta { cores: [PRETO; Iluminacao::MAX_CORES + 1], n: 0 };
            if n == 1 {
                agua.incluir(escalar(paleta.cores[0], 0.35));
            }
            paleta.cores[..n].iter().for_each(|&c| agua.incluir(c));
            por_ponto!(|p: &Ponto| {
                let d = area.dentro(p);
                let (altura, marola) = if area.fita { (area.comprido(p), 0.0) } else { (1.0 - d.y, 0.05 * (d.x * 1.5 * TAU - f3).sin()) };
                let topo = nivel + marola;
                escalar(agua.linear(altura / topo.max(0.2)), suave((topo - altura) / borda + 0.5))
            })
        }
    }
}

/// Aplica brilho e correcao de cor do dispositivo.
pub fn ajustar(cores: &mut [Cor], cfg: &ConfigDispositivo) {
    let brilho = unidade(cfg.brilho, 1.0);
    let f = cfg.correcao.map(|c| unidade(c, 1.0) * brilho);
    if f == [1.0; 3] {
        return;
    }
    for c in cores {
        let [r, g, b] = rgb(*c);
        *c = finalizar([r * f[0], g * f[1], b * f[2]], 1.0);
    }
}

/// Matizes (0..1, em ordem) das cores com saturacao e luz suficientes para serem percebidas como cor.
fn matizes(cores: &[Cor]) -> Vec<f32> {
    let mut m: Vec<f32> = cores.iter().map(|c| c.para_hsv()).filter(|&(_, s, v)| s > 0.25 && v > 0.1).map(|(h, _, _)| h).collect();
    m.sort_by(f32::total_cmp);
    m
}

/// Maior arco do circulo de cores sem nenhuma cor da paleta (1 = paleta de um tom so ou sem cor).
fn maior_vazio(matizes: &[f32]) -> f32 {
    match (matizes.first(), matizes.last()) {
        (Some(a), Some(z)) => matizes.windows(2).map(|p| p[1] - p[0]).fold(a + 1.0 - z, f32::max),
        _ => 1.0,
    }
}

/// So vale trocar por arco-iris quando a paleta ja da a volta no circulo de cores (ex.: vermelho, verde e azul).
/// Uma paleta fria, por exemplo, viraria vermelho e amarelo que ninguem escolheu.
fn lembra_arco_iris(cores: &[Cor]) -> bool {
    let mut m = matizes(cores);
    let vazio = maior_vazio(&m);
    m.dedup_by(|b, a| *b - *a < 1.0 / 12.0);
    m.len() >= 3 && vazio <= 0.5
}

fn tons_de_uma_cor(cores: &[Cor]) -> bool {
    maior_vazio(&matizes(cores)) > 11.0 / 12.0
}

/// Efeitos em que a segunda cor e o fundo, e nao mais uma luz.
fn segunda_cor_e_fundo(e: TipoEfeito) -> bool {
    matches!(e, TipoEfeito::Cometa | TipoEfeito::Varredura | TipoEfeito::Relampago)
}

/// Cor que representa a paleta sozinha: a principal, a menos que seja quase preta.
fn mais_visivel(cores: &[Cor]) -> Cor {
    let luz = |c: &Cor| c.r.max(c.g).max(c.b);
    cores.iter().copied().find(|c| luz(c) >= 48).or_else(|| cores.iter().copied().max_by_key(luz)).unwrap_or_default()
}

/// Melhor aproximacao de `i` usando so os efeitos que o chip executa. Sem equivalente: Fixo na cor principal.
/// Movimento vira movimento; Respiracao so entra por parentesco (Batimento) ou quando nada mais serve.
pub fn para_firmware(i: &Iluminacao, suportados: &[TipoEfeito]) -> Iluminacao {
    use TipoEfeito::*;
    let mut r = i.clone();
    r.normalizar();
    // O chip executa um efeito so.
    r.camadas.clear();
    if suportados.contains(&r.efeito) {
        return r;
    }
    // Cores guardadas que o efeito pedido nem usa nao podem influenciar a escolha.
    r.cores.truncate(parametros(r.efeito).cores_max.max(1));

    // Com uma cor so, estes dois percorrem o arco-iris por definicao; o chip acompanha.
    let quer_arco_iris = r.efeito == OndaArcoIris || (matches!(r.efeito, CicloCores | RodaCores) && r.cores.len() == 1);
    if quer_arco_iris {
        if let Some(&e) = [OndaArcoIris, OndaCores, RodaCores, CicloCores].iter().find(|e| suportados.contains(e)) {
            r.efeito = e;
            if e != OndaArcoIris {
                r.cores = (0..6).map(|k| Cor::de_hsv(k as f32 / 6.0, 1.0, 1.0)).collect();
            }
            return r;
        }
    }

    const MOVIMENTO: &[TipoEfeito] = &[OndaCores, OndaArcoIris, RodaCores, CicloCores, Perseguicao, Varredura, Cometa, Respiracao, Batimento];
    let (proximos, resto): (&[TipoEfeito], &[TipoEfeito]) = match r.efeito {
        Fixo | Gradiente | Temperatura => (&[], &[]),
        Respiracao => (&[Batimento], &[]),
        Batimento => (&[Respiracao], MOVIMENTO),
        Cometa => (&[Varredura, Perseguicao], MOVIMENTO),
        Varredura => (&[Cometa, Perseguicao], MOVIMENTO),
        Perseguicao | Empilhar => (&[Perseguicao, Cometa, Varredura], MOVIMENTO),
        Faiscas => (&[Vagalumes, Perseguicao], MOVIMENTO),
        Vagalumes => (&[Faiscas], MOVIMENTO),
        Relampago => (&[Faiscas, Batimento, Perseguicao, Varredura], MOVIMENTO),
        Espiral => (&[RodaCores], MOVIMENTO),
        CicloCores | OndaArcoIris | OndaCores | RodaCores | Fogo | Aurora | Alternar | Chuva | Ondulacao | Plasma | Mare => (&[], MOVIMENTO),
    };
    let serve = |e: TipoEfeito| match e {
        // Chips costumam ignorar a paleta no CicloCores e percorrer o circulo inteiro.
        OndaArcoIris | CicloCores => lembra_arco_iris(&r.cores),
        RodaCores => !tons_de_uma_cor(&r.cores),
        _ => true,
    };
    let escolhido = proximos.iter().chain(resto).copied().find(|&e| suportados.contains(&e) && serve(e)).unwrap_or(Fixo);

    if matches!(r.efeito, Fixo | Temperatura) {
        r.cores.truncate(1);
    } else if r.efeito == Gradiente {
        // O meio do degrade representa melhor o conjunto que uma das pontas.
        r.cores = vec![r.cores[(r.cores.len() - 1) / 2]];
    } else if escolhido == Fixo || (escolhido != OndaCores && segunda_cor_e_fundo(r.efeito) != segunda_cor_e_fundo(escolhido)) {
        // Fundo nao deve virar mais uma luz, nem a segunda luz virar fundo.
        r.cores = vec![mais_visivel(&r.cores)];
    }
    r.efeito = escolhido;
    r
}
#[cfg(test)]
mod testes {
    use super::*;

    const VERMELHO: Cor = Cor::nova(255, 0, 0);
    const VERDE: Cor = Cor::nova(0, 255, 0);
    const AZUL: Cor = Cor::nova(0, 0, 255);
    const DIRECOES: [Direcao; 6] = [Direcao::Direita, Direcao::Esquerda, Direcao::Cima, Direcao::Baixo, Direcao::Expandir, Direcao::Contrair];
    const QUENTE: Contexto = Contexto { temperatura_c: Some(60.0) };

    fn luz(efeito: TipoEfeito, cores: &[Cor]) -> Iluminacao {
        Iluminacao { efeito, cores: cores.to_vec(), ..Default::default() }
    }

    fn linha(n: usize) -> Vec<Ponto> {
        (0..n).map(|k| Ponto { x: if n > 1 { k as f32 / (n - 1) as f32 } else { 0.5 }, y: 0.5 }).collect()
    }

    fn grade() -> Vec<Ponto> {
        (0..35).map(|k| Ponto { x: (k % 7) as f32 / 6.0, y: (k / 7) as f32 / 4.0 }).collect()
    }

    fn quadro(i: &Iluminacao, t: f64, pontos: &[Ponto]) -> Vec<Cor> {
        let mut s = Vec::new();
        calcular(i, t, pontos, &QUENTE, &mut s);
        s
    }

    fn maior_salto(a: &[Cor], b: &[Cor]) -> i32 {
        a.iter().zip(b).flat_map(|(a, b)| [(a.r, b.r), (a.g, b.g), (a.b, b.b)]).map(|(a, b)| (a as i32 - b as i32).abs()).max().unwrap_or(0)
    }

    #[test]
    fn tamanho_da_saida_e_determinismo() {
        let mut saida = vec![Cor::BRANCO; 999];
        for e in TODOS {
            for cores in [&[][..], &[VERMELHO], &[VERMELHO, AZUL], &[AZUL; 12]] {
                for n in [0, 1, 60, 700] {
                    for t in [0.0, 1e7, -1e-20, -3.7, -1e7, 1e300, f64::NAN, f64::INFINITY] {
                        let (i, pontos) = (luz(e, cores), linha(n));
                        calcular(&i, t, &pontos, &QUENTE, &mut saida);
                        assert_eq!(saida.len(), n, "{e:?}");
                        assert_eq!(saida, quadro(&i, t, &pontos), "{e:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn valores_invalidos_nao_causam_panico() {
        let ruim = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5.0, 9.0];
        let pontos: Vec<Ponto> = ruim.iter().flat_map(|&x| ruim.iter().map(move |&y| Ponto { x, y })).collect();
        let mut saida = Vec::new();
        for e in TODOS {
            for d in DIRECOES {
                for v in ruim {
                    let i = Iluminacao { velocidade: v, brilho: v, tamanho: v, direcao: d, ..luz(e, &[VERMELHO, AZUL, VERDE]) };
                    calcular(&i, 12.3, &pontos, &Contexto { temperatura_c: Some(v) }, &mut saida);
                    assert_eq!(saida.len(), pontos.len());
                }
            }
        }
    }

    #[test]
    fn brilho_zero_apaga_e_nao_anima() {
        for e in TODOS {
            let i = Iluminacao { brilho: 0.0, ..luz(e, &[Cor::BRANCO, AZUL]) };
            assert!(quadro(&i, 1.3, &grade()).iter().all(|&c| c == Cor::PRETO), "{e:?}");
            assert!(!animado(&i));
        }
    }

    #[test]
    fn fixo_e_exato() {
        let cor = Cor::nova(13, 200, 77);
        assert!(quadro(&luz(TipoEfeito::Fixo, &[cor, AZUL]), 5.0, &linha(60)).iter().all(|&c| c == cor));
        let meia = Iluminacao { brilho: 0.5, ..Iluminacao::fixa(Cor::nova(200, 100, 0)) };
        assert_eq!(quadro(&meia, 0.0, &linha(1)), [Cor::nova(100, 50, 0)]);
    }

    #[test]
    fn animado_corresponde_a_saida() {
        let pontos = grade();
        for e in TODOS {
            for cores in [&[VERMELHO][..], &[VERMELHO, AZUL, VERDE]] {
                let i = luz(e, cores);
                let parado = (1..200).all(|k| quadro(&i, k as f64 * 0.1, &pontos) == quadro(&i, 0.0, &pontos));
                // Temperatura nao depende de t, mas precisa ser recalculada quando a leitura muda.
                assert_eq!(animado(&i), !parado || e == TipoEfeito::Temperatura, "{e:?}");
            }
        }
    }

    #[test]
    fn gradiente_vai_da_primeira_a_ultima_cor() {
        for (d, esperado) in [(Direcao::Direita, [VERMELHO, AZUL]), (Direcao::Esquerda, [AZUL, VERMELHO])] {
            let q = quadro(&Iluminacao { direcao: d, ..luz(TipoEfeito::Gradiente, &[VERMELHO, AZUL]) }, 9.0, &linha(11));
            assert_eq!([q[0], q[10]], esperado);
            assert_eq!(q[5], Cor::nova(128, 0, 128));
        }
    }

    #[test]
    fn continuo_no_tempo_em_velocidade_maxima() {
        const DT: f64 = 1.0 / 240.0;
        let pontos = grade();
        for e in TODOS {
            for cores in [&[Cor::BRANCO][..], &[VERMELHO, AZUL], &[VERMELHO, VERDE, AZUL, Cor::BRANCO, Cor::PRETO]] {
                for tamanho in [0.0, 1.0] {
                    for direcao in [Direcao::Direita, Direcao::Expandir].into_iter().take(1 + parametros(e).direcao as usize) {
                        let i = Iluminacao { velocidade: 1.0, tamanho, direcao, ..luz(e, cores) };
                        // O intervalo cobre ao menos uma emenda de ciclo de cada efeito.
                        for inicio in [-5.0, 1e7] {
                            let mut antes = quadro(&i, inicio, &pontos);
                            for k in 1..2600 {
                                let t = inicio + k as f64 * DT;
                                let agora = quadro(&i, t, &pontos);
                                let salto = maior_salto(&antes, &agora);
                                assert!(salto <= 30, "{e:?} saltou {salto} em t={t}, tamanho {tamanho}, {direcao:?}");
                                antes = agora;
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn emenda_do_ciclo_nao_aparece() {
        let pontos = grade();
        // Periodos completos com velocidade 1, tirados das formulas de cada efeito.
        for (e, n, periodo) in [
            (TipoEfeito::Respiracao, 2, 1.5 * 2.0),
            (TipoEfeito::CicloCores, 1, 4.0),
            (TipoEfeito::CicloCores, 2, 2.0),
            (TipoEfeito::OndaArcoIris, 1, 1.5),
            (TipoEfeito::OndaCores, 2, 1.5),
            (TipoEfeito::Cometa, 1, 1.2),
            (TipoEfeito::Varredura, 1, 1.6),
            (TipoEfeito::Batimento, 2, 1.2 * 2.0),
            (TipoEfeito::Alternar, 2, 0.8 * 2.0),
            (TipoEfeito::RodaCores, 2, 1.8),
            (TipoEfeito::Espiral, 2, 1.8),
            (TipoEfeito::Perseguicao, 2, 0.5 * 2.0),
            (TipoEfeito::Empilhar, 1, 0.9 * 7.0),
        ] {
            let i = Iluminacao { velocidade: 1.0, ..luz(e, &[VERMELHO, AZUL][..n]) };
            let (a, b) = (quadro(&i, periodo - 1e-4, &pontos), quadro(&i, periodo + 1e-4, &pontos));
            assert!(maior_salto(&a, &b) <= 2, "{e:?}");
            assert!(maior_salto(&quadro(&i, 0.4, &pontos), &quadro(&i, 0.4 + periodo, &pontos)) <= 1, "{e:?}");
        }
    }

    #[test]
    fn nunca_pisca_acima_de_3_hz() {
        let pontos = grade();
        pisca_devagar(&pontos);
        pisca_devagar(&linha(9));
        pisca_devagar(&linha(1));
    }

    fn pisca_devagar(pontos: &[Ponto]) {
        let alternadas: Vec<Cor> = (0..8).map(|k| if k % 2 == 0 { Cor::BRANCO } else { Cor::PRETO }).collect();
        for e in TODOS {
            for cores in [&alternadas[..], &alternadas[..1], &alternadas[..2]] {
                for tamanho in [0.0, 0.5, 1.0] {
                    let i = Iluminacao { velocidade: 1.0, tamanho, ..luz(e, cores) };
                    let quadros: Vec<Vec<Cor>> = (0..60 * 40).map(|k| quadro(&i, k as f64 / 60.0, pontos)).collect();
                    for p in 0..pontos.len() {
                        // Um lampejo e sair do escuro e passar de metade da luz.
                        let (mut escuro, mut subidas) = (false, Vec::new());
                        for (k, q) in quadros.iter().enumerate() {
                            let v = q[p].g;
                            if v < 64 {
                                escuro = true;
                            } else if v > 128 && escuro {
                                escuro = false;
                                subidas.push(k);
                            }
                        }
                        assert!(subidas.windows(4).all(|j| j[3] - j[0] >= 60), "{e:?} pisca rapido demais, tamanho {tamanho}, {} cores", cores.len());
                    }
                }
            }
        }
    }

    #[test]
    fn direcao_define_o_sentido() {
        let pontos = linha(101);
        let pico = |d, t| {
            let i = Iluminacao { direcao: d, ..luz(TipoEfeito::Cometa, &[VERMELHO]) };
            quadro(&i, t, &pontos).iter().enumerate().max_by_key(|(_, c)| c.r).map(|(k, _)| k).unwrap()
        };
        assert!(pico(Direcao::Direita, 0.8) < pico(Direcao::Direita, 1.2));
        assert!(pico(Direcao::Esquerda, 0.8) > pico(Direcao::Esquerda, 1.2));
        let do_centro = |d, t| (pico(d, t) as i32 - 50).abs();
        assert!(do_centro(Direcao::Expandir, 0.8) < do_centro(Direcao::Expandir, 1.2));
        assert!(do_centro(Direcao::Contrair, 1.0) > do_centro(Direcao::Contrair, 1.4));
    }

    #[test]
    fn uma_cor_fica_nos_tons_dela() {
        for e in TODOS.into_iter().filter(|e| !matches!(e, TipoEfeito::OndaArcoIris | TipoEfeito::CicloCores | TipoEfeito::RodaCores)) {
            for k in 0..100 {
                assert!(quadro(&luz(e, &[AZUL]), k as f64 * 0.17, &grade()).iter().all(|c| c.r == 0 && c.g == 0), "{e:?}");
            }
        }
    }

    #[test]
    fn faiscas_e_fogo_variam_entre_leds() {
        for e in [TipoEfeito::Faiscas, TipoEfeito::Fogo] {
            let q = quadro(&luz(e, &[Cor::BRANCO]), 1e6 + 0.3, &linha(60));
            let (min, max) = (q.iter().map(|c| c.r).min().unwrap(), q.iter().map(|c| c.r).max().unwrap());
            assert!(max - min > 120, "{e:?}: {min}..{max}");
        }
    }

    #[test]
    fn nenhum_led_fica_apagado_para_sempre() {
        // Zonas pequenas, fitas em pe e deitadas, teclado, e a mesma zona em um canto do mapa comum.
        let em_pe = |n| linha(n).iter().map(|p| Ponto { x: p.y, y: p.x }).collect::<Vec<_>>();
        let mut zonas: Vec<Vec<Ponto>> = (1..=8).map(linha).collect();
        zonas.extend([em_pe(1), em_pe(4), em_pe(60), linha(60), grade()]);
        let no_canto: Vec<Vec<Ponto>> = zonas.iter().map(|z| z.iter().map(|p| Ponto { x: 0.24 + p.x * 0.15, y: 0.06 + p.y * 0.12 }).collect()).collect();
        for e in TODOS {
            for cores in [&[VERMELHO][..], &[VERMELHO, AZUL, VERDE]] {
                for tamanho in [0.0, 0.5, 1.0] {
                    let i = Iluminacao { tamanho, ..luz(e, cores) };
                    for pontos in zonas.iter().chain(&no_canto) {
                        let mut melhor = vec![0u8; pontos.len()];
                        for k in 0..900 {
                            if melhor.iter().all(|&m| m >= 70) {
                                break;
                            }
                            for (m, c) in melhor.iter_mut().zip(quadro(&i, k as f64 * 0.2, pontos)) {
                                *m = c.r.max(c.g).max(c.b).max(*m);
                            }
                        }
                        assert!(melhor.iter().all(|&m| m >= 70), "{e:?}, {} cores, tamanho {tamanho}, {} LEDs: {melhor:?}", cores.len(), pontos.len());
                    }
                }
            }
        }
    }

    #[test]
    fn empilhar_enche_e_esvazia() {
        let i = luz(TipoEfeito::Empilhar, &[VERMELHO]);
        let etapa = escala(3.5, 0.9, 0.5) as f64;
        assert!(quadro(&i, etapa * 5.5, &linha(60)).iter().all(|c| c.r == 255), "cheio");
        assert!(quadro(&i, 0.0, &linha(60)).iter().all(|&c| c == Cor::PRETO), "vazio");
    }

    #[test]
    fn temperatura_segue_a_paleta() {
        let i = luz(TipoEfeito::Temperatura, &[AZUL, VERDE, VERMELHO]);
        let mut s = Vec::new();
        for (c, esperado) in [(None, AZUL), (Some(f32::NAN), AZUL), (Some(20.0), AZUL), (Some(35.0), AZUL), (Some(60.0), VERDE), (Some(85.0), VERMELHO), (Some(110.0), VERMELHO)] {
            calcular(&i, 0.0, &linha(1), &Contexto { temperatura_c: c }, &mut s);
            assert_eq!(s, [esperado], "{c:?}");
        }
    }

    #[test]
    fn ajustar_aplica_brilho_e_correcao() {
        let original = [Cor::nova(200, 100, 50), Cor::BRANCO];
        let aplicar = |brilho, correcao| {
            let mut c = original;
            ajustar(&mut c, &ConfigDispositivo { brilho, correcao, ..Default::default() });
            c
        };
        assert_eq!(aplicar(1.0, [1.0; 3]), original);
        assert_eq!(aplicar(0.0, [1.0; 3]), [Cor::PRETO; 2]);
        assert_eq!(aplicar(0.5, [1.0, 0.5, 0.0]), [Cor::nova(100, 25, 0), Cor::nova(128, 64, 0)]);
        assert_eq!(aplicar(f32::NAN, [f32::NAN; 3]), original);
    }

    #[test]
    fn firmware_sempre_devolve_suportado_ou_fixo() {
        for e in TODOS {
            for cores in [&[][..], &[AZUL], &[VERMELHO, VERDE, AZUL]] {
                // Cada efeito sozinho, todos menos um e uma amostra fixa das demais combinacoes.
                let sozinhos = (0..TODOS.len()).map(|k| 1usize << k);
                let amostra = (0..4000).map(|k| (acaso(k, 7) * (1 << TODOS.len()) as f32) as usize & (acaso(k, 8) * (1 << TODOS.len()) as f32) as usize);
                for mascara in sozinhos.clone().chain(sozinhos.map(|m| !m)).chain(amostra).chain([0]) {
                    let suportados: Vec<TipoEfeito> = TODOS.iter().enumerate().filter(|(k, _)| mascara >> k & 1 == 1).map(|(_, &e)| e).collect();
                    let r = para_firmware(&luz(e, cores), &suportados);
                    assert!(suportados.contains(&r.efeito) || r.efeito == TipoEfeito::Fixo, "{e:?} -> {:?}", r.efeito);
                    assert!(!r.cores.is_empty());
                    if suportados.contains(&e) {
                        assert_eq!(r.efeito, e);
                    }
                }
            }
        }
    }

    #[test]
    fn firmware_nao_da_arco_iris_para_tons_de_uma_cor() {
        let paletas: [&[Cor]; 5] = [
            &[VERMELHO],
            &[VERMELHO, Cor::nova(120, 0, 0), Cor::nova(255, 60, 40)],
            &[AZUL, Cor::nova(0, 60, 200), Cor::BRANCO],
            &[Cor::BRANCO, Cor::PRETO],
            // Matizes dos dois lados do zero: continuam sendo vermelho.
            &[Cor::nova(255, 10, 0), Cor::nova(255, 0, 10)],
        ];
        for cores in paletas {
            // CicloCores e RodaCores com uma cor ja sao arco-iris por definicao.
            for e in TODOS.into_iter().filter(|&e| e != TipoEfeito::OndaArcoIris && !(matches!(e, TipoEfeito::CicloCores | TipoEfeito::RodaCores) && cores.len() == 1)) {
                let outros: Vec<TipoEfeito> = TODOS.into_iter().filter(|&o| o != e).collect();
                let r = para_firmware(&luz(e, cores), &outros);
                assert!(!matches!(r.efeito, TipoEfeito::OndaArcoIris | TipoEfeito::CicloCores | TipoEfeito::RodaCores), "{e:?} {cores:?} -> {:?}", r.efeito);
            }
        }
    }

    #[test]
    fn firmware_escolhe_o_mais_proximo() {
        use TipoEfeito::*;
        let msi = [Fixo, Respiracao, Batimento, Relampago, Cometa, RodaCores, CicloCores, OndaCores, OndaArcoIris, Perseguicao, Varredura, Empilhar, Fogo];
        let faixa = [Fixo, OndaArcoIris, CicloCores, Respiracao, Varredura];
        let rgb = [VERMELHO, VERDE, AZUL];
        let frias = [Cor::nova(0, 255, 120), Cor::nova(0, 180, 255), Cor::nova(120, 0, 255)];
        for (e, cores, na_msi, na_faixa) in [
            (OndaCores, &rgb[..], OndaCores, OndaArcoIris),
            (Aurora, &frias, OndaCores, Varredura),
            (Plasma, &rgb, OndaCores, OndaArcoIris),
            (Mare, &frias, OndaCores, Varredura),
            (Chuva, &[AZUL], OndaCores, Varredura),
            (Ondulacao, &[VERMELHO], OndaCores, Varredura),
            (Alternar, &[VERMELHO, AZUL], OndaCores, Varredura),
            (Espiral, &frias, RodaCores, Varredura),
            (Espiral, &[VERMELHO], OndaCores, Varredura),
            (Faiscas, &frias, Perseguicao, Varredura),
            (Vagalumes, &frias, OndaCores, Varredura),
            (CicloCores, &[AZUL], CicloCores, CicloCores),
            (RodaCores, &[AZUL], RodaCores, OndaArcoIris),
            (RodaCores, &frias, RodaCores, Varredura),
            (Perseguicao, &[VERMELHO], Perseguicao, Varredura),
            (Empilhar, &[VERMELHO], Empilhar, Varredura),
            (Cometa, &[VERMELHO], Cometa, Varredura),
            (Relampago, &[Cor::BRANCO], Relampago, Varredura),
            (Batimento, &[VERMELHO], Batimento, Respiracao),
            (Gradiente, &rgb, Fixo, Fixo),
            (Temperatura, &rgb, Fixo, Fixo),
        ] {
            assert_eq!(para_firmware(&luz(e, cores), &msi).efeito, na_msi, "{e:?} na MSI");
            assert_eq!(para_firmware(&luz(e, cores), &faixa).efeito, na_faixa, "{e:?} na faixa");
        }
        // Respiracao so aparece por pedido, para Batimento ou quando e o unico movimento do chip.
        for e in TODOS.into_iter().filter(|e| !matches!(e, Respiracao | Batimento)) {
            assert_ne!(para_firmware(&luz(e, &frias), &faixa).efeito, Respiracao, "{e:?}");
        }
        assert_eq!(para_firmware(&luz(Gradiente, &rgb), &msi).cores, [VERDE]);
        // Duas luzes nao podem virar luz e fundo.
        assert_eq!(para_firmware(&luz(OndaCores, &[VERMELHO, AZUL]), &faixa).cores, [VERMELHO]);
        // A cor principal quase preta deixaria o chip apagado.
        assert_eq!(para_firmware(&luz(OndaCores, &[Cor::PRETO, AZUL]), &faixa).cores, [AZUL]);
        assert_eq!(para_firmware(&luz(Fixo, &[Cor::PRETO, AZUL]), &[]).cores, [Cor::PRETO]);
        // Cores guardadas alem do que o efeito usa nao contam.
        assert_eq!(para_firmware(&luz(Cometa, &rgb), &[Fixo, OndaArcoIris]).efeito, Fixo);
        assert_eq!(para_firmware(&luz(Varredura, &[VERMELHO, AZUL]), &[Respiracao]).cores, [VERMELHO]);
        assert_eq!(para_firmware(&luz(OndaCores, &rgb), &[]), Iluminacao { efeito: Fixo, ..luz(Fixo, &[VERMELHO]) });
        // Arco-iris escolhido pelo usuario continua colorido, sem depender da paleta guardada.
        assert!(lembra_arco_iris(&para_firmware(&luz(OndaArcoIris, &[AZUL]), &[CicloCores]).cores));
    }

    fn camada(efeito: TipoEfeito, cores: &[Cor], mistura: Mistura, opacidade: f32) -> Camada {
        Camada { efeito, cores: cores.to_vec(), mistura, opacidade, ..Default::default() }
    }

    #[test]
    fn misturas_seguem_a_descricao() {
        use Mistura::*;
        let (base, capa) = (Cor::nova(200, 100, 0), Cor::nova(100, 200, 50));
        for (mistura, opacidade, esperado) in [
            (Normal, 1.0, capa),
            (Normal, 0.5, Cor::nova(150, 150, 25)),
            (Somar, 1.0, Cor::nova(255, 255, 50)),
            (Somar, 0.5, Cor::nova(250, 200, 25)),
            (Clarear, 1.0, Cor::nova(200, 200, 50)),
            (Multiplicar, 1.0, Cor::nova(78, 78, 0)),
            (Mascara, 1.0, Cor::nova(157, 78, 0)),
            (Mascara, 0.0, base),
        ] {
            let i = Iluminacao { camadas: vec![camada(TipoEfeito::Fixo, &[capa], mistura, opacidade)], ..Iluminacao::fixa(base) };
            assert_eq!(quadro(&i, 1.0, &linha(3)), [esperado; 3], "{mistura:?} {opacidade}");
        }
        let preta = |m| Iluminacao { camadas: vec![camada(TipoEfeito::Fixo, &[Cor::PRETO], m, 1.0)], ..Iluminacao::fixa(base) };
        assert_eq!(quadro(&preta(Somar), 0.0, &linha(1)), [base]);
        assert_eq!(quadro(&preta(Mascara), 0.0, &linha(1)), [Cor::PRETO]);
        // A ordem conta, e o brilho vale para o conjunto.
        let i = Iluminacao { brilho: 0.5, camadas: vec![camada(TipoEfeito::Fixo, &[AZUL], Normal, 1.0), camada(TipoEfeito::Fixo, &[VERMELHO], Somar, 1.0)], ..Iluminacao::fixa(VERDE) };
        assert_eq!(quadro(&i, 0.0, &linha(1)), [Cor::nova(128, 0, 128)]);
    }

    #[test]
    fn camada_invisivel_nao_muda_nada() {
        for e in TODOS {
            let sem = luz(e, &[VERMELHO, AZUL]);
            let desligada = Camada { ativa: false, ..Default::default() };
            let com = Iluminacao { camadas: vec![desligada, camada(TipoEfeito::Plasma, &[VERDE], Mistura::Normal, 0.0)], ..sem.clone() };
            assert_eq!(quadro(&com, 3.3, &grade()), quadro(&sem, 3.3, &grade()));
            assert_eq!(animado(&com), animado(&sem));
        }
    }

    #[test]
    fn camadas_animam_e_usam_a_temperatura() {
        let com = |c| Iluminacao { camadas: vec![c], ..Iluminacao::fixa(AZUL) };
        assert!(animado(&com(camada(TipoEfeito::Faiscas, &[VERDE], Mistura::Somar, 1.0))));
        assert!(animado(&com(camada(TipoEfeito::Temperatura, &[VERDE, VERMELHO], Mistura::Somar, 1.0))));
        assert!(!animado(&com(camada(TipoEfeito::Gradiente, &[VERDE, VERMELHO], Mistura::Somar, 1.0))));
        assert!(!animado(&Iluminacao { brilho: 0.0, ..com(Camada::default()) }));
        let i = com(camada(TipoEfeito::Temperatura, &[VERDE, VERMELHO], Mistura::Somar, 1.0));
        let mut s = Vec::new();
        calcular(&i, 0.0, &linha(1), &Contexto { temperatura_c: Some(90.0) }, &mut s);
        assert_eq!(s, [Cor::nova(255, 0, 255)]);
    }

    #[test]
    fn camadas_com_valores_ruins_nao_estouram() {
        let pontos = [Ponto { x: f32::NAN, y: 0.2 }, Ponto { x: 0.3, y: f32::INFINITY }, Ponto { x: 0.5, y: 0.5 }];
        let mut saida = Vec::new();
        for e in TODOS {
            for mistura in [Mistura::Normal, Mistura::Somar, Mistura::Clarear, Mistura::Multiplicar, Mistura::Mascara] {
                for v in [f32::NAN, f32::INFINITY, -3.0, 7.0] {
                    let c = Camada { velocidade: v, tamanho: v, opacidade: v, ..camada(e, &[], mistura, 1.0) };
                    // Acima do limite de camadas, as excedentes sao ignoradas.
                    let i = Iluminacao { camadas: vec![c; 9], ..Iluminacao::fixa(Cor::BRANCO) };
                    calcular(&i, 7.7, &pontos, &Contexto { temperatura_c: Some(v) }, &mut saida);
                    assert_eq!(saida.len(), 3);
                }
                // A camada nunca deixa um canal fora da faixa nem clareia por mascara.
                for k in 0..60 {
                    let i = Iluminacao { camadas: vec![camada(e, &[Cor::BRANCO, AZUL], Mistura::Mascara, 1.0)], ..Iluminacao::fixa(Cor::nova(90, 90, 90)) };
                    assert!(quadro(&i, k as f64 * 0.3, &grade()).iter().all(|c| c.r <= 90 && c.r == c.g && c.g == c.b));
                }
            }
        }
    }

    #[test]
    fn firmware_remove_as_camadas() {
        for e in TODOS {
            let sem = luz(e, &[VERMELHO, VERDE, AZUL]);
            let com = Iluminacao { camadas: vec![Camada::default(); 3], ..sem.clone() };
            for chip in [&TODOS[..], &[TipoEfeito::Fixo, TipoEfeito::Cometa], &[]] {
                assert_eq!(para_firmware(&com, chip), para_firmware(&sem, chip));
            }
        }
    }

    #[test]
    fn textos_e_parametros_coerentes() {
        let mut nomes: Vec<&str> = TODOS.iter().map(|&e| nome(e)).collect();
        nomes.sort_unstable();
        nomes.dedup();
        assert_eq!(nomes.len(), TODOS.len());
        for e in TODOS {
            let p = parametros(e);
            assert!(p.cores_min <= p.cores_max && p.cores_max <= Iluminacao::MAX_CORES);
            assert!(descricao(e).ends_with('.'));
            // Parametro declarado precisa mudar a saida; parametro omitido nao pode mudar.
            let base = luz(e, &[VERMELHO, AZUL, VERDE]);
            let muda = |i: &Iluminacao| (1..40).any(|k| quadro(i, k as f64 * 0.37, &grade()) != quadro(&base, k as f64 * 0.37, &grade()));
            assert_eq!(muda(&Iluminacao { velocidade: 0.9, ..base.clone() }), p.velocidade, "{e:?}");
            assert_eq!(muda(&Iluminacao { tamanho: 0.1, ..base.clone() }), p.tamanho, "{e:?}");
            assert_eq!(muda(&Iluminacao { direcao: Direcao::Cima, ..base.clone() }), p.direcao, "{e:?}");
        }
    }
}
