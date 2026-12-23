// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2014 Jannik Vogel
// SPDX-License-Identifier: CC0-1.0
// SPDX-FileCopyrightText: Copyright 2023 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Checked Rust adaptation of src/common/alignment.ixx.

use eden_bit_util::UnsignedInteger;
use std::fmt;

/// Errors for alignment operations where the C++ expression is undefined or
/// cannot be represented by the requested integer type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AlignmentError {
    ZeroAlignment,
    DivisionByZero,
    ZeroInput,
    ShiftOutOfRange { shift: u32, width: u32 },
    Overflow,
}

impl fmt::Display for AlignmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroAlignment => f.write_str("alignment must be non-zero"),
            Self::DivisionByZero => f.write_str("division denominator must be non-zero"),
            Self::ZeroInput => f.write_str("operation requires a non-zero value"),
            Self::ShiftOutOfRange { shift, width } => {
                write!(
                    f,
                    "alignment shift {shift} is outside the integer width {width}"
                )
            }
            Self::Overflow => f.write_str("result is not representable in the integer type"),
        }
    }
}

impl std::error::Error for AlignmentError {}

fn type_max<T: UnsignedInteger>() -> u128 {
    if T::BITS == u128::BITS {
        u128::MAX
    } else {
        (1_u128 << T::BITS) - 1
    }
}

fn checked_from_u128<T: UnsignedInteger>(value: u128) -> Result<T, AlignmentError> {
    if value > type_max::<T>() {
        return Err(AlignmentError::Overflow);
    }
    Ok(T::from_u128(value))
}

/// Round `value` up to a multiple of `alignment`.
///
/// Unlike the C++ template, zero alignment and results exceeding `T` are
/// reported instead of causing undefined behavior or truncation.
pub fn align_up<T: UnsignedInteger>(value: T, alignment: usize) -> Result<T, AlignmentError> {
    let alignment = alignment as u128;
    if alignment == 0 {
        return Err(AlignmentError::ZeroAlignment);
    }
    let value = value.to_u128();
    let remainder = value % alignment;
    if remainder == 0 {
        return Ok(T::from_u128(value));
    }
    let rounded = value
        .checked_add(alignment - remainder)
        .ok_or(AlignmentError::Overflow)?;
    checked_from_u128(rounded)
}

/// Round `value` up to an alignment of `2^align_log2`.
pub fn align_up_log2<T: UnsignedInteger>(value: T, align_log2: u32) -> Result<T, AlignmentError> {
    if align_log2 >= T::BITS {
        return Err(AlignmentError::ShiftOutOfRange {
            shift: align_log2,
            width: T::BITS,
        });
    }
    let mask = (1_u128 << align_log2) - 1;
    let value = value.to_u128();
    let rounded = value.checked_add(mask).ok_or(AlignmentError::Overflow)? & !mask;
    checked_from_u128(rounded)
}

/// Round `value` down to a multiple of `alignment`.
pub fn align_down<T: UnsignedInteger>(value: T, alignment: usize) -> Result<T, AlignmentError> {
    let alignment = alignment as u128;
    if alignment == 0 {
        return Err(AlignmentError::ZeroAlignment);
    }
    let value = value.to_u128();
    checked_from_u128(value - value % alignment)
}

/// Return whether the value is aligned to a four-byte word.
pub fn is_word_aligned<T: UnsignedInteger>(value: T) -> bool {
    value.to_u128() & 3 == 0
}

/// Apply Eden's bit-mask alignment test: `(value & (alignment - 1)) == 0`.
///
/// This deliberately preserves the C++ helper's mask semantics even when the
/// supplied alignment is not a power of two. Zero is rejected because the C++
/// subtraction would underflow before conversion to the value's type.
pub fn is_aligned<T: UnsignedInteger>(value: T, alignment: usize) -> Result<bool, AlignmentError> {
    if alignment == 0 {
        return Err(AlignmentError::ZeroAlignment);
    }
    let mask = ((alignment as u128) - 1) & type_max::<T>();
    Ok(value.to_u128() & mask == 0)
}

/// Compute the ceiling of `x / y` without overflowing the input type.
pub fn divide_up<T: UnsignedInteger>(x: T, y: T) -> Result<T, AlignmentError> {
    let x = x.to_u128();
    let y = y.to_u128();
    if y == 0 {
        return Err(AlignmentError::DivisionByZero);
    }
    let numerator = x.checked_add(y - 1).ok_or(AlignmentError::Overflow)?;
    let calculation_max = if T::BITS < i32::BITS {
        i32::MAX as u128
    } else {
        type_max::<T>()
    };
    if numerator > calculation_max {
        return Err(AlignmentError::Overflow);
    }
    checked_from_u128(numerator / y)
}

/// Return the least-significant set bit, or zero when `value` is zero.
pub fn least_significant_one_bit<T: UnsignedInteger>(value: T) -> T {
    let value = value.to_u128();
    let max = type_max::<T>();
    let negated = (!value).wrapping_add(1) & max;
    T::from_u128(value & negated)
}

