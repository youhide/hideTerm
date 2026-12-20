# 0002. GPUI para a interface

- **Status:** Aceito
- **Data:** 2026-12-20

## Contexto

Um terminal estilo iTerm tem bastante interface além da grade de texto: abas,
splits, barra de busca, janela de preferências, editor de perfis, paleta de
comandos. Tudo precisa rodar em macOS, Windows e Linux, desenhado na GPU.

## Decisão

Usar o [GPUI](https://gpui.rs), o framework de interface do Zed, no crate
`hideterm-ui`, com a versão fixada exatamente (`=0.3.0`) no `Cargo.toml`.

## Alternativas consideradas

- **winit + wgpu + texto próprio** (caminho do Alacritty e do Rio): controle
  total da renderização, mas seria preciso escrever um toolkit de interface do
  zero para abas, menus e preferências. O Alacritty evita isso não tendo
  interface; o WezTerm escreveu o próprio.
- **egui:** rápido de usar, mas o modo imediato e a aparência ficam longe de
  um app nativo polido.
- **Tauri / web:** contraria o objetivo de um terminal leve e rápido.

## Por que o GPUI

- Já traz layout flexbox, texto com as APIs nativas de cada sistema, atalhos,
  foco e desenho na GPU (Metal, DirectX 11, Vulkan via wgpu).
- Já foi provado com terminal: o terminal embutido do Zed é feito em GPUI.
- Já foi provado em produção nos três sistemas: o Zed e o Discord Phoenix
  (o cliente do Discord reescrito em Rust).
- Licença Apache-2.0, repositório próprio e publicado no crates.io.
- Há biblioteca de componentes (`gpui-component`) para as telas de preferências.

## Consequências

- **API instável:** o GPUI está antes da 1.0 e muda entre versões. Por isso a
  versão é fixada e atualizada de propósito, num commit só para isso.
- **Rust recente:** o GPUI acompanha o Rust stable mais novo e não garante
  suporte a versões antigas. O `rust-toolchain.toml` segue o stable.
- **Pouca documentação:** aprende-se lendo os exemplos do GPUI e o código do Zed.
  Cuidado: o terminal do Zed é GPL-3.0 (ver ARCHITECTURE.md, Referências).
- **Menos controle fino da renderização:** shaders próprios (efeitos visuais)
  e otimizações extremas de atlas de glifos são mais difíceis. Para medir no M2.
- **Seguro contra o risco:** `hideterm-core` e `hideterm-mux` não dependem do
  GPUI. Se ele deixar de servir, só o `hideterm-ui` precisa ser reescrito.
