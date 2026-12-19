//! `--atualizar`: o servico baixou e conferiu este instalador e o executa como SYSTEM, sem janela nem console.
//!
//! Nada e escrito em stdout/stderr: o servico que abriu este processo vai ser parado por ele, e escrever em um cano sem
//! leitor derrubaria a atualizacao no meio. O resultado sai pelo codigo de saida e pelo instalacao.log.
use crate::ambiente::{self, Instalado, VERSAO};
use crate::instalar::{self, Instalador, Opcoes, Origem};
use crate::seguranca::{Regras, SYSTEM};
use crate::{plano, silencioso, usuario, win};
use std::path::PathBuf;

/// Os codigos 2 a 7 garantem que nada foi tocado.
pub const OUTRO_INSTALADOR: u8 = 5;
pub const NAO_INSTALADO: u8 = 6;
pub const NAO_E_MAIS_NOVA: u8 = 7;
/// Falhou e alguma parte nao voltou atras. Com `silencioso::FALHOU` (1), voltou tudo.
pub const DESFEITA_EM_PARTE: u8 = 8;

/// Tres numeros e nada mais: versao que nao se entende nao e "maior".
fn versao(t: &str) -> Option<[u32; 3]> {
    let partes: Vec<u32> = t.split('.').map(|p| p.parse().ok().filter(|_| p.bytes().all(|b| b.is_ascii_digit()))).collect::<Option<_>>()?;
    partes.try_into().ok()
}

fn decidir(instalado: Option<Instalado>, nova: &str) -> Result<Instalado, (u8, String)> {
    let i = instalado.ok_or((NAO_INSTALADO, "o Matiz não está instalado".to_string()))?;
    match (versao(&i.versao), versao(nova)) {
        (Some(atual), Some(n)) if n > atual => Ok(i),
        _ => Err((NAO_E_MAIS_NOVA, format!("a versão {nova} não é maior que a instalada ({})", i.versao))),
    }
}

pub fn executar(sessao: Option<u32>) -> u8 {
    if !win::elevado() && usuario::sid_deste_processo().ok().as_deref() != Some(SYSTEM) {
        return silencioso::SEM_ADMINISTRADOR;
    }
    let existente = ambiente::instalado();
    let pasta = existente.as_ref().map(|i| i.pasta.clone());
    let recusar = |codigo: u8, motivo: &str| {
        let linha = format!("{} Matiz {VERSAO}: atualização recusada (código {codigo}): {motivo}", win::agora());
        instalar::guardar_registro(pasta.as_deref().unwrap_or(&PathBuf::new()), &Regras::producao(), &[linha]);
        codigo
    };
    if win::outro_instalador() {
        return recusar(OUTRO_INSTALADOR, "outro instalador está aberto");
    }
    let atual = match decidir(existente, VERSAO) {
        Ok(i) => i,
        Err((codigo, motivo)) => return recusar(codigo, &motivo),
    };
    let carga = match instalar::abrir_carga() {
        Ok(c) => c,
        Err(e) => return recusar(silencioso::CARGA_INVALIDA, &e.to_string()),
    };
    let a = ambiente::detectar();
    let op = Opcoes { pasta: atual.pasta, iniciar_com_windows: a.iniciar_com_windows, atalho_area: a.atalho_area, atalho_menu: a.atalho_menu, bloquear_signalrgb: false };
    let mut i = Instalador::novo(op, Regras::producao(), carga, true);
    i.origem = Origem::Servico { sessao };
    i.anotar(&format!("atualização automática de {} para {VERSAO}, sessão {sessao:?}", atual.versao));
    let codigo = match plano::conduzir(&plano::montar(true), &mut i, &mut |_| {}) {
        Ok(()) => {
            i.limpar();
            silencioso::OK
        }
        Err(f) if f.pendencias.is_empty() => silencioso::FALHOU,
        Err(_) => DESFEITA_EM_PARTE,
    };
    i.anotar(&format!("fim da atualização, código {codigo}"));
    i.guardar_registro();
    codigo
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn so_versao_maior_e_bem_formada() {
        let de = |v: &str| Some(Instalado { pasta: r"C:\Matiz".into(), versao: v.into() });
        for (atual, nova) in [("1.4.0", "1.5.0"), ("1.9.0", "1.10.0"), ("1.5.0", "1.5.1"), ("1.99.99", "2.0.0")] {
            assert!(decidir(de(atual), nova).is_ok(), "{atual} -> {nova}");
        }
        for (atual, nova) in [("1.5.0", "1.5.0"), ("1.10.0", "1.9.0"), ("2.0.0", "1.9.9"), ("", "1.5.0"), ("1.4", "1.5.0"), ("1.4.0", "1.5.0-beta"), ("1.4.0", "+1.5.0"), ("x", "y"), ("1.4.0", "1.5.99999999999")] {
            assert_eq!(decidir(de(atual), nova).unwrap_err().0, NAO_E_MAIS_NOVA, "{atual} -> {nova}");
        }
        assert_eq!(decidir(None, "1.5.0").unwrap_err().0, NAO_INSTALADO);
        assert!(versao(VERSAO).is_some(), "a propria versao precisa ser comparavel");
    }

    #[test]
    fn sem_administrador_nem_comeca() {
        if !win::elevado() {
            assert_eq!(executar(Some(1)), silencioso::SEM_ADMINISTRADOR);
        }
    }
}