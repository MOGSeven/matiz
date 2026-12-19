# Como ajudar

**Seu dispositivo não apareceu ou não funcionou?** No Matiz, abra Dispositivos, clique em "Copiar relatório" e cole em uma
issue. Leia o texto antes de enviar: ele é feito para não ter nome de usuário, número de série nem endereço de rede.

**Vai mandar código?**
1. Leia as "Regras de segurança do hardware" em [ARQUITETURA.md](ARQUITETURA.md). Elas não têm exceção.
2. Driver novo entra com `exige_confirmacao` até alguém conferir em hardware real, e o pedido diz qual modelo foi testado.
3. Diga de onde veio o conhecimento do protocolo. Código de outro projeto só com licença compatível e autoria citada.
4. Testes usam hardware falso e dados inventados: nada de número de série, nome ou endereço real.
5. `cargo test` e `cargo clippy` sem erros nem avisos.

Ao contribuir, você aceita que o código seja distribuído sob a GPL versão 3 ou posterior.