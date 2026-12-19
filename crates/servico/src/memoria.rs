//! Ultima bateria conhecida de cada periferico, guardada em `dados\baterias.json` para aparecer logo na partida.
//! E so uma conveniencia: arquivo ausente, corrompido ou antigo vira lista vazia, sem aviso.
use crate::armazem::{gravar_atomico, ler_limitado};
use crate::registro::anotar;
use crate::win::trancar;
use matiz_nucleo::TipoDispositivo;
use serde_json::{from_slice, from_value, json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAXIMO: usize = 16;
const VALIDADE: Duration = Duration::from_secs(30 * 24 * 3600);
/// Diferenca de nivel que vale uma gravacao antes do encerramento.
const PASSO: u8 = 5;

#[derive(Clone, PartialEq, Debug)]
pub struct Lembranca {
    pub id: String,
    pub nome: String,
    pub tipo: TipoDispositivo,
    pub nivel: Option<u8>,
    /// Ultima leitura valida.
    pub quando: SystemTime,
}

#[derive(Default)]
struct Disco {
    versao: u64,
    conteudo: Vec<u8>,
}

#[derive(Default)]
pub struct Memoria {
    arquivo: PathBuf,
    atual: Vec<Lembranca>,
    /// O que ja foi entregue para gravar, para decidir se uma mudanca compensa.
    gravada: Vec<Lembranca>,
    disco: Arc<Mutex<Disco>>,
    versao: u64,
}

/// Conteudo pronto, para gravar sem segurar o cadeado das baterias.
pub struct Gravacao {
    arquivo: PathBuf,
    dados: Vec<u8>,
    disco: Arc<Mutex<Disco>>,
    versao: u64,
}

impl Memoria {
    pub fn abrir(arquivo: &Path) -> Self {
        let atual = ler_limitado(arquivo).map(|b| interpretar(&b, SystemTime::now())).unwrap_or_default();
        let disco = Arc::new(Mutex::new(Disco { versao: 0, conteudo: em_json(&atual) }));
        Self { arquivo: arquivo.into(), gravada: atual.clone(), atual, disco, versao: 0 }
    }

    pub fn todas(&self) -> &[Lembranca] {
        &self.atual
    }

    pub fn de(&self, id: &str) -> Option<&Lembranca> {
        self.atual.iter().find(|l| l.id == id)
    }

    pub fn lembrar(&mut self, nova: Lembranca) {
        self.atual.retain(|l| l.id != nova.id);
        self.atual.push(nova);
        podar(&mut self.atual, SystemTime::now());
    }

    /// O que escrever agora, se a mudanca compensar. `final_`: entrega sempre, porque uma gravacao anterior pode
    /// ainda estar a caminho do disco em outra thread; `gravar` descarta a que nao muda nada.
    pub fn para_gravar(&mut self, final_: bool) -> Option<Gravacao> {
        let igual = |a: &Lembranca| {
            self.gravada.iter().any(|g| (&g.id, &g.nome, g.tipo) == (&a.id, &a.nome, a.tipo) && g.nivel.zip(a.nivel).is_some_and(|(x, y)| x.abs_diff(y) < PASSO))
        };
        let mudou = final_ || self.atual.len() != self.gravada.len() || !self.atual.iter().all(igual);
        if !mudou || self.arquivo.as_os_str().is_empty() {
            return None;
        }
        // Marca ja: se o disco falhar, a proxima mudanca ou o encerramento tentam de novo, sem insistir em laco.
        self.gravada = self.atual.clone();
        self.versao += 1;
        Some(Gravacao { arquivo: self.arquivo.clone(), dados: em_json(&self.atual), disco: self.disco.clone(), versao: self.versao })
    }
}

impl Gravacao {
    pub fn gravar(self) {
        // Duas threads podem chegar aqui fora de ordem; a mais antiga nao sobrescreve a mais nova.
        let mut disco = trancar(&self.disco);
        if disco.versao >= self.versao || disco.conteudo == self.dados {
            return;
        }
        match gravar_atomico(&self.arquivo, &self.dados) {
            Ok(()) => *disco = Disco { versao: self.versao, conteudo: self.dados },
            Err(e) => anotar(format!("baterias.json não pôde ser gravado: {e}")),
        }
    }
}

fn podar(lista: &mut Vec<Lembranca>, agora: SystemTime) {
    lista.retain(|l| agora.duration_since(l.quando).unwrap_or_default() <= VALIDADE);
    while lista.len() > MAXIMO {
        let Some(antiga) = lista.iter().enumerate().min_by_key(|(_, l)| l.quando).map(|(i, _)| i) else { return };
        lista.remove(antiga);
    }
}

fn em_json(lista: &[Lembranca]) -> Vec<u8> {
    let segundos = |t: SystemTime| t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let v: Vec<Value> = lista.iter().map(|l| json!({ "id": l.id, "nome": l.nome, "tipo": l.tipo, "nivel": l.nivel, "quando": segundos(l.quando) })).collect();
    serde_json::to_vec_pretty(&v).unwrap_or_default()
}

fn interpretar(dados: &[u8], agora: SystemTime) -> Vec<Lembranca> {
    let Ok(Value::Array(itens)) = from_slice::<Value>(dados) else { return Vec::new() };
    let texto = |v: &Value| v.as_str().filter(|t| !t.is_empty() && t.len() <= 200).map(String::from);
    let mut lista: Vec<Lembranca> = Vec::new();
    for v in itens {
        let ler = || {
            let nivel = u8::try_from(v["nivel"].as_u64()?).ok().filter(|n| *n <= 100)?;
            // Horario no futuro (relogio acertado depois) viraria idade errada.
            let quando = UNIX_EPOCH.checked_add(Duration::from_secs(v["quando"].as_u64()?))?.min(agora);
            Some(Lembranca { id: texto(&v["id"])?, nome: texto(&v["nome"])?, tipo: from_value(v["tipo"].clone()).ok()?, nivel: Some(nivel), quando })
        };
        if let Some(l) = ler().filter(|l| !lista.iter().any(|x| x.id == l.id)) {
            lista.push(l);
        }
    }
    podar(&mut lista, agora);
    lista
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::win::testes::Pasta;
    use std::fs;

    fn ha(dias: u64, id: &str, nivel: u8) -> Lembranca {
        // Segundos inteiros, como no arquivo, e o mesmo "agora" no teste todo.
        static AGORA: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        let agora = AGORA.get_or_init(|| SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs());
        Lembranca { id: id.into(), nome: format!("Periférico {id}"), tipo: TipoDispositivo::Mouse, nivel: Some(nivel), quando: UNIX_EPOCH + Duration::from_secs(agora - dias * 86_400) }
    }

    #[test]
    fn ida_e_volta_e_so_grava_o_que_compensa() {
        let p = Pasta::nova("memoria");
        let arquivo = p.0.join("baterias.json");
        let mut m = Memoria::abrir(&arquivo);
        m.para_gravar(true).unwrap().gravar();
        assert!(!arquivo.exists(), "nada mudou, nada escrito");
        m.lembrar(ha(2, "a", 88));
        m.para_gravar(false).unwrap().gravar();
        assert_eq!(Memoria::abrir(&arquivo).todas(), [ha(2, "a", 88)]);
        m.lembrar(ha(1, "a", 84));
        assert!(m.para_gravar(false).is_none(), "4 pontos nao gastam o disco");
        m.lembrar(ha(1, "a", 83));
        let antiga = m.para_gravar(false).unwrap();
        m.lembrar(ha(0, "a", 82));
        m.para_gravar(true).unwrap().gravar();
        antiga.gravar();
        assert_eq!(Memoria::abrir(&arquivo).todas(), [ha(0, "a", 82)], "a gravacao atrasada nao vence");
        // Outra thread separou a gravacao e ainda nao escreveu: o encerramento escreve mesmo assim.
        m.lembrar(ha(0, "a", 50));
        let _a_caminho = m.para_gravar(false).unwrap();
        m.para_gravar(true).unwrap().gravar();
        assert_eq!(Memoria::abrir(&arquivo).todas(), [ha(0, "a", 50)]);
        assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1, "sem arquivo temporario esquecido");
    }

    #[test]
    fn corrompido_antigo_e_excesso() {
        let p = Pasta::nova("memoria-ruim");
        let arquivo = p.0.join("baterias.json");
        for ruim in [&b""[..], b"{", b"{\"id\":1}", b"\0\0\0", b"[1, null, {\"id\":\"a\"}]", br#"[{"id":"a","nome":"a","tipo":"Mouse","nivel":250,"quando":1}]"#] {
            fs::write(&arquivo, ruim).unwrap();
            assert!(Memoria::abrir(&arquivo).todas().is_empty());
        }
        let mut lista: Vec<Lembranca> = (0..40).map(|d| ha(d, &format!("p{d}"), 50)).collect();
        fs::write(&arquivo, em_json(&lista)).unwrap();
        let ids: Vec<_> = Memoria::abrir(&arquivo).todas().iter().map(|l| l.id.clone()).collect();
        assert_eq!(ids, (0..MAXIMO).map(|d| format!("p{d}")).collect::<Vec<_>>(), "ficam os mais recentes");
        lista.truncate(1);
        lista.extend([ha(31, "velho", 50), ha(29, "quase", 50)]);
        fs::write(&arquivo, em_json(&lista)).unwrap();
        assert_eq!(Memoria::abrir(&arquivo).todas().len(), 2);
    }
}
