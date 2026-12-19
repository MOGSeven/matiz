//! Memorias RAM com controlador ENE (Aura). Fatos do protocolo: plugin ENE_RAM do SignalRGB e documentacao do OpenRGB.
//!
//! O registrador 0x802F (aplicar as cores diretas) so aparece no SignalRGB; o OpenRGB nao o usa. As cores vao na
//! ordem R, B, G.
use super::smbus::{self, Chip, Identidade, MutexNomeado, Smbus, MAX_BLOCO, REG_APLICAR, REG_APLICAR_CORES, REG_DIRETO, REG_MODO, SEM_ENDERECO};
use super::{achatar, pawnio, Envio, Historico, Limite};
use crate::sistema::{modulos_memoria, ModuloMemoria};
use crate::{simulado::linha, Controlador, Descoberta, ErroHw, Resultado};
use matiz_nucleo::{Capacidades, Cor, Estatistica, InfoDispositivo, Quadro, TipoDispositivo, Zona};
use std::sync::Arc;
use std::time::Duration;

/// Um quadro de 8 LEDs sao 3 selecoes e 3 escritas. No PC de referencia isso leva cerca de 10 ms por pente, com o
/// driver esperando ocupado: a 20 fps, dois pentes gastavam perto de 24% de um nucleo. A 12, o movimento em 8 LEDs
/// continua suave por quase metade do custo.
const FPS_MAX: u8 = 12;

/// Unico modelo conferido com o hardware de referencia.
const TESTADO: &str = "AUDA0-E6K5-0101";

pub(super) fn descobrir(d: &mut Descoberta) {
    static GRAVACOES: Limite = Limite::novo();
    let aberto = pawnio::abrir().and_then(|(p, portas)| Ok(Smbus::novo(Box::new(p), portas, MutexNomeado::abrir(MutexNomeado::SMBUS)?, &GRAVACOES)));
    match aberto {
        Ok(s) => procurar(Arc::new(s), &modulos_memoria(), d),
        Err(e) => d.avisos.push(aviso(&e)),
    }
}

fn aviso(e: &ErroHw) -> String {
    match e {
        ErroHw::AcessoNegado => "Memórias RAM: precisam do serviço do Matiz".into(),
        ErroHw::NaoSuportado => "Memórias RAM: o controlador SMBus desta placa ainda não é suportado".into(),
        ErroHw::Ocupado => "Memórias RAM: outro programa está usando o barramento".into(),
        outro => format!("Memórias RAM: {outro}"),
    }
}

fn procurar(s: Arc<Smbus>, modulos: &[ModuloMemoria], d: &mut Descoberta) {
    let mut achados = Vec::new();
    for endereco in smbus::candidatos() {
        match insistir(|| s.identificar(endereco)) {
            Ok(Identidade::Ene(chip)) => achados.push((endereco, chip)),
            Ok(Identidade::Desconhecido(nome)) => d.avisos.push(format!("Memórias RAM: controlador não reconhecido em 0x{endereco:02X} ({nome}); ele não será usado")),
            Ok(Identidade::Vazio | Identidade::Outro) => {}
            Err(ErroHw::Ocupado) => {
                d.avisos.push(aviso(&ErroHw::Ocupado));
                break;
            }
            Err(e) => d.avisos.push(format!("Memórias RAM: falha ao ler o endereço 0x{endereco:02X} ({e})")),
        }
    }
    if matches!(insistir(|| s.responde(SEM_ENDERECO)), Ok(true)) {
        d.avisos.push("Memórias RAM: há um pente sem endereço próprio (0x77). O Matiz não muda endereços de memória".into());
    }
    // Os enderecos seguem a ordem dos encaixes, mas so da para afirmar qual e qual se todos os pentes tiverem RGB.
    let casados = achados.len() == modulos.len();
    for (i, (endereco, chip)) in achados.into_iter().enumerate() {
        let modulo = if casados { modulos.get(i) } else { None };
        d.controladores.push(Box::new(Ene::novo(s.clone(), endereco, chip, modulo)));
    }
}

/// Outro programa pode segurar o barramento por um instante; na descoberta vale esperar um pouco mais.
fn insistir<T>(mut f: impl FnMut() -> Resultado<T>) -> Resultado<T> {
    for _ in 0..3 {
        match f() {
            Err(ErroHw::Ocupado) => std::thread::sleep(Duration::from_millis(30)),
            outro => return outro,
        }
    }
    f()
}

