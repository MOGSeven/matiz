#[path = "../../recursos/embutir.rs"]
mod embutir;

fn main() {
    println!("cargo:rerun-if-env-changed=MATIZ_SEM_ADMIN");
    println!("cargo:rustc-check-cfg=cfg(sem_admin)");
    // Versao so para testar telas: nao pede elevacao e, por isso mesmo, nao consegue instalar nada.
    let sem_admin = std::env::var_os("MATIZ_SEM_ADMIN").is_some_and(|v| v == "1");
    if sem_admin {
        println!("cargo:rustc-cfg=sem_admin");
    }
    // O instalador roda elevado a partir de Downloads: DLLs so podem vir de System32, nunca da pasta dele.
    println!("cargo:rustc-link-arg-bins=-Wl,-Xlink=-dependentloadflag:0x800");
    embutir::embutir(&embutir::Executavel { arquivo: "InstalarMatiz.exe", descricao: "Instalador do Matiz", administrador: !sem_admin });
}
