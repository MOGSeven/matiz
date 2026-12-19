//! Procura, confere e instala versoes novas. Este servico e SYSTEM e vai executar um arquivo baixado, entao cada etapa
//! desconfia da anterior: assinatura antes de interpretar, so versao maior, tamanho e resumo conferidos no mesmo handle
//! que impede a troca do arquivo, e a tentativa anotada em disco antes de executar.
use crate::armazem::{gravar_atomico, ler_limitado};
use crate::assinatura;
use crate::cofre::{self, Cofre};
use crate::rede::{baixar, Endereco, ErroRede, Limites, Transporte, WinHttp};
use crate::registro::anotar;
use crate::win::{pasta_do_sistema, trancar, utf16, utf16_do_caminho, Alca};
use matiz_nucleo::atualizacao::{self, de_hex, em_hex, Atualizacao, Manifesto, ModoAtualizacao, Versao, CHAVE_PUBLICA, MAX_MANIFESTO};
use serde_json::{json, Value};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Seek, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
use windows_sys::Win32::System::Threading::{CreateProcessW, GetExitCodeProcess, WaitForSingleObject, CREATE_DEFAULT_ERROR_MODE, CREATE_NO_WINDOW, PROCESS_INFORMATION, STARTUPINFOW};

/// Anotacao da ultima tentativa, em `dados`.
const ANOTACAO: &str = "atualizacao.json";
const PRAZO_MANIFESTO: Duration = Duration::from_secs(30);
const PRAZO_INSTALADOR: Duration = Duration::from_secs(30 * 60);
const EM_JOGO: &str = "Feche o jogo antes de atualizar: as luzes e o Matiz param por alguns segundos.";

#[derive(Clone, Copy)]
pub struct Ritmo {
    /// Depois de iniciar ou acordar, para nao disputar o boot e a rede subir.
    pub primeira: Duration,
    /// Novas tentativas quando a rede falha; a ultima se repete.
    pub repetir: &'static [Duration],
    pub normal: Duration,
    /// Entre buscas pedidas pelo usuario.
    pub manual: Duration,
    /// Em jogo, confere de novo depois disto.
    pub em_jogo: Duration,
    pub instalar: Duration,
    /// Entre mudancas do progresso.
    pub progresso: Duration,
}

impl Default for Ritmo {
    fn default() -> Self {
        const M: u64 = 60;
        const REPETIR: &[Duration] = &[Duration::from_secs(M), Duration::from_secs(2 * M), Duration::from_secs(5 * M), Duration::from_secs(15 * M), Duration::from_secs(60 * M)];
        let s = Duration::from_secs;
        Self { primeira: s(20), repetir: REPETIR, normal: s(60 * M), manual: s(30), em_jogo: s(M), instalar: s(5 * M), progresso: Duration::from_millis(200) }
    }
}

/// O instalador em execucao.
pub trait Processo {
    /// Codigo de saida, se terminou dentro do prazo.
    fn esperar(&self, prazo: Duration) -> Option<u32>;
}

/// Executa o instalador ja conferido. Trocavel nos testes: nenhum deles executa nada.
pub trait Executor: Send + Sync {
    fn executar(&self, instalador: &Path, sessao: u32) -> io::Result<Box<dyn Processo>>;
}

pub struct Ambiente {
    pub dados: PathBuf,
    pub atual: Versao,
    pub chave: [u8; 64],
    pub permissoes: String,
    pub ritmo: Ritmo,
    /// Alem do download e da copia: o instalador ainda abre os arquivos novos ao lado dos antigos.
    pub folga_de_disco: u64,
    pub rede: Arc<dyn Transporte>,
    /// `None` = este processo nao tem como instalar (modo console).
    pub executor: Option<Arc<dyn Executor>>,
    pub em_jogo: Box<dyn Fn() -> bool + Send + Sync>,
}

impl Ambiente {
    pub fn real(dados: PathBuf, como_servico: bool, em_jogo: Box<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self {
            dados,
            atual: Versao::atual(),
            // Chave ilegivel vira zeros, que nunca conferem assinatura nenhuma.
            chave: de_hex(CHAVE_PUBLICA.trim()).unwrap_or([0; 64]),
            permissoes: cofre::PERMISSOES.into(),
            ritmo: Ritmo::default(),
            folga_de_disco: 100 * 1024 * 1024,
            rede: Arc::new(WinHttp),
            executor: como_servico.then(|| Arc::new(Windows) as Arc<dyn Executor>),
            em_jogo,
        }
    }
}

struct Estado {
    publico: Atualizacao,
    /// Publicacao conferida e maior que a versao atual.
    manifesto: Option<Manifesto>,
    /// Versao que ja falhou ao instalar, com o motivo: so o usuario manda tentar de novo.
    falhou: Option<(Versao, String)>,
    modo: ModoAtualizacao,
    suspenso: bool,
    encerrar: bool,
    procurar: bool,
    /// Sessao do usuario que pediu a instalacao.
    instalar: Option<u32>,
    /// Depois de acordar, da tempo de a rede voltar.
    instalar_apos: Option<Instant>,
    ultima: Option<Instant>,
    proxima: Instant,
    falhas_de_rede: usize,
}

pub struct Atualizador {
    amb: Option<Ambiente>,
    est: Mutex<Estado>,
    sinal: Condvar,
}

/// Falha de uma instalacao. `lembrar`: repetir sozinho daria no mesmo.
struct Falha {
    texto: String,
    lembrar: bool,
}

fn falha(texto: impl Into<String>, lembrar: bool) -> Falha {
    Falha { texto: texto.into(), lembrar }
}

enum Fim {
    Falhou(Falha),
    /// O servico esta parando, provavelmente pelo proprio instalador.
    Saindo,
    /// Um jogo abriu no meio: nada foi executado.
    Adiada,
    /// O PC dormiu antes de executar: recomeca quando ele acordar.
    Dormiu,
}

impl Atualizador {
    fn com(amb: Option<Ambiente>, modo: ModoAtualizacao, publico: Atualizacao) -> Arc<Self> {
        let primeira = amb.as_ref().map_or(Duration::ZERO, |a| a.ritmo.primeira);
        Arc::new(Self {
            est: Mutex::new(Estado {
                publico,
                manifesto: None,
                falhou: None,
                modo,
                suspenso: false,
                encerrar: false,
                procurar: false,
                instalar: None,
                instalar_apos: None,
                ultima: None,
                proxima: Instant::now() + primeira,
                falhas_de_rede: 0,
            }),
            amb,
            sinal: Condvar::new(),
        })
    }

    pub fn iniciar(amb: Ambiente, modo: ModoAtualizacao) -> io::Result<Arc<Self>> {
        let a = Self::novo(amb, modo);
        let eu = a.clone();
        std::thread::Builder::new().name("atualizacao".into()).stack_size(512 * 1024).spawn(move || eu.laco())?;
        Ok(a)
    }

    fn novo(amb: Ambiente, modo: ModoAtualizacao) -> Arc<Self> {
        let falhou = conferir_tentativa(&amb);
        let a = Self::com(Some(amb), modo, Atualizacao::default());
        trancar(&a.est).falhou = falhou;
        a
    }

