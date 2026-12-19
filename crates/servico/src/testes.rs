//! Testes do servico inteiro, com hardware falso e pipe de nome proprio (nunca o do servico instalado).
use crate::armazem::Armazem;
use crate::atualizador::Atualizador;
use crate::baterias::Ritmo;
use crate::dispositivo::testes::{Chamada, Defeito, Falso};
use crate::fonte::{Fonte, Hardware, Metricas, Simulado};
use crate::motor::{InicioAutomatico, Motor, Tempos};
use crate::pipe::{self, Servidor, MAX_CLIENTES};
use crate::win::testes::Pasta;
use matiz_hardware::bateria::{Leitura, Medidor};
use matiz_hardware::{Controlador, Descoberta, ErroHw, Resultado};
use matiz_nucleo::atualizacao::Atualizacao;
use matiz_nucleo::{ConfigZona, DispositivoManual, Encontrado, Ligacao, Montagem, Suporte};
use matiz_nucleo::{AlivioJogo, Bateria, Config, ConfigDispositivo, Cor, Estado, EstadoBateria, Iluminacao, InfoDispositivo, ModoJogo, Pedido, Posicao, Preferencias, Resposta, Situacao, TipoDispositivo, TipoEfeito, MAX_MENSAGEM};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GPU: &str = "simulado:gpu";
const RAM: &str = "simulado:ram0";
const TECLADO: &str = "simulado:teclado";
const DA_PONTE: &str = "simulado:ram1";
const VERDE: Cor = Cor::nova(0, 255, 0);
const VERMELHO: Cor = Cor::nova(255, 0, 0);

const fn ms(v: u64) -> Duration {
    Duration::from_millis(v)
}

type Diario = Arc<Mutex<Vec<Chamada>>>;

/// GPU e RAM no "barramento", teclado no "USB".
#[derive(Default)]
struct Bancada {
    ausentes: Mutex<Vec<&'static str>>,
    diarios: Mutex<HashMap<&'static str, Diario>>,
    defeitos: Mutex<HashMap<&'static str, Arc<Mutex<Option<Defeito>>>>>,
    conflitos: Mutex<Vec<String>>,
    assinatura: AtomicU64,
    monitor: Mutex<Option<bool>>,
    perguntas: AtomicU32,
    buscas: AtomicU32,
    conferencias: AtomicU32,
    demora_barramento: Duration,
    quebrar_busca: bool,
    com_ponte: bool,
    sem_gravacao: Vec<&'static str>,
    exigentes: Vec<&'static str>,
    toques: Arc<AtomicU32>,
    /// Vale para todos os cadastrados.
    defeito_manual: Arc<Mutex<Option<Defeito>>>,
    diario_manual: Diario,
    recusar_manual: bool,
    portas: Mutex<Vec<String>>,
    inventarios: AtomicU32,
    demora_inventario: Mutex<Duration>,
    vistos_pela_ponte: Mutex<Vec<String>>,
    pilhas: Arc<Pilhas>,
    ritmo: Option<Ritmo>,
    coletores: AtomicU32,
}

const MOUSE: &str = "teste:mouse";
const FONE: &str = "teste:fone";

#[derive(Clone)]
enum Pilha {
    Nivel(u8, EstadoBateria),
    Erro(ErroHw),
    Panico,
    Lenta(Duration),
}

/// Medidores presentes e o que cada um responde.
#[derive(Default)]
struct Pilhas {
    respostas: Mutex<Vec<(&'static str, Pilha)>>,
    leituras: Mutex<HashMap<&'static str, u32>>,
    abertos: Mutex<HashMap<&'static str, u32>>,
    buscas: AtomicU32,
}

impl Pilhas {
    fn por(&self, id: &'static str, p: Pilha) {
        let mut r = self.respostas.lock().unwrap();
        r.retain(|(i, _)| *i != id);
        r.push((id, p));
    }
    fn tirar(&self, id: &'static str) {
        self.respostas.lock().unwrap().retain(|(i, _)| *i != id);
    }
    fn leituras(&self, id: &str) -> u32 {
        self.leituras.lock().unwrap().get(id).copied().unwrap_or(0)
    }
    fn abertos(&self, id: &str) -> u32 {
        self.abertos.lock().unwrap().get(id).copied().unwrap_or(0)
    }
}

struct MedidorFalso(&'static str, Arc<Pilhas>);

impl MedidorFalso {
    fn novo(id: &'static str, p: &Arc<Pilhas>) -> Box<dyn Medidor> {
        *p.abertos.lock().unwrap().entry(id).or_default() += 1;
        Box::new(Self(id, p.clone()))
    }
}

impl Drop for MedidorFalso {
    fn drop(&mut self) {
        *self.1.abertos.lock().unwrap().get_mut(self.0).unwrap() -= 1;
    }
}

impl Medidor for MedidorFalso {
    fn id(&self) -> &str {
        self.0
    }
    fn nome(&self) -> &str {
        "Teste"
    }
    fn tipo(&self) -> TipoDispositivo {
        if self.0 == MOUSE { TipoDispositivo::Mouse } else { TipoDispositivo::Headset }
    }
    fn ler(&mut self) -> Resultado<Leitura> {
        *self.1.leituras.lock().unwrap().entry(self.0).or_default() += 1;
        let r = self.1.respostas.lock().unwrap().iter().find(|(i, _)| *i == self.0).map(|(_, p)| p.clone());
        match r {
            Some(Pilha::Nivel(n, estado)) => Ok(Leitura { nivel: Some(n), estado }),
            Some(Pilha::Erro(e)) => Err(e),
            Some(Pilha::Panico) => panic!("medidor quebrado de proposito"),
            Some(Pilha::Lenta(d)) => {
                std::thread::sleep(d);
                Ok(Leitura { nivel: Some(1), estado: EstadoBateria::Descarregando })
            }
            None => Err(ErroHw::Desconectado),
        }
    }
}

impl Bancada {
    fn defeito(&self, id: &'static str, d: Option<Defeito>) {
        *self.defeitos.lock().unwrap().entry(id).or_default().lock().unwrap() = d;
    }
    /// Sem as chamadas da faixa, que chegam 400 ms depois e tem testes proprios.
    fn diario(&self, id: &'static str) -> Vec<Chamada> {
        let mut d = self.diarios.lock().unwrap().entry(id).or_default().lock().unwrap().clone();
        d.retain(|c| !matches!(c, Chamada::Faixa(..)));
        d
    }
    fn limpar(&self, id: &'static str) {
        self.diarios.lock().unwrap().entry(id).or_default().lock().unwrap().clear();
    }
    fn criar(&self, id: &'static str) -> Option<Box<dyn Controlador>> {
        if self.ausentes.lock().unwrap().contains(&id) {
            return None;
        }
        let mut f = Falso::novo(id);
        if self.sem_gravacao.contains(&id) {
            f = f.sem_gravacao();
        }
        if self.exigentes.contains(&id) {
            f = f.exigente();
            f.toques = self.toques.clone();
        }
        f.diario = self.diarios.lock().unwrap().entry(id).or_default().clone();
        f.defeito = self.defeitos.lock().unwrap().entry(id).or_default().clone();
        Some(Box::new(f))
    }
}

impl Hardware for Bancada {
    fn fontes(&self) -> Vec<Fonte> {
        let mut f = vec![Fonte::Usb, Fonte::Barramento];
        f.extend(self.com_ponte.then_some(Fonte::OpenRgb));
        f
    }
    fn descobrir(&self, fonte: Fonte, existentes: Vec<InfoDispositivo>) -> Descoberta {
        self.buscas.fetch_add(1, Ordering::SeqCst);
        let ids: &[&'static str] = match fonte {
            Fonte::Usb => &[TECLADO],
            Fonte::OpenRgb => {
                *self.vistos_pela_ponte.lock().unwrap() = existentes.into_iter().map(|i| i.id).collect();
                &[DA_PONTE]
            }
            _ => {
                std::thread::sleep(self.demora_barramento);
                assert!(!self.quebrar_busca, "busca quebrada de proposito");
                &[GPU, RAM]
            }
        };
        Descoberta { controladores: ids.iter().filter_map(|id| self.criar(id)).collect(), avisos: vec![] }
    }
    fn criar_manual(&self, m: &DispositivoManual) -> Resultado<Box<dyn Controlador>> {
        if self.recusar_manual {
            return Err(ErroHw::NaoSuportado);
        }
        let mut f = Falso::novo(GPU).com_info(|i| (i.id, i.nome) = (format!("manual:{}", m.chave), m.nome.clone()));
        (f.diario, f.defeito) = (self.diario_manual.clone(), self.defeito_manual.clone());
        Ok(Box::new(f))
    }
    fn inventario(&self, controlados: &[InfoDispositivo]) -> Vec<Encontrado> {
        self.inventarios.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(*self.demora_inventario.lock().unwrap());
        Simulado.inventario(controlados)
    }
    fn portas_seriais(&self) -> Vec<String> {
        self.portas.lock().unwrap().clone()
    }
    fn assinatura_usb(&self) -> u64 {
        self.assinatura.load(Ordering::SeqCst)
    }
    fn monitor_desligado(&self) -> Option<bool> {
        self.perguntas.fetch_add(1, Ordering::SeqCst);
        *self.monitor.lock().unwrap()
    }
    fn conflitos(&self) -> Vec<String> {
        self.conferencias.fetch_add(1, Ordering::SeqCst);
        self.conflitos.lock().unwrap().clone()
    }
    fn baterias(&self) -> Vec<Box<dyn Medidor>> {
        self.pilhas.buscas.fetch_add(1, Ordering::SeqCst);
        self.pilhas.respostas.lock().unwrap().iter().map(|(id, _)| MedidorFalso::novo(id, &self.pilhas)).collect()
    }
    fn metricas(&self) -> Box<dyn Metricas> {
        self.coletores.fetch_add(1, Ordering::SeqCst);
        Simulado.metricas()
    }
}

struct Cena {
    motor: Arc<Motor>,
    hw: Arc<Bancada>,
    pasta: Pasta,
}

impl Drop for Cena {
    fn drop(&mut self) {
        self.motor.encerrar();
    }
}

fn rapidos() -> Tempos {
    Tempos { verificacao: ms(60), monitor: ms(30), assentar: ms(30), segunda_retomada: ms(300), ..Default::default() }
}

impl Cena {
    fn nova(nome: &str, hw: Bancada) -> Self {
        Self::com(nome, hw, &Config { global: Iluminacao::fixa(VERDE), ..Default::default() }, None)
    }
    fn com(nome: &str, hw: Bancada, config: &Config, inicio: Option<InicioAutomatico>) -> Self {
        let pasta = Pasta::nova(nome);
        std::fs::write(pasta.0.join("config.json"), serde_json::to_vec(config).unwrap()).unwrap();
        let tempos = Tempos { bateria: hw.ritmo.unwrap_or_default(), ..rapidos() };
        let hw = Arc::new(hw);
        let motor = Motor::iniciar(hw.clone(), true, tempos, Armazem::novo(&pasta.0), inicio).unwrap();
        Self { motor, hw, pasta }
    }
    fn situacao(&self, id: &str) -> Option<Situacao> {
        self.motor.estado().dispositivos.into_iter().find(|d| d.info.id == id).map(|d| d.situacao)
    }
    fn pronta(nome: &str) -> Self {
        let c = Self::nova(nome, Bancada::default());
        ate("todos com cor", || [GPU, RAM, TECLADO].iter().all(|id| c.hw.diario(id).contains(&Chamada::Quadro(VERDE))));
        c
    }
    fn no_disco(&self) -> Config {
        serde_json::from_slice(&std::fs::read(self.pasta.0.join("config.json")).unwrap()).unwrap()
    }
}

#[track_caller]
fn ate(o_que: &str, f: impl Fn() -> bool) {
    let limite = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < limite, "nao aconteceu: {o_que}");
        std::thread::sleep(ms(5));
    }
}

