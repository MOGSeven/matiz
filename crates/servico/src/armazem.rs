//! Leitura e gravacao de `config.json`: nunca cai por causa do arquivo e nunca o deixa pela metade.
use crate::registro::anotar;
use crate::win::carimbo;
use matiz_nucleo::{Config, ConfigDispositivo, ConfigZona, DispositivoManual, Iluminacao, Preferencias, Preset};
use serde_json::{from_value, Map, Value};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const NOME: &str = "config.json";
const TAMANHO_MAX: u64 = 8 * 1024 * 1024;

pub struct Armazem {
    pasta: PathBuf,
    /// Conteudo em disco, para nao regravar o que nao mudou.
    gravado: Vec<u8>,
}

enum Leitura {
    Inteira(Config),
    /// Parte do arquivo nao foi entendida (ex.: efeito de uma versao mais nova).
    Parcial(Config),
    Corrompida,
}

impl Armazem {
    pub fn novo(pasta: &Path) -> Self {
        let _ = fs::create_dir_all(pasta);
        Self { pasta: pasta.into(), gravado: Vec::new() }
    }

    pub fn pasta(&self) -> &Path {
        &self.pasta
    }

    fn caminho(&self, sufixo: &str) -> PathBuf {
        self.pasta.join(format!("{NOME}{sufixo}"))
    }

    /// Configuracao pronta para uso e, se algo se perdeu, um aviso para o usuario.
    pub fn carregar(&mut self) -> (Config, Option<String>) {
        let atual = self.caminho("");
        let lido = match ler_limitado(&atual) {
            // Atual apagado por fora: a copia anterior e melhor que o padrao.
            Err(e) if e.kind() == io::ErrorKind::NotFound => match ler_limitado(&self.caminho(".anterior")) {
                Ok(b) => b,
                Err(_) => return (Config::default(), None),
            },
            Err(e) if e.kind() != io::ErrorKind::InvalidData => {
                // Arquivo presente mas inacessivel agora: preserva antes que a proxima gravacao o substitua.
                anotar(format!("config.json não pôde ser lido: {e}"));
                let _ = fs::copy(&atual, self.caminho(&format!(".original-{}", carimbo())));
                return (Config::default(), Some("Não foi possível ler as configurações; usando o padrão.".into()));
            }
            outro => outro.unwrap_or_default(),
        };
        let (mut config, aviso) = match interpretar(&lido) {
            Leitura::Inteira(c) => {
                self.gravado = lido;
                (c, None)
            }
            Leitura::Parcial(c) => {
                let copia = format!(".original-{}", carimbo());
                let _ = fs::write(self.caminho(&copia), &lido);
                anotar(format!("config.json tem partes desconhecidas; original guardado em {NOME}{copia}"));
                (c, Some("Parte das configurações veio de outra versão e foi ignorada.".into()))
            }
            Leitura::Corrompida => {
                let copia = format!(".corrompido-{}", carimbo());
                if fs::rename(&atual, self.caminho(&copia)).is_err() {
                    let _ = fs::write(self.caminho(&copia), &lido);
                }
                anotar(format!("config.json corrompido; guardado em {NOME}{copia} e trocado pelo padrão"));
                (Config::default(), Some("O arquivo de configurações estava corrompido e voltou ao padrão.".into()))
            }
        };
        config.normalizar();
        (config, aviso)
    }

    /// Grava por troca atomica e mantem a versao anterior. Devolve `false` se nada mudou.
    pub fn gravar(&mut self, config: &Config) -> io::Result<bool> {
        let novo = serde_json::to_vec_pretty(config)?;
        if novo == self.gravado {
            return Ok(false);
        }
        let (atual, tmp, anterior) = (self.caminho(""), self.caminho(".tmp"), self.caminho(".anterior"));
        escrever_tudo(&tmp, &novo)?;
        // A copia anterior e so outro nome para o arquivo que vai sair. Com `ReplaceFileW`, o atual sumiria por um
        // instante; assim, `config.json` existe inteiro o tempo todo.
        if atual.exists() {
            let _ = fs::remove_file(&anterior);
            if fs::hard_link(&atual, &anterior).is_err() {
                let _ = fs::copy(&atual, &anterior);
            }
        }
        trocar(&tmp, &atual)?;
        self.gravado = novo;
        Ok(true)
    }
}

