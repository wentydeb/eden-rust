// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2021 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

//! Sparse Rust port of Eden's `Common::MultiLevelPageTable` allocation model.
//!
//! Chunks are reserved inclusively at both ends, matching the C++ calculation
//! (`start >> first_level_shift` through `(start + size) >> first_level_shift`).
//! Safe element access is provided instead of exposing references into uncommitted
//! virtual memory. Callers must still reserve the address range before writing.

use eden_sparse_large_vector::{SparseLargeVector, SparseValue, SparseVectorError};
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MultiLevelPageTableError {
    InvalidGeometry,
    AddressOverflow,
    AddressOutOfRange { end: u64, address_space_size: u64 },
    EntryOutOfRange { index: usize, entry_count: usize },
    LevelNotReserved { level: usize },
    Sparse(SparseVectorError),
}

impl fmt::Display for MultiLevelPageTableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGeometry => write!(f, "invalid multi-level page-table geometry"),
            Self::AddressOverflow => write!(f, "page-table address range overflowed"),
            Self::AddressOutOfRange {
                end,
                address_space_size,
            } => write!(
                f,
                "page-table range end {end:#x} exceeds address space {address_space_size:#x}"
            ),
            Self::EntryOutOfRange { index, entry_count } => write!(
                f,
                "page-table entry {index} is outside entry count {entry_count}"
            ),
            Self::LevelNotReserved { level } => {
                write!(f, "page-table level {level} has not been reserved")
            }
            Self::Sparse(error) => write!(f, "sparse page-table allocation failed: {error}"),
        }
    }
}

impl std::error::Error for MultiLevelPageTableError {}

impl From<SparseVectorError> for MultiLevelPageTableError {
    fn from(value: SparseVectorError) -> Self {
        Self::Sparse(value)
    }
}

/// Lazily committed page-table entries split into first-level address chunks.
pub struct MultiLevelPageTable<T: SparseValue> {
    storage: Option<SparseLargeVector<T>>,
    reserved_levels: Vec<bool>,
    address_space_bits: usize,
    first_level_bits: usize,
    page_bits: usize,
    first_level_shift: usize,
    first_level_chunk_size: usize,
    chunk_entry_count: usize,
    address_space_size: u64,
    entry_count: usize,
}

impl<T: SparseValue> MultiLevelPageTable<T> {
    /// Create a sparse table. A zero `page_bits` value disables allocation, as
    /// the C++ constructor does for MemoryManager configurations without a table.
    pub fn new(
        address_space_bits: usize,
        first_level_bits: usize,
        page_bits: usize,
    ) -> Result<Self, MultiLevelPageTableError> {
        if page_bits == 0 {
            return Ok(Self {
                storage: None,
                reserved_levels: Vec::new(),
                address_space_bits,
                first_level_bits,
                page_bits,
                first_level_shift: 0,
                first_level_chunk_size: 0,
                chunk_entry_count: 0,
                address_space_size: 0,
                entry_count: 0,
            });
        }
        if address_space_bits == 0
            || address_space_bits >= u64::BITS as usize
            || first_level_bits == 0
            || first_level_bits >= usize::BITS as usize
            || first_level_bits >= address_space_bits
            || page_bits >= address_space_bits
        {
            return Err(MultiLevelPageTableError::InvalidGeometry);
        }
        let first_level_shift = address_space_bits - first_level_bits;
        if first_level_shift < page_bits {
            return Err(MultiLevelPageTableError::InvalidGeometry);
        }
        let chunk_entry_count = 1_usize
            .checked_shl((first_level_shift - page_bits) as u32)
            .ok_or(MultiLevelPageTableError::InvalidGeometry)?;
        let entry_count = 1_usize
            .checked_shl((address_space_bits - page_bits) as u32)
            .ok_or(MultiLevelPageTableError::InvalidGeometry)?;
        let first_level_chunk_size = chunk_entry_count
            .checked_mul(std::mem::size_of::<T>())
            .ok_or(MultiLevelPageTableError::InvalidGeometry)?;
        let address_space_size = 1_u64
            .checked_shl(address_space_bits as u32)
            .ok_or(MultiLevelPageTableError::InvalidGeometry)?;
        let level_count = 1_usize
            .checked_shl(first_level_bits as u32)
            .ok_or(MultiLevelPageTableError::InvalidGeometry)?;
        let storage = SparseLargeVector::<T>::with_len(entry_count)?;
        Ok(Self {
            storage: Some(storage),
            reserved_levels: vec![false; level_count],
            address_space_bits,
            first_level_bits,
            page_bits,
            first_level_shift,
            first_level_chunk_size,
            chunk_entry_count,
            address_space_size,
            entry_count,
        })
    }

    /// Reserve and commit all chunks touched by `[start, start + size]` at the
    /// first-level boundary, preserving C++'s inclusive end-chunk rule. The
    /// exact address-space endpoint is clamped to the final valid chunk.
    pub fn reserve_range(
        &mut self,
        start: u64,
        size: usize,
    ) -> Result<(), MultiLevelPageTableError> {
        if self.page_bits == 0 {
            return Ok(());
        }
        let end = start
            .checked_add(size as u64)
            .ok_or(MultiLevelPageTableError::AddressOverflow)?;
        if end > self.address_space_size {
            return Err(MultiLevelPageTableError::AddressOutOfRange {
                end,
                address_space_size: self.address_space_size,
            });
        }
        let first = (start >> self.first_level_shift) as usize;
        let mut last = (end >> self.first_level_shift) as usize;
        if last == self.reserved_levels.len() && end == self.address_space_size {
            last -= 1;
        }
        if first >= self.reserved_levels.len() || last >= self.reserved_levels.len() {
            return Err(MultiLevelPageTableError::InvalidGeometry);
        }
        let storage = self.storage.as_mut().expect("enabled table has storage");
        for level in first..=last {
            if !self.reserved_levels[level] {
                let entry_start = level
                    .checked_mul(self.chunk_entry_count)
                    .ok_or(MultiLevelPageTableError::InvalidGeometry)?;
                let entry_end = entry_start
                    .checked_add(self.chunk_entry_count)
                    .ok_or(MultiLevelPageTableError::InvalidGeometry)?;
                storage.commit_region(entry_start, entry_end)?;
                self.reserved_levels[level] = true;
            }
        }
        Ok(())
    }

