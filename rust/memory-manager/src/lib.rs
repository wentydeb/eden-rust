// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2021 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

//! Incremental Rust port of Eden's video MemoryManager mapping and block traversal.
//!
//! This crate models packed free/reserved/mapped entry state, sparse small- and
//! big-page backing tables, GPU-to-CPU translation, PTE kind tracking, and
//! page-by-page block reads/writes through a backend trait. Physical-memory and
//! rasterizer/cache providers still need a runtime FFI adapter; other emulator
//! subsystems remain outside this incremental port.

pub mod pte_kind;
pub use pte_kind::PteKind;

use eden_multi_level_page_table::{MultiLevelPageTable, MultiLevelPageTableError};
use eden_range_map::{InvalidRange, RangeMap};
use eden_sparse_large_vector::{SparseLargeVector, SparseVectorError};
use std::fmt;

const CPU_PAGE_BITS: usize = 12;
const ENTRIES_PER_STATE_WORD: usize = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum EntryType {
    Free = 0,
    Reserved = 1,
    Mapped = 2,
}

/// Backend services used by the Rust-owned GPU block read/write algorithms.
/// A runtime adapter can initially forward these operations to Eden's existing
/// physical-memory manager and rasterizer, then replace that adapter in Rust.
pub trait MemoryBackend {
    fn flush_region(&mut self, device_address: u64, size: usize, cache_type: u32);
    fn invalidate_region(&mut self, device_address: u64, size: usize, cache_type: u32);
    fn read_block(&mut self, device_address: u64, destination: &mut [u8]);
    fn write_block(&mut self, device_address: u64, source: &[u8]);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryManagerError {
    InvalidGeometry,
    AddressOverflow,
    AddressOutOfRange,
    MisalignedRange,
    SmallPageTableDisabled,
    EntryOutOfRange,
    Sparse(SparseVectorError),
    MultiLevel(MultiLevelPageTableError),
    KindMap(InvalidRange),
}

impl fmt::Display for MemoryManagerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGeometry => write!(f, "invalid GPU memory-manager geometry"),
            Self::AddressOverflow => write!(f, "GPU memory range overflowed"),
            Self::AddressOutOfRange => write!(f, "GPU memory range exceeds address space"),
            Self::MisalignedRange => write!(f, "GPU memory range is not page aligned"),
            Self::SmallPageTableDisabled => write!(f, "small-page table is disabled"),
            Self::EntryOutOfRange => write!(f, "GPU page-table entry is out of range"),
            Self::Sparse(error) => write!(f, "sparse GPU table operation failed: {error}"),
            Self::MultiLevel(error) => write!(f, "multi-level GPU table operation failed: {error}"),
            Self::KindMap(error) => write!(f, "GPU page-kind range update failed: {error}"),
        }
    }
}

impl std::error::Error for MemoryManagerError {}

impl From<SparseVectorError> for MemoryManagerError {
    fn from(value: SparseVectorError) -> Self {
        Self::Sparse(value)
    }
}

impl From<MultiLevelPageTableError> for MemoryManagerError {
    fn from(value: MultiLevelPageTableError) -> Self {
        Self::MultiLevel(value)
    }
}

impl From<InvalidRange> for MemoryManagerError {
    fn from(value: InvalidRange) -> Self {
        Self::KindMap(value)
    }
}

/// Sparse translation tables plus the packed page allocation state.
pub struct MemoryManager {
    address_space_bits: usize,
    address_space_size: u64,
    page_bits: usize,
    big_page_bits: usize,
    page_size: u64,
    big_page_size: u64,
    page_mask: u64,
    big_page_mask: u64,
    page_table_mask: usize,
    big_page_table_mask: usize,
    page_table: MultiLevelPageTable<u32>,
    big_page_table: SparseLargeVector<u32>,
    entries: Vec<u64>,
    big_entries: Vec<u64>,
    big_page_continuity: Vec<u64>,
    kind_map: RangeMap<PteKind>,
}

impl MemoryManager {
    /// Create a mapping table using the same default GPU address geometry as
    /// Eden's C++ MemoryManager (40 address bits, 4 KiB/64 KiB pages).
    pub fn new() -> Result<Self, MemoryManagerError> {
        Self::with_geometry(40, 16, 12)
    }

