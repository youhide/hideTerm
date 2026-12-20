# hideTerm

Um terminal estilo iTerm2, escrito em Rust, que roda em macOS, Windows e Linux,
desenhado na GPU com o [GPUI](https://gpui.rs).

> **Status:** M0, a fundação. Por enquanto a janela abre e mostra uma tela do
> núcleo do terminal; ainda não roda o seu shell. Veja o [roadmap](docs/ROADMAP.md).

## Objetivo

A fluidez e os recursos do iTerm2, nos três sistemas, mais o que os terminais
modernos trouxeram depois dele. Quatro pilares guiam as prioridades:

1. **Fluidez.** Digitação sem atraso, rolagem suave, 120 Hz onde a tela permite.
   Desempenho é recurso: é medido e não pode regredir.
2. **Os recursos do iTerm, em todo lugar.** Abas, splits e perfis; hotkey window;
   integração com o tmux (`tmux -CC`); shell integration; triggers; busca;
   instant replay; clique em caminhos de arquivo para abrir no editor.
3. **Bonito e personalizável.** Temas, fontes com ligaduras, transparência e
   desfoque, cursor animado, abas e barra de título com cara de app nativo.
   Tudo ajustável, por arquivo de configuração ou pela janela de preferências.
4. **O que há de moderno.** Comandos como blocos, paleta de comandos, sessões que
   sobrevivem ao fechar a janela, protocolos novos (kitty keyboard e graphics,
   synchronized output), plugins em WASM e IA opcional.

A lista completa, com a ordem, está no [roadmap](docs/ROADMAP.md).

## Compilar e rodar

Pré-requisitos:

- **Rust stable mais recente.** O GPUI acompanha a última versão estável e não
  promete suporte a versões antigas. O `rust-toolchain.toml` já cuida disso.
- **Linux:** as bibliotecas de sistema listadas em
  [CONTRIBUTING.md](CONTRIBUTING.md#linux).
- **macOS:** Xcode Command Line Tools (`xcode-select --install`).
- **Windows:** Visual Studio Build Tools com o componente "Desktop development with C++".

```bash
cargo run -p hideterm-ui
```

```bash
cargo test --workspace
```

## Documentação

- [Arquitetura](docs/ARCHITECTURE.md): como o código está dividido e como os dados fluem.
- [Roadmap](docs/ROADMAP.md): os marcos, do M0 ao primeiro release.
- [Decisões de arquitetura (ADRs)](docs/adr/README.md): o porquê de cada escolha grande.
- [Como contribuir](CONTRIBUTING.md).

## Licença

Distribuído sob a licença MIT ou a Apache 2.0, à sua escolha. Veja
[LICENSE-MIT](LICENSE-MIT) e [LICENSE-APACHE](LICENSE-APACHE).
