//! Remocao. Diferente da instalacao, nao volta atras: depois de parar o servico, faz o maximo e relata o que faltou.
use crate::ambiente::{self, ARQUIVO_GUARDADO, Guardado};
use crate::erro::{Contexto, Erro, Res};
use crate::instalar::{DESINSTALADOR, devolver_signalrgb, guardar_registro, remover_programa};
use crate::pasta::{self, DADOS, PROGRAMA, dentro_de};
use crate::registro::{Chave, DESINSTALAR, HKEY_LOCAL_MACHINE, HKEY_USERS, INICIAR, apagar_arvore};
use crate::seguranca::{self, Regras};
use crate::usuario::Usuario;
use crate::win::{self, insistir};
use crate::{atalho, servico};
use std::fs;
use std::path::{Path, PathBuf};

pub const PASSOS: [&str; 6] = [
    "Parando o serviço e fechando o Matiz",
    "Removendo o serviço",
    "Removendo atalhos e registros",
    "Apagando o programa",
    "Cuidando das configurações",
    "Conferindo a pasta",
];

#[derive(Clone, Debug, Default)]
pub struct Relatorio {
    pub avisos: Vec<String>,
    /// Sobrou algo em uso, que o Windows apaga ao reiniciar.
    pub reiniciar: bool,
    pub linhas: Vec<String>,
}

impl Relatorio {
    fn tentar(&mut self, o_que: &str, r: Res<()>) {
        match r {
            Ok(()) => self.linhas.push(format!("{} {o_que}: ok", win::agora())),
            Err(e) => {
                self.linhas.push(format!("{} {o_que}: {e}", win::agora()));
                self.avisos.push(e.texto);
            }
        }
    }
}

/// Pasta a remover: a registrada no Windows ou, se o registro sumiu, aquela de onde este desinstalador foi aberto.
pub fn localizar() -> Option<PathBuf> {
    ambiente::instalado().map(|i| i.pasta).or_else(|| {
        let exe = std::env::current_exe().ok()?;
        let programa = exe.parent()?;
        (e_desinstalador(&exe) && programa.file_name()?.eq_ignore_ascii_case(PROGRAMA)).then(|| programa.parent().map(PathBuf::from)).flatten()
    })
}

pub fn e_desinstalador(exe: &Path) -> bool {
    exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case(DESINSTALADOR))
}

pub fn executar(raiz: &Path, manter_dados: bool, avisar: &mut dyn FnMut(usize)) -> Res<Relatorio> {
    let regras = Regras::producao();
    let mut r = Relatorio { linhas: vec![format!("{} desinstalação de {}", win::agora(), raiz.display())], ..Default::default() };
    let programa = raiz.join(PROGRAMA);
    let dados = raiz.join(DADOS);

    avisar(0);
    let nosso = servico::consultar(servico::NOME)?.is_some_and(|c| dentro_de(&c.executavel(), raiz) || !c.executavel().exists());
    if nosso {
        servico::parar()?;
    }
    win::fechar_processos_em(&programa)?;

    avisar(1);
    if nosso {
        r.tentar("serviço", servico::remover());
    }

    avisar(2);
    r.tentar("início com o Windows", apagar_inicio(raiz));
    for lnk in [atalho::area_de_trabalho(), atalho::menu_iniciar()] {
        r.tentar("atalho", lnk.and_then(|p| apagar_arquivo(&p)));
    }
    let guardado = dados.join(ARQUIVO_GUARDADO);
    if let Some(g) = fs::read_to_string(&guardado).ok().as_deref().and_then(Guardado::ler) {
        let devolvido = devolver_signalrgb(&g);
        let ok = devolvido.is_ok();
        r.tentar("início do SignalRGB devolvido", devolvido);
        if ok {
            let _ = fs::remove_file(&guardado);
        }
    }
    let originais = Chave::abrir(HKEY_LOCAL_MACHINE, DESINSTALAR, false).and_then(|k| k.texto("PermissoesOriginais"));

    avisar(3);
    let mut movido = None;
    if let Ok(exe) = std::env::current_exe() {
        if dentro_de(&exe, &programa) {
            match aposentar(&exe, raiz, &regras) {
                Ok(p) => movido = Some(p),
                Err(e) => r.tentar("desinstalador em uso", Err(e)),
            }
        }
    }
    let sobrou = remover_programa(&programa);
    if !sobrou.is_empty() {
        r.tentar("programa", Err(Erro::com(format!("Ficaram arquivos em {}. Apague-os à mão, se quiser.", programa.display()), sobrou.join("; "))));
    }

    avisar(4);
    if !manter_dados {
        r.tentar("configurações", apagar_dados(raiz));
        r.tentar("avisos dispensados", apagar_preferencias_do_usuario());
    }

    avisar(5);
    r.tentar("registro do Windows", apagar_arvore(HKEY_LOCAL_MACHINE, DESINSTALAR));
    // Se o desinstalador precisou ficar na raiz, ela so esvazia ao reiniciar.
    let na_raiz = movido.as_ref().is_some_and(|p| dentro_de(p, raiz));
    r.reiniciar = na_raiz;
    r.tentar("pasta", finalizar_raiz(raiz, originais.as_deref(), na_raiz));
    if dados.is_dir() {
        guardar_registro(raiz, &regras, &r.linhas);
    }
    Ok(r)
}

/// Avisos que o usuario dispensou na interface. Apagados com as permissoes dele, nao com as do instalador.
fn apagar_preferencias_do_usuario() -> Res<()> {
    let u = Usuario::da_area_de_trabalho()?;
    u.como(|| apagar_arvore(HKEY_USERS, &format!(r"{}\Software\Matiz", u.sid)))
}

