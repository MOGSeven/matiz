//! Executor real das etapas de `plano`.
use crate::ambiente::{self, ARQUIVO_GUARDADO, Guardado, VERSAO};
use crate::carga::{self, Carga};
use crate::erro::{Contexto, Erro, Res};
use crate::pasta::{self, DADOS, PROGRAMA, dentro_de, iguais};
use crate::plano::{Etapa, Executor};
use crate::registro::{Chave, DESINSTALAR, HKEY_LOCAL_MACHINE, HKEY_USERS, INICIAR, Valor, apagar_arvore};
use crate::seguranca::{self, Regras};
use crate::usuario::Usuario;
use crate::win::{self, e_desvio, insistir, largo, renomear};
use crate::{atalho, json, servico};
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW};

const DRIVE_FIXED: u32 = 3;
const LISTA: &str = "arquivos.txt";
const INTERFACE: &str = "Matiz.exe";
pub const DESINSTALADOR: &str = "Desinstalar.exe";
const MAX_CONFIG: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct Opcoes {
    pub pasta: PathBuf,
    pub iniciar_com_windows: bool,
    pub atalho_area: bool,
    pub atalho_menu: bool,
    pub bloquear_signalrgb: bool,
}

/// O que estava aberto em uma sessao do Windows antes de o Matiz ser fechado.
#[derive(Clone, Debug, PartialEq)]
pub struct Reabrir {
    pub sessao: u32,
    pub bandeja: bool,
    pub janela: bool,
}

/// Quem chamou o instalador, e portanto em nome de quem o Matiz e aberto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origem {
    /// Uma pessoa, na propria area de trabalho.
    AreaDeTrabalho,
    /// O servico, como SYSTEM. Sem sessao, atualiza e nao abre nada.
    Servico { sessao: Option<u32> },
}

/// Resume por sessao o que estava aberto. `incerta`: sessao em que um Matiz sem linha de comando legivel conta como janela.
pub fn o_que_reabrir(abertos: &[win::Aberto], incerta: Option<u32>) -> Vec<Reabrir> {
    let mut lista: Vec<Reabrir> = vec![];
    for a in abertos.iter().filter(|a| a.caminho.file_name().is_some_and(|n| n.eq_ignore_ascii_case(INTERFACE))) {
        let i = lista.iter().position(|r| r.sessao == a.sessao).unwrap_or_else(|| {
            lista.push(Reabrir { sessao: a.sessao, bandeja: false, janela: false });
            lista.len() - 1
        });
        match &a.comando {
            Some(c) if c.split_whitespace().any(|p| p == "--bandeja") => lista[i].bandeja = true,
            Some(_) => lista[i].janela = true,
            // Na duvida a bandeja volta sempre: e o icone que o usuario espera ver.
            None => (lista[i].bandeja, lista[i].janela) = (true, lista[i].janela || incerta == Some(a.sessao)),
        }
    }
    lista
}

/// Conteudo guardado para desfazer; o registro mostra so o tamanho.
pub struct Bytes(Vec<u8>);

impl std::fmt::Debug for Bytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

#[derive(Debug)]
pub enum Acao {
    RemoverRaiz(PathBuf),
    RestaurarRaiz { pasta: PathBuf, sddl: String },
    /// So para pastas criadas por esta execucao, com nome unico ou logo apos a troca.
    RemoverArvore(PathBuf),
    VoltarPasta { guardada: PathBuf, atual: PathBuf },
    Religar { servico: bool, reabrir: Vec<Reabrir> },
    RestaurarArquivo { caminho: PathBuf, antes: Option<Bytes> },
    RemoverServico,
    RestaurarServico(servico::Config),
    RestaurarValor { chave: String, nome: String, antes: Option<Valor> },
    RemoverChave(String),
    DevolverSignalRgb(Guardado),
    PararServico,
}

pub struct Instalador {
    op: Opcoes,
    pub origem: Origem,
    reabrir: Vec<Reabrir>,
    regras: Regras,
    exe: File,
    carga: Carga,
    /// Ja havia uma instalacao nesta mesma pasta.
    atualizando: bool,
    id: String,
    antiga: Option<PathBuf>,
    permissoes_originais: Option<String>,
    raiz_confiavel: bool,
    pub avisos: Vec<String>,
    linhas: Vec<String>,
}

pub fn abrir_carga() -> Result<(File, Carga), carga::Erro> {
    use std::os::windows::fs::OpenOptionsExt;
    // Compartilha so leitura: enquanto este handle existir, ninguem troca o arquivo conferido.
    let mut exe = fs::OpenOptions::new().read(true).share_mode(1).open(std::env::current_exe()?)?;
    let carga = carga::abrir(&mut exe)?;
    Ok((exe, carga))
}

/// Regras que dependem do disco. Nao altera nada e funciona sem administrador.
pub fn validar_pasta(raiz: &Path, instalado_aqui: bool) -> Res<()> {
    let disco = raiz.ancestors().last().unwrap_or(raiz);
    let d = largo(disco);
    let mut sistema = [0u16; 32];
    // SAFETY: caminhos terminados em zero; o tamanho informado e o do vetor; as outras saidas podem ser nulas.
    unsafe {
        if GetDriveTypeW(d.as_ptr()) != DRIVE_FIXED {
            return Err(Erro::com("Escolha um disco interno deste computador. Pendrive, rede e CD não servem para um serviço do Windows.", disco.display()));
        }
        let nulo = std::ptr::null_mut();
        if GetVolumeInformationW(d.as_ptr(), nulo, 0, nulo.cast(), nulo.cast(), nulo.cast(), sistema.as_mut_ptr(), sistema.len() as u32) == 0 {
            return Err(Erro::windows("Não foi possível consultar esse disco."));
        }
    }
    let sistema = String::from_utf16_lossy(&sistema);
    if sistema.trim_end_matches('\0') != "NTFS" {
        return Err(Erro::com("Esse disco não usa NTFS, e sem ele não dá para proteger os arquivos do Matiz.", sistema.trim_end_matches('\0')));
    }
    seguranca::conferir_ancestrais(raiz)?;
    if fs::symlink_metadata(raiz).is_ok() {
        seguranca::Pasta::abrir(raiz, 0)?;
        let nomes: Vec<String> = fs::read_dir(raiz).contexto("Não foi possível ler essa pasta.")?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        pasta::conteudo_aceito(&nomes, instalado_aqui)?;
    }
    Ok(())
}

/// Um servico com o nosso nome em outra pasta, ainda com o executavel la, nao pode ser sequestrado por esta instalacao.
fn conferir_servico_existente(raiz: &Path) -> Res<()> {
    let Some(c) = servico::consultar(servico::NOME)? else { return Ok(()) };
    let exe = c.executavel();
    if !dentro_de(&exe, raiz) && exe.exists() {
        return Err(Erro::com("O serviço do Matiz já existe em outra pasta. Desinstale-o antes de instalar aqui.", exe.display()));
    }
    Ok(())
}

