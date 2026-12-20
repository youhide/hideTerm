# Arquitetura

Este documento descreve como o hideTerm está organizado. Ele muda junto com o
código: se uma mudança contradiz algo aqui, atualize este arquivo no mesmo commit.
As decisões grandes, e o porquê delas, ficam nos [ADRs](adr/README.md).

## Princípio central

**O núcleo do terminal não sabe nada de janela, GPU ou processo.** Ele recebe
bytes e mantém uma grade de células. Tudo o que é de plataforma fica em volta dele.

Isso traz três coisas:

- **Testes rápidos e determinísticos.** Cada teste é "envie estes bytes, confira
  esta tela", sem abrir janela nem iniciar processo.
- **Interface trocável.** O GPUI ainda está antes da 1.0. Se ele deixar de servir,
  só o crate de interface precisa ser reescrito.
- **Portabilidade.** O mesmo núcleo serve para um modo headless, um servidor de
  multiplexação (como o tmux) ou testes de desempenho.

## Pensado para o que vem depois

Algumas metas do [roadmap](ROADMAP.md) mudam a arquitetura desde já, mesmo
sendo implementadas só depois:

- **Sessões persistentes (M5):** os shells devem sobreviver ao fechar a janela.
  Por isso o `hideterm-mux` conversa com a interface por **comandos e eventos**
  (abrir aba, escrever bytes, "a tela mudou"), não por estado compartilhado
  solto. Assim, mais tarde, o mux pode ir para um processo separado e a
  interface passa a falar com ele por um socket, sem reescrever os dois lados.
- **Fluidez:** a thread de leitura nunca espera a interface, e a interface nunca
  espera a leitura. A interface desenha a partir de um retrato da tela,
  no máximo uma vez por frame.
- **Personalização (M3):** cores, fontes e espaçamentos vêm de um tema/perfil,
  nunca de constantes no código de desenho. As constantes de hoje são provisórias.

## Crates

```mermaid
graph TD
    ui["hideterm-ui<br/><i>binário hideterm</i><br/>janelas, abas, desenho, teclado"]
    mux["hideterm-mux<br/>sessões, abas, panes, PTYs"]
    core["hideterm-core<br/>parser VT, grade, cursor"]
    gpui(["gpui"])
    pty(["portable-pty"])
    vte(["vte"])

    ui --> mux
    ui --> core
    ui --> gpui
    mux --> core
    mux --> pty
    core --> vte
```

| Crate | Responsabilidade | Pode depender de |
|---|---|---|
| `hideterm-core` | Interpreta a saída dos programas (sequências VT/ANSI) e mantém a grade, o cursor, o scrollback e os modos do terminal. | `vte`. Nada de I/O, threads ou GUI. |
| `hideterm-mux` | Inicia processos em PTYs, lê a saída deles e organiza janelas, abas e splits numa árvore. | `hideterm-core`, `portable-pty`. Nada de GUI. |
| `hideterm-ui` | A aplicação: janelas, abas, desenho da grade, teclado, mouse, menus e preferências. | Tudo acima, mais `gpui`. |

Crates previstos para quando a necessidade aparecer:

- `hideterm-config`: perfis, temas e atalhos em TOML, com recarga automática (M3).

Não crie crates antes de ter código para eles. Separe quando a fronteira já
estiver clara dentro de um crate existente.

## Fluxo de dados

```mermaid
sequenceDiagram
    participant K as Teclado (GPUI)
    participant UI as hideterm-ui
    participant P as PTY (hideterm-mux)
    participant S as Shell
    participant R as Thread de leitura
    participant C as hideterm-core

    K->>UI: tecla pressionada
    UI->>P: bytes (ex.: "ls\r", "\x1b[A")
    P->>S: stdin
    S->>R: stdout/stderr
    R->>C: Terminal::advance(bytes)
    C-->>UI: grade mudou (notifica)
    UI->>UI: desenha no próximo frame
```

**Entrada:** o `hideterm-ui` traduz a tecla para a sequência que o programa
espera (ex.: seta para cima vira `ESC [ A`) e escreve no PTY.

**Saída:** cada PTY tem uma thread que lê a saída do processo e a entrega ao
`Terminal` do `hideterm-core`. A interface é avisada e redesenha no próximo
frame, uma vez só, por mais bytes que tenham chegado no meio.

## Threads

- **Thread principal:** o loop de eventos do GPUI. Teclado, mouse e desenho.
- **Uma thread de leitura por PTY:** bloqueia em `read()` e entrega os bytes.

Sem runtime async por enquanto: a leitura de PTY é bloqueante por natureza e
threads simples são mais fáceis de entender. O estado do `Terminal` é
compartilhado entre a thread de leitura e a de desenho; como isso é feito
(mutex, troca de buffers) será decidido no M1, num ADR.

## Desempenho

As metas, que serão medidas a partir do M2:

- **Vazão:** `cat` de um arquivo grande não deve travar a interface. O parsing
  acontece fora da thread principal e o desenho limita-se a um por frame.
- **Latência:** do pressionar da tecla até o caractere na tela, no mesmo nível
  dos terminais rápidos (Alacritty, Ghostty).

## Testes

- `hideterm-core`: testes unitários "bytes entram, tela sai". Mais tarde,
  snapshots com `insta`, fuzzing do parser e o `vttest`.
- `hideterm-mux`: testes de integração que rodam processos reais num PTY, em
  todos os sistemas (no Windows, via ConPTY).
- `hideterm-ui`: o mínimo possível de lógica aqui; o que puder ser testado sem
  janela deve morar nos outros crates.

## Referências

Projetos para estudar. Atenção às licenças antes de copiar qualquer código.

- [Alacritty](https://github.com/alacritty/alacritty) (Apache-2.0): o `vte` e o `alacritty_terminal`.
- [WezTerm](https://github.com/wezterm/wezterm) (MIT): o `portable-pty`, multiplexador, imagens inline.
- [Zed](https://github.com/zed-industries/zed): terminal feito em GPUI. **Os crates
  `terminal` e `terminal_view` são GPL-3.0**: dá para estudar, mas copiar código
  obrigaria o hideTerm a virar GPL.
- [Ghostty](https://github.com/ghostty-org/ghostty) (MIT): ótima documentação sobre o comportamento de terminais.
- [XTerm Control Sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html): a referência das sequências.
