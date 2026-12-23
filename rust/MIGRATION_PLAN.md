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

O workspace contém quatro crates isolados: `rust/hex-util` (conversões hexadecimais verificadas, com prefix semantics compatível no helper de arrays), `rust/bitfield` (máscaras, extração/inserção signed e unsigned, e load/store LE/BE), `rust/bit-util` (tamanho de tipo, MSB, log2, potência de dois e leitura de bits) e `rust/range-map` (mapa de intervalos half-open para endereços GPU `u64`). Os 29 testes Rust incluem os fixtures C++ de bitfield e RangeMap, mais casos de limite/exaustivos em `u8`; formatação, Clippy, testes, build release e `cargo check` para Windows x64/MSVC passam localmente. Os portes rejeitam inputs sem resultado definido pelo C++ em vez de preservar underflow, shift inválido ou range invertido. Nenhum crate ainda substitui chamadores C++ nem participa do binário principal.

O workflow `.github/workflows/rust-ci.yml` executa formatação, Clippy, testes e release build em `windows-latest`, com `x86_64-pc-windows-msvc`; o run `51228937223` no commit `0a8f29f` passou para os três crates então existentes. O novo RangeMap está sendo mantido localmente até completar o lote. O workflow `.github/workflows/windows-baseline.yml` fixa LLVM 23.1.7 e CMake 4.5.0 por SHA-256 e instala Vulkan SDK. A primeira execução manual `51227166699` falhou na geração CMake: quatro fontes `src/audio_core/out/` necessários não estavam no checkout limpo. O commit `b78ab7a` adicionou a cópia local desses fontes e exceções específicas de `.gitignore`. A nova execução `51228503750` concluiu a configuração e começou `Build Eden Windows x64`; essa compilação ainda está em andamento, sem executável confirmado. A CI Rust valida somente o workspace Cargo.

## Sequência recomendada

1. **Base Windows e paridade:** validar a execução do workflow CMake baseline para Windows/MSVC ABI; corrigir bloqueios de toolchain e dependências até a referência completa compilar.
2. **Utilitários puros:** hexadecimal, bitfields, operações de bits e mapa de intervalos têm crates iniciais, ainda sem integração; prosseguir com UUID e estruturas sem dependências de plataforma. Criar testes diferenciais executados contra o baseline antes de trocar chamadas.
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

Opcionais não instalados: `cargo-geiger`, `cargo-nextest`, Miri, `cargo-fuzz`, `cargo-mutants`, `cargo-llvm-cov` e `cargo-criterion`/Criterion. Os dois crates atuais somam 16 testes unitários e não têm dependências externas, harness de fuzzing, mutantes-alvo ou benchmarks definidos; `cargo test` padrão cobre os vetores atuais. Miri também requer toolchain nightly, enquanto o alvo estável/MSVC é a validação ativa. Reavaliar cada ferramenta quando surgirem crates de maior risco, testes diferenciais, cobertura ou metas de desempenho; essa ausência limita as análises especializadas, não os checks já executados.

Nenhuma dessas verificações valida o executável original C++/CMake: a CI vigente cobre somente o workspace Rust. Também não foram instaladas ferramentas opcionais de profiling/ASan/UBSan ou bindgen/cbindgen para Windows; serão escolhidas quando a etapa de FFI, perfilamento ou testes de memória estiver arquitetada e suportada pelo ambiente-alvo.


## Diagnóstico e correção do baseline CMake

A execução Windows `51227166699` completou a instalação/verificação de Visual Studio x64, CMake 4.5.0, Clang 23.1.7 e Vulkan SDK; a configuração identificou Qt e Vulkan e terminou a fase “Configuring done”. A geração falhou ao resolver `src/audio_core/out/audio_out.cpp` em `src/audio_core/CMakeLists.txt:7`, sem iniciar a compilação. O workspace local continha quatro fontes ignorados (`audio_out.cpp`, `audio_out.h`, `audio_out_system.cpp`, `audio_out_system.h`), mas a API pública do GitLab para o commit `8bc56280e7287cc887479d5a2821858e279c67d8` retornou 404 para o primeiro arquivo, confirmando que eles não fazem parte do snapshot upstream rastreado; ao mesmo tempo, CMake e HLE fazem referência a essas APIs. A branch inclui agora a cópia local desses fontes e exceções específicas de `.gitignore`; a compilação Windows precisa validar essa restauração antes que ela seja tratada como correta.

Referência do arquivo ausente no snapshot consultado: [API GitLab de `audio_out.cpp` no commit upstream](https://git.eden-emu.dev/api/v4/projects/eden-emu%2Feden/repository/files/src%2Faudio_core%2Fout%2Faudio_out.cpp?ref=8bc56280e7287cc887479d5a2821858e279c67d8) (retornou HTTP 404 em 22/12/2026).

## Fontes verificadas para a toolchain Windows

- O inventário oficial da imagem `windows-2025` do GitHub Actions foi consultado para identificar ferramentas pré-instaladas (incluindo CMake 3.31.6, Ninja 1.13.2 e LLVM 20.1.8): [Windows 2025 runner image readme](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md). O workflow instala versões próprias, pois a configuração do projeto exige versões posteriores.
- O instalador LLVM/Clang 23.1.7 Windows x64 foi obtido da [release oficial LLVM 23.1.7](https://github.com/llvm/llvm-project/releases/tag/llvmorg-23.1.7) e é validado com SHA-256 `cd0b22824b56c238f1049d87d62e849469b1cc8e8101b594e1d96d66d12ddbac`.
- O instalador CMake 4.5.0 foi obtido da [release oficial CMake 4.5.0](https://github.com/Kitware/CMake/releases/tag/v4.5.0) e é validado com SHA-256 `8e450caad4ce6bfb0f30206cac64bc611deee0d6848f4bf0ef30f51ff3606e25`.
- O workflow fixa `ilammy/msvc-dev-cmd` no commit `0b201ec74fa43914dc39ae48a89fd1d8cb592756` e `actions/checkout` no commit `d23441a48e516b6c34aea4fa41551a30e30af803`; a primeira execução registrou aviso de depreciação do Node 20 da action MSVC, sem relação com a falha de CMake.
