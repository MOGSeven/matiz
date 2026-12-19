//! WLED na rede local. A consulta `/json/info` confirma que o aparelho e um WLED; as cores vao por UDP no formato
//! DNRGB (kno.wled.ge/interfaces/udp-realtime). Ele foi escolhido em vez do DDP porque cada pacote leva o proprio tempo
//! de retorno: sem dados por `RETORNO_S` segundos, o WLED volta sozinho ao que mostrava. Nada e gravado nele.
//!
//! O servico e SYSTEM, entao este cliente nao resolve nomes, nao segue redirecionamento e limita tudo o que le.
use super::Canal;
use crate::barramento::texto_limpo;
use crate::{ErroHw, Resultado};
use matiz_nucleo::Estatistica;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

const PORTA_HTTP: u16 = 80;
const PORTA_UDP: u16 = 21324;

const DNRGB: u8 = 4;
/// Tolera a perda de um reenvio no Wi-Fi, ja que `manter` roda a cada `MANTER`.
const RETORNO_S: u8 = 5;
pub(super) const MANTER: Duration = Duration::from_secs(2);
/// Maximo por pacote que cabe em um quadro de rede sem fragmentar (documentacao do WLED).
const LEDS_POR_PACOTE: usize = 489;

const CONECTAR: Duration = Duration::from_millis(1000);
const RESPONDER: Duration = Duration::from_millis(2000);
const MAX_RESPOSTA: usize = 32 * 1024;

pub(super) struct Wled {
    http: SocketAddr,
    udp: SocketAddr,
    leds: u16,
    aberto: Option<(UdpSocket, InfoWled)>,
}

impl Wled {
    pub(super) fn novo(endereco: Ipv4Addr, leds: u16) -> Self {
        Self::em((endereco, PORTA_HTTP).into(), (endereco, PORTA_UDP).into(), leds)
    }

    fn em(http: SocketAddr, udp: SocketAddr, leds: u16) -> Self {
        Self { http, udp, leds, aberto: None }
    }
}

impl Canal for Wled {
    fn abrir(&mut self) -> Resultado<()> {
        self.aberto = None;
        let info = interpretar(&pedir_info(self.http)?).ok_or_else(|| ErroHw::Falha(format!("o aparelho em {} respondeu, mas não parece ser um WLED", self.http.ip())))?;
        if info.leds < self.leds {
            return Err(ErroHw::Falha(format!("este WLED tem {} LEDs, mas o cadastro diz {}; corrija a quantidade", info.leds, self.leds)));
        }
        if let Some(p) = info.porta.filter(|p| *p != PORTA_UDP) {
            return Err(ErroHw::Falha(format!("este WLED recebe cores na porta UDP {p}; volte para {PORTA_UDP} nas configurações de sincronização dele")));
        }
        let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).and_then(|s| s.connect(self.udp).and_then(|_| s.set_write_timeout(Some(CONECTAR))).map(|_| s));
        self.aberto = Some((s.map_err(|e| sem_resposta(self.http, &e))?, info));
        Ok(())
    }

    fn enviar(&mut self, rgb: &[u8]) -> Resultado<()> {
        let (s, _) = self.aberto.as_ref().ok_or(ErroHw::Desconectado)?;
        for p in pacotes(rgb) {
            s.send(&p).map_err(|e| sem_resposta(self.http, &e))?;
        }
        Ok(())
    }

    fn detalhes(&self) -> Vec<Estatistica> {
        let Some((_, i)) = &self.aberto else { return Vec::new() };
        vec![
            Estatistica::nova("Nome no WLED", i.nome.clone()),
            Estatistica::nova("Versão do WLED", i.versao.clone()),
            Estatistica::nova("LEDs no WLED", i.leds.to_string()),
            Estatistica::nova("Endereço", self.http.ip().to_string()),
        ]
    }

    fn firmware(&self) -> Option<String> {
        self.aberto.as_ref().map(|(_, i)| format!("WLED {}", i.versao))
    }
}