fn apagar_inicio(raiz: &Path) -> Res<()> {
    let Some(k) = Chave::abrir(HKEY_LOCAL_MACHINE, INICIAR, true) else { return Ok(()) };
    match k.texto("Matiz") {
        // Uma entrada de mesmo nome que aponte para outro lugar nao e nossa.
        Some(v) if dentro_de(Path::new(v.trim_start_matches('"')), raiz) => k.apagar("Matiz"),
        _ => Ok(()),
    }
}

fn apagar_arquivo(p: &Path) -> Res<()> {
    match insistir(|| fs::remove_file(p)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Erro::com(format!("Não foi possível apagar {}.", p.display()), e)),
        _ => Ok(()),
    }
}

/// Apaga `dados` e as copias guardadas por instalacoes anteriores. remove_dir_all nao entra em links.
fn apagar_dados(raiz: &Path) -> Res<()> {
    for e in fs::read_dir(raiz).into_iter().flatten().flatten() {
        let nome = e.file_name().to_string_lossy().to_lowercase();
        if nome == DADOS || nome.starts_with("dados.antigos-") {
            insistir(|| fs::remove_dir_all(e.path())).contexto(format!("Não foi possível apagar {}.", e.path().display()))?;
        }
    }
    Ok(())
}

/// O executavel em uso nao pode ser apagado, mas pode ser movido no mesmo disco. Sai de `programa` para uma pasta
/// que so administradores alteram e e apagado quando o Windows reiniciar. O nome unico garante que uma reinstalacao
/// feita antes disso nao perca o desinstalador novo.
fn aposentar(exe: &Path, raiz: &Path, regras: &Regras) -> Res<PathBuf> {
    let id = win::unico();
    let temp = win::pasta_do_windows().join("Temp").join(format!("Matiz-{id}"));
    if seguranca::criar_pasta(&temp, &regras.pasta()).is_ok() {
        let destino = temp.join(DESINSTALADOR);
        if fs::rename(exe, &destino).is_ok() {
            win::apagar_ao_reiniciar(&destino)?;
            win::apagar_ao_reiniciar(&temp)?;
            return Ok(destino);
        }
        let _ = fs::remove_dir(&temp);
    }
    // Outro disco: fica na raiz ate reiniciar.
    let destino = raiz.join(format!("desinstalar-{id}.tmp"));
    win::renomear(exe, &destino)?;
    win::apagar_ao_reiniciar(&destino)?;
    Ok(destino)
}

/// Remove a raiz se ficou vazia. Se ha outras coisas dentro (como `desenvolvimento`), devolve as permissoes que ela
/// tinha antes do Matiz.
fn finalizar_raiz(raiz: &Path, originais: Option<&str>, remover_ao_reiniciar: bool) -> Res<()> {
    let restam: Vec<String> = fs::read_dir(raiz).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect();
    if restam.is_empty() {
        return match insistir(|| fs::remove_dir(raiz)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Erro::com(format!("A pasta {} ficou vazia, mas está em uso. Pode apagá-la depois.", raiz.display()), e)),
            _ => Ok(()),
        };
    }
    if restam.iter().any(|n| n == pasta::DESENVOLVIMENTO || !(n == DADOS || n == PROGRAMA || n.starts_with("desinstalar-"))) {
        if let Some(sddl) = originais {
            return seguranca::restaurar(raiz, sddl);
        }
    } else if remover_ao_reiniciar {
        // RemoveDirectory no boot so age se estiver vazia.
        return win::apagar_ao_reiniciar(raiz);
    }
    Ok(())
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::seguranca::testes::Temporaria;

    #[test]
    fn apaga_dados_mas_nao_o_resto() {
        let t = Temporaria::nova();
        for p in ["dados/registros", "dados.antigos-1", "desenvolvimento/codigo", "alvo"] {
            fs::create_dir_all(t.0.join(p)).unwrap();
        }
        fs::write(t.0.join("desenvolvimento/codigo/a.rs"), "x").unwrap();
        fs::write(t.0.join("alvo/b"), "x").unwrap();
        let j = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(t.0.join(r"dados\link")).arg(t.0.join("alvo")).output().unwrap();
        assert!(j.status.success());
        apagar_dados(&t.0).unwrap();
        assert!(!t.0.join("dados").exists() && !t.0.join("dados.antigos-1").exists());
        assert!(t.0.join("desenvolvimento/codigo/a.rs").exists());
        assert!(t.0.join("alvo/b").exists(), "nao segue junction");
    }

    #[test]
    fn raiz_so_some_vazia() {
        let t = Temporaria::nova();
        let raiz = t.0.join("Matiz");
        fs::create_dir_all(raiz.join("desenvolvimento")).unwrap();
        finalizar_raiz(&raiz, None, false).unwrap();
        assert!(raiz.join("desenvolvimento").is_dir());
        fs::remove_dir(raiz.join("desenvolvimento")).unwrap();
        finalizar_raiz(&raiz, None, false).unwrap();
        assert!(!raiz.exists());
        finalizar_raiz(&raiz, None, false).unwrap();
    }

    #[test]
    fn so_o_desinstalador_se_reconhece() {
        assert!(e_desinstalador(Path::new(r"C:\Matiz\programa\desinstalar.EXE")));
        assert!(!e_desinstalador(Path::new(r"C:\x\InstalarMatiz.exe")));
        // Os testes nao rodam de dentro de `programa`; sem instalacao registrada nao ha o que remover.
        assert!(ambiente::instalado().is_some() || localizar().is_none());
    }
}
