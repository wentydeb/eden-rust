// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2022 yuzu Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Rust adaptation of Eden's common.range:range_map for unsigned 64-bit GPU
// addresses. Boundary values represent half-open ranges, as in the C++ map.

use std::collections::BTreeMap;
use std::fmt;

/// Error returned when a half-open range has its end before its start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidRange {
    pub start: u64,
    pub end: u64,
}

impl fmt::Display for InvalidRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "range end {} precedes start {}", self.end, self.start)
    }
}

impl std::error::Error for InvalidRange {}

/// A value map represented by start boundaries; each mapped interval is
/// half-open `[start, end)`. The key conversion follows the Windows x64 C++
/// specialization used by Eden (`u64` addresses converted to signed `i64`):
/// values beyond `i64::MAX` are treated as negative and clamped to zero when
/// mapping, or read as null when queried.
pub struct RangeMap<V> {
    null_value: V,
    boundaries: BTreeMap<i64, V>,
}

impl<V: Clone + Eq> RangeMap<V> {
    /// Create a map with `null_value` assigned outside mapped regions.
    pub fn new(null_value: V) -> Self {
        let mut boundaries = BTreeMap::new();
        boundaries.insert(i64::MIN, null_value.clone());
        Self {
            null_value,
            boundaries,
        }
    }

    /// Map `[start, end)` to `value`, preserving any prior value at `end`.
    /// Empty ranges are no-ops; reversed ranges are rejected instead of
    /// entering undefined iterator behavior from the C++ implementation.
    pub fn map_range(&mut self, start: u64, end: u64, value: V) -> Result<(), InvalidRange> {
        let start = clamp_to_signed_address(start);
        let end = clamp_to_signed_address(end);
        if end < start {
            return Err(InvalidRange {
                start: start as u64,
                end: end as u64,
            });
        }
        if start == end {
            return Ok(());
        }

        let start_value = self
            .boundaries
            .range(..start)
            .next_back()
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| self.null_value.clone());
        let end_value = self.value_at_signed(end);
        let must_add_start = start_value != value;
        let must_add_end = end_value != value;

        let keys_to_remove: Vec<i64> = self
            .boundaries
            .range(start..=end)
            .map(|(&key, _)| key)
            .collect();
        for key in keys_to_remove {
            self.boundaries.remove(&key);
        }

        if must_add_start {
            self.boundaries.insert(start, value.clone());
        }
        if must_add_end {
            self.boundaries.insert(end, end_value);
        }
        Ok(())
    }

    /// Assign the null value to `[start, end)`.
    pub fn unmap(&mut self, start: u64, end: u64) -> Result<(), InvalidRange> {
        self.map_range(start, end, self.null_value.clone())
    }

    /// Return the value assigned at `address`, or the configured null value.
    pub fn get_value_at(&self, address: u64) -> V {
        let Some(address) = i64::try_from(address).ok() else {
            return self.null_value.clone();
        };
        self.value_at_signed(address)
    }

    /// Return the remaining contiguous byte count from `address` while its
    /// value remains non-null. A null mapping or invalid signed address yields
    /// zero, matching Eden's `GetContinuousSizeFrom` use for GPU addresses.
    pub fn get_continuous_size_from(&self, address: u64) -> u64 {
        let Some(address) = i64::try_from(address).ok() else {
            return 0;
        };
        if self.value_at_signed(address) == self.null_value {
            return 0;
        }

        match self
            .boundaries
            .range((
                std::ops::Bound::Excluded(address),
                std::ops::Bound::Unbounded,
            ))
            .next()
        {
            Some((&end, _)) => (end - address) as u64,
            None => (i64::MAX - address) as u64,
        }
    }

    fn value_at_signed(&self, address: i64) -> V {
        self.boundaries
            .range(..=address)
            .next_back()
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| self.null_value.clone())
    }
}

