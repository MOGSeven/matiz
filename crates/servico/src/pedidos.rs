//! Efeito de cada pedido sobre a configuracao. Tudo que chega aqui e entrada nao confiavel.
use crate::fonte::id_manual;
use matiz_nucleo::{Config, DispositivoManual, Ligacao, Pedido, Preset};

pub const DESCONHECIDO: &str = "Dispositivo não encontrado.";

/// Aplica o pedido e devolve a configuracao ja normalizada. `zonas_de` informa as zonas de um dispositivo presente.
pub fn aplicar(atual: &Config, pedido: Pedido, zonas_de: impl Fn(&str) -> Option<Vec<String>>) -> Result<Config, String> {
    let mut c = atual.clone();
    match pedido {
        Pedido::Ligar(v) => c.ligado = v,
        Pedido::Alternar => c.ligado = !c.ligado,
        Pedido::DefinirGlobal(i) => c.global = i,
        Pedido::SincronizarTudo => {
            for d in c.dispositivos.values_mut() {
                d.sincronizado = true;
                d.zonas.values_mut().for_each(|z| z.iluminacao = None);
            }
        }
        Pedido::DefinirDispositivo { id, mut config } => {
            let zonas = zonas_de(&id);
            let antes = c.dispositivos.get(&id);
            if antes.is_none() && zonas.is_none() {
                return Err(DESCONHECIDO.into());
            }
            // So zonas que existem, para o arquivo nao crescer com nomes inventados.
            config.zonas.retain(|z, _| zonas.as_ref().is_some_and(|l| l.contains(z)) || antes.is_some_and(|a| a.zonas.contains_key(z)));
            c.dispositivos.insert(id, config);
        }
        Pedido::DefinirPreferencias(p) => c.preferencias = p,
        Pedido::SalvarPreset { nome, iluminacao } => {
            let nome: String = nome.trim().chars().take(40).collect();
            let nome = nome.trim_end().to_string();
            if nome.is_empty() {
                return Err("Dê um nome ao preset.".into());
            }
            match c.presets.iter().position(|p| p.nome == nome) {
                Some(i) => c.presets[i].iluminacao = iluminacao,
                None if c.presets.len() >= Config::MAX_PRESETS => return Err(format!("Limite de {} presets atingido. Exclua algum antes de salvar outro.", Config::MAX_PRESETS)),
                None => c.presets.push(Preset { nome, iluminacao }),
            }
        }
        Pedido::ExcluirPreset { nome } => {
            let antes = c.presets.len();
            c.presets.retain(|p| p.nome != nome);
            if c.presets.len() == antes {
                return Err("Preset não encontrado.".into());
            }
        }
        Pedido::SalvarManual(m) => salvar_manual(&mut c, m)?,
        Pedido::ExcluirManual { chave } => {
            let antes = c.manuais.len();
            c.manuais.retain(|m| m.chave != chave);
            if c.manuais.len() == antes {
                return Err(DESCONHECIDO.into());
            }
            c.dispositivos.remove(&id_manual(&chave));
        }
        Pedido::AssistenteVisto => c.assistente_visto = true,
        Pedido::Estado
        | Pedido::Baterias
        | Pedido::Identificar { .. }
        | Pedido::GravarInicializacao { .. }
        | Pedido::Redetectar
        | Pedido::EmJogo(_)
        | Pedido::ProcurarAtualizacao
        | Pedido::InstalarAtualizacao
        | Pedido::TestarZona { .. }
        | Pedido::EncerrarTeste
        | Pedido::Inventario
        | Pedido::PortasSeriais => return Err("Pedido não altera a configuração.".into()),
    }
    c.normalizar();
    Ok(c)
}

