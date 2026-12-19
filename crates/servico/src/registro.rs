//! Registro em arquivo: pequeno, sem dados pessoais e sem repetir o mesmo erro para sempre.
use crate::win::{data_hora, trancar};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const TAMANHO_MAX: u64 = 512 * 1024;
const REPETIR_APOS: Duration = Duration::from_secs(600);
const LEMBRAR: usize = 64;

struct Recente {
    mensagem: String,
    em: Instant,
    omitidas: u32,
}

pub struct Registro {
    arquivo: PathBuf,
    anterior: PathBuf,
    /// Modo console: mostra tambem na tela.
    eco: bool,
    recentes: Mutex<Vec<Recente>>,
}

static GLOBAL: OnceLock<Registro> = OnceLock::new();

pub fn iniciar(pasta: &Path, eco: bool) {
    let _ = GLOBAL.set(Registro::novo(pasta, eco));
    // O servico nao tem console: sem isto, a mensagem de um panico capturado se perderia.
    std::panic::set_hook(Box::new(|p| {
        let local = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let motivo = p.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.payload().downcast_ref::<String>().cloned());
        anotar(format!("pânico em {local}: {}", motivo.unwrap_or_default()));
    }));
}

pub fn anotar(mensagem: impl Into<String>) {
    if let Some(r) = GLOBAL.get() {
        r.escrever(mensagem.into());
    }
}

impl Registro {
    pub fn novo(pasta: &Path, eco: bool) -> Self {
        let _ = fs::create_dir_all(pasta);
        Self { arquivo: pasta.join("matiz.log"), anterior: pasta.join("matiz.1.log"), eco, recentes: Mutex::default() }
    }

    pub fn escrever(&self, mensagem: String) {
        let mensagem = mensagem.replace(['\r', '\n'], " ");
        // O cadeado cobre tambem a escrita, para a rotacao nao disputar com outra thread.
        let mut recentes = trancar(&self.recentes);
        let mut sufixo = String::new();
        if let Some(i) = recentes.iter().position(|r| r.mensagem == mensagem) {
            if recentes[i].em.elapsed() < REPETIR_APOS {
                recentes[i].omitidas += 1;
                return;
            }
            let r = recentes.remove(i);
            if r.omitidas > 0 {
                sufixo = format!(" (repetida {} vezes desde a última linha igual)", r.omitidas);
            }
        }
        if recentes.len() >= LEMBRAR {
            recentes.remove(0);
        }
        let linha = format!("{} {mensagem}{sufixo}\r\n", data_hora());
        recentes.push(Recente { mensagem, em: Instant::now(), omitidas: 0 });
        if self.eco {
            // `print!` entraria em panico com a saida fechada.
            let _ = std::io::stdout().write_all(linha.as_bytes());
        }
        if fs::metadata(&self.arquivo).is_ok_and(|m| m.len() >= TAMANHO_MAX) {
            let _ = fs::rename(&self.arquivo, &self.anterior);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.arquivo) {
            let _ = f.write_all(linha.as_bytes());
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::win::testes::Pasta;

    #[test]
    fn nao_repete_e_roda_o_arquivo() {
        let p = Pasta::nova("registro");
        let r = Registro::novo(&p.0, false);
        for _ in 0..50 {
            r.escrever("mesmo erro\nem duas linhas".into());
        }
        assert_eq!(fs::read_to_string(p.0.join("matiz.log")).unwrap().lines().count(), 1);

        let grande = "x".repeat(1000);
        for i in 0..1200 {
            r.escrever(format!("{i} {grande}"));
        }
        let tamanho = |n: &str| fs::metadata(p.0.join(n)).unwrap().len();
        assert!(tamanho("matiz.log") <= TAMANHO_MAX + 2000);
        assert!(tamanho("matiz.1.log") <= TAMANHO_MAX + 2000);
        assert_eq!(fs::read_dir(&p.0).unwrap().count(), 2);
    }
}
