# Build and migration diagnostics

This file is the durable troubleshooting log for the Windows x64 Rust migration. For every failure, keep the observed message, root cause, correction, validation evidence, and remaining uncertainty. Do not mark a problem fully resolved until the relevant build/test completes.

## 2026-12-22 — CMake generation could not find audio output source

**Observed:** GitHub Actions run [`51227166699`](https://github.com/wentydeb/eden-rust/actions/runs/51227166699) failed during CMake generation at `src/audio_core/CMakeLists.txt:7`: `Cannot find source file: out/audio_out.cpp`. The step had completed CMake configuration but never began compiling Eden.

**Root cause found:** The local working tree had four required audio output files under `src/audio_core/out/`, but the broad `.gitignore` rule `out/` hid the directory. They were not in the tracked upstream snapshot at `8bc56280e7287cc887479d5a2821858e279c67d8`; the [GitLab repository-file API query for audio_out.cpp at that commit](https://git.eden-emu.dev/api/v4/projects/eden-emu%2Feden/repository/files/src%2Faudio_core%2Fout%2Faudio_out.cpp?ref=8bc56280e7287cc887479d5a2821858e279c67d8) returned HTTP 404. However, `audio_core/CMakeLists.txt` lists those files and HLE includes their API.

**Correction attempted:** Commit [`b78ab7a`](https://github.com/wentydeb/eden-rust/commit/b78ab7ab95562be9874d024cc430ba116f06e159) added the four local source/header files and narrow `.gitignore` exceptions for `src/audio_core/out/*.cpp` and `*.h`.

**Validation:** Follow-up Windows baseline run [`51228503750`](https://github.com/wentydeb/eden-rust/actions/runs/51228503750) passed CMake configuration and entered `Build Eden Windows x64` as of 2026-12-22 23:36 BRT. The full build and executable check were still running; this is a partial resolution until that workflow completes. Because the restored files were absent from the upstream tracked snapshot, compile and behavior validity remain subject to the Windows build.

## 2026-12-22 — RangeMap Rust parity tests exposed a boundary-transition mismatch

**Observed:** The first local `eden-range-map` test run failed `preserves_half_open_endpoints_and_merges_adjacent_equal_ranges` (actual contiguous size 10, expected 20) and `reproduces_upstream_range_map_fixture` (actual size 0, expected 1500).

**Root cause:** The first Rust implementation computed `must_add_start` from the value at the start address. Eden's `GetFirstValueWithin` uses `lower_bound` and then decrements the iterator, so at an exact boundary it observes the value immediately before that boundary. Using the current value could retain/remove the wrong transition when adjacent intervals shared values.

**Correction:** Compute the value preceding the start boundary with `boundaries.range(..start).next_back()`, falling back to the null value. Keep the value at the end boundary inclusive to preserve the C++ `GetLastValueWithin` behavior.

**Validation:** After the correction, all four RangeMap tests passed, including the upstream sequence from `src/tests/common/range_map.cpp`; the complete workspace passed Clippy, all 29 unit tests, release build, formatting, `git diff --check`, and `cargo check --target x86_64-pc-windows-msvc`. These RangeMap changes are currently local and will be published at a stable checkpoint.

## 2026-12-22 — Rust CI checks already completed

Rust CI run [`51228486379`](https://github.com/wentydeb/eden-rust/actions/runs/51228486379) passed for the two-crate workspace at commit `b78ab7a`. Run [`51228937223`](https://github.com/wentydeb/eden-rust/actions/runs/51228937223) passed format, Clippy, Windows x64 tests, and release build for the three-crate workspace at commit `0a8f29f` (including `eden-bit-util`). The local RangeMap crate is not in either public run yet.

## Notes for future troubleshooting

- Keep the target Windows x64/MSVC ABI; Linux-host `cargo check --target x86_64-pc-windows-msvc` checks Rust code but is not a substitute for GitHub Windows link/build validation.
- Current public commits are incremental utilities only. The C++ emulator is not yet integrated with or replaced by Rust.
- Update this file whenever a new failure is diagnosed or a run proves a prior workaround effective; distinguish partial fixes from complete resolutions.
