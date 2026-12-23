// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2023 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Rust adaptation of common.memory:free_region_manager. Addresses are stored
// as integers because this type tracks ranges but never dereferences pointers.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;

/// A half-open free address range `[start, end)`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FreeRegion {
    start: usize,
    end: usize,
}

impl FreeRegion {
    /// The first address included in the range.
    pub const fn start(self) -> usize {
        self.start
    }

    /// The first address excluded from the range.
    pub const fn end(self) -> usize {
        self.end
    }

    /// The number of bytes in the range.
    pub const fn size(self) -> usize {
        self.end - self.start
    }

    /// Whether the range is empty.
    pub const fn is_empty(self) -> bool {
        self.start == self.end
    }
}

/// Error returned when `start + size` cannot be represented by `usize`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AddressOverflow {
    pub start: usize,
    pub size: usize,
}

impl fmt::Display for AddressOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "address range {:#x} + {:#x} overflows usize",
            self.start, self.size
        )
    }
}

impl std::error::Error for AddressOverflow {}

/// Thread-safe set of coalesced, half-open free address ranges.
///
/// The C++ implementation uses `boost::icl::interval_set<uintptr_t>`, whose
/// interval set coalesces overlapping and adjacent free ranges. This type uses
/// a `BTreeMap<start, end>` with the same canonical invariant and subtracts
/// allocated ranges by retaining any left/right fragments.
pub struct FreeRegionManager {
    regions: Mutex<BTreeMap<usize, usize>>,
}

impl Default for FreeRegionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl FreeRegionManager {
    /// Create an empty region manager.
    pub fn new() -> Self {
        Self {
            regions: Mutex::new(BTreeMap::new()),
        }
    }

    /// Mark the initial address space as free, coalescing it with existing ranges.
    pub fn set_address_space(
        &self,
        start: usize,
        size: usize,
    ) -> Result<FreeRegion, AddressOverflow> {
        self.free_block(start, size)
    }

    /// Mark `[start, start + size)` free and merge all overlapping or adjacent ranges.
    ///
    /// The returned range is the complete merged free region, matching the C++
    /// `FreeBlock` return value. Empty ranges are no-ops.
    pub fn free_block(&self, start: usize, size: usize) -> Result<FreeRegion, AddressOverflow> {
        let end = checked_end(start, size)?;
        let requested = FreeRegion { start, end };
        if requested.is_empty() {
            return Ok(requested);
        }

        let mut regions = self.lock_regions();
        let mut merged_start = start;
        let mut merged_end = end;

        // Include a preceding range if it overlaps or touches the new range.
        if let Some((&region_start, &region_end)) = regions.range(..=start).next_back()
            && region_end >= start
        {
            merged_start = region_start.min(merged_start);
            merged_end = region_end.max(merged_end);
            regions.remove(&region_start);
        }

        // Continue consuming successors while they overlap or touch the current
        // merged range. Re-evaluating the first successor catches bridge ranges.
        loop {
            let next = regions
                .range(merged_start..)
                .next()
                .map(|(&region_start, &region_end)| (region_start, region_end));
            match next {
                Some((region_start, region_end)) if region_start <= merged_end => {
                    merged_end = merged_end.max(region_end);
                    regions.remove(&region_start);
                }
                _ => break,
            }
        }

        regions.insert(merged_start, merged_end);
        Ok(FreeRegion {
            start: merged_start,
            end: merged_end,
        })
    }

    /// Mark `[start, start + size)` allocated, removing it from the free set.
    ///
    /// Any free region intersecting the allocation is removed and its remaining
    /// left and right fragments are retained. Allocating an already allocated
    /// or empty range is a no-op.
    pub fn allocate_block(&self, start: usize, size: usize) -> Result<(), AddressOverflow> {
        let end = checked_end(start, size)?;
        if start == end {
            return Ok(());
        }

        let mut regions = self.lock_regions();
        let mut keys = Vec::new();
        if let Some((&region_start, &region_end)) = regions.range(..start).next_back()
            && region_end > start
        {
            keys.push(region_start);
        }
        keys.extend(
            regions
                .range(start..end)
                .map(|(&region_start, _)| region_start),
        );

        for region_start in keys {
            let Some(region_end) = regions.remove(&region_start) else {
                continue;
            };
            if region_start < start {
                regions.insert(region_start, start);
            }
            if region_end > end {
                regions.insert(end, region_end);
            }
        }
        Ok(())
    }