    /// Modo simulado: nenhuma rede, nenhum arquivo, e o estado que se quiser ver na interface.
    pub fn de_exemplo(publico: Atualizacao) -> Arc<Self> {
        Self::com(None, ModoAtualizacao::Desligado, publico)
    }

    pub fn estado(&self) -> Atualizacao {
        trancar(&self.est).publico.clone()
    }

    fn mudar(&self, f: impl FnOnce(&mut Estado)) {
        f(&mut trancar(&self.est));
        self.sinal.notify_all();
    }

    pub fn definir_modo(&self, modo: ModoAtualizacao) {
        self.mudar(|e| {
            if std::mem::replace(&mut e.modo, modo) == ModoAtualizacao::Desligado && modo != ModoAtualizacao::Desligado {
                e.proxima = Instant::now();
            }
        });
    }

    pub fn suspender(&self) {
        self.mudar(|e| e.suspenso = true);
    }

    pub fn retomar(&self) {
        let Some(amb) = &self.amb else { return };
        self.mudar(|e| {
            e.suspenso = false;
            let agora = Instant::now();
            e.instalar_apos = Some(agora + amb.ritmo.primeira);
            if e.ultima.is_none_or(|u| agora.saturating_duration_since(u) >= amb.ritmo.normal) {
                e.proxima = agora + amb.ritmo.primeira;
            }
        });
    }

    pub fn encerrar(&self) {
        self.mudar(|e| e.encerrar = true);
    }

    /// Pedido do usuario. Logo depois de outra busca, vale o que ja se sabe.
    pub fn pedir_busca(&self) -> Result<(), String> {
        let Some(amb) = &self.amb else { return Ok(()) };
        self.mudar(|e| {
            let ocupado = matches!(e.publico, Atualizacao::Procurando | Atualizacao::Baixando { .. } | Atualizacao::Instalando { .. });
            if !ocupado && e.ultima.is_none_or(|u| u.elapsed() >= amb.ritmo.manual) {
                e.procurar = true;
                e.publico = Atualizacao::Procurando;
            }
        });
        Ok(())
    }

    /// Repetir o pedido com uma instalacao em andamento nao comeca outra.
    pub fn pedir_instalacao(&self, sessao: Option<u32>) -> Result<(), String> {
        let Some(amb) = &self.amb else { return Err("O modo simulado não instala nada.".into()) };
        if amb.executor.is_none() {
            return Err("Só o Matiz instalado como serviço pode se atualizar.".into());
        }
        if (amb.em_jogo)() {
            return Err(EM_JOGO.into());
        }
        let mut e = trancar(&self.est);
        if e.instalar.is_some() || matches!(e.publico, Atualizacao::Baixando { .. } | Atualizacao::Instalando { .. }) {
            return Ok(());
        }
        let m = e.manifesto.as_ref().ok_or("Nenhuma versão nova para instalar. Procure atualizações antes.")?;
        e.publico = Atualizacao::Baixando { versao: m.versao.clone(), recebidos: 0, total: m.tamanho };
        e.instalar = Some(sessao.unwrap_or_else(sessao_do_monitor));
        e.instalar_apos = None;
        drop(e);
        self.sinal.notify_all();
        Ok(())
    }

    // ---- thread ----

    fn laco(&self) {
        let Some(amb) = &self.amb else { return };
        let _ = cofre::limpar(&amb.dados);
        loop {
            let (instalar, manual) = {
                let mut e = trancar(&self.est);
                loop {
                    if e.encerrar {
                        return;
                    }
                    let agora = Instant::now();
                    let prazo = if e.instalar.is_some() {
                        // Uma busca no meio de uma instalacao adiada pelo sono so atrapalharia.
                        (!e.suspenso).then(|| e.instalar_apos.unwrap_or(agora))
                    } else if std::mem::take(&mut e.procurar) {
                        break;
                    } else {
                        (e.modo != ModoAtualizacao::Desligado && !e.suspenso).then_some(e.proxima)
                    };
                    e = match prazo {
                        Some(p) if agora >= p => break,
                        Some(p) => self.sinal.wait_timeout(e, p - agora).unwrap_or_else(PoisonError::into_inner).0,
                        None => self.sinal.wait(e).unwrap_or_else(PoisonError::into_inner),
                    };
                }
                (e.instalar, e.publico == Atualizacao::Procurando)
            };
            let r = catch_unwind(AssertUnwindSafe(|| match instalar {
                Some(sessao) => self.instalar(amb, sessao),
                None if !manual && (amb.em_jogo)() => trancar(&self.est).proxima = Instant::now() + amb.ritmo.em_jogo,
                None => self.procurar(amb),
            }));
            if r.is_err() {
                anotar("atualização: falha interna");
                let mut e = trancar(&self.est);
                let versao = instalar.and(e.manifesto.as_ref()).map(|m| m.versao.clone());
                if let Some(v) = versao.as_deref().and_then(Versao::ler) {
                    e.falhou = Some((v, "Falha interna ao atualizar.".into()));
                }
                (e.instalar, e.publico) = (None, Atualizacao::Falhou { texto: "Falha interna ao atualizar.".into(), versao });
                e.proxima = Instant::now() + amb.ritmo.normal;
            }
        }
    }

    fn parando(&self) -> bool {
        trancar(&self.est).encerrar
    }

    fn parando_ou_dormindo(&self) -> bool {
        let e = trancar(&self.est);
        e.encerrar || e.suspenso
    }

    /// Roda na mesma thread de `instalar`: a limpeza daqui nunca encontra um download em andamento.
    fn procurar(&self, amb: &Ambiente) {
        let manual = trancar(&self.est).publico == Atualizacao::Procurando;
        // Restos de uma instalacao anterior que ainda estava rodando na partida.
        let _ = cofre::limpar(&amb.dados);
        let mut bytes = Vec::new();
        let limites = Limites { tamanho: MAX_MANIFESTO as u64, prazo: PRAZO_MANIFESTO };
        let r = baixar(&*amb.rede, Endereco::Manifesto, limites, &|| self.parando(), &mut |b| {
            bytes.extend_from_slice(b);
            Ok(())
        });

        let mut e = trancar(&self.est);
        let agora = Instant::now();
        e.ultima = Some(agora);
        let mut sem_rede = false;
        let achado = match r {
            Ok(_) => atualizacao::ler(&bytes, |dados, a| assinatura::verificar(&amb.chave, dados, a)).map(Some).map_err(String::from),
            Err(ErroRede::NaoEncontrado) => Ok(None),
            Err(ErroRede::Interrompido) => return,
            Err(ErroRede::Indisponivel(m)) => {
                sem_rede = true;
                Err(format!("Não foi possível procurar atualizações: {m}."))
            }
            Err(ErroRede::Recusado(m) | ErroRede::Gravacao(m)) => Err(format!("A resposta do servidor de atualizações não foi aceita: {m}.")),
        };
        e.proxima = agora
            + if sem_rede {
                let i = e.falhas_de_rede.min(amb.ritmo.repetir.len().saturating_sub(1));
                amb.ritmo.repetir.get(i).copied().unwrap_or(amb.ritmo.normal)
            } else {
                variar(amb.ritmo.normal)
            };
        e.falhas_de_rede = if sem_rede { e.falhas_de_rede + 1 } else { 0 };

        match achado {
            Ok(m) => {
                // Igual ou menor: em dia. Uma publicacao antiga, mesmo assinada, nunca faz voltar de versao.
                e.manifesto = m.filter(|m| m.versao().is_some_and(|v| v > amb.atual));
                let nova = self.em_repouso(&e);
                if e.publico != nova {
                    if let Atualizacao::Disponivel { versao, .. } = &nova {
                        anotar(format!("atualização: versão {versao} disponível"));
                    }
                    e.publico = nova;
                }
            }
            Err(texto) => {
                anotar(format!("atualização: {texto}"));
                // Sem rede, uma busca automatica nao incomoda. O que ja se sabia continua valendo.
                if e.manifesto.is_some() {
                    e.publico = self.em_repouso(&e);
                } else if manual || !sem_rede {
                    e.publico = Atualizacao::Falhou { texto, versao: None };
                }
            }
        }
    }

