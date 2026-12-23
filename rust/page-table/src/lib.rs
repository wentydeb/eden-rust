// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2019 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust representation of Eden's atomic page-table entry encoding and sparse table.

use eden_sparse_large_vector::{SparseAtomicU64Vector, SparseVectorError};
use std::fmt;
use std::sync::atomic::Ordering;

/// Page mapping kind encoded in the low attribute bits of each entry.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageType {
    /// Unmapped page; accesses should fail.
    Unmapped = 0b00,
    /// Regular memory page, the only type that can expose a pointer.
    Memory = 0b01,
    /// Debug memory page, accessed through callbacks.
    DebugMemory = 0b10,
    /// Rasterizer-cached memory page.
    RasterizerCachedMemory = 0b11,
}

/// Decoded fields from the packed atomic page-table word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RawPageEntry {
    pub marked: bool,
    pub page_type: PageType,
    pub block: u16,
    /// Stored page number (`pointer >> 12`) after the source bitfield mask.
    pub page: u64,
}

/// Snapshot of one packed page-table word. Atomicity belongs to `PageTable`,
/// which performs all backing loads and writes through `SparseAtomicU64Vector`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageEntryData(u64);

impl PageEntryData {
    const PAGE_MASK: u64 = (1_u64 << 45) - 1;
    const BLOCK_LOW_MASK: u64 = (1_u64 << 9) - 1;
    const BLOCK_HIGH_MASK: u64 = (1_u64 << 7) - 1;

    /// Equivalent of the C++ `PageEntryData::Data` bit-field constructor.
    pub const fn new(marked: bool, page_type: PageType, block: u16, pointer: u64) -> Self {
        let raw = (marked as u64)
            | (((page_type as u64) & 0b11) << 1)
            | (((block as u64) & Self::BLOCK_LOW_MASK) << 3)
            | (((pointer >> 12) & Self::PAGE_MASK) << 12)
            | ((((block as u64) >> 9) & Self::BLOCK_HIGH_MASK) << 57);
        Self(raw)
    }

    /// Construct a snapshot from an already loaded raw word.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Return the packed 64-bit representation.
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Decode all fields using the same masks as the C++ bit-field type.
    pub const fn data(self) -> RawPageEntry {
        let page_type = match ((self.0 >> 1) & 0b11) as u8 {
            0 => PageType::Unmapped,
            1 => PageType::Memory,
            2 => PageType::DebugMemory,
            _ => PageType::RasterizerCachedMemory,
        };
        let block_low = (self.0 >> 3) & Self::BLOCK_LOW_MASK;
        let block_high = (self.0 >> 57) & Self::BLOCK_HIGH_MASK;
        RawPageEntry {
            marked: self.0 & 1 != 0,
            page_type,
            block: (block_low | (block_high << 9)) as u16,
            page: (self.0 >> 12) & Self::PAGE_MASK,
        }
    }

    /// Return the sign-extended page pointer, or zero for a marked entry unless
    /// `ignore_marked` is true.
    pub const fn pointer(self, ignore_marked: bool) -> u64 {
        let data = self.data();
        if data.marked && !ignore_marked {
            return 0;
        }
        (((data.page << (64 - 44)) as i64) >> (64 - 44 - 12)) as u64
    }

    /// Return the mapping type.
    pub const fn page_type(self) -> PageType {
        self.data().page_type
    }

    /// Return the 16-bit block identifier.
    pub const fn block(self) -> u16 {
        self.data().block
    }

    /// Return pointer, type, and block from the same immutable snapshot.
    pub const fn pointer_type_block(self, ignore_marked: bool) -> (u64, PageType, u16) {
        let data = self.data();
        let pointer = if data.marked && !ignore_marked {
            0
        } else {
            (((data.page << (64 - 44)) as i64) >> (64 - 44 - 12)) as u64
        };
        (pointer, data.page_type, data.block)
    }
}

/// Invalid address-space geometry or a sparse-storage failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTableError {
    InvalidGeometry {
        address_space_width_in_bits: usize,
        page_size_in_bits: usize,
    },
    Sparse(SparseVectorError),
}