#[test]
fn dispositivo_novo_ganha_posicao_e_e_gravado() {
    let c = Cena::pronta("novo");
    let d = c.motor.config().dispositivos;
    assert_eq!(d.len(), 3);
    assert!(d.values().all(|d| d.posicao != Posicao::default() && d.sincronizado));
    assert_ne!(d[GPU].posicao, d[RAM].posicao);
    ate("gravar sozinho", || c.no_disco().dispositivos.len() == 3);
    assert_eq!(c.situacao(GPU), Some(Situacao::Funcionando));
    let e = c.motor.estado();
    let rotulos: Vec<_> = e.dispositivos[0].estatisticas.iter().map(|e| e.rotulo.as_str()).collect();
    assert!(["Quadros/s", "Envios", "Último envio", "Erros", "LEDs"].iter().all(|r| rotulos.contains(r)), "{rotulos:?}");
    assert_eq!(e.sistema.cpu, "Processador simulado");
}

#[test]
fn fonte_lenta_ou_quebrada_nao_segura_as_outras() {
    let c = Cena::nova("lenta", Bancada { demora_barramento: ms(1500), ..Default::default() });
    let inicio = Instant::now();
    ate("teclado aceso", || c.hw.diario(TECLADO).contains(&Chamada::Quadro(VERDE)));
    assert!(inicio.elapsed() < ms(700) && c.hw.diario(GPU).is_empty());

    let c = Cena::nova("quebrada", Bancada { quebrar_busca: true, ..Default::default() });
    ate("teclado aceso", || c.hw.diario(TECLADO).contains(&Chamada::Quadro(VERDE)));
    ate("aviso da busca", || c.motor.estado().avisos.iter().any(|a| a.contains("Falha interna")));
}

#[test]
fn partida_incompleta_tenta_de_novo() {
    let hw = Bancada::default();
    hw.ausentes.lock().unwrap().extend([GPU, RAM]);
    let c = Cena::nova("boot", hw);
    ate("teclado aceso", || c.hw.diario(TECLADO).contains(&Chamada::Quadro(VERDE)));
    c.hw.ausentes.lock().unwrap().clear();
    ate("GPU depois", || c.hw.diario(GPU).contains(&Chamada::Quadro(VERDE)));
    // O teclado ja funcionava: um `iniciar` so.
    assert_eq!(c.hw.diario(TECLADO).iter().filter(|c| **c == Chamada::Iniciar).count(), 1);
}

#[test]
fn conflito_pausa_e_volta_com_iniciar() {
    let hw = Bancada::default();
    *hw.conflitos.lock().unwrap() = vec!["SignalRgb.exe".into()];
    let c = Cena::nova("conflito", hw);
    ate("pausado", || c.situacao(GPU) == Some(Situacao::Pausado) && c.situacao(TECLADO) == Some(Situacao::Pausado));
    assert_eq!(c.motor.estado().conflitos, ["SignalRgb.exe"]);
    assert!(matches!(c.motor.tratar(Pedido::Identificar { id: GPU.into() }), Resposta::Erro(_)));
    std::thread::sleep(ms(200));
    assert!(c.hw.diario(GPU).is_empty(), "nada pode ser escrito com outro programa aberto");
    c.hw.conflitos.lock().unwrap().clear();
    ate("volta", || c.situacao(GPU) == Some(Situacao::Funcionando) && c.hw.diario(GPU).len() >= 2);
    assert_eq!(c.hw.diario(GPU)[..2], [Chamada::Iniciar, Chamada::Quadro(VERDE)]);

    // Abre de novo, mas o usuario prefere nao pausar.
    *c.hw.conflitos.lock().unwrap() = vec!["SignalRgb.exe".into()];
    ate("pausado outra vez", || c.situacao(GPU) == Some(Situacao::Pausado));
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { pausar_em_conflito: false, ..Default::default() }));
    ate("funciona mesmo assim", || c.situacao(GPU) == Some(Situacao::Funcionando));
    // OpenRGB so e ignorado com a ponte ligada.
    *c.hw.conflitos.lock().unwrap() = vec!["OpenRGB.exe".into()];
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias::default()));
    ate("pausa pelo OpenRGB", || c.situacao(GPU) == Some(Situacao::Pausado));
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { ponte_openrgb: true, ..Default::default() }));
    ate("ponte ligada", || c.situacao(GPU) == Some(Situacao::Funcionando));
}

#[test]
fn panico_de_um_controlador_nao_afeta_os_outros() {
    let hw = Bancada::default();
    hw.defeito(GPU, Some(Defeito::Panico));
    let c = Cena::nova("panico", hw);
    ate("erro visivel", || matches!(c.situacao(GPU), Some(Situacao::Erro(_))));
    ate("os outros acesos", || [RAM, TECLADO].iter().all(|id| c.hw.diario(id).contains(&Chamada::Quadro(VERDE))));
    c.motor.tratar(Pedido::DefinirGlobal(Iluminacao::fixa(VERMELHO)));
    ate("seguem obedecendo", || c.hw.diario(RAM).contains(&Chamada::Quadro(VERMELHO)));
    c.hw.defeito(GPU, None);
    ate("recuperado", || c.situacao(GPU) == Some(Situacao::Funcionando) && c.hw.diario(GPU).contains(&Chamada::Quadro(VERMELHO)));
}

#[test]
fn controlador_travado_nao_trava_interface_nem_encerramento() {
    let c = Cena::pronta("travado");
    c.hw.defeito(GPU, Some(Defeito::Lento(Duration::from_secs(8))));
    let t = Instant::now();
    c.motor.tratar(Pedido::DefinirGlobal(Iluminacao::fixa(VERMELHO)));
    ate("RAM muda", || c.hw.diario(RAM).contains(&Chamada::Quadro(VERMELHO)));
    c.motor.estado();
    assert!(t.elapsed() < ms(900), "{:?}", t.elapsed());
    let t = Instant::now();
    c.motor.encerrar();
    assert!(t.elapsed() < ms(2200), "{:?}", t.elapsed());
    for id in [RAM, TECLADO] {
        let d = c.hw.diario(id);
        assert_eq!(d[d.len() - 2..], [Chamada::Quadro(Cor::PRETO), Chamada::Soltar], "{id}");
    }
}

#[test]
fn encerramento_normal_e_rapido_e_grava() {
    let c = Cena::pronta("fim");
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { cor_ao_desligar: VERMELHO, ..Default::default() }));
    let t = Instant::now();
    c.motor.encerrar();
    assert!(t.elapsed() < ms(400), "{:?}", t.elapsed());
    for id in [GPU, RAM, TECLADO] {
        let d = c.hw.diario(id);
        assert_eq!(d[d.len() - 2..], [Chamada::Quadro(VERMELHO), Chamada::Soltar]);
    }
    assert_eq!(c.no_disco().preferencias.cor_ao_desligar, VERMELHO);
}