fn servico_desta_pasta(raiz: &Path) -> Res<bool> {
    Ok(servico::consultar(servico::NOME)?.is_some_and(|c| dentro_de(&c.executavel(), raiz)))
}

/// Descreve o que seria feito, para `--verificar`.
pub fn plano_em_texto(op: &Opcoes, carga: &Carga, atualizando: bool) -> String {
    let mut t = format!("Pasta: {}\nAção: {}\n\nArquivos:\n", op.pasta.display(), if atualizando { "atualizar" } else { "instalar" });
    for i in &carga.itens {
        t += &format!("  {:>10}  {}\\{}\n", i.tamanho, PROGRAMA, i.nome.replace('/', "\\"));
    }
    t += &format!("  {:>10}  {PROGRAMA}\\{DESINSTALADOR}\n\nEtapas:\n", carga.inicio);
    for e in crate::plano::montar(true) {
        t += &format!("  - {}\n", e.titulo());
    }
    let sim = |b: bool| if b { "sim" } else { "não" };
    t + &format!("\nIniciar com o Windows: {}\nAtalho na Área de Trabalho: {}\nAtalho no Menu Iniciar: {}\n", sim(op.iniciar_com_windows), sim(op.atalho_area), sim(op.atalho_menu))
}

impl Instalador {
    pub fn novo(op: Opcoes, regras: Regras, (exe, carga): (File, Carga), atualizando: bool) -> Self {
        Self {
            op,
            origem: Origem::AreaDeTrabalho,
            reabrir: vec![],
            regras,
            exe,
            carga,
            atualizando,
            id: win::unico(),
            antiga: None,
            permissoes_originais: None,
            raiz_confiavel: false,
            avisos: vec![],
            linhas: vec![format!("{} Matiz {VERSAO}: instalação", win::agora())],
        }
    }

    fn programa(&self) -> PathBuf {
        self.op.pasta.join(PROGRAMA)
    }

    fn dados(&self) -> PathBuf {
        self.op.pasta.join(DADOS)
    }

    fn nova(&self) -> PathBuf {
        self.op.pasta.join(format!("programa.nova-{}", self.id))
    }

    fn conferir(&mut self, avanco: &mut dyn FnMut(f32, &str)) -> Res<()> {
        validar_pasta(&self.op.pasta, self.atualizando)?;
        conferir_servico_existente(&self.op.pasta)?;
        avanco(0.2, "");
        carga::conferir(&mut self.exe, &self.carga).contexto("Os arquivos do instalador não conferem. Baixe ou copie o instalador de novo.")?;
        let disco = largo(self.op.pasta.ancestors().last().unwrap_or(&self.op.pasta));
        let mut livre = 0u64;
        // SAFETY: caminho terminado em zero e saida local. Se falhar, a copia acusa a falta de espaco.
        let ok = unsafe { GetDiskFreeSpaceExW(disco.as_ptr(), &mut livre, std::ptr::null_mut(), std::ptr::null_mut()) } != 0;
        let preciso = self.carga.total + self.carga.inicio + 20 * 1024 * 1024;
        if ok && livre < preciso {
            return Err(Erro::com("Não há espaço livre suficiente nesse disco.", format!("livres {livre}, necessários {preciso} bytes")));
        }
        Ok(())
    }

    fn proteger(&mut self, diario: &mut Vec<Acao>) -> Res<()> {
        let raiz = self.op.pasta.clone();
        if fs::symlink_metadata(&raiz).is_err() {
            seguranca::criar_pasta(&raiz, &self.regras.raiz())?;
            diario.push(Acao::RemoverRaiz(raiz.clone()));
            self.raiz_confiavel = true;
        } else {
            self.raiz_confiavel = seguranca::problema(&raiz, &self.regras).is_none();
            let tinha_servico = servico_desta_pasta(&raiz)?;
            let antes = seguranca::trancar_raiz(&raiz, &self.regras)?;
            if !self.raiz_confiavel {
                self.registrar(&format!("permissões anteriores da pasta: {antes}"));
                // Com um servico ja instalado aqui, voltar a pasta aberta devolveria a brecha: fica trancada.
                if !tinha_servico {
                    diario.push(Acao::RestaurarRaiz { pasta: raiz.clone(), sddl: antes.clone() });
                }
                self.permissoes_originais = Some(antes);
            }
        }
        seguranca::problema(&raiz, &self.regras).map_or(Ok(()), |p| Err(Erro::com("A pasta não aceitou a proteção.", p)))
    }

    fn copiar(&mut self, diario: &mut Vec<Acao>, avanco: &mut dyn FnMut(f32, &str)) -> Res<()> {
        let nova = self.nova();
        seguranca::criar_pasta(&nova, &self.regras.pasta())?;
        diario.push(Acao::RemoverArvore(nova.clone()));
        let mut lista = format!("{DESINSTALADOR}\n{LISTA}\n");
        let total = (self.carga.total + self.carga.inicio).max(1) as f32;
        let mut feitos = 0u64;
        let mut abertos = Vec::new();
        for (i, item) in self.carga.itens.iter().enumerate() {
            let destino = nova.join(item.nome.replace('/', "\\"));
            self.criar_pastas_ate(&nova, &destino)?;
            let mut f = seguranca::criar_arquivo(&destino, &self.regras.arquivo())?;
            carga::copiar(&mut self.exe, &self.carga, i, |b| {
                f.write_all(b)?;
                feitos += b.len() as u64;
                avanco(feitos as f32 / total, &item.nome);
                Ok(())
            })
            .contexto(format!("Não foi possível copiar {}.", item.nome))?;
            abertos.push(f);
            lista += &format!("{}\n", item.nome);
        }
        abertos.push(self.copiar_desinstalador(&nova.join(DESINSTALADOR))?);
        let mut f = seguranca::criar_arquivo(&nova.join(LISTA), &self.regras.arquivo())?;
        f.write_all(lista.as_bytes()).contexto("Não foi possível gravar a lista de arquivos.")?;
        abertos.push(f);
        avanco(1.0, "Gravando no disco");
        descarregar(abertos)?;
        self.conferir_copia(&nova)
    }

    fn criar_pastas_ate(&self, base: &Path, destino: &Path) -> Res<()> {
        let mut faltam: Vec<&Path> = destino.ancestors().skip(1).take_while(|p| *p != base).filter(|p| !p.exists()).collect();
        faltam.reverse();
        faltam.into_iter().try_for_each(|p| seguranca::criar_pasta(p, &self.regras.pasta()))
    }