fn clamp_to_signed_address(address: u64) -> i64 {
    i64::try_from(address).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{InvalidRange, RangeMap};

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Mapped {
        Invalid,
        One,
        Two,
        Three,
    }

    #[test]
    fn reproduces_upstream_range_map_fixture() {
        let mut map = RangeMap::new(Mapped::Invalid);
        map.map_range(3000, 3500, Mapped::One).unwrap();
        map.unmap(3200, 3600).unwrap();
        map.map_range(4000, 4500, Mapped::Two).unwrap();
        map.map_range(4200, 4400, Mapped::Two).unwrap();
        map.map_range(4200, 4400, Mapped::One).unwrap();

        assert_eq!(map.get_continuous_size_from(4200), 200);
        assert_eq!(map.get_continuous_size_from(3000), 200);
        assert_eq!(map.get_continuous_size_from(2900), 0);
        assert_eq!(map.get_value_at(2900), Mapped::Invalid);
        assert_eq!(map.get_value_at(3100), Mapped::One);
        assert_eq!(map.get_value_at(3000), Mapped::One);
        assert_eq!(map.get_value_at(3200), Mapped::Invalid);
        assert_eq!(map.get_value_at(4199), Mapped::Two);
        assert_eq!(map.get_value_at(4200), Mapped::One);
        assert_eq!(map.get_value_at(4400), Mapped::Two);
        assert_eq!(map.get_value_at(4500), Mapped::Invalid);
        assert_eq!(map.get_value_at(4600), Mapped::Invalid);

        map.unmap(0, 6000).unwrap();
        for address in (0..10_000).step_by(1000) {
            assert_eq!(map.get_continuous_size_from(address), 0);
        }

        map.map_range(1000, 3000, Mapped::One).unwrap();
        map.map_range(4000, 5000, Mapped::One).unwrap();
        map.map_range(2500, 4100, Mapped::One).unwrap();
        assert_eq!(map.get_continuous_size_from(1000), 4000);

        map.map_range(1000, 3000, Mapped::One).unwrap();
        map.map_range(4000, 5000, Mapped::Two).unwrap();
        map.map_range(2500, 4100, Mapped::Three).unwrap();
        assert_eq!(map.get_continuous_size_from(1000), 1500);
        assert_eq!(map.get_continuous_size_from(2500), 1600);
        assert_eq!(map.get_continuous_size_from(4100), 900);
        assert_eq!(map.get_value_at(900), Mapped::Invalid);
        assert_eq!(map.get_value_at(1000), Mapped::One);
        assert_eq!(map.get_value_at(2500), Mapped::Three);
        assert_eq!(map.get_value_at(4100), Mapped::Two);
        assert_eq!(map.get_value_at(5000), Mapped::Invalid);

        map.map_range(2000, 6000, Mapped::Three).unwrap();
        assert_eq!(map.get_continuous_size_from(1000), 1000);
        assert_eq!(map.get_continuous_size_from(3000), 3000);
        assert_eq!(map.get_value_at(1000), Mapped::One);
        assert_eq!(map.get_value_at(1999), Mapped::One);
        assert_eq!(map.get_value_at(1500), Mapped::One);
        assert_eq!(map.get_value_at(2001), Mapped::Three);
        assert_eq!(map.get_value_at(5999), Mapped::Three);
        assert_eq!(map.get_value_at(6000), Mapped::Invalid);
    }

    #[test]
    fn preserves_half_open_endpoints_and_merges_adjacent_equal_ranges() {
        let mut map = RangeMap::new(Mapped::Invalid);
        map.map_range(10, 20, Mapped::One).unwrap();
        map.map_range(20, 30, Mapped::One).unwrap();
        assert_eq!(map.get_value_at(19), Mapped::One);
        assert_eq!(map.get_value_at(20), Mapped::One);
        assert_eq!(map.get_value_at(30), Mapped::Invalid);
        assert_eq!(map.get_continuous_size_from(10), 20);
    }

    #[test]
    fn empty_ranges_are_noops_and_reversed_ranges_are_rejected() {
        let mut map = RangeMap::new(Mapped::Invalid);
        map.map_range(10, 20, Mapped::One).unwrap();
        map.map_range(15, 15, Mapped::Two).unwrap();
        assert_eq!(map.get_value_at(15), Mapped::One);
        assert_eq!(
            map.map_range(20, 10, Mapped::Two),
            Err(InvalidRange { start: 20, end: 10 })
        );
        assert_eq!(map.get_value_at(15), Mapped::One);
    }

    #[test]
    fn high_unsigned_addresses_follow_windows_signed_conversion_policy() {
        let mut map = RangeMap::new(Mapped::Invalid);
        map.map_range(u64::MAX - 10, u64::MAX, Mapped::One).unwrap();
        assert_eq!(map.get_value_at(u64::MAX), Mapped::Invalid);
        assert_eq!(map.get_continuous_size_from(u64::MAX - 10), 0);
    }
}
