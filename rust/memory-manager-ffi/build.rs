use std::{env, fs, path::PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let maxwell_inc = manifest_dir.join("../../src/shader_recompiler/frontend/maxwell/maxwell.inc");
    println!("cargo:rerun-if-changed={}", maxwell_inc.display());

    let source = fs::read_to_string(&maxwell_inc)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", maxwell_inc.display()));
    let mut patterns = Vec::new();

    for (line_index, line) in source.lines().enumerate() {
        let line = line.trim();
        let Some(instruction) = line.strip_prefix("INST(") else {
            continue;
        };
        let comma = instruction.find(',').unwrap_or_else(|| {
            panic!(
                "malformed INST at {}:{}",
                maxwell_inc.display(),
                line_index + 1
            )
        });
        let name = instruction[..comma].trim();
        let mut quoted = line.split('"');
        let _prefix = quoted.next();
        let _display_name = quoted
            .next()
            .unwrap_or_else(|| panic!("missing display name for {name}"));
        let _separator = quoted.next();
        let encoding = quoted
            .next()
            .unwrap_or_else(|| panic!("missing encoding for {name}"));

        let mut mask = 0_u64;
        let mut value = 0_u64;
        let mut bit = 63_u32;
        let mut bit_count = 0;
        for symbol in encoding.chars() {
            match symbol {
                '0' => mask |= 1_u64 << bit,
                '1' => {
                    mask |= 1_u64 << bit;
                    value |= 1_u64 << bit;
                }
                '-' => {}
                ' ' | '\t' => continue,
                other => panic!("unexpected encoding symbol {other:?} for {name}"),
            }
            bit = bit
                .checked_sub(1)
                .unwrap_or_else(|| panic!("too many encoding bits for {name}"));
            bit_count += 1;
        }
        assert_eq!(bit_count, 16, "expected 16 encoding bits for {name}");
        patterns.push((mask, value, patterns.len() as u32));
    }

    assert!(!patterns.is_empty(), "no Maxwell instructions were parsed");
    let mut generated =
        String::from("// Generated from src/shader_recompiler/frontend/maxwell/maxwell.inc.\n");
    generated.push_str("pub(super) const PATTERNS: &[(u64, u64, u32)] = &[\n");
    for (mask, value, opcode) in patterns {
        generated.push_str(&format!("    (0x{mask:016X}, 0x{value:016X}, {opcode}),\n"));
    }
    generated.push_str("];\n");

    let output =
        PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR")).join("maxwell_patterns.rs");
    fs::write(output, generated).expect("write generated Maxwell patterns");
}
