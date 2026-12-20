# Decisões de arquitetura (ADRs)

Um ADR registra uma decisão importante: o contexto, o que foi decidido e as
consequências. Ele não é apagado quando a decisão muda; um ADR novo o
substitui e o antigo passa a status "Substituído por NNNN".

Escreva um ADR quando a decisão for difícil de desfazer ou quando alguém daqui
a seis meses vá perguntar "por que é assim?". Exemplos: escolher uma
dependência central, mudar a fronteira entre crates, definir um formato de
arquivo.

## Índice

| Nº | Título | Status |
|---|---|---|
| [0001](0001-registrar-decisoes-em-adrs.md) | Registrar decisões em ADRs | Aceito |
| [0002](0002-gpui-para-a-interface.md) | GPUI para a interface | Aceito |
| [0003](0003-nucleo-proprio-com-vte.md) | Núcleo VT próprio sobre o `vte` | Aceito |
| [0004](0004-portable-pty.md) | `portable-pty` para os PTYs | Aceito |
| [0005](0005-licenca-mit-ou-apache.md) | Licença MIT ou Apache 2.0 | Aceito |

## Modelo

Copie para `NNNN-titulo-curto.md`, com o próximo número livre:

```markdown
# NNNN. Título

- **Status:** Proposto | Aceito | Substituído por NNNN
- **Data:** AAAA-MM-DD

## Contexto

Qual problema existe e quais forças estão em jogo.

## Decisão

O que foi decidido, em uma ou duas frases diretas.

## Alternativas consideradas

O que mais foi avaliado e por que não foi escolhido.

## Consequências

O que fica mais fácil, o que fica mais difícil, e o que precisa ser vigiado.
```
