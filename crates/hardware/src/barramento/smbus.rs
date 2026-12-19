//! SMBus com travas. Escrever no endereco errado (SPD em 0x50-0x57, PMIC, sensores) inutiliza uma memoria, entao:
//!
//! 1. `trava` so deixa passar, celula por celula, as poucas transacoes que o protocolo ENE usa, e so na faixa ENE;
//! 2. `Smbus` so escreve em um endereco depois de reconhecer o chip por leitura, e so em registradores conhecidos;
//! 3. toda transacao composta segura o mutex que os programas de monitoramento e RGB compartilham.
//!
//! Formato das chamadas conferido em SmbusPIIX4.p e SmbusI801.p (PawnIO.Modules): `ioctl_smbus_xfer` recebe
//! `[endereco, leitura, comando, protocolo, dados...]`.
use super::Limite;
use crate::{sistema::utf16, ErroHw, Resultado};
use std::ffi::CStr;
use std::marker::PhantomData;
use std::ptr::null_mut;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::Security::{
    AddAccessAllowedAce, CreateWellKnownSid, InitializeAcl, InitializeSecurityDescriptor, SetSecurityDescriptorDacl, WinBuiltinAdministratorsSid, WinBuiltinUsersSid, WinLocalSystemSid, ACL, ACL_REVISION,
    SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
};
use windows_sys::Win32::System::Threading::{CreateMutexExW, OpenMutexW, ReleaseMutex, WaitForSingleObject, MUTEX_ALL_ACCESS, MUTEX_MODIFY_STATE, SYNCHRONIZATION_SYNCHRONIZE};

pub(super) const IDENTIDADE: &CStr = c"ioctl_identity";
const PORTA: &CStr = c"ioctl_piix4_port_sel";
const TRANSFERIR: &CStr = c"ioctl_smbus_xfer";

const BYTE: u64 = 1;
const BYTE_DADO: u64 = 2;
const PALAVRA: u64 = 3;
const BLOCO: u64 = 5;

/// Comandos SMBus do controlador ENE.
const CMD_SELECIONAR: u8 = 0x00;
const CMD_ESCREVER: u8 = 0x01;
const CMD_BLOCO: u8 = 0x03;
const CMD_LER: u8 = 0x81;

pub(super) const MAX_BLOCO: usize = 15;

/// Enderecos de fabrica que so sao lidos: 0x77 e onde ficam os pentes ainda sem endereco proprio.
pub(super) const SEM_ENDERECO: u8 = 0x77;

pub(super) trait Transporte: Send {
    /// Chama uma funcao do modulo e devolve quantas celulas de saida foram preenchidas.
    fn executar(&mut self, funcao: &CStr, entrada: &[u64], saida: &mut [u64]) -> Resultado<usize>;
}

fn faixa_ene(endereco: u64) -> bool {
    matches!(endereco, 0x70..=0x77 | 0x39..=0x3D)
}

/// Enderecos que podem ter um controlador ENE utilizavel, em ordem crescente.
pub(super) fn candidatos() -> impl Iterator<Item = u8> {
    (0x39..=0x3D).chain(0x70..SEM_ENDERECO)
}

/// Trava da camada mais baixa, aplicada as celulas cruas. So passa o que esta escrito aqui.
pub(super) fn trava(funcao: &CStr, entrada: &[u64]) -> Resultado<()> {
    const SELECIONAR: u64 = CMD_SELECIONAR as u64;
    const ESCREVER: u64 = CMD_ESCREVER as u64;
    const ESCREVER_BLOCO: u64 = CMD_BLOCO as u64;
    const LER: u64 = CMD_LER as u64;
    let pode = if funcao == IDENTIDADE {
        entrada.is_empty()
    } else if funcao == PORTA {
        matches!(entrada, [0..=4])
    } else if funcao == TRANSFERIR {
        match *entrada {
            [e, 1, 0, BYTE] => faixa_ene(e),
            [e, 1, LER | 0x90..=0xAF, BYTE_DADO] => faixa_ene(e),
            [e, 0, SELECIONAR, PALAVRA, 0..=0xFFFF] | [e, 0, ESCREVER, BYTE_DADO, 0..=0xFF] => faixa_ene(e) && e != SEM_ENDERECO as u64,
            [e, 0, ESCREVER_BLOCO, BLOCO, dados, _, 0, 0, 0] => faixa_ene(e) && e != SEM_ENDERECO as u64 && (1..=MAX_BLOCO as u64).contains(&(dados & 0xFF)),
            _ => false,
        }
    } else {
        false
    };
    if pode {
        Ok(())
    } else {
        Err(ErroHw::Recusado("transação SMBus fora da lista permitida".into()))
    }
}

