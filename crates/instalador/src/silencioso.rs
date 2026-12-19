//! Modos sem janela: `--instalar`, `--desinstalar` e `--verificar`.
use crate::ambiente;
use crate::instalar::{self, Instalador, Opcoes};
use crate::seguranca::Regras;
use crate::{carga, desinstalar, plano, win};
use std::path::Path;

pub const OK: u8 = 0;
pub const FALHOU: u8 = 1;
pub const USO_ERRADO: u8 = 2;
pub const SEM_ADMINISTRADOR: u8 = 3;
pub const CARGA_INVALIDA: u8 = 4;

fn exige_administrador() -> Option<u8> {
    (!win::elevado()).then(|| {
        eprintln!("É preciso executar como administrador.");
        SEM_ADMINISTRADOR
    })
}

fn opcoes(pasta: Option<&Path>) -> crate::erro::Res<(Opcoes, bool)> {
    let a = ambiente::detectar();
    let op = Opcoes {
        pasta: instalar::escolher_pasta(pasta, a.instalado.as_ref())?,
        iniciar_com_windows: a.iniciar_com_windows,
        atalho_area: a.atalho_area,
        atalho_menu: a.atalho_menu,
        // Mexer em outro programa exige um clique na janela.
        bloquear_signalrgb: false,
    };
    Ok((op, a.instalado.is_some()))
}

pub fn instalar(pasta: Option<&Path>, iniciar: bool) -> u8 {
    if let Some(c) = exige_administrador() {
        return c;
    }
    let origem = match instalar::abrir_carga() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return CARGA_INVALIDA;
        }
    };
    let (op, existe) = match opcoes(pasta) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return FALHOU;
        }
    };
    let mut i = Instalador::novo(op, Regras::producao(), origem, existe);
    let mut ultima = None;
    let r = plano::conduzir(&plano::montar(iniciar), &mut i, &mut |p| {
        if ultima.replace(p.etapa) != Some(p.etapa) {
            println!("[{:>3.0}%] {}", p.fracao * 100.0, p.etapa.titulo());
        }
    });
    if r.is_ok() {
        i.limpar();
    }
    let registro = i.guardar_registro();
    for a in &i.avisos {
        println!("aviso: {a}");
    }
    if let Some(p) = registro {
        println!("registro: {}", p.display());
    }
    match r {
        Ok(()) => {
            println!("Matiz instalado.");
            OK
        }
        Err(f) => {
            eprintln!("Falhou em \"{}\": {}", f.etapa.titulo(), f.erro);
            eprintln!("{}", if f.pendencias.is_empty() { "Tudo foi desfeito.".into() } else { format!("Não foi possível desfazer: {}", f.pendencias.join("; ")) });
            FALHOU
        }
    }
}

pub fn desinstalar(manter_dados: bool) -> u8 {
    if let Some(c) = exige_administrador() {
        return c;
    }
    let Some(raiz) = desinstalar::localizar() else {
        eprintln!("O Matiz não está instalado.");
        return FALHOU;
    };
    match desinstalar::executar(&raiz, manter_dados, &mut |n| println!("{}", desinstalar::PASSOS[n])) {
        Ok(r) => {
            r.linhas.iter().for_each(|l| println!("{l}"));
            if r.avisos.is_empty() { OK } else { FALHOU }
        }
        Err(e) => {
            eprintln!("{e}");
            FALHOU
        }
    }
}

/// So leitura: confere a carga, a pasta e mostra o que seria feito.
pub fn verificar(pasta: Option<&Path>) -> u8 {
    let (mut exe, c) = match instalar::abrir_carga() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return CARGA_INVALIDA;
        }
    };
    if let Err(e) = carga::conferir(&mut exe, &c) {
        eprintln!("{e}");
        return CARGA_INVALIDA;
    }
    let (op, existe) = match opcoes(pasta) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return FALHOU;
        }
    };
    println!("Arquivos conferidos: {} itens, {} bytes.\n{}", c.itens.len(), c.total, instalar::plano_em_texto(&op, &c, existe));
    match instalar::validar_pasta(&op.pasta, existe) {
        Ok(()) => {
            println!("A pasta pode ser usada.");
            OK
        }
        Err(e) => {
            eprintln!("A pasta não pode ser usada: {e}");
            FALHOU
        }
    }
}