    /// O que mostrar quando nada esta acontecendo.
    fn em_repouso(&self, e: &Estado) -> Atualizacao {
        match &e.manifesto {
            None => Atualizacao::EmDia,
            Some(m) => match &e.falhou {
                Some((v, texto)) if m.versao() == Some(*v) => Atualizacao::Falhou { texto: texto.clone(), versao: Some(m.versao.clone()) },
                _ => Atualizacao::Disponivel { versao: m.versao.clone(), novidades: m.novidades.clone() },
            },
        }
    }

    fn instalar(&self, amb: &Ambiente, sessao: u32) {
        let (manifesto, ja_falhou) = {
            let e = trancar(&self.est);
            (e.manifesto.clone(), e.falhou.as_ref().map(|(v, _)| *v))
        };
        let Some((m, v)) = manifesto.and_then(|m| m.versao().map(|v| (m, v))) else {
            trancar(&self.est).instalar = None;
            return;
        };
        anotar(format!("atualização: baixando a versão {v}"));
        let fim = self.tentar(amb, &m, v, sessao, ja_falhou == Some(v)).unwrap_or_else(Fim::Falhou);
        let mut e = trancar(&self.est);
        if let Fim::Dormiu = fim {
            e.publico = Atualizacao::Baixando { versao: m.versao, recebidos: 0, total: m.tamanho };
            drop(e);
            let _ = cofre::limpar(&amb.dados);
            return;
        }
        e.instalar = None;
        match fim {
            Fim::Saindo | Fim::Dormiu => return,
            Fim::Adiada => e.publico = self.em_repouso(&e),
            Fim::Falhou(f) => {
                anotar(format!("atualização para {v}: {}", f.texto));
                // Uma queda de rede nao apaga o fato de esta versao ja ter falhado antes.
                if f.lembrar {
                    e.falhou = Some((v, f.texto.clone()));
                }
                e.publico = Atualizacao::Falhou { texto: f.texto, versao: Some(m.versao) };
            }
        }
        drop(e);
        let _ = cofre::limpar(&amb.dados);
    }

    /// `ja_falhou`: esta versao ja tinha falhado antes, e essa lembranca em disco nao pode ser apagada aqui.
    fn tentar(&self, amb: &Ambiente, m: &Manifesto, v: Versao, sessao: u32, ja_falhou: bool) -> Result<Fim, Falha> {
        let disco = |o_que: &str, e: io::Error| falha(format!("{o_que}: {e}"), true);
        let (Some(executor), Some(resumo)) = (&amb.executor, de_hex::<32>(&m.sha256)) else { return Err(falha("A publicação está incompleta.", true)) };
        if v <= amb.atual {
            return Err(falha("A versão publicada não é mais nova que a instalada.", true));
        }
        let cofre = Cofre::abrir(&amb.dados, &amb.permissoes).map_err(|e| disco("Não foi possível preparar uma pasta segura para a atualização", e))?;
        let precisa = m.tamanho.saturating_mul(2).saturating_add(amb.folga_de_disco);
        if cofre.livre().is_some_and(|l| l < precisa) {
            return Err(falha(format!("Falta espaço no disco: libere pelo menos {} MB e tente de novo.", precisa.div_ceil(1024 * 1024)), false));
        }

        let nome = format!("InstalarMatiz-{v}-{:016x}.exe", RandomState::new().hash_one(Instant::now()));
        let (caminho, mut arquivo) = cofre.criar(&nome).map_err(|e| disco("Não foi possível guardar a atualização", e))?;
        let (mut recebidos, mut mostrado) = (0u64, Instant::now());
        let limites = Limites { tamanho: m.tamanho, prazo: PRAZO_INSTALADOR };
        let r = baixar(&*amb.rede, Endereco::Instalador(v), limites, &|| self.parando_ou_dormindo(), &mut |b| {
            arquivo.write_all(b)?;
            recebidos += b.len() as u64;
            if mostrado.elapsed() >= amb.ritmo.progresso {
                mostrado = Instant::now();
                trancar(&self.est).publico = Atualizacao::Baixando { versao: m.versao.clone(), recebidos, total: m.tamanho };
            }
            Ok(())
        });
        match r {
            Ok(_) => (),
            Err(ErroRede::Interrompido) => return Ok(if self.parando() { Fim::Saindo } else { Fim::Dormiu }),
            // A rede cai junto com o sono, as vezes antes do aviso ser visto aqui.
            Err(ErroRede::Indisponivel(_)) if self.parando_ou_dormindo() => return Ok(if self.parando() { Fim::Saindo } else { Fim::Dormiu }),
            Err(ErroRede::NaoEncontrado) => return Err(falha("O arquivo da nova versão ainda não está disponível. Tente mais tarde.", false)),
            Err(ErroRede::Indisponivel(t)) => return Err(falha(format!("O download não terminou: {t}."), false)),
            Err(ErroRede::Gravacao(t)) => return Err(falha(format!("Não foi possível guardar a atualização no disco: {t}."), false)),
            Err(ErroRede::Recusado(t)) => return Err(falha(format!("O arquivo publicado não foi aceito: {t}."), true)),
        }
        arquivo.sync_all().map_err(|e| disco("Não foi possível guardar a atualização", e))?;
        drop(arquivo);

        // Daqui ate o processo iniciar, `travado` impede qualquer troca: o que se confere e o que se executa.
        let mut travado = cofre.travar(&caminho).map_err(|e| disco("Não foi possível conferir a atualização", e))?;
        conferir_arquivo(&mut travado, m.tamanho, &resumo)?;
        if (amb.em_jogo)() {
            return Ok(Fim::Adiada);
        }
        if self.parando_ou_dormindo() {
            return Ok(if self.parando() { Fim::Saindo } else { Fim::Dormiu });
        }
        // Antes de executar: se o instalador parar este servico e falhar, a proxima partida sabe que nao deve insistir.
        anotar_tentativa(&amb.dados, v).map_err(|e| disco("Não foi possível registrar a atualização, então ela não foi iniciada", e))?;
        trancar(&self.est).publico = Atualizacao::Instalando { versao: m.versao.clone() };
        anotar(format!("atualização: instalando a versão {v}"));
        // Nada foi tocado: a proxima partida nao pode contar isto como uma tentativa que deu errado.
        let desfazer = || {
            if !ja_falhou {
                let _ = std::fs::remove_file(amb.dados.join(ANOTACAO));
            }
        };
        let processo = executor.executar(&caminho, sessao).map_err(|e| {
            desfazer();
            disco("O instalador não pôde ser iniciado", e)
        })?;
        drop(travado);

        let limite = Instant::now() + amb.ritmo.instalar;
        let mut terminou = false;
        loop {
            if self.parando() {
                return Ok(Fim::Saindo);
            }
            let resta = limite.saturating_duration_since(Instant::now());
            if resta.is_zero() {
                return Err(falha("O instalador não concluiu a atualização. O Matiz continua na versão anterior.", true));
            }
            let passo = resta.min(Duration::from_millis(250));
            if terminou {
                // Saiu dizendo que deu certo: falta so o Windows parar este servico.
                std::thread::sleep(passo);
                continue;
            }
            match processo.esperar(passo) {
                Some(0) => terminou = true,
                Some(c) => {
                    if (2..=7).contains(&c) {
                        desfazer();
                    }
                    return Err(match c {
                        5 => falha("Outro instalador do Matiz está aberto. Feche-o e tente de novo.", false),
                        8 => falha("A atualização falhou e parte do Matiz pode não ter voltado ao normal. Baixe o instalador no site e instale por cima.", true),
                        _ => falha(format!("O instalador não conseguiu atualizar (código {c}). O Matiz continua na versão anterior."), true),
                    });
                }
                None => (),
            }
        }
    }
}

