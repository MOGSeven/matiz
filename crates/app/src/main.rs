//! Matiz.exe: a interface (sem argumentos) e o icone perto do relogio (`--bandeja`).
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod arte;
mod atualizador;
mod barra;
mod bandeja;
mod bateria;
mod captura;
mod componentes;
mod comunicacao;
mod contagem;
mod editor;
mod estudio;
mod icones;
mod jogo;
mod logo;
mod luz;
mod menu;
mod modelo;
mod paginas;
mod pintura;
mod previa;
mod seletor_cor;
mod simulacao;
mod telinha;
mod tema;
mod verificacao;
mod win;

fn main() {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    if argumentos.iter().any(|a| a == "--bandeja") {
        bandeja::executar(&argumentos);
        return;
    }
    let opcoes = captura::Opcoes::ler(&argumentos);
    if let (Some(nome), Some(arquivo)) = (&opcoes.telinha, &opcoes.captura) {
        let ok = telinha::fotografar(nome, opcoes.escala.unwrap_or(1.0), arquivo);
        std::process::exit(i32::from(!ok));
    }
    if let Err(erro) = app::executar(opcoes) {
        win::mensagem("O Matiz não conseguiu abrir", &format!("Não foi possível criar a janela. Atualize o driver de vídeo e tente de novo.\n\nDetalhe: {erro}"));
    }
}