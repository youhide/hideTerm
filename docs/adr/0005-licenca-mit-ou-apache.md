# 0005. Licença MIT ou Apache 2.0

- **Status:** Aceito
- **Data:** 2026-12-20

## Contexto

O projeto é open source e depende de crates com licenças permissivas
(GPUI: Apache-2.0; `vte`: Apache-2.0 ou MIT; `portable-pty`: MIT).

## Decisão

Licenciar o hideTerm sob MIT **ou** Apache-2.0, à escolha de quem usa. É a
convenção do ecossistema Rust.

## Consequências

- Compatível com as dependências atuais.
- **Não é possível copiar código GPL**, como os crates `terminal` e
  `terminal_view` do Zed. Estudar é permitido; copiar não.
- Antes de adicionar uma dependência, conferir se a licença é compatível.