/// Versao do protocolo ENE, que define onde ficam as cores.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Versao {
    V1,
    V2,
}

impl Versao {
    /// Inicio das cores diretas, inicio das cores de efeito e tamanho de cada area em bytes.
    fn areas(self) -> (u16, u16, u16) {
        match self {
            Self::V1 => (0x8000, 0x8010, 15),
            Self::V2 => (0x8100, 0x8160, 30),
        }
    }

    pub(super) fn diretas(self) -> u16 {
        self.areas().0
    }

    pub(super) fn efeito(self) -> u16 {
        self.areas().1
    }

    pub(super) fn max_leds(self) -> u8 {
        (self.areas().2 / 3) as u8
    }

    fn permite_bloco(self, registrador: u16, n: usize) -> bool {
        let (d, e, tamanho) = self.areas();
        [d, e].iter().any(|i| registrador >= *i && registrador as usize + n <= (*i + tamanho) as usize)
    }
}

pub(super) const REG_DIRETO: u16 = 0x8020;
pub(super) const REG_MODO: u16 = 0x8021;
pub(super) const REG_APLICAR_CORES: u16 = 0x802F;
pub(super) const REG_APLICAR: u16 = 0x80A0;
const REG_NOME: u16 = 0x1000;
const REG_FABRICANTE: u16 = 0x1030;
const REG_TABELA: u16 = 0x1C00;
const SALVAR: u8 = 0xAA;