struct Ene {
    barramento: Arc<Smbus>,
    endereco: u8,
    chip: Chip,
    info: InfoDispositivo,
    estatisticas: Vec<Estatistica>,
    historico: Historico,
    encontrado: Option<String>,
}

impl Ene {
    fn novo(barramento: Arc<Smbus>, endereco: u8, chip: Chip, modulo: Option<&ModuloMemoria>) -> Self {
        let mut estatisticas = Vec::new();
        let (mut nome, mut fabricante, mut modelo) = (format!("Memória RAM RGB (0x{endereco:02X})"), String::new(), chip.modelo.to_string());
        if let Some(m) = modulo {
            nome = nome_do_modulo(m);
            if !m.slot.is_empty() {
                nome = format!("{nome} ({})", m.slot);
                estatisticas.push(Estatistica::nova("Encaixe", m.slot.clone()));
            }
            estatisticas.push(Estatistica::nova("Capacidade", format!("{} GB {}", m.capacidade_mb / 1024, m.tipo).trim_end().to_string()));
            if m.velocidade_mts > 0 {
                estatisticas.push(Estatistica::nova("Velocidade", format!("{} MT/s", m.velocidade_mts)));
            }
            fabricante = if adata(m) { "ADATA".into() } else { m.fabricante.clone() };
            modelo.clone_from(&m.part_number);
        }
        estatisticas.push(Estatistica::nova("Controlador", format!("ENE {}", chip.modelo)));
        estatisticas.push(Estatistica::nova("Endereço", format!("0x{endereco:02X}")));
        let info = InfoDispositivo {
            id: format!("ene-ram:0:{endereco:02x}"),
            nome,
            fabricante,
            modelo,
            tipo: TipoDispositivo::Memoria,
            conexao: "SMBus".into(),
            firmware: Some(chip.modelo.into()),
            zonas: vec![Zona { id: "pente".into(), nome: "Pente".into(), leds: linha(chip.leds as u16), redimensionavel: None, ..Default::default() }],
            capacidades: Capacidades { fps_max: FPS_MAX, envio_custoso: true, grava_inicializacao: true, testado: chip.modelo == TESTADO, exige_confirmacao: chip.modelo != TESTADO, ..Default::default() },
        };
        Self { barramento, endereco, chip, info, estatisticas, historico: Historico::default(), encontrado: None }
    }

    /// Confere por leitura que o chip neste endereco ainda e o mesmo.
    fn reconhecer(&mut self) -> Resultado<()> {
        self.historico.esquecer();
        match self.barramento.identificar(self.endereco)? {
            Identidade::Ene(c) if c == self.chip => Ok(()),
            Identidade::Vazio => Err(ErroHw::Desconectado),
            _ => Err(ErroHw::Falha("o controlador da memória não respondeu como esperado".into())),
        }
    }

    fn controle(&self, registrador: u16, valor: u8) -> Resultado<()> {
        self.barramento.escrever_controle(self.endereco, registrador, valor)
    }

    /// Manda so os blocos diferentes de `antes` e aplica.
    fn enviar(&self, bytes: &[u8], antes: Option<&[u8]>) -> Resultado<()> {
        let mut inicio = 0;
        for bloco in bytes.chunks(MAX_BLOCO) {
            if antes.and_then(|a| a.get(inicio..inicio + bloco.len())) != Some(bloco) {
                self.barramento.escrever_cores(self.endereco, self.chip.versao.diretas() + inicio as u16, bloco)?;
            }
            inicio += bloco.len();
        }
        self.controle(REG_APLICAR_CORES, 1)
    }

    /// So leitura: modo e primeira cor do efeito que o chip carregou.
    fn descrever(&self) -> Resultado<String> {
        let ler = |r| self.barramento.ler_registrador(self.endereco, r);
        if ler(REG_DIRETO)? == 1 {
            return Ok("modo direto, esperando cores".into());
        }
        let e = self.chip.versao.efeito();
        let (r, b, g) = (ler(e)?, ler(e + 1)?, ler(e + 2)?);
        Ok(format!("efeito {} {}", ler(REG_MODO)?, Cor::nova(r, g, b).hex()))
    }

    fn conferir(&self, registrador: u16, esperado: u8) -> Resultado<()> {
        let lido = self.barramento.ler_registrador(self.endereco, registrador)?;
        if lido == esperado {
            return Ok(());
        }
        Err(ErroHw::Falha("a memória não confirmou a cor, então nada foi gravado".into()))
    }
}

