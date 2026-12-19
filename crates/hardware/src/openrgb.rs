//! Ponte com o OpenRGB (servidor SDK em 127.0.0.1:6742) para os dispositivos que o Matiz nao controla sozinho.
//!
//! O que vem da rede nao e confiavel: todo tamanho tem limite. O cliente anuncia a versao 1 do protocolo de proposito,
//! porque ela ja tem tudo o que e usado aqui e o servidor deixa de fora os campos mais novos.
use crate::barramento::{achatar, texto_limpo, Envio, Historico};
use crate::{simulado::linha, Controlador, Descoberta, ErroHw, Resultado};
use matiz_nucleo::{Capacidades, Estatistica, InfoDispositivo, Quadro, TipoDispositivo, Zona};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const SERVIDOR: SocketAddr = SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 6742);
const VERSAO: u32 = 1;

const PEDIR_QUANTIDADE: u32 = 0;
const PEDIR_DADOS: u32 = 1;
const PEDIR_VERSAO: u32 = 40;
const DEFINIR_NOME: u32 = 50;
const LISTA_MUDOU: u32 = 100;
const ATUALIZAR_LEDS: u32 = 1050;
const MODO_PERSONALIZADO: u32 = 1100;

const MAX_PACOTE: usize = 1 << 20;
const MAX_CONTROLADORES: u32 = 64;
const MAX_ZONAS: u16 = 64;
const MAX_LEDS: usize = 4096;

const CONECTAR: Duration = Duration::from_millis(300);
const RESPONDER: Duration = Duration::from_millis(1000);

pub fn descobrir(d: &mut Descoberta) {
    descobrir_em(SERVIDOR, d);
}

fn descobrir_em(servidor: SocketAddr, d: &mut Descoberta) {
    let mut c = Conexao { servidor, fluxo: None, versao: 0, geracao: 0 };
    if c.abrir().is_err() {
        d.avisos.push("OpenRGB: servidor não encontrado. Abra o OpenRGB e ligue o \"SDK Server\"".into());
        return;
    }
    let total = match c.quantidade() {
        Ok(n) => n,
        Err(e) => return d.avisos.push(format!("OpenRGB: {e}")),
    };
    let mut achados = Vec::new();
    for indice in 0..total.min(MAX_CONTROLADORES) {
        match c.descricao(indice) {
            Ok(desc) if desc.leds() == 0 || ja_controlado(&desc, &d.controladores) => {}
            Ok(desc) => achados.push((indice, desc)),
            Err(e) => {
                d.avisos.push(format!("OpenRGB: não foi possível ler o dispositivo {} ({e})", indice + 1));
                // Depois de uma resposta quebrada a conexao nao serve mais.
                if c.fluxo.is_none() && c.abrir().is_err() {
                    break;
                }
            }
        }
    }
    let geracao = c.geracao;
    let conexao = Arc::new(Mutex::new(c));
    for (indice, desc) in achados {
        let mut p = Ponte::nova(conexao.clone(), geracao, indice, desc);
        if d.controladores.iter().any(|c| c.info().id == p.info.id) {
            p.info.id = format!("{}-{indice}", p.info.id);
        }
        d.controladores.push(Box::new(p));
    }
}

/// Dispositivos que o Matiz ja controla nao podem receber cor dos dois lados.
fn ja_controlado(desc: &Descricao, existentes: &[Box<dyn Controlador>]) -> bool {
    let texto = format!("{} {} {}", desc.nome, desc.fabricante, desc.descricao).to_lowercase();
    let tem = |p: &str| texto.split(|c: char| !c.is_alphanumeric()).any(|t| t == p);
    existentes.iter().map(|c| c.info()).filter(|i| i.conexao != CONEXAO).any(|i| match i.tipo {
        TipoDispositivo::PlacaMae => desc.tipo == TipoDispositivo::PlacaMae && tem("msi"),
        TipoDispositivo::PlacaVideo => desc.tipo == TipoDispositivo::PlacaVideo && tem("msi"),
        TipoDispositivo::Memoria => desc.tipo == TipoDispositivo::Memoria && (tem("ene") || tem("aura") || i.id.rsplit(':').next().is_some_and(|e| desc.local.to_lowercase().contains(&format!("0x{e}")))),
        TipoDispositivo::Teclado => desc.tipo == TipoDispositivo::Teclado && tem("aula") && format!("{} {}", i.nome, i.fabricante).to_lowercase().contains("aula"),
        _ => false,
    })
}