    /// Create a manager for a given address-space width and page exponents.
    pub fn with_geometry(
        address_space_bits: usize,
        big_page_bits: usize,
        page_bits: usize,
    ) -> Result<Self, MemoryManagerError> {
        if address_space_bits == 0
            || address_space_bits >= u64::BITS as usize
            || page_bits < CPU_PAGE_BITS
            || page_bits >= address_space_bits
            || big_page_bits < page_bits
            || big_page_bits >= address_space_bits
        {
            return Err(MemoryManagerError::InvalidGeometry);
        }
        let page_table_bits = address_space_bits - page_bits;
        let big_page_table_bits = address_space_bits - big_page_bits;
        let page_count = 1_usize
            .checked_shl(page_table_bits as u32)
            .ok_or(MemoryManagerError::InvalidGeometry)?;
        let big_page_count = 1_usize
            .checked_shl(big_page_table_bits as u32)
            .ok_or(MemoryManagerError::InvalidGeometry)?;
        let page_table_mask = page_count - 1;
        let big_page_table_mask = big_page_count - 1;
        let state_word_count = page_count.div_ceil(ENTRIES_PER_STATE_WORD);
        let big_state_word_count = big_page_count.div_ceil(ENTRIES_PER_STATE_WORD);

        // This reproduces the C++ MemoryManager constructor's first-level
        // geometry, which reserves 38 high address bits for the backing table.
        let first_level_bits = address_space_bits
            .checked_add(page_bits)
            .and_then(|bits| bits.checked_sub(38))
            .filter(|bits| *bits > 0 && *bits < address_space_bits)
            .ok_or(MemoryManagerError::InvalidGeometry)?;
        let page_table = MultiLevelPageTable::new(
            address_space_bits,
            first_level_bits,
            if page_bits != big_page_bits {
                page_bits
            } else {
                0
            },
        )?;
        let big_page_table = SparseLargeVector::<u32>::with_len(big_page_count)?;

        Ok(Self {
            address_space_bits,
            address_space_size: 1_u64 << address_space_bits,
            page_bits,
            big_page_bits,
            page_size: 1_u64 << page_bits,
            big_page_size: 1_u64 << big_page_bits,
            page_mask: (1_u64 << page_bits) - 1,
            big_page_mask: (1_u64 << big_page_bits) - 1,
            page_table_mask,
            big_page_table_mask,
            page_table,
            big_page_table,
            entries: vec![0; state_word_count],
            big_entries: vec![0; big_state_word_count],
            big_page_continuity: vec![0; big_page_count.div_ceil(64)],
            kind_map: RangeMap::new(PteKind::INVALID),
        })
    }

    /// Mark a region mapped and store its device-address backing.
    pub fn map(
        &mut self,
        gpu_address: u64,
        device_address: u64,
        size: usize,
        big_pages: bool,
    ) -> Result<(), MemoryManagerError> {
        self.map_with_kind(
            gpu_address,
            device_address,
            size,
            PteKind::INVALID,
            big_pages,
        )
    }

    /// Map pages and assign the C++ `PTEKind` to the half-open GPU interval.
    pub fn map_with_kind(
        &mut self,
        gpu_address: u64,
        device_address: u64,
        size: usize,
        kind: PteKind,
        big_pages: bool,
    ) -> Result<(), MemoryManagerError> {
        self.validate_region(gpu_address, size, big_pages)?;
        if size == 0 {
            return Ok(());
        }
        if !big_pages && self.page_bits == self.big_page_bits {
            return Err(MemoryManagerError::SmallPageTableDisabled);
        }
        if !big_pages {
            self.page_table.reserve_range(gpu_address, size)?;
        }
        let step = if big_pages {
            self.big_page_size
        } else {
            self.page_size
        };
        let mut offset = 0_u64;
        while offset < size as u64 {
            let gpu = gpu_address + offset;
            let device = device_address + offset;
            let index = self.page_index(gpu, big_pages);
            self.set_entry(gpu, big_pages, EntryType::Mapped)?;
            if big_pages {
                self.big_page_table
                    .set(index, (device >> CPU_PAGE_BITS) as u32)?;
            } else {
                self.page_table
                    .set(index, (device >> CPU_PAGE_BITS) as u32)?;
            }
            offset += step;
        }
        self.kind_map
            .map_range(gpu_address, gpu_address + size as u64, kind)?;
        Ok(())
    }

    /// Mark a region reserved without assigning device memory.
    pub fn map_sparse(
        &mut self,
        gpu_address: u64,
        size: usize,
        big_pages: bool,
    ) -> Result<(), MemoryManagerError> {
        self.validate_region(gpu_address, size, big_pages)?;
        if size == 0 {
            return Ok(());
        }
        let step = if big_pages {
            self.big_page_size
        } else {
            self.page_size
        };
        let mut offset = 0_u64;
        while offset < size as u64 {
            self.set_entry(gpu_address + offset, big_pages, EntryType::Reserved)?;
            offset += step;
        }
        self.kind_map
            .map_range(gpu_address, gpu_address + size as u64, PteKind::INVALID)?;
        Ok(())
    }

    /// Mark big-page and small-page metadata free at their respective strides,
    /// matching the C++ `BigPageTableOp` and `PageTableOp` loops.
    pub fn unmap(&mut self, gpu_address: u64, size: usize) -> Result<(), MemoryManagerError> {
        if size == 0 {
            return Ok(());
        }
        self.validate_region(gpu_address, size, false)?;
        let mut offset = 0_u64;
        while offset < size as u64 {
            self.set_entry(gpu_address + offset, true, EntryType::Free)?;
            offset += self.big_page_size;
        }
        if self.page_bits != self.big_page_bits {
            let mut small_offset = 0_u64;
            while small_offset < size as u64 {
                self.set_entry(gpu_address + small_offset, false, EntryType::Free)?;
                small_offset += self.page_size;
            }
        }
        self.kind_map
            .map_range(gpu_address, gpu_address + size as u64, PteKind::INVALID)?;
        Ok(())
    }