/// Modelos de controlador de RAM conhecidos.
const MODELOS: [(&str, Versao); 8] = [
    ("LED-0116", Versao::V1),
    ("AUMA0-E8K4-0101", Versao::V1),
    ("DIMM_LED-0102", Versao::V1),
    ("DIMM_LED-0103", Versao::V1),
    ("AUDA0-E6K5-0101", Versao::V2),
    ("AUMA0-E6K5-0104", Versao::V2),
    ("AUMA0-E6K5-0105", Versao::V2),
    ("AUMA0-E6K5-0106", Versao::V2),
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Chip {
    pub modelo: &'static str,
    pub versao: Versao,
    pub leds: u8,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Identidade {
    Vazio,
    /// Responde, mas nao tem a assinatura ENE.
    Outro,
    /// Assinatura ENE com modelo fora da lista ou dados estranhos; nao sera usado.
    Desconhecido(String),
    Ene(Chip),
}

/// O que ja foi provado por leitura sobre um endereco.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Nivel {
    Nenhum,
    /// Assinatura ENE conferida: pode selecionar registrador para ler.
    Assinatura,
    /// Modelo conhecido: pode escrever cores e modo.
    Completo(Versao),
}

struct Estado {
    transporte: Box<dyn Transporte>,
    niveis: [Nivel; 128],
}

pub(super) struct Smbus {
    estado: Mutex<Estado>,
    exclusao: MutexNomeado,
    com_portas: bool,
    gravacoes: &'static Limite,
}

impl Smbus {
    const ESPERA: Duration = Duration::from_millis(250);

    pub(super) fn novo(transporte: Box<dyn Transporte>, com_portas: bool, exclusao: MutexNomeado, gravacoes: &'static Limite) -> Self {
        Self { estado: Mutex::new(Estado { transporte, niveis: [Nivel::Nenhum; 128] }), exclusao, com_portas, gravacoes }
    }

    /// Executa `f` como uma unidade: mutex global, porta 0 selecionada e porta anterior devolvida no fim.
    fn unidade<T>(&self, f: impl FnOnce(&mut Estado) -> Resultado<T>) -> Resultado<T> {
        let _vez = self.exclusao.adquirir(Self::ESPERA)?;
        let mut e = self.estado.lock().unwrap_or_else(PoisonError::into_inner);
        let anterior = if self.com_portas { e.porta(0)? } else { 0 };
        let r = f(&mut e);
        // A porta e compartilhada por todos os programas, entao volta ao que estava.
        if matches!(anterior, 1..=4) {
            e.porta(anterior)?;
        }
        r
    }

    /// Reconhece o chip so com leituras, e com isso libera (ou volta a bloquear) as escritas neste endereco.
    pub(super) fn identificar(&self, endereco: u8) -> Resultado<Identidade> {
        self.definir_nivel(endereco, Nivel::Nenhum)?;
        if !self.responde(endereco)? {
            return Ok(Identidade::Vazio);
        }
        if !self.assinatura(endereco)? {
            return Ok(Identidade::Outro);
        }
        self.definir_nivel(endereco, Nivel::Assinatura)?;
        let r = self.reconhecer(endereco);
        let nivel = match &r {
            Ok(Identidade::Ene(chip)) => Nivel::Completo(chip.versao),
            _ => Nivel::Nenhum,
        };
        self.definir_nivel(endereco, nivel)?;
        r
    }

    fn definir_nivel(&self, endereco: u8, nivel: Nivel) -> Resultado<()> {
        let mut e = self.estado.lock().unwrap_or_else(PoisonError::into_inner);
        *e.niveis.get_mut(endereco as usize).ok_or(ErroHw::Recusado("endereço SMBus inválido".into()))? = nivel;
        Ok(())
    }

    /// Sonda sem escrever: "receber byte" e, se falhar, leitura do primeiro registrador da assinatura.
    pub(super) fn responde(&self, endereco: u8) -> Resultado<bool> {
        self.unidade(|e| match e.ler(endereco, 0, BYTE) {
            Ok(_) => Ok(true),
            Err(ErroHw::Desconectado | ErroHw::Falha(_)) => match e.ler(endereco, 0xA0, BYTE_DADO) {
                Ok(_) => Ok(true),
                Err(ErroHw::Desconectado) => Ok(false),
                Err(outro) => Err(outro),
            },
            Err(outro) => Err(outro),
        })
    }

    /// Todo controlador ENE devolve uma sequencia fixa em 0x90-0x9F ou em 0xA0-0xAF. Exige os 16 valores.
    fn assinatura(&self, endereco: u8) -> Resultado<bool> {
        for _ in 0..2 {
            for (base, primeiro) in [(0x90, 0x10), (0xA0, 0x00)] {
                let confere = self.unidade(|e| {
                    for i in 0..16 {
                        if e.ler(endereco, base + i, BYTE_DADO)? != primeiro + i {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                })?;
                if confere {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn reconhecer(&self, endereco: u8) -> Resultado<Identidade> {
        let mut nome = String::new();
        // As leituras indiretas podem falhar de vez em quando, entao o nome tem mais de uma chance.
        let achado = (0..3).find_map(|_| match self.ler_texto(endereco, REG_NOME, 16) {
            Ok(t) => {
                nome = t;
                MODELOS.iter().find(|(m, _)| *m == nome).map(Ok)
            }
            Err(e) => Some(Err(e)),
        });
        let Some(achado) = achado else { return Ok(Identidade::Desconhecido(nome)) };
        let (modelo, versao) = *achado?;
        if self.ler_texto(endereco, REG_FABRICANTE, 21)?.to_ascii_lowercase().contains("micron") {
            return Ok(Identidade::Desconhecido("Micron".into()));
        }
        let mut anterior = None;
        for _ in 0..6 {
            let leds = self.ler_registrador(endereco, REG_TABELA + 2)?.max(self.ler_registrador(endereco, REG_TABELA + 3)?);
            if anterior == Some(leds) && (1..=versao.max_leds()).contains(&leds) {
                return Ok(Identidade::Ene(Chip { modelo, versao, leds }));
            }
            anterior = Some(leds);
        }
        Ok(Identidade::Desconhecido(format!("{modelo} com quantidade de LEDs inesperada")))
    }

    fn ler_texto(&self, endereco: u8, registrador: u16, n: u16) -> Resultado<String> {
        let bytes = (0..n).map(|i| self.ler_registrador(endereco, registrador + i)).collect::<Resultado<Vec<u8>>>()?;
        let visiveis: Vec<u8> = bytes.into_iter().filter(|b| *b != 0).collect();
        Ok(super::texto_limpo(&visiveis, n as usize))
    }

    pub(super) fn ler_registrador(&self, endereco: u8, registrador: u16) -> Resultado<u8> {
        self.unidade(|e| {
            e.selecionar(endereco, registrador)?;
            e.ler(endereco, CMD_LER, BYTE_DADO)
        })
    }

    /// Escreve cores (diretas ou de efeito), no maximo `MAX_BLOCO` bytes.
    pub(super) fn escrever_cores(&self, endereco: u8, registrador: u16, dados: &[u8]) -> Resultado<()> {
        if dados.is_empty() || dados.len() > MAX_BLOCO {
            return Err(ErroHw::Recusado("bloco de cores com tamanho inválido".into()));
        }
        self.unidade(|e| {
            if !e.versao(endereco)?.permite_bloco(registrador, dados.len()) {
                return Err(ErroHw::Recusado("bloco fora da área de cores".into()));
            }
            e.selecionar(endereco, registrador)?;
            let mut celulas = [endereco as u64, 0, CMD_BLOCO as u64, BLOCO, dados.len() as u64, 0, 0, 0, 0];
            for (i, b) in dados.iter().enumerate() {
                celulas[4 + (i + 1) / 8] |= (*b as u64) << ((i + 1) % 8 * 8);
            }
            e.chamar(TRANSFERIR, &celulas, &mut [])
        })
    }

    /// Escreve um registrador de controle. So aceita pares conhecidos; gravar no chip tem funcao propria.
    pub(super) fn escrever_controle(&self, endereco: u8, registrador: u16, valor: u8) -> Resultado<()> {
        if !matches!((registrador, valor), (REG_DIRETO, 0 | 1) | (REG_MODO, 1) | (REG_APLICAR_CORES, 1) | (REG_APLICAR, 1)) {
            return Err(ErroHw::Recusado("registrador ENE fora da lista permitida".into()));
        }
        self.escrever_registrador(endereco, registrador, valor)
    }

    pub(super) fn pode_gravar(&self, endereco: u8) -> Resultado<()> {
        self.gravacoes.conferir(endereco as u32)
    }

    /// Grava a configuracao atual na memoria permanente do controlador. Unico caminho que escreve 0xAA.
    pub(super) fn gravar_permanente(&self, endereco: u8) -> Resultado<()> {
        self.gravacoes.reservar(endereco as u32)?;
        self.escrever_registrador(endereco, REG_APLICAR, SALVAR)
    }

    fn escrever_registrador(&self, endereco: u8, registrador: u16, valor: u8) -> Resultado<()> {
        self.unidade(|e| {
            e.versao(endereco)?;
            e.selecionar(endereco, registrador)?;
            e.chamar(TRANSFERIR, &[endereco as u64, 0, CMD_ESCREVER as u64, BYTE_DADO, valor as u64], &mut [])
        })
    }
}

impl Estado {
    fn chamar(&mut self, funcao: &CStr, entrada: &[u64], saida: &mut [u64]) -> Resultado<()> {
        trava(funcao, entrada)?;
        let lidas = self.transporte.executar(funcao, entrada, saida)?;
        if lidas < saida.len() {
            return Err(ErroHw::Falha("o SMBus devolveu menos dados que o esperado".into()));
        }
        Ok(())
    }

    /// Seleciona a porta e devolve a anterior.
    fn porta(&mut self, porta: u64) -> Resultado<u64> {
        let mut anterior = [0];
        self.chamar(PORTA, &[porta], &mut anterior)?;
        Ok(anterior[0])
    }

    fn ler(&mut self, endereco: u8, comando: u8, protocolo: u64) -> Resultado<u8> {
        let mut dado = [0];
        self.chamar(TRANSFERIR, &[endereco as u64, 1, comando as u64, protocolo], &mut dado)?;
        Ok(dado[0] as u8)
    }

    fn nivel(&self, endereco: u8) -> Nivel {
        self.niveis.get(endereco as usize).copied().unwrap_or(Nivel::Nenhum)
    }

    fn versao(&self, endereco: u8) -> Resultado<Versao> {
        match self.nivel(endereco) {
            Nivel::Completo(v) => Ok(v),
            _ => Err(ErroHw::Recusado("controlador de memória não reconhecido".into())),
        }
    }

    /// Escolher o registrador ja e uma escrita no barramento, por isso exige a assinatura conferida.
    fn selecionar(&mut self, endereco: u8, registrador: u16) -> Resultado<()> {
        if self.nivel(endereco) == Nivel::Nenhum {
            return Err(ErroHw::Recusado("controlador de memória não reconhecido".into()));
        }
        // O chip espera o byte alto primeiro, e o SMBus envia o baixo primeiro.
        self.chamar(TRANSFERIR, &[endereco as u64, 0, CMD_SELECIONAR as u64, PALAVRA, registrador.swap_bytes() as u64], &mut [])
    }
}

/// Mutex do Windows compartilhado com outros programas (SignalRGB, HWiNFO, OpenRGB, MSI Center).
pub(super) struct MutexNomeado(HANDLE);

// SAFETY: handles de mutex podem ser usados por qualquer thread; a posse e conferida pelo Windows.
unsafe impl Send for MutexNomeado {}
// SAFETY: idem.
unsafe impl Sync for MutexNomeado {}

/// Posse do mutex. Nao pode mudar de thread, porque so a thread dona consegue devolver.
pub(super) struct Vez<'a>(&'a MutexNomeado, PhantomData<*const ()>);

impl Drop for Vez<'_> {
    fn drop(&mut self) {
        // SAFETY: esta thread possui o mutex.
        unsafe { ReleaseMutex(self.0 .0) };
    }
}

impl Drop for MutexNomeado {
    fn drop(&mut self) {
        // SAFETY: handle valido, fechado so aqui.
        unsafe { CloseHandle(self.0) };
    }
}

impl MutexNomeado {
    pub(super) const SMBUS: &'static str = r"Global\Access_SMBUS.HTP.Method";

    /// Cria o mutex, ou abre o que ja existir. Sem ele nao ha acesso ao barramento.
    pub(super) fn abrir(nome: &str) -> Resultado<Self> {
        let nome = utf16(nome);
        let h = criar_mutex(&nome)?;
        if !h.is_null() {
            return Ok(Self(h));
        }
        // Outro programa pode ter criado com permissoes mais restritas; sincronizar basta.
        // SAFETY: nome terminado em zero.
        let h = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, nome.as_ptr()) };
        if h.is_null() {
            Err(ErroHw::Falha("não foi possível abrir o mutex do SMBus".into()))
        } else {
            Ok(Self(h))
        }
    }

    pub(super) fn adquirir(&self, espera: Duration) -> Resultado<Vez<'_>> {
        // SAFETY: handle valido.
        match unsafe { WaitForSingleObject(self.0, espera.as_millis() as u32) } {
            // Abandonado: o dono anterior morreu, e a posse agora e nossa.
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Vez(self, PhantomData)),
            WAIT_TIMEOUT => Err(ErroHw::Ocupado),
            _ => Err(ErroHw::Falha("falha ao esperar o mutex do SMBus".into())),
        }
    }
}

/// CreateMutexExW com SYSTEM e administradores no controle total e usuarios podendo sincronizar.
fn criar_mutex(nome: &[u16]) -> Resultado<HANDLE> {
    let uso = SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE;
    let acessos = [(WinLocalSystemSid, MUTEX_ALL_ACCESS), (WinBuiltinAdministratorsSid, MUTEX_ALL_ACCESS), (WinBuiltinUsersSid, uso)];
    // ACL e SIDs exigem alinhamento de 4 bytes.
    let mut acl = [0u32; 64];
    let mut sd = SECURITY_DESCRIPTOR::default();
    let p_acl = acl.as_mut_ptr().cast::<ACL>();
    let p_sd = (&raw mut sd).cast();
    // SAFETY: todos os buffers vivem ate o fim da funcao e os tamanhos informados sao os reais.
    unsafe {
        let mut ok = InitializeAcl(p_acl, size_of_val(&acl) as u32, ACL_REVISION) != 0;
        for (tipo, acesso) in acessos {
            let mut sid = [0u32; 17];
            let mut n = size_of_val(&sid) as u32;
            ok = ok && CreateWellKnownSid(tipo, null_mut(), sid.as_mut_ptr().cast(), &mut n) != 0 && AddAccessAllowedAce(p_acl, ACL_REVISION, acesso, sid.as_mut_ptr().cast()) != 0;
        }
        // Revisao 1 e a unica que existe (SECURITY_DESCRIPTOR_REVISION).
        ok = ok && InitializeSecurityDescriptor(p_sd, 1) != 0 && SetSecurityDescriptorDacl(p_sd, 1, p_acl, 0) != 0;
        if !ok {
            return Err(ErroHw::Falha("não foi possível preparar o mutex do SMBus".into()));
        }
        let atributos = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: p_sd, bInheritHandle: 0 };
        Ok(CreateMutexExW(&atributos, nome.as_ptr(), 0, uso))
    }
}

