//! Linha de comando.
use std::path::PathBuf;

#[derive(Debug, PartialEq)]
pub enum Modo {
    Janela,
    Instalar { pasta: Option<PathBuf>, iniciar: bool },
    Desinstalar { manter_dados: bool },
    Verificar { pasta: Option<PathBuf> },
    /// Chamado pelo servico. `sessao`: a do usuario que pediu, para reabrir o Matiz nela.
    Atualizar { sessao: Option<u32> },
    /// So funciona no executavel de teste (MATIZ_SEM_ADMIN).
    Previa { tela: String, capturar: Option<PathBuf> },
}

pub const USO: &str = "\
InstalarMatiz.exe                                        abre a janela
InstalarMatiz.exe --instalar [--pasta X] [--sem-iniciar] instala ou atualiza sem janela
InstalarMatiz.exe --atualizar [--sessao n]               atualiza o que ja esta instalado, se esta versao for maior
InstalarMatiz.exe --desinstalar [--manter-dados]         remove sem janela
InstalarMatiz.exe --verificar [--pasta X]                confere os arquivos e mostra o plano, sem alterar nada";

pub fn interpretar(args: impl IntoIterator<Item = String>) -> Result<Modo, String> {
    let mut args = args.into_iter();
    let Some(modo) = args.next() else { return Ok(Modo::Janela) };
    let (mut pasta, mut capturar, mut sem_iniciar, mut manter, mut sessao) = (None, None, false, false, None);
    let tela = if modo == "--previa" { args.next().ok_or("--previa precisa do nome da tela")? } else { String::new() };
    while let Some(a) = args.next() {
        let mut caminho = |nome: &str| args.next().filter(|v| !v.starts_with("--")).map(PathBuf::from).ok_or(format!("{nome} precisa de um caminho"));
        match (modo.as_str(), a.as_str()) {
            ("--instalar" | "--verificar", "--pasta") => pasta = Some(caminho("--pasta")?),
            ("--instalar", "--sem-iniciar") => sem_iniciar = true,
            ("--desinstalar", "--manter-dados") => manter = true,
            ("--atualizar", "--sessao") => sessao = Some(args.next().and_then(|v| v.parse().ok()).ok_or("--sessao precisa de um número")?),
            ("--previa", "--capturar") => capturar = Some(caminho("--capturar")?),
            _ => return Err(format!("opção desconhecida para {modo}: {a}")),
        }
    }
    Ok(match modo.as_str() {
        "--instalar" => Modo::Instalar { pasta, iniciar: !sem_iniciar },
        "--desinstalar" => Modo::Desinstalar { manter_dados: manter },
        "--atualizar" => Modo::Atualizar { sessao },
        "--verificar" => Modo::Verificar { pasta },
        "--previa" => Modo::Previa { tela, capturar },
        _ => return Err(format!("opção desconhecida: {modo}")),
    })
}

#[cfg(test)]
mod testes {
    use super::*;

    fn i(t: &str) -> Result<Modo, String> {
        interpretar(t.split_whitespace().map(String::from))
    }

    #[test]
    fn modos() {
        assert_eq!(i(""), Ok(Modo::Janela));
        assert_eq!(i("--instalar"), Ok(Modo::Instalar { pasta: None, iniciar: true }));
        assert_eq!(i("--instalar --sem-iniciar --pasta D:\\Matiz"), Ok(Modo::Instalar { pasta: Some("D:\\Matiz".into()), iniciar: false }));
        assert_eq!(i("--desinstalar --manter-dados"), Ok(Modo::Desinstalar { manter_dados: true }));
        assert_eq!(i("--atualizar"), Ok(Modo::Atualizar { sessao: None }));
        assert_eq!(i("--atualizar --sessao 2"), Ok(Modo::Atualizar { sessao: Some(2) }));
        assert_eq!(i("--verificar"), Ok(Modo::Verificar { pasta: None }));
        assert_eq!(i("--previa fim --capturar a.png"), Ok(Modo::Previa { tela: "fim".into(), capturar: Some("a.png".into()) }));
    }

    /// Um erro de digitacao nao pode virar uma desinstalacao que apaga as configuracoes.
    #[test]
    fn opcao_errada_nao_passa() {
        for t in ["--atualizar --sessao", "--atualizar --sessao -1", "--atualizar --sessao x", "--atualizar --pasta C:\\x", "--desinstalar --manter-dado", "--desinstalar --sem-iniciar", "--instalar --pasta", "--instalar --pasta --sem-iniciar", "x", "--previa"] {
            assert!(i(t).is_err(), "{t}");
        }
    }
}