fn em_bytes(cores: &[Cor]) -> Vec<u8> {
    cores.iter().flat_map(|c| [c.r, c.b, c.g]).collect()
}

fn adata(m: &ModuloMemoria) -> bool {
    let f = m.fabricante.to_ascii_uppercase();
    f.starts_with("A-DATA") || f.starts_with("ADATA")
}

/// Nome comercial so quando o sufixo do part number identifica a linha (fichas tecnicas da XPG).
fn nome_do_modulo(m: &ModuloMemoria) -> String {
    let (base, sufixo) = m.part_number.split_once('-').unwrap_or((&m.part_number, ""));
    match sufixo {
        "DCLARBK" | "DCLARWH" if base.starts_with("AX5U") => "XPG Lancer RGB".into(),
        _ if adata(m) => format!("ADATA {base}"),
        _ => format!("{} {}", m.fabricante, m.part_number).trim().to_string(),
    }
}

impl Controlador for Ene {
    fn info(&self) -> &InfoDispositivo {
        &self.info
    }

    fn iniciar(&mut self) -> Resultado<()> {
        self.reconhecer()?;
        self.encontrado = self.descrever().ok();
        self.controle(REG_DIRETO, 1)?;
        self.controle(REG_APLICAR, 1)
    }

    fn aplicar(&mut self, quadro: &Quadro) -> Resultado<bool> {
        let bytes = em_bytes(&achatar(&self.info, quadro)?);
        let antes = match self.historico.decidir(&bytes) {
            Envio::Nada => return Ok(false),
            Envio::Tudo => None,
            Envio::Diferenca(a) => Some(a),
        };
        if let Err(e) = self.enviar(&bytes, antes.as_deref()) {
            self.historico.esquecer();
            return Err(e);
        }
        self.historico.enviado(bytes);
        Ok(true)
    }

    fn encontrado(&self) -> Option<String> {
        self.encontrado.clone()
    }

    fn gravar_inicializacao(&mut self, cor: Cor) -> Resultado<()> {
        self.barramento.pode_gravar(self.endereco)?;
        self.reconhecer()?;
        let bytes = em_bytes(&vec![cor; self.chip.leds as usize]);
        let efeito = self.chip.versao.efeito();
        for (i, bloco) in bytes.chunks(MAX_BLOCO).enumerate() {
            self.barramento.escrever_cores(self.endereco, efeito + (i * MAX_BLOCO) as u16, bloco)?;
        }
        self.controle(REG_MODO, 1)?;
        self.controle(REG_DIRETO, 0)?;
        self.controle(REG_APLICAR, 1)?;

        for (i, b) in bytes.iter().enumerate() {
            self.conferir(efeito + i as u16, *b)?;
        }
        self.conferir(REG_MODO, 1)?;
        self.conferir(REG_DIRETO, 0)?;
        self.barramento.gravar_permanente(self.endereco)?;
        // Os fontes nao dizem quanto a gravacao demora; esta pausa evita falar com o chip no meio dela.
        std::thread::sleep(Duration::from_millis(200));
        Ok(())
    }

    fn estatisticas(&mut self) -> Vec<Estatistica> {
        self.estatisticas.clone()
    }
}

#[cfg(test)]
mod testes {
    use super::smbus::falso::{dois_pentes, smbus, Barramento, ChipFalso};
    use super::*;

    fn modulo(slot: &str) -> ModuloMemoria {
        ModuloMemoria {
            slot: slot.into(),
            fabricante: "A-DATA Technology".into(),
            part_number: "AX5U6000C3016G-DCLARBK".into(),
            capacidade_mb: 16384,
            velocidade_mts: 6000,
            tipo: "DDR5",
            ..Default::default()
        }
    }

    fn achar(b: &Barramento, modulos: &[ModuloMemoria]) -> Descoberta {
        let mut d = Descoberta::default();
        procurar(Arc::new(smbus(b)), modulos, &mut d);
        d
    }

    fn pentes(b: &Barramento) -> Vec<Box<dyn Controlador>> {
        achar(b, &[modulo("DIMMA2"), modulo("DIMMB2")]).controladores
    }

    fn registrador(b: &Barramento, r: u16) -> u8 {
        b.0.lock().unwrap().chips[&0x71].registradores.get(&r).copied().unwrap_or(0)
    }