#[test]
fn encerrar_com_luzes_apagadas_continua_apagado() {
    let c = Cena::pronta("fim-apagado");
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { cor_ao_desligar: VERMELHO, ..Default::default() }));
    c.motor.tratar(Pedido::Ligar(false));
    ate("apagar", || c.hw.diario(GPU).last() == Some(&Chamada::Quadro(Cor::PRETO)));
    c.motor.encerrar();
    assert!(!c.hw.diario(GPU).contains(&Chamada::Quadro(VERMELHO)));
}

#[test]
fn desconectar_e_reconectar_usb() {
    let c = Cena::pronta("replug");
    // Sai: a lista USB muda e qualquer conversa falha.
    c.hw.ausentes.lock().unwrap().push(TECLADO);
    c.hw.defeito(TECLADO, Some(Defeito::Erro(ErroHw::Desconectado)));
    c.hw.assinatura.store(1, Ordering::SeqCst);
    ate("percebe a saida, mesmo com cor fixa", || matches!(c.situacao(TECLADO), Some(Situacao::Erro(_))));
    ate("largou o handle", || c.hw.diario(TECLADO).last() == Some(&Chamada::Soltar));
    c.hw.limpar(TECLADO);
    c.hw.limpar(GPU);
    // Volta.
    c.hw.ausentes.lock().unwrap().clear();
    c.hw.defeito(TECLADO, None);
    c.hw.assinatura.store(2, Ordering::SeqCst);
    ate("acende de novo", || c.situacao(TECLADO) == Some(Situacao::Funcionando) && c.hw.diario(TECLADO).contains(&Chamada::Quadro(VERDE)));
    assert_eq!(c.motor.estado().dispositivos.len(), 3, "sem duplicar");
    assert!(!c.hw.diario(GPU).contains(&Chamada::Iniciar), "quem funciona nao e tocado");
}

#[test]
fn ponte_espera_as_fontes_nativas_e_sai_quando_desligada() {
    let hw = Bancada { com_ponte: true, demora_barramento: ms(400), ..Default::default() };
    let config = Config { global: Iluminacao::fixa(VERDE), preferencias: Preferencias { ponte_openrgb: true, ..Default::default() }, ..Default::default() };
    let c = Cena::com("ponte", hw, &config, None);
    ate("ponte acesa", || c.hw.diario(DA_PONTE).contains(&Chamada::Quadro(VERDE)));
    let mut vistos = c.hw.vistos_pela_ponte.lock().unwrap().clone();
    vistos.sort();
    assert_eq!(vistos, [GPU, RAM, TECLADO], "sem saber deles, escreveria no mesmo hardware");
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias::default()));
    ate("ponte fechada", || c.hw.diario(DA_PONTE).last() == Some(&Chamada::Soltar));
    assert_eq!(c.motor.estado().dispositivos.len(), 3);
    assert!(!c.hw.diario(DA_PONTE).contains(&Chamada::Quadro(Cor::PRETO)), "largada sem mudar a cor");
}

#[test]
fn redetectar_reinicia_sem_duplicar() {
    let c = Cena::pronta("redetectar");
    c.hw.limpar(GPU);
    assert_eq!(c.motor.tratar(Pedido::Redetectar), Resposta::Ok);
    ate("reiniciado", || c.hw.diario(GPU).contains(&Chamada::Iniciar) && c.hw.diario(GPU).contains(&Chamada::Quadro(VERDE)));
    assert_eq!(c.motor.estado().dispositivos.len(), 3);
}

#[test]
fn suspender_apaga_e_retomar_reenvia_duas_vezes() {
    let c = Cena::pronta("sono");
    c.hw.limpar(GPU);
    c.motor.suspender();
    assert_eq!(c.hw.diario(GPU).last(), Some(&Chamada::Quadro(Cor::PRETO)), "apagado antes de devolver o controle");
    c.hw.limpar(GPU);
    c.motor.tratar(Pedido::DefinirGlobal(Iluminacao::fixa(VERMELHO)));
    std::thread::sleep(ms(150));
    assert!(c.hw.diario(GPU).is_empty());
    c.motor.retomar();
    c.motor.retomar();
    ate("segunda tentativa", || c.hw.diario(GPU).iter().filter(|c| **c == Chamada::Iniciar).count() == 2);
    ate("cor de volta", || c.hw.diario(GPU).iter().filter(|c| **c == Chamada::Quadro(VERMELHO)).count() >= 2);
    std::thread::sleep(ms(400));
    assert_eq!(c.hw.diario(GPU).iter().filter(|c| **c == Chamada::Iniciar).count(), 2);
}

#[test]
fn tela_apagada_apaga_e_volta_sozinha() {
    let c = Cena::pronta("tela");
    let gpu = |cor| c.hw.diario(GPU).last() == Some(&Chamada::Quadro(cor));
    c.motor.avisar_tela(true);
    ate("apagar com a tela", || gpu(Cor::PRETO));
    assert!(c.motor.config().ligado, "o interruptor do usuario nao muda");
    c.motor.avisar_tela(false);
    ate("voltar com a tela", || gpu(VERDE));

    // Se o aviso de "acesa" se perder, mexer nas luzes basta.
    c.motor.avisar_tela(true);
    ate("apagar de novo", || gpu(Cor::PRETO));
    c.motor.tratar(Pedido::DefinirGlobal(Iluminacao::fixa(VERMELHO)));
    ate("a escolha aparece", || gpu(VERMELHO));

    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { apagar_com_tela: false, ..Default::default() }));
    c.hw.limpar(GPU);
    c.motor.avisar_tela(true);
    std::thread::sleep(ms(200));
    assert!(!c.hw.diario(GPU).contains(&Chamada::Quadro(Cor::PRETO)), "preferencia desligada");
}

#[test]
fn botao_do_monitor_apaga_e_em_jogo_ninguem_pergunta() {
    let c = Cena::pronta("botao");
    let gpu = |cor| c.hw.diario(GPU).last() == Some(&Chamada::Quadro(cor));
    *c.hw.monitor.lock().unwrap() = Some(true);
    ate("apagar com o botao", || gpu(Cor::PRETO));
    *c.hw.monitor.lock().unwrap() = None;
    std::thread::sleep(ms(150));
    assert!(gpu(Cor::PRETO), "monitor mudo: vale a ultima resposta");
    *c.hw.monitor.lock().unwrap() = Some(false);
    ate("voltar com o botao", || gpu(VERDE));

    c.motor.tratar(Pedido::EmJogo(true));
    std::thread::sleep(ms(80));
    let antes = c.hw.perguntas.load(Ordering::SeqCst);
    std::thread::sleep(ms(150));
    assert_eq!(c.hw.perguntas.load(Ordering::SeqCst), antes);
}

#[test]
fn dormir_com_a_tela_apagada_so_acende_com_ela() {
    let c = Cena::pronta("tela-sono");
    c.motor.avisar_tela(true);
    c.motor.suspender();
    c.hw.limpar(GPU);
    c.motor.retomar();
    ate("reiniciar", || c.hw.diario(GPU).contains(&Chamada::Iniciar));
    std::thread::sleep(ms(200));
    assert!(!c.hw.diario(GPU).contains(&Chamada::Quadro(VERDE)), "acordou sozinho, sem ninguem olhando");
    c.motor.avisar_tela(false);
    ate("acender", || c.hw.diario(GPU).last() == Some(&Chamada::Quadro(VERDE)));
}

#[test]
fn arrastar_controle_grava_uma_vez() {
    let c = Cena::pronta("debounce");
    ate("assentar", || c.no_disco().dispositivos.len() == 3);
    for i in 0..60u8 {
        c.motor.tratar(Pedido::DefinirGlobal(Iluminacao::fixa(Cor::nova(i, 0, 0))));
        std::thread::sleep(ms(5));
    }
    assert_eq!(c.no_disco().global.cor_principal(), VERDE, "ainda nao foi ao disco");
    ate("gravado", || c.no_disco().global.cor_principal().r == 59);
    // Uma gravacao so: a copia anterior ainda e a de antes do arrasto.
    let anterior: Config = serde_json::from_slice(&std::fs::read(c.pasta.0.join("config.json.anterior")).unwrap()).unwrap();
    assert_eq!(anterior.global.cor_principal(), VERDE);
}

#[test]
fn gravacao_no_chip_tem_limite_e_capacidade() {
    let c = Cena::nova("flash", Bancada { sem_gravacao: vec![TECLADO], ..Default::default() });
    ate("todos prontos", || [GPU, RAM, TECLADO].iter().all(|id| c.hw.diario(id).contains(&Chamada::Quadro(VERDE))));
    let gravar = |id: &str| c.motor.tratar(Pedido::GravarInicializacao { id: id.into(), cor: VERMELHO });
    assert_eq!(gravar(GPU), Resposta::Ok);
    let Resposta::Erro(e) = gravar(GPU) else { panic!("segunda gravacao seguida aceita") };
    assert!(e.contains("Espere"), "{e}");
    assert_eq!(gravar(RAM), Resposta::Ok, "o limite e por dispositivo");
    assert!(matches!(gravar(TECLADO), Resposta::Erro(_)));
    assert!(matches!(gravar("../../x"), Resposta::Erro(_)));
    assert_eq!(c.hw.diario(GPU).iter().filter(|c| matches!(c, Chamada::Gravar(_))).count(), 1);
    assert!(!c.hw.diario(TECLADO).iter().any(|c| matches!(c, Chamada::Gravar(_))));
}