const CONEXAO: &str = "OpenRGB";

// ---------------------------------------------------------------- protocolo

struct Conexao {
    servidor: SocketAddr,
    fluxo: Option<TcpStream>,
    versao: u32,
    /// Muda a cada reconexao: os indices da conexao anterior deixam de valer.
    geracao: u32,
}

impl Conexao {
    fn abrir(&mut self) -> Resultado<()> {
        self.fluxo = None;
        let f = TcpStream::connect_timeout(&self.servidor, CONECTAR).map_err(|_| ErroHw::Desconectado)?;
        f.set_nodelay(true).and_then(|_| f.set_write_timeout(Some(CONECTAR))).and_then(|_| f.set_read_timeout(Some(CONECTAR))).map_err(|_| ErroHw::Desconectado)?;
        self.fluxo = Some(f);
        self.geracao += 1;
        self.enviar(0, PEDIR_VERSAO, &VERSAO.to_le_bytes())?;
        // Servidores muito antigos nao respondem a este pedido: e a versao 0.
        let respondeu = self.fluxo.as_ref().is_some_and(|f| f.peek(&mut [0]).is_ok_and(|n| n > 0));
        self.versao = if respondeu { self.receber_u32(PEDIR_VERSAO)?.min(VERSAO) } else { 0 };
        self.enviar(0, DEFINIR_NOME, b"Matiz\0")
    }

    /// Executa `f`; qualquer erro derruba a conexao, porque a leitura pode ter parado no meio de um pacote.
    fn usar<T>(&mut self, f: impl FnOnce(&mut TcpStream) -> Resultado<T>) -> Resultado<T> {
        let r = f(self.fluxo.as_mut().ok_or(ErroHw::Desconectado)?);
        if r.is_err() {
            self.fluxo = None;
        }
        r
    }

    fn enviar(&mut self, dispositivo: u32, id: u32, dados: &[u8]) -> Resultado<()> {
        let mut p = Vec::with_capacity(16 + dados.len());
        p.extend(b"ORGB");
        for n in [dispositivo, id, dados.len() as u32] {
            p.extend(n.to_le_bytes());
        }
        p.extend(dados);
        self.usar(|f| f.write_all(&p).map_err(|_| ErroHw::Desconectado))
    }

    /// Espera a resposta `id`, pulando os avisos que o servidor manda por conta propria.
    fn receber(&mut self, id: u32) -> Resultado<Vec<u8>> {
        self.usar(|f| {
            let prazo = Instant::now() + RESPONDER;
            loop {
                let (recebido, dados) = ler_pacote(f, prazo)?;
                if recebido == id {
                    return Ok(dados);
                }
                if recebido == LISTA_MUDOU {
                    return Err(ErroHw::Desconectado);
                }
            }
        })
    }

    fn receber_u32(&mut self, id: u32) -> Resultado<u32> {
        let d = self.receber(id)?;
        Leitor(&d).u32().ok_or_else(corrompido)
    }

    fn quantidade(&mut self) -> Resultado<u32> {
        self.enviar(0, PEDIR_QUANTIDADE, &[])?;
        self.receber_u32(PEDIR_QUANTIDADE)
    }

