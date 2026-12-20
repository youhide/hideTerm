# 0003. Núcleo VT próprio sobre o `vte`

- **Status:** Aceito
- **Data:** 2026-12-20

## Contexto

O núcleo de um terminal tem duas partes: o *parser*, que separa a saída dos
programas em texto e sequências de controle, e o *estado*, que aplica essas
sequências a uma grade de células.

## Decisão

Usar o crate [`vte`](https://crates.io/crates/vte) como parser e escrever o
estado (grade, cursor, scrollback, modos) no `hideterm-core`.

## Alternativas consideradas

- **`alacritty_terminal` inteiro:** daria um terminal correto muito mais rápido
  (é o que o Zed usa). Mas os recursos que diferenciam o iTerm (imagens inline,
  marcas de prompt, triggers, metadados por linha) exigem controle sobre a
  grade, e o modelo dele não foi feito para isso.
- **Parser próprio:** o `vte` já implementa a máquina de estados do DEC
  corretamente e é bem testado. Não há ganho em refazer.
- **`termwiz` / `wezterm-term`:** suportam imagens, mas não são publicados de
  forma estável para uso fora do WezTerm.

## Consequências

- O M2 (terminal correto) dá mais trabalho: cada sequência é implementada aqui,
  com testes. O `vttest` e a documentação do xterm guiam o que falta.
- Liberdade para modelar a grade do jeito que os recursos do M4 precisarem.
- Se o M2 se mostrar lento demais, migrar para o `alacritty_terminal` continua
  possível, porque a interface pública do `hideterm-core` é pequena.
