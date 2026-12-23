# Plano de migração incremental para Rust — Windows x64

## Escopo solicitado

O produto-alvo deste derivado será Windows x64 com a toolchain MSVC. Linux, macOS, Android, FreeBSD e outras plataformas não fazem parte do alvo de entrega solicitado. Os arquivos e atribuições originais dessas plataformas permanecem na cópia do upstream enquanto não forem removidos por uma decisão de escopo/licença; a migração ativa deve priorizar o executável e as dependências necessárias no Windows.

## Estado da base analisada

A revisão foi feita sobre o snapshot upstream `8bc5628` (`Update translations from Transifex for Dec 21`, 21 de dezembro de 2026). O checkout continha 4.688 arquivos rastreados e aproximadamente 62 MB de conteúdo versionado. A contagem incluiu 1.576 arquivos `.cpp`, 1.444 `.h` e 245 `.kt`; extensões de shader, XML, CMake, assets, documentação e scripts também fazem parte do projeto.

O projeto atual é uma aplicação C++ baseada em CMake. O README upstream identifica um frontend Android em Kotlin, que fica fora do alvo Windows-only. A árvore contém emulação de CPU e serviços do sistema, renderizadores OpenGL/Vulkan, compilador de shaders, áudio, rede, entrada, frontends Qt/Android, recursos, traduções e ferramentas.

Áreas grandes identificadas no código:

- `src/core/hle`: 1.043 arquivos rastreados no primeiro nível de classificação da contagem.
- `src/dynarmic`: 391 arquivos de implementação/teste C++.
- `src/video_core`: vários renderizadores, caches e infraestrutura de Vulkan.
- `src/shader_recompiler`: frontends, IR, otimizações e backends.
- `src/yuzu`: frontend desktop e integração do aplicativo.
- `src/android`: frontend Kotlin, fora do alvo desta migração.

O guia de build atual usa CMake e Ninja. A configuração padrão do CMake requer Qt 6.6 para o frontend e integra dependências nativas de renderização, áudio, compilação e sistema. A entrega Windows do upstream usa MSVC e requer o ambiente de build Windows, Windows SDK e as dependências documentadas pelo projeto. Instalar Rust não substitui essas dependências nem produz, por si só, o aplicativo Eden.

## Incremento implementado

`rust/hex-util` é o primeiro crate Rust isolado. Ele reproduz a ordem de bytes do utilitário hexadecimal original para entradas válidas e converte erros de entrada em `Result`. Ainda não substitui os chamadores C++ nem participa do binário principal.

O workflow `.github/workflows/rust-ci.yml` executa formatação, Clippy, testes e release build em `windows-latest`, com `x86_64-pc-windows-msvc`. Essa CI valida apenas o workspace Rust. O build CMake do emulador completo continua sendo outro pipeline, ainda não configurado neste derivado.

## Sequência recomendada

1. **Base Windows e paridade:** manter uma referência compilável do upstream para Windows/MSVC; catalogar APIs, testes, licenças e dependências; criar CI separada para CMake e Rust.
2. **Utilitários puros:** portar hexadecimal, bits, intervalos, UUID e estruturas sem dependências de plataforma. Criar vetores de compatibilidade e testes diferenciais antes de trocar chamadas.
3. **Bibliotecas comuns:** migrar tipos, hashing, containers, serialização, filesystem e sincronização em crates pequenos. Introduzir wrappers C ABI enquanto módulos C++ ainda dependem desses serviços.
4. **Núcleo de emulação:** migrar carregadores, formatos de arquivo, temporização, memória e crypto com testes de regressão. Manter integração mista C++/Rust até os consumidores também mudarem.
5. **CPU e recompilação:** avaliar Dynarmic, decoder e JIT separadamente. Medir compatibilidade e desempenho no alvo Windows x64; não remover o caminho original antes de equivalência comprovada.
6. **Serviços de sistema:** converter módulos HLE por famílias, com testes de mensagens, estados e APIs. Cada etapa deve manter a compilação híbrida em Windows/MSVC e comparar resultados com o upstream.
7. **GPU, shaders, áudio e entrada:** preservar resultados gráficos e temporização com testes determinísticos e referências licenciadas. Medir latência, sincronização e desempenho em hardware Windows suportado.
8. **Frontend e distribuição Windows:** substituir ou integrar a interface desktop Qt, implementar os fluxos de instalação e distribuição Windows e retirar componentes C++ somente quando o produto e seus instaladores estiverem cobertos por CI.
9. **Conclusão:** auditar símbolos e dependências restantes, APIs, testes, licenças, suporte Windows e build. Declarar conversão completa apenas depois de retirar os componentes originais relevantes e executar a validação integral.