#[test]
fn falha_ao_mudar_inicio_mantem_a_preferencia() {
    let chamadas = Arc::new(AtomicU32::new(0));
    let n = chamadas.clone();
    let inicio: InicioAutomatico = Box::new(move |ligar| {
        n.fetch_add(1, Ordering::SeqCst);
        if ligar { Ok(()) } else { Err("negado".into()) }
    });
    let c = Cena::com("inicio", Bancada::default(), &Config::default(), Some(inicio));
    let mudar = |p| c.motor.tratar(Pedido::DefinirPreferencias(p));
    assert_eq!(mudar(Preferencias { iniciar_com_windows: false, ..Default::default() }), Resposta::Erro("negado".into()));
    assert!(c.motor.config().preferencias.iniciar_com_windows);
    assert_eq!(mudar(Preferencias { fps: 10, ..Default::default() }), Resposta::Ok);
    assert_eq!(chamadas.load(Ordering::SeqCst), 1, "so quando a preferencia muda");
}

#[test]
fn efeito_temperatura_recebe_leituras() {
    let c = Cena::pronta("temperatura");
    c.hw.limpar(GPU);
    c.motor.tratar(Pedido::DefinirGlobal(Iluminacao { efeito: TipoEfeito::Temperatura, cores: vec![Cor::PRETO, VERMELHO], ..Default::default() }));
    // 55 graus = 40% da escala.
    ate("cor da temperatura", || c.hw.diario(GPU).iter().any(|c| matches!(c, Chamada::Quadro(c) if c.r > 80 && c.r < 130)));
}

// ---- confirmacao, teste de zona, cadastrados e inventario ----

#[test]
fn modelo_sem_confirmacao_nao_recebe_nada_do_servico_inteiro() {
    let hw = Bancada { exigentes: vec![TECLADO], ..Default::default() };
    let c = Cena::nova("confirmar", hw);
    ate("os outros acesos", || c.hw.diario(GPU).contains(&Chamada::Quadro(VERDE)) && c.situacao(TECLADO) == Some(Situacao::AguardandoConfirmacao));
    for p in [
        Pedido::Identificar { id: TECLADO.into() },
        Pedido::GravarInicializacao { id: TECLADO.into(), cor: VERDE },
        Pedido::TestarZona { id: TECLADO.into(), zona: "teclas".into(), leds: 9, cores: vec![VERDE] },
    ] {
        assert!(matches!(c.motor.tratar(p.clone()), Resposta::Erro(e) if e.contains("confirmado")), "{p:?}");
    }
    c.motor.tratar(Pedido::DefinirGlobal(Iluminacao { efeito: TipoEfeito::OndaArcoIris, ..Default::default() }));
    c.motor.tratar(Pedido::Alternar);
    c.motor.tratar(Pedido::Alternar);
    c.motor.tratar(Pedido::SincronizarTudo);
    c.motor.tratar(Pedido::Redetectar);
    c.hw.assinatura.store(5, Ordering::SeqCst);
    c.motor.suspender();
    c.motor.retomar();
    std::thread::sleep(ms(600));
    assert_eq!((c.hw.toques.load(Ordering::SeqCst), c.situacao(TECLADO)), (0, Some(Situacao::AguardandoConfirmacao)));
    let suporte = || match c.motor.tratar(Pedido::Inventario) {
        Resposta::Inventario(l) => l.into_iter().find(|e| e.nome.contains("AULA")).map(|e| e.suporte),
        r => panic!("{r:?}"),
    };
    assert_eq!(suporte(), Some(Suporte::AguardandoConfirmacao));

    let cfg = ConfigDispositivo { confirmado: true, ..c.motor.config().dispositivos[TECLADO].clone() };
    c.motor.tratar(Pedido::DefinirDispositivo { id: TECLADO.into(), config: cfg });
    assert_eq!(suporte(), Some(Suporte::Controlado), "o inventario acompanha na hora");
    ate("liberado", || c.situacao(TECLADO) == Some(Situacao::Funcionando) && c.hw.diario(TECLADO).iter().any(|c| matches!(c, Chamada::Quadro(_))));
    ate("guardado", || c.no_disco().dispositivos.get(TECLADO).is_some_and(|d| d.confirmado));
}

#[test]
fn encerrar_e_retirar_quem_espera_confirmacao_nao_toca_nele() {
    let c = Cena::nova("confirmar-fim", Bancada { exigentes: vec![TECLADO, GPU], ..Default::default() });
    ate("esperando", || c.situacao(TECLADO) == Some(Situacao::AguardandoConfirmacao) && c.situacao(GPU) == Some(Situacao::AguardandoConfirmacao));
    c.hw.ausentes.lock().unwrap().push(TECLADO);
    c.hw.assinatura.store(1, Ordering::SeqCst);
    ate("sai da lista sem ser testado", || c.situacao(TECLADO).is_none());
    c.motor.encerrar();
    assert_eq!((c.hw.toques.load(Ordering::SeqCst), c.hw.diario(GPU), c.hw.diario(TECLADO)), (0, vec![Chamada::Soltar], vec![Chamada::Soltar]));
}

#[test]
fn teste_de_zona_vence_troca_de_dispositivo_e_nao_vai_ao_disco() {
    let tempos = Tempos { teste_abandonado: ms(400), teste_validade: ms(900), ..rapidos() };
    let pasta = Pasta::nova("teste-zona");
    let motor = Motor::iniciar(Arc::new(Simulado), true, tempos, Armazem::novo(&pasta.0), None).unwrap();
    let usando_chip = || motor.estado().dispositivos.iter().find(|d| d.info.id == "simulado:placa").unwrap().usando_firmware;
    ate("cinco dispositivos", || motor.estado().dispositivos.len() == 5);
    let cfg = ConfigDispositivo { quadro_a_quadro: false, ..motor.config().dispositivos["simulado:placa"].clone() };
    motor.tratar(Pedido::DefinirDispositivo { id: "simulado:placa".into(), config: cfg });
    motor.tratar(Pedido::DefinirGlobal(Iluminacao { efeito: TipoEfeito::OndaArcoIris, ..Default::default() }));
    ate("animando no chip", usando_chip);
    ate("no disco", || std::fs::read_to_string(pasta.0.join("config.json")).is_ok_and(|t| t.contains("OndaArcoIris")));
    let (disco, config) = (std::fs::read(pasta.0.join("config.json")).unwrap(), motor.config());
    let testar = |id: &str, zona: &str| motor.tratar(Pedido::TestarZona { id: id.into(), zona: zona.into(), leds: 12, cores: vec![VERDE; 12] });
    for (id, zona) in [("nada", "jrainbow1"), ("simulado:placa", "nada"), ("simulado:teclado", "faixa")] {
        assert!(matches!(testar(id, zona), Resposta::Erro(_)), "{id} {zona}");
    }

    assert_eq!(testar("simulado:placa", "jrainbow1"), Resposta::Ok);
    ate("saiu do chip", || !usando_chip());
    assert_eq!(motor.estado().dispositivos[0].info.zonas[0].leds.len(), 60, "o tamanho do teste nao aparece");
    // Com a interface perguntando, dura a validade inteira; depois volta sozinho.
    let t = Instant::now();
    ate("venceu", usando_chip);
    assert!(t.elapsed() > ms(600), "{:?}", t.elapsed());
    // Interface fechada no meio: volta bem antes.
    testar("simulado:placa", "jrainbow1");
    std::thread::sleep(ms(650));
    assert!(usando_chip(), "abandonado");
    // Encerrar na hora, e um teste em outro dispositivo tira o primeiro.
    testar("simulado:placa", "jrainbow1");
    ate("em teste", || !usando_chip());
    motor.tratar(Pedido::EncerrarTeste);
    ate("encerrado", usando_chip);
    testar("simulado:placa", "jrainbow1");
    ate("em teste outra vez", || !usando_chip());
    testar("simulado:gpu", "logo");
    ate("um por vez", usando_chip);
    // Tela apagada: acende, porque o usuario esta na frente.
    motor.avisar_tela(true);
    ate("apagou", || !usando_chip());
    testar("simulado:gpu", "logo");
    ate("acendeu", usando_chip);
    std::thread::sleep(ms(900));
    assert_eq!((motor.config(), std::fs::read(pasta.0.join("config.json")).unwrap()), (config, disco));
    motor.encerrar();
}

fn cadastro(chave: &str, nome: &str, ultimo: u8) -> DispositivoManual {
    DispositivoManual { chave: chave.into(), nome: nome.into(), tipo: TipoDispositivo::Fita, ligacao: Ligacao::Wled { endereco: [192, 168, 0, ultimo].into() }, montagem: Montagem { leds_por_peca: 30, ..Default::default() } }
}