/// Tamanho e SHA-256 lidos do disco, pelo handle que impede a troca.
fn conferir_arquivo(f: &mut std::fs::File, tamanho: u64, resumo: &[u8; 32]) -> Result<(), Falha> {
    const RUIM: &str = "O arquivo baixado não confere com o publicado e foi descartado.";
    let erro = |e: io::Error| falha(format!("Não foi possível conferir a atualização: {e}"), true);
    if f.metadata().map_err(erro)?.len() != tamanho {
        return Err(falha(RUIM, true));
    }
    f.rewind().map_err(erro)?;
    let lido = assinatura::sha256(f.take(tamanho + 1)).map_err(erro)?;
    if lido != *resumo {
        anotar(format!("atualização: resumo {} em vez de {}", em_hex(&lido), em_hex(resumo)));
        return Err(falha(RUIM, true));
    }
    Ok(())
}

fn anotar_tentativa(dados: &Path, v: Versao) -> io::Result<()> {
    gravar_atomico(&dados.join(ANOTACAO), json!({ "tentativa": v.to_string() }).to_string().as_bytes())
}

/// Na partida: se a versao tentada e maior que esta, o instalador nao conseguiu troca-la. Se ja e esta, deu certo.
fn conferir_tentativa(amb: &Ambiente) -> Option<(Versao, String)> {
    let p = amb.dados.join(ANOTACAO);
    let v: Value = serde_json::from_slice(&ler_limitado(&p).ok()?).unwrap_or_default();
    match v["tentativa"].as_str().and_then(Versao::ler) {
        Some(v) if v > amb.atual => {
            anotar(format!("atualização: a versão {v} não foi instalada; continua a {}", amb.atual));
            Some((v, format!("A última tentativa de instalar a versão {v} não deu certo. O Matiz continua na {}.", amb.atual)))
        }
        _ => {
            let _ = std::fs::remove_file(&p);
            None
        }
    }
}

/// 10% para mais ou para menos, para os PCs nao perguntarem todos na mesma hora.
fn variar(d: Duration) -> Duration {
    let sorte = RandomState::new().hash_one(Instant::now()) % 1001;
    d.mul_f64(0.9 + 0.2 * sorte as f64 / 1000.0)
}

/// Sessao de quem esta no monitor, quando o pipe nao soube dizer de quem veio o pedido.
fn sessao_do_monitor() -> u32 {
    // SAFETY: sem parametros. 0xFFFFFFFF = ninguem conectado.
    match unsafe { WTSGetActiveConsoleSessionId() } {
        u32::MAX => 0,
        s => s,
    }
}

// ---------------------------------------------------------------- Windows

struct Windows;

/// Linha de comando do instalador. Os dois valores sao nossos: um caminho gerado aqui e um numero.
fn linha_de_comando(instalador: &Path, sessao: u32) -> String {
    format!("\"{}\" --atualizar --sessao {sessao}", instalador.display())
}

impl Executor for Windows {
    fn executar(&self, instalador: &Path, sessao: u32) -> io::Result<Box<dyn Processo>> {
        let (app, mut linha, pasta) = (utf16_do_caminho(instalador), utf16(&linha_de_comando(instalador, sessao)), utf16_do_caminho(&pasta_do_sistema()?));
        let inicio = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut p = PROCESS_INFORMATION::default();
        // SAFETY: textos terminados em zero e vivos; caminho absoluto, entao o Windows nao procura em outras pastas. Sem
        // herdar handles e sem job: o processo continua quando este servico parar.
        if unsafe { CreateProcessW(app.as_ptr(), linha.as_mut_ptr(), null(), null(), 0, CREATE_NO_WINDOW | CREATE_DEFAULT_ERROR_MODE, null(), pasta.as_ptr(), &inicio, &mut p) } == 0 {
            return Err(io::Error::last_os_error());
        }
        drop(Alca::nova(p.hThread));
        Ok(Box::new(EmExecucao(Alca::nova(p.hProcess))))
    }
}

struct EmExecucao(Alca);

impl Processo for EmExecucao {
    fn esperar(&self, prazo: Duration) -> Option<u32> {
        let mut codigo = 0;
        // SAFETY: handle do processo valido enquanto `self` existir.
        unsafe { (WaitForSingleObject(self.0.valor(), crate::win::milissegundos(Some(prazo))) == WAIT_OBJECT_0 && GetExitCodeProcess(self.0.valor(), &mut codigo) != 0).then_some(codigo) }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::assinatura::Chave;
    use crate::cofre::testes::permissoes;
    use crate::rede::testes::{corpo, Pedacos};
    use crate::rede::RespostaHttp;
    use crate::win::testes::Pasta;
    use std::fs;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use windows_sys::Win32::Security::Cryptography::{BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair, BCryptSignHash, BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE};

    /// Par de chaves so deste teste.
    struct Par(Chave, [u8; 64]);

    impl Par {
        fn novo() -> Self {
            let (mut h, mut blob, mut n) = (null_mut(), [0u8; 72], 0);
            // SAFETY: chaves descartaveis; saidas locais do tamanho certo.
            unsafe {
                assert_eq!(BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut h, 256, 0), 0);
                assert_eq!(BCryptFinalizeKeyPair(h, 0), 0);
                assert_eq!(BCryptExportKey(h, null_mut(), BCRYPT_ECCPUBLIC_BLOB, blob.as_mut_ptr(), 72, &mut n, 0), 0);
            }
            Self(Chave(h), blob[8..].try_into().unwrap())
        }

        fn assinar(&self, dados: &[u8]) -> [u8; 64] {
            let (r, mut a, mut n) = (assinatura::sha256(dados).unwrap(), [0u8; 64], 0);
            // SAFETY: tamanhos informados.
            assert_eq!(unsafe { BCryptSignHash(self.0 .0, null(), r.as_ptr(), 32, a.as_mut_ptr(), 64, &mut n, 0) }, 0);
            a
        }
    }

