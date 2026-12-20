# Roadmap

Cada marco termina com algo que funciona e pode ser usado ou testado nos três
sistemas. A ordem importa mais que as datas.

Os quatro pilares (ver [README](../README.md#objetivo)) decidem o que entra:
**fluidez**, **os recursos do iTerm em todo lugar**, **bonito e personalizável**
e **o que há de moderno**.

## M0: fundação ✅

- [x] Workspace Cargo com `hideterm-core`, `hideterm-mux` e `hideterm-ui`.
- [x] Núcleo mínimo: texto, CR, LF, BS, TAB, quebra de linha e rolagem, com testes.
- [x] PTY multiplataforma, com teste que roda um processo real.
- [x] Janela GPUI que desenha a grade do núcleo (falta conferir visualmente nos três sistemas).
- [x] CI em Linux, macOS e Windows: formatação, clippy e testes.
- [x] Documentação: arquitetura, roadmap, ADRs e licença.

## M1: "hello shell"

O primeiro terminal de verdade, ainda feio.

- [ ] A janela inicia o shell padrão num PTY e mostra a saída.
- [ ] Teclado: texto, Enter, Backspace, Tab, setas, Ctrl+letra.
- [ ] Desenho por célula, com cursor.
- [ ] Redimensionar a janela redimensiona o PTY.
- [ ] Decidir como o estado é compartilhado entre threads (ADR).
- [ ] Validar manualmente nos três sistemas.

## M2: terminal correto

O suficiente para usar `vim`, `htop`, `less` e `git` sem estranhar.

- [ ] Sequências CSI: movimento de cursor, apagar, inserir e remover linhas, scroll regions.
- [ ] Cores: 16, 256 e truecolor; negrito, itálico, sublinhado, inverso.
- [ ] Tela alternativa, scrollback e rolagem com mouse.
- [ ] Caracteres largos (CJK, emoji) e grafemas compostos.
- [ ] Modos: bracketed paste, application cursor keys, relatório de mouse.
- [ ] Seleção com mouse, copiar e colar.
- [ ] Reflow das linhas ao redimensionar.
- [ ] IME (acentos, japonês, chinês) e Option como Meta no macOS.
- [ ] Rodar o `vttest`; snapshots com `insta`; fuzzing do parser.
- [ ] Synchronized output (modo 2026), sublinhado ondulado e colorido, OSC 52 (clipboard).
- [ ] Primeiras medições de vazão e latência, rodando na CI para pegar regressões.

## M3: o dia a dia

- [ ] Abas e splits (horizontal e vertical), com navegação pelo teclado.
- [ ] Crate `hideterm-config`: perfis em TOML com recarga automática.
- [ ] Temas de cor, incluindo importar arquivos `.itermcolors`.
- [ ] Fontes, ligaduras e fallback configuráveis.
- [ ] Atalhos configuráveis.
- [ ] Paleta de comandos: todas as ações buscáveis por nome.
- [ ] Rolagem suave e frame pacing a 120 Hz.
- [ ] Transparência e desfoque do fundo (vibrancy no macOS, Mica/Acrylic no Windows).
- [ ] Visual: abas e barra de título integradas, cursor animado, imagem de fundo,
      padding e espaçamento de linha ajustáveis, temas claro/escuro que seguem o sistema.
- [ ] Galeria de temas embutida (Catppuccin, Dracula, Solarized, Tokyo Night...).

## M4: a cara do iTerm

- [ ] Busca no scrollback.
- [ ] Hotkey window: a janela que desce com um atalho global.
- [ ] Shell integration (OSC 133): marcas de prompt, pular entre comandos, status de saída.
- [ ] Triggers: regex na saída dispara destaque, notificação ou comando.
- [ ] Links (OSC 8 e URLs detectadas).
- [ ] Imagens inline: protocolo do iTerm (OSC 1337), kitty e sixel.
- [ ] Notificações do sistema.
- [ ] Semantic history: clicar num caminho de arquivo abre no editor.
- [ ] Instant replay: voltar no tempo e ver a tela como estava.
- [ ] Integração com o tmux (`tmux -CC`): janelas e panes do tmux viram abas e splits nativos.
- [ ] Janela de preferências, gravando no mesmo arquivo TOML.

## M5: moderno

- [ ] Blocos: cada comando e sua saída viram uma unidade (copiar só a saída,
      recolher, repetir, ver status e duração). Construído sobre o OSC 133 do M4.
- [ ] Sessões persistentes: o mux roda num processo próprio e os shells
      sobrevivem ao fechar a janela; reabrir reconecta (como o tmux, sem o tmux).
- [ ] Abas remotas por SSH usando o mesmo mux.
- [ ] Protocolo de teclado do kitty.
- [ ] Quick select: selecionar URLs, hashes e caminhos visíveis só pelo teclado.
- [ ] Plugins em WASM, isolados (sandbox).
- [ ] IA opcional e desligada por padrão: explicar um erro, sugerir um comando.
      Com a chave de API do usuário ou um modelo local; nada sai da máquina sem permissão.
- [ ] Acessibilidade: leitores de tela via AccessKit.

## M6: release

- [ ] Instaladores: `.dmg` assinado e notarizado, `.msi`, AppImage e `.deb`.
- [ ] Atualização automática.
- [ ] Desempenho: perfilar e otimizar com base nas medições do M2.
- [ ] Site e documentação para usuários.
