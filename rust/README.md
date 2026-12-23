# Eden Rust workspace

This directory contains an incremental Rust migration workspace. The first crate ports the standalone hexadecimal conversion helpers from `src/common/hex_util.ixx` and `src/common/hex_util.cpp`.

The requested target is Windows x64 with the MSVC toolchain. The existing emulator remains a C++/CMake application. This workspace is not a complete Rust conversion, does not replace the C++ implementation, and is not yet integrated into the emulator's runtime. The first milestone validates the Rust toolchain, establishes tests, and adds a Windows GitHub Actions check before any caller is migrated.

Run the checks from the repository root on Windows with the Rust MSVC toolchain:

```powershell
cargo fmt --manifest-path rust/Cargo.toml --all -- --check
cargo clippy --manifest-path rust/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --manifest-path rust/Cargo.toml --workspace --target x86_64-pc-windows-msvc
cargo build --manifest-path rust/Cargo.toml --workspace --release --target x86_64-pc-windows-msvc
```

The port validates malformed and odd-length strings instead of inheriting the original C++ helper's unchecked conversions. Valid even-length hexadecimal input retains the original big-endian and little-endian byte ordering. Before replacing any C++ caller, compare its input assumptions and behavior with this crate's checked API.