/// Falha comum, e nao `Desconectado`: o servico tenta de novo sozinho quando o WLED voltar para a rede.
fn sem_resposta(destino: SocketAddr, e: &std::io::Error) -> ErroHw {
    ErroHw::Falha(match e.kind() {
        ErrorKind::ConnectionRefused => format!("o aparelho em {} não aceitou a conexão; confira se é o endereço do WLED", destino.ip()),
        _ => format!("o WLED em {} não respondeu; confira se ele está ligado e na mesma rede", destino.ip()),
    })
}

/// Cada pacote: protocolo, segundos para voltar ao normal, primeiro LED (byte alto primeiro) e cores em RGB.
fn pacotes(rgb: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    rgb.chunks(LEDS_POR_PACOTE * 3).enumerate().map(|(i, cores)| {
        let [alto, baixo] = ((i * LEDS_POR_PACOTE) as u16).to_be_bytes();
        let mut p = Vec::with_capacity(4 + cores.len());
        p.extend([DNRGB, RETORNO_S, alto, baixo]);
        p.extend(cores);
        p
    })
}

// ---------------------------------------------------------------- consulta

/// GET /json/info e devolve o corpo. HTTP 1.0 evita resposta em pedacos e conexao mantida aberta.
fn pedir_info(destino: SocketAddr) -> Resultado<Vec<u8>> {
    let falha = |e: std::io::Error| sem_resposta(destino, &e);
    let mut f = TcpStream::connect_timeout(&destino, CONECTAR).map_err(falha)?;
    let prazo = Instant::now() + RESPONDER;
    f.set_write_timeout(Some(CONECTAR)).map_err(falha)?;
    f.write_all(format!("GET /json/info HTTP/1.0\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n", destino.ip()).as_bytes()).map_err(falha)?;

    let mut r = Vec::new();
    let mut parte = [0; 2048];
    loop {
        if let Some(corpo) = corpo_completo(&r) {
            return corpo;
        }
        // O prazo e do total: um aparelho que manda um byte por vez nao prende a thread.
        let resta = prazo.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or_else(|| falha(ErrorKind::TimedOut.into()))?;
        f.set_read_timeout(Some(resta)).map_err(falha)?;
        match f.read(&mut parte) {
            Ok(0) => return separar(&r).ok_or_else(invalida)?.map(|(_, corpo)| corpo.to_vec()),
            Ok(n) if r.len() + n > MAX_RESPOSTA => return Err(invalida()),
            Ok(n) => r.extend(&parte[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(falha(e)),
        }
    }
}

fn invalida() -> ErroHw {
    ErroHw::Falha("o aparelho deu uma resposta que o WLED não daria".into())
}

/// Corpo inteiro, quando o servidor informou o tamanho. Sem tamanho, vale o fim da conexao.
fn corpo_completo(r: &[u8]) -> Option<Resultado<Vec<u8>>> {
    match separar(r)? {
        Ok((Some(n), corpo)) => corpo.get(..n).map(|c| Ok(c.to_vec())),
        Ok((None, _)) => None,
        Err(e) => Some(Err(e)),
    }
}

type Partes<'a> = (Option<usize>, &'a [u8]);

/// Separa o tamanho informado e o corpo; `None` enquanto o cabecalho nao chegou inteiro. So aceita "200".
fn separar(r: &[u8]) -> Option<Resultado<Partes<'_>>> {
    let fim = r.windows(4).position(|j| j == b"\r\n\r\n")?;
    let cabecalho = String::from_utf8_lossy(&r[..fim]);
    let mut linhas = cabecalho.split("\r\n");
    let mut inicio = linhas.next().unwrap_or_default().split(' ');
    if !inicio.next().is_some_and(|v| v.starts_with("HTTP/1.")) {
        return Some(Err(invalida()));
    }
    match inicio.next() {
        Some("200") => {}
        // O WLED responde assim quando outra consulta ocupa a memoria dele.
        Some("503") => return Some(Err(ErroHw::Falha("o WLED está ocupado; tentando de novo".into()))),
        _ => return Some(Err(invalida())),
    }
    let mut tamanho = None;
    for (nome, valor) in linhas.filter_map(|l| l.split_once(':')) {
        if nome.eq_ignore_ascii_case("content-length") {
            tamanho = valor.trim().parse().ok().filter(|n| *n <= MAX_RESPOSTA);
            if tamanho.is_none() {
                return Some(Err(invalida()));
            }
        } else if nome.eq_ignore_ascii_case("transfer-encoding") {
            return Some(Err(invalida()));
        }
    }
    Some(Ok((tamanho, &r[fim + 4..])))
}