    fn descricao(&mut self, indice: u32) -> Resultado<Descricao> {
        let versao = self.versao;
        // A versao 0 nao leva dados no pedido.
        let pedido = versao.to_le_bytes();
        self.enviar(indice, PEDIR_DADOS, if versao == 0 { &[] } else { &pedido })?;
        let dados = self.receber(PEDIR_DADOS)?;
        interpretar(&dados, versao).ok_or_else(corrompido)
    }

    /// Le o que o servidor mandou sem ser pedido. Se a lista de dispositivos mudou, os indices nao valem mais.
    fn conferir_avisos(&mut self) -> Resultado<()> {
        self.usar(|f| {
            let prazo = Instant::now() + CONECTAR;
            loop {
                f.set_nonblocking(true).map_err(|_| ErroHw::Desconectado)?;
                let espiada = f.peek(&mut [0]);
                f.set_nonblocking(false).map_err(|_| ErroHw::Desconectado)?;
                match espiada {
                    Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                    Ok(n) if n > 0 && ler_pacote(f, prazo)?.0 != LISTA_MUDOU => {}
                    _ => return Err(ErroHw::Desconectado),
                }
            }
        })
    }
}

fn corrompido() -> ErroHw {
    ErroHw::Falha("resposta inválida do OpenRGB".into())
}

fn ler_pacote(f: &mut TcpStream, prazo: Instant) -> Resultado<(u32, Vec<u8>)> {
    let mut cabecalho = [0; 16];
    ler_tudo(f, &mut cabecalho, prazo)?;
    let mut l = Leitor(&cabecalho);
    let (marca, _, id, tamanho) = (l.bytes(4), l.u32(), l.u32(), l.u32());
    let (Some(b"ORGB"), Some(id), Some(tamanho)) = (marca, id, tamanho) else { return Err(corrompido()) };
    if tamanho as usize > MAX_PACOTE {
        return Err(corrompido());
    }
    let mut dados = vec![0; tamanho as usize];
    ler_tudo(f, &mut dados, prazo)?;
    Ok((id, dados))
}

/// Como `read_exact`, mas com prazo total: um servidor lento nao prende a thread.
fn ler_tudo(f: &mut TcpStream, destino: &mut [u8], prazo: Instant) -> Resultado<()> {
    let mut lidos = 0;
    while lidos < destino.len() {
        let resta = prazo.checked_duration_since(Instant::now()).filter(|r| !r.is_zero()).ok_or(ErroHw::Desconectado)?;
        f.set_read_timeout(Some(resta)).map_err(|_| ErroHw::Desconectado)?;
        match f.read(&mut destino[lidos..]) {
            Ok(n) if n > 0 => lidos += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            _ => return Err(ErroHw::Desconectado),
        }
    }
    Ok(())
}

/// Leitura sequencial com limites; `None` quando os dados acabam antes da hora.
struct Leitor<'a>(&'a [u8]);

impl<'a> Leitor<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    fn u16(&mut self) -> Option<u16> {
        self.bytes(2)?.try_into().ok().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4)?.try_into().ok().map(u32::from_le_bytes)
    }

    fn texto(&mut self) -> Option<String> {
        let n = self.u16()?;
        Some(texto_limpo(self.bytes(n as usize)?, 120))
    }
}

/// Parte da descricao de um controlador que interessa ao Matiz.
#[derive(Clone, PartialEq, Debug)]
struct Descricao {
    tipo: TipoDispositivo,
    nome: String,
    fabricante: String,
    descricao: String,
    versao: String,
    serie: String,
    local: String,
    /// Nome e nomes dos LEDs de cada zona.
    zonas: Vec<(String, Vec<String>)>,
}

impl Descricao {
    fn leds(&self) -> usize {
        self.zonas.iter().map(|z| z.1.len()).sum()
    }
}

