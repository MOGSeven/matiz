#[path = "../../recursos/embutir.rs"]
mod embutir;

fn main() {
    embutir::embutir(&embutir::Executavel { arquivo: "MatizServico.exe", descricao: "Matiz - Controle de iluminação", administrador: false });
}