    /// Read a table entry by page-table index. Unreserved entries read as zero.
    pub fn get(&self, index: usize) -> Option<T> {
        let storage = self.storage.as_ref()?;
        storage.get_or_default(index).copied()
    }

    /// Write an entry by page-table index. Its containing address chunk must
    /// already have been reserved using `reserve_range`.
    pub fn set(&mut self, index: usize, value: T) -> Result<(), MultiLevelPageTableError> {
        if index >= self.entry_count {
            return Err(MultiLevelPageTableError::EntryOutOfRange {
                index,
                entry_count: self.entry_count,
            });
        }
        let level = index / self.chunk_entry_count;
        if !self.reserved_levels[level] {
            return Err(MultiLevelPageTableError::LevelNotReserved { level });
        }
        self.storage
            .as_mut()
            .expect("enabled table has storage")
            .set(index, value)?;
        Ok(())
    }

    pub fn is_level_reserved(&self, level: usize) -> Option<bool> {
        self.reserved_levels.get(level).copied()
    }

    pub const fn entry_count(&self) -> usize {
        self.entry_count
    }

    pub const fn address_space_bits(&self) -> usize {
        self.address_space_bits
    }

    pub const fn first_level_bits(&self) -> usize {
        self.first_level_bits
    }

    pub const fn page_bits(&self) -> usize {
        self.page_bits
    }

    pub const fn first_level_shift(&self) -> usize {
        self.first_level_shift
    }

    pub const fn first_level_chunk_size(&self) -> usize {
        self.first_level_chunk_size
    }

    pub const fn address_space_size(&self) -> u64 {
        self.address_space_size
    }
}

#[cfg(test)]
mod tests {
    use super::{MultiLevelPageTable, MultiLevelPageTableError};

    fn small_table() -> MultiLevelPageTable<u32> {
        MultiLevelPageTable::new(16, 4, 8).unwrap()
    }

    #[test]
    fn geometry_matches_cpp_shift_and_chunk_calculation() {
        let table = small_table();
        assert_eq!(table.entry_count(), 256);
        assert_eq!(table.first_level_shift(), 12);
        assert_eq!(
            table.first_level_chunk_size(),
            16 * std::mem::size_of::<u32>()
        );
        assert_eq!(table.address_space_size(), 1 << 16);
    }

    #[test]
    fn range_reserves_both_endpoint_chunks_and_allows_access() {
        let mut table = small_table();
        table.reserve_range(0, 1 << 12).unwrap();
        assert_eq!(table.is_level_reserved(0), Some(true));
        assert_eq!(table.is_level_reserved(1), Some(true));
        assert_eq!(table.is_level_reserved(2), Some(false));
        assert_eq!(table.set(15, 0x1234), Ok(()));
        assert_eq!(table.set(16, 0x5678), Ok(()));
        assert_eq!(table.get(15), Some(0x1234));
        assert_eq!(table.get(16), Some(0x5678));
        assert_eq!(table.get(32), Some(0));
    }

    #[test]
    fn non_reserved_writes_and_out_of_space_ranges_are_rejected() {
        let mut table = small_table();
        assert_eq!(
            table.set(0, 7),
            Err(MultiLevelPageTableError::LevelNotReserved { level: 0 })
        );
        assert!(matches!(
            table.reserve_range(1 << 16, 1),
            Err(MultiLevelPageTableError::AddressOutOfRange { .. })
        ));
        assert!(matches!(
            table.set(256, 1),
            Err(MultiLevelPageTableError::EntryOutOfRange { .. })
        ));
    }

    #[test]
    fn full_space_endpoint_is_clamped_to_last_valid_chunk() {
        let mut table = small_table();
        table.reserve_range(0, 1 << 16).unwrap();
        assert_eq!(table.is_level_reserved(15), Some(true));
        assert_eq!(table.is_level_reserved(14), Some(true));
        assert_eq!(table.is_level_reserved(16), None);
    }

    #[test]
    fn disabled_geometry_matches_cpp_no_allocation_mode() {
        let mut table = MultiLevelPageTable::<u64>::new(40, 14, 0).unwrap();
        assert_eq!(table.entry_count(), 0);
        assert_eq!(table.get(0), None);
        table.reserve_range(0, 0).unwrap();
        assert!(matches!(
            table.set(0, 1),
            Err(MultiLevelPageTableError::EntryOutOfRange { .. })
        ));
    }

    #[test]
    fn malformed_geometry_is_rejected() {
        assert!(matches!(
            MultiLevelPageTable::<u32>::new(8, 4, 5),
            Err(MultiLevelPageTableError::InvalidGeometry)
        ));
        assert!(matches!(
            MultiLevelPageTable::<u64>::new(64, 14, 12),
            Err(MultiLevelPageTableError::InvalidGeometry)
        ));
    }
}