fn interpretar(dados: &[u8], versao: u32) -> Option<Descricao> {
    let mut l = Leitor(dados);
    if l.u32()? as usize != dados.len() {
        return None;
    }
    let tipo = match l.u32()? {
        0 => TipoDispositivo::PlacaMae,
        1 => TipoDispositivo::Memoria,
        2 => TipoDispositivo::PlacaVideo,
        4 => TipoDispositivo::Fita,
        5 => TipoDispositivo::Teclado,
        6 => TipoDispositivo::Mouse,
        8 => TipoDispositivo::Headset,
        _ => TipoDispositivo::Outro,
    };
    let nome = l.texto()?;
    let fabricante = if versao >= 1 { l.texto()? } else { String::new() };
    let (descricao, versao, serie, local) = (l.texto()?, l.texto()?, l.texto()?, l.texto()?);

    let modos = l.u16()?;
    l.u32()?; // modo ativo
    for _ in 0..modos {
        l.texto()?;
        l.bytes(9 * 4)?; // valor, opcoes, velocidades, limites de cores, velocidade, direcao e modo de cor
        let cores = l.u16()?;
        l.bytes(cores as usize * 4)?;
    }

    let zonas = l.u16().filter(|n| *n <= MAX_ZONAS)?;
    let mut tamanhos = Vec::new();
    for _ in 0..zonas {
        let nome = l.texto()?;
        l.bytes(3 * 4)?; // tipo, minimo e maximo de LEDs
        tamanhos.push((nome, l.u32()? as usize));
        let matriz = l.u16()?;
        l.bytes(matriz as usize)?;
    }

    let leds = l.u16().filter(|n| *n as usize <= MAX_LEDS)? as usize;
    let mut nomes = Vec::new();
    for _ in 0..leds {
        nomes.push(l.texto()?);
        l.u32()?;
    }
    if l.u16()? as usize != leds || tamanhos.iter().try_fold(0usize, |t, z| t.checked_add(z.1)) != Some(leds) {
        return None;
    }
    let mut nomes = nomes.into_iter();
    let zonas = tamanhos.into_iter().map(|(nome, n)| (nome, nomes.by_ref().take(n).collect())).collect();
    Some(Descricao { tipo, nome, fabricante, descricao, versao, serie, local, zonas })
}

// ---------------------------------------------------------------- dispositivo

struct Ponte {
    conexao: Arc<Mutex<Conexao>>,
    geracao: u32,
    indice: u32,
    desc: Descricao,
    info: InfoDispositivo,
    historico: Historico,
}

impl Ponte {
    fn nova(conexao: Arc<Mutex<Conexao>>, geracao: u32, indice: u32, desc: Descricao) -> Self {
        let zonas = desc.zonas.iter().enumerate().filter(|(_, z)| !z.1.is_empty()).map(|(i, (nome, nomes))| {
            let mut leds = linha(nomes.len() as u16);
            for (led, nome) in leds.iter_mut().zip(nomes).filter(|(_, n)| !n.is_empty()) {
                led.nome.clone_from(nome);
            }
            Zona { id: format!("zona{i}"), nome: ou(nome, || format!("Zona {}", i + 1)), leds, redimensionavel: None, ..Default::default() }
        });
        let info = InfoDispositivo {
            id: format!("openrgb:{:016x}", impressao(&[&desc.nome, &desc.fabricante, &desc.serie, &desc.local])),
            nome: ou(&desc.nome, || "Dispositivo OpenRGB".into()),
            fabricante: desc.fabricante.clone(),
            modelo: desc.nome.clone(),
            tipo: desc.tipo,
            conexao: CONEXAO.into(),
            firmware: Some(desc.versao.clone()).filter(|v| !v.is_empty()),
            zonas: zonas.collect(),
            capacidades: Capacidades { fps_max: 30, ..Default::default() },
        };
        Self { conexao, geracao, indice, desc, info, historico: Historico::default() }
    }