    /// Return a sorted snapshot of all free ranges.
    pub fn free_regions(&self) -> Vec<FreeRegion> {
        self.lock_regions()
            .iter()
            .map(|(&start, &end)| FreeRegion { start, end })
            .collect()
    }

    fn lock_regions(&self) -> std::sync::MutexGuard<'_, BTreeMap<usize, usize>> {
        self.regions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn checked_end(start: usize, size: usize) -> Result<usize, AddressOverflow> {
    start
        .checked_add(size)
        .ok_or(AddressOverflow { start, size })
}

#[cfg(test)]
mod tests {
    use super::{AddressOverflow, FreeRegion, FreeRegionManager};
    use std::sync::Arc;
    use std::thread;

    fn region(start: usize, end: usize) -> FreeRegion {
        FreeRegion { start, end }
    }

    #[test]
    fn initializes_and_returns_the_full_address_space() {
        let manager = FreeRegionManager::new();
        assert_eq!(manager.set_address_space(100, 900), Ok(region(100, 1000)));
        assert_eq!(manager.free_regions(), vec![region(100, 1000)]);
    }

    #[test]
    fn merges_adjacent_and_overlapping_ranges_on_both_sides() {
        let manager = FreeRegionManager::new();
        manager.free_block(100, 100).unwrap();
        manager.free_block(300, 100).unwrap();
        assert_eq!(manager.free_block(190, 120), Ok(region(100, 400)));
        assert_eq!(manager.free_regions(), vec![region(100, 400)]);
    }

    #[test]
    fn allocation_splits_a_free_range_and_preserves_endpoints() {
        let manager = FreeRegionManager::new();
        manager.set_address_space(100, 500).unwrap();
        manager.allocate_block(200, 100).unwrap();
        assert_eq!(
            manager.free_regions(),
            vec![region(100, 200), region(300, 600)]
        );
    }

    #[test]
    fn allocation_can_remove_or_trim_a_range_at_either_edge() {
        let manager = FreeRegionManager::new();
        manager.set_address_space(100, 500).unwrap();
        manager.allocate_block(100, 50).unwrap();
        manager.allocate_block(550, 50).unwrap();
        assert_eq!(manager.free_regions(), vec![region(150, 550)]);
        manager.allocate_block(150, 400).unwrap();
        assert!(manager.free_regions().is_empty());
    }

    #[test]
    fn allocations_outside_free_ranges_do_not_change_the_set() {
        let manager = FreeRegionManager::new();
        manager.set_address_space(100, 100).unwrap();
        manager.allocate_block(0, 50).unwrap();
        manager.allocate_block(200, 50).unwrap();
        assert_eq!(manager.free_regions(), vec![region(100, 200)]);
    }

    #[test]
    fn empty_ranges_are_noops() {
        let manager = FreeRegionManager::new();
        manager.set_address_space(10, 20).unwrap();
        assert_eq!(manager.free_block(15, 0), Ok(region(15, 15)));
        manager.allocate_block(15, 0).unwrap();
        assert_eq!(manager.free_regions(), vec![region(10, 30)]);
    }

    #[test]
    fn overflow_is_reported_without_mutating_existing_ranges() {
        let manager = FreeRegionManager::new();
        manager.set_address_space(10, 20).unwrap();
        assert_eq!(
            manager.free_block(usize::MAX - 1, 2),
            Err(AddressOverflow {
                start: usize::MAX - 1,
                size: 2,
            })
        );
        assert_eq!(
            manager.allocate_block(usize::MAX, 1),
            Err(AddressOverflow {
                start: usize::MAX,
                size: 1,
            })
        );
        assert_eq!(manager.free_regions(), vec![region(10, 30)]);
    }

    #[test]
    fn concurrent_frees_remain_sorted_and_disjoint() {
        let manager = Arc::new(FreeRegionManager::new());
        let workers: Vec<_> = (0..8)
            .map(|worker| {
                let manager = Arc::clone(&manager);
                thread::spawn(move || {
                    for index in 0..64 {
                        let address = worker * 10_000 + index * 2;
                        manager.free_block(address, 1).unwrap();
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let ranges = manager.free_regions();
        assert_eq!(ranges.len(), 8 * 64);
        assert!(ranges.windows(2).all(|pair| pair[0].end < pair[1].start));
    }
}