#[test]
fn cadastrado_aparece_desligado_conecta_muda_e_sai() {
    let c = Cena::pronta("manual");
    *c.hw.defeito_manual.lock().unwrap() = Some(Defeito::Erro(ErroHw::Desconectado));
    assert_eq!(c.motor.tratar(Pedido::SalvarManual(cadastro("", "Fita da mesa", 50))), Resposta::Ok);
    ate("na lista, mesmo desligado", || matches!(c.situacao("manual:m1"), Some(Situacao::Erro(_))));
    let nome = || c.motor.estado().dispositivos.iter().find(|d| d.info.id == "manual:m1").map(|d| d.info.nome.clone());
    assert_eq!(nome().as_deref(), Some("Fita da mesa"));
    *c.hw.defeito_manual.lock().unwrap() = None;
    ate("conecta sozinho", || c.situacao("manual:m1") == Some(Situacao::Funcionando));
    assert!(c.motor.config().dispositivos.contains_key("manual:m1"));
    let abertos = || c.hw.diario_manual.lock().unwrap().iter().filter(|c| **c == Chamada::Iniciar).count();
    // Outra mudanca qualquer nao recria.
    let antes = abertos();
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { fps: 20, ..Default::default() }));
    std::thread::sleep(ms(150));
    assert_eq!((abertos(), c.hw.diario_manual.lock().unwrap().contains(&Chamada::Soltar)), (antes, false));
    c.motor.tratar(Pedido::SalvarManual(cadastro("m1", "Fita da cama", 51)));
    ate("recriado", || nome().as_deref() == Some("Fita da cama") && abertos() == antes + 1);
    assert_eq!(c.motor.estado().dispositivos.len(), 4);
    assert_eq!(c.motor.tratar(Pedido::ExcluirManual { chave: "m1".into() }), Resposta::Ok);
    ate("largado", || c.hw.diario_manual.lock().unwrap().iter().filter(|c| **c == Chamada::Soltar).count() == 2);
    assert!(c.situacao("manual:m1").is_none() && !c.motor.config().dispositivos.contains_key("manual:m1"));
    assert_eq!(c.hw.diario(GPU).iter().filter(|c| **c == Chamada::Iniciar).count(), 1, "os outros nao foram tocados");
}

#[test]
fn cadastrado_lento_nao_atrasa_suspensao_encerramento_nem_os_outros() {
    let config = Config { global: Iluminacao::fixa(VERDE), manuais: vec![cadastro("m1", "Arduino", 60)], ..Default::default() };
    let hw = Bancada::default();
    *hw.defeito_manual.lock().unwrap() = Some(Defeito::Lento(ms(2500)));
    let c = Cena::com("manual-lento", hw, &config, None);
    ate("os outros acesos", || [GPU, RAM, TECLADO].iter().all(|id| c.hw.diario(id).contains(&Chamada::Quadro(VERDE))));
    let t = Instant::now();
    c.motor.suspender();
    assert!(t.elapsed() < ms(300), "{:?}", t.elapsed());
    assert_eq!(c.hw.diario(GPU).last(), Some(&Chamada::Quadro(Cor::PRETO)));
    c.motor.retomar();
    let t = Instant::now();
    c.motor.encerrar();
    assert!(t.elapsed() < ms(400), "{:?}", t.elapsed());
    assert_eq!(*c.hw.diario_manual.lock().unwrap(), [Chamada::Iniciar], "nada alem da conexao que ja estava em curso");
}

#[test]
fn porta_serial_que_volta_conecta_na_hora() {
    let serial = DispositivoManual { ligacao: Ligacao::Serial { porta: "COM9".into(), velocidade: 115_200 }, ..cadastro("m1", "Arduino", 0) };
    let hw = Bancada::default();
    *hw.defeito_manual.lock().unwrap() = Some(Defeito::Erro(ErroHw::Desconectado));
    let c = Cena::com("manual-porta", hw, &Config { manuais: vec![serial], ..Default::default() }, None);
    // Tentativas em 0, 0,5 e 1,5 s; a proxima seria so aos 3,5 s.
    ate("tres tentativas", || c.hw.diario_manual.lock().unwrap().len() == 3);
    *c.hw.defeito_manual.lock().unwrap() = None;
    let t = Instant::now();
    c.hw.portas.lock().unwrap().push("COM9".into());
    ate("conectado", || c.situacao("manual:m1") == Some(Situacao::Funcionando));
    assert!(t.elapsed() < ms(800), "{:?}", t.elapsed());
}

#[test]
fn cadastros_abrem_na_partida_e_recusado_mostra_o_motivo() {
    let config = Config { manuais: vec![cadastro("m4", "WLED", 60)], ..Default::default() };
    let c = Cena::com("manual-partida", Bancada::default(), &config, None);
    ate("aberto", || c.situacao("manual:m4") == Some(Situacao::Funcionando));
    let c = Cena::com("manual-recusado", Bancada { recusar_manual: true, ..Default::default() }, &config, None);
    ate("motivo na lista", || matches!(c.situacao("manual:m4"), Some(Situacao::Erro(e)) if e.contains("suportado")));
    assert_eq!(c.motor.estado().dispositivos.iter().find(|d| d.info.id == "manual:m4").unwrap().info.total_leds(), 30);
}

#[test]
fn inventario_lento_nao_bloqueia_e_fica_guardado() {
    let pasta = Pasta::nova("inventario");
    let hw = Arc::new(Bancada::default());
    *hw.demora_inventario.lock().unwrap() = ms(500);
    *hw.portas.lock().unwrap() = vec!["COM3".into(), "COM7".into()];
    let motor = Motor::iniciar(hw.clone(), true, Tempos { consulta: ms(150), ..rapidos() }, Armazem::novo(&pasta.0), None).unwrap();
    ate("prontos", || motor.estado().dispositivos.len() == 3);
    std::thread::sleep(ms(100));
    let m = motor.clone();
    let pedido = std::thread::spawn(move || m.tratar(Pedido::Inventario));
    std::thread::sleep(ms(20));
    let t = Instant::now();
    assert_eq!(motor.tratar(Pedido::PortasSeriais), Resposta::PortasSeriais(vec!["COM3".into(), "COM7".into()]));
    motor.tratar(Pedido::Baterias);
    assert!(t.elapsed() < ms(100), "{:?}", t.elapsed());
    assert!(matches!(pedido.join().unwrap(), Resposta::Erro(e) if e.contains("demorando")));
    ate("pronto depois", || matches!(motor.tratar(Pedido::Inventario), Resposta::Inventario(l) if l.len() == 4));
    let n = hw.inventarios.load(Ordering::SeqCst);
    motor.tratar(Pedido::Inventario);
    assert_eq!(hw.inventarios.load(Ordering::SeqCst), n, "guardado por 30 s");
    hw.assinatura.store(1, Ordering::SeqCst);
    ate("mudanca no USB refaz", || {
        motor.tratar(Pedido::Inventario);
        hw.inventarios.load(Ordering::SeqCst) > n
    });
    motor.encerrar();
}

#[test]
fn montagem_vale_de_ponta_a_ponta() {
    let pasta = Pasta::nova("montagem");
    let motor = Motor::iniciar(Arc::new(Simulado), true, rapidos(), Armazem::novo(&pasta.0), None).unwrap();
    ate("placa", || motor.config().dispositivos.contains_key("simulado:placa"));
    let mut cfg = motor.config().dispositivos["simulado:placa"].clone();
    cfg.zonas.insert("jrainbow1".into(), ConfigZona { montagem: Some(Montagem { leds_por_peca: 16, quantidade: 3, ..Default::default() }), ..Default::default() });
    cfg.zonas.insert("jrainbow2".into(), ConfigZona { vazia: true, ..Default::default() });
    motor.tratar(Pedido::DefinirDispositivo { id: "simulado:placa".into(), config: cfg });
    ate("tamanhos novos", || motor.estado().dispositivos.iter().find(|d| d.info.id == "simulado:placa").is_some_and(|d| (d.info.zonas[0].leds.len(), d.info.zonas[1].leds.len()) == (48, 1)));
    motor.encerrar();
}

// ---- Modo de Jogo ----

#[test]
fn modo_de_jogo_de_ponta_a_ponta_sem_tocar_no_disco() {
    let onda = Iluminacao { efeito: TipoEfeito::OndaArcoIris, ..Default::default() };
    let preferencias = Preferencias { alivio_jogo: AlivioJogo::Maximo, ..Default::default() };
    let c = Cena::com("jogo", Bancada::default(), &Config { global: onda, preferencias: preferencias.clone(), ..Default::default() }, None);
    ate("animando", || c.hw.diario(GPU).len() > 10 && c.hw.diario(TECLADO).len() > 10);
    ate("gravou os dispositivos", || c.no_disco().dispositivos.len() == 3);
    let disco = || std::fs::read(c.pasta.0.join("config.json")).unwrap();
    let antes = disco();
    assert!(!c.motor.estado().modo_jogo_ativo);

    assert_eq!(c.motor.tratar(Pedido::EmJogo(true)), Resposta::Ok);
    assert!(c.motor.estado().modo_jogo_ativo, "liga na hora");
    let parado = |tempo| {
        let n = c.hw.diario(GPU).len();
        std::thread::sleep(tempo);
        c.hw.diario(GPU).len() - n
    };
    std::thread::sleep(ms(100));
    assert!(parado(ms(600)) <= 1, "no maximo a repeticao");
    // Alt+Tab rapido nao religa.
    c.motor.tratar(Pedido::EmJogo(false));
    c.motor.tratar(Pedido::EmJogo(true));
    assert!(c.motor.estado().modo_jogo_ativo);
    // Desligar a preferencia vale na hora; religar tambem.
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { modo_jogo: ModoJogo::Desligado, ..preferencias.clone() }));
    assert!(!c.motor.estado().modo_jogo_ativo && parado(ms(400)) > 5);
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { modo_jogo: ModoJogo::Sempre, ..preferencias.clone() }));
    assert!(c.motor.estado().modo_jogo_ativo);
    c.motor.tratar(Pedido::DefinirPreferencias(preferencias.clone()));

    // Saiu: 3 s depois volta sozinho, sem ninguem perguntar nada.
    c.motor.tratar(Pedido::EmJogo(false));
    assert!(parado(ms(1_000)) <= 1);
    let n = c.hw.diario(GPU).len();
    ate("volta a animar", || c.hw.diario(GPU).len() > n + 5);
    assert!(!c.motor.estado().modo_jogo_ativo);
    std::thread::sleep(ms(900));
    assert_eq!(disco(), antes, "o aviso da bandeja nao vai para o disco");
}

