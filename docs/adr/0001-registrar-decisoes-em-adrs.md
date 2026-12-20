# 0001. Registrar decisões em ADRs

- **Status:** Aceito
- **Data:** 2026-12-20

## Contexto

Um terminal tem muitas decisões difíceis de desfazer: framework de interface,
modelo de threads, formato de configuração. Sem registro, o motivo de cada uma
se perde e as mesmas discussões voltam.

## Decisão

Registrar cada decisão importante como um ADR curto em `docs/adr/`, numerado,
seguindo o modelo do [índice](README.md).

## Consequências

- Escrever um ADR custa alguns minutos; reabrir uma discussão sem contexto custa mais.
- O `docs/ARCHITECTURE.md` descreve como o código *é*; os ADRs explicam *por quê*.