    /// Translate a GPU virtual address using the C++ lookup precedence:
    /// mapped big page first, then mapped small page.
    pub fn gpu_to_cpu_address(&self, gpu_address: u64) -> Option<u64> {
        if gpu_address >= self.address_space_size {
            return None;
        }
        let big_index = self.page_index(gpu_address, true);
        if self.get_entry(gpu_address, true) == Some(EntryType::Mapped) {
            let page_base =
                u64::from(*self.big_page_table.get_or_default(big_index)?) << CPU_PAGE_BITS;
            return Some(page_base + (gpu_address & self.big_page_mask));
        }
        if self.page_bits == self.big_page_bits
            || self.get_entry(gpu_address, false) != Some(EntryType::Mapped)
        {
            return None;
        }
        let small_index = self.page_index(gpu_address, false);
        let page_base = u64::from(self.page_table.get(small_index)?) << CPU_PAGE_BITS;
        Some(page_base + (gpu_address & self.page_mask))
    }

    /// Find the first mapped page backing touched by an interval, matching the
    /// C++ `GpuToCpuAddress(addr, size)` overload (which returns that page base).
    pub fn gpu_to_cpu_address_in_range(&self, gpu_address: u64, size: usize) -> Option<u64> {
        let end = gpu_address.checked_add(size as u64)?;
        let rounded_end = end.checked_add(self.page_size - 1)?;
        let page_last = rounded_end >> self.page_bits;
        let mut page_index = gpu_address >> self.page_bits;
        while page_index < page_last {
            let page_address = page_index << self.page_bits;
            if let Some(device_address) = self.gpu_to_cpu_address(page_address) {
                return Some(device_address);
            }
            page_index += 1;
        }
        None
    }

    pub fn entry_type(&self, gpu_address: u64, big_page: bool) -> Option<EntryType> {
        if gpu_address >= self.address_space_size {
            return None;
        }
        self.get_entry(gpu_address, big_page)
    }

    /// Set one packed allocation-state entry. The C++ runtime uses this during
    /// its per-page mapping loop so callbacks observe intermediate state changes.
    pub fn set_entry_type(
        &mut self,
        gpu_address: u64,
        big_page: bool,
        entry_type: EntryType,
    ) -> Result<(), MemoryManagerError> {
        if gpu_address >= self.address_space_size {
            return Err(MemoryManagerError::AddressOutOfRange);
        }
        self.set_entry(gpu_address, big_page, entry_type)
    }

    /// Store the C++-computed backing contiguity flag for one big GPU page.
    pub fn set_big_page_continuous(
        &mut self,
        gpu_address: u64,
        continuous: bool,
    ) -> Result<(), MemoryManagerError> {
        if gpu_address >= self.address_space_size {
            return Err(MemoryManagerError::AddressOutOfRange);
        }
        let index = self.page_index(gpu_address, true);
        let word = self
            .big_page_continuity
            .get_mut(index / 64)
            .ok_or(MemoryManagerError::EntryOutOfRange)?;
        let mask = 1_u64 << (index % 64);
        if continuous {
            *word |= mask;
        } else {
            *word &= !mask;
        }
        Ok(())
    }

    pub fn is_big_page_continuous(&self, gpu_address: u64) -> Option<bool> {
        if gpu_address >= self.address_space_size {
            return None;
        }
        let index = self.page_index(gpu_address, true);
        self.big_page_continuity
            .get(index / 64)
            .map(|word| word & (1_u64 << (index % 64)) != 0)
    }

    /// Return the `PTEKind` assigned to a GPU address, or `INVALID` outside
    /// mapped intervals, matching the C++ `GetPageKind` contract.
    pub fn get_page_kind(&self, gpu_address: u64) -> PteKind {
        self.kind_map.get_value_at(gpu_address)
    }

    /// Return the contiguous byte count for the current page-kind layout.
    /// The C++ implementation currently ignores its `max_size` argument.
    pub fn get_memory_layout_size(&self, gpu_address: u64, _max_size: usize) -> usize {
        self.kind_map.get_continuous_size_from(gpu_address) as usize
    }

    /// Read a GPU range through a backend, with Rust owning page classification,
    /// sparse-page handling, cache ordering, and destination advancement.
    pub fn read_block_with_backend<B: MemoryBackend>(
        &self,
        gpu_address: u64,
        destination: &mut [u8],
        cache_type: u32,
        unsafe_access: bool,
        backend: &mut B,
    ) -> Result<(), MemoryManagerError> {
        let mut output_offset = 0;
        self.visit_segments(
            gpu_address,
            destination.len(),
            |segment_gpu, size, state| {
                let output = &mut destination[output_offset..output_offset + size];
                if state == EntryType::Mapped {
                    let device_address = self.gpu_to_cpu_address(segment_gpu).unwrap_or(0);
                    if !unsafe_access {
                        backend.flush_region(device_address, size, cache_type);
                    }
                    backend.read_block(device_address, output);
                } else {
                    output.fill(0);
                }
                output_offset += size;
            },
        )
    }

