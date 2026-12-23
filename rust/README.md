# Eden Rust workspace

This directory contains the incremental Rust migration workspace. `eden-hex-util` ports hexadecimal conversions from `src/common/hex_util.ixx` and `src/common/hex_util.cpp`; `eden-bitfield` ports field extraction/insertion and LE/BE word loads/stores; `eden-bit-util` ports bit-size, most-significant-bit, floor/ceiling log2, next-power-of-two, and bit-index helpers from `src/common/bit/bit_util.ixx`; `eden-range-map` models the `u64` GPU-address range map from `src/common/range/range_map.ixx`.

The requested target is Windows x64 with the MSVC toolchain. The emulator remains a C++/CMake application. These crates are not a complete Rust conversion, do not replace the C++ implementations, and are not integrated into the emulator runtime. They currently contain 29 unit tests; no emulator caller or runtime module has yet been migrated. The bit utilities reject zero inputs and unrepresentable powers of two instead of relying on C++ underflow or out-of-range shift behavior. RangeMap reports reversed ranges instead of entering undefined iterator behavior.

Run the checks from the repository root on Windows with the Rust MSVC toolchain:

```powershell
cargo fmt --manifest-path rust/Cargo.toml --all -- --check
cargo clippy --manifest-path rust/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --manifest-path rust/Cargo.toml --workspace --target x86_64-pc-windows-msvc
cargo build --manifest-path rust/Cargo.toml --workspace --release --target x86_64-pc-windows-msvc
```

The hexadecimal crate validates malformed and odd-length strings rather than inheriting the original C++ helper's unchecked conversions. Valid even-length hexadecimal input retains the original big-endian and little-endian byte ordering. Before replacing any C++ caller, compare its input assumptions and behavior with the checked API. Bitfield behavior is tested against vectors in `src/tests/common/bit_field.cpp`; RangeMap's main fixture mirrors `src/tests/common/range_map.cpp`; bit utilities use boundary and exhaustive `u8` tests.
