// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2014 Tony Wasserka
// SPDX-FileCopyrightText: 2014 Dolphin Emulator Project
// SPDX-License-Identifier: BSD-3-Clause AND GPL-2.0-or-later
//
// Rust adaptation of Eden's common.bit:field semantics. The upstream C++
// implementation and its legacy notices remain in the source snapshot.

use std::fmt;

/// Byte order used when loading or storing a bitfield's raw integer word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ByteOrder {
    LittleEndian,
    BigEndian,
}

/// Errors returned when a bitfield or raw-word width is invalid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BitFieldError {
    InvalidStorageWidth {
        actual: u32,
    },
    InvalidField {
        position: u32,
        width: u32,
        storage_bits: u32,
    },
    InvalidByteWidth {
        actual: usize,
    },
}

impl fmt::Display for BitFieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidStorageWidth { actual } => {
                write!(
                    f,
                    "storage width must be between 1 and 64 bits, got {actual}"
                )
            }
            Self::InvalidField {
                position,
                width,
                storage_bits,
            } => write!(
                f,
                "bitfield at position {position} with width {width} does not fit in {storage_bits} bits"
            ),
            Self::InvalidByteWidth { actual } => {
                write!(
                    f,
                    "raw word must contain between 1 and 8 bytes, got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for BitFieldError {}

/// A compile-time bitfield layout: `POSITION` is measured from the least
/// significant bit and `WIDTH` is the number of bits in the field.
///
/// Like Eden's `BitField<Position, Bits, T>`, operations mask values on format
/// and sign-extend signed reads. The caller supplies the storage width so one
/// layout can be checked against u8, u16, u32, or u64 words.
pub struct BitField<const POSITION: u32, const WIDTH: u32>;

impl<const POSITION: u32, const WIDTH: u32> BitField<POSITION, WIDTH> {
    /// Return the mask for this field, rejecting layouts outside the raw word.
    pub fn mask(storage_bits: u32) -> Result<u64, BitFieldError> {
        validate_storage_width(storage_bits)?;
        if WIDTH == 0
            || WIDTH > storage_bits
            || POSITION >= storage_bits
            || WIDTH > storage_bits - POSITION
        {
            return Err(BitFieldError::InvalidField {
                position: POSITION,
                width: WIDTH,
                storage_bits,
            });
        }

        let value_mask = if WIDTH == 64 {
            u64::MAX
        } else {
            (1_u64 << WIDTH) - 1
        };
        Ok(value_mask << POSITION)
    }

    /// Format an unsigned value into this field, truncating excess high bits.
    pub fn format_unsigned(value: u64, storage_bits: u32) -> Result<u64, BitFieldError> {
        Ok((value << POSITION) & Self::mask(storage_bits)?)
    }

    /// Format a signed two's-complement value into this field.
    pub fn format_signed(value: i64, storage_bits: u32) -> Result<u64, BitFieldError> {
        Self::format_unsigned(value as u64, storage_bits)
    }

    /// Extract the field as a zero-extended unsigned value.
    pub fn extract_unsigned(raw: u64, storage_bits: u32) -> Result<u64, BitFieldError> {
        Ok((raw & Self::mask(storage_bits)?) >> POSITION)
    }

    /// Extract the field and sign-extend its two's-complement representation.
    pub fn extract_signed(raw: u64, storage_bits: u32) -> Result<i64, BitFieldError> {
        let value = Self::extract_unsigned(raw, storage_bits)?;
        if WIDTH == 64 {
            return Ok(value as i64);
        }
        let sign_bit = 1_u64 << (WIDTH - 1);
        if value & sign_bit == 0 {
            Ok(value as i64)
        } else {
            Ok((value | (u64::MAX << WIDTH)) as i64)
        }
    }

    /// Replace this field in `raw`, preserving all other bits of the word.
    pub fn insert_unsigned(raw: u64, value: u64, storage_bits: u32) -> Result<u64, BitFieldError> {
        let mask = Self::mask(storage_bits)?;
        let word_mask = storage_mask(storage_bits)?;
        Ok(((raw & word_mask) & !mask) | Self::format_unsigned(value, storage_bits)?)
    }

    /// Replace this field with a signed two's-complement value.
    pub fn insert_signed(raw: u64, value: i64, storage_bits: u32) -> Result<u64, BitFieldError> {
        Self::insert_unsigned(raw, value as u64, storage_bits)
    }
}

/// Load a 1–8 byte unsigned word using an explicit byte order.
pub fn load_word(bytes: &[u8], order: ByteOrder) -> Result<u64, BitFieldError> {
    validate_byte_width(bytes.len())?;
    let value = match order {
        ByteOrder::LittleEndian => bytes.iter().enumerate().fold(0_u64, |word, (index, byte)| {
            word | (u64::from(*byte) << (index * 8))
        }),
        ByteOrder::BigEndian => bytes
            .iter()
            .fold(0_u64, |word, byte| (word << 8) | u64::from(*byte)),
    };
    Ok(value)
}

/// Store the low `byte_width` bytes of a word using an explicit byte order.
pub fn store_word(
    value: u64,
    byte_width: usize,
    order: ByteOrder,
) -> Result<Vec<u8>, BitFieldError> {
    validate_byte_width(byte_width)?;
    let bytes: Vec<u8> = (0..byte_width)
        .map(|index| (value >> (index * 8)) as u8)
        .collect();
    match order {
        ByteOrder::LittleEndian => Ok(bytes),
        ByteOrder::BigEndian => Ok(bytes.into_iter().rev().collect()),
    }
}

fn validate_storage_width(storage_bits: u32) -> Result<(), BitFieldError> {
    if !(1..=64).contains(&storage_bits) {
        return Err(BitFieldError::InvalidStorageWidth {
            actual: storage_bits,
        });
    }
    Ok(())
}

fn storage_mask(storage_bits: u32) -> Result<u64, BitFieldError> {
    validate_storage_width(storage_bits)?;
    Ok(if storage_bits == 64 {
        u64::MAX
    } else {
        (1_u64 << storage_bits) - 1
    })
}

fn validate_byte_width(byte_width: usize) -> Result<(), BitFieldError> {
    if !(1..=8).contains(&byte_width) {
        return Err(BitFieldError::InvalidByteWidth { actual: byte_width });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{BitField, BitFieldError, ByteOrder, load_word, store_word};

    type FieldA = BitField<0, 6>;
    type FieldB = BitField<6, 4>;
    type FieldC = BitField<10, 8>;
    type FieldD = BitField<18, 14>;

    const RAW_BYTES: [u8; 4] = [0b0110_1100, 0b1111_0110, 0b1011_1010, 0b1110_1100];

    #[test]
    fn matches_upstream_little_endian_bitfield_fixture() {
        let raw = load_word(&RAW_BYTES, ByteOrder::LittleEndian).unwrap();
        assert_eq!(raw, 0xecba_f66c);
        assert_eq!(FieldA::extract_unsigned(raw, 32), Ok(0b101100));
        assert_eq!(FieldB::extract_signed(raw, 32), Ok(-7));
        assert_eq!(FieldC::extract_unsigned(raw, 32), Ok(0b10111101));
        assert_eq!(FieldD::extract_unsigned(raw, 32), Ok(0b11101100101110));
    }

    #[test]
    fn matches_upstream_big_endian_bitfield_fixture() {
        let raw = load_word(&RAW_BYTES, ByteOrder::BigEndian).unwrap();
        assert_eq!(raw, 0x6cf6_baec);
        assert_eq!(FieldA::extract_unsigned(raw, 32), Ok(0b101100));
        assert_eq!(FieldB::extract_signed(raw, 32), Ok(-5));
        assert_eq!(FieldC::extract_unsigned(raw, 32), Ok(0b10101110));
        assert_eq!(FieldD::extract_unsigned(raw, 32), Ok(0b01101100111101));
    }

    #[test]
    fn matches_upstream_little_endian_field_assignment() {
        let raw = load_word(&RAW_BYTES, ByteOrder::LittleEndian).unwrap();
        let raw = FieldA::insert_unsigned(raw, 0b000111, 32).unwrap();
        let raw = FieldB::insert_signed(raw, -1, 32).unwrap();
        let raw = FieldC::insert_unsigned(raw, 0b00001111, 32).unwrap();
        let raw = FieldD::insert_unsigned(raw, 0b01010101010101, 32).unwrap();
        assert_eq!(raw, 0x5554_3fc7);
        assert_eq!(
            store_word(raw, 4, ByteOrder::LittleEndian),
            Ok(vec![0b11000111, 0b00111111, 0b01010100, 0b01010101])
        );
    }

    #[test]
    fn matches_upstream_big_endian_field_assignment() {
        let raw = load_word(&RAW_BYTES, ByteOrder::BigEndian).unwrap();
        let raw = FieldA::insert_unsigned(raw, 0b000111, 32).unwrap();
        let raw = FieldB::insert_signed(raw, -1, 32).unwrap();
        let raw = FieldC::insert_unsigned(raw, 0b00001111, 32).unwrap();
        let raw = FieldD::insert_unsigned(raw, 0b01010101010101, 32).unwrap();
        assert_eq!(raw, 0x5554_3fc7);
        assert_eq!(
            store_word(raw, 4, ByteOrder::BigEndian),
            Ok(vec![0b01010101, 0b01010100, 0b00111111, 0b11000111])
        );
    }

    #[test]
    fn formats_masks_and_truncates_field_values() {
        assert_eq!(FieldA::mask(32), Ok(0x3f));
        assert_eq!(FieldB::format_signed(-1, 32), Ok(0x3c0));
        assert_eq!(FieldA::format_unsigned(0xff, 32), Ok(0x3f));
    }

    #[test]
    fn handles_full_width_and_single_bit_fields() {
        assert_eq!(BitField::<0, 64>::mask(64), Ok(u64::MAX));
        assert_eq!(BitField::<0, 64>::extract_signed(u64::MAX, 64), Ok(-1));
        assert_eq!(BitField::<7, 1>::extract_unsigned(0x80, 8), Ok(1));
        assert_eq!(BitField::<7, 1>::extract_signed(0x80, 8), Ok(-1));
    }

    #[test]
    fn rejects_invalid_layouts_and_word_sizes() {
        assert_eq!(
            BitField::<0, 0>::mask(32),
            Err(BitFieldError::InvalidField {
                position: 0,
                width: 0,
                storage_bits: 32
            })
        );
        assert_eq!(
            BitField::<31, 2>::mask(32),
            Err(BitFieldError::InvalidField {
                position: 31,
                width: 2,
                storage_bits: 32
            })
        );
        assert_eq!(
            FieldA::mask(0),
            Err(BitFieldError::InvalidStorageWidth { actual: 0 })
        );
        assert_eq!(
            load_word(&[], ByteOrder::LittleEndian),
            Err(BitFieldError::InvalidByteWidth { actual: 0 })
        );
        assert_eq!(
            store_word(0, 9, ByteOrder::BigEndian),
            Err(BitFieldError::InvalidByteWidth { actual: 9 })
        );
    }
}
