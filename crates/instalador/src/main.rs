//! InstalarMatiz.exe: instala, atualiza e remove o Matiz. Sem carga no fim do arquivo, e so o desinstalador.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod ambiente;
mod atalho;
mod atualizar;
mod carga;
mod desinstalar;
mod erro;
mod icone;
mod instalar;
mod json;
mod linha;
mod pasta;
mod plano;
mod png;
mod registro;
mod resumo;
mod seguranca;
mod servico;
mod silencioso;
mod tela;
mod tema;
mod usuario;
mod win;

use linha::Modo;
use std::process::ExitCode;
use tela::Tela;

fn main() -> ExitCode {
    win::preparar_processo();
    let modo = match linha::interpretar(std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned())) {
        Ok(Modo::Janela) => return janela(),
        // Antes de tocar no console: este modo nao pode depender de nada de quem o abriu.
        Ok(Modo::Atualizar { sessao }) => return atualizar::executar(sessao).into(),
        Ok(m) => m,
        Err(e) => {
            win::ligar_console();
            eprintln!("{e}\n\n{}", linha::USO);
            return silencioso::USO_ERRADO.into();
        }
    };
    win::ligar_console();
    // Dois instaladores ao mesmo tempo desfariam o trabalho um do outro.
    if matches!(modo, Modo::Instalar { .. } | Modo::Desinstalar { .. }) && win::outro_instalador() {
        eprintln!("O instalador do Matiz já está aberto.");
        return silencioso::FALHOU.into();
    }
    match modo {
        Modo::Janela | Modo::Atualizar { .. } => silencioso::OK,
        Modo::Instalar { pasta, iniciar } => silencioso::instalar(pasta.as_deref(), iniciar),
        Modo::Desinstalar { manter_dados } => silencioso::desinstalar(manter_dados),
        Modo::Verificar { pasta } => silencioso::verificar(pasta.as_deref()),
        Modo::Previa { tela, capturar } => previa(&tela, capturar),
    }
    .into()
}

fn janela() -> ExitCode {
    if win::outro_instalador() {
        win::mensagem("O instalador do Matiz já está aberto.");
        return silencioso::FALHOU.into();
    }
    let tem_carga = match instalar::abrir_carga() {
        Ok(_) => true,
        Err(carga::Erro::Ausente) => false,
        Err(e) => {
            win::mensagem(&format!("Não dá para continuar: {e}.\n\nCopie ou baixe o InstalarMatiz.exe de novo."));
            return silencioso::CARGA_INVALIDA.into();
        }
    };
    if !tem_carga && desinstalar::localizar().is_none() {
        win::mensagem("O Matiz não está instalado, e este arquivo não traz os programas para instalar.");
        return silencioso::CARGA_INVALIDA.into();
    }
    let tela = if tem_carga { Tela::Inicio } else { Tela::ConfirmarRemocao { apagar_dados: false } };
    abrir(tela, ambiente::detectar(), tem_carga, false, None)
}

fn abrir(tela: Tela, a: ambiente::Ambiente, tem_carga: bool, previa: bool, capturar: Option<std::path::PathBuf>) -> ExitCode {
    match tela::executar(tela, a, tem_carga, previa, capturar) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            win::mensagem(&format!("Não foi possível abrir a janela. O driver de vídeo pode estar desatualizado.\n\nVocê ainda pode instalar por um Terminal de administrador com:\nInstalarMatiz.exe --instalar\n\nDetalhe: {e}"));
            silencioso::FALHOU.into()
        }
    }
}

/// So no executavel de teste: o que vai para o usuario nao tem modo que grave arquivo em caminho escolhido.
fn previa(nome: &str, capturar: Option<std::path::PathBuf>) -> u8 {
    if !cfg!(sem_admin) {
        eprintln!("As prévias só existem na versão compilada com MATIZ_SEM_ADMIN=1.");
        return silencioso::USO_ERRADO;
    }
    let Some((tela, a, tem_carga)) = tela::previa(nome) else {
        eprintln!("Telas: {}", tela::PREVIAS);
        return silencioso::USO_ERRADO;
    };
    match tela::executar(tela, a, tem_carga, true, capturar) {
        Ok(()) => silencioso::OK,
        Err(e) => {
            eprintln!("{e}");
            silencioso::FALHOU
        }
    }
}