    /// Write a GPU range through a backend, skipping reserved/free mappings and
    /// invalidating mapped destination ranges before the physical-memory write.
    pub fn write_block_with_backend<B: MemoryBackend>(
        &self,
        gpu_address: u64,
        source: &[u8],
        cache_type: u32,
        unsafe_access: bool,
        backend: &mut B,
    ) -> Result<(), MemoryManagerError> {
        let mut input_offset = 0;
        self.visit_segments(gpu_address, source.len(), |segment_gpu, size, state| {
            if state == EntryType::Mapped {
                let device_address = self.gpu_to_cpu_address(segment_gpu).unwrap_or(0);
                if !unsafe_access {
                    backend.invalidate_region(device_address, size, cache_type);
                }
                backend.write_block(device_address, &source[input_offset..input_offset + size]);
            }
            input_offset += size;
        })
    }

    fn visit_segments(
        &self,
        gpu_address: u64,
        size: usize,
        mut visit: impl FnMut(u64, usize, EntryType),
    ) -> Result<(), MemoryManagerError> {
        if size == 0 {
            return Ok(());
        }
        let end = gpu_address
            .checked_add(size as u64)
            .ok_or(MemoryManagerError::AddressOverflow)?;
        if end > self.address_space_size {
            return Err(MemoryManagerError::AddressOutOfRange);
        }
        let mut current = gpu_address;
        while current < end {
            let big_end = (((current >> self.big_page_bits) + 1) << self.big_page_bits).min(end);
            match self.get_entry(current, true).unwrap_or(EntryType::Free) {
                EntryType::Mapped => {
                    visit(current, (big_end - current) as usize, EntryType::Mapped);
                    current = big_end;
                }
                EntryType::Reserved => {
                    visit(current, (big_end - current) as usize, EntryType::Reserved);
                    current = big_end;
                }
                EntryType::Free if self.page_bits == self.big_page_bits => {
                    visit(current, (big_end - current) as usize, EntryType::Free);
                    current = big_end;
                }
                EntryType::Free => {
                    while current < big_end {
                        let small_end =
                            (((current >> self.page_bits) + 1) << self.page_bits).min(big_end);
                        let state = self.get_entry(current, false).unwrap_or(EntryType::Free);
                        visit(current, (small_end - current) as usize, state);
                        current = small_end;
                    }
                }
            }
        }
        Ok(())
    }

    /// Check whether the range can be accessed directly through one host pointer,
    /// preserving the current C++ `IsGranularRange` page-boundary behavior.
    pub fn is_granular_range(&self, gpu_address: u64, size: usize) -> bool {
        let small_page_mask = self.page_size - 1;
        let fits_small_page =
            (gpu_address & small_page_mask).wrapping_add(size as u64) <= self.page_size;
        if self.get_entry(gpu_address, true) == Some(EntryType::Mapped) {
            let index = self.page_index(gpu_address, true) as u64;
            if self.is_big_page_continuous(gpu_address) == Some(true) {
                // Keep the upstream C++ expression's existing index/mask semantics exactly.
                return (index & self.big_page_mask).wrapping_add(size as u64)
                    <= self.big_page_size;
            }
            return fits_small_page;
        }
        self.get_entry(gpu_address, false) == Some(EntryType::Mapped) && fits_small_page
    }

    /// Check whether every byte in a GPU interval is mapped. A free big-page
    /// entry falls back to small-page metadata; a reserved big page does not.
    pub fn is_fully_mapped_range(&self, gpu_address: u64, size: usize) -> bool {
        let Some(end) = gpu_address.checked_add(size as u64) else {
            return false;
        };
        if end > self.address_space_size {
            return false;
        }
        let mut current = gpu_address;
        while current < end {
            let big_end = (((current >> self.big_page_bits) + 1) << self.big_page_bits).min(end);
            match self.get_entry(current, true) {
                Some(EntryType::Mapped) => current = big_end,
                Some(EntryType::Reserved) | None => return false,
                Some(EntryType::Free) => {
                    if self.page_bits == self.big_page_bits {
                        return false;
                    }
                    while current < big_end {
                        if self.get_entry(current, false) != Some(EntryType::Mapped) {
                            return false;
                        }
                        current =
                            (((current >> self.page_bits) + 1) << self.page_bits).min(big_end);
                    }
                }
            }
        }
        true
    }

