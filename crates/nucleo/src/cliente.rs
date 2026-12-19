//! Cliente do pipe do servico. Bloqueante: use fora da thread da interface.
use crate::{Pedido, Resposta, MAX_MENSAGEM, NOME_PIPE};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::time::{Duration, Instant};

pub struct Cliente {
    leitor: BufReader<File>,
}

impl Cliente {
    /// Tenta conectar por ate `prazo`, esperando o servico subir ou liberar uma instancia do pipe.
    pub fn conectar(prazo: Duration) -> io::Result<Self> {
        let limite = Instant::now() + prazo;
        loop {
            match OpenOptions::new().read(true).write(true).open(NOME_PIPE) {
                Ok(f) => return Ok(Self { leitor: BufReader::new(f) }),
                Err(e) if Instant::now() >= limite => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(60)),
            }
        }
    }

    pub fn enviar(&mut self, pedido: &Pedido) -> io::Result<Resposta> {
        let mut linha = serde_json::to_vec(pedido)?;
        linha.push(b'\n');
        self.leitor.get_mut().write_all(&linha)?;
        let mut resposta = Vec::new();
        (&mut self.leitor).take(MAX_MENSAGEM as u64 + 1).read_until(b'\n', &mut resposta)?;
        if resposta.last() != Some(&b'\n') {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "o servico fechou a conexao"));
        }
        Ok(serde_json::from_slice(&resposta)?)
    }
}