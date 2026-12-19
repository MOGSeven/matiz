//! Pasta do instalador baixado. O servico e SYSTEM: se um usuario comum puder criar ou trocar algo aqui, vira
//! administrador. Por isso a pasta so aceita SYSTEM e Administradores, nao pode ser um desvio para outro lugar, e o
//! arquivo conferido fica travado ate o processo iniciar.
use crate::win::{utf16, utf16_do_caminho};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, GetDiskFreeSpaceExW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
    FILE_SHARE_READ, FILE_SHARE_WRITE, READ_CONTROL,
};

const NOME: &str = "atualizacao";
/// Dono SYSTEM; acesso total so para SYSTEM e Administradores; nada herdado de cima.
pub const PERMISSOES: &str = "O:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

pub struct Cofre {
    caminho: PathBuf,
    /// Sem compartilhar exclusao: enquanto existir, ninguem renomeia nem troca a pasta.
    _trava: File,
}

impl Cofre {
    /// Abre a pasta se ela estiver exatamente como deve; senao, apaga e cria de novo.
    pub fn abrir(dados: &Path, permissoes: &str) -> io::Result<Self> {
        let caminho = std::path::absolute(dados)?.join(NOME);
        let esperado = normalizar(permissoes)?;
        if let Ok(c) = Self::conferir(&caminho, &esperado) {
            return Ok(c);
        }
        limpar(dados)?;
        criar_pasta(&caminho, permissoes)?;
        Self::conferir(&caminho, &esperado)
    }

    fn conferir(caminho: &Path, esperado: &str) -> io::Result<Self> {
        let trava = OpenOptions::new()
            .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | READ_CONTROL)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(caminho)?;
        let a = trava.metadata()?.file_attributes();
        if a & FILE_ATTRIBUTE_REPARSE_POINT != 0 || a & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(io::Error::other("a pasta de atualização é um desvio para outro lugar"));
        }
        if permissoes_de(&trava)? != *esperado {
            return Err(io::Error::other("a pasta de atualização não está protegida"));
        }
        Ok(Self { caminho: caminho.into(), _trava: trava })
    }

    /// Arquivo novo, com nome nosso e so para nos. As permissoes vem da pasta.
    pub fn criar(&self, nome: &str) -> io::Result<(PathBuf, File)> {
        let p = self.caminho.join(nome);
        let f = OpenOptions::new().write(true).create_new(true).share_mode(0).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&p)?;
        Ok((p, f))
    }

    /// Reabre so para leitura, sem deixar ninguem escrever, renomear ou apagar enquanto o handle existir. O Windows nao
    /// executa um arquivo aberto para escrita, entao o handle de `criar` precisa fechar antes; o que for conferido por
    /// este aqui e o que sera executado.
    pub fn travar(&self, arquivo: &Path) -> io::Result<File> {
        let f = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(arquivo)?;
        let a = f.metadata()?.file_attributes();
        if a & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 {
            return Err(io::Error::other("o instalador baixado foi trocado por um desvio"));
        }
        Ok(f)
    }

    /// Espaco livre no disco da pasta.
    pub fn livre(&self) -> Option<u64> {
        let mut n = 0;
        // SAFETY: caminho terminado em zero; so a primeira saida e pedida.
        (unsafe { GetDiskFreeSpaceExW(utf16_do_caminho(&self.caminho).as_ptr(), &mut n, null_mut(), null_mut()) } != 0).then_some(n)
    }
}

/// Apaga a pasta e o que sobrou nela. Um desvio e apagado sem entrar no destino. Um instalador ainda rodando continua la
/// ate a proxima limpeza.
pub fn limpar(dados: &Path) -> io::Result<()> {
    let p = dados.join(NOME);
    let m = match fs::symlink_metadata(&p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        m => m?,
    };
    let pasta = m.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0;
    match (pasta, m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0) {
        (true, true) => fs::remove_dir(&p),
        (true, false) => fs::remove_dir_all(&p),
        (false, _) => fs::remove_file(&p),
    }
}