impl fmt::Display for PageTableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGeometry {
                address_space_width_in_bits,
                page_size_in_bits,
            } => write!(
                f,
                "invalid page-table geometry: address width {address_space_width_in_bits}, page size bits {page_size_in_bits}"
            ),
            Self::Sparse(error) => write!(f, "page-table sparse storage failed: {error}"),
        }
    }
}

impl std::error::Error for PageTableError {}

impl From<SparseVectorError> for PageTableError {
    fn from(value: SparseVectorError) -> Self {
        Self::Sparse(value)
    }
}

/// Sparse page table with atomic packed entries.
pub struct PageTable {
    entries: SparseAtomicU64Vector,
    fastmem_arena: usize,
    current_address_space_width_in_bits: usize,
    current_page_bits: usize,
}

impl PageTable {
    /// Attribute mask and sign-bit position from the C++ implementation.
    pub const ATTRIBUTE_MASK: u64 = ((1_u64 << 44) - 1) << 12;
    pub const SIGN_BIT: usize = 44 + 12 - 1;

    /// Create an empty table.
    pub fn new() -> Result<Self, PageTableError> {
        Ok(Self {
            entries: SparseAtomicU64Vector::with_len(0)?,
            fastmem_arena: 0,
            current_address_space_width_in_bits: 0,
            current_page_bits: 0,
        })
    }

    /// Resize the table to `2^(address_space_width - page_size_bits)` entries.
    /// A length change clears all entries; an identical length is a no-op,
    /// matching `SparseLargeVector::ResizeAndClear`.
    pub fn resize(
        &mut self,
        address_space_width_in_bits: usize,
        page_size_in_bits: usize,
    ) -> Result<(), PageTableError> {
        if address_space_width_in_bits == 0
            || address_space_width_in_bits > usize::BITS as usize
            || page_size_in_bits > address_space_width_in_bits
        {
            return Err(PageTableError::InvalidGeometry {
                address_space_width_in_bits,
                page_size_in_bits,
            });
        }
        let shift = address_space_width_in_bits - page_size_in_bits;
        if shift >= usize::BITS as usize {
            return Err(PageTableError::InvalidGeometry {
                address_space_width_in_bits,
                page_size_in_bits,
            });
        }
        let count = 1_usize
            .checked_shl(shift as u32)
            .ok_or(PageTableError::InvalidGeometry {
                address_space_width_in_bits,
                page_size_in_bits,
            })?;
        self.entries.resize_and_clear(count)?;
        self.current_address_space_width_in_bits = address_space_width_in_bits;
        self.current_page_bits = page_size_in_bits;
        Ok(())
    }

    /// Return the number of page entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Load and decode an entry atomically.
    pub fn entry(&self, index: usize) -> Option<PageEntryData> {
        self.entries
            .load(index, Ordering::Relaxed)
            .map(PageEntryData::from_raw)
    }

    /// Store a complete packed entry atomically.
    pub fn store(&self, index: usize, entry: PageEntryData) -> Result<(), PageTableError> {
        self.entries.store(index, entry.raw(), Ordering::SeqCst)?;
        Ok(())
    }

    /// Mark a page as rasterizer-cached, preserving the C++ `fetch_or(0b111)`.
    pub fn mark_rasterizer_cached(&self, index: usize) -> Result<(), PageTableError> {
        self.entries.fetch_or(index, 0b111, Ordering::SeqCst)?;
        Ok(())
    }

    /// Store a marked debug-memory entry.
    pub fn mark_debug(&self, index: usize, pointer: u64, block: u16) -> Result<(), PageTableError> {
        self.store(
            index,
            PageEntryData::new(true, PageType::DebugMemory, block, pointer),
        )
    }

    /// Commit pages intersecting an entry range.
    pub fn commit_region(&mut self, start: usize, end: usize) -> Result<(), PageTableError> {
        self.entries.commit_region(start, end)?;
        Ok(())
    }

    /// Return the committed state of the page containing an entry.
    pub fn is_committed(&self, index: usize) -> Option<bool> {
        self.entries.is_committed(index)
    }

