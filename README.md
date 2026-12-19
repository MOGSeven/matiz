# Matiz

Controle das luzes RGB do computador no Windows. Leve, em português, sem conta e sem telemetria. A internet só é usada para procurar atualizações no GitHub, e dá para desligar.

> **Em fase de testes.** O Matiz nasceu em um único PC. O que foi conferido de verdade está na tabela abaixo; o resto pode
> funcionar, mas pede a sua confirmação antes de receber qualquer comando.

## Baixar
Pegue o `InstalarMatiz.exe` na [última versão](https://github.com/MOGSeven/matiz/releases/latest). O programa ainda não tem certificado pago,
então o Windows pode mostrar um aviso na primeira instalação. Baixe somente por esta página.

## O que ele faz
- Sincroniza todas as peças ou deixa cada uma com o próprio efeito, com presets e um estúdio de camadas.
- Assistente que descobre em qual saída da placa-mãe estão as fans e fitas e conta os LEDs.
- Apaga as luzes junto com a tela e gasta quase nada durante os jogos.
- Mostra a bateria de alguns mouses e headsets perto do relógio.
- Fitas com WLED e Arduino (Adalight), cadastradas à mão.
- Atualiza sozinho. Cada versão é assinada, e o Matiz recusa qualquer arquivo sem a assinatura do projeto.

## Dispositivos
| Dispositivo | Situação |
|---|---|
| Placa-mãe MSI PRO B650M-P (MS-7E27) | Testada |
| Memória ADATA com controlador ENE (precisa do PawnIO) | Testada |
| MSI GeForce RTX 5070 Ti | Testada |
| Teclado AULA Hero 68 HE | Testado |
| Outras placas-mãe MSI, memórias ENE, placas RTX 50 da MSI e AULA Hero 84 | Compatíveis no papel, pedem confirmação |
| Dispositivos com Iluminação Dinâmica do Windows (LampArray) | Padrão aberto, não testado |
| WLED e Adalight | Testados só em simulação |

## O que ele não faz sozinho
Gravar na memória permanente das peças, mexer na BIOS, controlar modelo não testado ou remover outros programas.

## Compilar
Windows 10 ou 11 e [Rust](https://rustup.rs) com o alvo `x86_64-pc-windows-gnullvm`, que é o usado até hoje.

    . .\ambiente.ps1
    cargo test --workspace      # $env:MATIZ_SEM_ADMIN='1' antes, por causa do instalador
    .\empacotar.ps1             # gera ..\entrega\InstalarMatiz.exe

Comece por [ARQUITETURA.md](ARQUITETURA.md). As regras de segurança do hardware valem para toda contribuição.

## Licença
[GNU GPL versão 3 ou posterior](LICENSE). Sem garantia: controlar hardware tem risco, e o uso é por sua conta.
Os protocolos foram estudados com a ajuda do [OpenRGB](https://openrgb.org) (GPL-2.0-or-later), a quem o projeto agradece.
Os módulos em `recursos/modulos` são do [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) (LGPL-2.1), sem alterações.
O Matiz não tem ligação com os fabricantes citados; as marcas são dos seus donos.