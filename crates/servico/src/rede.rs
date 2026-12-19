//! Unico acesso do servico a internet: baixa dois enderecos fixos do GitHub. So HTTPS com certificado conferido pelo
//! Windows, sem cookies, sem credenciais e sem nada que identifique o PC. O que chega daqui ainda nao e confiavel: quem
//! decide e a assinatura, em `atualizador.rs`.
use crate::win::utf16;
use matiz_nucleo::atualizacao::{endereco_do_instalador, endereco_do_manifesto, Versao};
use matiz_nucleo::VERSAO;
use std::ffi::c_void;
use std::io::{self, Read};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
    WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_FLAG_NUMBER64, WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE,
};

const MAX_SALTOS: usize = 5;
const MAX_ENDERECO: usize = 8 * 1024;

/// Os unicos destinos possiveis. Nenhum texto de pedido, configuracao ou manifesto chega a virar endereco.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Endereco {
    Manifesto,
    Instalador(Versao),
}

impl Endereco {
    fn texto(self) -> String {
        match self {
            Self::Manifesto => endereco_do_manifesto(),
            Self::Instalador(v) => endereco_do_instalador(v),
        }
    }
}

#[derive(PartialEq, Debug)]
pub enum ErroRede {
    /// 404: ainda nao ha nada publicado.
    NaoEncontrado,
    /// Sem rede, servidor fora do ar, certificado invalido, queda no meio.
    Indisponivel(String),
    /// Resposta que nao se aceita: endereco sem HTTPS, saltos demais ou tamanho acima do limite.
    Recusado(String),
    Interrompido,
    /// Nao deu para guardar o que chegou.
    Gravacao(String),
}

pub struct RespostaHttp {
    pub status: u16,
    /// Cabecalho Location.
    pub local: Option<String>,
    /// Cabecalho Content-Length.
    pub tamanho: Option<u64>,
    pub corpo: Box<dyn Read>,
}

/// Uma ida e volta por HTTPS, sem seguir redirecionamento.
pub trait Transporte: Send + Sync {
    fn pedir(&self, servidor: &str, caminho: &str) -> Result<RespostaHttp, String>;
}

pub struct Limites {
    pub tamanho: u64,
    /// Do pedido inteiro: um servidor que manda um byte por vez nao prende a thread.
    pub prazo: Duration,
}