    /// O desinstalador e este mesmo executavel, sem a carga do fim.
    fn copiar_desinstalador(&mut self, destino: &Path) -> Res<File> {
        use std::io::{Seek, SeekFrom};
        let mut f = seguranca::criar_arquivo(destino, &self.regras.arquivo())?;
        self.exe.seek(SeekFrom::Start(0)).contexto("Não foi possível ler o instalador.")?;
        let n = std::io::copy(&mut (&self.exe).take(self.carga.inicio), &mut f).contexto("Não foi possível copiar o desinstalador.")?;
        if n != self.carga.inicio {
            return Err(Erro::novo("Não foi possível copiar o desinstalador."));
        }
        Ok(f)
    }

    /// Le de volta do disco: permissoes de tudo e conteudo de cada arquivo.
    fn conferir_copia(&self, nova: &Path) -> Res<()> {
        let problemas = seguranca::conferir_arvore(nova, &self.regras);
        if !problemas.is_empty() {
            return Err(Erro::com("Os arquivos copiados ficaram desprotegidos, então a instalação parou.", problemas.join("; ")));
        }
        for item in &self.carga.itens {
            let dados = fs::read(nova.join(item.nome.replace('/', "\\"))).contexto(format!("Não foi possível conferir {}.", item.nome))?;
            if crate::resumo::sha256(&dados) != item.resumo {
                return Err(Erro::novo(format!("O arquivo {} foi gravado com erro. O disco pode estar com problema.", item.nome)));
            }
        }
        Ok(())
    }