/// Barramento falso com controladores ENE de registradores indiretos.
#[cfg(test)]
pub(super) mod falso {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    #[derive(Default)]
    pub struct ChipFalso {
        pub registradores: BTreeMap<u16, u8>,
        pub ponteiro: u16,
        /// Inicio da assinatura (0x90 ou 0xA0); zero = nao e ENE.
        pub assinatura: u8,
        pub gravacoes: u32,
        pub aplicacoes: u32,
    }

    #[derive(Default)]
    pub struct Mundo {
        pub chips: BTreeMap<u8, ChipFalso>,
        /// Todas as transacoes que chegaram ao barramento.
        pub trafego: Vec<Vec<u64>>,
        pub porta: u64,
        pub falhar: Option<ErroHw>,
        /// Registrador que devolve sempre este valor, para simular escrita que nao pegou.
        pub travado: Option<(u16, u8)>,
    }

    impl Mundo {
        pub fn escritas(&self) -> Vec<&Vec<u64>> {
            self.trafego.iter().filter(|t| t[1] == 0).collect()
        }
    }

    #[derive(Clone, Default)]
    pub struct Barramento(pub Arc<Mutex<Mundo>>);

    impl ChipFalso {
        pub fn ene(nome: &str, leds: u8) -> Self {
            let mut c = Self { assinatura: 0x90, ..Self::default() };
            c.registradores.extend(nome.bytes().enumerate().map(|(i, b)| (REG_NOME + i as u16, b)));
            c.registradores.insert(REG_TABELA + 2, leds);
            c.registradores.insert(0x8021, 5);
            c
        }
    }