    const INSTALADOR: &[u8] = &[0xA5; 200_000];
    const REPETIR: &[Duration] = &[Duration::from_millis(40), Duration::from_millis(400)];
    type Arquivo = Box<dyn Fn() -> RespostaHttp + Send>;

    /// O "GitHub" do teste.
    struct Rede {
        manifesto: Mutex<Result<Vec<u8>, u16>>,
        instalador: Mutex<Arquivo>,
        buscas: AtomicU32,
        downloads: AtomicU32,
        fora_do_ar: AtomicBool,
    }

    impl Transporte for Rede {
        fn pedir(&self, servidor: &str, caminho: &str) -> Result<RespostaHttp, String> {
            assert_eq!(servidor, "github.com");
            let instalador = caminho.ends_with("/InstalarMatiz.exe");
            if instalador { &self.downloads } else { &self.buscas }.fetch_add(1, Ordering::SeqCst);
            if self.fora_do_ar.load(Ordering::SeqCst) {
                return Err("sem conexão com a internet".into());
            }
            if instalador {
                return Ok((self.instalador.lock().unwrap())());
            }
            Ok(match &*self.manifesto.lock().unwrap() {
                Ok(b) => corpo(200, b),
                Err(s) => corpo(*s, b"nada"),
            })
        }
    }

    #[derive(Clone, Copy)]
    enum Saida {
        Rodando,
        Codigo(u32),
        NaoInicia,
    }

    /// Nunca executa nada: tenta trocar o arquivo, le o conteudo e conta.
    struct Contador {
        vezes: AtomicU32,
        sessao: AtomicU32,
        saida: Mutex<Saida>,
        visto: Mutex<Vec<u8>>,
    }

    impl Executor for Contador {
        fn executar(&self, instalador: &Path, sessao: u32) -> io::Result<Box<dyn Processo>> {
            self.sessao.store(sessao, Ordering::SeqCst);
            assert!(instalador.is_absolute());
            sem_troca(instalador);
            *self.visto.lock().unwrap() = fs::read(instalador)?;
            // Por ultimo: quem espera pela contagem ja pode olhar o resto.
            self.vezes.fetch_add(1, Ordering::SeqCst);
            match *self.saida.lock().unwrap() {
                Saida::NaoInicia => Err(io::ErrorKind::PermissionDenied.into()),
                s => Ok(Box::new(Falso(s))),
            }
        }
    }

    /// Escrever, apagar ou renomear o arquivo e renomear a pasta: tudo tem de falhar.
    fn sem_troca(arquivo: &Path) {
        assert!(fs::write(arquivo, b"mal").is_err() && fs::remove_file(arquivo).is_err() && fs::rename(arquivo, arquivo.with_extension("bak")).is_err());
        let pasta = arquivo.parent().unwrap();
        assert!(fs::rename(pasta, pasta.with_extension("bak")).is_err());
    }

    struct Falso(Saida);

    impl Processo for Falso {
        fn esperar(&self, prazo: Duration) -> Option<u32> {
            match self.0 {
                Saida::Codigo(c) => Some(c),
                _ => {
                    std::thread::sleep(prazo);
                    None
                }
            }
        }
    }

    struct Cena {
        pasta: Pasta,
        par: Par,
        rede: Arc<Rede>,
        exe: Arc<Contador>,
        jogo: Arc<AtomicBool>,
        ritmo: Ritmo,
        folga: u64,
    }

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    impl Cena {
        fn nova(nome: &str) -> Self {
            let rede = Rede { manifesto: Mutex::new(Err(404)), instalador: Mutex::new(Box::new(|| corpo(200, INSTALADOR))), buscas: AtomicU32::new(0), downloads: AtomicU32::new(0), fora_do_ar: AtomicBool::new(false) };
            let exe = Contador { vezes: AtomicU32::new(0), sessao: AtomicU32::new(0), saida: Mutex::new(Saida::Codigo(1)), visto: Mutex::default() };
            let ritmo = Ritmo { primeira: ms(60), repetir: REPETIR, normal: Duration::from_secs(60), manual: ms(150), em_jogo: ms(50), instalar: ms(300), progresso: ms(0) };
            let c = Self { pasta: Pasta::nova(nome), par: Par::novo(), rede: Arc::new(rede), exe: Arc::new(exe), jogo: Arc::default(), ritmo, folga: 0 };
            c.publicar("1.5.0");
            c
        }
        fn texto(&self, m: &Manifesto) -> Vec<u8> {
            atualizacao::escrever(m, |b| Ok(self.par.assinar(b))).unwrap().into()
        }
        fn publicar(&self, versao: &str) {
            *self.rede.manifesto.lock().unwrap() = Ok(self.texto(&manifesto(versao, INSTALADOR)));
        }
        fn ambiente(&self, atual: Versao) -> Ambiente {
            let jogo = self.jogo.clone();
            Ambiente {
                dados: self.pasta.0.clone(),
                atual,
                chave: self.par.1,
                permissoes: permissoes(),
                ritmo: self.ritmo,
                folga_de_disco: self.folga,
                rede: self.rede.clone(),
                executor: Some(self.exe.clone()),
                em_jogo: Box::new(move || jogo.load(Ordering::SeqCst)),
            }
        }
        /// Como um servico recem-iniciado que ja procurou, mas sem thread: cada etapa e chamada na ordem do teste.
        fn procurado(&self) -> Arc<Atualizador> {
            let a = Atualizador::novo(self.ambiente(Versao(1, 4, 0)), ModoAtualizacao::Automatico);
            procurar(&a);
            a
        }
        /// Com a thread de verdade e tempo de sobra para o instalador.
        fn rodando(&self, atual: Versao, modo: ModoAtualizacao) -> Arc<Atualizador> {
            Atualizador::iniciar(Ambiente { ritmo: Ritmo { instalar: Duration::from_secs(60), ..self.ritmo }, ..self.ambiente(atual) }, modo).unwrap()
        }
        fn vezes(&self) -> u32 {
            self.exe.vezes.load(Ordering::SeqCst)
        }
        fn downloads(&self) -> u32 {
            self.rede.downloads.load(Ordering::SeqCst)
        }
        fn buscas(&self) -> u32 {
            self.rede.buscas.load(Ordering::SeqCst)
        }
        fn sobras(&self) -> usize {
            fs::read_dir(self.pasta.0.join("atualizacao")).map(|d| d.count()).unwrap_or(0)
        }
        fn anotada(&self) -> bool {
            self.pasta.0.join(ANOTACAO).is_file()
        }
        fn sair_com(&self, s: Saida) {
            *self.exe.saida.lock().unwrap() = s;
        }
        fn entregar(&self, f: impl Fn() -> RespostaHttp + Send + 'static) {
            *self.rede.instalador.lock().unwrap() = Box::new(f);
        }
    }

    fn manifesto(versao: &str, instalador: &[u8]) -> Manifesto {
        Manifesto { versao: versao.into(), tamanho: instalador.len() as u64, sha256: em_hex(&assinatura::sha256(instalador).unwrap()), novidades: vec!["Nova".into()] }
    }

    fn procurar(a: &Atualizador) {
        a.procurar(a.amb.as_ref().unwrap());
    }