    fn parar(&mut self, diario: &mut Vec<Acao>) -> Res<()> {
        let nosso = servico_desta_pasta(&self.op.pasta)?;
        let ligado = nosso && servico::rodando(servico::NOME);
        // Anotado antes de fechar qualquer coisa: depois nao ha mais como saber o que estava aberto e onde.
        let incerta = if let Origem::Servico { sessao } = self.origem { sessao } else { None };
        self.reabrir = o_que_reabrir(&win::abertos_em(&self.programa()), incerta);
        diario.push(Acao::Religar { servico: ligado, reabrir: self.reabrir.clone() });
        for r in self.reabrir.clone() {
            self.registrar(&format!("aberto antes: {r:?}"));
        }
        // A interface religa o servico quando o ve parado: fecha primeiro, para ele nao voltar no meio da troca.
        let mut fechados = win::fechar_so(&self.programa(), |p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(INTERFACE)))?;
        if nosso {
            servico::parar()?;
        }
        fechados.extend(win::fechar_processos_em(&self.programa())?);
        for f in &fechados {
            self.registrar(&format!("fechado: {}", f.display()));
        }
        Ok(())
    }

    fn trocar(&mut self, diario: &mut Vec<Acao>) -> Res<()> {
        let (programa, nova) = (self.programa(), self.nova());
        if fs::symlink_metadata(&programa).is_ok() {
            let antiga = self.op.pasta.join(format!("programa.antiga-{}", self.id));
            renomear(&programa, &antiga)?;
            diario.push(Acao::VoltarPasta { guardada: antiga.clone(), atual: programa.clone() });
            self.antiga = Some(antiga);
            renomear(&nova, &programa)
        } else {
            renomear(&nova, &programa)?;
            diario.push(Acao::RemoverArvore(programa));
            Ok(())
        }
    }

    fn preparar_dados(&mut self, diario: &mut Vec<Acao>) -> Res<()> {
        let dados = self.dados();
        let mut config = None;
        let existe = fs::symlink_metadata(&dados).is_ok();
        let problemas = if existe { seguranca::conferir_arvore(&dados, &self.regras) } else { vec![] };
        if existe && problemas.is_empty() {
            config = ler_sem_seguir(&dados.join("config.json"));
        } else {
            if existe {
                // O servico (SYSTEM) le e grava aqui. Um link plantado antes o faria escrever em outro lugar: comeca
                // uma pasta limpa, traz so o texto da configuracao e guarda o resto ao lado.
                let guardada = self.op.pasta.join(format!("dados.antigos-{}", self.id));
                self.registrar(&format!("pasta de dados sem proteção ({}); guardada em {}", problemas[0], guardada.display()));
                renomear(&dados, &guardada)?;
                config = ler_sem_seguir(&guardada.join("config.json"));
                diario.push(Acao::VoltarPasta { guardada, atual: dados.clone() });
            } else {
                diario.push(Acao::RemoverArvore(dados.clone()));
            }
            seguranca::criar_pasta(&dados, &self.regras.pasta())?;
        }
        let registros = dados.join("registros");
        if !registros.is_dir() {
            seguranca::criar_pasta(&registros, &self.regras.pasta())?;
        }
        let destino = dados.join("config.json");
        let (texto, estragada) = nova_configuracao(config.as_deref(), self.op.iniciar_com_windows);
        if estragada {
            let copia = dados.join(format!("config.json.corrompido-{}", self.id));
            self.registrar(&format!("config.json ilegível; guardado em {}", copia.display()));
            gravar_novo(&copia, &config.unwrap_or_default(), &self.regras)?;
        }
        self.gravar_arquivo(diario, &destino, texto.as_bytes())
    }

    /// Substitui por troca de nome, guardando o conteudo anterior para desfazer.
    fn gravar_arquivo(&self, diario: &mut Vec<Acao>, destino: &Path, conteudo: &[u8]) -> Res<()> {
        if ler_sem_seguir(destino).as_deref() == Some(conteudo) {
            return Ok(());
        }
        let tmp = destino.with_extension(format!("tmp-{}", self.id));
        gravar_novo(&tmp, conteudo, &self.regras)?;
        diario.push(Acao::RestaurarArquivo { caminho: destino.into(), antes: ler_sem_seguir(destino).map(Bytes) });
        renomear(&tmp, destino).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }

    fn registrar_servico(&mut self, diario: &mut Vec<Acao>) -> Res<()> {
        diario.push(match servico::consultar(servico::NOME)? {
            Some(c) => Acao::RestaurarServico(c),
            None => Acao::RemoverServico,
        });
        let config = servico::Config { comando: servico::linha_de_comando(&self.programa().join("MatizServico.exe")), automatico: self.op.iniciar_com_windows };
        servico::instalar(&config)?;
        match servico::consultar(servico::NOME)? {
            Some(c) if c == config => Ok(()),
            outro => Err(Erro::com("O Windows não guardou a configuração do serviço.", format!("{outro:?}"))),
        }
    }

    fn registrar_no_windows(&mut self, diario: &mut Vec<Acao>) -> Res<()> {
        let inicio = self.op.iniciar_com_windows.then(|| Valor::de_texto(&comando_da_bandeja(&self.op.pasta)));
        mudar_valor(diario, INICIAR, "Matiz", inicio)?;

        let (chave, nova) = Chave::criar(HKEY_LOCAL_MACHINE, DESINSTALAR)?;
        drop(chave);
        if nova {
            diario.push(Acao::RemoverChave(DESINSTALAR.into()));
        }
        let desinstalador = self.programa().join(DESINSTALADOR);
        let aspas = |p: &Path| format!("\"{}\"", p.display());
        let mut valores = vec![
            ("DisplayName", Valor::de_texto("Matiz")),
            ("DisplayVersion", Valor::de_texto(VERSAO)),
            ("Publisher", Valor::de_texto("Matiz")),
            ("DisplayIcon", Valor::de_texto(&self.programa().join("Matiz.exe").to_string_lossy())),
            ("InstallLocation", Valor::de_texto(&self.op.pasta.to_string_lossy())),
            ("InstallDate", Valor::de_texto(&win::agora()[..10].replace('-', ""))),
            ("UninstallString", Valor::de_texto(&aspas(&desinstalador))),
            ("QuietUninstallString", Valor::de_texto(&format!("{} --desinstalar", aspas(&desinstalador)))),
            ("EstimatedSize", Valor::de_numero(((self.carga.total + self.carga.inicio) / 1024) as u32)),
            ("NoModify", Valor::de_numero(1)),
            ("NoRepair", Valor::de_numero(1)),
        ];
        if let Some(p) = &self.permissoes_originais {
            valores.push(("PermissoesOriginais", Valor::de_texto(p)));
        }
        for (nome, v) in valores {
            mudar_valor(diario, DESINSTALAR, nome, Some(v))?;
        }
        if self.op.bloquear_signalrgb {
            if let Err(e) = self.tirar_signalrgb_do_inicio(diario) {
                self.avisar(format!("O início automático do SignalRGB não foi alterado: {}", e.texto), &e);
            }
        }
        Ok(())
    }

    /// Guarda primeiro, tira depois. Nao fecha nem desinstala o SignalRGB.
    fn tirar_signalrgb_do_inicio(&mut self, diario: &mut Vec<Acao>) -> Res<()> {
        let u = Usuario::da_area_de_trabalho()?;
        let valores = ambiente::inicio_do_signalrgb(&u);
        if valores.is_empty() {
            return Ok(());
        }
        let nomes: Vec<String> = valores.iter().map(|v| v.0.clone()).collect();
        let g = Guardado { sid: u.sid.clone(), valores };
        self.gravar_arquivo(diario, &self.dados().join(ARQUIVO_GUARDADO), g.escrever().as_bytes())?;
        diario.push(Acao::DevolverSignalRgb(g));
        u.como(|| {
            let k = Chave::abrir(HKEY_USERS, &ambiente::caminho_do_inicio(&u.sid), true).ok_or_else(|| Erro::windows("Não foi possível abrir o início automático do usuário."))?;
            nomes.iter().try_for_each(|n| k.apagar(n))
        })?;
        self.registrar(&format!("retirado do início do usuário: {}", nomes.join(", ")));
        Ok(())
    }

    fn criar_atalhos(&mut self, diario: &mut Vec<Acao>) -> Res<()> {
        // A atualizacao sozinha nao muda a pasta nem pergunta nada: os atalhos ficam exatamente como o usuario deixou.
        if let Origem::Servico { .. } = self.origem {
            return Ok(());
        }
        for (quer, lnk) in [(self.op.atalho_area, atalho::area_de_trabalho()?), (self.op.atalho_menu, atalho::menu_iniciar()?)] {
            let antes = ler_sem_seguir(&lnk).map(Bytes);
            if !quer && antes.is_none() {
                continue;
            }
            diario.push(Acao::RestaurarArquivo { caminho: lnk.clone(), antes });
            if quer {
                atalho::criar(&lnk, &self.programa().join("Matiz.exe"), &self.op.pasta, "Iluminação do computador")?;
            } else {
                fs::remove_file(&lnk).contexto("Não foi possível remover o atalho antigo.")?;
            }
        }
        Ok(())
    }

    /// Abre o Matiz em uma sessao, como o usuario dela. `janela`: argumentos da interface, se for para abri-la.
    fn abrir_em(&mut self, sessao: u32, bandeja: bool, janela: Option<&str>) -> Res<()> {
        let exe = self.programa().join(INTERFACE);
        let minha = win::sessao_do_processo(std::process::id());
        let (u, outra) = match self.origem {
            Origem::AreaDeTrabalho if minha == Some(sessao) => (Usuario::da_area_de_trabalho()?, false),
            Origem::AreaDeTrabalho => return Err(Erro::com("O Matiz de outro usuário conectado foi fechado. Ele volta quando essa pessoa abrir o Matiz ou entrar de novo.", format!("sessão {sessao}"))),
            Origem::Servico { sessao: pedida } => (Usuario::da_sessao(sessao, pedida == Some(sessao))?, true),
        };
        let abrir = |args: &str| if outra { u.abrir_na_sessao(&exe, args) } else { u.abrir(&exe, args) };
        if bandeja {
            abrir("--bandeja")?;
        }
        janela.map_or(Ok(()), abrir)?;
        self.registrar(&format!("aberto na sessão {sessao}: bandeja {bandeja}, janela {}", janela.is_some()));
        Ok(())
    }

    /// Ultima etapa. Nao abrir nao e falha: a versao nova ja esta instalada e funcionando.
    fn abrir_tudo(&mut self) {
        let lista = match self.origem {
            Origem::AreaDeTrabalho => {
                let minha = win::sessao_do_processo(std::process::id()).unwrap_or(0);
                let mut l: Vec<_> = self.reabrir.iter().filter(|r| r.sessao != minha).cloned().collect();
                l.push(Reabrir { sessao: minha, bandeja: true, janela: false });
                l
            }
            Origem::Servico { sessao: None } => {
                self.registrar("sem sessão indicada: nada foi aberto");
                vec![]
            }
            Origem::Servico { .. } => self.reabrir.clone(),
        };
        for r in lista {
            if let Err(e) = self.abrir_em(r.sessao, r.bandeja, r.janela.then_some("--atualizado")) {
                self.avisar(e.texto.clone(), &e);
            }
        }
    }

    fn avisar(&mut self, texto: String, e: &Erro) {
        self.registrar(&format!("aviso: {e}"));
        self.avisos.push(texto);
    }

    /// Depois do sucesso: apaga a versao anterior. Nada aqui pode transformar uma instalacao boa em falha.
    pub fn limpar(&mut self) {
        let mut restos: Vec<PathBuf> = self.antiga.take().into_iter().collect();
        if self.raiz_confiavel {
            // Sobras de uma execucao interrompida. So quando a pasta ja era trancada: assim fomos nos que criamos.
            let sobra = |n: &str| n.starts_with("programa.nova-") || n.starts_with("programa.antiga-");
            restos.extend(fs::read_dir(&self.op.pasta).into_iter().flatten().flatten().filter(|e| sobra(&e.file_name().to_string_lossy())).map(|e| e.path()));
            restos.dedup();
        }
        for r in restos {
            // Uma pasta que usuarios podiam alterar pode esconder links: apagar por dentro dela seria arriscado.
            if let Some(p) = seguranca::conferir_arvore(&r, &self.regras).first() {
                self.registrar(&format!("guardado sem apagar: {} ({p})", r.display()));
                continue;
            }
            for s in remover_programa(&r) {
                self.registrar(&format!("não é do Matiz ou está em uso, ficou em {s}"));
            }
        }
    }

    pub fn anotar(&mut self, linha: &str) {
        self.registrar(linha);
    }

    pub fn linhas(&self) -> &[String] {
        &self.linhas
    }

    /// Guarda o registro em `dados\registros`; se ela nao existir (instalacao desfeita), na pasta temporaria.
    pub fn guardar_registro(&self) -> Option<PathBuf> {
        guardar_registro(&self.op.pasta, &self.regras, &self.linhas)
    }
}