fn escrever_tudo(p: &Path, dados: &[u8]) -> io::Result<()> {
    let mut f = File::create(p)?;
    f.write_all(dados)?;
    f.sync_all()
}

/// Troca o arquivo inteiro de uma vez: quem le ve o conteudo antigo ou o novo, nunca um pedaco.
pub fn gravar_atomico(destino: &Path, dados: &[u8]) -> io::Result<()> {
    let tmp = destino.with_extension("tmp");
    escrever_tudo(&tmp, dados)?;
    trocar(&tmp, destino)
}

/// Antivirus e indexador abrem arquivos recem-escritos por um instante e fazem a troca falhar.
fn trocar(de: &Path, para: &Path) -> io::Result<()> {
    for _ in 0..4 {
        match fs::rename(de, para) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) => std::thread::sleep(Duration::from_millis(40)),
            r => return r,
        }
    }
    fs::rename(de, para)
}

pub fn ler_limitado(p: &Path) -> io::Result<Vec<u8>> {
    let mut dados = Vec::new();
    File::open(p)?.take(TAMANHO_MAX + 1).read_to_end(&mut dados)?;
    if dados.len() as u64 > TAMANHO_MAX {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(dados)
}

fn interpretar(dados: &[u8]) -> Leitura {
    // Editores de texto do Windows podem incluir a marca de ordem de bytes.
    let dados = dados.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(dados);
    let Ok(Value::Object(raiz)) = serde_json::from_slice::<Value>(dados) else {
        return Leitura::Corrompida;
    };
    let versao_nova = raiz.get("versao").and_then(Value::as_u64).is_some_and(|v| v > 1);
    // Quem ja usava o Matiz antes de o assistente existir nao precisa dos primeiros passos.
    let veterano = !raiz.contains_key("assistente_visto") && raiz.get("dispositivos").and_then(Value::as_object).is_some_and(|d| !d.is_empty());
    let marcar = |mut c: Config| {
        c.assistente_visto |= veterano;
        c
    };
    match from_value::<Config>(Value::Object(raiz.clone())) {
        Ok(c) if versao_nova => Leitura::Parcial(marcar(c)),
        Ok(c) => Leitura::Inteira(marcar(c)),
        Err(_) => Leitura::Parcial(marcar(from_value(aproveitar_config(raiz)).unwrap_or_default())),
    }
}

/// Mantem so os campos que `serve` aceita sozinhos; todos os tipos da raiz tem padrao para o que falta.
fn filtrar(v: &mut Value, ajustar: impl Fn(&str, &mut Value), serve: impl Fn(Value) -> bool) {
    if let Value::Object(campos) = v {
        campos.retain(|nome, valor| {
            ajustar(nome, valor);
            serve(Value::Object(Map::from_iter([(nome.clone(), valor.clone())])))
        });
    }
}

fn aproveitar_iluminacao(v: &mut Value) {
    if let Some(Value::Array(cores)) = v.get_mut("cores") {
        cores.retain(|c| from_value::<matiz_nucleo::Cor>(c.clone()).is_ok());
    }
    if let Some(Value::Array(camadas)) = v.get_mut("camadas") {
        camadas.retain(|c| from_value::<matiz_nucleo::Camada>(c.clone()).is_ok());
    }
    filtrar(v, |_, _| (), |v| from_value::<Iluminacao>(v).is_ok());
}

fn aproveitar_dispositivo(v: &mut Value) {
    let zona = |v: &mut Value| {
        filtrar(
            v,
            |nome, v| {
                if nome == "iluminacao" {
                    aproveitar_iluminacao(v);
                }
            },
            |v| from_value::<ConfigZona>(v).is_ok(),
        )
    };
    filtrar(
        v,
        |nome, v| match (nome, v) {
            ("iluminacao", v) => aproveitar_iluminacao(v),
            ("zonas", Value::Object(zonas)) => zonas.retain(|_, v| {
                zona(v);
                from_value::<ConfigZona>(v.clone()).is_ok()
            }),
            _ => (),
        },
        |v| from_value::<ConfigDispositivo>(v).is_ok(),
    );
}

fn aproveitar_config(raiz: Map<String, Value>) -> Value {
    let mut v = Value::Object(raiz);
    filtrar(
        &mut v,
        |nome, v| match (nome, v) {
            ("global", v) => aproveitar_iluminacao(v),
            ("preferencias", v) => filtrar(v, |_, _| (), |v| from_value::<Preferencias>(v).is_ok()),
            ("presets", Value::Array(presets)) => presets.retain(|p| from_value::<Preset>(p.clone()).is_ok()),
            ("manuais", Value::Array(lista)) => lista.retain(|m| from_value::<DispositivoManual>(m.clone()).is_ok()),
            ("dispositivos", Value::Object(lista)) => lista.retain(|_, v| {
                aproveitar_dispositivo(v);
                from_value::<ConfigDispositivo>(v.clone()).is_ok()
            }),
            _ => (),
        },
        |v| from_value::<Config>(v).is_ok(),
    );
    v
}

/// Junta mudancas seguidas (usuario arrastando um controle) em uma gravacao so.
#[derive(Default)]
pub struct Debounce {
    primeira: Option<Instant>,
    ultima: Option<Instant>,
}

impl Debounce {
    pub fn marcar(&mut self, agora: Instant) {
        self.primeira.get_or_insert(agora);
        self.ultima = Some(agora);
    }

    /// Quando gravar: `espera` apos a ultima mudanca, sem passar de `maximo` desde a primeira.
    pub fn prazo(&self, espera: Duration, maximo: Duration) -> Option<Instant> {
        Some((self.ultima? + espera).min(self.primeira? + maximo))
    }

    pub fn limpar(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::win::testes::Pasta;
    use matiz_nucleo::{Cor, TipoEfeito};

    fn nomes(p: &Pasta) -> Vec<String> {
        let mut n: Vec<String> = fs::read_dir(&p.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        n.sort();
        n
    }

    fn com_cor(r: u8) -> Config {
        Config { global: Iluminacao::fixa(Cor::nova(r, 2, 3)), ..Default::default() }
    }

    #[test]
    fn ida_e_volta_com_copia_anterior() {
        let p = Pasta::nova("armazem");
        let mut a = Armazem::novo(&p.0);
        assert_eq!(a.carregar(), (Config::default(), None));
        assert!(a.gravar(&com_cor(1)).unwrap());
        assert!(!a.gravar(&com_cor(1)).unwrap(), "conteudo igual nao gasta o disco");
        assert!(a.gravar(&com_cor(2)).unwrap());
        assert_eq!(nomes(&p), ["config.json", "config.json.anterior"]);
        assert_eq!(Armazem::novo(&p.0).carregar(), (com_cor(2), None));
        // Apagado por fora: a copia anterior serve.
        fs::remove_file(p.0.join(NOME)).unwrap();
        assert_eq!(Armazem::novo(&p.0).carregar().0, com_cor(1));
    }

    #[test]
    fn corrompido_vira_padrao_e_e_guardado() {
        for (i, ruim) in [&b"{ \"ligado\": tr"[..], b"", b"\0\0\0\0\0", b"[1,2]", b"\xff\xfe{}"].iter().enumerate() {
            let p = Pasta::nova(&format!("corrompido{i}"));
            fs::write(p.0.join(NOME), ruim).unwrap();
            let mut a = Armazem::novo(&p.0);
            let (c, aviso) = a.carregar();
            assert_eq!(c, Config::default());
            assert!(aviso.is_some());
            let n = nomes(&p);
            assert!(n.len() == 1 && n[0].starts_with("config.json.corrompido-"), "{n:?}");
            assert_eq!(fs::read(p.0.join(&n[0])).unwrap(), *ruim);
            assert!(a.gravar(&c).unwrap());
        }
    }

    #[test]
    fn versao_mais_nova_aproveita_o_que_entende() {
        let p = Pasta::nova("nova");
        let texto = r##"{"versao": 9, "ligado": false, "holograma": {"a": [1]},
            "camadas": 0, "global": {"camadas": [{"efeito": "Fogo"}, {"efeito": "Inexistente"}], "efeito": "Inexistente", "cores": ["#0000ff", "oklch(1 2 3)"], "brilho": 0.5},
            "preferencias": {"fps": 24, "cor_ao_desligar": 7, "nova": true},
            "presets": [{"nome": "bom", "iluminacao": {"efeito": "Fogo"}}, {"nome": "ruim", "iluminacao": {"efeito": "Inexistente"}}],
            "dispositivos": {"a": {"ativo": false, "posicao": {"x": 1}, "zonas": {"z": {"leds": 30, "iluminacao": {"efeito": "Inexistente", "velocidade": 0.25}}, "y": 3}}, "b": 5}}"##;
        fs::write(p.0.join(NOME), texto).unwrap();
        let (c, aviso) = Armazem::novo(&p.0).carregar();
        assert!(aviso.is_some() && !c.ligado);
        assert_eq!((c.global.efeito, c.global.brilho, c.global.cores.as_slice()), (TipoEfeito::Fixo, 0.5, &[Cor::nova(0, 0, 255)][..]));
        assert_eq!(c.global.camadas.iter().map(|c| c.efeito).collect::<Vec<_>>(), [TipoEfeito::Fogo]);
        assert_eq!((c.preferencias.fps, c.preferencias.cor_ao_desligar), (24, Cor::PRETO));
        assert_eq!(c.presets.len(), 1);
        assert!(!c.dispositivos["a"].ativo);
        let z = &c.dispositivos["a"].zonas["z"];
        assert_eq!((z.leds, z.iluminacao.as_ref().unwrap().velocidade), (Some(30), 0.25));
        assert!(nomes(&p).iter().any(|n| n.starts_with("config.json.original-")));
    }

    #[test]
    fn assistente_so_para_quem_chega_agora() {
        for (texto, visto) in [(r#"{"dispositivos": {"a": {}}}"#, true), (r#"{"dispositivos": {}}"#, false), ("{}", false), (r#"{"dispositivos": {"a": {}}, "assistente_visto": false}"#, false), (r#"{"dispositivos": {"a": {}}, "versao": 9}"#, true)] {
            let p = Pasta::nova("veterano");
            fs::write(p.0.join(NOME), texto).unwrap();
            assert_eq!(Armazem::novo(&p.0).carregar().0.assistente_visto, visto, "{texto}");
        }
        let p = Pasta::nova("recem-chegado");
        let mut a = Armazem::novo(&p.0);
        let (mut c, _) = a.carregar();
        assert!(!c.assistente_visto);
        // O primeiro dispositivo achado grava o arquivo; reiniciar no meio do assistente nao o dispensa.
        c.dispositivos.insert("a".into(), ConfigDispositivo::default());
        a.gravar(&c).unwrap();
        assert!(!Armazem::novo(&p.0).carregar().0.assistente_visto);
    }

    #[test]
    fn campos_desconhecidos_na_mesma_versao_nao_incomodam() {
        let p = Pasta::nova("extra");
        fs::write(p.0.join(NOME), b"\xEF\xBB\xBF{\"ligado\": false, \"extra\": 1}").unwrap();
        let (c, aviso) = Armazem::novo(&p.0).carregar();
        assert!(!c.ligado && aviso.is_none());
    }

    #[test]
    fn debounce_junta_mas_nao_adia_para_sempre() {
        let (espera, maximo) = (Duration::from_millis(700), Duration::from_secs(5));
        let t0 = Instant::now();
        let mut d = Debounce::default();
        assert_eq!(d.prazo(espera, maximo), None);
        d.marcar(t0);
        assert_eq!(d.prazo(espera, maximo), Some(t0 + espera));
        d.marcar(t0 + Duration::from_secs(1));
        assert_eq!(d.prazo(espera, maximo), Some(t0 + Duration::from_secs(1) + espera));
        d.marcar(t0 + Duration::from_secs(9));
        assert_eq!(d.prazo(espera, maximo), Some(t0 + maximo));
        d.limpar();
        assert_eq!(d.prazo(espera, maximo), None);
    }
}
