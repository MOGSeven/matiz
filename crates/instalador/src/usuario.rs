//! O usuario que esta na area de trabalho. O instalador roda elevado, talvez ate com a conta de outra pessoa:
//! o Matiz precisa abrir, e o registro do SignalRGB precisa ser lido, em nome de quem usa o computador.
use crate::erro::{Erro, Res};
use crate::seguranca::sid_texto;
use crate::win::{abrir_processo, largo, pasta_do_windows, posse, token_elevado};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, ImpersonateLoggedOnUser, RevertToSelf, SecurityImpersonation, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY,
    TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_LINKED_TOKEN, TOKEN_QUERY, TOKEN_USER, TokenLinkedToken, TokenPrimary, TokenUser,
};
use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
use windows_sys::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SERVER_HANDLE, WTSActive, WTSConnectState, WTSDisconnected, WTSFreeMemory, WTSQuerySessionInformationW, WTSQueryUserToken,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW, CreateProcessWithTokenW, LOGON_WITH_PROFILE, OpenProcessToken, PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};

pub struct Usuario {
    token: OwnedHandle,
    pub sid: String,
    pub elevado: bool,
}

fn token_do_processo(processo: HANDLE, acesso: u32) -> Res<OwnedHandle> {
    let mut h = null_mut();
    // SAFETY: `processo` e valido; `h` recebe um handle novo ou continua nulo.
    unsafe { OpenProcessToken(processo, acesso, &mut h) };
    posse(h, "Não foi possível identificar o usuário da área de trabalho.")
}

fn sid_do_token(token: &OwnedHandle) -> Res<String> {
    // Alinhado para TOKEN_USER, com folga para o maior SID possivel (68 bytes).
    let mut b = [0u64; 32];
    let mut n = 0;
    // SAFETY: o tamanho informado e o do vetor; o SID aponta para dentro dele.
    unsafe {
        if GetTokenInformation(token.as_raw_handle(), TokenUser, b.as_mut_ptr().cast(), size_of_val(&b) as u32, &mut n) == 0 {
            return Err(Erro::windows("Não foi possível identificar o usuário."));
        }
        Ok(sid_texto((*b.as_ptr().cast::<TOKEN_USER>()).User.Sid))
    }
}

pub fn sid_deste_processo() -> Res<String> {
    // SAFETY: pseudo-handle sempre valido.
    sid_do_token(&token_do_processo(unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() }, TOKEN_QUERY)?)
}

/// `None` = a sessao nao existe.
fn estado_da_sessao(sessao: u32) -> Option<i32> {
    let (mut p, mut n) = (null_mut(), 0);
    // SAFETY: em caso de sucesso `p` aponta para `n` bytes do sistema, lidos e liberados aqui.
    unsafe {
        if WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, sessao, WTSConnectState, &mut p, &mut n) == 0 || p.is_null() {
            return None;
        }
        let estado = (n as usize >= size_of::<i32>()).then(|| p.cast::<i32>().read_unaligned());
        WTSFreeMemory(p.cast());
        estado
    }
}

/// Copia primaria do token, para abrir processos com ele.
fn duplicar(origem: &OwnedHandle) -> Res<OwnedHandle> {
    let acesso = TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_SESSIONID;
    let mut h = null_mut();
    // SAFETY: token de origem aberto com TOKEN_DUPLICATE; `h` recebe um handle novo ou continua nulo.
    unsafe { DuplicateTokenEx(origem.as_raw_handle(), acesso, null(), SecurityImpersonation, TokenPrimary, &mut h) };
    posse(h, "Não foi possível usar a conta do usuário.")
}

/// Com UAC, o par sem privilegios do token de um administrador.
fn token_limitado(token: &OwnedHandle) -> Res<OwnedHandle> {
    let (mut par, mut n) = (TOKEN_LINKED_TOKEN { LinkedToken: null_mut() }, 0);
    // SAFETY: estrutura do tamanho informado; o handle devolvido passa a ser nosso.
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenLinkedToken, (&raw mut par).cast(), size_of::<TOKEN_LINKED_TOKEN>() as u32, &mut n) };
    posse(par.LinkedToken, "Não foi possível obter a conta sem privilégios do usuário.")
}

impl Usuario {
    /// O usuario de uma sessao, para quem roda como SYSTEM na sessao 0 e nao enxerga a area de trabalho dele.
    /// `ativa` recusa sessao desconectada; sem isso, aceita a de quem trocou de usuario e deixou a sua aberta.
    pub fn da_sessao(sessao: u32, ativa: bool) -> Res<Self> {
        let recusa = |motivo: String| Err(Erro::com("Não há um usuário usando essa sessão do Windows.", motivo));
        if sessao == 0 {
            return recusa("a sessão 0 é a dos serviços".into());
        }
        let estado = estado_da_sessao(sessao);
        if estado != Some(WTSActive) && (ativa || estado != Some(WTSDisconnected)) {
            return recusa(format!("sessão {sessao}, estado {estado:?}"));
        }
        let mut h = null_mut();
        // SAFETY: `h` recebe um handle novo ou continua nulo.
        unsafe { WTSQueryUserToken(sessao, &mut h) };
        let token = posse(h, "Não foi possível identificar o usuário da sessão.")?;
        let token = if token_elevado(token.as_raw_handle()) { token_limitado(&token).unwrap_or(token) } else { token };
        let token = duplicar(&token)?;
        Ok(Self { sid: sid_do_token(&token)?, elevado: token_elevado(token.as_raw_handle()), token })
    }

