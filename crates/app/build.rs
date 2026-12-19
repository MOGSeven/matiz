#[path = "../../recursos/embutir.rs"]
mod embutir;

fn main() {
    embutir::embutir(&embutir::Executavel { arquivo: "Matiz.exe", descricao: "Matiz", administrador: false });
    // A bandeja nunca desenha com OpenGL; carregar a DLL so quando usada poupa dezenas de MB nela.
    println!("cargo:rustc-link-arg-bins=-Wl,--delayload=opengl32.dll");
    println!("cargo:rustc-link-arg-bins=-ldelayimp");
}