    /// Set the fast-memory arena base pointer as an address-sized integer.
    pub fn set_fastmem_arena(&mut self, address: usize) {
        self.fastmem_arena = address;
    }

    /// Return the fast-memory arena base address.
    pub fn fastmem_arena(&self) -> usize {
        self.fastmem_arena
    }

    /// Return the configured address-space width.
    pub fn address_space_width_in_bits(&self) -> usize {
        self.current_address_space_width_in_bits
    }

    /// Return the configured page-size exponent.
    pub fn page_size_in_bits(&self) -> usize {
        self.current_page_bits
    }
}

#[cfg(test)]
mod tests {
    use super::{PageEntryData, PageTable, PageTableError, PageType};

    #[test]
    fn packed_fields_match_cpp_bit_layout_and_sign_extension() {
        let pointer = 0xffff_8000_1234_5000;
        let entry = PageEntryData::new(true, PageType::RasterizerCachedMemory, 0xabcd, pointer);
        let expected = 1_u64
            | (0b11_u64 << 1)
            | ((0x1cd_u64) << 3)
            | (((pointer >> 12) & ((1_u64 << 45) - 1)) << 12)
            | (0x55_u64 << 57);
        assert_eq!(entry.raw(), expected);
        assert!(entry.data().marked);
        assert_eq!(entry.page_type(), PageType::RasterizerCachedMemory);
        assert_eq!(entry.block(), 0xabcd);
        assert_eq!(entry.pointer(false), 0);
        assert_eq!(entry.pointer(true), pointer);
        assert_eq!(
            entry.pointer_type_block(true),
            (pointer, PageType::RasterizerCachedMemory, 0xabcd)
        );
    }

    #[test]
    fn page_table_preserves_atomic_entry_operations_and_resize_semantics() {
        let mut table = PageTable::new().unwrap();
        table.resize(16, 12).unwrap();
        assert_eq!(table.len(), 16);

        let entry = PageEntryData::new(false, PageType::Memory, 0x12, 0x1234_5000);
        table.store(3, entry).unwrap();
        assert_eq!(table.entry(3), Some(entry));
        table.mark_rasterizer_cached(3).unwrap();
        let marked = table.entry(3).unwrap();
        assert!(marked.data().marked);
        assert_eq!(marked.page_type(), PageType::RasterizerCachedMemory);
        assert_eq!(marked.pointer(true), 0x1234_5000);

        table.resize(16, 12).unwrap();
        assert_eq!(table.entry(3), Some(marked));
        table.resize(17, 12).unwrap();
        assert_eq!(table.len(), 32);
        assert_eq!(table.entry(3), Some(PageEntryData::from_raw(0)));
        assert_eq!(table.address_space_width_in_bits(), 17);
        assert_eq!(table.page_size_in_bits(), 12);
    }

    #[test]
    fn debug_entries_and_fastmem_metadata_are_preserved() {
        let mut table = PageTable::new().unwrap();
        table.resize(16, 12).unwrap();
        table.mark_debug(2, 0x1234_5000, 0xcafe).unwrap();
        let entry = table.entry(2).unwrap();
        assert_eq!(entry.page_type(), PageType::DebugMemory);
        assert_eq!(entry.block(), 0xcafe);
        assert_eq!(entry.pointer(false), 0);
        assert_eq!(entry.pointer(true), 0x1234_5000);
        table.set_fastmem_arena(0xfeed_0000);
        assert_eq!(table.fastmem_arena(), 0xfeed_0000);
    }

    #[test]
    fn invalid_geometry_and_out_of_bounds_are_explicit() {
        let mut table = PageTable::new().unwrap();
        assert!(matches!(
            table.resize(8, 9),
            Err(PageTableError::InvalidGeometry { .. })
        ));
        assert!(matches!(
            table.resize(64, 0),
            Err(PageTableError::InvalidGeometry { .. })
        ));
        table.resize(8, 8).unwrap();
        assert_eq!(table.len(), 1);
        assert_eq!(table.entry(1), None);
        assert!(table.mark_rasterizer_cached(1).is_err());
    }
}