    /// Check whether the GPU interval maps to one contiguous device-address
    /// interval, following the C++ big-page-first and small-page fallback path.
    pub fn is_continuous_range(&self, gpu_address: u64, size: usize) -> bool {
        let Some(end) = gpu_address.checked_add(size as u64) else {
            return false;
        };
        if end > self.address_space_size {
            return false;
        }
        let mut current = gpu_address;
        let mut expected_cpu = None;
        while current < end {
            let big_end = (((current >> self.big_page_bits) + 1) << self.big_page_bits).min(end);
            match self.get_entry(current, true) {
                Some(EntryType::Mapped) => {
                    if !continuous_segment(self, current, big_end - current, &mut expected_cpu) {
                        return false;
                    }
                    current = big_end;
                }
                Some(EntryType::Reserved) | None => return false,
                Some(EntryType::Free) => {
                    if self.page_bits == self.big_page_bits {
                        return false;
                    }
                    while current < big_end {
                        if self.get_entry(current, false) != Some(EntryType::Mapped) {
                            return false;
                        }
                        let page_end =
                            (((current >> self.page_bits) + 1) << self.page_bits).min(big_end);
                        if !continuous_segment(self, current, page_end - current, &mut expected_cpu)
                        {
                            return false;
                        }
                        current = page_end;
                    }
                }
            }
        }
        true
    }

    /// Return the longest mapped, physically contiguous prefix of an interval,
    /// following C++ `MaxContinuousRange` big-page-first traversal.
    pub fn max_continuous_range(&self, gpu_address: u64, size: usize) -> usize {
        let Some(end) = gpu_address.checked_add(size as u64) else {
            return 0;
        };
        if end > self.address_space_size {
            return 0;
        }
        let mut current = gpu_address;
        let mut expected_device = None;
        let mut total = 0_usize;
        while current < end {
            let big_end = (((current >> self.big_page_bits) + 1) << self.big_page_bits).min(end);
            match self.get_entry(current, true) {
                Some(EntryType::Mapped) => {
                    let Some(device) = self.gpu_to_cpu_address(current) else {
                        break;
                    };
                    if expected_device.is_some_and(|expected| expected != device) {
                        break;
                    }
                    let length = (big_end - current) as usize;
                    total += length;
                    expected_device = Some(device + length as u64);
                    current = big_end;
                }
                Some(EntryType::Reserved) | None => break,
                Some(EntryType::Free) => {
                    if self.page_bits == self.big_page_bits {
                        break;
                    }
                    while current < big_end {
                        if self.get_entry(current, false) != Some(EntryType::Mapped) {
                            return total;
                        }
                        let page_end =
                            (((current >> self.page_bits) + 1) << self.page_bits).min(big_end);
                        let Some(device) = self.gpu_to_cpu_address(current) else {
                            return total;
                        };
                        if expected_device.is_some_and(|expected| expected != device) {
                            return total;
                        }
                        let length = (page_end - current) as usize;
                        total += length;
                        expected_device = Some(device + length as u64);
                        current = page_end;
                    }
                }
            }
        }
        total
    }

    /// Return mapped GPU subranges, merging adjacent segments only when their
    /// device backing is contiguous, as in C++ `GetSubmappedRange`.
    pub fn get_submapped_ranges(
        &self,
        gpu_address: u64,
        size: usize,
    ) -> Result<Vec<(u64, usize)>, MemoryManagerError> {
        Ok(self
            .submapped_segments(gpu_address, size)?
            .into_iter()
            .map(|segment| (segment.0, segment.2))
            .collect())
    }

    /// Return the corresponding contiguous device-address subranges, matching
    /// the C++ internal `GetSubmappedRangeImpl<false>` consumer used by unmap.
    pub fn get_submapped_device_ranges(
        &self,
        gpu_address: u64,
        size: usize,
    ) -> Result<Vec<(u64, usize)>, MemoryManagerError> {
        Ok(self
            .submapped_segments(gpu_address, size)?
            .into_iter()
            .map(|segment| (segment.1, segment.2))
            .collect())
    }

    fn submapped_segments(
        &self,
        gpu_address: u64,
        size: usize,
    ) -> Result<Vec<(u64, u64, usize)>, MemoryManagerError> {
        let end = gpu_address
            .checked_add(size as u64)
            .ok_or(MemoryManagerError::AddressOverflow)?;
        if end > self.address_space_size {
            return Err(MemoryManagerError::AddressOutOfRange);
        }
        let mut result = Vec::new();
        let mut active: Option<(u64, u64, usize)> = None;
        let mut current = gpu_address;
        while current < end {
            let big_end = (((current >> self.big_page_bits) + 1) << self.big_page_bits).min(end);
            match self.get_entry(current, true) {
                Some(EntryType::Mapped) => {
                    append_submapped_segment(
                        &mut result,
                        &mut active,
                        current,
                        self.gpu_to_cpu_address(current)
                            .ok_or(MemoryManagerError::EntryOutOfRange)?,
                        (big_end - current) as usize,
                    );
                    current = big_end;
                }
                Some(EntryType::Reserved) | None => {
                    flush_submapped_segment(&mut result, &mut active);
                    current = big_end;
                }
                Some(EntryType::Free) => {
                    if self.page_bits == self.big_page_bits {
                        flush_submapped_segment(&mut result, &mut active);
                        current = big_end;
                        continue;
                    }
                    while current < big_end {
                        let page_end =
                            (((current >> self.page_bits) + 1) << self.page_bits).min(big_end);
                        if self.get_entry(current, false) == Some(EntryType::Mapped) {
                            let device = self
                                .gpu_to_cpu_address(current)
                                .ok_or(MemoryManagerError::EntryOutOfRange)?;
                            append_submapped_segment(
                                &mut result,
                                &mut active,
                                current,
                                device,
                                (page_end - current) as usize,
                            );
                        } else {
                            flush_submapped_segment(&mut result, &mut active);
                        }
                        current = page_end;
                    }
                }
            }
        }
        flush_submapped_segment(&mut result, &mut active);
        Ok(result)
    }