#[test]
fn tarefas_de_fundo_se_espacam_so_com_a_interface_fechada() {
    let c = Cena::pronta("jogo-fundo");
    c.motor.tratar(Pedido::EmJogo(true));
    // `rapidos` confere a cada 60 ms; em jogo, o intervalo real de 10 s.
    let conferiu = |tempo| {
        let n = c.hw.conferencias.load(Ordering::SeqCst);
        std::thread::sleep(tempo);
        c.hw.conferencias.load(Ordering::SeqCst) - n
    };
    std::thread::sleep(ms(100));
    assert!(conferiu(ms(400)) <= 1);
    c.motor.estado();
    c.motor.tratar(Pedido::EmJogo(true));
    assert!(conferiu(ms(400)) >= 3, "interface aberta: ritmo normal");
}

// ---- baterias ----

const GASTANDO: EstadoBateria = EstadoBateria::Descarregando;
/// So le de novo por pergunta ou por mudanca, para os testes contarem leituras.
const PARADO: Ritmo = Ritmo { normal: Duration::from_secs(60), carregando: Duration::from_secs(30), velha: ms(50), insistir: &[ms(40), ms(80)], rondas: &[], ronda_leve: Duration::from_secs(60), novato: ms(60), novato_por: Duration::from_secs(60), mudo: Duration::from_secs(30) };
const RAPIDO: Ritmo = Ritmo { normal: ms(400), carregando: ms(40), velha: Duration::from_secs(60), ..PARADO };
/// As rondas de verdade (5, 15, 40 e 90 s), 100 vezes mais rapidas.
const RONDAS: Ritmo = Ritmo { velha: Duration::from_secs(60), insistir: &[ms(20), ms(50)], rondas: &[ms(50), ms(150), ms(400), ms(900)], ronda_leve: ms(600), ..PARADO };

impl Cena {
    fn com_pilhas(nome: &str, ritmo: Ritmo, pilhas: &[(&'static str, Pilha)]) -> Self {
        let hw = Bancada { ritmo: Some(ritmo), ..Default::default() };
        pilhas.iter().for_each(|(id, p)| hw.pilhas.por(id, p.clone()));
        Self::nova(nome, hw)
    }
    fn baterias(&self) -> Vec<Bateria> {
        match self.motor.tratar(Pedido::Baterias) {
            Resposta::Baterias { lista, .. } => lista,
            r => panic!("{r:?}"),
        }
    }
    fn bateria(&self, id: &str) -> Option<(Option<u8>, EstadoBateria)> {
        self.baterias().into_iter().find(|b| b.id == id).map(|b| (b.nivel, b.estado))
    }
}

#[test]
fn bateria_le_na_partida_e_ignora_conflito_e_interruptor() {
    let hw = Bancada { ritmo: Some(PARADO), ..Default::default() };
    *hw.conflitos.lock().unwrap() = vec!["SignalRgb.exe".into()];
    hw.pilhas.por(MOUSE, Pilha::Nivel(80, GASTANDO));
    hw.pilhas.por(FONE, Pilha::Nivel(100, EstadoBateria::Completa));
    let c = Cena::com("bat-partida", hw, &Config { ligado: false, ..Default::default() }, None);
    ate("ler os dois", || c.bateria(MOUSE) == Some((Some(80), GASTANDO)) && c.bateria(FONE) == Some((Some(100), EstadoBateria::Completa)));
    let Resposta::Baterias { lista, ligado, preferencias, .. } = c.motor.tratar(Pedido::Baterias) else { panic!() };
    assert_eq!((lista.len(), ligado, preferencias.nivel_bateria_fraca, lista[0].idade_s), (2, false, 20, Some(0)));
    assert_eq!(c.hw.coletores.load(Ordering::SeqCst), 0, "a bandeja nao pode acordar a coleta de metricas");
    assert_eq!(c.motor.estado().baterias.len(), 2);
}

#[test]
fn mouse_que_demora_a_aparecer_e_achado_mesmo_com_o_fone_respondendo() {
    let c = Cena::com_pilhas("bat-boot", RONDAS, &[(FONE, Pilha::Nivel(40, GASTANDO))]);
    ate("fone", || c.bateria(FONE) == Some((Some(40), GASTANDO)));
    std::thread::sleep(ms(300));
    assert!(c.bateria(MOUSE).is_none());
    // So aparece perto dos "40 s", sem mudar a lista USB, e ainda dormindo.
    c.hw.pilhas.por(MOUSE, Pilha::Nivel(0, EstadoBateria::SemResposta));
    ate("mouse na lista", || c.bateria(MOUSE) == Some((None, EstadoBateria::SemResposta)));
    ate("quem nunca respondeu e lido mais vezes", || c.hw.pilhas.leituras(MOUSE) >= 2);
    c.hw.pilhas.por(MOUSE, Pilha::Nivel(88, GASTANDO));
    ate("mouse acordou", || c.bateria(MOUSE) == Some((Some(88), GASTANDO)));
    let lidas = c.hw.pilhas.leituras(MOUSE);
    // Rondas restantes e uma leve: nada duplicado, e quem funciona nao e solto (releria na hora).
    ate("rondas e uma busca leve", || c.hw.pilhas.buscas.load(Ordering::SeqCst) >= 6);
    assert_eq!((c.baterias().len(), c.hw.pilhas.leituras(FONE), c.hw.pilhas.leituras(MOUSE)), (2, 1, lidas));
    ate("um handle cada", || c.hw.pilhas.abertos(MOUSE) == 1 && c.hw.pilhas.abertos(FONE) == 1);
}

#[test]
fn busca_leve_acha_quem_apareceu_depois() {
    let c = Cena::com_pilhas("bat-leve", RONDAS, &[(FONE, Pilha::Nivel(40, GASTANDO))]);
    std::thread::sleep(ms(1000));
    c.hw.pilhas.por(MOUSE, Pilha::Nivel(70, GASTANDO));
    ate("achado sem mudanca no USB", || c.bateria(MOUSE) == Some((Some(70), GASTANDO)));
}

#[test]
fn erro_na_primeira_leitura_nao_remove() {
    let c = Cena::com_pilhas("bat-erro", RONDAS, &[(MOUSE, Pilha::Erro(ErroHw::Falha("ruido".into())))]);
    ate("na lista", || c.bateria(MOUSE) == Some((None, EstadoBateria::SemResposta)));
    for _ in 0..24 {
        assert!(c.bateria(MOUSE).is_some());
        std::thread::sleep(ms(50));
    }
    c.hw.pilhas.por(MOUSE, Pilha::Nivel(55, GASTANDO));
    ate("le", || c.bateria(MOUSE) == Some((Some(55), GASTANDO)));
}

#[test]
fn ultima_leitura_atravessa_o_reinicio() {
    let hora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 7200;
    let gravar = |pasta: &Pasta, id: &str, nivel: u8| {
        let t = serde_json::json!([{ "id": id, "nome": "PRO X 2", "tipo": "Mouse", "nivel": nivel, "quando": hora }]);
        std::fs::write(pasta.0.join("baterias.json"), t.to_string()).unwrap();
    };
    let iniciar = |pasta: &Pasta, presente: Option<Pilha>| {
        let hw = Arc::new(Bancada { ritmo: Some(RONDAS), ..Default::default() });
        presente.into_iter().for_each(|p| hw.pilhas.por(MOUSE, p));
        Motor::iniciar(hw, true, Tempos { bateria: RONDAS, ..rapidos() }, Armazem::novo(&pasta.0), None).unwrap()
    };
    let lista = |m: &Arc<Motor>| match m.tratar(Pedido::Baterias) {
        Resposta::Baterias { lista, .. } => lista,
        r => panic!("{r:?}"),
    };
    let pasta = Pasta::nova("bat-disco");
    gravar(&pasta, MOUSE, 88);
    // Dormindo: aparece na hora, com a idade de verdade, e continua depois das buscas.
    let m = iniciar(&pasta, Some(Pilha::Nivel(0, EstadoBateria::SemResposta)));
    let l = lista(&m);
    assert_eq!((l.len(), l[0].nome.as_str(), l[0].nivel, l[0].estado), (1, "PRO X 2", Some(88), EstadoBateria::SemResposta));
    assert!((7200..7210).contains(&l[0].idade_s.unwrap()), "{l:?}");
    std::thread::sleep(ms(1100));
    assert_eq!((lista(&m)[0].nivel, lista(&m)[0].nome.as_str()), (Some(88), "PRO X 2"), "o nome generico de quem dorme nao apaga o conhecido");
    m.encerrar();
    // Acordado: le, e o encerramento guarda o nivel novo, mesmo com diferenca pequena.
    let m = iniciar(&pasta, Some(Pilha::Nivel(86, GASTANDO)));
    ate("le", || lista(&m)[0].nivel == Some(86) && lista(&m)[0].idade_s == Some(0));
    m.encerrar();
    let disco: serde_json::Value = serde_json::from_slice(&std::fs::read(pasta.0.join("baterias.json")).unwrap()).unwrap();
    assert_eq!((disco.as_array().unwrap().len(), &disco[0]["nivel"]), (1, &serde_json::json!(86)));
    // Receptor fora do PC: some quando as buscas da partida terminam.
    let m = iniciar(&pasta, None);
    assert_eq!(lista(&m).len(), 1);
    ate("some depois das buscas", || lista(&m).is_empty());
    m.encerrar();
    assert!(!std::fs::read_to_string(pasta.0.join("config.json")).unwrap_or_default().contains("PRO X 2"));
}

#[test]
fn pergunta_le_de_novo_so_se_velha_e_nao_espera() {
    let c = Cena::com_pilhas("bat-pergunta", PARADO, &[(MOUSE, Pilha::Nivel(50, GASTANDO))]);
    ate("primeira", || c.hw.pilhas.leituras(MOUSE) == 1);
    (0..20).for_each(|_| drop(c.baterias()));
    assert!(c.hw.pilhas.leituras(MOUSE) <= 2);
    c.hw.pilhas.por(MOUSE, Pilha::Lenta(ms(700)));
    std::thread::sleep(ms(80));
    let antes = c.hw.pilhas.leituras(MOUSE);
    let t = Instant::now();
    assert_eq!(c.bateria(MOUSE).unwrap().0, Some(50), "responde com o que tem");
    assert!(t.elapsed() < ms(60), "{:?}", t.elapsed());
    ate("leitura provocada", || c.hw.pilhas.leituras(MOUSE) == antes + 1);
}

#[test]
fn carregando_acelera_todas_as_leituras() {
    let c = Cena::com_pilhas("bat-ritmo", RAPIDO, &[(MOUSE, Pilha::Nivel(50, GASTANDO)), (FONE, Pilha::Nivel(50, GASTANDO))]);
    ate("partida", || c.hw.pilhas.leituras(MOUSE) >= 1 && c.hw.pilhas.leituras(FONE) >= 1);
    std::thread::sleep(ms(250));
    assert!(c.hw.pilhas.leituras(MOUSE) <= 2);
    c.hw.pilhas.por(FONE, Pilha::Nivel(51, EstadoBateria::Carregando));
    ate("percebe a carga", || c.bateria(FONE) == Some((Some(51), EstadoBateria::Carregando)));
    let antes = c.hw.pilhas.leituras(MOUSE);
    std::thread::sleep(ms(300));
    assert!(c.hw.pilhas.leituras(MOUSE) >= antes + 3);
}

#[test]
fn receptor_removido_some_e_volta_sem_duplicar() {
    let c = Cena::com_pilhas("bat-replug", PARADO, &[(MOUSE, Pilha::Nivel(70, GASTANDO)), (FONE, Pilha::Nivel(30, GASTANDO))]);
    ate("partida", || c.bateria(MOUSE) == Some((Some(70), GASTANDO)) && c.bateria(FONE) == Some((Some(30), GASTANDO)));
    // Outra coisa mudou no USB: as entradas continuam, com um handle so cada.
    let buscas = c.hw.pilhas.buscas.load(Ordering::SeqCst);
    c.hw.assinatura.store(1, Ordering::SeqCst);
    ate("nova busca", || {
        assert_eq!(c.baterias().len(), 2);
        c.hw.pilhas.buscas.load(Ordering::SeqCst) > buscas && c.hw.pilhas.abertos(MOUSE) == 1 && c.hw.pilhas.abertos(FONE) == 1
    });
    ate("le de novo", || c.bateria(MOUSE) == Some((Some(70), GASTANDO)));

    c.hw.pilhas.tirar(MOUSE);
    c.hw.assinatura.store(2, Ordering::SeqCst);
    ate("some da lista", || c.bateria(MOUSE).is_none());
    assert_eq!((c.hw.pilhas.abertos(MOUSE), c.baterias().len()), (0, 1));
    // Volta dormindo: aparece com o ultimo nivel conhecido.
    c.hw.pilhas.por(MOUSE, Pilha::Nivel(0, EstadoBateria::SemResposta));
    c.hw.assinatura.store(3, Ordering::SeqCst);
    ate("volta", || c.bateria(MOUSE) == Some((Some(70), EstadoBateria::SemResposta)));
    assert_eq!(c.baterias().len(), 2);
}

#[test]
fn desconectado_sem_mudanca_na_lista_usb_nao_gira() {
    let c = Cena::com_pilhas("bat-mudo", PARADO, &[(MOUSE, Pilha::Erro(ErroHw::Desconectado))]);
    ate("aparece sem nivel", || c.bateria(MOUSE) == Some((None, EstadoBateria::SemResposta)));
    std::thread::sleep(ms(400));
    assert!(c.hw.pilhas.buscas.load(Ordering::SeqCst) <= 4, "{:?}", c.hw.pilhas.buscas);
}

#[test]
fn desligar_a_preferencia_solta_tudo() {
    let c = Cena::com_pilhas("bat-pref", RAPIDO, &[(MOUSE, Pilha::Nivel(70, GASTANDO))]);
    ate("partida", || c.bateria(MOUSE).is_some_and(|b| b.0 == Some(70)));
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { mostrar_baterias: false, ..Default::default() }));
    assert!(c.baterias().is_empty() && c.motor.estado().baterias.is_empty());
    ate("handle solto", || c.hw.pilhas.abertos(MOUSE) == 0);
    let (leituras, buscas) = (c.hw.pilhas.leituras(MOUSE), c.hw.pilhas.buscas.load(Ordering::SeqCst));
    c.hw.assinatura.store(9, Ordering::SeqCst);
    c.motor.tratar(Pedido::Redetectar);
    std::thread::sleep(ms(250));
    assert_eq!((c.hw.pilhas.leituras(MOUSE), c.hw.pilhas.buscas.load(Ordering::SeqCst)), (leituras, buscas));
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias::default()));
    ate("religada", || c.bateria(MOUSE) == Some((Some(70), GASTANDO)));
}

