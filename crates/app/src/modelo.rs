//! Estado otimista: o que o usuario mexe aparece na hora e o que volta do servico nao desfaz o que ainda nao foi confirmado.
use matiz_nucleo::atualizacao::Atualizacao;
use matiz_nucleo::{Config, ConfigDispositivo, Estado, Iluminacao, InfoDispositivo, Led, ModoJogo, Pedido, Preset, Situacao};
use std::collections::VecDeque;
use std::time::Instant;

/// Pedidos com a mesma chave se substituem: so o ultimo importa.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Chave {
    Ligar,
    Global,
    Dispositivo(String),
    Preferencias,
    /// O teste de zona: mostrar outro ou encerrar substitui o que ainda nao saiu.
    Teste,
}

pub fn chave(pedido: &Pedido) -> Option<Chave> {
    match pedido {
        Pedido::Ligar(_) => Some(Chave::Ligar),
        Pedido::DefinirGlobal(_) => Some(Chave::Global),
        Pedido::DefinirDispositivo { id, .. } => Some(Chave::Dispositivo(id.clone())),
        Pedido::DefinirPreferencias(_) => Some(Chave::Preferencias),
        Pedido::TestarZona { .. } | Pedido::EncerrarTeste => Some(Chave::Teste),
        _ => None,
    }
}

/// Enfileira, trocando no lugar um pedido de mesma chave, desde que nada sem chave (que pode depender da ordem) venha depois dele.
pub fn enfileirar(fila: &mut VecDeque<(u64, Pedido)>, seq: u64, pedido: Pedido) {
    if let Some(nova) = chave(&pedido) {
        for item in fila.iter_mut().rev() {
            match chave(&item.1) {
                Some(c) if c == nova => {
                    *item = (seq, pedido);
                    return;
                }
                Some(_) => {}
                None => break,
            }
        }
    }
    fila.push_back((seq, pedido));
}

/// LEDs em linha, como o servico cria nas saidas redimensionaveis.
pub fn linha_de_leds(quantidade: u16) -> Vec<Led> {
    let ultimo = quantidade.saturating_sub(1).max(1) as f32;
    (0..quantidade).map(|i| Led { nome: format!("LED {}", i + 1), x: if quantidade > 1 { i as f32 / ultimo } else { 0.5 }, y: 0.5 }).collect()
}

fn redimensionar(info: &mut InfoDispositivo, config: &ConfigDispositivo) {
    for zona in &mut info.zonas {
        let Some((min, max)) = zona.redimensionavel else { continue };
        let Some(cfg) = config.zonas.get(&zona.id) else { continue };
        let Some(leds) = (if cfg.vazia { Some(min) } else { cfg.montagem.as_ref().map(|m| m.total()).or(cfg.leds) }) else { continue };
        let leds = leds.clamp(min, max);
        if zona.leds.len() != leds as usize {
            zona.leds = linha_de_leds(leds);
        }
    }
}

/// Modelo nunca conferido que o usuario ainda nao liberou: nada foi enviado a ele.
pub fn espera_confirmacao(info: &InfoDispositivo, config: &ConfigDispositivo) -> bool {
    info.capacidades.exige_confirmacao && !config.confirmado
}

pub fn id_manual(chave: &str) -> String {
    format!("manual:{chave}")
}

