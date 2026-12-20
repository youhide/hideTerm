# Como contribuir

## Preparar o ambiente

Instale o Rust pelo [rustup](https://rustup.rs). O `rust-toolchain.toml`
seleciona o stable mais recente, com `rustfmt` e `clippy`.

### Linux

O GPUI precisa de algumas bibliotecas de sistema. No Debian e no Ubuntu:

```bash
sudo apt-get install -y libfontconfig-dev libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev libvulkan1
```

### macOS

```bash
xcode-select --install
```

### Windows

Instale o [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
com o componente "Desktop development with C++".

## Antes de enviar

A CI roda exatamente isto nos três sistemas:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

## Regras do código

- **Fronteiras entre crates** (ver [ARCHITECTURE.md](docs/ARCHITECTURE.md)):
  `hideterm-core` não faz I/O nem depende de GUI; `hideterm-mux` não depende de GUI.
- **Teste junto com o código.** Comportamento novo no `hideterm-core` vem com um
  teste "bytes entram, tela sai".
- **Decisão grande vira ADR.** Nova dependência central, mudança de fronteira
  entre crates ou de formato de arquivo: escreva um [ADR](docs/adr/README.md).
- **`TODO(Mn)`** marca trabalho previsto para o marco `Mn` do [roadmap](docs/ROADMAP.md).
- **Código e comentários em inglês; documentação do projeto em português.**
- **Licenças:** só dependências compatíveis com MIT/Apache-2.0. Nada de copiar
  código GPL (ver [ADR 0005](docs/adr/0005-licenca-mit-ou-apache.md)).

## Atualizar o GPUI

O GPUI está fixado numa versão exata porque muda a API entre releases. Para
atualizar, faça um commit só com a atualização e as correções que ela exigir,
e rode o app nos três sistemas antes.