#[test]
fn medidor_com_panico_ou_travado_fica_isolado() {
    let c = Cena::com_pilhas("bat-panico", RAPIDO, &[(MOUSE, Pilha::Panico), (FONE, Pilha::Nivel(40, GASTANDO))]);
    ate("fone le", || c.bateria(FONE) == Some((Some(40), GASTANDO)) && c.bateria(MOUSE) == Some((None, EstadoBateria::SemResposta)));
    c.hw.pilhas.por(MOUSE, Pilha::Lenta(Duration::from_secs(20)));
    let travou = c.hw.pilhas.leituras(MOUSE);
    ate("mouse travado", || c.hw.pilhas.leituras(MOUSE) > travou);
    c.hw.pilhas.por(FONE, Pilha::Nivel(39, GASTANDO));
    ate("fone segue", || c.bateria(FONE) == Some((Some(39), GASTANDO)));
    let t = Instant::now();
    c.motor.encerrar();
    assert!(t.elapsed() < ms(1500), "{:?}", t.elapsed());
    ate("fone solto", || c.hw.pilhas.abertos(FONE) == 0);
}

#[test]
fn bateria_para_na_suspensao_e_redescobre_na_volta() {
    let c = Cena::com_pilhas("bat-sono", RAPIDO, &[(MOUSE, Pilha::Nivel(60, EstadoBateria::Carregando))]);
    ate("partida", || c.bateria(MOUSE).is_some_and(|b| b.0 == Some(60)));
    c.motor.suspender();
    ate("handle solto", || c.hw.pilhas.abertos(MOUSE) == 0);
    let (leituras, buscas) = (c.hw.pilhas.leituras(MOUSE), c.hw.pilhas.buscas.load(Ordering::SeqCst));
    std::thread::sleep(ms(200));
    assert_eq!((c.hw.pilhas.leituras(MOUSE), c.baterias().len()), (leituras, 1));
    c.hw.pilhas.por(MOUSE, Pilha::Nivel(61, GASTANDO));
    c.motor.retomar();
    ate("volta", || c.bateria(MOUSE) == Some((Some(61), GASTANDO)));
    assert!(c.hw.pilhas.buscas.load(Ordering::SeqCst) > buscas);
    assert_eq!(c.hw.pilhas.abertos(MOUSE), 1);
}

// ---- pipe ----

struct Ponta(BufReader<File>);

impl Ponta {
    /// Como `nucleo::cliente`: insiste enquanto todas as vagas estiverem ocupadas.
    fn abrir(nome: &str) -> Self {
        let limite = Instant::now() + Duration::from_secs(3);
        loop {
            match OpenOptions::new().read(true).write(true).open(nome) {
                Ok(f) => return Self(BufReader::new(f)),
                Err(e) if Instant::now() > limite => panic!("{e}"),
                Err(_) => std::thread::sleep(ms(5)),
            }
        }
    }
    fn mandar(&mut self, dados: &[u8]) {
        self.0.get_mut().write_all(dados).unwrap();
    }
    fn ler(&mut self) -> Option<Resposta> {
        let mut linha = Vec::new();
        self.0.read_until(b'\n', &mut linha).ok().filter(|&n| n > 0)?;
        Some(serde_json::from_slice(&linha).unwrap())
    }
    fn pedir(&mut self, p: &Pedido) -> Resposta {
        let mut l = serde_json::to_vec(p).unwrap();
        l.push(b'\n');
        self.mandar(&l);
        self.ler().unwrap()
    }
    fn estado(&mut self) -> Box<Estado> {
        match self.pedir(&Pedido::Estado) {
            Resposta::Estado(e) => e,
            r => panic!("{r:?}"),
        }
    }
}

