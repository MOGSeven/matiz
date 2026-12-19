# Matiz: arquitetura e regras

Controle de luzes RGB para Windows: leve, sem telemetria, internet so para atualizar, tudo em `C:\Matiz`.

    programa\   Matiz.exe, MatizServico.exe, Desinstalar.exe, modulos\ (PawnIO assinados), licencas\   [so admin escreve]
    dados\      config.json, registros\                                                               [so o servico escreve]
    desenvolvimento\  codigo, ferramentas portateis, compilacao                                       [usuario]

| Crate | Papel |
|---|---|
| `nucleo` | Tipos, efeitos, configuracao, protocolo e cliente do pipe. Sem Win32 e sem hardware |
| `hardware` | HID, SMBus (PawnIO), NvAPI, OpenRGB, metricas. Trait `Controlador` |
| `servico` | `MatizServico.exe`: servico do Windows (LocalSystem), uma thread por dispositivo, pipe, configuracao |
| `app` | `Matiz.exe`: interface (egui) e `--bandeja` (icone perto do relogio, Win32 puro) |
| `instalador` | `InstalarMatiz.exe` (tambem e o desinstalador) |
| `ferramenta` | Gera o icone e empacota |

## Decisoes
- **Servico do Windows**: o driver PawnIO (SMBus das RAMs) so abre com administrador, e o servico sobe antes do login.
- **Cor fixa custa zero**: envia uma vez e a thread dorme. Nada de laco girando sem necessidade.
- **Fans**: com a contagem de LEDs errada, um hub ARGB pode piscar com envio continuo. Por isso a placa-mae tem `evita_quadro_a_quadro` e usa
  efeitos do proprio chip. Nunca reenviar quadro igual (exceto 1 repeticao cerca de 1 s depois, contra perda).
- **Iniciar com o Windows**: `Preferencias::iniciar_com_windows`. O servico (SYSTEM) troca o proprio tipo de inicio
  (automatico/manual) e a entrada `HKLM\...\Run\Matiz` da bandeja. O instalador da ao usuario interativo o direito de
  INICIAR o servico, entao a interface o liga quando ele estiver parado.
- **Comandos do pipe sao entrada nao confiavel** (o servico e SYSTEM): tamanho maximo, `normalizar()`, ids existentes.

## Atualizacoes
- O servico (SYSTEM) procura, baixa e instala. O app so pede e mostra: nenhum endereco ou caminho vem de fora do codigo.
- `atualizacao.txt` leva versao, tamanho e SHA-256 do instalador, assinados com ECDSA P-256. A assinatura e conferida ANTES de
  interpretar o conteudo, e so versao maior que a atual e aceita.
- A chave privada fica fora do codigo, em `..\chave`, cifrada pela conta do Windows; a publica, em `recursos\chave-publica.txt`.
  Trocar a publica corta as atualizacoes de quem ja instalou. Copia de seguranca: `copiar-chave.ps1`.
- Publicar: `preparar-versao.ps1` gera os dois arquivos da Release. Versao publicada nunca e alterada.

## Regras de seguranca do hardware (inegociaveis)
1. Enderecos SMBus 0x50-0x57 (SPD), 0x18-0x1F e 0x30-0x37, 0x48-0x4F (sensores, PMIC, hub) NUNCA recebem escrita, nem
   "write quick". Uma escrita no SPD inutiliza o pente. A trava fica na camada mais baixa, em lista de PERMITIDOS.
2. Toda transacao SMBus segura o mutex `Global\Access_SMBUS.HTP.Method`.
3. A placa MSI so recebe os modos ja usados por outros programas com esta placa; pacote com tamanho exato; antes de
   alterar, ler o relatorio atual e conferir tamanho e cabecalho. Pacote errado pode inutilizar o controlador.
4. Gravacao permanente (flash) so em `gravar_inicializacao`, por clique do usuario.
5. Modelo nao testado so com confirmacao: `Capacidades::exige_confirmacao` deixa o dispositivo sem receber nada ate o
   usuario aceitar. Vale para todo driver novo cujo hardware nunca foi conferido.
   Excecao unica: as memorias ENE precisam receber o endereco do registrador que sera lido (so o ponteiro de leitura, e so
   depois de conferir os 16 bytes da assinatura), porque sem isso nao da para saber o modelo.
6. Nenhum teste automatico toca no hardware: use transporte falso. Testes com hardware sao feitos so pelo integrador.

## Convencoes
- Identificadores em portugues sem acento; textos da interface em pt-BR com acento correto.
- Comentarios so onde o codigo nao explica a razao. Sem `unwrap`/`expect` fora de testes em caminho de producao.
- `unsafe` pequeno, com o motivo da seguranca em uma linha. Handles com RAII.
- Dependencias: so as que ja estao no Cargo.toml do crate.
- O codigo atual e original. O OpenRGB (GPL-2.0-or-later) foi consultado para entender protocolos. Se um dia entrar codigo
  dele, a origem e os autores ficam citados no arquivo. Nada do SignalRGB, que e fechado.
- Nenhum dado real em testes, comentarios ou exemplos: numero de serie, nome de usuario ou de PC, endereco de rede.
- Compilar: `. .\ambiente.ps1 -Alvo <seu-nome>; cargo test -p <crate>` e `cargo clippy -p <crate>` sem avisos.