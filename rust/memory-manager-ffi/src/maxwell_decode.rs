//! Rust implementation of the Maxwell opcode matcher, generated from the same
//! instruction list consumed by the C++ enum and legacy decoder.

include!(concat!(env!("OUT_DIR"), "/maxwell_patterns.rs"));

pub(super) fn decode(instruction: u64) -> Option<u32> {
    PATTERNS
        .iter()
        .find_map(|&(mask, value, opcode)| ((instruction & mask) == value).then_some(opcode))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEGACY_SOURCE: &str =
        include_str!("../../../src/shader_recompiler/frontend/maxwell/maxwell.inc");

    fn parse_legacy_encoding(line: &str) -> Option<(u64, u64)> {
        let line = line.trim();
        line.strip_prefix("INST(")?;
        let mut quoted = line.split('"');
        quoted.next()?;
        quoted.next()?;
        quoted.next()?;
        let encoding = quoted.next()?;

        let mut mask = 0_u64;
        let mut value = 0_u64;
        let mut bit = 63_u32;
        for symbol in encoding.chars() {
            match symbol {
                '0' => mask |= 1_u64 << bit,
                '1' => {
                    mask |= 1_u64 << bit;
                    value |= 1_u64 << bit;
                }
                '-' => {}
                ' ' | '\t' => continue,
                _ => return None,
            }
            bit = bit.checked_sub(1)?;
        }
        Some((mask, value))
    }

    fn legacy_decode(instruction: u64) -> Option<u32> {
        LEGACY_SOURCE
            .lines()
            .filter(|line| line.trim_start().starts_with("INST("))
            .enumerate()
            .find_map(|(index, line)| {
                let (mask, value) = parse_legacy_encoding(line)?;
                ((instruction & mask) == value).then_some(index as u32)
            })
    }

    #[test]
    fn generated_decoder_matches_legacy_table_for_each_encoding() {
        for line in LEGACY_SOURCE
            .lines()
            .filter(|line| line.trim_start().starts_with("INST("))
        {
            let (mask, value) = parse_legacy_encoding(line).expect("valid Maxwell encoding");
            assert_eq!(decode(value), legacy_decode(value), "encoding: {line}");
            assert_eq!(
                decode(value | (!mask & 0xA5A5_A5A5_A5A5_A5A5)),
                legacy_decode(value | (!mask & 0xA5A5_A5A5_A5A5_A5A5)),
                "encoding: {line}"
            );
        }
    }

    #[test]
    fn generated_decoder_matches_legacy_table_for_deterministic_words() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..50_000 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            assert_eq!(
                decode(state),
                legacy_decode(state),
                "instruction: {state:#018x}"
            );
        }
    }

    #[test]
    fn every_table_entry_has_a_stable_sequential_opcode_index() {
        let count = LEGACY_SOURCE
            .lines()
            .filter(|line| line.trim_start().starts_with("INST("))
            .count();
        assert_eq!(PATTERNS.len(), count);
        for (index, pattern) in PATTERNS.iter().enumerate() {
            assert_eq!(pattern.2 as usize, index);
        }
    }
}
