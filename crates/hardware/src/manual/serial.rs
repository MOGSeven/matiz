//! Arduino e similares com o protocolo Adalight (github.com/adafruit/Adalight, LEDstream): "Ada", quantidade de LEDs
//! menos 1 (byte alto primeiro), verificacao `alto ^ baixo ^ 0x55` e as cores em RGB, a 8N1.
//!
//! O LEDstream apaga tudo depois de 15 s sem dados; o WLED, que tambem aceita este protocolo, volta ao normal em 2,5 s.
use super::Canal;
use crate::barramento::texto_limpo;
use crate::sistema::utf16;
use crate::{ErroHw, Resultado};
use matiz_nucleo::{Estatistica, Ligacao};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::Communication::{GetCommState, PurgeComm, SetCommState, SetCommTimeouts, COMMTIMEOUTS, DCB, NOPARITY, ONESTOPBIT, PURGE_RXCLEAR, PURGE_TXCLEAR};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_ACCESS_DENIED, ERROR_BAD_COMMAND, ERROR_DEVICE_NOT_CONNECTED, ERROR_DEVICE_REMOVED, ERROR_FILE_NOT_FOUND, ERROR_GEN_FAILURE, ERROR_NO_SUCH_DEVICE, ERROR_OPERATION_ABORTED,
    ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{CreateFileW, ReadFile, WriteFile, OPEN_EXISTING};
use windows_sys::Win32::System::Registry::{RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ};

/// Menor que o prazo mais curto conhecido (2,5 s do WLED).
pub(super) const MANTER: Duration = Duration::from_secs(1);
/// Abrir a porta reinicia muitos Arduinos; o carregador deles leva de 1 a 2 s.
const ACORDAR: Duration = Duration::from_millis(2500);
/// Espera maxima de cada leitura.
const LEITURA_MS: u32 = 100;

/// Velocidade real: 8N1 gasta 10 bits por byte.
fn micros_por_quadro(velocidade: u32, leds: u16) -> u64 {
    (6 + u64::from(leds) * 3) * 10 * 1_000_000 / u64::from(velocidade.max(1))
}

/// Quadros por segundo que cabem na porta com 20% de folga, contando os 30 us por LED em que a placa repassa as cores
/// para a fita e nao consegue receber.
pub(super) fn fps_max(velocidade: u32, leds: u16) -> u8 {
    let quadro = micros_por_quadro(velocidade, leds) + u64::from(leds) * 30;
    (800_000 / quadro.max(1)).clamp(1, 60) as u8
}

pub(super) trait Porta: Send {
    fn escrever(&mut self, dados: &[u8]) -> Resultado<()>;
    /// Devolve o que chegou, ou 0 se nada chegar em um instante.
    fn ler(&mut self, destino: &mut [u8]) -> Resultado<usize>;
}

/// Abre (porta, velocidade, prazo de escrita em ms).
type Abrir = fn(&str, u32, u32) -> Resultado<Box<dyn Porta>>;

pub(super) struct Adalight<F = Abrir> {
    porta: String,
    velocidade: u32,
    leds: u16,
    acordar: Duration,
    abrir: F,
    aberta: Option<Box<dyn Porta>>,
    respondeu: bool,
}

impl Adalight {
    pub(super) fn novo(porta: &str, velocidade: u32, leds: u16) -> Self {
        Self::com(porta, velocidade, leds, ACORDAR, |p, v, e| PortaWindows::abrir(p, v, e).map(|p| Box::new(p) as Box<dyn Porta>))
    }
}

impl<F: FnMut(&str, u32, u32) -> Resultado<Box<dyn Porta>>> Adalight<F> {
    fn com(porta: &str, velocidade: u32, leds: u16, acordar: Duration, abrir: F) -> Self {
        Self { porta: porta.into(), velocidade, leds, acordar, abrir, aberta: None, respondeu: false }
    }
}