/// Descritor alocado pelo Windows.
struct Descritor(PSECURITY_DESCRIPTOR);

impl Drop for Descritor {
    fn drop(&mut self) {
        // SAFETY: alocado com LocalAlloc pelo sistema e liberado uma unica vez.
        unsafe { LocalFree(self.0) };
    }
}

fn de_texto(sddl: &str) -> io::Result<Descritor> {
    let mut d = null_mut();
    // SAFETY: texto terminado em zero; `d` passa a ser de `Descritor`.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(utf16(sddl).as_ptr(), SDDL_REVISION_1, &mut d, null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Descritor(d))
}

/// Texto que o proprio Windows produz, para comparar duas descricoes sem interpretar cada permissao.
fn em_texto(d: &Descritor) -> io::Result<String> {
    let mut t = null_mut();
    // SAFETY: descritor valido; `t` e um texto terminado em zero, copiado e liberado aqui.
    unsafe {
        if ConvertSecurityDescriptorToStringSecurityDescriptorW(d.0, SDDL_REVISION_1, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut t, null_mut()) == 0 {
            return Err(io::Error::last_os_error());
        }
        let n = (0..).take_while(|&i| *t.add(i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(t, n));
        LocalFree(t.cast());
        // "AI" so registra que a heranca ja foi processada; nao muda quem pode o que.
        Ok(s.replace("D:PAI(", "D:P("))
    }
}

fn normalizar(sddl: &str) -> io::Result<String> {
    em_texto(&de_texto(sddl)?)
}

fn permissoes_de(f: &File) -> io::Result<String> {
    let mut d = null_mut();
    // SAFETY: handle aberto com READ_CONTROL; `d` passa a ser de `Descritor`.
    let r = unsafe { GetSecurityInfo(f.as_raw_handle(), SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, null_mut(), null_mut(), null_mut(), null_mut(), &mut d) };
    if r != 0 {
        return Err(io::Error::from_raw_os_error(r as i32));
    }
    em_texto(&Descritor(d))
}

fn criar_pasta(p: &Path, sddl: &str) -> io::Result<()> {
    let d = de_texto(sddl)?;
    let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: d.0, bInheritHandle: 0 };
    // SAFETY: caminho e descritor vivos durante a chamada. Falha se algo ja existir com o nome, o que e desejado.
    if unsafe { CreateDirectoryW(utf16_do_caminho(p).as_ptr(), &sa) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
pub mod testes {
    use super::*;
    use crate::win::sid_do_usuario;
    use crate::win::testes::Pasta;
    use std::io::{Read, Write};
    use windows_sys::Win32::Security::{SetKernelObjectSecurity, PROTECTED_DACL_SECURITY_INFORMATION};
    use windows_sys::Win32::Storage::FileSystem::WRITE_DAC;

    /// O teste roda sem elevacao: o proprio usuario faz o papel de SYSTEM.
    pub fn permissoes() -> String {
        let eu = sid_do_usuario().unwrap();
        format!("O:{eu}D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{eu})")
    }

    fn juncao(de: &Path, para: &Path) {
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(de).arg(para).output().unwrap().status.success());
    }

    #[test]
    fn pasta_insegura_ou_desviada_e_recriada() {
        let p = Pasta::nova("cofre");
        let c = Cofre::abrir(&p.0, &permissoes()).unwrap();
        let (arquivo, mut f) = c.criar("a.exe").unwrap();
        f.write_all(b"oi").unwrap();
        drop(f);
        assert!(c.criar("a.exe").is_err(), "nunca reaproveita um arquivo existente");
        assert!(fs::rename(p.0.join(NOME), p.0.join("outra")).is_err(), "travada enquanto aberta");
        drop(c);
        // Ja protegida: reaproveita. Criada por outro, com a heranca comum: refaz vazia.
        drop(Cofre::abrir(&p.0, &permissoes()).unwrap());
        assert!(arquivo.exists());
        limpar(&p.0).unwrap();
        fs::create_dir(p.0.join(NOME)).unwrap();
        fs::write(&arquivo, b"plantado").unwrap();
        drop(Cofre::abrir(&p.0, &permissoes()).unwrap());
        assert!(!arquivo.exists());
        // Desvio: some o desvio, nunca o que esta do outro lado.
        limpar(&p.0).unwrap();
        let alvo = p.0.join("alvo");
        fs::create_dir(&alvo).unwrap();
        fs::write(alvo.join("importante.txt"), b"x").unwrap();
        juncao(&p.0.join(NOME), &alvo);
        let c = Cofre::abrir(&p.0, &permissoes()).unwrap();
        c.criar("b.exe").unwrap();
        assert!(alvo.join("importante.txt").exists() && !alvo.join("b.exe").exists());
        drop(c);
        limpar(&p.0).unwrap();
        juncao(&p.0.join(NOME), &alvo);
        limpar(&p.0).unwrap();
        assert!(alvo.join("importante.txt").exists() && !p.0.join(NOME).exists());
        // Um arquivo com o nome da pasta tambem nao atrapalha.
        fs::write(p.0.join(NOME), b"x").unwrap();
        assert!(Cofre::abrir(&p.0, &permissoes()).unwrap().livre().unwrap() > 0);
    }

    /// O caso traicoeiro: um desvio com exatamente as permissoes certas.
    #[test]
    fn desvio_com_permissoes_perfeitas_tambem_e_recusado() {
        let p = Pasta::nova("cofre-desvio");
        let (alvo, desvio) = (p.0.join("alvo"), p.0.join(NOME));
        fs::create_dir(&alvo).unwrap();
        juncao(&desvio, &alvo);
        let d = de_texto(&permissoes()).unwrap();
        let abrir = |acesso| OpenOptions::new().access_mode(acesso).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(&desvio).unwrap();
        // SAFETY: handle com WRITE_DAC e descritor valido.
        assert!(unsafe { SetKernelObjectSecurity(abrir(WRITE_DAC).as_raw_handle(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, d.0) } != 0);
        let esperado = normalizar(&permissoes()).unwrap();
        assert_eq!(permissoes_de(&abrir(READ_CONTROL)).unwrap(), esperado, "so o desvio o denuncia");
        assert!(Cofre::conferir(&desvio, &esperado).is_err());
        let c = Cofre::abrir(&p.0, &permissoes()).unwrap();
        c.criar("a.exe").unwrap();
        assert_eq!(fs::read_dir(&alvo).unwrap().count(), 0, "nada foi parar do outro lado");
    }

    #[test]
    fn arquivo_travado_nao_muda_e_ainda_pode_ser_lido() {
        let p = Pasta::nova("cofre-trava");
        let c = Cofre::abrir(&p.0, &permissoes()).unwrap();
        let (a, mut f) = c.criar("a.exe").unwrap();
        assert!(c.travar(&a).is_err(), "aberto para escrita");
        f.write_all(b"conferido").unwrap();
        drop(f);
        let mut t = c.travar(&a).unwrap();
        assert!(OpenOptions::new().write(true).open(&a).is_err() && fs::remove_file(&a).is_err() && fs::rename(&a, a.with_extension("x")).is_err());
        let mut s = String::new();
        t.read_to_string(&mut s).unwrap();
        assert_eq!((s.as_str(), fs::read(&a).unwrap().as_slice()), ("conferido", &b"conferido"[..]));
        // Um desvio no lugar do arquivo nao e seguido.
        juncao(&c.caminho.join("desvio.exe"), &p.0);
        assert!(c.travar(&c.caminho.join("desvio.exe")).is_err());
        fs::remove_dir(c.caminho.join("desvio.exe")).unwrap();
    }

    #[test]
    fn permissao_de_producao_so_tem_system_e_administradores() {
        let t = normalizar(PERMISSOES).unwrap();
        assert_eq!(t, "O:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
        assert!(normalizar("O:SYD:(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)").unwrap() != t, "sem protecao contra heranca nao serve");
    }
}
