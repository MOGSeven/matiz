//! Zona que so aceita efeitos do proprio chip (ex.: faixa superior do teclado). O ajuste pode ir para memoria
//! permanente, entao so e enviado quando a escolha do usuario assenta, e nunca repetido sem necessidade.
use crate::luz::{self, Alvo};
use matiz_nucleo::{Iluminacao, TipoEfeito, Zona};
use std::time::{Duration, Instant};

/// Tempo parado que separa "arrastando a cor" de "escolheu".
pub const ASSENTAR: Duration = Duration::from_millis(400);
const ENTRE_TEMPERATURAS: Duration = Duration::from_secs(30);
const ESPERA_MIN: Duration = Duration::from_secs(1);
const ESPERA_MAX: Duration = Duration::from_secs(60);
/// Falhas seguidas ate o usuario ver o problema (cerca de 7 s).
const PERSISTENTE: u32 = 4;

struct Falha {
    mensagem: String,
    seguidas: u32,
    espera: Duration,
    tentar_em: Instant,
}

pub struct ZonaChip {
    pub indice: usize,
    pub nome: String,
    desejada: Option<Iluminacao>,
    mudou_em: Option<Instant>,
    aplicada: Option<Iluminacao>,
    falha: Option<Falha>,
    temperatura: Option<f32>,
    temperatura_em: Option<Instant>,
}

impl ZonaChip {
    pub fn das_zonas(zonas: &[Zona]) -> Vec<Self> {
        let nova = |(indice, z): (usize, &Zona)| Self { indice, nome: z.nome.clone(), desejada: None, mudou_em: None, aplicada: None, falha: None, temperatura: None, temperatura_em: None };
        zonas.iter().enumerate().filter(|(_, z)| luz::no_chip(z)).map(nova).collect()
    }

    /// Atualiza o que a zona deve mostrar. Devolve quando conferir de novo, se uma leitura de temperatura espera a vez.
    pub fn resolver(&mut self, alvo: &Alvo, zona: &Zona, temperatura: Option<f32>, agora: Instant) -> Option<Instant> {
        let mut esperar = None;
        let i = alvo.iluminacao(&zona.id);
        if alvo.ligado && i.efeito == TipoEfeito::Temperatura && temperatura != self.temperatura && (self.temperatura.is_none() || luz::temperatura_visivel(i, temperatura, self.temperatura)) {
            match self.temperatura_em.map(|e| e + ENTRE_TEMPERATURAS).filter(|&l| agora < l) {
                Some(livre) => esperar = Some(livre),
                None => (self.temperatura, self.temperatura_em) = (temperatura, Some(agora)),
            }
        }
        let nova = luz::para_zona(alvo, zona, self.temperatura);
        if nova != self.desejada {
            self.desejada = nova;
            self.mudou_em = Some(agora);
            if let Some(f) = &mut self.falha {
                // Escolha nova merece tentativa logo; a espera crescente continua se ela tambem falhar.
                f.tentar_em = agora;
            }
        }
        esperar
    }

    /// `Ok` = enviar agora; `Err` = quando (`None`: nada a fazer).
    pub fn pendente(&self, agora: Instant) -> Result<Iluminacao, Option<Instant>> {
        let Some(i) = self.desejada.as_ref().filter(|d| self.aplicada.as_ref() != Some(d)) else { return Err(None) };
        let assentou = self.mudou_em.map_or(agora, |m| m + ASSENTAR);
        let quando = self.falha.as_ref().map_or(assentou, |f| assentou.max(f.tentar_em));
        if agora < quando {
            return Err(Some(quando));
        }
        Ok(i.clone())
    }

    pub fn aplicada(&self) -> Option<&Iluminacao> {
        self.aplicada.as_ref()
    }

    pub fn concluir(&mut self, i: Iluminacao) {
        self.aplicada = Some(i);
        self.falha = None;
    }

    pub fn falhar(&mut self, mensagem: String, agora: Instant) {
        let (seguidas, espera) = self.falha.as_ref().map_or((1, ESPERA_MIN), |f| (f.seguidas + 1, (f.espera * 2).min(ESPERA_MAX)));
        // O chip pode ter ficado com qualquer um dos dois ajustes.
        self.aplicada = None;
        self.falha = Some(Falha { mensagem, seguidas, espera, tentar_em: agora + espera });
    }

    /// Depois de `iniciar` nao se sabe o que o chip mostra.
    pub fn esquecer(&mut self) {
        self.aplicada = None;
    }

    pub fn problema(&self) -> Option<String> {
        self.falha.as_ref().filter(|f| f.seguidas >= PERSISTENTE).map(|f| format!("{}: {}", self.nome, f.mensagem))
    }
}