    fn conexao(&self) -> MutexGuard<'_, Conexao> {
        self.conexao.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn enviar(&self, cores: &[u8]) -> Resultado<()> {
        let mut c = self.conexao();
        if c.geracao != self.geracao {
            return Err(ErroHw::Desconectado);
        }
        c.conferir_avisos()?;
        let mut dados = Vec::with_capacity(6 + cores.len());
        dados.extend((6 + cores.len() as u32).to_le_bytes());
        dados.extend((self.desc.leds() as u16).to_le_bytes());
        dados.extend(cores);
        c.enviar(self.indice, ATUALIZAR_LEDS, &dados)
    }
}

fn ou(texto: &str, reserva: impl FnOnce() -> String) -> String {
    if texto.is_empty() { reserva() } else { texto.into() }
}

/// FNV-1a: estavel entre versoes, porque o resultado identifica o dispositivo na configuracao salva.
fn impressao(textos: &[&str]) -> u64 {
    textos.iter().flat_map(|t| t.bytes().chain([0])).fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3))
}

impl Controlador for Ponte {
    fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    /// Reconecta se preciso e confere se o indice ainda e deste dispositivo.
    fn iniciar(&mut self) -> Resultado<()> {
        self.historico.esquecer();
        let mut c = self.conexao();
        if c.conferir_avisos().is_err() {
            c.abrir()?;
        }
        if c.descricao(self.indice)? != self.desc {
            return Err(ErroHw::Desconectado);
        }
        c.enviar(self.indice, MODO_PERSONALIZADO, &[])?;
        let geracao = c.geracao;
        drop(c);
        self.geracao = geracao;
        Ok(())
    }

    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool> {
        let cores: Vec<u8> = achatar(&self.info, quadro)?.iter().flat_map(|c| [c.r, c.g, c.b, 0]).collect();
        if self.historico.decidir(&cores) == Envio::Nada {
            return Ok(false);
        }
        if let Err(e) = self.enviar(&cores) {
            self.historico.esquecer();
            return Err(e);
        }
        self.historico.enviado(cores);
        Ok(true)
    }