impl<F: FnMut(&str, u32, u32) -> Resultado<Box<dyn Porta>> + Send> Canal for Adalight<F> {
    fn abrir(&mut self) -> Resultado<()> {
        // Reabrir reiniciaria a placa sem necessidade; uma porta com defeito ja foi solta pelo erro de escrita.
        if self.aberta.is_some() {
            return Ok(());
        }
        let prazo_ms = 500 + 2 * micros_por_quadro(self.velocidade, self.leds) / 1000;
        let mut p = (self.abrir)(&self.porta, self.velocidade, prazo_ms as u32)?;
        self.respondeu = esperar_ada(p.as_mut(), self.acordar)?;
        self.aberta = Some(p);
        Ok(())
    }

    fn enviar(&mut self, rgb: &[u8]) -> Resultado<()> {
        let r = self.aberta.as_mut().ok_or(ErroHw::Desconectado)?.escrever(&quadro(rgb));
        if r.is_err() {
            self.aberta = None;
        }
        r
    }

    fn detalhes(&self) -> Vec<Estatistica> {
        let mut v = vec![Estatistica::nova("Porta", self.porta.clone()), Estatistica::nova("Velocidade", format!("{} bits/s", self.velocidade))];
        if self.aberta.is_some() {
            v.push(Estatistica::nova("Saudação da placa", if self.respondeu { "recebida" } else { "não recebida" }));
        }
        v
    }
}

