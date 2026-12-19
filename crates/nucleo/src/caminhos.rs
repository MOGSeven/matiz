//! Todos os arquivos do Matiz ficam dentro de uma unica pasta raiz (padrao C:\Matiz).
use std::path::PathBuf;

/// Executaveis moram em `<raiz>\programa`. Fora dela (desenvolvimento), usa MATIZ_RAIZ ou a pasta do executavel.
pub fn raiz() -> PathBuf {
    let pasta = std::env::current_exe().ok().and_then(|e| e.parent().map(PathBuf::from)).unwrap_or_default();
    if pasta.file_name().is_some_and(|n| n.eq_ignore_ascii_case("programa")) {
        if let Some(pai) = pasta.parent() {
            return pai.to_path_buf();
        }
    }
    std::env::var_os("MATIZ_RAIZ").map(PathBuf::from).unwrap_or(pasta)
}

pub fn programa() -> PathBuf {
    raiz().join("programa")
}

/// Modulos assinados do PawnIO (SmbusPIIX4.bin, SmbusI801.bin).
pub fn modulos() -> PathBuf {
    programa().join("modulos")
}

pub fn dados() -> PathBuf {
    raiz().join("dados")
}

pub fn config() -> PathBuf {
    dados().join("config.json")
}

pub fn registros() -> PathBuf {
    dados().join("registros")
}