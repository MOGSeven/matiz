//! Permissoes de arquivos e pastas.
//!
//! O servico roda como SYSTEM a partir de `<pasta>\programa`. Se um usuario comum conseguir criar, trocar ou renomear
//! algo nesse caminho, vira administrador. Daqui saem as permissoes aplicadas e a conferencia de que elas valem.
use crate::erro::{Erro, Res};
use crate::win::{de_largo, e_desvio, largo, posse};
use std::fs::File;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_WRITE, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, GetKernelObjectSecurity, GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetSecurityDescriptorOwner,
    INHERIT_ONLY_ACE, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, SetKernelObjectSecurity,
    UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateDirectoryW, CreateFileW, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DELETE_CHILD,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_APPEND_DATA, FILE_WRITE_EA, GetFileInformationByHandle, GetFinalPathNameByHandleW, OPEN_EXISTING, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

pub const SYSTEM: &str = "S-1-5-18";
pub const ADMINISTRADORES: &str = "S-1-5-32-544";
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

/// Leitura e execucao, o mesmo que o Windows da a usuarios em Arquivos de Programas.
const LER_EXECUTAR: &str = "0x1200a9";

/// Quem e dono do que o instalador cria. Em producao, sempre Administradores; os testes rodam sem elevacao e usam o
/// proprio usuario, porque o Windows nao deixa um usuario comum dar posse a outro.
#[derive(Clone, Debug)]
pub struct Regras {
    dono: String,
    /// So nos testes de instalacao completa: SID que tambem recebe acesso total, ja que eles rodam sem elevacao.
    instalador: Option<String>,
}

impl Regras {
    pub fn producao() -> Self {
        Self { dono: ADMINISTRADORES.into(), instalador: None }
    }

    #[cfg(test)]
    pub fn de_teste(dono: String, com_acesso: bool) -> Self {
        Self { instalador: com_acesso.then(|| dono.clone()), dono }
    }

    fn montar(&self, heranca: &str) -> String {
        let extra = self.instalador.as_ref().map(|s| format!("(A;{heranca};FA;;;{s})")).unwrap_or_default();
        format!("O:{}D:P(A;{heranca};FA;;;SY)(A;{heranca};FA;;;BA)(A;{heranca};{LER_EXECUTAR};;;BU){extra}", self.dono)
    }

    /// Raiz: protegida e SEM heranca. Assim nada e propagado para `desenvolvimento`, que continua do usuario.
    /// `programa` e `dados` recebem as proprias permissoes explicitas.
    pub fn raiz(&self) -> String {
        self.montar("")
    }

    /// `programa` e `dados`: protegidas e herdadas por tudo que for criado dentro.
    pub fn pasta(&self) -> String {
        self.montar("OICI")
    }

    pub fn arquivo(&self) -> String {
        self.montar("")
    }

    fn confia_no_dono(&self, sid: &str) -> bool {
        sid == self.dono || sid == SYSTEM || sid == ADMINISTRADORES
    }
}

/// Descritor auto-relativo em memoria alinhada.
pub struct Descritor(Vec<u64>);

pub struct Permissao {
    pub sid: String,
    pub mascara: u32,
    /// So afeta filhos futuros, nao o proprio objeto.
    pub so_heranca: bool,
    pub concede: bool,
}