struct ServidorDeTeste {
    nome: String,
    motor: Arc<Motor>,
    servidor: Servidor,
    _pasta: Pasta,
}

impl ServidorDeTeste {
    /// O mesmo que `--console --simular`, com outro nome de pipe.
    fn novo(nome: &str) -> Self {
        let pasta = Pasta::nova(nome);
        let motor = Motor::iniciar(Arc::new(Simulado), true, Tempos::default(), Armazem::novo(&pasta.0), None).unwrap();
        let nome = format!(r"\\.\pipe\MatizTeste-{}-{nome}", std::process::id());
        let m = motor.clone();
        let servidor = Servidor::iniciar(&nome, &pipe::dacl(true), Arc::new(move |p, s| m.tratar_de(p, s))).unwrap();
        Self { nome, motor, servidor, _pasta: pasta }
    }
}

impl Drop for ServidorDeTeste {
    fn drop(&mut self) {
        self.motor.encerrar();
    }
}

fn erro(r: Option<Resposta>) -> String {
    match r {
        Some(Resposta::Erro(e)) => e,
        r => panic!("esperava erro: {r:?}"),
    }
}

#[test]
fn pipe_de_ponta_a_ponta() {
    let s = ServidorDeTeste::novo("ponta");
    let mut c = Ponta::abrir(&s.nome);
    ate("dispositivos simulados", || s.motor.estado().dispositivos.len() == 5);
    let e = c.estado();
    assert!(e.simulado && e.dispositivos.len() == 5 && e.sistema.ram_total_mb > 0 && e.relogio > 0.0);
    assert_eq!(c.pedir(&Pedido::DefinirGlobal(Iluminacao::fixa(VERDE))), Resposta::Ok);
    assert_eq!(c.estado().config.global.cor_principal(), VERDE);

    // Entrada ruim nao derruba a conexao.
    for ruim in [&b"{nao e json\n"[..], b"\n", b"\xff\xfe\n", b"{\"Formatar\":true}\n", b"\"Ligar\"\n"] {
        c.mandar(ruim);
        assert_eq!(erro(c.ler()), "Pedido inválido.");
    }
    let fundo = format!("{}\n", "[".repeat(200_000));
    c.mandar(fundo.as_bytes());
    assert_eq!(erro(c.ler()), "Pedido inválido.");
    let r = c.pedir(&Pedido::DefinirDispositivo { id: "outro".into(), config: ConfigDispositivo::default() });
    assert_eq!(erro(Some(r)), "Dispositivo não encontrado.");
    // Dois pedidos juntos e um partido ao meio.
    c.mandar(b"\"Alternar\"\n\"Alternar\"\n\"Al");
    assert_eq!((c.ler(), c.ler()), (Some(Resposta::Ok), Some(Resposta::Ok)));
    std::thread::sleep(ms(30));
    c.mandar(b"ternar\"\n");
    assert_eq!(c.ler(), Some(Resposta::Ok));
    assert!(!c.estado().config.ligado);
}

#[test]
fn mensagem_gigante_recebe_erro_e_fecha() {
    let s = ServidorDeTeste::novo("gigante");
    let mut c = Ponta::abrir(&s.nome);
    let bloco = vec![b'x'; MAX_MENSAGEM / 8];
    for _ in 0..8 {
        c.mandar(&bloco);
    }
    c.mandar(b"xy");
    assert_eq!(erro(c.ler()), "Mensagem grande demais.");
    ate("servidor fechou", || s.motor.estado().simulado && OpenOptions::new().read(true).write(true).open(&s.nome).is_ok());
    assert_eq!(c.ler(), None);
    // Exatamente no limite ainda e lida (e recusada so por nao ser um pedido).
    let mut c = Ponta::abrir(&s.nome);
    for _ in 0..8 {
        c.mandar(&bloco);
    }
    c.mandar(b"\n");
    assert_eq!(erro(c.ler()), "Pedido inválido.");
    assert!(c.estado().simulado);
}

#[test]
fn varios_clientes_e_um_mudo() {
    let mut s = ServidorDeTeste::novo("varios");
    let _mudo = Ponta::abrir(&s.nome);
    let mut meia = Ponta::abrir(&s.nome);
    meia.mandar(b"\"Esta");
    // Pede muito e nunca le: o servidor enche a saida e espera, sem prender os demais.
    let mut surdo = Ponta::abrir(&s.nome);
    for _ in 0..20 {
        surdo.mandar(b"\"Estado\"\n");
    }
    let t = Instant::now();
    let filhos: Vec<_> = (0..3)
        .map(|_| {
            let nome = s.nome.clone();
            std::thread::spawn(move || {
                let mut c = Ponta::abrir(&nome);
                for _ in 0..50 {
                    assert!(c.estado().simulado);
                }
            })
        })
        .collect();
    filhos.into_iter().for_each(|f| f.join().unwrap());
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());

    let t = Instant::now();
    s.motor.encerrar();
    s.servidor.parar();
    assert!(t.elapsed() < ms(500), "{:?}", t.elapsed());
}

#[test]
fn limite_de_clientes_e_vaga_reaproveitada() {
    let s = ServidorDeTeste::novo("limite");
    let mut abertos: Vec<_> = (0..MAX_CLIENTES).map(|_| Ponta::abrir(&s.nome)).collect();
    abertos.iter_mut().for_each(|c| assert!(c.estado().simulado));
    let e = OpenOptions::new().read(true).write(true).open(&s.nome).unwrap_err();
    assert_eq!(e.raw_os_error(), Some(231), "ocupado, nao inexistente: {e}");
    for _ in 0..30 {
        abertos.pop();
        let mut c = Ponta::abrir(&s.nome);
        assert!(c.estado().simulado);
        abertos.push(c);
    }
}

#[test]
fn pipe_informa_a_sessao_de_quem_pede() {
    let nome = format!(r"\\.\pipe\MatizTeste-{}-sessao", std::process::id());
    let vista = Arc::new(Mutex::new(None));
    let v = vista.clone();
    let tratador: pipe::Tratador = Arc::new(move |_, sessao| {
        *v.lock().unwrap() = sessao;
        Resposta::Ok
    });
    let mut s = Servidor::iniciar(&nome, &pipe::dacl(true), tratador).unwrap();
    Ponta::abrir(&nome).pedir(&Pedido::InstalarAtualizacao);
    let mut minha = 0;
    // SAFETY: saida local.
    assert!(unsafe { windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut minha) } != 0);
    assert_eq!(*vista.lock().unwrap(), Some(minha));
    s.parar();
}

#[test]
fn estado_de_exemplo_chega_a_interface_e_simulado_nao_instala() {
    let c = Cena::pronta("atualizacao");
    assert!(matches!(c.motor.tratar(Pedido::ProcurarAtualizacao), Resposta::Erro(_)), "sem atualizador ligado");
    let exemplo = Atualizacao::Disponivel { versao: "9.9.9".into(), novidades: vec!["Teste".into()] };
    c.motor.usar_atualizador(Atualizador::de_exemplo(exemplo.clone()));
    assert_eq!(c.motor.estado().atualizacao, exemplo);
    assert!(matches!(c.motor.tratar(Pedido::Baterias), Resposta::Baterias { atualizacao, .. } if atualizacao == exemplo));
    assert_eq!(c.motor.tratar(Pedido::ProcurarAtualizacao), Resposta::Ok);
    assert!(matches!(c.motor.tratar(Pedido::InstalarAtualizacao), Resposta::Erro(e) if e.contains("simulado")));
    // Quem desligou o Modo de Jogo tambem nao quer o Matiz reiniciando no meio da partida.
    c.motor.tratar(Pedido::DefinirPreferencias(Preferencias { modo_jogo: ModoJogo::Desligado, ..Default::default() }));
    assert!(!c.motor.em_jogo());
    c.motor.tratar(Pedido::EmJogo(true));
    assert!(c.motor.em_jogo());
}

#[test]
fn segunda_copia_nao_toma_o_nome() {
    let s = ServidorDeTeste::novo("dono");
    let outra = Servidor::iniciar(&s.nome, &pipe::dacl(true), Arc::new(|_, _| Resposta::Ok));
    assert!(outra.is_err());
    assert!(Ponta::abrir(&s.nome).estado().simulado);
}

/// Com a DACL do servico de verdade, o usuario comum conversa do jeito que `nucleo::cliente` abre o pipe, mas nao
/// consegue criar outra ponta dele. (O Windows ignora o direito de criar, embutido em GENERIC_WRITE, ao conectar.)
#[test]
fn dacl_do_servico_limita_usuario_comum() {
    let nome = format!(r"\\.\pipe\MatizTeste-{}-dacl", std::process::id());
    let mut s = Servidor::iniciar(&nome, &pipe::dacl(false), Arc::new(|_, _| Resposta::Ok)).unwrap();
    // Com elevacao o processo e administrador e tem acesso total; isto so vale para usuario comum.
    if !administrador() {
        assert_eq!(pipe::criar_outra_ponta(&nome).unwrap_err().raw_os_error(), Some(5));
    }
    let mut c = Ponta(BufReader::new(OpenOptions::new().read(true).write(true).open(&nome).unwrap()));
    assert_eq!(c.pedir(&Pedido::Alternar), Resposta::Ok);
    s.parar();
}

fn administrador() -> bool {
    OpenOptions::new().read(true).open(r"\\.\PhysicalDrive0").is_ok()
}