pub fn comando_da_bandeja(raiz: &Path) -> String {
    format!("\"{}\" --bandeja", raiz.join(PROGRAMA).join("Matiz.exe").display())
}

pub fn guardar_registro(raiz: &Path, regras: &Regras, linhas: &[String]) -> Option<PathBuf> {
    let texto = linhas.join("\r\n") + "\r\n";
    let pasta = raiz.join(DADOS).join("registros");
    if seguranca::problema(&pasta, regras).is_none() {
        let destino = pasta.join("instalacao.log");
        let grande = fs::metadata(&destino).is_ok_and(|m| m.len() > 1024 * 1024);
        let aberto = fs::OpenOptions::new().create(true).append(!grande).write(true).truncate(grande).open(&destino);
        if aberto.and_then(|mut f| f.write_all(texto.as_bytes())).is_ok() {
            return Some(destino);
        }
    }
    // Nome imprevisivel e create_new: na pasta temporaria do usuario ninguem desvia esta escrita.
    let destino = std::env::temp_dir().join(format!("matiz-instalacao-{}.log", win::unico()));
    fs::OpenOptions::new().create_new(true).write(true).open(&destino).and_then(|mut f| f.write_all(texto.as_bytes())).ok().map(|_| destino)
}

/// Texto novo do config.json e se o anterior estava ilegivel.
fn nova_configuracao(atual: Option<&[u8]>, iniciar: bool) -> (String, bool) {
    let mudar = |t: &str| json::definir(t, "preferencias", "iniciar_com_windows", iniciar);
    let padrao = || mudar("{}").unwrap_or_default();
    match atual {
        None => (padrao(), false),
        Some(b) => match std::str::from_utf8(b).ok().and_then(mudar) {
            Some(t) => (t, false),
            None => (padrao(), true),
        },
    }
}

/// Garante que tudo chegou ao disco antes de a versao antiga sair do lugar. Em paralelo, o Windows junta as descargas:
/// com o disco ocupado, uma de cada vez somava varios segundos por arquivo.
fn descarregar(arquivos: Vec<File>) -> Res<()> {
    for grupo in arquivos.chunks(16) {
        std::thread::scope(|s| {
            let todos: Vec<_> = grupo.iter().map(|f| s.spawn(|| f.sync_all())).collect();
            todos.into_iter().try_for_each(|t| t.join().unwrap_or_else(|_| Err(std::io::Error::other("interrompido"))))
        })
        .contexto("Não foi possível gravar os arquivos no disco.")?;
    }
    Ok(())
}

fn gravar_novo(destino: &Path, conteudo: &[u8], regras: &Regras) -> Res<()> {
    let mut f = seguranca::criar_arquivo(destino, &regras.arquivo())?;
    f.write_all(conteudo).and_then(|_| f.sync_all()).contexto(format!("Não foi possível gravar {}.", destino.display()))
}

/// Le um arquivo comum, pequeno, sem seguir link.
fn ler_sem_seguir(p: &Path) -> Option<Vec<u8>> {
    use std::os::windows::fs::OpenOptionsExt;
    let f = fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(p).ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() || e_desvio(&m) || m.len() > MAX_CONFIG {
        return None;
    }
    let mut v = Vec::new();
    f.take(MAX_CONFIG).read_to_end(&mut v).ok()?;
    Some(v)
}

/// Grava ou apaga um valor em HKLM, guardando o anterior.
fn mudar_valor(diario: &mut Vec<Acao>, chave: &str, nome: &str, v: Option<Valor>) -> Res<()> {
    let k = Chave::abrir(HKEY_LOCAL_MACHINE, chave, true).ok_or_else(|| Erro::windows("Não foi possível escrever no registro do Windows."))?;
    let antes = k.ler(nome);
    if antes == v {
        return Ok(());
    }
    diario.push(Acao::RestaurarValor { chave: chave.into(), nome: nome.into(), antes });
    match v {
        Some(v) => k.gravar(nome, &v),
        None => k.apagar(nome),
    }
}

/// Devolve ao inicio do usuario o que foi guardado, sem passar por cima de algo que ele ja tenha recolocado.
pub fn devolver_signalrgb(g: &Guardado) -> Res<()> {
    let u = Usuario::da_area_de_trabalho()?;
    if u.sid != g.sid {
        return Err(Erro::novo("O início automático do SignalRGB pertence a outra conta do Windows e não foi devolvido."));
    }
    u.como(|| {
        let k = Chave::abrir(HKEY_USERS, &ambiente::caminho_do_inicio(&u.sid), true).ok_or_else(|| Erro::windows("Não foi possível devolver o início automático do SignalRGB."))?;
        g.valores.iter().filter(|(n, _)| k.ler(n).is_none()).try_for_each(|(n, v)| k.gravar(n, v))
    })
}

/// Apaga de uma pasta `programa` so o que o instalador colocou. Devolve o que sobrou.
pub fn remover_programa(programa: &Path) -> Vec<String> {
    let Ok(m) = fs::symlink_metadata(programa) else { return vec![] };
    if e_desvio(&m) {
        // Remove o link, nunca o destino.
        return fs::remove_dir(programa).err().map(|e| format!("{}: {e}", programa.display())).into_iter().collect();
    }
    let lista = ler_sem_seguir(&programa.join(LISTA)).and_then(|b| String::from_utf8(b).ok()).unwrap_or_else(|| {
        ["Matiz.exe", "MatizServico.exe", "LEIA-ME.txt", "modulos/SmbusPIIX4.bin", "modulos/SmbusI801.bin", DESINSTALADOR, LISTA].join("\n")
    });
    let mut pastas: Vec<PathBuf> = vec![];
    for nome in lista.lines().filter(|n| carga::nome_valido(n) && *n != LISTA) {
        let alvo = programa.join(nome.replace('/', "\\"));
        let acima: Vec<&Path> = alvo.ancestors().skip(1).take_while(|p| *p != programa).collect();
        if acima.iter().any(|p| fs::symlink_metadata(p).is_ok_and(|m| e_desvio(&m))) {
            continue;
        }
        for p in acima {
            if !pastas.iter().any(|x| x == p) {
                pastas.push(p.into());
            }
        }
        if alvo.symlink_metadata().is_ok() {
            let _ = insistir(|| fs::remove_file(&alvo));
        }
    }
    pastas.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for p in pastas {
        let _ = insistir(|| match fs::remove_dir(&p) {
            // Pasta com coisa alheia fica: nao adianta insistir.
            Err(e) if e.raw_os_error() == Some(145) && tem_arquivo(&p) => Ok(()),
            r => r,
        });
    }
    // A lista sai por ultimo: se algo falhar, uma nova tentativa ainda sabe o que apagar.
    if !sobras(programa).iter().any(|s| !s.ends_with(LISTA)) {
        let _ = insistir(|| fs::remove_file(programa.join(LISTA)));
        let _ = insistir(|| fs::remove_dir(programa));
    }
    sobras(programa)
}