/// Efeito de um pedido sobre o estado; repete o que o servico fara. Tambem e o servico do modo `--previa`.
pub fn aplicar(estado: &mut Estado, pedido: &Pedido) {
    let config: &mut Config = &mut estado.config;
    match pedido {
        Pedido::Ligar(v) => config.ligado = *v,
        Pedido::Alternar => config.ligado = !config.ligado,
        Pedido::DefinirGlobal(i) => {
            config.global = i.clone();
            config.global.normalizar();
        }
        Pedido::SincronizarTudo => {
            for d in &estado.dispositivos {
                config.dispositivos.entry(d.info.id.clone()).or_default();
            }
            for d in config.dispositivos.values_mut() {
                d.sincronizado = true;
                d.zonas.values_mut().for_each(|z| z.iluminacao = None);
            }
        }
        Pedido::DefinirDispositivo { id, config: novo } => {
            let mut novo = novo.clone();
            novo.normalizar();
            if let Some(d) = estado.dispositivos.iter_mut().find(|d| &d.info.id == id) {
                redimensionar(&mut d.info, &novo);
                if !novo.ativo {
                    d.situacao = Situacao::Desativado;
                } else if espera_confirmacao(&d.info, &novo) {
                    d.situacao = Situacao::AguardandoConfirmacao;
                } else if matches!(d.situacao, Situacao::Desativado | Situacao::AguardandoConfirmacao) {
                    d.situacao = Situacao::Funcionando;
                }
            }
            config.dispositivos.insert(id.clone(), novo);
        }
        Pedido::DefinirPreferencias(p) => {
            estado.modo_jogo_ativo = match p.modo_jogo {
                ModoJogo::Desligado => false,
                ModoJogo::Sempre => true,
                // Quem sabe se ha jogo e o servico; ate ele responder, vale o que ja valia, menos a vinda do Sempre.
                ModoJogo::Automatico => estado.modo_jogo_ativo && config.preferencias.modo_jogo == ModoJogo::Automatico,
            };
            config.preferencias = p.clone();
        }
        Pedido::SalvarPreset { nome, iluminacao } => {
            let nome: String = nome.trim().chars().take(40).collect();
            if nome.is_empty() {
                return;
            }
            if let Some(p) = config.presets.iter_mut().find(|p| p.nome == nome) {
                p.iluminacao = iluminacao.clone();
            } else if config.presets.len() < Config::MAX_PRESETS {
                config.presets.push(Preset { nome, iluminacao: iluminacao.clone() });
            }
        }
        Pedido::ExcluirPreset { nome } => config.presets.retain(|p| &p.nome != nome),
        // Sem `chave`, quem cria e o servico; o novo aparece no proximo estado.
        Pedido::SalvarManual(m) => {
            if let Some(antigo) = config.manuais.iter_mut().find(|a| a.chave == m.chave) {
                *antigo = m.clone();
            }
        }
        Pedido::ExcluirManual { chave } => {
            let id = id_manual(chave);
            config.manuais.retain(|m| &m.chave != chave);
            config.dispositivos.remove(&id);
            estado.dispositivos.retain(|d| d.info.id != id);
        }
        Pedido::AssistenteVisto => config.assistente_visto = true,
        Pedido::ProcurarAtualizacao if !matches!(estado.atualizacao, Atualizacao::Baixando { .. } | Atualizacao::Instalando { .. }) => estado.atualizacao = Atualizacao::Procurando,
        Pedido::ProcurarAtualizacao | Pedido::InstalarAtualizacao => {}
        Pedido::TestarZona { .. } | Pedido::EncerrarTeste | Pedido::Inventario | Pedido::PortasSeriais => {}
        Pedido::Estado | Pedido::Baterias | Pedido::EmJogo(_) | Pedido::Identificar { .. } | Pedido::GravarInicializacao { .. } | Pedido::Redetectar => {}
    }
}

/// O que a tela mostra: o ultimo estado confirmado com as mudancas ainda nao confirmadas por cima.
#[derive(Default)]
pub struct Modelo {
    pub estado: Option<Estado>,
    /// Muda quando algo que a tela mostra muda; as previas guardam o ultimo valor visto.
    pub revisao: u64,
    pendentes: VecDeque<(u64, Pedido)>,
    ultimo_seq: u64,
    relogio: Option<(f64, Instant)>,
}

impl Modelo {
    /// Aplica na hora e devolve o numero do pedido para o envio.
    pub fn mudar(&mut self, pedido: &Pedido) -> u64 {
        self.ultimo_seq += 1;
        if let Some(e) = &mut self.estado {
            aplicar(e, pedido);
            self.revisao += 1;
        }
        enfileirar(&mut self.pendentes, self.ultimo_seq, pedido.clone());
        self.ultimo_seq
    }

    /// Recebe o estado lido depois de o servico ter respondido todos os pedidos ate `ate`.
    pub fn receber(&mut self, mut novo: Estado, ate: u64) -> bool {
        self.pendentes.retain(|(seq, _)| *seq > ate);
        for (_, p) in &self.pendentes {
            aplicar(&mut novo, p);
        }
        let agora = Instant::now();
        // Pequenos atrasos do pipe nao podem fazer a animacao tremer: so acerta o relogio quando ha salto de verdade.
        if self.relogio.is_none_or(|(base, quando)| (base + (agora - quando).as_secs_f64() - novo.relogio).abs() > 0.15) {
            self.relogio = Some((novo.relogio, agora));
        }
        let mudou = match &self.estado {
            Some(atual) => {
                novo.relogio = atual.relogio;
                *atual != novo
            }
            None => true,
        };
        if mudou {
            self.estado = Some(novo);
            self.revisao += 1;
        }
        mudou
    }

    /// O servico recusou o pedido; o proximo estado recebido mostra o valor real.
    pub fn recusado(&mut self, seq: u64) {
        self.pendentes.retain(|(s, _)| *s != seq);
    }

    pub fn relogio(&self) -> f64 {
        self.relogio.map_or(0.0, |(base, quando)| base + quando.elapsed().as_secs_f64())
    }