#[derive(Clone, PartialEq, Debug)]
struct InfoWled {
    nome: String,
    versao: String,
    leds: u16,
    porta: Option<u16>,
}

/// `None` se nao for a resposta de um WLED.
fn interpretar(corpo: &[u8]) -> Option<InfoWled> {
    let (mut marca, mut nome, mut versao, mut leds, mut porta) = (None, None, None, None, None);
    let mut j = Json { b: corpo, i: 0 };
    j.objeto(&mut |j, chave| {
        match chave {
            "brand" => marca = j.valor(0)?.texto(),
            "name" => nome = j.valor(0)?.texto(),
            "ver" => versao = j.valor(0)?.texto(),
            "udpport" => porta = j.valor(0)?.inteiro(),
            "leds" => j.objeto(&mut |j, chave| {
                let v = j.valor(1)?;
                if chave == "count" {
                    leds = v.inteiro();
                }
                Some(())
            })?,
            _ => {
                j.valor(0)?;
            }
        }
        Some(())
    })?;
    if marca? != "WLED" {
        return None;
    }
    Some(InfoWled { nome: nome.unwrap_or_default(), versao: versao?, leds: leds?, porta })
}

enum Valor {
    Texto(String),
    Numero(f64),
    Outro,
}

impl Valor {
    fn texto(self) -> Option<String> {
        match self {
            Self::Texto(t) => Some(t),
            _ => None,
        }
    }

    fn inteiro(self) -> Option<u16> {
        match self {
            Self::Numero(n) if n.fract() == 0.0 && (0.0..=65535.0).contains(&n) => Some(n as u16),
            _ => None,
        }
    }
}

/// Leitor minimo de JSON: entrega os campos de um objeto e pula o resto, com limite de profundidade.
struct Json<'a> {
    b: &'a [u8],
    i: usize,
}

