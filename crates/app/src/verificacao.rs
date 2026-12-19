//! O que vale conferir neste PC, calculado do estado do servico e do que so a sessao do usuario enxerga, e o relatorio
//! para pedir suporte a uma peca. Sem efeitos colaterais.
use matiz_nucleo::relato::Assunto;
use matiz_nucleo::{Encontrado, Estado, EstadoDispositivo, Ligacao, Situacao, Suporte};

/// O que o servico nao ve, porque roda fora da sessao do usuario.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Sessao {
    pub iluminacao_dinamica: bool,
}

/// Como resolver um item.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Acao {
    /// So explica: quem resolve e o usuario, fora do Matiz.
    Instrucao,
    /// O assistente que descobre o que esta ligado.
    Descobrir { id: String },
    /// O painel do dispositivo.
    Dispositivo { id: String },
    /// A tela do Windows; nada e mudado por nos.
    AbrirNoWindows,
    /// Liga a pausa quando outro programa de RGB estiver aberto.
    PausarEmConflito,
}

impl Acao {
    pub fn rotulo(&self) -> Option<&'static str> {
        match self {
            Acao::Instrucao => None,
            Acao::Descobrir { .. } => Some("Descobrir o que está ligado"),
            Acao::Dispositivo { .. } => Some("Ver o dispositivo"),
            Acao::AbrirNoWindows => Some("Abrir no Windows"),
            Acao::PausarEmConflito => Some("Pausar enquanto isso"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Item {
    /// Identifica o item para dispensar. Muda quando o problema muda, para um caso novo voltar a aparecer.
    pub chave: String,
    pub titulo: String,
    pub texto: String,
    pub acao: Acao,
}

fn juntar(nomes: &[String]) -> String {
    match nomes {
        [] => String::new(),
        [um] => um.clone(),
        [inicio @ .., ultimo] => format!("{} e {ultimo}", inicio.join(", ")),
    }
}

/// Nome curto de uma saida: o codigo entre parenteses, que e o que esta escrito na placa.
pub fn nome_da_saida(nome: &str) -> &str {
    nome.split_once('(').and_then(|(_, r)| r.strip_suffix(')')).unwrap_or(nome)
}

/// Saidas que aceitam qualquer coisa e sobre as quais ninguem disse nada ainda.
pub fn saidas_sem_montagem<'a>(e: &'a Estado, d: &'a EstadoDispositivo) -> Vec<&'a matiz_nucleo::Zona> {
    let cfg = e.config.dispositivos.get(&d.info.id);
    if cfg.is_some_and(|c| !c.ativo) || d.situacao == Situacao::AguardandoConfirmacao {
        return Vec::new();
    }
    let resolvida = |z: &matiz_nucleo::Zona| cfg.and_then(|c| c.zonas.get(&z.id)).is_some_and(|c| c.vazia || c.montagem.is_some());
    d.info.zonas.iter().filter(|z| z.redimensionavel.is_some() && !resolvida(z)).collect()
}

/// Avisos do servico que ja viram um item aqui, com explicacao melhor.
pub fn coberto(aviso: &str) -> bool {
    aviso.contains("PawnIO")
}

pub fn itens(e: &Estado, s: Sessao) -> Vec<Item> {
    let mut v = Vec::new();
    for d in e.dispositivos.iter().filter(|d| d.situacao == Situacao::AguardandoConfirmacao) {
        v.push(Item {
            chave: format!("confirmar:{}", d.info.id),
            titulo: format!("{} precisa da sua confirmação", d.info.nome),
            texto: "Este modelo nunca foi conferido. O Matiz não enviou nada a ele e espera você decidir.".into(),
            acao: Acao::Dispositivo { id: d.info.id.clone() },
        });
    }
    if !e.conflitos.is_empty() {
        let nomes: Vec<String> = e.conflitos.iter().map(|p| crate::app::nome_do_programa(p)).collect();
        let pausado = e.config.preferencias.pausar_em_conflito;
        let efeito = if pausado { "O Matiz está parado enquanto ele estiver aberto." } else { "Os dois podem disputar as mesmas luzes e fazê-las piscar." };
        v.push(Item {
            chave: format!("conflito:{}", nomes.join("+")),
            titulo: format!("Outro programa de RGB aberto: {}", juntar(&nomes)),
            texto: format!("{efeito} Para usar só o Matiz, feche o outro pelo ícone perto do relógio e tire-o da inicialização do Windows."),
            acao: if pausado { Acao::Instrucao } else { Acao::PausarEmConflito },
        });
    }
    if s.iluminacao_dinamica {
        v.push(Item {
            chave: "iluminacao-dinamica".into(),
            titulo: "A Iluminação Dinâmica do Windows está ligada".into(),
            texto: "Ela pode mandar cores para as mesmas peças e brigar com o Matiz. Na tela do Windows, desligue “Usar iluminação dinâmica em meus dispositivos”.".into(),
            acao: Acao::AbrirNoWindows,
        });
    }
    for d in &e.dispositivos {
        if d.estatisticas.iter().any(|x| x.rotulo == "LEDs na BIOS" && x.valor == "desligados") {
            v.push(Item {
                chave: format!("bios:{}", d.info.id),
                titulo: "As luzes da placa estão desligadas na BIOS".into(),
                texto: "Por isso o que está ligado na placa não acende, seja qual for o programa. Reinicie o PC, entre na BIOS (quase sempre com a tecla Delete) e ligue a opção de LEDs da placa. Nas MSI, ela se chama EZ LED Control. O Matiz não mexe na BIOS.".into(),
                acao: Acao::Instrucao,
            });
        }
        let saidas = saidas_sem_montagem(e, d);
        if !saidas.is_empty() {
            let nomes: Vec<String> = saidas.iter().map(|z| nome_da_saida(&z.nome).to_string()).collect();
            let muitas = nomes.len() > 1;
            v.push(Item {
                chave: format!("saidas:{}:{}", d.info.id, saidas.iter().map(|z| z.id.as_str()).collect::<Vec<_>>().join("+")),
                titulo: if muitas { format!("Conte ao Matiz o que está ligado em {}", juntar(&nomes)) } else { format!("Conte ao Matiz o que está ligado em {}", nomes[0]) },
                texto: "Sabendo quantos LEDs há e em que formato, o efeito cabe inteiro na peça. São poucas perguntas sobre as cores que você vê.".into(),
                acao: Acao::Descobrir { id: d.info.id.clone() },
            });
        }
    }
    if e.avisos.iter().any(|a| coberto(a)) {
        v.push(Item {
            chave: "pawnio".into(),
            titulo: "Falta o driver que fala com as memórias RAM".into(),
            texto: "Sem o PawnIO, o Matiz não alcança as luzes das memórias; o resto funciona. É um driver gratuito e assinado, de outro projeto. Para instalar, baixe no site oficial: pawnio.eu. Depois, volte aqui e use “Procurar dispositivos”.".into(),
            acao: Acao::Instrucao,
        });
    }
    v
}

/// Texto para colar em uma pagina publica. Leva modelos, identificacao tecnica e situacao. Nunca leva numeros de serie,
/// apelidos, nomes de cadastros, enderecos, portas, ids ou nome de usuario: nada disso e escrito e, por garantia, o texto
/// pronto ainda passa por `limpar`, porque erros e avisos vem prontos do servico.
pub fn relatorio(e: &Estado, inventario: &[Encontrado], assunto: Assunto, windows: &str) -> String {
    let problema = assunto == Assunto::Problema;
    let mut t = format!("Matiz {}\n{windows}\n", e.versao);
    for (rotulo, valor) in [("Placa-mãe", &e.sistema.placa_mae), ("BIOS", &e.sistema.bios)] {
        if !valor.is_empty() {
            t += &format!("{rotulo}: {valor}\n");
        }
    }
    t += "\nControlados pelo Matiz\n";
    if e.dispositivos.is_empty() {
        t += "- nenhum\n";
    }
    for d in &e.dispositivos {
        let i = &d.info;
        let situacao = match &d.situacao {
            Situacao::Funcionando => "funcionando".into(),
            Situacao::Desativado => "desativado pelo usuário".into(),
            Situacao::AguardandoConfirmacao => "aguardando confirmação".into(),
            Situacao::Pausado => "pausado".into(),
            Situacao::Erro(m) if problema => format!("erro: {m}"),
            Situacao::Erro(_) => "com erro".to_string(),
        };
        if i.id.starts_with("manual:") {
            t += &format!("- Cadastrado pelo usuário, {}, {} LEDs: {situacao}\n", if i.conexao.starts_with("WLED") { "WLED" } else { "porta serial" }, i.total_leds());
        } else {
            let firmware = i.firmware.as_ref().map(|f| format!(", firmware {f}")).unwrap_or_default();
            t += &format!("- {}, {} {}, {}, {} LEDs{firmware}: {situacao}\n", i.tipo.nome(), i.fabricante, i.modelo, i.conexao, i.total_leds());
        }
        if problema {
            let numeros: Vec<String> = d.estatisticas.iter().map(|x| format!("{} {}", x.rotulo.to_lowercase(), x.valor)).collect();
            if !numeros.is_empty() {
                t += &format!("  {}\n", numeros.join("; "));
            }
        }
    }
    let outros: Vec<_> = inventario.iter().filter_map(|x| if let Suporte::SemSuporte(m) = &x.suporte { Some((x, m)) } else { None }).collect();
    t += "\nEncontrados, sem controle\n";
    for (x, motivo) in &outros {
        t += &format!("- {}, {} {}, {}, {}: {motivo}\n", x.tipo.nome(), x.fabricante, x.nome, x.conexao, x.tecnico);
    }
    if outros.is_empty() {
        t += "- nenhum\n";
    }
    if problema {
        let conflitos: Vec<String> = e.conflitos.iter().map(|c| crate::app::nome_do_programa(c)).collect();
        t += &format!("\nOutros programas de RGB abertos: {}\n", if conflitos.is_empty() { "nenhum".into() } else { juntar(&conflitos) });
        if e.modo_jogo_ativo {
            t += "Modo de Jogo ativo\n";
        }
        if !e.avisos.is_empty() {
            t += "\nAvisos\n";
            e.avisos.iter().for_each(|a| t += &format!("- {a}\n"));
        }
    }
    limpar(&t, &segredos(e))
}

/// Sem o servico ainda da para relatar: e justamente um dos problemas possiveis.
pub fn relatorio_sem_servico(windows: &str) -> String {
    format!("Matiz {}\n{windows}\n\nO serviço do Matiz não respondeu.\n", matiz_nucleo::VERSAO)
}

/// Tudo que identifica a pessoa ou o aparelho dela e que poderia aparecer dentro de um erro ou aviso.
fn segredos(e: &Estado) -> Vec<String> {
    let mut v: Vec<String> = ["USERNAME", "COMPUTERNAME"].iter().filter_map(|k| std::env::var(k).ok()).collect();
    for m in &e.config.manuais {
        v.extend([m.nome.clone(), m.chave.clone()]);
        match &m.ligacao {
            Ligacao::Wled { endereco } => v.push(endereco.to_string()),
            Ligacao::Serial { porta, .. } => v.push(porta.clone()),
        }
    }
    v.extend(e.config.dispositivos.values().filter_map(|c| c.apelido.clone()));
    let ids = e.dispositivos.iter().map(|d| &d.info.id).chain(e.config.dispositivos.keys());
    // Depois do tipo, o id traz numeros de serie ou caminhos. Pedacos curtos ou so de letras nao identificam nada.
    v.extend(ids.clone().filter(|i| i.contains(':')).cloned());
    v.extend(ids.flat_map(|i| i.split(':').skip(1)).filter(|p| p.len() >= 6 && p.bytes().any(|b| b.is_ascii_digit())).map(str::to_owned));
    v.retain(|s| s.trim().chars().count() >= 3);
    v.sort_by_key(|s| std::cmp::Reverse(s.len()));
    v.dedup();
    v
}

fn limpar(texto: &str, segredos: &[String]) -> String {
    let mut t = texto.to_owned();
    for s in segredos {
        t = t.replace(s.as_str(), "[removido]");
    }
    let mut saida = String::with_capacity(t.len());
    let mut resto = t.as_str();
    while !resto.is_empty() {
        let fim = resto.find(|c: char| !(c.is_alphanumeric() || c == '.')).unwrap_or(resto.len());
        let (palavra, depois) = resto.split_at(fim);
        let nua = palavra.trim_end_matches('.');
        let da_rede = nua.parse::<std::net::Ipv4Addr>().is_ok_and(|i| i.is_private() || i.is_loopback() || i.is_link_local());
        let porta = nua.strip_prefix("COM").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if da_rede || porta {
            saida += if da_rede { "[endereço]" } else { "[porta]" };
            saida += &palavra[nua.len()..];
        } else {
            saida += palavra;
        }
        let mut letras = depois.chars();
        saida.extend(letras.next());
        resto = letras.as_str();
    }
    // Um caminho de arquivo traz o nome da conta logo depois de "Users".
    let mut partes = saida.split(r"\Users\");
    let mut limpa = partes.next().unwrap_or_default().to_owned();
    for p in partes {
        let fim = p.find(['\\', '\n', '"']).unwrap_or(p.len());
        limpa += r"\Users\[removido]";
        limpa += &p[fim..];
    }
    limpa
}
#[cfg(test)]
mod testes {
    use super::*;
    use crate::comunicacao::Servico;
    use crate::simulacao::{estado_inicial, Cena, Simulacao};
    use matiz_nucleo::{Pedido, Resposta, TipoDispositivo};

    fn cena(c: Cena) -> Estado {
        match Simulacao::nova(c).pedir(&Pedido::Estado) {
            Ok(Resposta::Estado(e)) => *e,
            _ => panic!("sem estado"),
        }
    }

    fn chaves(e: &Estado, s: Sessao) -> Vec<String> {
        itens(e, s).into_iter().map(|i| i.chave.split(':').next().unwrap_or_default().to_string()).collect()
    }

    #[test]
    fn pc_configurado_nao_tem_o_que_conferir() {
        assert!(itens(&estado_inicial(), Sessao::default()).is_empty());
    }

    #[test]
    fn cada_problema_vira_um_item_com_saida() {
        let e = cena(Cena::Verificar);
        assert_eq!(chaves(&e, Sessao { iluminacao_dinamica: true }), ["iluminacao-dinamica", "bios", "saidas", "pawnio"]);
        let i = itens(&e, Sessao::default());
        let pawn = i.iter().find(|i| i.chave == "pawnio").unwrap();
        assert!(pawn.texto.contains("pawnio.eu") && pawn.acao == Acao::Instrucao, "explica, sem baixar");
        assert!(i.iter().find(|i| i.chave.starts_with("saidas")).unwrap().titulo.ends_with("JRAINBOW1 e JRAINBOW2"));
        assert_eq!(chaves(&cena(Cena::NaoTestado), Sessao::default()), ["confirmar"]);
    }

    #[test]
    fn conflito_oferece_pausa_so_quando_ela_esta_desligada() {
        let mut e = cena(Cena::Conflito);
        assert_eq!(itens(&e, Sessao::default())[0].acao, Acao::Instrucao);
        e.config.preferencias.pausar_em_conflito = false;
        assert_eq!(itens(&e, Sessao::default())[0].acao, Acao::PausarEmConflito);
    }

    #[test]
    fn saida_resolvida_ou_dispositivo_fora_do_matiz_nao_incomoda() {
        let mut e = cena(Cena::PrimeiroUso);
        assert_eq!(saidas_sem_montagem(&e, &e.dispositivos[0]).len(), 2);
        let id = e.dispositivos[0].info.id.clone();
        let antes = itens(&e, Sessao::default())[0].chave.clone();
        e.config.dispositivos.get_mut(&id).unwrap().zonas.entry("jrainbow1".into()).or_default().vazia = true;
        assert_eq!(saidas_sem_montagem(&e, &e.dispositivos[0]).len(), 1);
        assert_ne!(itens(&e, Sessao::default())[0].chave, antes, "dispensar um caso nao esconde outro");
        e.config.dispositivos.get_mut(&id).unwrap().ativo = false;
        assert!(itens(&e, Sessao::default()).is_empty());
    }

    fn teclado() -> Encontrado {
        Encontrado { nome: "K70".into(), fabricante: "Corsair".into(), tipo: TipoDispositivo::Teclado, conexao: "USB".into(), tecnico: "USB 1B1C:1B55".into(), suporte: Suporte::SemSuporte("Sem driver.".into()) }
    }

    #[test]
    fn relatorio_publico_nao_leva_dado_pessoal() {
        let mut e = cena(Cena::Wled);
        e.dispositivos[0].info.id = "msi-placa:7E2700000001".into();
        e.config.dispositivos.entry("simulado:gpu".into()).or_default().apelido = Some("Torre da Fulana".into());
        // O pior caso: o servico cita tudo dentro de um erro ou aviso.
        e.dispositivos[1].situacao = Situacao::Erro("msi-placa:7E2700000001 e Torre da Fulana falharam".into());
        let (wled, serial) = (e.dispositivos.len() - 2, e.dispositivos.len() - 1);
        e.dispositivos[wled].situacao = Situacao::Erro("Luminária da mesa não respondeu em 192.168.0.50:21324.".into());
        e.dispositivos[serial].situacao = Situacao::Erro("Fita do monitor: a porta COM3 está ocupada".into());
        e.avisos = vec![r"Falha ao ler C:\Users\fulana\AppData\x.json em 10.0.0.7".into()];
        for assunto in [Assunto::Problema, Assunto::Dispositivo] {
            let t = relatorio(&e, &[teclado()], assunto, "Windows 11 (26100)");
            for proibido in ["7E2700000001", "Fulana", "fulana", "192.168", "10.0.0.7", "COM3", "Luminária", "Fita do monitor", "manual:", "sim0", "simulado:", "msi-placa:"] {
                assert!(!t.contains(proibido), "{proibido} em\n{t}");
            }
            assert!(t.contains("Windows 11 (26100)") && t.contains("Corsair K70, USB, USB 1B1C:1B55: Sem driver.") && t.contains("Cadastrado pelo usuário, WLED, 24 LEDs"), "{t}");
        }
        let t = relatorio(&e, &[], Assunto::Problema, "Windows 11 (26100)");
        assert!(t.contains("está ocupada") && t.contains(r"C:\Users\[removido]\AppData\x.json em [endereço]"), "o que ajuda fica: {t}");
    }

    #[test]
    fn limpeza_nao_estraga_dado_tecnico() {
        for intacto in ["firmware 1.0.0.12", "AX5U6000C3016G", "USB 1B1C:1B55, página FF42", "COMBO e COM", "BIOS 1.L0.", "latência 1,8 ms"] {
            assert_eq!(limpar(intacto, &[]), intacto);
        }
        assert_eq!(limpar("em 192.168.1.9, COM12.", &[]), "em [endereço], [porta].");
        assert_eq!(limpar("ação em C:\\Users\\zé", &[]), "ação em C:\\Users\\[removido]");
    }

    #[test]
    fn relatorio_de_problema_traz_situacao_e_avisos() {
        let e = cena(Cena::Verificar);
        let t = relatorio(&e, &[], Assunto::Problema, "Windows 11 (26100)");
        assert!(t.contains("leds na bios desligados") && t.contains("PawnIO") && t.contains("Outros programas de RGB abertos: nenhum"), "{t}");
        assert!(!relatorio(&e, &[], Assunto::Dispositivo, "x").contains("PawnIO"));
        assert!(relatorio(&cena(Cena::Conflito), &[], Assunto::Problema, "x").contains("abertos: SignalRGB"));
        assert!(relatorio_sem_servico("Windows 10 (19045)").contains("não respondeu"));
    }
}