    /// Pede como a interface e roda a instalacao nesta thread.
    fn instalar(a: &Atualizador) {
        a.pedir_instalacao(Some(3)).unwrap();
        a.instalar(a.amb.as_ref().unwrap(), 3);
    }

    fn falhou(a: &Atualizador) -> (String, Option<String>) {
        match a.estado() {
            Atualizacao::Falhou { texto, versao } => (texto, versao),
            e => panic!("{e:?}"),
        }
    }

    fn lento(pedaco: usize, espera: u64) -> impl Fn() -> RespostaHttp + Send {
        move || RespostaHttp { tamanho: None, corpo: Box::new(Pedacos { dados: INSTALADOR.into(), de: 0, pedaco, cai: false, espera: ms(espera) }), ..corpo(200, b"") }
    }

    #[track_caller]
    fn ate(o_que: &str, f: impl Fn() -> bool) {
        let limite = Instant::now() + Duration::from_secs(5);
        while !f() {
            assert!(Instant::now() < limite, "nao aconteceu: {o_que}");
            std::thread::sleep(ms(3));
        }
    }

    fn disponivel(v: &str) -> Atualizacao {
        Atualizacao::Disponivel { versao: v.into(), novidades: vec!["Nova".into()] }
    }

    #[test]
    fn baixa_confere_e_executa_uma_vez() {
        let c = Cena::nova("atu-ok");
        c.sair_com(Saida::Rodando);
        let a = c.rodando(Versao(1, 4, 0), ModoAtualizacao::Avisar);
        ate("disponivel sozinho", || a.estado() == disponivel("1.5.0"));
        std::thread::sleep(ms(100));
        assert_eq!((c.vezes(), c.downloads()), (0, 0), "achar nao instala");
        a.pedir_instalacao(Some(5)).unwrap();
        ate("instalando", || a.estado() == Atualizacao::Instalando { versao: "1.5.0".into() } && *c.exe.visto.lock().unwrap() == INSTALADOR);
        assert_eq!((c.vezes(), c.exe.sessao.load(Ordering::SeqCst), c.anotada()), (1, 5, true));
        // O instalador para o servico: isso nao e falha, ninguem espera por ele e nada e apagado debaixo dele.
        a.encerrar();
        std::thread::sleep(ms(400));
        assert_eq!((a.estado(), c.sobras(), c.anotada()), (Atualizacao::Instalando { versao: "1.5.0".into() }, 1, true));
        // A versao nova sobe, entende que deu certo e limpa.
        let nova = c.rodando(Versao(1, 5, 0), ModoAtualizacao::Automatico);
        ate("em dia", || nova.estado() == Atualizacao::EmDia);
        assert!(!c.anotada() && c.sobras() == 0);
        nova.encerrar();
    }

    #[test]
    fn so_aceita_versao_maior_e_assinada_por_esta_chave() {
        let c = Cena::nova("atu-assinatura");
        for v in ["1.4.0", "1.3.9", "0.99.99"] {
            c.publicar(v);
            let a = c.procurado();
            assert_eq!(a.estado(), Atualizacao::EmDia, "{v}");
            assert!(a.pedir_instalacao(Some(1)).is_err());
        }
        *c.rede.manifesto.lock().unwrap() = Err(404);
        assert_eq!(c.procurado().estado(), Atualizacao::EmDia, "nada publicado");
        let bom = c.texto(&manifesto("1.5.0", INSTALADOR));
        let outra_chave = atualizacao::escrever(&manifesto("1.5.0", INSTALADOR), |b| Ok(Par::novo().assinar(b))).unwrap().into_bytes();
        let mexido = String::from_utf8(bom.clone()).unwrap().replace("1.5.0", "1.6.0").into_bytes();
        // Assinatura verdadeira da mesma chave, mas feita para outro uso.
        let sem_contexto = atualizacao::escrever(&manifesto("1.5.0", INSTALADOR), |b| Ok(c.par.assinar(&b[b.iter().position(|x| *x == b'\n').unwrap() + 1..]))).unwrap().into_bytes();
        let gigante = [bom.clone(), vec![b' '; MAX_MANIFESTO]].concat();
        for (nome, ruim) in [("outra chave", outra_chave), ("mexido", mexido), ("sem contexto", sem_contexto), ("pagina", b"<html>entre na rede</html>".to_vec()), ("vazio", vec![]), ("gigante", gigante)] {
            *c.rede.manifesto.lock().unwrap() = Ok(ruim);
            let a = c.procurado();
            assert_eq!(falhou(&a).1, None, "{nome}");
            assert!(a.pedir_instalacao(Some(1)).is_err(), "{nome}");
        }
        // O que ja era valido continua valendo.
        *c.rede.manifesto.lock().unwrap() = Ok(bom);
        let a = c.procurado();
        *c.rede.manifesto.lock().unwrap() = Ok(b"lixo".to_vec());
        procurar(&a);
        assert_eq!(a.estado(), disponivel("1.5.0"));
        // Publicacao retirada do ar.
        *c.rede.manifesto.lock().unwrap() = Err(404);
        procurar(&a);
        assert!(a.estado() == Atualizacao::EmDia && a.pedir_instalacao(Some(1)).is_err());
        assert_eq!((c.vezes(), c.downloads()), (0, 0));
    }

    #[test]
    fn arquivo_ruim_nunca_e_executado() {
        let mut mudado = INSTALADOR.to_vec();
        mudado[150_000] ^= 1;
        // (nome, a falha e lembrada?, o que o servidor entrega)
        let casos: Vec<(&str, bool, Arquivo)> = vec![
            ("um bit trocado", true, Box::new(move || corpo(200, &mudado))),
            ("menor", true, Box::new(|| corpo(200, &INSTALADOR[..199_999]))),
            ("maior", true, Box::new(|| corpo(200, &[INSTALADOR, b"x"].concat()))),
            ("maior sem avisar", true, Box::new(|| RespostaHttp { tamanho: None, ..corpo(200, &[INSTALADOR, INSTALADOR].concat()) })),
            ("vazio", true, Box::new(|| corpo(200, b""))),
            ("redirecionado para http", true, Box::new(|| RespostaHttp { local: Some("http://github.com/InstalarMatiz.exe".into()), ..corpo(302, b"") })),
            ("queda no meio", false, Box::new(|| RespostaHttp { tamanho: Some(INSTALADOR.len() as u64), corpo: Box::new(Pedacos { dados: INSTALADOR[..90_000].into(), de: 0, pedaco: 5000, cai: true, espera: Duration::ZERO }), ..corpo(200, b"") })),
            ("404", false, Box::new(|| corpo(404, b"x"))),
            ("500", false, Box::new(|| corpo(500, b"x"))),
        ];
        for (nome, lembra, resposta) in casos {
            let c = Cena::nova("atu-ruim");
            *c.rede.instalador.lock().unwrap() = resposta;
            let a = c.procurado();
            instalar(&a);
            assert_eq!(falhou(&a).1.as_deref(), Some("1.5.0"), "{nome}");
            assert_eq!((c.vezes(), c.sobras(), c.anotada()), (0, 0, false), "{nome}");
            // A proxima busca automatica so volta a oferecer quando o problema era de rede.
            procurar(&a);
            assert_eq!(a.estado() == disponivel("1.5.0"), !lembra, "{nome}");
        }
    }

