// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2023 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Checked Rust adaptation of src/common/overflow.ixx.

/// Signed integer types supported by Eden's overflow helpers.
pub trait SignedOverflowInteger: Copy {
    /// Add modulo the two's-complement width of this type.
    fn wrapping_add_compat(self, rhs: Self) -> Self;

    /// Add if the mathematical result is representable in this type.
    fn checked_add_compat(self, rhs: Self) -> Option<Self>;
}

macro_rules! impl_signed_overflow_integer {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl SignedOverflowInteger for $ty {
                fn wrapping_add_compat(self, rhs: Self) -> Self {
                    self.wrapping_add(rhs)
                }

                fn checked_add_compat(self, rhs: Self) -> Option<Self> {
                    self.checked_add(rhs)
                }
            }
        )+
    };
}

impl_signed_overflow_integer!(i8, i16, i32, i64, i128, isize);

/// Return the two's-complement wrapping sum, matching Eden's `WrappingAdd`.
pub fn wrapping_add<T: SignedOverflowInteger>(lhs: T, rhs: T) -> T {
    lhs.wrapping_add_compat(rhs)
}

/// Return whether adding the operands is representable without signed overflow.
pub fn can_add_without_overflow<T: SignedOverflowInteger>(lhs: T, rhs: T) -> bool {
    lhs.checked_add_compat(rhs).is_some()
}

#[cfg(test)]
mod tests {
    use super::{can_add_without_overflow, wrapping_add};

    #[test]
    fn wrapping_add_matches_two_complement_edges_for_each_width() {
        assert_eq!(wrapping_add(i8::MAX, 1), i8::MIN);
        assert_eq!(wrapping_add(i8::MIN, -1), i8::MAX);
        assert_eq!(wrapping_add(i16::MAX, 1), i16::MIN);
        assert_eq!(wrapping_add(i32::MIN, -1), i32::MAX);
        assert_eq!(wrapping_add(i64::MAX, 1), i64::MIN);
        assert_eq!(wrapping_add(i128::MIN, -1), i128::MAX);
        assert_eq!(wrapping_add(isize::MAX, 1), isize::MIN);
    }

    #[test]
    fn overflow_detection_matches_checked_add_for_edge_cases() {
        assert!(can_add_without_overflow(i8::MAX, 0));
        assert!(!can_add_without_overflow(i8::MAX, 1));
        assert!(can_add_without_overflow(i8::MIN, 1));
        assert!(!can_add_without_overflow(i8::MIN, -1));
        assert!(can_add_without_overflow(-100_i32, 99));
        assert!(can_add_without_overflow(i64::MIN, i64::MAX));
        assert!(!can_add_without_overflow(i128::MAX, 1));
    }

    #[test]
    fn exhaustive_i8_results_match_wider_mathematical_arithmetic() {
        for lhs in i16::from(i8::MIN)..=i16::from(i8::MAX) {
            for rhs in i16::from(i8::MIN)..=i16::from(i8::MAX) {
                let lhs8 = lhs as i8;
                let rhs8 = rhs as i8;
                let exact = lhs + rhs;
                let expected_valid = (i16::from(i8::MIN)..=i16::from(i8::MAX)).contains(&exact);
                assert_eq!(can_add_without_overflow(lhs8, rhs8), expected_valid);
                assert_eq!(wrapping_add(lhs8, rhs8), exact as i8);
            }
        }
    }
}