fn tem_arquivo(p: &Path) -> bool {
    fs::read_dir(p).is_ok_and(|mut e| e.next().is_some())
}

fn sobras(p: &Path) -> Vec<String> {
    fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path().display().to_string()).collect()
}

fn remover_arvore(p: &Path) -> Res<()> {
    match insistir(|| fs::remove_dir_all(p)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(Erro::com(format!("Não foi possível apagar {}.", p.display()), e)),
        _ => Ok(()),
    }
}

impl Executor for Instalador {
    type Acao = Acao;

    fn executar(&mut self, etapa: Etapa, diario: &mut Vec<Acao>, avanco: &mut dyn FnMut(f32, &str)) -> Res<()> {
        match etapa {
            Etapa::Conferir => self.conferir(avanco),
            Etapa::Proteger => self.proteger(diario),
            Etapa::Copiar => self.copiar(diario, avanco),
            Etapa::Parar => self.parar(diario),
            Etapa::Trocar => self.trocar(diario),
            Etapa::Dados => self.preparar_dados(diario),
            Etapa::Servico => {
                // Ultima conferencia antes de o Windows passar a executar estes arquivos como SYSTEM.
                let mut problemas: Vec<String> = seguranca::problema(&self.op.pasta, &self.regras).into_iter().collect();
                problemas.extend(seguranca::conferir_arvore(&self.programa(), &self.regras));
                problemas.extend(seguranca::conferir_arvore(&self.dados(), &self.regras));
                if !problemas.is_empty() {
                    return Err(Erro::com("A pasta ficou desprotegida durante a instalação, então o serviço não foi criado.", problemas.join("; ")));
                }
                self.registrar_servico(diario)
            }
            Etapa::Registro => self.registrar_no_windows(diario),
            Etapa::Atalhos => self.criar_atalhos(diario),
            Etapa::Iniciar => {
                diario.push(Acao::PararServico);
                servico::iniciar()
            }
            Etapa::Abrir => {
                self.abrir_tudo();
                Ok(())
            }
        }
    }

    fn desfazer(&mut self, acao: &Acao) -> Res<()> {
        match acao {
            Acao::RemoverRaiz(p) => insistir(|| fs::remove_dir(p)).contexto(format!("Não foi possível apagar {}.", p.display())),
            Acao::RestaurarRaiz { pasta, sddl } => seguranca::restaurar(pasta, sddl),
            Acao::RemoverArvore(p) => remover_arvore(p),
            Acao::VoltarPasta { guardada, atual } => {
                remover_arvore(atual)?;
                renomear(guardada, atual)
            }
            Acao::Religar { servico, reabrir } => {
                let ligou = if *servico { servico::iniciar() } else { Ok(()) };
                // Mesmo com o servico parado a interface volta: ela mostra o problema e tenta liga-lo.
                if self.origem != (Origem::Servico { sessao: None }) {
                    for r in reabrir {
                        if let Err(e) = self.abrir_em(r.sessao, r.bandeja, r.janela.then_some("")) {
                            self.avisar(e.texto.clone(), &e);
                        }
                    }
                }
                ligou
            }
            Acao::RestaurarArquivo { caminho, antes } => match antes {
                Some(b) => fs::write(caminho, &b.0).contexto(format!("Não foi possível restaurar {}.", caminho.display())),
                None => match fs::remove_file(caminho) {
                    Err(e) if e.kind() != ErrorKind::NotFound => Err(Erro::com(format!("Não foi possível apagar {}.", caminho.display()), e)),
                    _ => Ok(()),
                },
            },
            Acao::RemoverServico => servico::remover(),
            Acao::RestaurarServico(c) => servico::instalar(c),
            Acao::RestaurarValor { chave, nome, antes } => {
                let k = Chave::abrir(HKEY_LOCAL_MACHINE, chave, true).ok_or_else(|| Erro::windows("Não foi possível restaurar o registro do Windows."))?;
                match antes {
                    Some(v) => k.gravar(nome, v),
                    None => k.apagar(nome),
                }
            }
            Acao::RemoverChave(c) => apagar_arvore(HKEY_LOCAL_MACHINE, c),
            Acao::DevolverSignalRgb(g) => devolver_signalrgb(g),
            Acao::PararServico => {
                win::fechar_so(&self.programa(), |p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(INTERFACE)))?;
                servico::parar()?;
                win::fechar_processos_em(&self.programa()).map(|_| ())
            }
        }
    }

    fn registrar(&mut self, linha: &str) {
        self.linhas.push(format!("{} {linha}", win::agora()));
    }
}