impl Descritor {
    pub fn de_sddl(texto: &str) -> Res<Self> {
        let (mut sd, mut n) = (null_mut(), 0);
        // SAFETY: em caso de sucesso `sd` aponta para `n` bytes alocados com LocalAlloc, copiados e liberados aqui.
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(largo(texto).as_ptr(), SDDL_REVISION_1, &mut sd, &mut n) == 0 {
                return Err(Erro::windows(format!("Permissões inválidas: {texto}")));
            }
            let mut v = vec![0u64; (n as usize).div_ceil(8)];
            std::ptr::copy_nonoverlapping(sd.cast::<u8>(), v.as_mut_ptr().cast(), n as usize);
            LocalFree(sd);
            Ok(Self(v))
        }
    }

    pub fn ler(objeto: HANDLE) -> Res<Self> {
        let partes = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let mut v = vec![0u64; 8192];
        let mut n = 0;
        // SAFETY: o tamanho informado e o do vetor; um descritor maior que 64 KiB nao existe (limite da ACL).
        match unsafe { GetKernelObjectSecurity(objeto, partes, v.as_mut_ptr().cast(), (v.len() * 8) as u32, &mut n) } {
            0 => Err(Erro::windows("Não foi possível ler as permissões.")),
            _ => Ok(Self(v)),
        }
    }

    pub fn ponteiro(&self) -> PSECURITY_DESCRIPTOR {
        self.0.as_ptr().cast_mut().cast()
    }

    /// Aplica dono e DACL so neste objeto. Diferente de SetNamedSecurityInfo, NAO propaga para o conteudo da pasta.
    pub fn aplicar(&self, objeto: HANDLE) -> Res<()> {
        let heranca = if self.protegido() { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
        let partes = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | heranca;
        // SAFETY: handle valido e descritor auto-relativo vivo durante a chamada.
        match unsafe { SetKernelObjectSecurity(objeto, partes, self.ponteiro()) } {
            0 => Err(Erro::windows("Não foi possível proteger a pasta.")),
            _ => Ok(()),
        }
    }

    pub fn sddl(&self) -> Res<String> {
        let mut p = null_mut();
        // SAFETY: em caso de sucesso `p` e um texto alocado com LocalAlloc, copiado e liberado aqui.
        unsafe {
            if ConvertSecurityDescriptorToStringSecurityDescriptorW(self.ponteiro(), SDDL_REVISION_1, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &mut p, null_mut()) == 0 {
                return Err(Erro::windows("Não foi possível ler as permissões."));
            }
            let t = de_largo(p);
            LocalFree(p.cast());
            Ok(t)
        }
    }

    pub fn protegido(&self) -> bool {
        let (mut controle, mut revisao) = (0, 0);
        // SAFETY: descritor valido; saidas locais.
        unsafe { GetSecurityDescriptorControl(self.ponteiro(), &mut controle, &mut revisao) != 0 && controle & SE_DACL_PROTECTED != 0 }
    }

    pub fn dono(&self) -> String {
        let (mut sid, mut padrao) = (null_mut(), 0);
        // SAFETY: o SID devolvido aponta para dentro do descritor, que vive em `self`.
        unsafe {
            GetSecurityDescriptorOwner(self.ponteiro(), &mut sid, &mut padrao);
            sid_texto(sid)
        }
    }

    /// `None` = DACL ausente ou nula, que no Windows significa acesso total para todos.
    pub fn permissoes(&self) -> Option<Vec<Permissao>> {
        let (mut existe, mut acl, mut padrao) = (0, null_mut::<ACL>(), 0);
        // SAFETY: a ACL e cada ACE apontam para dentro do descritor, validado pelo sistema ao ser lido ou convertido.
        unsafe {
            if GetSecurityDescriptorDacl(self.ponteiro(), &mut existe, &mut acl, &mut padrao) == 0 || existe == 0 || acl.is_null() {
                return None;
            }
            let mut lista = Vec::new();
            for i in 0..u32::from((*acl).AceCount) {
                let mut p = null_mut();
                if GetAce(acl, i, &mut p) == 0 {
                    return None;
                }
                let cabeca = *p.cast::<ACE_HEADER>();
                let ace = p.cast::<ACCESS_ALLOWED_ACE>();
                // 0 = concede, 1 = nega, 9 = concede com condicao (mesmo desenho). Outro tipo concessivo: assume o pior.
                let (sid, concede) = match cabeca.AceType {
                    0 | 9 => (sid_texto((&raw mut (*ace).SidStart).cast()), true),
                    1 | 6 | 10 | 12 => (String::new(), false),
                    _ => ("desconhecido".into(), true),
                };
                lista.push(Permissao { sid, mascara: (*ace).Mask, so_heranca: u32::from(cabeca.AceFlags) & INHERIT_ONLY_ACE != 0, concede });
            }
            Some(lista)
        }
    }

    /// Quem, fora SYSTEM, Administradores e TrustedInstaller, tem algum dos direitos de `mascara` sobre o objeto.
    fn estranhos_com(&self, mascara: u32) -> Vec<String> {
        let Some(lista) = self.permissoes() else { return vec!["todos (sem lista de permissões)".into()] };
        lista
            .into_iter()
            .filter(|p| p.concede && !p.so_heranca && p.mascara & mascara != 0)
            .filter(|p| ![SYSTEM, ADMINISTRADORES, TRUSTED_INSTALLER].contains(&p.sid.as_str()))
            .map(|p| p.sid)
            .collect()
    }
}