    fn estatisticas(&mut self) -> Vec<Estatistica> {
        [("Controlador", &self.desc.descricao), ("Local", &self.desc.local)].into_iter().filter(|(_, v)| !v.is_empty()).map(|(r, v)| Estatistica::nova(r, v.clone())).collect()
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::Cor;
    use std::net::TcpListener;
    use std::sync::mpsc::{channel, Receiver};

    fn texto(t: &str) -> Vec<u8> {
        let mut v = (t.len() as u16 + 1).to_le_bytes().to_vec();
        v.extend(t.bytes().chain([0]));
        v
    }

    fn descricao(tipo: u32, nome: &str, fabricante: &str, zonas: &[u32]) -> Vec<u8> {
        let mut v = tipo.to_le_bytes().to_vec();
        for t in [nome, fabricante, "Controlador de teste", "1.0", "S1", "HID: teste"] {
            v.extend(texto(t));
        }
        v.extend(1u16.to_le_bytes());
        v.extend(0u32.to_le_bytes());
        v.extend(texto("Direct"));
        v.extend([0; 36]);
        v.extend(1u16.to_le_bytes());
        v.extend([0; 4]);
        v.extend((zonas.len() as u16).to_le_bytes());
        for n in zonas {
            v.extend(texto("Zona"));
            v.extend([0; 12]);
            v.extend(n.to_le_bytes());
            v.extend(8u16.to_le_bytes());
            v.extend([0; 8]);
        }
        let leds: u32 = zonas.iter().sum();
        v.extend((leds as u16).to_le_bytes());
        for i in 0..leds {
            v.extend(texto(&format!("LED {i}")));
            v.extend([0; 4]);
        }
        v.extend((leds as u16).to_le_bytes());
        v.extend(vec![0; leds as usize * 4]);
        let mut d = (v.len() as u32 + 4).to_le_bytes().to_vec();
        d.extend(v);
        d
    }

    fn pacote(dev: u32, id: u32, dados: &[u8]) -> Vec<u8> {
        let mut p = b"ORGB".to_vec();
        for n in [dev, id, dados.len() as u32] {
            p.extend(n.to_le_bytes());
        }
        p.extend(dados);
        p
    }

    /// Servidor falso; devolve os pacotes recebidos que nao pedem resposta. Cor (255, _, _) faz a lista "mudar".
    fn servidor(controladores: Vec<Vec<u8>>) -> (SocketAddr, Receiver<(u32, u32, Vec<u8>)>) {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let endereco = l.local_addr().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for f in l.incoming() {
                let mut f = f.unwrap();
                let mut c = [0; 16];
                while f.read_exact(&mut c).is_ok() {
                    let n = |i: usize| u32::from_le_bytes(c[i..i + 4].try_into().unwrap());
                    let (dev, id) = (n(4), n(8));
                    let mut dados = vec![0; n(12) as usize];
                    f.read_exact(&mut dados).unwrap();
                    let resposta = match id {
                        PEDIR_VERSAO => pacote(0, id, &5u32.to_le_bytes()),
                        PEDIR_QUANTIDADE => pacote(0, id, &(controladores.len() as u32).to_le_bytes()),
                        PEDIR_DADOS => pacote(dev, id, &controladores[dev as usize]),
                        ATUALIZAR_LEDS if dados[6] == 255 => pacote(0, LISTA_MUDOU, &[]),
                        _ => Vec::new(),
                    };
                    // O teste pode ja ter encerrado a conexao.
                    let _ = f.write_all(&resposta);
                    if matches!(id, ATUALIZAR_LEDS | MODO_PERSONALIZADO) && tx.send((dev, id, dados)).is_err() {
                        return;
                    }
                }
            }
        });
        (endereco, rx)
    }

    #[test]
    fn descobre_e_envia_cores() {
        let (end, rx) = servidor(vec![descricao(6, "Mouse X", "Marca", &[2, 1]), descricao(3, "Vazio", "", &[]), descricao(99, "Outro", "", &[4])]);
        let mut d = Descoberta::default();
        descobrir_em(end, &mut d);
        assert!(d.avisos.is_empty(), "{:?}", d.avisos);
        assert_eq!(d.controladores.len(), 2, "sem LEDs nao aparece");
        let c = &mut d.controladores[0];
        assert_eq!((c.info().nome.as_str(), c.info().tipo, c.info().zonas.len()), ("Mouse X", TipoDispositivo::Mouse, 2));
        assert_eq!(c.info().zonas[1].leds[0].nome, "LED 2");
        assert!(!c.info().capacidades.testado);

        c.iniciar().unwrap();
        assert_eq!(rx.recv().unwrap(), (0, MODO_PERSONALIZADO, vec![]));
        let q = Quadro::uniforme(c.info(), Cor::nova(1, 2, 3));
        assert_eq!(c.aplicar(&q), Ok(true));
        assert_eq!(rx.recv().unwrap(), (0, ATUALIZAR_LEDS, [&[18, 0, 0, 0, 3, 0][..], &[1, 2, 3, 0].repeat(3)].concat()));
        assert_eq!(c.aplicar(&q), Ok(false));
    }

    #[test]
    fn lista_alterada_exige_iniciar_de_novo_em_todos() {
        let (end, rx) = servidor(vec![descricao(6, "A", "", &[1]), descricao(6, "B", "", &[1])]);
        let mut d = Descoberta::default();
        descobrir_em(end, &mut d);
        let [a, b] = &mut d.controladores[..] else { panic!() };
        a.iniciar().unwrap();
        b.iniciar().unwrap();
        a.aplicar(&Quadro::uniforme(a.info(), Cor::nova(255, 0, 0))).unwrap();
        for _ in 0..3 {
            rx.recv().unwrap();
        }
        // O aviso do servidor ja foi escrito antes do `send` do canal.
        std::thread::sleep(Duration::from_millis(50));
        let q = Quadro::uniforme(b.info(), Cor::nova(1, 1, 1));
        assert_eq!(b.aplicar(&q), Err(ErroHw::Desconectado));
        b.iniciar().unwrap();
        assert_eq!(b.aplicar(&q), Ok(true));
        assert_eq!(a.aplicar(&q), Err(ErroHw::Desconectado), "o indice de A e da conexao antiga");
        a.iniciar().unwrap();
        assert_eq!(a.aplicar(&q), Ok(true));
    }

    #[test]
    fn descricao_corrompida_e_recusada_sem_panico() {
        let boa = descricao(5, "Teclado", "Marca", &[3, 2]);
        let esperado = interpretar(&boa, 1).unwrap();
        assert_eq!(esperado.leds(), 5);
        for corte in 0..boa.len() {
            assert!(interpretar(&boa[..corte], 1).is_none());
            // Mesmo com o tamanho total corrigido, faltam dados no fim (as cores nao sao lidas).
            let mut c = boa[..corte].to_vec();
            if corte >= 4 {
                c[..4].copy_from_slice(&(corte as u32).to_le_bytes());
                let r = interpretar(&c, 1);
                assert!(r.is_none() || r.as_ref() == Some(&esperado));
            }
        }
        for i in 4..boa.len() {
            for v in [0, 1, 0x7F, 0xFF] {
                let mut c = boa.clone();
                c[i] = v;
                if let Some(d) = interpretar(&c, 1) {
                    assert!(d.leds() <= MAX_LEDS && d.zonas.len() <= MAX_ZONAS as usize);
                }
            }
        }
    }

    #[test]
    fn servidor_corrompido_vira_aviso() {
        for resposta in [b"LIXOLIXOLIXOLIXO".to_vec(), pacote(0, PEDIR_VERSAO, &[]), [&b"ORGB"[..], &[0; 4], &40u32.to_le_bytes(), &u32::MAX.to_le_bytes()].concat()] {
            let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let end = l.local_addr().unwrap();
            let t = std::thread::spawn(move || {
                let (mut f, _) = l.accept().unwrap();
                f.write_all(&resposta).unwrap();
                let _ = f.read_to_end(&mut Vec::new());
            });
            let mut d = Descoberta::default();
            descobrir_em(end, &mut d);
            assert!(d.controladores.is_empty());
            assert_eq!(d.avisos.len(), 1);
            t.join().unwrap();
        }
    }

    #[test]
    fn um_dispositivo_ruim_nao_esconde_os_outros() {
        let (end, _rx) = servidor(vec![vec![1, 2, 3], descricao(6, "Mouse", "", &[1])]);
        let mut d = Descoberta::default();
        descobrir_em(end, &mut d);
        assert_eq!((d.controladores.len(), d.avisos.len()), (1, 1), "{:?}", d.avisos);
    }

    #[test]
    fn ignora_o_que_o_matiz_ja_controla() {
        let nativos = crate::simulado::criar();
        let desc = |tipo, nome, fab| interpretar(&descricao(tipo, nome, fab, &[1]), 1).unwrap();
        let repetidos = [desc(0, "MSI PRO B650M-P", "MSI"), desc(1, "ENE DRAM", "ENE"), desc(2, "MSI GeForce RTX 5070 Ti Gaming Trio", "MSI")];
        for r in &repetidos {
            assert!(ja_controlado(r, &nativos), "{}", r.nome);
            assert!(!ja_controlado(r, &[]), "sem o nativo, a ponte assume");
        }
        for novo in [desc(1, "Corsair Vengeance", "Corsair"), desc(2, "ASUS TUF", "ASUS"), desc(6, "MSI Clutch", "MSI"), desc(5, "Keychron", "")] {
            assert!(!ja_controlado(&novo, &nativos), "{}", novo.nome);
        }
    }
}