    impl Transporte for Barramento {
        fn executar(&mut self, funcao: &CStr, entrada: &[u64], saida: &mut [u64]) -> Resultado<usize> {
            let mut m = self.0.lock().unwrap();
            if funcao == PORTA {
                assert_eq!((entrada.len(), saida.len()), (1, 1));
                saida[0] = std::mem::replace(&mut m.porta, entrada[0]);
                return Ok(1);
            }
            assert_eq!(funcao, TRANSFERIR);
            let e = entrada[0] as u8;
            assert!(entrada[0] < 0x80 && faixa_ene(entrada[0]), "transacao em endereco proibido 0x{:X}", entrada[0]);
            assert_eq!(m.porta, 0, "transacao fora da porta 0");
            if let Some(erro) = &m.falhar {
                return Err(erro.clone());
            }
            let travado = m.travado;
            m.trafego.push(entrada.to_vec());
            let c = m.chips.get_mut(&e).ok_or(ErroHw::Desconectado)?;
            match (entrada[1], entrada[2] as u8, entrada[3]) {
                (1, 0, BYTE) => saida[0] = 0,
                (1, CMD_LER, BYTE_DADO) => {
                    saida[0] = match travado {
                        Some((r, v)) if r == c.ponteiro => v as u64,
                        _ => c.registradores.get(&c.ponteiro).copied().unwrap_or(0) as u64,
                    }
                }
                (1, cmd, BYTE_DADO) => {
                    let i = cmd & 0x0F;
                    saida[0] = if c.assinatura == cmd & 0xF0 { (if c.assinatura == 0x90 { 0x10 } else { 0 } + i) as u64 } else { 0xFF };
                }
                (0, CMD_SELECIONAR, PALAVRA) => c.ponteiro = (entrada[4] as u16).swap_bytes(),
                (0, CMD_ESCREVER, BYTE_DADO) => {
                    let v = entrada[4] as u8;
                    c.registradores.insert(c.ponteiro, v);
                    c.gravacoes += (c.ponteiro == REG_APLICAR && v == SALVAR) as u32;
                    c.aplicacoes += (c.ponteiro == REG_APLICAR_CORES) as u32;
                }
                (0, CMD_BLOCO, BLOCO) => {
                    assert_eq!(entrada.len(), 9);
                    let bytes: Vec<u8> = entrada[4..].iter().flat_map(|c| c.to_le_bytes()).collect();
                    for i in 0..bytes[0] as u16 {
                        c.registradores.insert(c.ponteiro + i, bytes[1 + i as usize]);
                    }
                }
                outro => panic!("transacao inesperada {outro:?}"),
            }
            Ok(saida.len())
        }
    }