/// # Safety
/// `sid` precisa ser nulo ou apontar para um SID valido.
pub unsafe fn sid_texto(sid: PSID) -> String {
    let mut p = null_mut();
    // SAFETY: garantido por quem chama; o texto alocado e copiado e liberado.
    unsafe {
        if sid.is_null() || ConvertSidToStringSidW(sid, &mut p) == 0 {
            return String::new();
        }
        let t = de_largo(p);
        LocalFree(p.cast());
        t
    }
}

const TROCA_PERMISSAO: u32 = WRITE_DAC | WRITE_OWNER | GENERIC_ALL;
/// Qualquer forma de alterar um arquivo ou o conteudo de uma pasta.
const ALTERA: u32 = TROCA_PERMISSAO | DELETE | FILE_DELETE_CHILD | FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES | GENERIC_WRITE;

/// Abre sem seguir links e sem deixar ninguem renomear ou apagar o objeto enquanto o handle existir.
fn abrir(caminho: &Path, acesso: u32) -> Res<OwnedHandle> {
    let c = largo(caminho);
    // FILE_LIST_DIRECTORY e o que faz o modo de compartilhamento valer: so com leitura de atributos ele e ignorado.
    let acesso = acesso | FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | READ_CONTROL;
    // SAFETY: caminho terminado em zero; o handle devolvido passa a ser do OwnedHandle.
    let h = unsafe {
        CreateFileW(c.as_ptr(), acesso, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, null_mut())
    };
    posse(h, &format!("Não foi possível abrir {}.", caminho.display()))
}

fn informacoes(h: &OwnedHandle) -> Res<BY_HANDLE_FILE_INFORMATION> {
    // SAFETY: estrutura simples, preenchida pelo sistema em caso de sucesso.
    unsafe {
        let mut i = std::mem::zeroed();
        match GetFileInformationByHandle(h.as_raw_handle(), &mut i) {
            0 => Err(Erro::windows("Não foi possível consultar a pasta.")),
            _ => Ok(i),
        }
    }
}

