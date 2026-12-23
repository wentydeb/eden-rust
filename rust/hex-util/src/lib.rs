// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-FileCopyrightText: 2013 Dolphin Emulator Project
// SPDX-FileCopyrightText: 2014 Citra Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Derived from Eden's common hexadecimal conversion helpers. The upstream
// helpers also preserve the legacy Dolphin/Citra GPL-2.0-or-later notices.

use std::fmt;

/// Byte order used when decoding a hexadecimal string.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ByteOrder {
    /// Keep the byte pairs in the order in which they appear.
    BigEndian,
    /// Reverse the decoded byte pairs.
    LittleEndian,
}

/// Letter case used when encoding bytes as hexadecimal text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HexCase {
    Upper,
    Lower,
}

/// Errors returned by the checked hexadecimal conversion functions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HexError {
    OddLength { actual: usize },
    InvalidLength { expected: usize, actual: usize },
    InvalidDigit { index: usize, byte: u8 },
}

impl fmt::Display for HexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OddLength { actual } => {
                write!(f, "hexadecimal input has odd length ({actual} bytes)")
            }
            Self::InvalidLength { expected, actual } => {
                write!(
                    f,
                    "expected {expected} hexadecimal characters, got {actual}"
                )
            }
            Self::InvalidDigit { index, byte } => {
                write!(f, "invalid hexadecimal byte 0x{byte:02x} at index {index}")
            }
        }
    }
}

impl std::error::Error for HexError {}

/// Decode an even-length hexadecimal string into bytes.
///
/// Valid ASCII hex digits match Eden's existing helper. Unlike that unchecked
/// C++ helper, this function rejects invalid digits and odd-length input.
pub fn decode_hex(input: &str, order: ByteOrder) -> Result<Vec<u8>, HexError> {
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err(HexError::OddLength {
            actual: bytes.len(),
        });
    }

    decode_hex_bytes(bytes, order)
}

fn decode_hex_bytes(bytes: &[u8], order: ByteOrder) -> Result<Vec<u8>, HexError> {
    let mut decoded = Vec::with_capacity(bytes.len() / 2);
    for index in (0..bytes.len()).step_by(2) {
        let high = decode_nibble(bytes[index], index)?;
        let low = decode_nibble(bytes[index + 1], index + 1)?;
        decoded.push((high << 4) | low);
    }

    if order == ByteOrder::LittleEndian {
        decoded.reverse();
    }

    Ok(decoded)
}

/// Decode `N` bytes from the beginning of a hexadecimal string.
///
/// The input must contain at least `2 * N` ASCII hexadecimal characters.
/// Trailing characters are ignored, matching Eden's `HexStringToArray` helper.
pub fn decode_hex_array<const N: usize>(
    input: &str,
    order: ByteOrder,
) -> Result<[u8; N], HexError> {
    let expected = N.saturating_mul(2);
    if input.len() < expected {
        return Err(HexError::InvalidLength {
            expected,
            actual: input.len(),
        });
    }

    let decoded = decode_hex_bytes(&input.as_bytes()[..expected], order)?;
    let mut output = [0; N];
    output.copy_from_slice(&decoded);
    Ok(output)
}

/// Encode bytes as two hexadecimal characters per byte.
pub fn encode_hex(input: &[u8], letter_case: HexCase) -> String {
    let digits = match letter_case {
        HexCase::Upper => b"0123456789ABCDEF",
        HexCase::Lower => b"0123456789abcdef",
    };
    let mut output = String::with_capacity(input.len().saturating_mul(2));

    for &byte in input {
        output.push(digits[(byte >> 4) as usize] as char);
        output.push(digits[(byte & 0x0f) as usize] as char);
    }

    output
}

fn decode_nibble(byte: u8, index: usize) -> Result<u8, HexError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(HexError::InvalidDigit { index, byte }),
    }
}

#[cfg(test)]
mod tests {
    use super::{ByteOrder, HexCase, HexError, decode_hex, decode_hex_array, encode_hex};

    #[test]
    fn decodes_big_endian_bytes_and_mixed_case() {
        assert_eq!(
            decode_hex("0123aBcD", ByteOrder::BigEndian),
            Ok(vec![0x01, 0x23, 0xab, 0xcd])
        );
    }

    #[test]
    fn decodes_little_endian_by_reversing_byte_pairs() {
        assert_eq!(
            decode_hex("0123aBcD", ByteOrder::LittleEndian),
            Ok(vec![0xcd, 0xab, 0x23, 0x01])
        );
    }

    #[test]
    fn encodes_both_cases_and_preserves_zero_padding() {
        let input = [0x00, 0x0a, 0xf0, 0xff];
        assert_eq!(encode_hex(&input, HexCase::Upper), "000AF0FF");
        assert_eq!(encode_hex(&input, HexCase::Lower), "000af0ff");
    }

    #[test]
    fn round_trips_all_byte_values() {
        let input: Vec<u8> = (u8::MIN..=u8::MAX).collect();
        let encoded = encode_hex(&input, HexCase::Upper);
        assert_eq!(decode_hex(&encoded, ByteOrder::BigEndian), Ok(input));
    }

    #[test]
    fn decodes_fixed_arrays_and_rejects_short_inputs() {
        assert_eq!(
            decode_hex_array::<2>("00fF", ByteOrder::BigEndian),
            Ok([0x00, 0xff])
        );
        assert_eq!(
            decode_hex_array::<2>("00", ByteOrder::BigEndian),
            Err(HexError::InvalidLength {
                expected: 4,
                actual: 2
            })
        );
    }

    #[test]
    fn fixed_arrays_decode_only_the_requested_prefix_like_upstream() {
        assert_eq!(
            decode_hex_array::<2>("0123zz", ByteOrder::BigEndian),
            Ok([0x01, 0x23])
        );
        assert_eq!(
            decode_hex_array::<2>("0123ffff", ByteOrder::LittleEndian),
            Ok([0x23, 0x01])
        );
    }

    #[test]
    fn rejects_odd_length_input() {
        assert_eq!(
            decode_hex("abc", ByteOrder::BigEndian),
            Err(HexError::OddLength { actual: 3 })
        );
    }

    #[test]
    fn rejects_invalid_digits_with_byte_index() {
        assert_eq!(
            decode_hex("0g", ByteOrder::BigEndian),
            Err(HexError::InvalidDigit {
                index: 1,
                byte: b'g'
            })
        );
    }

    #[test]
    fn handles_empty_input() {
        assert_eq!(decode_hex("", ByteOrder::LittleEndian), Ok(Vec::new()));
        assert_eq!(encode_hex(&[], HexCase::Lower), "");
        assert_eq!(decode_hex_array::<0>("", ByteOrder::BigEndian), Ok([]));
    }
}