/// Clear the least-significant set bit, matching Eden's unsigned arithmetic.
pub fn reset_least_significant_one_bit<T: UnsignedInteger>(value: T) -> T {
    let value = value.to_u128();
    let decremented = value.wrapping_sub(1) & type_max::<T>();
    T::from_u128(value & decremented)
}

/// Return whether `value` is a non-zero power of two.
pub fn is_power_of_two<T: UnsignedInteger>(value: T) -> bool {
    value.to_u128() != 0 && reset_least_significant_one_bit(value) == T::from_u128(0)
}

/// Return the greatest power of two not exceeding `value`.
pub fn floor_power_of_two<T: UnsignedInteger>(value: T) -> Result<T, AlignmentError> {
    let value_u128 = value.to_u128();
    if value_u128 == 0 {
        return Err(AlignmentError::ZeroInput);
    }
    let bit = T::BITS - 1 - value.leading_zeros();
    Ok(T::from_u128(1_u128 << bit))
}

#[cfg(test)]
mod tests {
    use super::{
        AlignmentError, align_down, align_up, align_up_log2, divide_up, floor_power_of_two,
        is_aligned, is_power_of_two, is_word_aligned, least_significant_one_bit,
        reset_least_significant_one_bit,
    };

    #[test]
    fn rounds_values_up_and_down_for_non_power_of_two_alignments() {
        assert_eq!(align_up(17_u32, 6).unwrap(), 18);
        assert_eq!(align_down(17_u32, 6).unwrap(), 12);
        assert_eq!(align_up(24_u32, 6).unwrap(), 24);
    }

    #[test]
    fn reports_zero_alignment_and_overflow() {
        assert_eq!(
            align_up(5_u8, 0).unwrap_err(),
            AlignmentError::ZeroAlignment
        );
        assert_eq!(align_up(250_u8, 16).unwrap_err(), AlignmentError::Overflow);
        assert_eq!(
            align_down(5_u16, 0).unwrap_err(),
            AlignmentError::ZeroAlignment
        );
    }

    #[test]
    fn aligns_by_log2_with_checked_shift_and_overflow() {
        assert_eq!(align_up_log2(17_u32, 4).unwrap(), 32);
        assert_eq!(align_up_log2(32_u32, 4).unwrap(), 32);
        assert_eq!(
            align_up_log2(1_u8, 8).unwrap_err(),
            AlignmentError::ShiftOutOfRange { shift: 8, width: 8 }
        );
        assert_eq!(
            align_up_log2(250_u8, 4).unwrap_err(),
            AlignmentError::Overflow
        );
    }

    #[test]
    fn preserves_cpp_mask_semantics_for_is_aligned() {
        assert!(is_aligned(16_u32, 16).unwrap());
        assert!(!is_aligned(18_u32, 16).unwrap());
        assert!(is_aligned(4_u32, 3).unwrap());
        assert_eq!(
            is_aligned(4_u32, 0).unwrap_err(),
            AlignmentError::ZeroAlignment
        );
    }

    #[test]
    fn word_alignment_uses_low_two_bits() {
        assert!(is_word_aligned(12_u64));
        assert!(!is_word_aligned(14_u64));
    }

    #[test]
    fn ceiling_division_matches_integer_formula_and_checks_zero() {
        assert_eq!(divide_up(10_u32, 4_u32).unwrap(), 3);
        assert_eq!(divide_up(12_u32, 4_u32).unwrap(), 3);
        assert_eq!(divide_up(0_u32, 4_u32).unwrap(), 0);
        assert_eq!(
            divide_up(1_u32, 0_u32).unwrap_err(),
            AlignmentError::DivisionByZero
        );
        assert_eq!(divide_up(u8::MAX, 2).unwrap(), 128);
        assert_eq!(
            divide_up(u32::MAX, 2).unwrap_err(),
            AlignmentError::Overflow
        );
    }

    #[test]
    fn low_bit_helpers_match_unsigned_wrapping_rules() {
        assert_eq!(least_significant_one_bit(0_u8), 0);
        assert_eq!(least_significant_one_bit(0b1011_u8), 1);
        assert_eq!(reset_least_significant_one_bit(0b1011_u8), 0b1010);
        assert_eq!(reset_least_significant_one_bit(0_u8), 0);
    }

    #[test]
    fn power_of_two_helpers_reject_zero_for_floor() {
        assert!(!is_power_of_two(0_u8));
        assert!(is_power_of_two(1_u8));
        assert!(is_power_of_two(128_u8));
        assert!(!is_power_of_two(127_u8));
        assert_eq!(floor_power_of_two(200_u8).unwrap(), 128);
        assert_eq!(floor_power_of_two(1_u64).unwrap(), 1);
        assert_eq!(
            floor_power_of_two(0_u8).unwrap_err(),
            AlignmentError::ZeroInput
        );
    }

    #[test]
    fn exhaustive_u8_floor_power_of_two_matches_reference() {
        for value in 1_u16..=u8::MAX as u16 {
            let value = value as u8;
            let expected = 1_u8 << (u8::BITS - 1 - value.leading_zeros());
            assert_eq!(floor_power_of_two(value).unwrap(), expected);
        }
    }
}