    fn cores_diretas(b: &Barramento) -> Vec<u8> {
        (0..24).map(|i| registrador(b, 0x8100 + i)).collect()
    }

    fn trafego(b: &Barramento) -> usize {
        std::mem::take(&mut b.0.lock().unwrap().trafego).len()
    }

    #[test]
    fn descobre_os_dois_pentes_com_nome_e_encaixe() {
        let b = dois_pentes();
        let d = achar(&b, &[modulo("DIMMA2"), modulo("DIMMB2")]);
        assert!(d.avisos.is_empty(), "{:?}", d.avisos);
        let i: Vec<_> = d.controladores.iter().map(|c| c.info().clone()).collect();
        assert_eq!(i.iter().map(|i| (i.id.as_str(), i.nome.as_str())).collect::<Vec<_>>(), [("ene-ram:0:71", "XPG Lancer RGB (DIMMA2)"), ("ene-ram:0:73", "XPG Lancer RGB (DIMMB2)")]);
        assert_eq!(i[0].zonas[0].leds.len(), 8);
        assert!(i[0].capacidades.testado && i[0].capacidades.grava_inicializacao);
        // Descobrir so escolhe registradores para ler: nenhuma escrita de dado.
        assert!(b.0.lock().unwrap().escritas().iter().all(|t| t[2] == 0));
    }

    #[test]
    fn modelo_nao_testado_exige_confirmacao_e_a_descoberta_so_le() {
        for modelo in ["LED-0116", "AUMA0-E8K4-0101", "DIMM_LED-0102", "DIMM_LED-0103", "AUMA0-E6K5-0104", "AUMA0-E6K5-0105", "AUMA0-E6K5-0106", "DESCONHECIDO"] {
            let b = Barramento::default();
            b.0.lock().unwrap().chips.insert(0x71, ChipFalso::ene(modelo, 5));
            let antes = b.0.lock().unwrap().chips[&0x71].registradores.clone();
            let mut d = achar(&b, &[modulo("DIMMA2")]);
            assert_eq!(d.controladores.len(), usize::from(modelo != "DESCONHECIDO"), "{modelo}");
            for c in &mut d.controladores {
                assert!(c.info().capacidades.exige_confirmacao && !c.info().capacidades.testado, "{modelo}");
                c.estatisticas();
            }
            let m = b.0.lock().unwrap();
            // A unica escrita e a escolha de qual registrador ler, e o conteudo do chip fica igual.
            assert!(m.escritas().iter().all(|t| t[2] == 0), "{modelo}");
            assert_eq!(m.chips[&0x71].registradores, antes, "{modelo}");
        }
    }
    #[test]
    fn encaixe_so_com_certeza_e_aviso_do_0x77() {
        let b = dois_pentes();
        b.0.lock().unwrap().chips.insert(0x77, ChipFalso::ene("AUDA0-E6K5-0101", 8));
        let d = achar(&b, &[modulo("DIMMA2")]);
        assert_eq!(d.controladores[0].info().nome, "Memória RAM RGB (0x71)");
        assert_eq!(d.avisos.len(), 1);
        assert!(d.avisos[0].contains("0x77"));
        assert!(b.0.lock().unwrap().escritas().iter().all(|t| t[0] != 0x77));
    }

    #[test]
    fn nomes_so_com_certeza() {
        let mut m = modulo("X");
        assert_eq!(nome_do_modulo(&m), "XPG Lancer RGB");
        m.part_number = "AX5U6000C3016G-SLABBK".into();
        assert_eq!(nome_do_modulo(&m), "ADATA AX5U6000C3016G");
        m.fabricante = "G.Skill".into();
        m.part_number = "F5-6000J3038F16G".into();
        assert_eq!(nome_do_modulo(&m), "G.Skill F5-6000J3038F16G");
    }

    #[test]
    fn aplicar_manda_so_o_que_mudou() {
        let b = dois_pentes();
        let mut p = pentes(&b).remove(0);
        p.iniciar().unwrap();
        assert_eq!(registrador(&b, REG_DIRETO), 1);
        let mut q = Quadro::uniforme(p.info(), Cor::nova(1, 2, 3));
        trafego(&b);
        assert_eq!(p.aplicar(&q), Ok(true));
        assert_eq!(cores_diretas(&b), [1, 3, 2].repeat(8), "ordem R, B, G");
        assert_eq!(trafego(&b), 6, "15 + 9 bytes + aplicar, cada um com selecao");
        assert_eq!(p.aplicar(&q), Ok(false));
        assert_eq!(trafego(&b), 0);
        q.zonas[0][7] = Cor::nova(9, 9, 9);
        assert_eq!(p.aplicar(&q), Ok(true));
        assert_eq!(trafego(&b), 4, "so o segundo bloco");
        assert_eq!(cores_diretas(&b)[21..], [9, 9, 9]);
    }