    pub fn da_area_de_trabalho() -> Res<Self> {
        let mut pid = 0;
        // SAFETY: a janela pode ser nula; nesse caso o pid continua zero.
        unsafe { GetWindowThreadProcessId(GetShellWindow(), &mut pid) };
        let processo = (pid != 0)
            .then(|| abrir_processo(pid, PROCESS_QUERY_LIMITED_INFORMATION))
            .flatten()
            .ok_or_else(|| Erro::novo("A área de trabalho do Windows não está aberta."))?;
        let origem = token_do_processo(processo.as_raw_handle(), TOKEN_DUPLICATE | TOKEN_QUERY)?;
        let token = duplicar(&origem)?;
        Ok(Self { sid: sid_do_token(&token)?, elevado: token_elevado(token.as_raw_handle()), token })
    }

    /// Executa `f` com as permissoes do usuario. Assim nada na area dele consegue usar o instalador para alcancar
    /// o que ele proprio nao alcanca.
    pub fn como<T>(&self, f: impl FnOnce() -> Res<T>) -> Res<T> {
        struct Voltar;
        impl Drop for Voltar {
            fn drop(&mut self) {
                // SAFETY: encerra a personificacao desta thread. Se falhasse, seguir com identidade errada seria pior.
                if unsafe { RevertToSelf() } == 0 {
                    std::process::abort();
                }
            }
        }
        // SAFETY: token valido com TOKEN_QUERY, TOKEN_DUPLICATE e TOKEN_IMPERSONATE.
        if unsafe { ImpersonateLoggedOnUser(self.token.as_raw_handle()) } == 0 {
            return Err(Erro::windows("Não foi possível agir em nome do usuário."));
        }
        let _voltar = Voltar;
        f()
    }

    /// Abre um programa como o usuario, nunca como administrador.
    pub fn abrir(&self, exe: &Path, argumentos: &str) -> Res<()> {
        self.criar_processo(exe, argumentos, false)
    }

    /// O mesmo, a partir de SYSTEM: o processo nasce na sessao do token, e nao na deste programa.
    pub fn abrir_na_sessao(&self, exe: &Path, argumentos: &str) -> Res<()> {
        self.criar_processo(exe, argumentos, true)
    }

    fn criar_processo(&self, exe: &Path, argumentos: &str, outra_sessao: bool) -> Res<()> {
        if self.elevado {
            return Err(Erro::novo("A área de trabalho está rodando como administrador, então o Matiz não foi aberto daqui. Abra-o pelo atalho."));
        }
        let mut comando = largo(format!("\"{}\" {argumentos}", exe.display()).trim_end());
        let mut mesa = largo(r"winsta0\default");
        // SAFETY: todos os textos e estruturas vivem durante a chamada; os handles devolvidos sao fechados aqui.
        unsafe {
            let mut ambiente = null_mut();
            if CreateEnvironmentBlock(&mut ambiente, self.token.as_raw_handle(), 0) == 0 {
                return Err(Erro::windows("Não foi possível abrir o Matiz."));
            }
            let inicio = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: mesa.as_mut_ptr(), ..std::mem::zeroed() };
            let mut p: PROCESS_INFORMATION = std::mem::zeroed();
            // A pasta de trabalho fica fora de `programa`: um processo parado nela impediria a proxima atualizacao.
            let (token, programa, pasta) = (self.token.as_raw_handle(), largo(exe), largo(pasta_do_windows()));
            let ok = if outra_sessao {
                // Nenhum handle e herdado: o processo do usuario nao pode receber nada aberto por SYSTEM.
                CreateProcessAsUserW(token, programa.as_ptr(), comando.as_mut_ptr(), null(), null(), 0, CREATE_UNICODE_ENVIRONMENT, ambiente, pasta.as_ptr(), &inicio, &mut p)
            } else {
                CreateProcessWithTokenW(token, LOGON_WITH_PROFILE, programa.as_ptr(), comando.as_mut_ptr(), CREATE_UNICODE_ENVIRONMENT, ambiente, pasta.as_ptr(), &inicio, &mut p)
            };
            let erro = std::io::Error::last_os_error();
            DestroyEnvironmentBlock(ambiente);
            if ok == 0 {
                return Err(Erro::com("Não foi possível abrir o Matiz. Abra-o pelo atalho.", erro));
            }
            CloseHandle(p.hThread);
            CloseHandle(p.hProcess);
        }
        Ok(())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn sessoes() {
        let minha = crate::win::sessao_do_processo(std::process::id()).unwrap();
        assert!([Some(WTSActive), Some(WTSDisconnected)].contains(&estado_da_sessao(minha)));
        assert_eq!(estado_da_sessao(987_654), None);
        for s in [0, 987_654] {
            let e = Usuario::da_sessao(s, true).err().unwrap();
            assert!(e.texto.contains("Não há um usuário"), "{e}");
        }
        // Sem SYSTEM o Windows nega o token: a sessao foi aceita e a recusa vem depois.
        let e = Usuario::da_sessao(minha, false).err().unwrap();
        assert!(e.texto.contains("identificar o usuário da sessão"), "{e}");
    }

    #[test]
    fn acha_o_usuario_da_area_de_trabalho() {
        let u = Usuario::da_area_de_trabalho().unwrap();
        assert!(u.sid.starts_with("S-1-"), "{}", u.sid);
        assert!(!u.elevado, "o Explorer normal nao e elevado");
        // Quem roda os testes e o mesmo usuario da area de trabalho.
        assert_eq!(u.como(sid_deste_processo).unwrap(), u.sid);
    }
}
