//! Do inicio ao fim de uma execucao, igual no servico e no console.
use crate::armazem::Armazem;
use crate::atualizador::{Ambiente, Atualizador};
use crate::fonte::Hardware;
use crate::motor::{InicioAutomatico, Motor, Tempos};
use crate::pipe::{self, Servidor, Tratador};
use crate::registro::{self, anotar};
use crate::win::Evento;
use matiz_nucleo::{caminhos, Resposta, NOME_PIPE, VERSAO};
use std::io;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// So no modo simulado: o estado que a interface deve mostrar, como `{"Disponivel":{"versao":"9.9.9","novidades":[]}}`.
const EXEMPLO: &str = "MATIZ_ATUALIZACAO";

fn ligar_atualizacoes(motor: &Arc<Motor>, simulado: bool, como_servico: bool) -> io::Result<()> {
    let a = if simulado {
        let exemplo = std::env::var(EXEMPLO).ok().and_then(|t| serde_json::from_str(&t).ok());
        Atualizador::de_exemplo(exemplo.unwrap_or_default())
    } else {
        let m = Arc::downgrade(motor);
        let em_jogo = Box::new(move || m.upgrade().is_some_and(|m| m.em_jogo()));
        Atualizador::iniciar(Ambiente::real(caminhos::dados(), como_servico, em_jogo), motor.config().preferencias.atualizacoes)?
    };
    motor.usar_atualizador(a);
    Ok(())
}

/// Volta quando `parar` for sinalizado. `pronto` roda com o motor ja trabalhando.
pub fn rodar(hw: Arc<dyn Hardware>, simulado: bool, inicio: Option<InicioAutomatico>, parar: &Evento, pronto: impl FnOnce(&Arc<Motor>)) -> io::Result<()> {
    let console = inicio.is_none();
    // O nome do pipe vem primeiro: ele prova que nao ha outra copia escrevendo no mesmo hardware.
    let dacl = pipe::dacl(console);
    let motor: Arc<OnceLock<Arc<Motor>>> = Arc::default();
    let m = motor.clone();
    let tratador: Tratador = Arc::new(move |p, sessao| m.get().map_or_else(|| Resposta::Erro("O serviço ainda está iniciando. Tente de novo.".into()), |m| m.tratar_de(p, sessao)));
    let mut servidor = match Servidor::iniciar(NOME_PIPE, &dacl, tratador.clone()) {
        Ok(s) => Some(s),
        Err(e) if console => return Err(io::Error::new(e.kind(), format!("o pipe já está em uso por outra cópia do serviço ({e})"))),
        Err(_) => None,
    };
    registro::iniciar(&caminhos::registros(), console);
    anotar(format!("Matiz {VERSAO} iniciado{}", if simulado { " (simulado)" } else { "" }));
    let novo = Motor::iniciar(hw, simulado, Tempos::default(), Armazem::novo(&caminhos::dados()), inicio)?;
    let motor = motor.get_or_init(|| novo);
    if let Err(e) = ligar_atualizacoes(motor, simulado, !console) {
        anotar(format!("atualizações indisponíveis: {e}"));
    }
    pronto(motor);

    // So no servico: as luzes funcionam sem a interface, e o nome pode estar preso a uma copia que ainda fecha.
    while servidor.is_none() {
        match Servidor::iniciar(NOME_PIPE, &dacl, tratador.clone()) {
            Ok(s) => servidor = Some(s),
            Err(e) => {
                anotar(format!("pipe indisponível: {e}"));
                if parar.esperar(Some(Duration::from_secs(5))) {
                    break;
                }
            }
        }
    }
    parar.esperar(None);

    let inicio_do_fim = Instant::now();
    motor.encerrar();
    if let Some(mut s) = servidor {
        s.parar();
    }
    anotar(format!("encerrado em {} ms", inicio_do_fim.elapsed().as_millis()));
    Ok(())
}
