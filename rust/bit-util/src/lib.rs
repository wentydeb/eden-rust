// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2018 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Checked Rust adaptation of Eden's common.bit:util. The C++ definitions and
// their original licensing notices remain in the upstream source snapshot.

use std::fmt;

/// Errors for integer bit utilities when the C++ operation would be undefined
/// or the requested bit index is outside the integer's width.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BitUtilError {
    ZeroInput,
    NextPowerOfTwoOverflow,
    InvalidBitIndex { index: u32, width: u32 },
}

impl fmt::Display for BitUtilError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroInput => f.write_str("operation requires a non-zero value"),
            Self::NextPowerOfTwoOverflow => {
                f.write_str("the next power of two is not representable in this integer type")
            }
            Self::InvalidBitIndex { index, width } => {
                write!(f, "bit index {index} is outside the integer width {width}")
            }
        }
    }
}

impl std::error::Error for BitUtilError {}

/// Unsigned integer types supported by the bit operations.
pub trait UnsignedInteger: Copy + PartialEq {
    /// Number of value bits in this type.
    const BITS: u32;

    /// Convert to the common unsigned computation type.
    fn to_u128(self) -> u128;

    /// Convert a representable value back to this type.
    fn from_u128(value: u128) -> Self;

    /// Return the number of leading zero bits.
    fn leading_zeros(self) -> u32;
}

macro_rules! impl_unsigned_integer {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl UnsignedInteger for $ty {
                const BITS: u32 = <$ty>::BITS;

                fn to_u128(self) -> u128 {
                    self as u128
                }

                fn from_u128(value: u128) -> Self {
                    value as Self
                }

                fn leading_zeros(self) -> u32 {
                    <$ty>::leading_zeros(self)
                }
            }
        )+
    };
}

impl_unsigned_integer!(u8, u16, u32, u64, u128, usize);

/// Return the storage width of `T` in bits, corresponding to C++ `BitSize<T>()`.
pub const fn bit_size<T>() -> usize {
    std::mem::size_of::<T>() * u8::BITS as usize
}

/// Return the index of the most-significant set bit.
///
/// Zero is rejected; the C++ expression underflows for zero and does not define
/// a useful bit index. For every non-zero unsigned input, the result matches
/// Eden's `MostSignificantBit<T>`.
pub fn most_significant_bit<T: UnsignedInteger>(value: T) -> Result<u32, BitUtilError> {
    if value == T::from_u128(0) {
        return Err(BitUtilError::ZeroInput);
    }
    Ok(T::BITS - 1 - value.leading_zeros())
}

/// Return floor(log2(value)) as the same integer type as `value`.
pub fn log2_floor<T: UnsignedInteger>(value: T) -> Result<T, BitUtilError> {
    most_significant_bit(value).map(|index| T::from_u128(index as u128))
}

/// Return ceil(log2(value)) as the same integer type as `value`.
pub fn log2_ceil<T: UnsignedInteger>(value: T) -> Result<T, BitUtilError> {
    let index = most_significant_bit(value)?;
    let is_power_of_two = value.to_u128().is_power_of_two();
    let ceil = index + u32::from(!is_power_of_two);
    Ok(T::from_u128(ceil as u128))
}

/// Return the smallest power of two greater than or equal to `value`.
///
/// Zero and values whose rounded result does not fit in `T` are reported as
/// errors rather than relying on the out-of-range C++ shift behavior.
pub fn next_power_of_two<T: UnsignedInteger>(value: T) -> Result<T, BitUtilError> {
    if value == T::from_u128(0) {
        return Err(BitUtilError::ZeroInput);
    }

    let value = value.to_u128();
    let highest_representable_power = 1_u128 << (T::BITS - 1);
    if value > highest_representable_power {
        return Err(BitUtilError::NextPowerOfTwoOverflow);
    }

    let rounded = value
        .checked_next_power_of_two()
        .ok_or(BitUtilError::NextPowerOfTwoOverflow)?;
    Ok(T::from_u128(rounded))
}

