// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2023 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Rust adaptation of src/common/types/typed_address.ixx.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::ops::{Add, AddAssign, BitAnd, BitOr, BitOrAssign, Sub, SubAssign};

/// Integer offsets accepted by Eden's typed-address arithmetic.
pub trait AddressOffset: Copy {
    /// Convert to the low 64 bits, matching conversion into Eden's `u64` address.
    fn to_address_bits(self) -> u64;
}

macro_rules! impl_address_offset {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl AddressOffset for $ty {
                fn to_address_bits(self) -> u64 {
                    self as u64
                }
            }
        )+
    };
}

impl_address_offset!(
    u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize
);

/// A 64-bit address whose marker type distinguishes address spaces at compile time.
#[derive(Default, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[repr(transparent)]
pub struct TypedAddress<Space> {
    value: u64,
    space: PhantomData<Space>,
}

impl<Space> Copy for TypedAddress<Space> {}

impl<Space> Clone for TypedAddress<Space> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Space> TypedAddress<Space> {
    /// Construct an address from its raw 64-bit value.
    pub const fn new(value: u64) -> Self {
        Self {
            value,
            space: PhantomData,
        }
    }

    /// Construct an address from a pointer's numeric value.
    pub fn from_ptr<T>(pointer: *const T) -> Self {
        Self::new(pointer as usize as u64)
    }

    /// Return the raw address value.
    pub const fn get_value(self) -> u64 {
        self.value
    }

    /// Return whether the address is zero.
    pub const fn is_null(self) -> bool {
        self.value == 0
    }

    /// Return the explicit boolean interpretation used by Eden's conversion operator.
    pub const fn as_bool(self) -> bool {
        !self.is_null()
    }

    /// Checked left shift; C++ shifts outside the word width have undefined behavior.
    pub const fn checked_shl(self, shift: u32) -> Option<u64> {
        self.value.checked_shl(shift)
    }

    /// Checked right shift; C++ shifts outside the word width have undefined behavior.
    pub const fn checked_shr(self, shift: u32) -> Option<u64> {
        self.value.checked_shr(shift)
    }

    /// Checked division returning the target-sized count used by Eden's operator `/`.
    pub const fn checked_div(self, divisor: u64) -> Option<usize> {
        match self.value.checked_div(divisor) {
            Some(quotient) => Some(quotient as usize),
            None => None,
        }
    }

    /// Return an incremented copy with unsigned wrapping semantics.
    pub const fn wrapping_increment(self) -> Self {
        Self::new(self.value.wrapping_add(1))
    }

    /// Return a decremented copy with unsigned wrapping semantics.
    pub const fn wrapping_decrement(self) -> Self {
        Self::new(self.value.wrapping_sub(1))
    }

    /// Replace this value with its wrapping successor and return the new value.
    pub fn increment(&mut self) -> Self {
        self.value = self.value.wrapping_add(1);
        *self
    }

    /// Replace this value with its wrapping predecessor and return the new value.
    pub fn decrement(&mut self) -> Self {
        self.value = self.value.wrapping_sub(1);
        *self
    }
}

impl<Space> Add for TypedAddress<Space> {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.value.wrapping_add(rhs.value))
    }
}

impl<Space, Offset: AddressOffset> Add<Offset> for TypedAddress<Space> {
    type Output = Self;

    fn add(self, rhs: Offset) -> Self::Output {
        Self::new(self.value.wrapping_add(rhs.to_address_bits()))
    }
}

impl<Space> Sub for TypedAddress<Space> {
    type Output = isize;

    fn sub(self, rhs: Self) -> Self::Output {
        self.value.wrapping_sub(rhs.value) as isize
    }
}

impl<Space, Offset: AddressOffset> Sub<Offset> for TypedAddress<Space> {
    type Output = Self;

    fn sub(self, rhs: Offset) -> Self::Output {
        Self::new(self.value.wrapping_sub(rhs.to_address_bits()))
    }
}

impl<Space, Offset: AddressOffset> AddAssign<Offset> for TypedAddress<Space> {
    fn add_assign(&mut self, rhs: Offset) {
        self.value = self.value.wrapping_add(rhs.to_address_bits());
    }
}

impl<Space, Offset: AddressOffset> SubAssign<Offset> for TypedAddress<Space> {
    fn sub_assign(&mut self, rhs: Offset) {
        self.value = self.value.wrapping_sub(rhs.to_address_bits());
    }
}

impl<Space> BitAnd<u64> for TypedAddress<Space> {
    type Output = u64;

    fn bitand(self, rhs: u64) -> Self::Output {
        self.value & rhs
    }
}

impl<Space> BitOr<u64> for TypedAddress<Space> {
    type Output = u64;

    fn bitor(self, rhs: u64) -> Self::Output {
        self.value | rhs
    }
}

impl<Space, Offset: AddressOffset> BitOrAssign<Offset> for TypedAddress<Space> {
    fn bitor_assign(&mut self, rhs: Offset) {
        self.value |= rhs.to_address_bits();
    }
}

impl<Space> PartialEq<u64> for TypedAddress<Space> {
    fn eq(&self, rhs: &u64) -> bool {
        self.value == *rhs
    }
}

impl<Space> Hash for TypedAddress<Space> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl<Space> fmt::LowerHex for TypedAddress<Space> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.value, f)
    }
}

impl<Space> fmt::UpperHex for TypedAddress<Space> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::UpperHex::fmt(&self.value, f)
    }
}

/// Marker for physical addresses.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PhysicalAddressTag;

/// Marker for virtual addresses.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct VirtualAddressTag;

