# 0004. `portable-pty` para os PTYs

- **Status:** Aceito
- **Data:** 2026-12-20

## Contexto

Cada aba ou split roda um processo (normalmente um shell) conectado a um
pseudo-terminal. A API é diferente em cada sistema: `openpty`/`forkpty` no
Unix e ConPTY no Windows.

## Decisão

Usar o [`portable-pty`](https://crates.io/crates/portable-pty), do WezTerm,
escondido atrás do tipo `Pty` do `hideterm-mux`.

## Alternativas consideradas

- **Implementação própria com `rustix`/`nix` e `windows-sys`:** controle total,
  mas o ConPTY tem várias peculiaridades que o WezTerm já resolveu.

## Consequências

- Um teste de integração roda um processo real num PTY nos três sistemas, para
  pegar problemas de plataforma (sobretudo ConPTY) cedo.
- Os tipos do `portable-pty` não aparecem na API pública do `hideterm-mux`,
  então trocar de implementação continua barato.