/// Read a bit by zero-based index, returning an error if the index is outside
/// the integer width. This is the runtime-checked counterpart to C++ `Bit<I>`.
pub fn bit<T: UnsignedInteger>(value: T, index: u32) -> Result<bool, BitUtilError> {
    if index >= T::BITS {
        return Err(BitUtilError::InvalidBitIndex {
            index,
            width: T::BITS,
        });
    }
    Ok(((value.to_u128() >> index) & 1) != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bit_size_matches_storage_widths() {
        assert_eq!(bit_size::<u8>(), 8);
        assert_eq!(bit_size::<u64>(), 64);
        assert_eq!(bit_size::<u128>(), 128);
        assert_eq!(bit_size::<i32>(), 32);
    }

    #[test]
    fn most_significant_bit_matches_nonzero_boundaries() {
        assert_eq!(most_significant_bit(1_u32), Ok(0));
        assert_eq!(most_significant_bit(2_u32), Ok(1));
        assert_eq!(most_significant_bit(0x8000_0000_u32), Ok(31));
        assert_eq!(most_significant_bit(0x8000_0000_0000_0000_u64), Ok(63));
        assert_eq!(most_significant_bit(0_u32), Err(BitUtilError::ZeroInput));
    }

    #[test]
    fn log2_floor_matches_cpp_for_nonzero_values() {
        assert_eq!(log2_floor(1_u32), Ok(0));
        assert_eq!(log2_floor(2_u32), Ok(1));
        assert_eq!(log2_floor(3_u32), Ok(1));
        assert_eq!(log2_floor(8_u32), Ok(3));
        assert_eq!(log2_floor(u32::MAX), Ok(31));
        assert_eq!(log2_floor(0_u32), Err(BitUtilError::ZeroInput));
    }

    #[test]
    fn log2_ceil_matches_cpp_for_nonzero_values() {
        assert_eq!(log2_ceil(1_u32), Ok(0));
        assert_eq!(log2_ceil(2_u32), Ok(1));
        assert_eq!(log2_ceil(3_u32), Ok(2));
        assert_eq!(log2_ceil(8_u32), Ok(3));
        assert_eq!(log2_ceil(9_u32), Ok(4));
        assert_eq!(log2_ceil(u32::MAX), Ok(32));
        assert_eq!(log2_ceil(0_u32), Err(BitUtilError::ZeroInput));
    }

    #[test]
    fn next_power_of_two_rounds_up_including_exact_powers() {
        assert_eq!(next_power_of_two(1_u32), Ok(1));
        assert_eq!(next_power_of_two(2_u32), Ok(2));
        assert_eq!(next_power_of_two(3_u32), Ok(4));
        assert_eq!(next_power_of_two(8_u32), Ok(8));
        assert_eq!(next_power_of_two(9_u32), Ok(16));
        assert_eq!(next_power_of_two(0_u32), Err(BitUtilError::ZeroInput));
    }

    #[test]
    fn next_power_of_two_reports_unrepresentable_results() {
        assert_eq!(next_power_of_two(128_u8), Ok(128));
        assert_eq!(
            next_power_of_two(129_u8),
            Err(BitUtilError::NextPowerOfTwoOverflow)
        );
        assert_eq!(
            next_power_of_two(u128::MAX),
            Err(BitUtilError::NextPowerOfTwoOverflow)
        );
    }

    #[test]
    fn bit_reads_low_and_high_positions() {
        assert_eq!(bit(0b1010_0001_u8, 0), Ok(true));
        assert_eq!(bit(0b1010_0001_u8, 1), Ok(false));
        assert_eq!(bit(0b1010_0001_u8, 7), Ok(true));
        assert_eq!(bit(1_u64 << 63, 63), Ok(true));
    }

    #[test]
    fn bit_rejects_indices_outside_storage_width() {
        assert_eq!(
            bit(0_u8, 8),
            Err(BitUtilError::InvalidBitIndex { index: 8, width: 8 })
        );
    }

    #[test]
    fn exhaustive_u8_values_match_reference_arithmetic() {
        for value in 1_u16..=u8::MAX as u16 {
            let value = value as u8;
            let floor = u8::BITS - 1 - value.leading_zeros();
            let ceil = floor + u32::from(!value.is_power_of_two());
            let next = 1_u16 << ceil;
            assert_eq!(most_significant_bit(value), Ok(floor));
            assert_eq!(log2_floor(value), Ok(floor as u8));
            assert_eq!(log2_ceil(value), Ok(ceil as u8));
            if next <= u8::MAX as u16 {
                assert_eq!(next_power_of_two(value), Ok(next as u8));
            } else {
                assert_eq!(
                    next_power_of_two(value),
                    Err(BitUtilError::NextPowerOfTwoOverflow)
                );
            }
        }
    }
}