    #[test]
    fn erro_esquece_o_que_foi_enviado() {
        let b = dois_pentes();
        let mut p = pentes(&b).remove(0);
        p.iniciar().unwrap();
        let q = Quadro::uniforme(p.info(), Cor::nova(1, 2, 3));
        p.aplicar(&q).unwrap();
        let q2 = Quadro::uniforme(p.info(), Cor::nova(4, 5, 6));
        b.0.lock().unwrap().falhar = Some(ErroHw::Ocupado);
        assert_eq!(p.aplicar(&q2), Err(ErroHw::Ocupado));
        b.0.lock().unwrap().falhar = None;
        assert_eq!(p.aplicar(&q), Ok(true), "o chip pode ter recebido parte do quadro");
        assert!(p.aplicar(&Quadro::default()).is_err());
    }

    #[test]
    fn iniciar_recusa_chip_trocado() {
        let b = dois_pentes();
        let mut p = pentes(&b).remove(0);
        b.0.lock().unwrap().chips.insert(0x71, ChipFalso::default());
        trafego(&b);
        assert!(p.iniciar().is_err());
        let q = Quadro::uniforme(p.info(), Cor::nova(1, 2, 3));
        assert!(matches!(p.aplicar(&q), Err(ErroHw::Recusado(_))));
        assert!(b.0.lock().unwrap().escritas().is_empty());
        b.0.lock().unwrap().chips.remove(&0x71);
        assert_eq!(p.iniciar(), Err(ErroHw::Desconectado));
    }

    #[test]
    fn so_a_inicializacao_grava_no_chip() {
        let b = dois_pentes();
        let mut p = pentes(&b).remove(0);
        p.iniciar().unwrap();
        for i in 0..=255 {
            // 0xAA passa por todas as cores, e nem assim vira gravacao.
            p.aplicar(&Quadro::uniforme(p.info(), Cor::nova(i, i, i))).unwrap();
        }
        p.estatisticas();
        p.iniciar().unwrap();
        assert_eq!(b.0.lock().unwrap().chips[&0x71].gravacoes, 0);

        p.gravar_inicializacao(Cor::nova(10, 20, 30)).unwrap();
        assert_eq!((0..24).map(|i| registrador(&b, 0x8160 + i)).collect::<Vec<_>>(), [10, 30, 20].repeat(8));
        assert_eq!((registrador(&b, REG_MODO), registrador(&b, REG_DIRETO)), (1, 0));
        assert_eq!(b.0.lock().unwrap().chips[&0x71].gravacoes, 1);

        trafego(&b);
        assert!(matches!(p.gravar_inicializacao(Cor::nova(1, 1, 1)), Err(ErroHw::Recusado(_))), "limite de 10 s");
        assert_eq!(trafego(&b), 0);
        assert_eq!(b.0.lock().unwrap().chips[&0x73].gravacoes, 0);
    }

    #[test]
    fn nao_grava_se_a_leitura_nao_confirmar() {
        for travado in [(0x8160 + 5, 99), (REG_MODO, 0), (REG_DIRETO, 1)] {
            let b = dois_pentes();
            let mut p = pentes(&b).remove(0);
            p.iniciar().unwrap();
            b.0.lock().unwrap().travado = Some(travado);
            assert!(matches!(p.gravar_inicializacao(Cor::nova(10, 20, 30)), Err(ErroHw::Falha(_))));
            assert_eq!(b.0.lock().unwrap().chips[&0x71].gravacoes, 0);
        }
    }

    #[test]
    fn avisos_sao_legiveis() {
        assert_eq!(aviso(&ErroHw::AcessoNegado), "Memórias RAM: precisam do serviço do Matiz");
        let b = dois_pentes();
        b.0.lock().unwrap().falhar = Some(ErroHw::Ocupado);
        let d = achar(&b, &[]);
        assert!(d.controladores.is_empty());
        assert_eq!(d.avisos, ["Memórias RAM: outro programa está usando o barramento"]);
    }
}
