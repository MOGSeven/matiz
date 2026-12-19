//! Incluido pelos build.rs: embute icone, versao e manifesto nos executaveis com o windres.
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Executavel {
    /// Nome do arquivo gerado, com extensao.
    pub arquivo: &'static str,
    pub descricao: &'static str,
    pub administrador: bool,
}

pub fn embutir(exe: &Executavel) {
    let recursos = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recursos");
    let icone = recursos.join("matiz.ico");
    println!("cargo:rerun-if-changed={}", icone.display());
    println!("cargo:rerun-if-changed={}", recursos.join("embutir.rs").display());
    println!("cargo:rerun-if-changed=build.rs");
    assert!(icone.is_file(), "falta {}: gere com `cargo run -p matiz-ferramenta -- icone recursos/matiz.ico`", icone.display());

    let saida = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let versao = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    gravar(&saida.join("matiz.manifest"), &manifesto(exe, &versao));
    gravar(&saida.join("matiz.rc"), &roteiro(exe, &versao, &icone, &saida.join("matiz.manifest")));

    let objeto = saida.join("recursos.o");
    let windres = localizar_windres();
    let r = Command::new(&windres).args(["-c", "65001", "-O", "coff", "-i"]).arg(saida.join("matiz.rc")).arg("-o").arg(&objeto).output();
    match r {
        Ok(s) if s.status.success() => {}
        Ok(s) => panic!("{} falhou ({}):\n{}", windres.display(), s.status, String::from_utf8_lossy(&s.stderr)),
        Err(e) => panic!("nao foi possivel executar {}: {e}. Use `. .\\ambiente.ps1` antes de compilar.", windres.display()),
    }
    println!("cargo:rustc-link-arg-bins={}", objeto.display());
}

fn gravar(caminho: &Path, texto: &str) {
    std::fs::write(caminho, texto).unwrap_or_else(|e| panic!("{}: {e}", caminho.display()));
}

fn localizar_windres() -> PathBuf {
    const NOME: &str = "x86_64-w64-mingw32-windres.exe";
    let portatil = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../ferramentas/mingw/bin").join(NOME);
    if portatil.is_file() {
        return portatil;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .flat_map(|p| [p.join(NOME), p.join("windres.exe")])
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("windres nao encontrado em {} nem no PATH", portatil.display()))
}

fn roteiro(exe: &Executavel, versao: &str, icone: &Path, manifesto: &Path) -> String {
    let caminho = |p: &Path| p.display().to_string().replace('\\', "/");
    let mut n: Vec<u16> = versao.split(['.', '-', '+']).map_while(|p| p.parse().ok()).take(4).collect();
    n.resize(4, 0);
    let virgulas = n.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
    let (arquivo, descricao) = (exe.arquivo, exe.descricao);
    let interno = arquivo.trim_end_matches(".exe");
    format!(
        r#"1 ICON "{}"
1 24 "{}"
1 VERSIONINFO
FILEVERSION {virgulas}
PRODUCTVERSION {virgulas}
FILEFLAGSMASK 0x3f
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "041604b0"
    BEGIN
      VALUE "CompanyName", "Matiz"
      VALUE "FileDescription", "{descricao}"
      VALUE "FileVersion", "{versao}"
      VALUE "InternalName", "{interno}"
      VALUE "OriginalFilename", "{arquivo}"
      VALUE "ProductName", "Matiz"
      VALUE "ProductVersion", "{versao}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0416, 0x04b0
  END
END
"#,
        caminho(icone),
        caminho(manifesto)
    )
}

fn manifesto(exe: &Executavel, versao: &str) -> String {
    let nivel = if exe.administrador { "requireAdministrator" } else { "asInvoker" };
    let interno = exe.arquivo.trim_end_matches(".exe");
    // A opengl32 do Windows procura a GLU32 na pasta do executavel. O instalador roda elevado de Downloads, onde
    // qualquer programa grava: sem isto, uma GLU32.dll plantada ali seria executada como administrador.
    let so_do_sistema = if exe.arquivo == "InstalarMatiz.exe" { r#"<file name="GLU32.dll" loadFrom="%SystemRoot%\system32\GLU32.dll"/>"# } else { "" };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Matiz.{interno}" version="{versao}.0" processorArchitecture="amd64"/>
  {so_do_sistema}
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="{nivel}" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/></application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="amd64" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>
"#
    )
}