    pub fn nome_mutex() -> String {
        static N: AtomicU32 = AtomicU32::new(0);
        format!(r"Local\Matiz.Teste.{}.{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))
    }

    pub fn smbus(b: &Barramento) -> Smbus {
        Smbus::novo(Box::new(b.clone()), true, MutexNomeado::abrir(&nome_mutex()).unwrap(), Box::leak(Box::new(Limite::novo())))
    }

    /// Os dois pentes do PC de referencia.
    pub fn dois_pentes() -> Barramento {
        let b = Barramento::default();
        for e in [0x71, 0x73] {
            b.0.lock().unwrap().chips.insert(e, ChipFalso::ene("AUDA0-E6K5-0101", 8));
        }
        b
    }
}

#[cfg(test)]
mod testes {
    use super::falso::*;
    use super::*;

    fn proibido(e: u64) -> bool {
        !matches!(e, 0x70..=0x76 | 0x39..=0x3D)
    }

    #[test]
    fn trava_so_escreve_na_faixa_ene() {
        let mut aceitas = 0;
        for e in (0..0x200).chain([0x1_0000_0071, u64::MAX, 0x71 << 8]) {
            for leitura in [0, 1, 2, u64::MAX] {
                for comando in [0, 1, 2, 3, 0x80, 0x81, 0x8F, 0x90, 0xA0, 0xAF, 0xB0, 0xFF, 0x100, 0x101] {
                    for (protocolo, extra) in (0..=9).flat_map(|p| (0..=6).map(move |x| (p, x))) {
                        let mut c = vec![e, leitura, comando, protocolo];
                        c.extend(&[1, 1, 0, 0, 0, 0][..extra]);
                        if trava(TRANSFERIR, &c).is_ok() {
                            aceitas += 1;
                            assert!(faixa_ene(e));
                            assert!(leitura == 1 || !proibido(e), "escrita aceita em 0x{e:X}");
                            assert_ne!(protocolo, 0, "write quick nunca");
                        }
                    }
                }
            }
        }
        assert!(aceitas > 0);
    }

