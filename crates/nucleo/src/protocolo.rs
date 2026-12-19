//! Mensagens entre a interface e o servico: uma linha JSON por mensagem, sempre pedido -> resposta.
use crate::atualizacao::Atualizacao;
use crate::{Bateria, Config, ConfigDispositivo, Cor, DispositivoManual, Encontrado, Estatistica, Iluminacao, InfoDispositivo, Preferencias, ResumoSistema};
use serde::{Deserialize, Serialize};

pub const NOME_PIPE: &str = r"\\.\pipe\MatizServico";
pub const MAX_MENSAGEM: usize = 1024 * 1024;
/// Um teste de zona esquecido volta sozinho ao normal.
pub const VALIDADE_TESTE: std::time::Duration = std::time::Duration::from_secs(120);
pub const VALIDADE_JOGO: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Pedido {
    Estado,
    /// So as baterias e as preferencias de aviso: barato, para a bandeja consultar com a interface fechada.
    Baterias,
    Ligar(bool),
    Alternar,
    DefinirGlobal(Iluminacao),
    /// Faz todos os dispositivos seguirem a iluminacao global, limpando efeitos por zona.
    SincronizarTudo,
    DefinirDispositivo { id: String, config: ConfigDispositivo },
    DefinirPreferencias(Preferencias),
    /// Cria ou substitui o preset de mesmo nome.
    SalvarPreset { nome: String, iluminacao: Iluminacao },
    ExcluirPreset { nome: String },
    /// Pisca o dispositivo em branco por cerca de 2 s para o usuario localiza-lo.
    Identificar { id: String },
    /// Grava no chip a cor mostrada antes do Windows. Gasta memoria flash: so por clique do usuario.
    GravarInicializacao { id: String, cor: Cor },
    Redetectar,
    /// A bandeja avisa se ha um jogo em tela cheia. Vale por `VALIDADE_JOGO`: se ela parar de avisar, o servico
    /// volta ao normal sozinho.
    EmJogo(bool),
    /// Assistente: mostra `cores`, LED a LED, em uma zona de `leds` LEDs, e apaga o resto do dispositivo. O que faltar em
    /// `cores` fica preto. Nao muda a configuracao. Vale por `VALIDADE_TESTE`.
    TestarZona { id: String, zona: String, leds: u16, cores: Vec<Cor> },
    EncerrarTeste,
    /// Lista tudo que parece ter luz neste PC, inclusive o que nao da para controlar. So leitura.
    Inventario,
    /// Cadastra (`chave` vazia) ou altera um dispositivo do usuario.
    SalvarManual(DispositivoManual),
    ExcluirManual { chave: String },
    /// Portas seriais presentes, para o cadastro.
    PortasSeriais,
    AssistenteVisto,
    /// Procura agora, mesmo com `ModoAtualizacao::Desligado`. O resultado aparece em `Estado::atualizacao`.
    ProcurarAtualizacao,
    /// Baixa, confere e instala a versao disponivel. O servico escolhe o arquivo: nada vem de quem pede.
    InstalarAtualizacao,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Resposta {
    Estado(Box<Estado>),
    Baterias {
        lista: Vec<Bateria>,
        preferencias: Preferencias,
        ligado: bool,
        #[serde(default)]
        atualizacao: Atualizacao,
    },
    Inventario(Vec<Encontrado>),
    PortasSeriais(Vec<String>),
    Ok,
    /// Mensagem pronta para mostrar ao usuario.
    Erro(String),
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Situacao {
    Funcionando,
    /// O usuario desativou o controle deste dispositivo.
    Desativado,
    /// Modelo nao testado: nada foi enviado a ele, e nada sera ate o usuario confirmar.
    AguardandoConfirmacao,
    /// Parado porque outro programa de RGB esta aberto.
    Pausado,
    Erro(String),
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct EstadoDispositivo {
    pub info: InfoDispositivo,
    pub situacao: Situacao,
    /// Verdadeiro quando a animacao roda no chip do dispositivo, fora de sincronia com os demais.
    pub usando_firmware: bool,
    pub estatisticas: Vec<Estatistica>,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Estado {
    pub versao: String,
    pub config: Config,
    pub dispositivos: Vec<EstadoDispositivo>,
    /// Programas de RGB abertos que disputam o hardware (nomes de processo).
    pub conflitos: Vec<String>,
    /// Avisos da deteccao (ex.: "PawnIO nao encontrado: memorias indisponiveis").
    pub avisos: Vec<String>,
    pub sistema: ResumoSistema,
    #[serde(default)]
    pub baterias: Vec<Bateria>,
    /// Segundos desde o inicio das animacoes, para a previa da interface acompanhar o hardware.
    pub relogio: f64,
    /// Verdadeiro enquanto o Modo de Jogo esta aliviando o processador.
    #[serde(default)]
    pub modo_jogo_ativo: bool,
    #[serde(default)]
    pub atualizacao: Atualizacao,
    /// Verdadeiro com o servico em modo simulado (sem hardware).
    pub simulado: bool,
}