    pub fn dispositivo(&self, id: &str) -> Option<ConfigDispositivo> {
        self.estado.as_ref().map(|e| e.config.dispositivos.get(id).cloned().unwrap_or_default())
    }

    pub fn global(&self) -> Iluminacao {
        self.estado.as_ref().map(|e| e.config.global.clone()).unwrap_or_default()
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::simulacao;
    use matiz_nucleo::Cor;

    fn global(brilho: f32) -> Pedido {
        Pedido::DefinirGlobal(Iluminacao { brilho, ..Iluminacao::fixa(Cor::BRANCO) })
    }

    fn brilho(m: &Modelo) -> f32 {
        m.estado.as_ref().unwrap().config.global.brilho
    }

    fn pronto() -> (Modelo, Estado) {
        let e = simulacao::estado_inicial();
        let mut m = Modelo::default();
        assert!(m.receber(e.clone(), 0));
        (m, e)
    }

    #[test]
    fn estado_atrasado_nao_desfaz_arrasto() {
        let (mut m, mut servidor) = pronto();
        let primeiro = m.mudar(&global(0.4));
        m.mudar(&global(0.2));
        aplicar(&mut servidor, &global(0.4));
        m.receber(servidor.clone(), primeiro);
        assert_eq!(brilho(&m), 0.2, "continua no valor do arrasto");
        aplicar(&mut servidor, &global(0.2));
        m.receber(servidor.clone(), 2);
        assert_eq!(brilho(&m), 0.2);
        aplicar(&mut servidor, &global(0.9));
        m.receber(servidor, 2);
        assert_eq!(brilho(&m), 0.9, "sem pendencia, vale o servico");
    }

    #[test]
    fn recusa_volta_ao_valor_do_servico() {
        let (mut m, servidor) = pronto();
        let antes = brilho(&m);
        let seq = m.mudar(&global(0.1));
        assert_eq!(brilho(&m), 0.1);
        m.recusado(seq);
        m.receber(servidor, 0);
        assert_eq!(brilho(&m), antes);
    }

    #[test]
    fn estado_igual_nao_muda_revisao() {
        let (mut m, mut servidor) = pronto();
        let r = m.revisao;
        servidor.relogio += 1.0;
        assert!(!m.receber(servidor, 0));
        assert_eq!(m.revisao, r);
    }

    #[test]
    fn fila_junta_por_chave_sem_trocar_a_ordem() {
        let mut f = VecDeque::new();
        enfileirar(&mut f, 1, global(0.1));
        enfileirar(&mut f, 2, Pedido::Ligar(true));
        enfileirar(&mut f, 3, global(0.3));
        assert_eq!(f.iter().map(|i| i.0).collect::<Vec<_>>(), [3, 2]);
        enfileirar(&mut f, 4, Pedido::SincronizarTudo);
        enfileirar(&mut f, 5, global(0.5));
        assert_eq!(f.iter().map(|i| i.0).collect::<Vec<_>>(), [3, 2, 4, 5], "nao atravessa pedido sem chave");
    }

    #[test]
    fn sincronizar_limpa_zonas_e_leds_respeitam_limites() {
        let (mut m, _) = pronto();
        let id = m.estado.as_ref().unwrap().dispositivos[0].info.id.clone();
        let mut c = m.dispositivo(&id).unwrap();
        c.sincronizado = false;
        let z = c.zonas.entry("jrainbow1".into()).or_default();
        z.leds = Some(9999);
        z.vazia = false;
        z.iluminacao = Some(Iluminacao::default());
        m.mudar(&Pedido::DefinirDispositivo { id: id.clone(), config: c });
        assert_eq!(m.estado.as_ref().unwrap().dispositivos[0].info.zonas[0].leds.len(), 200);
        m.mudar(&Pedido::SincronizarTudo);
        let c = m.dispositivo(&id).unwrap();
        assert!(c.sincronizado && c.zonas["jrainbow1"].iluminacao.is_none() && c.zonas["jrainbow1"].leds.is_some());
    }

    #[test]
    fn presets_tem_limite_e_substituem_pelo_nome() {
        let (mut m, _) = pronto();
        let salvar = |nome: &str| Pedido::SalvarPreset { nome: nome.into(), iluminacao: Iluminacao::default() };
        let n = m.estado.as_ref().unwrap().config.presets.len();
        m.mudar(&salvar("  Noite  "));
        m.mudar(&salvar("Noite"));
        m.mudar(&salvar("   "));
        assert_eq!(m.estado.as_ref().unwrap().config.presets.len(), n + 1);
        for i in 0..200 {
            m.mudar(&salvar(&format!("p{i}")));
        }
        assert_eq!(m.estado.as_ref().unwrap().config.presets.len(), Config::MAX_PRESETS);
    }
}