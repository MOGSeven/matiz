//! Erro com duas faces: a frase para a pessoa e o detalhe tecnico para copiar.
use std::fmt::Display;

#[derive(Debug, Clone, PartialEq)]
pub struct Erro {
    pub texto: String,
    pub detalhe: String,
}

pub type Res<T> = Result<T, Erro>;

impl Erro {
    pub fn novo(texto: impl Into<String>) -> Self {
        Self { texto: texto.into(), detalhe: String::new() }
    }

    pub fn com(texto: impl Into<String>, detalhe: impl Display) -> Self {
        Self { texto: texto.into(), detalhe: detalhe.to_string() }
    }

    /// Usa o ultimo erro do Windows como detalhe: chamar logo depois da funcao que falhou.
    pub fn windows(texto: impl Into<String>) -> Self {
        Self::com(texto, std::io::Error::last_os_error())
    }

    pub fn codigo(texto: impl Into<String>, codigo: u32) -> Self {
        Self::com(texto, std::io::Error::from_raw_os_error(codigo as i32))
    }
}

impl Display for Erro {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.detalhe.as_str() {
            "" => write!(f, "{}", self.texto),
            d => write!(f, "{} [{d}]", self.texto),
        }
    }
}

pub trait Contexto<T> {
    fn contexto(self, texto: impl Into<String>) -> Res<T>;
}

impl<T, E: Display> Contexto<T> for Result<T, E> {
    fn contexto(self, texto: impl Into<String>) -> Res<T> {
        self.map_err(|e| Erro::com(texto, e))
    }
}