//! Nucleo do Matiz: tipos, efeitos, configuracao e protocolo. Sem codigo de hardware e sem Win32.
pub mod atualizacao;
pub mod caminhos;
pub mod cliente;
pub mod compartilhar;
pub mod config;
pub mod cor;
pub mod efeitos;
pub mod modelo;
pub mod montagem;
pub mod relato;
pub mod presets;
pub mod protocolo;

pub use config::*;
pub use cor::Cor;
pub use modelo::*;
pub use protocolo::*;

pub const VERSAO: &str = env!("CARGO_PKG_VERSION");