    /// `em_jogo` e consultado depois da conferencia e logo antes de executar: o melhor momento para um ataque.
    #[test]
    fn troca_depois_da_conferencia_e_impedida() {
        let c = Cena::nova("atu-troca");
        let (pasta, tentativas) = (c.pasta.0.join("atualizacao"), Arc::new(AtomicU32::new(0)));
        let n = tentativas.clone();
        let atacar = move || {
            for f in fs::read_dir(&pasta).into_iter().flatten().flatten() {
                sem_troca(&f.path());
                n.fetch_add(1, Ordering::SeqCst);
            }
            false
        };
        let a = Atualizador::novo(Ambiente { em_jogo: Box::new(atacar), ..c.ambiente(Versao(1, 4, 0)) }, ModoAtualizacao::Automatico);
        procurar(&a);
        instalar(&a);
        assert_eq!((tentativas.load(Ordering::SeqCst), c.vezes()), (1, 1));
        assert!(*c.exe.visto.lock().unwrap() == INSTALADOR);
    }

    #[test]
    fn pedidos_juntos_instalam_uma_vez_e_jogo_adia() {
        let c = Cena::nova("atu-juntos");
        c.sair_com(Saida::Rodando);
        c.entregar(lento(20_000, 10));
        let a = c.rodando(Versao(1, 4, 0), ModoAtualizacao::Automatico);
        ate("disponivel", || a.estado() == disponivel("1.5.0"));
        c.jogo.store(true, Ordering::SeqCst);
        assert!(a.pedir_instalacao(Some(1)).unwrap_err().contains("jogo"));
        c.jogo.store(false, Ordering::SeqCst);
        let todos: Vec<_> = (0..8)
            .map(|_| {
                let a = a.clone();
                std::thread::spawn(move || a.pedir_instalacao(Some(1)))
            })
            .collect();
        assert!(todos.into_iter().all(|t| t.join().unwrap().is_ok()));
        ate("progresso", || matches!(a.estado(), Atualizacao::Baixando { recebidos, total, .. } if recebidos > 0 && recebidos < total));
        let buscas = c.buscas();
        for _ in 0..3 {
            a.pedir_instalacao(Some(1)).unwrap();
            a.pedir_busca().unwrap();
        }
        ate("instalando", || c.vezes() == 1);
        a.pedir_instalacao(Some(1)).unwrap();
        a.pedir_busca().unwrap();
        std::thread::sleep(ms(150));
        assert_eq!((c.vezes(), c.downloads(), c.buscas(), c.sobras()), (1, 1, buscas, 1), "nenhuma busca ou limpeza no meio");
        a.encerrar();

        // Jogo aberto durante o download: nada executa, e a versao continua disponivel para depois.
        let c = Cena::nova("atu-jogo");
        let jogo = c.jogo.clone();
        c.entregar(move || {
            jogo.store(true, Ordering::SeqCst);
            corpo(200, INSTALADOR)
        });
        let a = c.procurado();
        instalar(&a);
        assert_eq!((a.estado(), c.vezes(), c.sobras(), c.anotada()), (disponivel("1.5.0"), 0, 0, false));
    }

    #[test]
    fn sono_no_meio_do_download_recomeca_ao_acordar() {
        let c = Cena::nova("atu-sono");
        c.sair_com(Saida::Rodando);
        c.entregar(lento(4_000, 5));
        let a = c.rodando(Versao(1, 4, 0), ModoAtualizacao::Automatico);
        ate("disponivel", || a.estado() == disponivel("1.5.0"));
        a.pedir_instalacao(Some(1)).unwrap();
        let no_meio = || matches!(a.estado(), Atualizacao::Baixando { recebidos, .. } if recebidos > 0);
        ate("baixando", no_meio);
        a.suspender();
        ate("parou e limpou", || !no_meio() && c.sobras() == 0);
        std::thread::sleep(ms(200));
        assert_eq!((c.vezes(), c.downloads(), c.anotada()), (0, 1, false), "dormindo");
        assert!(matches!(a.estado(), Atualizacao::Baixando { .. }), "sem erro na tela");
        c.entregar(|| corpo(200, INSTALADOR));
        a.retomar();
        ate("recomeca sozinho", || c.vezes() == 1);
        assert!(c.downloads() == 2 && *c.exe.visto.lock().unwrap() == INSTALADOR);
        a.encerrar();
    }

    #[test]
    fn instalacao_que_falha_nao_se_repete_sozinha() {
        // Desfeita, quebrada, travada ou saiu sem mudar nada: a versao fica marcada, inclusive depois de reiniciar.
        for (saida, texto) in [(Saida::Codigo(1), "código 1"), (Saida::Codigo(8), "por cima"), (Saida::Codigo(0), "não concluiu"), (Saida::Rodando, "não concluiu")] {
            let c = Cena::nova("atu-falha");
            c.sair_com(saida);
            let a = c.procurado();
            instalar(&a);
            let (t, v) = falhou(&a);
            assert!(t.contains(texto) && v.as_deref() == Some("1.5.0") && c.anotada(), "{t}");
            procurar(&a);
            assert_eq!(falhou(&a).1.as_deref(), Some("1.5.0"), "nunca volta a Disponivel sozinha");
            // Uma queda de rede na tentativa seguinte nao apaga a lembranca.
            c.rede.fora_do_ar.store(true, Ordering::SeqCst);
            instalar(&a);
            c.rede.fora_do_ar.store(false, Ordering::SeqCst);
            procurar(&a);
            assert_eq!(falhou(&a).1.as_deref(), Some("1.5.0"));
            // O servico reiniciou na versao velha: ainda lembra. So o usuario manda tentar de novo.
            let a = c.procurado();
            assert!(falhou(&a).0.contains("1.4.0") && c.vezes() == 1);
            // Nem um codigo passageiro nessa nova tentativa apaga a falha de antes.
            c.sair_com(Saida::Codigo(5));
            instalar(&a);
            assert_eq!(c.vezes(), 2);
            assert_eq!(falhou(&c.procurado()).1.as_deref(), Some("1.5.0"));
            // Uma versao mais nova nao carrega a culpa da anterior.
            c.publicar("1.5.1");
            procurar(&a);
            assert_eq!(a.estado(), disponivel("1.5.1"));
        }
    }

    #[test]
    fn quando_nada_foi_tocado_a_proxima_partida_nao_acusa_falha() {
        for (saida, marca) in [(Saida::Codigo(2), true), (Saida::Codigo(3), true), (Saida::Codigo(4), true), (Saida::Codigo(5), false), (Saida::Codigo(6), true), (Saida::Codigo(7), true), (Saida::NaoInicia, true)] {
            let c = Cena::nova("atu-intocado");
            c.sair_com(saida);
            let a = c.procurado();
            instalar(&a);
            assert_eq!((falhou(&a).1.as_deref(), c.anotada(), c.sobras()), (Some("1.5.0"), false, 0));
            procurar(&a);
            assert_eq!(a.estado() == disponivel("1.5.0"), !marca, "outro instalador aberto e passageiro; o resto so com clique");
            assert_eq!(c.procurado().estado(), disponivel("1.5.0"), "depois de reiniciar");
        }
    }