/// Baixa e entrega em pedacos, sem nunca passar de `tamanho` bytes. Devolve quantos chegaram.
pub fn baixar(t: &dyn Transporte, e: Endereco, limites: Limites, parar: &dyn Fn() -> bool, receber: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> Result<u64, ErroRede> {
    let fim = Instant::now() + limites.prazo;
    let conferir = || match () {
        _ if parar() => Err(ErroRede::Interrompido),
        _ if Instant::now() >= fim => Err(ErroRede::Indisponivel("a conexão está lenta demais".into())),
        _ => Ok(()),
    };
    let recusar = |m: &str| ErroRede::Recusado(m.into());
    let (mut servidor, mut caminho) = separar(&e.texto(), "").ok_or_else(|| recusar("endereço inválido"))?;
    for _ in 0..=MAX_SALTOS {
        conferir()?;
        let mut r = t.pedir(&servidor, &caminho).map_err(ErroRede::Indisponivel)?;
        match r.status {
            200 => {
                if r.tamanho.is_some_and(|n| n > limites.tamanho) {
                    return Err(recusar("o arquivo publicado é maior do que deveria"));
                }
                let (mut area, mut total) = (vec![0u8; 64 * 1024], 0u64);
                loop {
                    conferir()?;
                    let n = match r.corpo.read(&mut area) {
                        Ok(n) => n,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => return Err(ErroRede::Indisponivel(format!("a conexão caiu no meio ({e})"))),
                    };
                    if n == 0 {
                        break;
                    }
                    total += n as u64;
                    if total > limites.tamanho {
                        return Err(recusar("o arquivo publicado é maior do que deveria"));
                    }
                    receber(&area[..n]).map_err(|e| ErroRede::Gravacao(e.to_string()))?;
                }
                if r.tamanho.is_some_and(|n| n != total) {
                    return Err(ErroRede::Indisponivel("a conexão caiu no meio".into()));
                }
                return Ok(total);
            }
            301 | 302 | 303 | 307 | 308 => {
                let local = r.local.ok_or_else(|| recusar("redirecionamento sem destino"))?;
                (servidor, caminho) = separar(&local, &servidor).ok_or_else(|| recusar("redirecionamento para um endereço sem proteção"))?;
            }
            404 | 410 => return Err(ErroRede::NaoEncontrado),
            s => return Err(ErroRede::Indisponivel(format!("o servidor respondeu com o código {s}"))),
        }
    }
    Err(recusar("redirecionamentos demais"))
}

/// Servidor e caminho de um endereco HTTPS na porta padrao. `atual` completa um destino relativo ("/x").
fn separar(url: &str, atual: &str) -> Option<(String, String)> {
    if url.len() > MAX_ENDERECO || !url.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let url = url.split('#').next()?;
    if url.starts_with('/') && !url.starts_with("//") && !atual.is_empty() {
        return Some((atual.into(), url.into()));
    }
    let resto = url.get(..8).filter(|p| p.eq_ignore_ascii_case("https://")).and(url.get(8..))?;
    let fim = resto.find(['/', '?', '\\']).unwrap_or(resto.len());
    let (servidor, caminho) = resto.split_at(fim);
    let servidor = servidor.strip_suffix(":443").unwrap_or(servidor).to_ascii_lowercase();
    // Sem usuario, sem outra porta e sem nome de maquina da rede local.
    let bom = servidor.contains('.') && servidor.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') && servidor.bytes().any(|b| b.is_ascii_alphabetic());
    let caminho = if caminho.starts_with('/') { caminho.into() } else { format!("/{caminho}") };
    (bom && !caminho.contains('\\')).then_some((servidor, caminho))
}

// ---------------------------------------------------------------- Windows

struct Alca(*mut c_void);

impl Alca {
    fn nova(h: *mut c_void) -> Result<Self, String> {
        if h.is_null() { Err(ultimo_erro()) } else { Ok(Self(h)) }
    }
}

impl Drop for Alca {
    fn drop(&mut self) {
        // SAFETY: handle do WinHTTP, valido e de posse exclusiva.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn ultimo_erro() -> String {
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(12_002) => "o servidor demorou a responder".into(),
        Some(12_007 | 12_029 | 12_030) => "sem conexão com a internet".into(),
        Some(12_175 | 12_037 | 12_038 | 12_044 | 12_045) => "a conexão segura não pôde ser confirmada".into(),
        n => format!("falha de rede {}", n.unwrap_or(0)),
    }
}

pub struct WinHttp;

impl Transporte for WinHttp {
    fn pedir(&self, servidor: &str, caminho: &str) -> Result<RespostaHttp, String> {
        let (agente, host, objeto, verbo) = (utf16(&format!("Matiz/{VERSAO}")), utf16(servidor), utf16(caminho), utf16("GET"));
        // SAFETY: textos terminados em zero e vivos durante as chamadas; handles conferidos e fechados por `Alca`. Tudo
        // sincrono, sem retorno de chamada.
        unsafe {
            let sessao = Alca::nova(WinHttpOpen(agente.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
            // TLS 1.2 no minimo. Windows 10 nao conhece o 1.3 aqui e recusa a combinacao.
            if !opcao(&sessao, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3)
                && !opcao(&sessao, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2)
            {
                return Err("este Windows não oferece a conexão segura necessária".into());
            }
            // Nome, conexao, envio e cada leitura.
            if WinHttpSetTimeouts(sessao.0, 10_000, 10_000, 10_000, 15_000) == 0 {
                return Err(ultimo_erro());
            }
            let conexao = Alca::nova(WinHttpConnect(sessao.0, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
            let pedido = Alca::nova(WinHttpOpenRequest(conexao.0, verbo.as_ptr(), objeto.as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE))?;
            // O redirecionamento e seguido por `baixar`, com as regras de la.
            if !opcao(&pedido, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_REDIRECTS) {
                return Err(ultimo_erro());
            }
            if WinHttpSendRequest(pedido.0, null(), 0, null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(pedido.0, null_mut()) == 0 {
                return Err(ultimo_erro());
            }
            let (mut status, mut tamanho) = (0u32, 0u64);
            if !cabecalho(&pedido, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, &mut status) {
                return Err(ultimo_erro());
            }
            let tamanho = cabecalho(&pedido, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64, &mut tamanho).then_some(tamanho);
            let local = texto_do_cabecalho(&pedido, WINHTTP_QUERY_LOCATION);
            Ok(RespostaHttp { status: status as u16, local, tamanho, corpo: Box::new(Corpo { pedido, _conexao: conexao, _sessao: sessao }) })
        }
    }
}

fn opcao(h: &Alca, qual: u32, valor: u32) -> bool {
    // SAFETY: todas as opcoes usadas aqui recebem um DWORD.
    unsafe { WinHttpSetOption(h.0, qual, (&raw const valor).cast(), 4) != 0 }
}

fn cabecalho<T: Copy>(h: &Alca, qual: u32, destino: &mut T) -> bool {
    let mut n = size_of::<T>() as u32;
    // SAFETY: destino do tamanho informado; as opcoes numericas escrevem 4 ou 8 bytes, conforme o tipo usado.
    unsafe { WinHttpQueryHeaders(h.0, qual, null(), (destino as *mut T).cast(), &mut n, null_mut()) != 0 }
}

fn texto_do_cabecalho(h: &Alca, qual: u32) -> Option<String> {
    let mut area = vec![0u16; MAX_ENDERECO + 1];
    let mut n = (area.len() * 2) as u32;
    // SAFETY: area do tamanho informado, em bytes. Um valor maior que ela falha, e o redirecionamento e recusado.
    let ok = unsafe { WinHttpQueryHeaders(h.0, qual, null(), area.as_mut_ptr().cast(), &mut n, null_mut()) != 0 };
    ok.then(|| String::from_utf16_lossy(&area[..(n as usize / 2).min(area.len())]))
}

/// A ordem importa: o pedido fecha antes da conexao e da sessao.
struct Corpo {
    pedido: Alca,
    _conexao: Alca,
    _sessao: Alca,
}

impl Read for Corpo {
    fn read(&mut self, area: &mut [u8]) -> io::Result<usize> {
        let mut n = 0;
        // SAFETY: area do tamanho informado; chamada sincrona.
        if unsafe { WinHttpReadData(self.pedido.0, area.as_mut_ptr().cast(), area.len().min(u32::MAX as usize) as u32, &mut n) } == 0 {
            return Err(io::Error::other(ultimo_erro()));
        }
        Ok(n as usize)
    }
}

#[cfg(test)]
pub mod testes {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// Corpo que entrega `dados` em pedacos e, se pedido, cai no fim.
    pub struct Pedacos {
        pub dados: Vec<u8>,
        pub de: usize,
        pub pedaco: usize,
        pub cai: bool,
        pub espera: Duration,
    }

    impl Read for Pedacos {
        fn read(&mut self, area: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(self.espera);
            let n = self.pedaco.min(self.dados.len() - self.de).min(area.len());
            if n == 0 && self.cai {
                return Err(io::ErrorKind::ConnectionReset.into());
            }
            area[..n].copy_from_slice(&self.dados[self.de..self.de + n]);
            self.de += n;
            Ok(n)
        }
    }

    pub fn corpo(status: u16, dados: &[u8]) -> RespostaHttp {
        RespostaHttp { status, local: None, tamanho: Some(dados.len() as u64), corpo: Box::new(Pedacos { dados: dados.into(), de: 0, pedaco: 1000, cai: false, espera: Duration::ZERO }) }
    }

    fn ir_para(local: &str) -> RespostaHttp {
        RespostaHttp { local: Some(local.into()), ..corpo(302, b"") }
    }

    #[derive(Default)]
    struct Roteiro {
        respostas: Mutex<VecDeque<RespostaHttp>>,
        pedidos: Mutex<Vec<String>>,
    }

    // SAFETY: so para o teste; o corpo falso nao guarda nada preso a uma thread.
    unsafe impl Send for Roteiro {}
    unsafe impl Sync for Roteiro {}

    impl Transporte for Roteiro {
        fn pedir(&self, servidor: &str, caminho: &str) -> Result<RespostaHttp, String> {
            self.pedidos.lock().unwrap().push(format!("{servidor}{caminho}"));
            self.respostas.lock().unwrap().pop_front().ok_or("sem rede".into())
        }
    }

    fn rodar(respostas: Vec<RespostaHttp>, tamanho: u64) -> (Result<u64, ErroRede>, Vec<u8>, Vec<String>) {
        let r = Roteiro { respostas: Mutex::new(respostas.into()), ..Default::default() };
        let mut dados = Vec::new();
        let saida = baixar(&r, Endereco::Manifesto, Limites { tamanho, prazo: Duration::from_secs(5) }, &|| false, &mut |b| {
            dados.extend_from_slice(b);
            Ok(())
        });
        (saida, dados, r.pedidos.into_inner().unwrap())
    }

    #[test]
    fn segue_so_https_e_com_limite() {
        let (r, dados, pedidos) = rodar(vec![ir_para("https://objetos.githubusercontent.com/a?b=1#c"), ir_para("/outro"), corpo(200, b"oi")], 10);
        assert_eq!((r, dados.as_slice()), (Ok(2), &b"oi"[..]));
        assert_eq!(pedidos, ["github.com/MOGSeven/matiz/releases/latest/download/atualizacao.txt", "objetos.githubusercontent.com/a?b=1", "objetos.githubusercontent.com/outro"]);
        for ruim in ["http://github.com/x", "HTTP://github.com/x", "//mal.com/x", "ftp://a.com/", "https://a.com:8080/x", "https://eu@a.com/x", "https://localhost/x", "https://192.168.0.1/x", "https://a.com\\x", "https://a b.com/x", "", "x"] {
            let (r, _, pedidos) = rodar(vec![ir_para(ruim), corpo(200, b"oi")], 10);
            assert!(matches!(r, Err(ErroRede::Recusado(_))) && pedidos.len() == 1, "{ruim}: {r:?}");
        }
        let (r, _, pedidos) = rodar((0..20).map(|_| ir_para("https://a.com/x")).collect(), 10);
        assert!(matches!(r, Err(ErroRede::Recusado(_))) && pedidos.len() == MAX_SALTOS + 1);
        assert!(matches!(rodar(vec![corpo(302, b"")], 10).0, Err(ErroRede::Recusado(_))));
    }

    #[test]
    fn limite_vale_durante_a_leitura() {
        assert_eq!(rodar(vec![corpo(200, &[7; 5000])], 5000).0, Ok(5000));
        // Tamanho anunciado: recusa sem ler nada. Nao anunciado ou mentiroso: para assim que passa.
        let (r, dados, _) = rodar(vec![corpo(200, &[7; 5001])], 5000);
        assert!(matches!(r, Err(ErroRede::Recusado(_))) && dados.is_empty());
        for tamanho in [None, Some(10)] {
            let (r, dados, _) = rodar(vec![RespostaHttp { tamanho, ..corpo(200, &[7; 900_000]) }], 5000);
            assert!(matches!(r, Err(ErroRede::Recusado(_))) && dados.len() <= 5000, "{tamanho:?}");
        }
    }

    #[test]
    fn quedas_e_codigos() {
        let cai = RespostaHttp { corpo: Box::new(Pedacos { dados: vec![1; 3000], de: 0, pedaco: 1000, cai: true, espera: Duration::ZERO }), tamanho: Some(9000), ..corpo(200, b"") };
        assert!(matches!(rodar(vec![cai], 9000).0, Err(ErroRede::Indisponivel(_))));
        // Fechou sem erro, mas antes do fim anunciado.
        assert!(matches!(rodar(vec![RespostaHttp { tamanho: Some(50), ..corpo(200, b"oi") }], 90).0, Err(ErroRede::Indisponivel(_))));
        assert_eq!(rodar(vec![corpo(404, b"x")], 90).0, Err(ErroRede::NaoEncontrado));
        for s in [206, 304, 401, 403, 407, 429, 500, 503] {
            assert!(matches!(rodar(vec![corpo(s, b"x")], 90).0, Err(ErroRede::Indisponivel(_))), "{s}");
        }
        assert!(matches!(rodar(vec![], 90).0, Err(ErroRede::Indisponivel(_))));
    }

    #[test]
    fn para_quando_pedem_e_nao_aceita_conta_gotas() {
        let lento = || Roteiro { respostas: Mutex::new([RespostaHttp { tamanho: None, corpo: Box::new(Pedacos { dados: vec![1; 1000], de: 0, pedaco: 1, cai: false, espera: Duration::from_millis(5) }), ..corpo(200, b"") }].into()), ..Default::default() };
        let t = Instant::now();
        let limites = |ms| Limites { tamanho: 9000, prazo: Duration::from_millis(ms) };
        assert!(matches!(baixar(&lento(), Endereco::Manifesto, limites(60), &|| false, &mut |_| Ok(())), Err(ErroRede::Indisponivel(_))));
        assert_eq!(baixar(&lento(), Endereco::Manifesto, limites(5000), &|| t.elapsed() > Duration::from_millis(150), &mut |_| Ok(())), Err(ErroRede::Interrompido));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    /// Usa a internet: so leitura, com `cargo test -- --ignored rede_de_verdade`.
    #[test]
    #[ignore]
    fn rede_de_verdade() {
        let mut n = 0;
        let r = baixar(&WinHttp, Endereco::Manifesto, Limites { tamanho: 16 * 1024, prazo: Duration::from_secs(30) }, &|| false, &mut |b| {
            n += b.len();
            Ok(())
        });
        println!("manifesto: {r:?}, {n} bytes");
        assert!(matches!(r, Ok(_) | Err(ErroRede::NaoEncontrado)), "{r:?}");
        // Redirecionamento e certificado de verdade: o GitHub manda quem pede sem "www" para outro endereco.
        let ruim = WinHttp.pedir("expired.badssl.com", "/");
        assert!(ruim.is_err(), "certificado vencido tem de falhar");
        println!("certificado vencido: {:?}", ruim.err());
    }
}