    pub const fn address_space_bits(&self) -> usize {
        self.address_space_bits
    }

    pub const fn page_size(&self) -> u64 {
        self.page_size
    }

    pub const fn big_page_size(&self) -> u64 {
        self.big_page_size
    }

    fn validate_region(
        &self,
        gpu_address: u64,
        size: usize,
        big_pages: bool,
    ) -> Result<(), MemoryManagerError> {
        let end = gpu_address
            .checked_add(size as u64)
            .ok_or(MemoryManagerError::AddressOverflow)?;
        if end > self.address_space_size {
            return Err(MemoryManagerError::AddressOutOfRange);
        }
        let alignment = if big_pages {
            self.big_page_size
        } else {
            self.page_size
        };
        if gpu_address & (alignment - 1) != 0 || (size as u64) & (alignment - 1) != 0 {
            return Err(MemoryManagerError::MisalignedRange);
        }
        Ok(())
    }

    fn page_index(&self, gpu_address: u64, big_page: bool) -> usize {
        if big_page {
            ((gpu_address >> self.big_page_bits) as usize) & self.big_page_table_mask
        } else {
            ((gpu_address >> self.page_bits) as usize) & self.page_table_mask
        }
    }

    fn get_entry(&self, gpu_address: u64, big_page: bool) -> Option<EntryType> {
        let index = self.page_index(gpu_address, big_page);
        let words = if big_page {
            &self.big_entries
        } else {
            &self.entries
        };
        let word = *words.get(index / ENTRIES_PER_STATE_WORD)?;
        let shift = (index % ENTRIES_PER_STATE_WORD) * 2;
        match (word >> shift) & 0b11 {
            0 => Some(EntryType::Free),
            1 => Some(EntryType::Reserved),
            2 => Some(EntryType::Mapped),
            _ => None,
        }
    }

    fn set_entry(
        &mut self,
        gpu_address: u64,
        big_page: bool,
        entry_type: EntryType,
    ) -> Result<(), MemoryManagerError> {
        let index = self.page_index(gpu_address, big_page);
        let words = if big_page {
            &mut self.big_entries
        } else {
            &mut self.entries
        };
        let word = words
            .get_mut(index / ENTRIES_PER_STATE_WORD)
            .ok_or(MemoryManagerError::EntryOutOfRange)?;
        let shift = (index % ENTRIES_PER_STATE_WORD) * 2;
        let mask = 0b11_u64 << shift;
        *word = (*word & !mask) | ((entry_type as u64) << shift);
        Ok(())
    }
}

fn append_submapped_segment(
    output: &mut Vec<(u64, u64, usize)>,
    active: &mut Option<(u64, u64, usize)>,
    gpu_address: u64,
    device_address: u64,
    size: usize,
) {
    if let Some(segment) = active.as_mut()
        && segment.1.wrapping_add(segment.2 as u64) == device_address
    {
        segment.2 += size;
        return;
    }
    flush_submapped_segment(output, active);
    *active = Some((gpu_address, device_address, size));
}

fn flush_submapped_segment(
    output: &mut Vec<(u64, u64, usize)>,
    active: &mut Option<(u64, u64, usize)>,
) {
    if let Some(segment) = active.take() {
        output.push(segment);
    }
}

fn continuous_segment(
    manager: &MemoryManager,
    gpu_address: u64,
    size: u64,
    expected_cpu: &mut Option<u64>,
) -> bool {
    let Some(cpu_address) = manager.gpu_to_cpu_address(gpu_address) else {
        return false;
    };
    if expected_cpu.is_some_and(|expected| expected != cpu_address) {
        return false;
    }
    *expected_cpu = Some(cpu_address.wrapping_add(size));
    true
}

#[cfg(test)]
mod tests {
    use super::{EntryType, MemoryBackend, MemoryManager, MemoryManagerError, PteKind};

    fn manager() -> MemoryManager {
        // 32 + 12 - 38 = 6 first-level bits, matching the C++ geometry formula.
        MemoryManager::with_geometry(32, 16, 12).unwrap()
    }

    #[derive(Default)]
    struct FakeMemoryBackend {
        bytes: Vec<u8>,
        flushes: Vec<(u64, usize, u32)>,
        invalidations: Vec<(u64, usize, u32)>,
    }

    impl MemoryBackend for FakeMemoryBackend {
        fn flush_region(&mut self, address: u64, size: usize, cache_type: u32) {
            self.flushes.push((address, size, cache_type));
        }