## Critérios de conclusão por componente

- A API Rust e o comportamento de compatibilidade estão documentados.
- Casos normais, limites e entradas inválidas têm testes automatizados.
- Saídas foram comparadas com o C++ para vetores de referência.
- Os consumidores Windows migrados não dependem acidentalmente da implementação antiga.
- `cargo fmt`, Clippy, testes e builds MSVC passam; o build CMake permanece verde durante a transição.
- Alterações de desempenho são justificadas por benchmarks reproduzíveis no hardware Windows-alvo.
- Headers SPDX, avisos de terceiros, atribuições e obrigações GPL permanecem corretos.

## Limites e riscos

A maior parte do produto não é código isolado: componentes de CPU, Vulkan, shaders, interface nativa e HLE estão acoplados a C++, CMake e bibliotecas externas. Uma conversão total ainda exige várias etapas de engenharia e validação funcional no Windows. O crate inicial e sua GitHub Actions não demonstram que jogos ou o emulador completo compilam ou funcionam em Rust.

O upstream declara GPL-3.0-or-later e preserva atribuições GPL de código legado. Este derivado mantém os avisos existentes e o arquivo de licença do upstream. Cada módulo migrado precisa conservar seus créditos e avaliar os avisos SPDX e licenças dos componentes que usa.

## Auditoria das ferramentas Rust

Ambiente confirmado: Rust estável 1.100.1, com `rustfmt`, Clippy, Rust Analyzer e documentação Rust; os targets Windows x64 GNU e MSVC estão instalados. O host de trabalho é Ubuntu 24.04 ARM64, portanto o build Windows MSVC foi validado no runner Windows do GitHub Actions, não por linkagem MSVC local.

Ferramentas adicionais instaladas (`cargo install --list`): `cargo-audit` 0.23.0, `cargo-deny` 0.22.3, `cargo-machete` 0.10.1 e `cargo-outdated` 0.20.0. `cargo-machete` não encontrou dependências não utilizadas; `cargo-audit` examinou o lockfile atual sem relatar vulnerabilidades; `cargo-outdated` informou que as dependências estão atualizadas. O workspace atual não tem dependências externas de terceiros. `cargo-deny` está instalado, mas ainda não foi executado: falta uma política `deny.toml` definida para o projeto.

Opcionais não instalados: `cargo-geiger`, `cargo-nextest`, Miri, `cargo-fuzz`, `cargo-mutants`, `cargo-llvm-cov` e `cargo-criterion`/Criterion. Não foram instalados porque o primeiro crate tem apenas oito testes unitários simples, não há dependências externas, harness de fuzzing, mutantes-alvo ou benchmarks definidos; `cargo test` padrão já valida o crate. Miri também requer toolchain nightly, enquanto o alvo estável/MSVC é a validação ativa. Reavaliar cada ferramenta quando surgirem crates de maior risco, testes diferenciais, cobertura ou metas de desempenho; essa ausência limita as análises especializadas, não os checks já executados.

Nenhuma dessas verificações valida o executável original C++/CMake: a CI vigente cobre somente o workspace Rust. Também não foram instaladas ferramentas opcionais de profiling/ASan/UBSan ou bindgen/cbindgen para Windows; serão escolhidas quando a etapa de FFI, perfilamento ou testes de memória estiver arquitetada e suportada pelo ambiente-alvo.