fn caminho_real(h: &OwnedHandle) -> Res<PathBuf> {
    let mut b = vec![0u16; 1024];
    // SAFETY: o tamanho informado e o do vetor.
    let n = unsafe { GetFinalPathNameByHandleW(h.as_raw_handle(), b.as_mut_ptr(), b.len() as u32, 0) } as usize;
    if n == 0 || n >= b.len() {
        return Err(Erro::windows("Não foi possível confirmar o caminho da pasta."));
    }
    let t = String::from_utf16_lossy(&b[..n]);
    Ok(PathBuf::from(t.strip_prefix(r"\\?\").unwrap_or(&t)))
}

/// Uma pasta de verdade, no caminho que o texto diz: sem junction, link, unidade `subst` nem nome curto.
pub struct Pasta {
    h: OwnedHandle,
    caminho: PathBuf,
}

impl Pasta {
    pub fn abrir(caminho: &Path, acesso: u32) -> Res<Self> {
        let h = abrir(caminho, acesso)?;
        let i = informacoes(&h)?;
        let real = caminho_real(&h)?;
        if i.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !crate::pasta::iguais(&real, caminho) {
            return Err(Erro::com("Esse caminho passa por um atalho de pasta (link ou junção). Use o caminho verdadeiro.", real.display()));
        }
        if i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(Erro::com("Já existe um arquivo com esse nome. Escolha outra pasta.", caminho.display()));
        }
        Ok(Self { h, caminho: caminho.into() })
    }

    pub fn descritor(&self) -> Res<Descritor> {
        Descritor::ler(self.h.as_raw_handle())
    }
}

/// As pastas acima da escolhida precisam ser de confianca: quem renomeia `C:\X` troca tudo que ha em `C:\X\Matiz`.
pub fn conferir_ancestrais(pasta: &Path) -> Res<()> {
    for (nivel, ancestral) in pasta.ancestors().skip(1).enumerate() {
        if ancestral.as_os_str().is_empty() {
            break;
        }
        if nivel == 0 && !ancestral.is_dir() {
            return Err(Erro::com("A pasta de cima ainda não existe. Use um caminho como C:\\Matiz.", ancestral.display()));
        }
        let d = Pasta::abrir(ancestral, 0)?.descritor()?;
        if let Err(motivo) = ancestral_seguro(&d, ancestral.parent().is_none()) {
            return Err(Erro::com(
                "Essa pasta fica dentro de outra que qualquer programa pode alterar, e isso não é seguro para um serviço do Windows. Use uma pasta direto no disco, como C:\\Matiz.",
                format!("{}: {motivo}", ancestral.display()),
            ));
        }
    }
    Ok(())
}

fn ancestral_seguro(d: &Descritor, raiz_do_disco: bool) -> Result<(), String> {
    let dono = d.dono();
    if ![SYSTEM, ADMINISTRADORES, TRUSTED_INSTALLER].contains(&dono.as_str()) {
        return Err(format!("pertence a {dono}"));
    }
    // DELETE no proprio objeto permite renomea-lo; a raiz do disco nao pode ser renomeada.
    let perigo = TROCA_PERMISSAO | FILE_DELETE_CHILD | if raiz_do_disco { 0 } else { DELETE };
    match d.estranhos_com(perigo).as_slice() {
        [] => Ok(()),
        s => Err(format!("pode ser alterada por {}", s.join(", "))),
    }
}

/// Tranca uma pasta que ja existe e devolve as permissoes que ela tinha. Confere pelo mesmo handle que altera:
/// entre a verificacao e a troca ninguem consegue por outra pasta no lugar.
pub fn trancar_raiz(caminho: &Path, regras: &Regras) -> Res<String> {
    let p = Pasta::abrir(caminho, WRITE_DAC | WRITE_OWNER)?;
    let antes = p.descritor()?.sddl()?;
    Descritor::de_sddl(&regras.raiz())?.aplicar(p.h.as_raw_handle())?;
    conferir_objeto(&p.descritor()?, regras).map_err(|m| Erro::com("A pasta não aceitou a proteção.", format!("{}: {m}", p.caminho.display())))?;
    Ok(antes)
}

pub fn restaurar(caminho: &Path, sddl: &str) -> Res<()> {
    let p = Pasta::abrir(caminho, WRITE_DAC | WRITE_OWNER)?;
    Descritor::de_sddl(sddl)?.aplicar(p.h.as_raw_handle())
}

pub fn criar_pasta(caminho: &Path, sddl: &str) -> Res<()> {
    let d = Descritor::de_sddl(sddl)?;
    let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: d.ponteiro(), bInheritHandle: 0 };
    // SAFETY: caminho e descritor vivos durante a chamada. Falha se a pasta ja existir, o que e desejado.
    match unsafe { CreateDirectoryW(largo(caminho).as_ptr(), &sa) } {
        0 => Err(Erro::windows(format!("Não foi possível criar a pasta {}.", caminho.display()))),
        _ => Ok(()),
    }
}

/// Cria um arquivo que nao existia, ja com as permissoes finais.
pub fn criar_arquivo(caminho: &Path, sddl: &str) -> Res<File> {
    let d = Descritor::de_sddl(sddl)?;
    let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: d.ponteiro(), bInheritHandle: 0 };
    // SAFETY: caminho e descritor vivos durante a chamada; o handle passa a ser do File.
    let h = unsafe {
        CreateFileW(
            largo(caminho).as_ptr(),
            FILE_GENERIC_READ | FILE_GENERIC_WRITE,
            FILE_SHARE_READ,
            &sa,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    posse(h, &format!("Não foi possível criar o arquivo {}.", caminho.display())).map(File::from)
}

fn conferir_objeto(d: &Descritor, regras: &Regras) -> Result<(), String> {
    let dono = d.dono();
    if !regras.confia_no_dono(&dono) {
        return Err(format!("pertence a {dono}"));
    }
    let mut estranhos = d.estranhos_com(ALTERA);
    estranhos.retain(|s| Some(s) != regras.instalador.as_ref());
    if estranhos.is_empty() { Ok(()) } else { Err(format!("pode ser alterado por {}", estranhos.join(", "))) }
}

/// Problemas de um unico arquivo ou pasta, sem olhar o conteudo.
pub fn problema(caminho: &Path, regras: &Regras) -> Option<String> {
    let analisar = || -> Res<Result<(), String>> {
        let h = abrir(caminho, 0)?;
        let i = informacoes(&h)?;
        if i.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Ok(Err("é um link para outro lugar".into()));
        }
        if i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 && i.nNumberOfLinks != 1 {
            return Ok(Err("tem outro nome em algum lugar do disco".into()));
        }
        Ok(conferir_objeto(&Descritor::ler(h.as_raw_handle())?, regras))
    };
    match analisar() {
        Ok(Ok(())) => None,
        Ok(Err(m)) => Some(format!("{}: {m}", caminho.display())),
        Err(e) => Some(format!("{}: {e}", caminho.display())),
    }
}

/// Confere a pasta e tudo dentro dela, sem entrar em links. Lista vazia = so administradores conseguem alterar.
pub fn conferir_arvore(pasta: &Path, regras: &Regras) -> Vec<String> {
    let mut problemas: Vec<String> = problema(pasta, regras).into_iter().collect();
    let entradas = match std::fs::read_dir(pasta) {
        Ok(e) => e,
        Err(e) => {
            problemas.push(format!("{}: {e}", pasta.display()));
            return problemas;
        }
    };
    for e in entradas.flatten() {
        match e.metadata() {
            Ok(m) if m.is_dir() && !e_desvio(&m) => problemas.extend(conferir_arvore(&e.path(), regras)),
            _ => problemas.extend(problema(&e.path(), regras)),
        }
    }
    problemas
}

#[cfg(test)]
pub mod testes {
    use super::*;
    use crate::win::unico;

    /// Pasta temporaria cujo dono e o usuario dos testes: ele sempre consegue destrancar para limpar.
    pub struct Temporaria(pub PathBuf);

    impl Temporaria {
        pub fn nova() -> Self {
            let p = std::env::temp_dir().join(format!("matiz-teste-{}", unico()));
            std::fs::create_dir_all(&p).unwrap();
            // Desfaz nomes curtos (USUARI~1) que o TEMP possa trazer.
            let real = caminho_real(&abrir(&p, 0).unwrap()).unwrap();
            Self(real)
        }
    }

    impl Drop for Temporaria {
        fn drop(&mut self) {
            destrancar(&self.0);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn destrancar(p: &Path) {
        let tudo = Descritor::de_sddl(&format!("D:P(A;;FA;;;{})", usuario())).unwrap();
        if std::fs::symlink_metadata(p).is_ok_and(|m| e_desvio(&m)) {
            return;
        }
        // O dono sempre pode trocar a DACL, mesmo sem mais nenhum acesso.
        if let Ok(h) = abrir(p, WRITE_DAC) {
            // SAFETY: handle e descritor validos.
            unsafe { SetKernelObjectSecurity(h.as_raw_handle(), DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION, tudo.ponteiro()) };
        }
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            destrancar(&e.path());
        }
    }


    pub fn usuario() -> String {
        crate::usuario::sid_deste_processo().unwrap()
    }

    pub fn regras() -> Regras {
        Regras::de_teste(usuario(), false)
    }

    fn d(sddl: &str) -> Descritor {
        Descritor::de_sddl(sddl).unwrap()
    }

    #[test]
    fn sddl_de_producao() {
        let r = Regras::producao();
        for (texto, heranca) in [(r.raiz(), ""), (r.pasta(), "OICI"), (r.arquivo(), "")] {
            let d = d(&texto);
            assert!(d.protegido());
            assert_eq!(d.dono(), ADMINISTRADORES);
            assert_eq!(d.sddl().unwrap(), format!("O:BAD:P(A;{heranca};FA;;;SY)(A;{heranca};FA;;;BA)(A;{heranca};0x1200a9;;;BU)"));
            assert_eq!(conferir_objeto(&d, &r), Ok(()));
            assert!(d.permissoes().unwrap().iter().all(|p| p.concede && !p.so_heranca));
        }
    }

    #[test]
    fn percebe_quem_pode_alterar() {
        let r = Regras::producao();
        let ok = "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)";
        assert!(conferir_objeto(&d(&format!("{ok}(A;;0x1200a9;;;BU)")), &r).is_ok());
        // So heranca nao vale para o proprio objeto; negacao nao concede nada.
        assert!(conferir_objeto(&d(&format!("{ok}(A;OICIIO;FA;;;BU)(D;;FA;;;BG)")), &r).is_ok());
        for ruim in ["(A;;0x1301bf;;;AU)", "(A;;GW;;;BU)", "(A;;GA;;;WD)", "(A;;WD;;;BU)", "(A;;WO;;;BU)", "(A;;SD;;;BU)", "(A;;DC;;;BU)", "(A;;LC;;;AU)", "(XA;;FA;;;BU;(Title==\"x\"))"] {
            assert!(conferir_objeto(&d(&format!("{ok}{ruim}")), &r).is_err(), "{ruim}");
        }
        assert!(conferir_objeto(&d("O:BAD:NO_ACCESS_CONTROL"), &r).is_err(), "DACL nula da acesso a todos");
        assert!(conferir_objeto(&d("O:BUD:P(A;;FA;;;BA)"), &r).is_err(), "dono pode trocar as permissoes");
    }

    #[test]
    fn ancestrais() {
        // Raiz do C: padrao do Windows 11 e raiz comum de um disco de dados.
        let c = "O:S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464D:PAI(A;;LC;;;AU)(A;OICIIO;SDGXGWGR;;;AU)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";
        let dados = "O:BAD:(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1301bf;;;AU)(A;OICI;0x1200a9;;;BU)";
        assert_eq!(ancestral_seguro(&d(c), true), Ok(()));
        assert_eq!(ancestral_seguro(&d(dados), true), Ok(()));
        assert!(ancestral_seguro(&d(dados), false).is_err(), "Modificar numa pasta intermediaria permite renomea-la");
        assert!(ancestral_seguro(&d("O:BAD:(A;;0x40;;;BU)"), true).is_err(), "quem apaga filhos pode trocar a pasta");
        assert!(ancestral_seguro(&d("O:BUD:(A;;FA;;;BA)"), false).is_err());
    }

    /// O que importa na pratica: depois de trancada, o proprio usuario que a criou nao consegue mais escrever.
    #[test]
    fn trancar_bloqueia_e_nao_toca_em_desenvolvimento() {
        let t = Temporaria::nova();
        let raiz = t.0.join("Matiz");
        let dev = raiz.join("desenvolvimento");
        std::fs::create_dir_all(dev.join("codigo")).unwrap();
        std::fs::write(dev.join("codigo/a.rs"), "fn").unwrap();
        let sddl = |p: &Path| Descritor::ler(abrir(p, 0).unwrap().as_raw_handle()).unwrap().sddl().unwrap();
        let alvos = [dev.clone(), dev.join("codigo"), dev.join("codigo/a.rs")];
        let antes: Vec<String> = alvos.iter().map(|p| sddl(p)).collect();

        let original = trancar_raiz(&raiz, &regras()).unwrap();
        assert_eq!(problema(&raiz, &regras()), None);
        let lido = Descritor::ler(abrir(&raiz, 0).unwrap().as_raw_handle()).unwrap();
        assert!(lido.protegido());
        assert_eq!(lido.permissoes().unwrap().len(), 3);

        assert!(std::fs::create_dir(raiz.join("programa")).is_err());
        assert!(std::fs::write(raiz.join("x.txt"), "x").is_err());
        assert!(std::fs::create_dir(raiz.join("DESENVOLVIMENTO2")).is_err());
        assert_eq!(alvos.iter().map(|p| sddl(p)).collect::<Vec<_>>(), antes, "permissoes de desenvolvimento intactas");
        std::fs::write(dev.join("codigo/b.rs"), "novo").unwrap();
        std::fs::create_dir(dev.join("compilacao")).unwrap();
        std::fs::remove_file(dev.join("codigo/a.rs")).unwrap();

        destrancar(&raiz);
        restaurar(&raiz, &original).unwrap();
        assert_eq!(sddl(&raiz), original);
        std::fs::write(raiz.join("x.txt"), "x").unwrap();
    }

    #[test]
    fn criados_ja_nascem_trancados() {
        let t = Temporaria::nova();
        let p = t.0.join("programa");
        criar_pasta(&p, &regras().pasta()).unwrap();
        assert!(std::fs::write(p.join("troca.exe"), "x").is_err());
        assert_eq!(conferir_arvore(&p, &regras()), Vec::<String>::new());
        assert!(criar_pasta(&p, &regras().pasta()).is_err(), "nao reaproveita pasta existente");
        let f = t.0.join("a.exe");
        drop(criar_arquivo(&f, &regras().arquivo()).unwrap());
        assert_eq!(problema(&f, &regras()), None);
        assert!(std::fs::write(&f, "x").is_err());
        assert!(criar_arquivo(&f, &regras().arquivo()).is_err());
    }

    #[test]
    fn junction_no_caminho_e_recusada() {
        let t = Temporaria::nova();
        let (real, link) = (t.0.join("real"), t.0.join("link"));
        std::fs::create_dir_all(real.join("Matiz")).unwrap();
        let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&link).arg(&real).output().unwrap();
        assert!(ok.status.success());
        assert!(Pasta::abrir(&real.join("Matiz"), 0).is_ok());
        assert!(Pasta::abrir(&link, 0).is_err(), "a propria junction");
        assert!(Pasta::abrir(&link.join("Matiz"), 0).is_err(), "pasta atraves da junction");
        assert!(trancar_raiz(&link, &regras()).is_err());
        assert!(conferir_arvore(&t.0, &regras()).iter().any(|p| p.contains("link")));
        std::fs::remove_dir(&link).unwrap();
        assert!(real.join("Matiz").is_dir());
    }

    #[test]
    fn arquivo_com_dois_nomes_e_denunciado() {
        let t = Temporaria::nova();
        std::fs::write(t.0.join("a"), "x").unwrap();
        std::fs::hard_link(t.0.join("a"), t.0.join("b")).unwrap();
        assert!(problema(&t.0.join("a"), &regras()).unwrap().contains("outro nome"));
    }

    #[test]
    fn pasta_do_usuario_nao_serve_para_o_servico() {
        let t = Temporaria::nova();
        let e = conferir_ancestrais(&t.0.join("Matiz")).unwrap_err();
        assert!(e.texto.contains("não é seguro"), "{e}");
    }
}