    #[test]
    fn trava_confere_formato_exato() {
        let ok = |c: &[u64]| trava(TRANSFERIR, c).is_ok();
        assert!(ok(&[0x71, 0, 0, 3, 0x0081]) && !ok(&[0x71, 0, 0, 3]) && !ok(&[0x71, 0, 0, 3, 0x10000]));
        assert!(ok(&[0x71, 0, 1, 2, 0xFF]) && !ok(&[0x71, 0, 1, 2, 0x100]) && !ok(&[0x71, 0, 2, 2, 1]));
        assert!(ok(&[0x71, 0, 3, 5, 15, 0, 0, 0, 0]) && !ok(&[0x71, 0, 3, 5, 16, 0, 0, 0, 0]) && !ok(&[0x71, 0, 3, 5, 0, 0, 0, 0, 0]));
        assert!(ok(&[0x77, 1, 0, 1]) && !ok(&[0x77, 0, 0, 3, 1]), "0x77 so leitura");
        assert!(trava(PORTA, &[0]).is_ok() && trava(PORTA, &[5]).is_err() && trava(PORTA, &[u64::MAX]).is_err());
        assert!(trava(c"ioctl_clock_freq", &[1]).is_err() && trava(c"ioctl_set_sleep_mode", &[1]).is_err());
    }

    #[test]
    fn nenhuma_funcao_publica_escreve_fora_da_faixa() {
        // O transporte falso entra em panico se qualquer transacao sair da faixa ENE.
        let b = Barramento::default();
        for e in 0..0x80 {
            b.0.lock().unwrap().chips.insert(e, ChipFalso::ene("AUDA0-E6K5-0101", 8));
        }
        let s = smbus(&b);
        for e in 0..=0xFF {
            let _ = s.identificar(e);
            let permitido = !proibido(e as u64);
            assert_eq!(s.escrever_cores(e, 0x8100, &[1, 2, 3]).is_ok(), permitido, "0x{e:X}");
            assert_eq!(s.escrever_controle(e, REG_DIRETO, 1).is_ok(), permitido);
            assert_eq!(s.gravar_permanente(e).is_ok(), permitido);
            assert_eq!(s.ler_registrador(e, 0x8020).is_ok(), permitido);
        }
        let m = b.0.lock().unwrap();
        assert!(m.escritas().iter().all(|t| !proibido(t[0])));
    }

    #[test]
    fn sem_identificacao_nao_escreve() {
        let b = dois_pentes();
        let s = smbus(&b);
        for r in [s.escrever_cores(0x71, 0x8100, &[0; 3]), s.escrever_controle(0x71, REG_DIRETO, 1), s.gravar_permanente(0x71), s.ler_registrador(0x71, 0x1000).map(|_| ())] {
            assert!(matches!(r, Err(ErroHw::Recusado(_))), "{r:?}");
        }
        assert!(b.0.lock().unwrap().trafego.is_empty());
    }

    #[test]
    fn identifica_e_bloqueia_de_novo_quando_o_chip_muda() {
        let b = dois_pentes();
        let s = smbus(&b);
        assert_eq!(s.identificar(0x71), Ok(Identidade::Ene(Chip { modelo: "AUDA0-E6K5-0101", versao: Versao::V2, leds: 8 })));
        assert_eq!(s.identificar(0x70), Ok(Identidade::Vazio));
        s.escrever_controle(0x71, REG_DIRETO, 1).unwrap();
        b.0.lock().unwrap().chips.get_mut(&0x71).unwrap().assinatura = 0;
        assert_eq!(s.identificar(0x71), Ok(Identidade::Outro));
        assert!(matches!(s.escrever_controle(0x71, REG_DIRETO, 1), Err(ErroHw::Recusado(_))));
    }

    #[test]
    fn chip_sem_assinatura_nao_recebe_nenhuma_escrita() {
        let b = Barramento::default();
        let mut quase = ChipFalso::ene("AUDA0-E6K5-0101", 8);
        quase.assinatura = 0;
        b.0.lock().unwrap().chips.insert(0x72, quase);
        assert_eq!(smbus(&b).identificar(0x72), Ok(Identidade::Outro));
        assert!(b.0.lock().unwrap().escritas().is_empty());
    }