        fn invalidate_region(&mut self, address: u64, size: usize, cache_type: u32) {
            self.invalidations.push((address, size, cache_type));
        }

        fn read_block(&mut self, address: u64, destination: &mut [u8]) {
            let start = address as usize;
            destination.copy_from_slice(&self.bytes[start..start + destination.len()]);
        }

        fn write_block(&mut self, address: u64, source: &[u8]) {
            let start = address as usize;
            self.bytes[start..start + source.len()].copy_from_slice(source);
        }
    }

    #[test]
    fn rust_block_operations_classify_pages_and_preserve_cache_order() {
        let mut manager = manager();
        manager.map(0x1000, 0x4000, 0x1000, false).unwrap();
        manager.map_sparse(0x3000, 0x1000, false).unwrap();
        manager.map(0x1_0000, 0x8_0000, 0x1_0000, true).unwrap();
        let mut backend = FakeMemoryBackend {
            bytes: vec![0; 0x9_0000],
            ..FakeMemoryBackend::default()
        };
        for (index, byte) in backend.bytes[0x4000..0x5000].iter_mut().enumerate() {
            *byte = (index & 0xff) as u8;
        }
        backend.bytes[0x8_0000..0x9_0000].fill(0x5a);

        let mut read = vec![0xff; 0x3002];
        manager
            .read_block_with_backend(0x0fff, &mut read, 7, false, &mut backend)
            .unwrap();
        assert_eq!(read[0], 0);
        assert_eq!(&read[1..0x1001], &backend.bytes[0x4000..0x5000]);
        assert!(read[0x1001..].iter().all(|byte| *byte == 0));
        assert_eq!(backend.flushes, vec![(0x4000, 0x1000, 7)]);

        let mut big_read = [0; 16];
        manager
            .read_block_with_backend(0x1_0040, &mut big_read, 3, true, &mut backend)
            .unwrap();
        assert_eq!(big_read, [0x5a; 16]);
        assert_eq!(backend.flushes.len(), 1);

        let write = vec![0xa5; 0x1000];
        manager
            .write_block_with_backend(0x1000, &write, 9, false, &mut backend)
            .unwrap();
        assert_eq!(&backend.bytes[0x4000..0x5000], &write);
        assert_eq!(backend.invalidations, vec![(0x4000, 0x1000, 9)]);
        manager
            .write_block_with_backend(0x1000, &vec![0x11; 0x1000], 9, true, &mut backend)
            .unwrap();
        assert_eq!(backend.invalidations.len(), 1);
    }

    #[test]
    fn maps_small_pages_and_translates_offsets() {
        let mut manager = manager();
        manager.map(0x2000, 0x80_0000, 0x2000, false).unwrap();
        assert_eq!(manager.entry_type(0x2000, false), Some(EntryType::Mapped));
        assert_eq!(manager.gpu_to_cpu_address(0x2345), Some(0x80_0345));
        assert_eq!(manager.gpu_to_cpu_address(0x3fff), Some(0x80_1fff));
        assert_eq!(
            manager.gpu_to_cpu_address_in_range(0x1000, 0x2000),
            Some(0x80_0000)
        );
        assert_eq!(manager.gpu_to_cpu_address_in_range(0x4000, 0x1000), None);
    }

    #[test]
    fn granular_range_respects_small_and_contiguous_big_page_boundaries() {
        let mut manager = MemoryManager::with_geometry(32, 16, 12).unwrap();
        manager.map(0, 0x80_0000, 0x1_0000, true).unwrap();
        manager.set_big_page_continuous(0, true).unwrap();
        assert!(manager.is_granular_range(0, 0x1_0000));
        assert!(!manager.is_granular_range(0, 0x1_0001));
        manager.map(0x1_0000, 0x90_0000, 0x1000, false).unwrap();
        assert!(manager.is_granular_range(0x1_0000, 0x1000));
        assert!(!manager.is_granular_range(0x1_0000, 0x1001));
        assert!(!manager.is_granular_range(0x2_0000, 1));
    }

    #[test]
    fn range_queries_distinguish_full_mapping_from_physical_contiguity() {
        let mut manager = manager();
        manager.map(0x4000, 0x10_0000, 0x2000, false).unwrap();
        manager.map(0x6000, 0x50_0000, 0x1000, false).unwrap();
        assert!(manager.is_fully_mapped_range(0x4000, 0x3000));
        assert!(manager.is_continuous_range(0x4000, 0x2000));
        assert!(!manager.is_continuous_range(0x4000, 0x3000));
        assert_eq!(manager.max_continuous_range(0x4000, 0x3000), 0x2000);
        assert!(!manager.is_fully_mapped_range(0x4000, 0x4000));
        assert!(manager.is_fully_mapped_range(0x4000, 0));
        assert_eq!(
            manager.get_submapped_ranges(0x4000, 0x4000).unwrap(),
            vec![(0x4000, 0x2000), (0x6000, 0x1000)]
        );
        assert_eq!(
            manager.get_submapped_device_ranges(0x4000, 0x4000).unwrap(),
            vec![(0x10_0000, 0x2000), (0x50_0000, 0x1000)]
        );
    }