    #[test]
    fn sem_lugar_seguro_sem_espaco_ou_sem_servico_nao_executa() {
        let mut c = Cena::nova("atu-disco");
        c.folga = u64::MAX;
        let a = c.procurado();
        instalar(&a);
        assert!(falhou(&a).0.contains("espaço") && c.downloads() == 0, "nem baixa");
        c.folga = 0;
        // Sem conseguir anotar a tentativa haveria risco de repetir para sempre, entao nao executa.
        fs::create_dir_all(c.pasta.0.join(ANOTACAO).join("x")).unwrap();
        let a = c.procurado();
        instalar(&a);
        assert!(falhou(&a).0.contains("não foi iniciada"), "{:?}", a.estado());
        // Este processo nao pode dar posse a SYSTEM: a pasta segura nao nasce, e nada e baixado.
        let antes = c.downloads();
        let a = Atualizador::novo(Ambiente { permissoes: cofre::PERMISSOES.into(), ..c.ambiente(Versao(1, 4, 0)) }, ModoAtualizacao::Automatico);
        procurar(&a);
        instalar(&a);
        assert!(falhou(&a).0.contains("pasta segura"));
        assert_eq!((c.vezes(), c.downloads()), (0, antes));
        let a = Atualizador::novo(Ambiente { executor: None, ..c.ambiente(Versao(1, 4, 0)) }, ModoAtualizacao::Automatico);
        procurar(&a);
        assert!(a.pedir_instalacao(None).unwrap_err().contains("serviço"));
    }

    #[test]
    fn agenda_respeita_modo_jogo_sono_e_rede() {
        let c = Cena::nova("atu-agenda");
        // Desligado: nenhuma busca sozinho, mas o botao funciona.
        let a = c.rodando(Versao(1, 4, 0), ModoAtualizacao::Desligado);
        std::thread::sleep(ms(200));
        assert_eq!((c.buscas(), a.estado()), (0, Atualizacao::Desconhecida));
        a.pedir_busca().unwrap();
        ate("busca pedida", || a.estado() == disponivel("1.5.0"));
        a.pedir_busca().unwrap();
        assert_eq!((c.buscas(), a.estado()), (1, disponivel("1.5.0")), "dentro do intervalo, vale o que se sabe");
        std::thread::sleep(ms(170));
        a.pedir_busca().unwrap();
        ate("depois do intervalo", || c.buscas() == 2 && a.estado() == disponivel("1.5.0"));
        a.definir_modo(ModoAtualizacao::Avisar);
        ate("ligar procura logo", || c.buscas() == 3);
        a.encerrar();

        // Jogo e suspensao seguram a busca automatica.
        let antes = c.buscas();
        c.jogo.store(true, Ordering::SeqCst);
        let a = c.rodando(Versao(1, 4, 0), ModoAtualizacao::Automatico);
        std::thread::sleep(ms(200));
        assert_eq!(c.buscas(), antes, "em jogo");
        a.suspender();
        c.jogo.store(false, Ordering::SeqCst);
        std::thread::sleep(ms(200));
        assert_eq!(c.buscas(), antes, "dormindo");
        a.retomar();
        ate("na volta", || c.buscas() == antes + 1);
        ate("achou", || a.estado() == disponivel("1.5.0"));
        a.suspender();
        a.retomar();
        std::thread::sleep(ms(150));
        assert_eq!(c.buscas(), antes + 1, "procurou ha pouco");
        a.encerrar();

        // Sem rede: tenta de novo, cada vez mais devagar, sem erro na tela. O botao mostra o erro.
        let antes = c.buscas();
        c.rede.fora_do_ar.store(true, Ordering::SeqCst);
        let a = c.rodando(Versao(1, 4, 0), ModoAtualizacao::Automatico);
        ate("segunda tentativa", || c.buscas() == antes + 2);
        std::thread::sleep(ms(170));
        assert_eq!((c.buscas(), a.estado()), (antes + 2, Atualizacao::Desconhecida));
        a.pedir_busca().unwrap();
        ate("erro para quem clicou", || matches!(a.estado(), Atualizacao::Falhou { versao: None, .. }));
        c.rede.fora_do_ar.store(false, Ordering::SeqCst);
        ate("rede voltou", || a.estado() == disponivel("1.5.0"));
        a.encerrar();
    }

    #[test]
    fn ritmo_de_verdade_e_linha_de_comando() {
        let (r, s) = (Ritmo::default(), Duration::from_secs);
        assert_eq!((r.primeira, r.normal, r.manual, r.instalar, r.progresso), (s(20), s(3600), s(30), s(300), ms(200)));
        assert!(r.repetir.is_sorted() && r.repetir.last() == Some(&s(3600)));
        let v: Vec<_> = (0..200).map(|_| variar(r.normal)).collect();
        assert!(v.iter().all(|d| (s(3240)..=s(3960)).contains(d)) && v.iter().min() != v.iter().max());
        assert_eq!(linha_de_comando(Path::new(r"C:\Matiz\dados\atualizacao\a b.exe"), 2), r#""C:\Matiz\dados\atualizacao\a b.exe" --atualizar --sessao 2"#);
        assert!(pasta_do_sistema().unwrap().join("kernel32.dll").exists());
        assert!(de_hex::<64>(CHAVE_PUBLICA.trim()).is_some(), "a chave publicada e legivel");
    }

    /// Da publicacao ao processo, com o executor de verdade. O "instalador" e este proprio programa de testes, que nao
    /// conhece `--atualizar` e so sai com o codigo 101.
    #[test]
    fn ponta_a_ponta_com_um_exe_inofensivo() {
        struct Curioso(AtomicU32);
        impl Executor for Curioso {
            fn executar(&self, instalador: &Path, sessao: u32) -> io::Result<Box<dyn Processo>> {
                self.0.fetch_add(1, Ordering::SeqCst);
                sem_troca(instalador);
                // O instalador abre a si mesmo assim, para se copiar.
                std::os::windows::fs::OpenOptionsExt::share_mode(fs::OpenOptions::new().read(true), 1).open(instalador)?;
                Windows.executar(instalador, sessao)
            }
        }
        let exe = Arc::new(fs::read(std::env::current_exe().unwrap()).unwrap());
        let c = Cena::nova("atu-ponta");
        *c.rede.manifesto.lock().unwrap() = Ok(c.texto(&manifesto("1.5.0", &exe)));
        let e = exe.clone();
        c.entregar(move || corpo(200, &e));
        let curioso = Arc::new(Curioso(AtomicU32::new(0)));
        let ritmo = Ritmo { instalar: Duration::from_secs(30), ..c.ritmo };
        let a = Atualizador::novo(Ambiente { executor: Some(curioso.clone()), ritmo, ..c.ambiente(Versao(1, 4, 0)) }, ModoAtualizacao::Automatico);
        procurar(&a);
        instalar(&a);
        assert!(falhou(&a).0.contains("código 101"), "{:?}", a.estado());
        assert_eq!((curioso.0.load(Ordering::SeqCst), c.sobras(), c.anotada()), (1, 0, true));
        assert!(Windows.executar(Path::new(r"C:\nao\existe.exe"), 0).is_err());
    }
}