/// Pasta pedida, respeitando a instalacao que ja existe: duas copias disputariam o mesmo servico e as mesmas luzes.
pub fn escolher_pasta(pedida: Option<&Path>, existente: Option<&ambiente::Instalado>) -> Res<PathBuf> {
    let pedida = pedida.map(|p| pasta::interpretar(&p.to_string_lossy(), &ambiente::sistema())).transpose()?;
    match (pedida, existente) {
        (Some(p), Some(i)) if !iguais(&p, &i.pasta) => {
            Err(Erro::com("O Matiz já está instalado em outra pasta. Desinstale-o antes, ou atualize onde ele está.", i.pasta.display()))
        }
        (_, Some(i)) => Ok(i.pasta.clone()),
        (Some(p), None) => Ok(p),
        (None, None) => Ok(pasta::PADRAO.into()),
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::plano::conduzir;
    use crate::seguranca::testes::{Temporaria, usuario};
    use Etapa::*;

    fn arquivos(versao: &str) -> Vec<(String, Vec<u8>)> {
        let mut v = vec![
            ("Matiz.exe".to_string(), format!("MZ interface {versao}").into_bytes()),
            ("MatizServico.exe".into(), vec![9; 700_000]),
            ("modulos/SmbusPIIX4.bin".into(), vec![1, 2, 3]),
            ("licencas/crates/x.txt".into(), versao.into()),
        ];
        if versao == "2" {
            v.push(("novo.txt".into(), b"novo".to_vec()));
        }
        v
    }

    fn instalador(t: &Temporaria, versao: &str, iniciar: bool) -> Instalador {
        let exe = t.0.join(format!("instalador-{}.exe", win::unico()));
        let mut v = b"MZ instalador".to_vec();
        carga::anexar(&mut v, &arquivos(versao)).unwrap();
        fs::write(&exe, v).unwrap();
        let mut f = File::open(&exe).unwrap();
        let c = carga::abrir(&mut f).unwrap();
        let op = Opcoes { pasta: t.0.join("Matiz"), iniciar_com_windows: iniciar, atalho_area: false, atalho_menu: false, bloquear_signalrgb: false };
        Instalador::novo(op, Regras::de_teste(usuario(), true), (f, c), false)
    }

    /// Etapas que so mexem em arquivos: nao dependem de administrador.
    const SO_ARQUIVOS: [Etapa; 5] = [Proteger, Copiar, Parar, Trocar, Dados];

    fn rodar(i: &mut Instalador) {
        if let Err(f) = conduzir(&SO_ARQUIVOS, i, &mut |_| {}) {
            panic!("{f:?}");
        }
        i.limpar();
    }

    fn retrato(p: &Path) -> Vec<(String, Vec<u8>)> {
        let mut v = vec![];
        for e in fs::read_dir(p).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                v.push((e.path().display().to_string(), vec![]));
                v.extend(retrato(&e.path()));
            } else {
                v.push((e.path().display().to_string(), fs::read(e.path()).unwrap()));
            }
        }
        v.sort();
        v
    }

    fn nomes(p: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(p).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn instala_atualiza_e_remove() {
        let t = Temporaria::nova();
        let raiz = t.0.join("Matiz");
        rodar(&mut instalador(&t, "2", true));
        assert_eq!(nomes(&raiz), ["dados", "programa"]);
        assert_eq!(nomes(&raiz.join("programa")), ["Desinstalar.exe", "Matiz.exe", "MatizServico.exe", "arquivos.txt", "licencas", "modulos", "novo.txt"]);
        assert_eq!(fs::read(raiz.join("programa/Desinstalar.exe")).unwrap(), b"MZ instalador");
        assert_eq!(fs::read_to_string(raiz.join("dados/config.json")).unwrap(), r#"{"preferencias": {"iniciar_com_windows": true}}"#);

        // O usuario configurou as luzes; a atualizacao so pode mexer no inicio.
        fs::write(raiz.join("dados/config.json"), "{\"ligado\":false,\n \"preferencias\":{\"fps\":45,\"iniciar_com_windows\":true}}").unwrap();
        rodar(&mut instalador(&t, "1", false));
        assert_eq!(nomes(&raiz), ["dados", "programa"], "sem restos da versao anterior");
        assert!(!raiz.join("programa/novo.txt").exists());
        assert_eq!(fs::read(raiz.join("programa/Matiz.exe")).unwrap(), b"MZ interface 1");
        assert_eq!(fs::read_to_string(raiz.join("dados/config.json")).unwrap(), "{\"ligado\":false,\n \"preferencias\":{\"fps\":45,\"iniciar_com_windows\":false}}");

        // O que nao e nosso fica, e e relatado.
        fs::write(raiz.join("programa/modulos/meu.txt"), "x").unwrap();
        let s = remover_programa(&raiz.join("programa"));
        assert!(s.iter().any(|x| x.ends_with("modulos")), "{s:?}");
        assert_eq!(nomes(&raiz.join("programa/modulos")), ["meu.txt"]);
        assert!(!raiz.join("programa/Matiz.exe").exists());
        fs::remove_file(raiz.join("programa/modulos/meu.txt")).unwrap();
        assert_eq!(remover_programa(&raiz.join("programa")), Vec::<String>::new());
        assert!(!raiz.join("programa").exists());
    }

    /// Falha depois de cada etapa, com e sem versao anterior: tudo volta byte a byte.
    #[test]
    fn desfaz_de_verdade_em_qualquer_ponto() {
        struct Sabotado(Instalador, Etapa);
        impl Executor for Sabotado {
            type Acao = Acao;
            fn executar(&mut self, e: Etapa, d: &mut Vec<Acao>, a: &mut dyn FnMut(f32, &str)) -> Res<()> {
                self.0.executar(e, d, a)?;
                if self.1 == e { Err(Erro::novo("sabotado")) } else { Ok(()) }
            }
            fn desfazer(&mut self, a: &Acao) -> Res<()> {
                self.0.desfazer(a)
            }
            fn registrar(&mut self, l: &str) {
                self.0.registrar(l)
            }
        }
        for ja_instalado in [false, true] {
            for ponto in SO_ARQUIVOS {
                let t = Temporaria::nova();
                let raiz = t.0.join("Matiz");
                if ja_instalado {
                    rodar(&mut instalador(&t, "1", true));
                }
                let novo = instalador(&t, "2", false);
                let antes = retrato(&t.0);
                let f = conduzir(&SO_ARQUIVOS, &mut Sabotado(novo, ponto), &mut |_| {}).unwrap_err();
                assert_eq!(f.pendencias, Vec::<String>::new());
                assert_eq!(raiz.exists(), ja_instalado);
                assert!(retrato(&t.0) == antes, "instalado={ja_instalado} falha apos {ponto:?}");
            }
        }
    }

    /// Cenario desta maquina: C:\Matiz ja existe, aberta a qualquer usuario, com `desenvolvimento` dentro.
    #[test]
    fn pasta_aberta_com_itens_plantados() {
        let t = Temporaria::nova();
        let raiz = t.0.join("Matiz");
        fs::create_dir_all(&raiz).unwrap();
        // Como em C:\: usuarios autenticados com Modificar, herdado por tudo que for criado.
        let g = std::process::Command::new("icacls").arg(&raiz).args(["/grant", "*S-1-5-11:(OI)(CI)(M)"]).output().unwrap();
        assert!(g.status.success());
        for p in ["desenvolvimento/codigo", "programa/modulos", "dados", "alvo"] {
            fs::create_dir_all(raiz.join(p)).unwrap();
        }
        fs::write(raiz.join("desenvolvimento/codigo/a.rs"), "meu").unwrap();
        fs::write(raiz.join("programa/Matiz.exe"), "plantado").unwrap();
        fs::write(raiz.join("programa/version.dll"), "plantada").unwrap();
        fs::write(raiz.join("dados/config.json"), r#"{"ligado":true}"#).unwrap();
        fs::write(raiz.join("alvo/segredo.txt"), "intacto").unwrap();
        // `registros` como junction faria o servico SYSTEM gravar em outro lugar.
        let j = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(raiz.join(r"dados\registros")).arg(raiz.join("alvo")).output().unwrap();
        assert!(j.status.success());

        let mut i = instalador(&t, "1", true);
        rodar(&mut i);
        let regras = Regras::de_teste(usuario(), true);
        assert!(i.permissoes_originais.is_some());
        assert_eq!(seguranca::conferir_arvore(&raiz.join("programa"), &regras), Vec::<String>::new());
        assert_eq!(seguranca::conferir_arvore(&raiz.join("dados"), &regras), Vec::<String>::new());
        assert!(!raiz.join("programa/version.dll").exists(), "nada do que estava antes continua em programa");
        assert_eq!(fs::read(raiz.join("programa/Matiz.exe")).unwrap(), b"MZ interface 1");
        assert!(fs::read_to_string(raiz.join("dados/config.json")).unwrap().contains(r#""ligado":true"#), "configuracao aproveitada");
        assert_eq!(fs::read_to_string(raiz.join("alvo/segredo.txt")).unwrap(), "intacto");
        assert_eq!(fs::read_to_string(raiz.join("desenvolvimento/codigo/a.rs")).unwrap(), "meu");
        let guardados = nomes(&raiz);
        assert!(guardados.iter().any(|n| n.starts_with("dados.antigos-")) && guardados.iter().any(|n| n.starts_with("programa.antiga-")), "{guardados:?}");
        fs::remove_dir(raiz.join(guardados.iter().find(|n| n.starts_with("dados.antigos-")).unwrap()).join("registros")).unwrap();
    }

    #[test]
    fn reabre_o_que_estava_aberto_em_cada_sessao() {
        let a = |nome: &str, sessao, comando: Option<&str>| win::Aberto { caminho: Path::new(r"C:\Matiz\programa").join(nome), sessao, comando: comando.map(String::from) };
        let exe = r#""C:\Matiz\programa\Matiz.exe""#;
        let abertos = [
            a("MatizServico.exe", 0, Some("x")),
            a("Matiz.exe", 1, Some(&format!("{exe} --bandeja"))),
            a("matiz.exe", 1, Some(exe)),
            a("Matiz.exe", 2, Some(&format!("{exe} --bandeja"))),
            a("Matiz.exe", 3, None),
            a("Matiz.exe", 4, None),
        ];
        let r = |sessao, bandeja, janela| Reabrir { sessao, bandeja, janela };
        assert_eq!(o_que_reabrir(&abertos, Some(3)), [r(1, true, true), r(2, true, false), r(3, true, true), r(4, true, false)]);
        assert_eq!(o_que_reabrir(&abertos[..1], Some(1)), []);
        assert_eq!(o_que_reabrir(&abertos[2..3], None), [r(1, false, true)]);
    }

    /// O instalador automatico roda de dentro de `dados\atualizacao`: nem o sucesso nem o desfazer podem toca-lo.
    #[test]
    fn atualizacao_a_partir_de_dados() {
        struct Quebra(Instalador);
        impl Executor for Quebra {
            type Acao = Acao;
            fn executar(&mut self, e: Etapa, d: &mut Vec<Acao>, a: &mut dyn FnMut(f32, &str)) -> Res<()> {
                self.0.executar(e, d, a)?;
                if e == Dados { Err(Erro::novo("sabotado")) } else { Ok(()) }
            }
            fn desfazer(&mut self, a: &Acao) -> Res<()> {
                self.0.desfazer(a)
            }
            fn registrar(&mut self, l: &str) {
                self.0.registrar(l)
            }
        }
        let t = Temporaria::nova();
        let raiz = t.0.join("Matiz");
        rodar(&mut instalador(&t, "1", true));
        let config = raiz.join("dados/config.json");
        let meu = "{\"preferencias\":{\"iniciar_com_windows\":true},\"futuro\":[1]}";
        fs::write(&config, meu).unwrap();
        let mexido = fs::metadata(&config).unwrap().modified().unwrap();
        let pasta = raiz.join("dados/atualizacao");
        fs::create_dir(&pasta).unwrap();
        let exe = pasta.join("InstalarMatiz.exe");
        fs::copy(win::pasta_do_windows().join(r"System32\PING.EXE"), &exe).unwrap();
        let mut rodando = std::process::Command::new(&exe).args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();

        let mut q = Quebra(instalador(&t, "2", true));
        q.0.origem = Origem::Servico { sessao: None };
        let falhou = conduzir(&SO_ARQUIVOS, &mut q, &mut |_| {}).unwrap_err();
        let depois_da_falha = (fs::read(raiz.join("programa/Matiz.exe")).unwrap(), exe.exists());

        let mut i = instalador(&t, "2", true);
        i.origem = Origem::Servico { sessao: None };
        rodar(&mut i);
        let vivo = rodando.try_wait().unwrap().is_none();
        rodando.kill().unwrap();
        rodando.wait().unwrap();
        assert_eq!(falhou.pendencias, Vec::<String>::new());
        assert_eq!(depois_da_falha, (b"MZ interface 1".to_vec(), true));
        assert!(vivo && exe.exists());
        assert_eq!(fs::read(raiz.join("programa/Matiz.exe")).unwrap(), b"MZ interface 2");
        assert_eq!(nomes(&raiz), ["dados", "programa"]);
        assert_eq!(fs::read_to_string(&config).unwrap(), meu);
        assert_eq!(fs::metadata(&config).unwrap().modified().unwrap(), mexido, "sem mudanca, o arquivo nem e regravado");
    }

    #[test]
    fn configuracao() {
        assert_eq!(nova_configuracao(None, false), (r#"{"preferencias": {"iniciar_com_windows": false}}"#.into(), false));
        assert!(nova_configuracao(Some(b"{ quebrado"), true).1);
        assert!(nova_configuracao(Some(&[0xFF, 0xFE]), true).1);
        assert!(!nova_configuracao(Some(b"{}"), true).1);
    }

    #[test]
    fn registro_vai_para_a_pasta_temporaria_quando_nao_ha_dados() {
        let t = Temporaria::nova();
        let p = guardar_registro(&t.0, &Regras::producao(), &["linha".into()]).unwrap();
        assert!(!p.starts_with(&t.0));
        assert_eq!(fs::read_to_string(&p).unwrap(), "linha\r\n");
        fs::remove_file(p).unwrap();
    }

    #[test]
    fn nao_instala_duas_copias() {
        let i = ambiente::Instalado { pasta: r"C:\Matiz".into(), versao: "1.0.0".into() };
        assert!(escolher_pasta(Some(Path::new(r"C:\Outra")), Some(&i)).is_err());
        assert_eq!(escolher_pasta(Some(Path::new(r"c:\matiz\")), Some(&i)).unwrap(), Path::new(r"C:\Matiz"));
        assert_eq!(escolher_pasta(None, None).unwrap(), Path::new(pasta::PADRAO));
        assert_eq!(comando_da_bandeja(Path::new(r"C:\Matiz")), r#""C:\Matiz\programa\Matiz.exe" --bandeja"#);
    }
}