    #[test]
    fn big_page_mapping_takes_precedence_over_small_mapping() {
        let mut manager = manager();
        manager.map(0x1_0000, 0x20_0000, 0x1_0000, true).unwrap();
        manager.map(0x1_0000, 0x50_0000, 0x1000, false).unwrap();
        assert_eq!(manager.gpu_to_cpu_address(0x1_2345), Some(0x20_2345));
    }

    #[test]
    fn big_page_continuity_metadata_is_bit_packed_and_addressed_by_page() {
        let mut manager = manager();
        assert_eq!(manager.is_big_page_continuous(0x1_0000), Some(false));
        manager.set_big_page_continuous(0x1_0000, true).unwrap();
        manager.set_big_page_continuous(0x2_0000, true).unwrap();
        manager.set_big_page_continuous(0x1_0000, false).unwrap();
        assert_eq!(manager.is_big_page_continuous(0x1_0000), Some(false));
        assert_eq!(manager.is_big_page_continuous(0x2_0000), Some(true));
        assert_eq!(manager.is_big_page_continuous(1_u64 << 40), None);
    }

    #[test]
    fn pte_kind_tracks_half_open_ranges_and_unmap_restores_invalid() {
        let mut manager = manager();
        manager
            .map_with_kind(0x1_0000, 0x80_0000, 0x1000, PteKind::Z16, false)
            .unwrap();
        assert_eq!(manager.get_page_kind(0x1_0000), PteKind::Z16);
        assert_eq!(manager.get_page_kind(0x1_0fff), PteKind::Z16);
        assert_eq!(manager.get_page_kind(0x1_1000), PteKind::INVALID);
        assert_eq!(manager.get_memory_layout_size(0x1_0000, 0x4000), 0x1000);
        assert_eq!(manager.get_memory_layout_size(0x1_0000, 0x800), 0x1000);
        manager
            .map_with_kind(0x1_1000, 0x90_0000, 0x1000, PteKind::Z16, false)
            .unwrap();
        assert_eq!(manager.get_memory_layout_size(0x1_0000, 0x4000), 0x2000);
        manager.unmap(0x1_0000, 0x1_0000).unwrap();
        assert_eq!(manager.get_page_kind(0x1_0000), PteKind::INVALID);
    }

    #[test]
    fn sparse_reservations_fall_back_to_small_pages_and_unmap_clears_states() {
        let mut manager = manager();
        manager.map_sparse(0x2_0000, 0x1_0000, true).unwrap();
        assert_eq!(
            manager.entry_type(0x2_1000, true),
            Some(EntryType::Reserved)
        );
        assert_eq!(manager.gpu_to_cpu_address(0x2_1000), None);
        assert!(!manager.is_fully_mapped_range(0x2_1000, 0x1000));
        assert!(!manager.is_continuous_range(0x2_1000, 0x1000));
        manager.map(0x2_0000, 0x30_0000, 0x1_0000, false).unwrap();
        assert_eq!(manager.gpu_to_cpu_address(0x2_1000), Some(0x30_1000));
        manager.unmap(0x2_0000, 0x1_0000).unwrap();
        assert_eq!(manager.entry_type(0x2_1000, true), Some(EntryType::Free));
        assert_eq!(manager.entry_type(0x2_f000, false), Some(EntryType::Free));
    }

    #[test]
    fn partial_small_page_unmap_matches_cpp_table_operation_strides() {
        let mut manager = manager();
        manager.map(0x2_0000, 0x30_0000, 0x1_0000, false).unwrap();
        manager.unmap(0x2_1000, 0x1000).unwrap();
        assert_eq!(manager.entry_type(0x2_0000, true), Some(EntryType::Free));
        assert_eq!(manager.entry_type(0x2_0000, false), Some(EntryType::Mapped));
        assert_eq!(manager.entry_type(0x2_1000, false), Some(EntryType::Free));
        assert_eq!(manager.gpu_to_cpu_address(0x2_0000), Some(0x30_0000));
        assert_eq!(manager.gpu_to_cpu_address(0x2_1000), None);
    }

    #[test]
    fn bounds_alignment_and_disabled_small_table_are_checked() {
        let mut manager = manager();
        assert_eq!(
            manager.map(0x2001, 0x8000, 0x1000, false),
            Err(MemoryManagerError::MisalignedRange)
        );
        assert_eq!(
            manager.map(1_u64 << 32, 0, 0x1000, false),
            Err(MemoryManagerError::AddressOutOfRange)
        );
        let mut large_only = MemoryManager::with_geometry(32, 12, 12).unwrap();
        assert_eq!(
            large_only.map(0x1000, 0x8000, 0x1000, false),
            Err(MemoryManagerError::SmallPageTableDisabled)
        );
        assert_eq!(large_only.gpu_to_cpu_address(1_u64 << 32), None);
    }
}