fn salvar_manual(c: &mut Config, mut m: DispositivoManual) -> Result<(), String> {
    m.nome = m.nome.trim().chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim_end().into();
    if m.nome.is_empty() {
        return Err("Dê um nome ao dispositivo.".into());
    }
    m.ligacao.valida()?;
    m.montagem.normalizar();
    if let Some(outro) = c.manuais.iter().find(|o| o.chave != m.chave && mesmo_destino(&o.ligacao, &m.ligacao)) {
        return Err(format!("\"{}\" já usa esta ligação.", outro.nome));
    }
    if m.chave.is_empty() {
        if c.manuais.len() >= Config::MAX_MANUAIS {
            return Err(format!("Limite de {} dispositivos cadastrados atingido.", Config::MAX_MANUAIS));
        }
        let livre = |k: &String| !c.manuais.iter().any(|o| o.chave == *k) && !c.dispositivos.contains_key(&id_manual(k));
        m.chave = (1..).map(|n| format!("m{n}")).find(livre).unwrap_or_default();
        c.manuais.push(m);
        return Ok(());
    }
    let i = c.manuais.iter().position(|o| o.chave == m.chave).ok_or(DESCONHECIDO)?;
    c.manuais[i] = m;
    Ok(())
}

/// Dois cadastros no mesmo lugar brigariam pela porta ou pelas cores.
fn mesmo_destino(a: &Ligacao, b: &Ligacao) -> bool {
    match (a, b) {
        (Ligacao::Wled { endereco: a }, Ligacao::Wled { endereco: b }) => a == b,
        (Ligacao::Serial { porta: a, .. }, Ligacao::Serial { porta: b, .. }) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use matiz_nucleo::{Montagem, TipoDispositivo};
    use matiz_nucleo::{ConfigDispositivo, ConfigZona, Cor, Iluminacao, Preferencias};

    fn zonas(id: &str) -> Option<Vec<String>> {
        (id == "a").then(|| vec!["z1".into(), "z2".into()])
    }

    fn fazer(c: &Config, p: Pedido) -> Result<Config, String> {
        aplicar(c, p, zonas)
    }

    #[test]
    fn valida_id_zonas_e_faixas() {
        let mut cfg = ConfigDispositivo { brilho: f32::NAN, ..Default::default() };
        cfg.zonas.insert("z1".into(), ConfigZona { leds: Some(9), iluminacao: Some(Iluminacao { brilho: 7.0, ..Default::default() }), ..Default::default() });
        cfg.zonas.insert("inventada".into(), ConfigZona::default());
        let c = Config::default();
        assert!(fazer(&c, Pedido::DefinirDispositivo { id: "nao-existe".into(), config: cfg.clone() }).is_err());
        let c = fazer(&c, Pedido::DefinirDispositivo { id: "a".into(), config: cfg }).unwrap();
        let d = &c.dispositivos["a"];
        assert_eq!((d.brilho, d.zonas.len()), (1.0, 1));
        assert_eq!(d.zonas["z1"].iluminacao.as_ref().unwrap().brilho, 1.0);

        let c = fazer(&c, Pedido::SincronizarTudo).unwrap();
        assert_eq!(c.dispositivos["a"].zonas["z1"], ConfigZona { leds: Some(9), ..Default::default() });
        let c = fazer(&c, Pedido::DefinirPreferencias(Preferencias { fps: 255, ..Default::default() })).unwrap();
        assert_eq!(c.preferencias.fps, 60);
        let sem_cores = Iluminacao { cores: vec![], velocidade: -1.0, ..Default::default() };
        let c = fazer(&c, Pedido::DefinirGlobal(sem_cores)).unwrap();
        assert_eq!((c.global.cores.len(), c.global.velocidade), (1, 0.0));
        assert!(!fazer(&c, Pedido::Alternar).unwrap().ligado);
    }

    #[test]
    fn cadastro_manual_e_validado() {
        let serial = |porta: &str| Ligacao::Serial { porta: porta.into(), velocidade: 115_200 };
        let m = |chave: &str, nome: &str, ligacao| DispositivoManual { chave: chave.into(), nome: nome.into(), tipo: TipoDispositivo::Fita, ligacao, montagem: Montagem::default() };
        let mut c = Config::default();
        for ruim in [m("", "  \n ", serial("COM3")), m("", "x", serial("COM0")), m("", "x", serial(r"\\.\COM3")), m("", "x", Ligacao::Wled { endereco: [8, 8, 8, 8].into() }), m("m7", "x", serial("COM3")), m("../x", "x", serial("COM3"))] {
            assert!(fazer(&c, Pedido::SalvarManual(ruim.clone())).is_err(), "{ruim:?}");
        }
        c = fazer(&c, Pedido::SalvarManual(m("", " Fita\u{7} da mesa ", serial("COM3")))).unwrap();
        assert_eq!((c.manuais[0].chave.as_str(), c.manuais[0].nome.as_str()), ("m1", "Fita da mesa"));
        assert!(fazer(&c, Pedido::SalvarManual(m("", "outra", serial("COM3")))).unwrap_err().contains("Fita da mesa"));
        let mut grande = m("m1", "Fita", Ligacao::Wled { endereco: [192, 168, 0, 9].into() });
        (grande.montagem.leds_por_peca, grande.montagem.quantidade, grande.montagem.giro) = (u16::MAX, 200, f32::NAN);
        c = fazer(&c, Pedido::SalvarManual(grande)).unwrap();
        assert!(c.manuais.len() == 1 && c.manuais[0].nome == "Fita" && c.manuais[0].montagem.total() <= Montagem::MAX_LEDS);

        for n in 2..=Config::MAX_MANUAIS {
            c = fazer(&c, Pedido::SalvarManual(m("", "n", serial(&format!("COM{n}"))))).unwrap();
        }
        assert!(fazer(&c, Pedido::SalvarManual(m("", "n", serial("COM99")))).is_err());
        c.dispositivos.insert("manual:m1".into(), ConfigDispositivo::default());
        c = fazer(&c, Pedido::ExcluirManual { chave: "m1".into() }).unwrap();
        assert!(!c.dispositivos.contains_key("manual:m1") && fazer(&c, Pedido::ExcluirManual { chave: "m1".into() }).is_err());
        assert!(fazer(&c, Pedido::AssistenteVisto).unwrap().assistente_visto);
    }

    #[test]
    fn presets_tem_nome_unico_e_limite() {
        let i = |r| Iluminacao::fixa(Cor::nova(r, 0, 0));
        let mut c = Config::default();
        assert!(fazer(&c, Pedido::SalvarPreset { nome: "  ".into(), iluminacao: i(0) }).is_err());
        for n in 0..Config::MAX_PRESETS {
            c = fazer(&c, Pedido::SalvarPreset { nome: format!(" p{n} "), iluminacao: i(1) }).unwrap();
        }
        assert!(fazer(&c, Pedido::SalvarPreset { nome: "mais um".into(), iluminacao: i(1) }).is_err());
        c = fazer(&c, Pedido::SalvarPreset { nome: "p3".into(), iluminacao: i(9) }).unwrap();
        assert_eq!((c.presets.len(), c.presets[3].iluminacao.cor_principal().r), (Config::MAX_PRESETS, 9));
        c = fazer(&c, Pedido::ExcluirPreset { nome: "p3".into() }).unwrap();
        assert!(fazer(&c, Pedido::ExcluirPreset { nome: "p3".into() }).is_err());
        // Cortar em 40 caracteres pode terminar em espaco; o nome salvo e o comparado precisam ser iguais.
        let longo = format!("{} cauda", "n".repeat(39));
        for _ in 0..2 {
            c = fazer(&c, Pedido::SalvarPreset { nome: longo.clone(), iluminacao: i(2) }).unwrap();
        }
        assert_eq!(c.presets.len(), Config::MAX_PRESETS);
    }
}
