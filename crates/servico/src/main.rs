//! MatizServico.exe: controla as luzes em segundo plano e atende a interface por um pipe local.
mod armazem;
mod assinatura;
mod atualizador;
mod baterias;
mod canal;
mod cofre;
mod consulta;
mod dispositivo;
mod fonte;
mod inicio;
mod jogo;
mod luz;
mod memoria;
mod metricas;
mod motor;
mod pedidos;
mod pipe;
mod rede;
mod registro;
mod scm;
mod sessao;
mod tela;
#[cfg(test)]
mod testes;
mod win;
mod zona_chip;

use fonte::{Hardware, Real, Simulado};
use matiz_nucleo::{caminhos, Config, VERSAO};
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use win::Evento;
use windows_sys::Win32::System::Console::{SetConsoleCtrlHandler, SetConsoleOutputCP, CTRL_BREAK_EVENT, CTRL_C_EVENT};

const AJUDA: &str = "\
Uso: MatizServico.exe [opção]

  (sem opção)             modo serviço; só funciona iniciado pelo Windows
  --console [--simular]   roda nesta janela até Ctrl+C
  --diagnostico           lista dispositivos, baterias, inventário, avisos e sistema em JSON (só leitura)
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let tem = |o: &str| args.iter().any(|a| a == o);
    let conhecidos = ["--console", "--simular", "--diagnostico"];
    if !args.is_empty() {
        // SAFETY: sem ponteiros; 65001 = UTF-8, para os acentos sairem certos.
        unsafe { SetConsoleOutputCP(65001) };
    }
    let r = if args.is_empty() {
        scm::executar().map(|como_servico| {
            if !como_servico {
                // SAFETY: sem ponteiros.
                unsafe { SetConsoleOutputCP(65001) };
                imprimir(&format!("Matiz {VERSAO}\n{AJUDA}"));
            }
        })
    } else if args.iter().any(|a| !conhecidos.contains(&a.as_str())) || tem("--console") == tem("--diagnostico") {
        imprimir(AJUDA);
        return ExitCode::from(2);
    } else if tem("--diagnostico") {
        diagnostico(tem("--simular"))
    } else {
        console(tem("--simular"))
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(io::stderr(), "Erro: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `println!` entra em panico quando a saida foi fechada (ex.: `| more`).
fn imprimir(texto: &str) {
    let _ = writeln!(io::stdout(), "{texto}");
}

static PARAR: OnceLock<Evento> = OnceLock::new();
static TERMINOU: OnceLock<Evento> = OnceLock::new();

unsafe extern "system" fn ao_controle(tipo: u32) -> i32 {
    if let Some(p) = PARAR.get() {
        p.sinalizar();
    }
    if !matches!(tipo, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
        // Janela fechada ou logoff: o Windows mata o processo assim que esta funcao volta.
        if let Some(t) = TERMINOU.get() {
            t.esperar(Some(Duration::from_secs(4)));
        }
    }
    1
}

fn console(simular: bool) -> io::Result<()> {
    let (parar, terminou) = (Evento::novo(true)?, Evento::novo(true)?);
    let (parar, terminou) = (PARAR.get_or_init(|| parar), TERMINOU.get_or_init(|| terminou));
    // SAFETY: a funcao vale durante todo o processo.
    unsafe {
        // Quem abriu este processo pode ignorar Ctrl+C, e isso e herdado.
        SetConsoleCtrlHandler(None, 0);
        SetConsoleCtrlHandler(Some(ao_controle), 1);
    }
    let hw: Arc<dyn Hardware> = if simular { Arc::new(Simulado) } else { Arc::new(Real) };
    let r = sessao::rodar(hw, simular, None, parar, |_| ());
    terminou.sinalizar();
    r
}

fn diagnostico(simular: bool) -> io::Result<()> {
    let config: Config = std::fs::read(caminhos::config()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let d = matiz_hardware::descobrir(matiz_hardware::Opcoes { simular, openrgb: config.preferencias.ponte_openrgb });
    let hw: Box<dyn Hardware> = if simular { Box::new(Simulado) } else { Box::new(Real) };
    let dispositivos: Vec<_> = d.controladores.iter().map(|c| c.info().clone()).collect();
    let inventario = hw.inventario(&dispositivos);
    let baterias: Vec<_> = hw
        .baterias()
        .iter_mut()
        .map(|m| {
            let l = m.ler();
            serde_json::json!({
                "id": m.id(),
                "nome": m.nome(),
                "tipo": m.tipo(),
                "nivel": l.as_ref().ok().and_then(|l| l.nivel),
                "estado": l.as_ref().ok().map(|l| l.estado),
                "erro": l.err().map(|e| e.to_string()),
            })
        })
        .collect();
    let mut metricas = hw.metricas();
    // O uso de CPU e a diferenca entre duas leituras.
    metricas.ler();
    std::thread::sleep(Duration::from_millis(300));
    let texto = serde_json::to_string_pretty(&serde_json::json!({
        "versao": VERSAO,
        "simulado": simular,
        "dispositivos": dispositivos,
        "baterias": baterias,
        "inventario": inventario,
        "avisos": d.avisos,
        "conflitos": hw.conflitos(),
        "sistema": metricas.ler(),
    }))?;
    imprimir(&texto);
    Ok(())
}