/// Marker for process-scoped addresses.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ProcessAddressTag;

/// Physical address newtype.
pub type PhysicalAddress = TypedAddress<PhysicalAddressTag>;
/// Virtual address newtype.
pub type VirtualAddress = TypedAddress<VirtualAddressTag>;
/// Process address newtype.
pub type ProcessAddress = TypedAddress<ProcessAddressTag>;

pub const NULL_PHYSICAL_ADDRESS: PhysicalAddress = PhysicalAddress::new(0);
pub const NULL_VIRTUAL_ADDRESS: VirtualAddress = VirtualAddress::new(0);
pub const NULL_PROCESS_ADDRESS: ProcessAddress = ProcessAddress::new(0);

/// Extract the raw integer value from any typed address.
pub const fn get_integer<Space>(address: TypedAddress<Space>) -> u64 {
    address.get_value()
}

#[cfg(test)]
mod tests {
    use super::{
        NULL_PHYSICAL_ADDRESS, NULL_PROCESS_ADDRESS, NULL_VIRTUAL_ADDRESS, PhysicalAddress,
        PhysicalAddressTag, ProcessAddress, TypedAddress, VirtualAddress, get_integer,
    };
    use std::mem::size_of;

    #[test]
    fn address_space_types_are_distinct_and_all_are_eight_bytes() {
        assert_ne!(
            std::any::TypeId::of::<PhysicalAddress>(),
            std::any::TypeId::of::<VirtualAddress>()
        );
        assert_ne!(
            std::any::TypeId::of::<VirtualAddress>(),
            std::any::TypeId::of::<ProcessAddress>()
        );
        assert_eq!(size_of::<PhysicalAddress>(), size_of::<u64>());
        assert_eq!(size_of::<VirtualAddress>(), size_of::<u64>());
        assert_eq!(size_of::<ProcessAddress>(), size_of::<u64>());
    }

    #[test]
    fn null_constants_and_integer_extraction_match_upstream() {
        assert!(NULL_PHYSICAL_ADDRESS.is_null());
        assert!(NULL_VIRTUAL_ADDRESS.is_null());
        assert!(NULL_PROCESS_ADDRESS.is_null());
        assert_eq!(get_integer(PhysicalAddress::new(0x1234)), 0x1234);
        assert!(PhysicalAddress::new(1).as_bool());
        assert!(!PhysicalAddress::new(0).as_bool());
    }

    #[test]
    fn arithmetic_matches_unsigned_address_wrap() {
        assert_eq!(PhysicalAddress::new(10) + 5_u32, PhysicalAddress::new(15));
        assert_eq!(PhysicalAddress::new(10) - 5_u32, PhysicalAddress::new(5));
        assert_eq!(
            PhysicalAddress::new(u64::MAX) + 1_u8,
            PhysicalAddress::new(0)
        );
        assert_eq!(PhysicalAddress::new(0) - (-1_i32), PhysicalAddress::new(1));
        assert_eq!(
            PhysicalAddress::new(10) + PhysicalAddress::new(5),
            PhysicalAddress::new(15)
        );
    }

    #[test]
    fn address_difference_uses_windows_ptrdiff_t_twos_complement() {
        assert_eq!(PhysicalAddress::new(10) - PhysicalAddress::new(5), 5_isize);
        assert_eq!(PhysicalAddress::new(5) - PhysicalAddress::new(10), -5_isize);
    }

    #[test]
    fn assignment_operators_preserve_the_address_space() {
        let mut address = VirtualAddress::new(10);
        address += 5_u64;
        assert_eq!(address, VirtualAddress::new(15));
        address -= 3_i16;
        assert_eq!(address, VirtualAddress::new(12));
        address |= 0b0011_u8;
        assert_eq!(address, VirtualAddress::new(15));
    }

    #[test]
    fn bitwise_operators_return_raw_integers() {
        let address = PhysicalAddress::new(0b1111);
        assert_eq!(address & 0b0101, 0b0101);
        assert_eq!(address | 0b10000, 0b11111);
    }

    #[test]
    fn checked_shifts_and_division_handle_invalid_inputs_without_panicking() {
        let address = PhysicalAddress::new(0b1010);
        assert_eq!(address.checked_shl(2), Some(0b101000));
        assert_eq!(address.checked_shr(1), Some(0b0101));
        assert_eq!(address.checked_shl(64), None);
        assert_eq!(address.checked_shr(64), None);
        assert_eq!(address.checked_div(2), Some(5));
        assert_eq!(address.checked_div(0), None);
    }

    #[test]
    fn pointer_constructor_and_hex_formatting_match_contract() {
        let value = 0_u64;
        let address = PhysicalAddress::from_ptr(&value);
        assert_eq!(address.get_value(), (&value as *const u64) as usize as u64);
        assert_eq!(
            format!("{address:#x}"),
            format!("{:#x}", address.get_value())
        );
    }

    #[test]
    fn increment_and_decrement_support_prefix_and_postfix_style() {
        let mut address = ProcessAddress::new(8);
        let old = address;
        assert_eq!(address.increment(), ProcessAddress::new(9));
        assert_eq!(old, ProcessAddress::new(8));
        assert_eq!(address.decrement(), ProcessAddress::new(8));
        assert_eq!(address.wrapping_increment(), ProcessAddress::new(9));
        assert_eq!(address.wrapping_decrement(), ProcessAddress::new(7));
    }

    #[test]
    fn raw_u64_comparison_is_supported() {
        let address = TypedAddress::<PhysicalAddressTag>::new(42);
        assert_eq!(address, 42_u64);
        assert_ne!(address, 43_u64);
    }
}