/// A placa avisa "Ada\n" quando esta pronta. Nem todo programa faz isso, entao o silencio nao e erro.
fn esperar_ada(p: &mut dyn Porta, maximo: Duration) -> Resultado<bool> {
    let fim = Instant::now() + maximo;
    let mut ultimos = [0u8; 3];
    let mut b = [0; 64];
    while Instant::now() < fim {
        let n = p.ler(&mut b)?.min(b.len());
        for c in &b[..n] {
            ultimos = [ultimos[1], ultimos[2], *c];
            if &ultimos == b"Ada" {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn quadro(rgb: &[u8]) -> Vec<u8> {
    let [alto, baixo] = ((rgb.len() / 3).saturating_sub(1) as u16).to_be_bytes();
    let mut q = Vec::with_capacity(6 + rgb.len());
    q.extend(b"Ada");
    q.extend([alto, baixo, alto ^ baixo ^ 0x55]);
    q.extend(rgb);
    q
}

// ---------------------------------------------------------------- Windows

struct PortaWindows(OwnedHandle);

impl PortaWindows {
    fn abrir(porta: &str, velocidade: u32, prazo_escrita_ms: u32) -> Resultado<Self> {
        let caminho = utf16(&format!(r"\\.\{porta}"));
        // SAFETY: caminho terminado em zero; demais ponteiros opcionais nulos. Porta serial nao aceita compartilhamento.
        let h = unsafe { CreateFileW(caminho.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null(), OPEN_EXISTING, 0, null_mut()) };
        if h == INVALID_HANDLE_VALUE {
            return Err(ao_abrir(porta, ultimo_erro()));
        }
        // SAFETY: handle valido, recem-criado e de posse exclusiva.
        let p = Self(unsafe { OwnedHandle::from_raw_handle(h) });

        let mut dcb = DCB { DCBlength: size_of::<DCB>() as u32, ..Default::default() };
        // SAFETY: handle aberto e estrutura com o tamanho preenchido. Falha se o caminho nao for uma porta serial.
        let mut ok = unsafe { GetCommState(p.alca(), &mut dcb) } != 0;
        dcb.BaudRate = velocidade;
        dcb._bitfield = OPCOES_DCB;
        (dcb.ByteSize, dcb.Parity, dcb.StopBits) = (8, NOPARITY, ONESTOPBIT);
        // MAXDWORD nos dois primeiros: a leitura volta assim que houver algum byte, ou apos a constante.
        let tempos = COMMTIMEOUTS { ReadIntervalTimeout: u32::MAX, ReadTotalTimeoutMultiplier: u32::MAX, ReadTotalTimeoutConstant: LEITURA_MS, WriteTotalTimeoutMultiplier: 0, WriteTotalTimeoutConstant: prazo_escrita_ms };
        // SAFETY: handle aberto e estruturas validas.
        ok = ok && unsafe { SetCommState(p.alca(), &dcb) != 0 && SetCommTimeouts(p.alca(), &tempos) != 0 };
        if !ok {
            return Err(ErroHw::Falha(format!("a porta {porta} não aceitou a velocidade {velocidade}")));
        }
        // SAFETY: handle aberto.
        unsafe { PurgeComm(p.alca(), PURGE_RXCLEAR | PURGE_TXCLEAR) };
        Ok(p)
    }

    fn alca(&self) -> HANDLE {
        self.0.as_raw_handle()
    }
}

/// Bits do DCB: modo binario, DTR e RTS ligados (placas com USB proprio so respondem assim), sem controle de fluxo.
const OPCOES_DCB: u32 = 1 | 1 << 4 | 1 << 12;

impl Porta for PortaWindows {
    fn escrever(&mut self, dados: &[u8]) -> Resultado<()> {
        let mut n = 0;
        // SAFETY: handle aberto, buffer com o tamanho informado e chamada sincrona com prazo. O que a placa mandou
        // ("Ada" repetido) e descartado antes, para a fila de entrada nao encher.
        let ok = unsafe {
            PurgeComm(self.alca(), PURGE_RXCLEAR);
            WriteFile(self.alca(), dados.as_ptr(), dados.len() as u32, &mut n, null_mut()) != 0
        };
        if !ok {
            return Err(em_uso(ultimo_erro()));
        }
        if n as usize != dados.len() {
            return Err(ErroHw::Falha("a placa parou de aceitar dados pela porta serial".into()));
        }
        Ok(())
    }

    fn ler(&mut self, destino: &mut [u8]) -> Resultado<usize> {
        let mut n = 0;
        // SAFETY: handle aberto, buffer com o tamanho informado e chamada sincrona com prazo.
        if unsafe { ReadFile(self.alca(), destino.as_mut_ptr(), destino.len() as u32, &mut n, null_mut()) } == 0 {
            return Err(em_uso(ultimo_erro()));
        }
        Ok(n as usize)
    }
}

fn ultimo_erro() -> u32 {
    // SAFETY: sem parametros.
    unsafe { GetLastError() }
}

fn ao_abrir(porta: &str, erro: u32) -> ErroHw {
    match erro {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_NO_SUCH_DEVICE | ERROR_DEVICE_NOT_CONNECTED => ErroHw::Desconectado,
        // `Ocupado` nao leva texto e apareceria como "barramento ocupado", que nao ajuda quem ligou um Arduino.
        ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION => ErroHw::Falha(format!("a porta {porta} está em uso por outro programa; feche-o para o Matiz usar")),
        outro => ErroHw::Falha(format!("não foi possível abrir a porta {porta} (erro {outro})")),
    }
}

/// Com a porta ja aberta, estes codigos significam que o cabo saiu.
fn em_uso(erro: u32) -> ErroHw {
    match erro {
        ERROR_ACCESS_DENIED | ERROR_BAD_COMMAND | ERROR_DEVICE_NOT_CONNECTED | ERROR_DEVICE_REMOVED | ERROR_FILE_NOT_FOUND | ERROR_GEN_FAILURE | ERROR_NO_SUCH_DEVICE | ERROR_OPERATION_ABORTED => ErroHw::Desconectado,
        outro => ErroHw::Falha(format!("falha na porta serial (erro {outro})")),
    }
}

/// Portas que o Windows registrou em DEVICEMAP, em ordem numerica. Nao abre nenhuma.
pub fn portas_seriais() -> Vec<String> {
    ordenar(portas_do_registro())
}

/// So nomes que `Ligacao::valida` aceita, para a lista nunca oferecer o que o cadastro recusaria.
fn ordenar(nomes: Vec<String>) -> Vec<String> {
    let aceita = |p: &String| Ligacao::Serial { porta: p.clone(), velocidade: Ligacao::VELOCIDADES[0] }.valida().is_ok();
    let mut v: Vec<String> = nomes.into_iter().filter(aceita).collect();
    v.sort_by_key(|p| p[3..].parse::<u16>().unwrap_or(u16::MAX));
    v.dedup();
    v
}

fn portas_do_registro() -> Vec<String> {
    const MAXIMO: u32 = 256;
    let mut portas = Vec::new();
    let chave = utf16(r"HARDWARE\DEVICEMAP\SERIALCOMM");
    let mut k: HKEY = null_mut();
    // SAFETY: texto terminado em zero e ponteiro de saida valido. A chave so existe se houver alguma porta.
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, chave.as_ptr(), 0, KEY_READ, &mut k) } != 0 {
        return portas;
    }
    for i in 0..MAXIMO {
        let (mut nome, mut dados) = ([0u16; 256], [0u8; 64]);
        let (mut n_nome, mut n_dados, mut tipo) = (nome.len() as u32, dados.len() as u32, 0);
        // SAFETY: buffers com os tamanhos informados.
        let r = unsafe { RegEnumValueW(k, i, nome.as_mut_ptr(), &mut n_nome, null(), &mut tipo, dados.as_mut_ptr(), &mut n_dados) };
        match r {
            0 if tipo == REG_SZ => {
                let letras: Vec<u8> = dados[..(n_dados as usize).min(dados.len())].as_chunks::<2>().0.iter().map(|b| if b[1] == 0 { b[0] } else { b'?' }).collect();
                portas.push(texto_limpo(&letras, 16));
            }
            // Um valor grande demais ou de outro tipo nao e uma porta; os outros codigos indicam o fim.
            0 | 234 => {}
            _ => break,
        }
    }
    // SAFETY: chave aberta acima.
    unsafe { RegCloseKey(k) };
    portas
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Placa {
        escrito: Vec<Vec<u8>>,
        /// Cada item e uma leitura; vazio = silencio.
        fala: VecDeque<Vec<u8>>,
        erro: Option<ErroHw>,
        aberturas: Vec<(String, u32, u32)>,
        ao_abrir: Option<ErroHw>,
    }

    #[derive(Clone, Default)]
    struct Falsa(Arc<Mutex<Placa>>);

    impl Porta for Falsa {
        fn escrever(&mut self, dados: &[u8]) -> Resultado<()> {
            let mut p = self.0.lock().unwrap();
            if let Some(e) = &p.erro {
                return Err(e.clone());
            }
            p.escrito.push(dados.to_vec());
            Ok(())
        }

        fn ler(&mut self, destino: &mut [u8]) -> Resultado<usize> {
            let mut p = self.0.lock().unwrap();
            if let Some(e) = &p.erro {
                return Err(e.clone());
            }
            let Some(f) = p.fala.pop_front() else {
                drop(p);
                std::thread::sleep(Duration::from_millis(2));
                return Ok(0);
            };
            destino[..f.len()].copy_from_slice(&f);
            Ok(f.len())
        }
    }

    fn canal(f: &Falsa, leds: u16) -> impl Canal {
        let f = f.clone();
        Adalight::com("COM3", 115_200, leds, Duration::from_millis(60), move |p: &str, v, e| {
            let mut placa = f.0.lock().unwrap();
            placa.aberturas.push((p.into(), v, e));
            match &placa.ao_abrir {
                Some(e) => Err(e.clone()),
                None => Ok(Box::new(f.clone()) as Box<dyn Porta>),
            }
        })
    }

    #[test]
    fn quadro_tem_bytes_exatos() {
        assert_eq!(quadro(&[1, 2, 3, 4, 5, 6]), [b'A', b'd', b'a', 0, 1, 0x54, 1, 2, 3, 4, 5, 6]);
        assert_eq!(quadro(&[9, 8, 7])[..6], [b'A', b'd', b'a', 0, 0, 0x55]);
        let maior = quadro(&vec![0; 600 * 3]);
        assert_eq!((maior.len(), &maior[3..6]), (1806, &[2, 0x57, 2 ^ 0x57 ^ 0x55][..]));
    }

    #[test]
    fn espera_a_saudacao_mesmo_partida_e_com_lixo() {
        let f = Falsa::default();
        f.0.lock().unwrap().fala = [b"lixo\xFFA".to_vec(), b"d".to_vec(), vec![], b"a\n".to_vec()].into();
        let mut c = canal(&f, 2);
        c.abrir().unwrap();
        assert!(c.detalhes().contains(&Estatistica::nova("Saudação da placa", "recebida")));
        c.enviar(&[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(f.0.lock().unwrap().escrito, [quadro(&[1, 2, 3, 4, 5, 6])]);
        c.abrir().unwrap();
        assert_eq!(f.0.lock().unwrap().aberturas, [("COM3".to_string(), 115_200, 502)], "porta boa nao e reaberta");
    }

    #[test]
    fn placa_muda_ou_tagarela_nao_trava() {
        for fala in [vec![], vec![vec![b'x'; 64]; 100_000]] {
            let f = Falsa::default();
            f.0.lock().unwrap().fala = fala.into();
            let mut c = canal(&f, 1);
            let inicio = Instant::now();
            c.abrir().unwrap();
            assert!(inicio.elapsed() < Duration::from_secs(1));
            c.enviar(&[0; 3]).unwrap();
        }
    }

    #[test]
    fn cabo_solto_no_meio_solta_a_porta_e_reabre_depois() {
        let f = Falsa::default();
        let mut c = canal(&f, 1);
        assert_eq!(c.enviar(&[0; 3]), Err(ErroHw::Desconectado), "so `abrir` comeca a conversa");
        assert!(f.0.lock().unwrap().aberturas.is_empty());
        c.abrir().unwrap();
        f.0.lock().unwrap().erro = Some(ErroHw::Desconectado);
        assert_eq!(c.enviar(&[0; 3]), Err(ErroHw::Desconectado));
        assert_eq!(c.abrir(), Err(ErroHw::Desconectado), "caiu tambem durante a espera");
        f.0.lock().unwrap().erro = None;
        c.abrir().unwrap();
        c.enviar(&[0; 3]).unwrap();
        assert_eq!(f.0.lock().unwrap().aberturas.len(), 3);
    }

    #[test]
    fn erros_de_abertura_sao_claros() {
        assert_eq!(ao_abrir("COM3", ERROR_FILE_NOT_FOUND), ErroHw::Desconectado);
        let ErroHw::Falha(m) = ao_abrir("COM3", ERROR_ACCESS_DENIED) else { panic!() };
        assert!(m.contains("COM3 está em uso por outro programa"));
        assert_eq!(em_uso(ERROR_ACCESS_DENIED), ErroHw::Desconectado);
        assert!(matches!(em_uso(87), ErroHw::Falha(_)));
        let f = Falsa::default();
        f.0.lock().unwrap().ao_abrir = Some(ErroHw::Desconectado);
        assert_eq!(canal(&f, 1).abrir(), Err(ErroHw::Desconectado));
    }

    #[test]
    fn fps_cabe_na_porta() {
        assert_eq!(fps_max(115_200, 600), 4);
        assert_eq!(fps_max(115_200, 60), 44);
        assert_eq!(fps_max(1_000_000, 1), 60);
        for v in Ligacao::VELOCIDADES {
            for leds in 1..=600 {
                let fps = fps_max(v, leds);
                assert!(fps >= 1 && u64::from(fps) * micros_por_quadro(v, leds) < 900_000, "{v} {leds}");
            }
        }
    }

    #[test]
    fn lista_de_portas_em_ordem_numerica_e_sem_lixo() {
        let nomes = ["COM10", "COM3", "LPT1", "COM3", "com4", "COM0", "COM999", "", r"COM1\x", "COM1"].map(String::from).to_vec();
        assert_eq!(ordenar(nomes), ["COM1", "COM3", "COM10"]);
    }

    #[test]
    fn ler_o_registro_nao_falha() {
        assert!(portas_seriais().iter().all(|p| p.starts_with("COM")));
    }
}