    #[test]
    fn recusa_micron_modelo_estranho_e_leds_invalidos() {
        let b = Barramento::default();
        let mut micron = ChipFalso::ene("AUDA0-E6K5-0101", 8);
        micron.registradores.extend(b"Micron".iter().enumerate().map(|(i, c)| (REG_FABRICANTE + i as u16, *c)));
        {
            let mut m = b.0.lock().unwrap();
            m.chips.insert(0x70, micron);
            m.chips.insert(0x71, ChipFalso::ene("OUTRO-CHIP", 8));
            m.chips.insert(0x72, ChipFalso::ene("AUDA0-E6K5-0101", 200));
            m.chips.insert(0x73, ChipFalso::ene("AUMA0-E8K4-0101", 6));
        }
        let s = smbus(&b);
        for e in 0x70..=0x73 {
            assert!(matches!(s.identificar(e), Ok(Identidade::Desconhecido(_))), "0x{e:X}");
            assert!(s.escrever_controle(e, REG_DIRETO, 1).is_err());
        }
    }

    #[test]
    fn registradores_de_dados_sao_limitados() {
        let b = dois_pentes();
        let s = smbus(&b);
        s.identificar(0x71).unwrap();
        for (r, v) in [(0x80F8, 0), (0x80F9, 0x70), (REG_APLICAR, SALVAR), (REG_MODO, 2), (REG_DIRETO, 2), (0x8100, 1)] {
            assert!(matches!(s.escrever_controle(0x71, r, v), Err(ErroHw::Recusado(_))), "0x{r:X}={v}");
        }
        for (r, n) in [(0x80FF, 3), (0x8110, 15), (0x8170, 15), (0x8000, 3), (0x1000, 3), (0x80F8, 2), (0x8100, 16), (0x8100, 0)] {
            assert!(s.escrever_cores(0x71, r, &vec![0; n]).is_err(), "0x{r:X}+{n}");
        }
        assert!(s.escrever_cores(0x71, 0x810F, &[0; 15]).is_ok() && s.escrever_cores(0x71, 0x8160, &[0; 15]).is_ok());
    }

    #[test]
    fn empacota_bloco_e_troca_bytes_do_registrador() {
        let b = dois_pentes();
        let s = smbus(&b);
        s.identificar(0x71).unwrap();
        b.0.lock().unwrap().trafego.clear();
        s.escrever_cores(0x71, 0x8100, &[1, 2, 3, 4, 5, 6, 7, 8, 9]).unwrap();
        let m = b.0.lock().unwrap();
        assert_eq!(m.trafego[0], [0x71, 0, 0, 3, 0x0081]);
        assert_eq!(m.trafego[1], [0x71, 0, 3, 5, 0x0706_0504_0302_0109, 0x0908, 0, 0, 0]);
    }

    #[test]
    fn devolve_a_porta_que_estava_selecionada() {
        let b = dois_pentes();
        b.0.lock().unwrap().porta = 3;
        let s = smbus(&b);
        assert!(s.responde(0x71).unwrap());
        assert_eq!(b.0.lock().unwrap().porta, 3);
    }

    #[test]
    fn mutex_ocupado_abandonado_e_reaberto() {
        let nome = nome_mutex();
        let a = MutexNomeado::abrir(&nome).unwrap();
        let b = MutexNomeado::abrir(&nome).unwrap();
        let curta = Duration::from_millis(20);
        {
            let _vez = a.adquirir(curta).unwrap();
            std::thread::scope(|t| t.spawn(|| assert!(matches!(b.adquirir(curta), Err(ErroHw::Ocupado)))).join().unwrap());
        }
        // Thread termina sem devolver: o Windows marca o mutex como abandonado.
        std::thread::scope(|t| t.spawn(|| std::mem::forget(b.adquirir(curta).unwrap())).join().unwrap());
        assert!(a.adquirir(curta).is_ok());
    }

    #[test]
    fn barramento_ocupado_nao_gera_trafego() {
        let b = dois_pentes();
        let nome = nome_mutex();
        let s = Smbus::novo(Box::new(b.clone()), true, MutexNomeado::abrir(&nome).unwrap(), Box::leak(Box::new(Limite::novo())));
        let outro = MutexNomeado::abrir(&nome).unwrap();
        let _vez = outro.adquirir(Duration::ZERO).unwrap();
        std::thread::scope(|t| t.spawn(|| assert_eq!(s.responde(0x71), Err(ErroHw::Ocupado))).join().unwrap());
        assert!(b.0.lock().unwrap().trafego.is_empty());
    }
}