impl Json<'_> {
    const MAX_PROFUNDIDADE: u8 = 12;

    fn atual(&mut self) -> Option<u8> {
        while self.b.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
        self.b.get(self.i).copied()
    }

    fn comer(&mut self, c: u8) -> Option<()> {
        (self.atual()? == c).then(|| self.i += 1)
    }

    fn objeto(&mut self, campo: &mut dyn FnMut(&mut Self, &str) -> Option<()>) -> Option<()> {
        self.comer(b'{')?;
        self.itens(b'}', &mut |j| {
            let chave = j.texto()?;
            j.comer(b':')?;
            campo(j, &chave)
        })
    }

    fn itens(&mut self, fim: u8, item: &mut dyn FnMut(&mut Self) -> Option<()>) -> Option<()> {
        if self.atual()? == fim {
            self.i += 1;
            return Some(());
        }
        loop {
            item(self)?;
            let c = self.atual()?;
            self.i += 1;
            match c {
                b',' => {}
                c if c == fim => return Some(()),
                _ => return None,
            }
        }
    }

    fn valor(&mut self, profundidade: u8) -> Option<Valor> {
        if profundidade > Self::MAX_PROFUNDIDADE {
            return None;
        }
        match self.atual()? {
            b'"' => self.texto().map(Valor::Texto),
            b'{' => self.objeto(&mut |j, _| j.valor(profundidade + 1).map(|_| ())).map(|_| Valor::Outro),
            b'[' => {
                self.i += 1;
                self.itens(b']', &mut |j| j.valor(profundidade + 1).map(|_| ())).map(|_| Valor::Outro)
            }
            _ => {
                let inicio = self.i;
                while self.b.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')) {
                    self.i += 1;
                }
                match std::str::from_utf8(&self.b[inicio..self.i]).ok()? {
                    "true" | "false" | "null" => Some(Valor::Outro),
                    n => n.parse().ok().filter(|n: &f64| n.is_finite()).map(Valor::Numero),
                }
            }
        }
    }

    fn texto(&mut self) -> Option<String> {
        self.comer(b'"')?;
        let mut t = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return Some(texto_limpo(&t, 60)),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'u' => {
                            let n = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok().and_then(|h| u32::from_str_radix(h, 16).ok())?;
                            self.i += 4;
                            let c = char::from_u32(n).unwrap_or(char::REPLACEMENT_CHARACTER);
                            t.extend(c.encode_utf8(&mut [0; 4]).bytes());
                        }
                        b'"' | b'\\' | b'/' => t.push(e),
                        b'b' | b'f' | b'n' | b'r' | b't' => t.push(b' '),
                        _ => return None,
                    }
                }
                c => t.push(c),
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::net::TcpListener;
    use std::thread::JoinHandle;

    /// Formato do exemplo da documentacao da API JSON do WLED, encurtado.
    const INFO: &str = r#"{"ver":"0.15.0","vid":2412100,"leds":{"count":60,"pwr":0,"fps":42,"maxpwr":850,"maxseg":32,"seglc":[1],"lc":1,"rgbw":false},"str":false,"name":"Fita da \"mesa\" é","udpport":21324,"live":false,"wifi":{"bssid":"","signal":100},"fs":{"u":12,"t":983,"pmt":0},"u":{"AudioReactive":["<button>",[1,{"a":null}]]},"brand":"WLED","product":"FOSS","mac":"001122334455","ip":""}"#;

    fn http(corpo: &str) -> Vec<u8> {
        format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{corpo}", corpo.len()).into_bytes()
    }

    /// Responde uma conexao com `resposta` e devolve o pedido recebido.
    fn servidor(resposta: Vec<u8>) -> (SocketAddr, JoinHandle<String>) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let destino = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let (mut f, _) = l.accept().unwrap();
            let mut pedido = Vec::new();
            let mut b = [0];
            while !pedido.ends_with(b"\r\n\r\n") && f.read(&mut b).is_ok_and(|n| n > 0) {
                pedido.push(b[0]);
            }
            // O cliente pode desistir no meio de uma resposta gigante.
            let _ = f.write_all(&resposta);
            String::from_utf8(pedido).unwrap()
        });
        (destino, t)
    }

    fn mensagem<T: std::fmt::Debug>(r: Resultado<T>) -> String {
        match r {
            Err(ErroHw::Falha(m)) => m,
            outro => panic!("esperava falha, veio {outro:?}"),
        }
    }

    fn escuta() -> (UdpSocket, SocketAddr) {
        let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let e = s.local_addr().unwrap();
        (s, e)
    }

    fn receber(s: &UdpSocket) -> Vec<u8> {
        let mut b = [0; 2048];
        let n = s.recv(&mut b).unwrap();
        b[..n].to_vec()
    }

    #[test]
    fn consulta_e_envia_bytes_exatos() {
        let (tcp, t) = servidor(http(INFO));
        let (udp, destino) = escuta();
        let mut w = Wled::em(tcp, destino, 2);
        assert_eq!(w.enviar(&[1, 2, 3]), Err(ErroHw::Desconectado), "so `abrir` comeca a conversa");
        w.abrir().unwrap();
        let pedido = t.join().unwrap();
        assert!(pedido.starts_with("GET /json/info HTTP/1.0\r\nHost: 127.0.0.1\r\n"), "{pedido}");
        w.enviar(&[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(receber(&udp), [4, 5, 0, 0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(w.firmware().as_deref(), Some("WLED 0.15.0"));
        assert_eq!(w.detalhes()[0], Estatistica::nova("Nome no WLED", "Fita da \"mesa\" é"));
    }

    #[test]
    fn muitos_leds_viram_dois_pacotes_com_indice() {
        let rgb: Vec<u8> = (0..1800).map(|i| i as u8).collect();
        let p: Vec<_> = pacotes(&rgb).collect();
        assert_eq!(p.iter().map(Vec::len).collect::<Vec<_>>(), [4 + 489 * 3, 4 + 111 * 3]);
        assert_eq!(p[1][..4], [4, 5, 1, 0xE9], "segundo pacote comeca no LED 489");
        assert_eq!([&p[0][4..], &p[1][4..]].concat(), rgb);
        assert_eq!(pacotes(&rgb[..489 * 3]).count(), 1);
    }

    #[test]
    fn o_retorno_tolera_um_reenvio_perdido() {
        assert!(MANTER * 2 < Duration::from_secs(RETORNO_S.into()));
    }

    #[test]
    fn recusa_outros_aparelhos_e_cadastros_errados() {
        let (_udp, destino) = escuta();
        let abrir = |corpo: &str, leds| {
            let (tcp, t) = servidor(http(corpo));
            let r = mensagem(Wled::em(tcp, destino, leds).abrir());
            t.join().unwrap();
            r
        };
        assert!(abrir(INFO, 61).contains("60 LEDs"));
        assert!(abrir(&INFO.replace("21324", "21325"), 1).contains("21325"));
        assert!(abrir(r#"{"brand":"Outra","ver":"1","leds":{"count":9}}"#, 1).contains("não parece ser um WLED"));
        assert!(abrir("{}", 1).contains("não parece ser um WLED"));
        assert!(abrir("<html>", 1).contains("não parece ser um WLED"));
    }

    #[test]
    fn respostas_maliciosas_nao_passam() {
        let gigante = [b"HTTP/1.0 200 OK\r\n\r\n".to_vec(), vec![b' '; MAX_RESPOSTA * 4]].concat();
        let cabecalho_sem_fim = vec![b'A'; MAX_RESPOSTA * 4];
        let casos = [
            gigante,
            cabecalho_sem_fim,
            b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\n\r\n".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 99999999999999999999\r\n\r\n{}".to_vec(),
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}\r\n".to_vec(),
            b"SSH-2.0-teste\r\n\r\n".to_vec(),
            b"HTTP/1.0 200 OK\r\nContent-Le".to_vec(),
            Vec::new(),
        ];
        for c in casos {
            let (tcp, t) = servidor(c.clone());
            assert!(matches!(pedir_info(tcp), Err(ErroHw::Falha(_))), "{}", String::from_utf8_lossy(&c[..c.len().min(60)]));
            t.join().unwrap();
        }
        let (tcp, t) = servidor(b"HTTP/1.0 503 Service Unavailable\r\n\r\n".to_vec());
        assert!(mensagem(pedir_info(tcp)).contains("ocupado"));
        t.join().unwrap();
    }

    #[test]
    fn queda_no_meio_do_corpo_e_falha() {
        let inteira = http(INFO);
        let (tcp, t) = servidor(inteira[..inteira.len() - 40].to_vec());
        let (_udp, destino) = escuta();
        mensagem(Wled::em(tcp, destino, 1).abrir());
        t.join().unwrap();
    }

    #[test]
    fn aparelho_mudo_respeita_o_prazo() {
        // Aceita a conexao (fila do sistema) e nunca responde.
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let inicio = Instant::now();
        assert!(mensagem(pedir_info(l.local_addr().unwrap())).contains("não respondeu"));
        assert!(inicio.elapsed() < CONECTAR + RESPONDER + Duration::from_secs(1));
    }

    #[test]
    fn json_corrompido_nao_derruba() {
        let bom = INFO.as_bytes();
        for corte in 0..bom.len() {
            assert!(interpretar(&bom[..corte]).is_none());
        }
        for i in 0..bom.len() {
            for v in [0, b'"', b'{', b'}', b'[', b'\\', b'9', 0xFF] {
                let mut ruim = bom.to_vec();
                ruim[i] = v;
                interpretar(&ruim);
            }
        }
        let fundo = format!(r#"{{"a":{}"#, "[".repeat(30_000));
        assert!(interpretar(fundo.as_bytes()).is_none(), "profundidade limitada, sem estourar a pilha");
        for n in ["-1", "65536", "1.5", "1e999", "true", "\"60\""] {
            assert!(interpretar(INFO.replace("\"count\":60", &format!("\"count\":{n}")).as_bytes()).is_none(), "{n}");
        }
    }
}
