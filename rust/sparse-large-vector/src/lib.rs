// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2020 yuzu Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Rust adaptation of common.memory:sparse_large_vector. It reserves virtual
// memory and commits/decommits pages on demand on Windows and Linux.

use std::ffi::c_void;
use std::fmt;
use std::marker::PhantomData;
use std::mem::{MaybeUninit, align_of, size_of};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};

/// Contract for types that can safely live in zero-filled and partially
/// zeroed sparse pages.
///
/// # Safety
/// Implementors must be `Copy`, have no invalid bit patterns, and `ZERO` must
/// have the all-zero representation. Their alignment and size must also be
/// compatible with the host page size; the constructor checks that at runtime.
pub unsafe trait SparseValue: Copy + Send + Sync + 'static {
    const ZERO: Self;
}

macro_rules! impl_sparse_value {
    ($($ty:ty => $zero:expr),* $(,)?) => {
        $(unsafe impl SparseValue for $ty { const ZERO: Self = $zero; })*
    };
}

impl_sparse_value!(
    u8 => 0, i8 => 0,
    u16 => 0, i16 => 0,
    u32 => 0, i32 => 0,
    u64 => 0, i64 => 0,
    u128 => 0, i128 => 0,
    usize => 0, isize => 0,
    f32 => 0.0, f64 => 0.0,
);

/// Errors returned by sparse allocation, indexing, and page operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SparseVectorError {
    LengthOverflow,
    UnsupportedPlatform,
    InvalidElementLayout {
        size: usize,
        alignment: usize,
        page_size: usize,
    },
    OutOfBounds {
        index: usize,
        length: usize,
    },
    InvalidRange {
        start: usize,
        end: usize,
        length: usize,
    },
    System {
        operation: &'static str,
        code: i32,
    },
}

impl fmt::Display for SparseVectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthOverflow => write!(f, "sparse vector allocation size overflow"),
            Self::UnsupportedPlatform => {
                write!(f, "sparse pages are supported on Windows and Linux")
            }
            Self::InvalidElementLayout {
                size,
                alignment,
                page_size,
            } => write!(
                f,
                "element layout (size {size}, alignment {alignment}) is incompatible with page size {page_size}"
            ),
            Self::OutOfBounds { index, length } => {
                write!(f, "index {index} is outside sparse vector length {length}")
            }
            Self::InvalidRange { start, end, length } => write!(
                f,
                "invalid sparse vector range [{start}, {end}) for length {length}"
            ),
            Self::System { operation, code } => {
                write!(f, "{operation} failed with operating-system error {code}")
            }
        }
    }
}

impl std::error::Error for SparseVectorError {}

struct PageMapping {
    base: NonNull<u8>,
    #[cfg(target_os = "linux")]
    mapped_len: usize,
    #[cfg(windows)]
    registered_for_faults: bool,
}

impl PageMapping {
    fn allocate(mapped_len: usize) -> Result<(Self, bool), SparseVectorError> {
        #[cfg(windows)]
        {
            let (base, fully_committed) = windows_allocate(mapped_len)?;
            let base = NonNull::new(base.cast::<u8>()).ok_or(SparseVectorError::System {
                operation: "VirtualAlloc",
                code: last_os_error_code(),
            })?;
            let mut mapping = Self {
                base,
                #[cfg(target_os = "linux")]
                mapped_len,
                #[cfg(windows)]
                registered_for_faults: false,
            };
            if !fully_committed {
                windows_register_region(base.as_ptr() as usize, mapped_len)?;
                mapping.registered_for_faults = true;
            }
            Ok((mapping, fully_committed))
        }
        #[cfg(target_os = "linux")]
        {
            let raw = unsafe {
                mmap(
                    std::ptr::null_mut(),
                    mapped_len,
                    PROT_READ,
                    MAP_PRIVATE | MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if raw as isize == -1 || raw.is_null() {
                return Err(SparseVectorError::System {
                    operation: "mmap",
                    code: last_os_error_code(),
                });
            }
            let base = NonNull::new(raw.cast::<u8>()).ok_or(SparseVectorError::System {
                operation: "mmap",
                code: last_os_error_code(),
            })?;
            Ok((Self { base, mapped_len }, false))
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            let _ = mapped_len;
            Err(SparseVectorError::UnsupportedPlatform)
        }
    }
}

impl Drop for PageMapping {
    fn drop(&mut self) {
        #[cfg(windows)]
        unsafe {
            if self.registered_for_faults {
                windows_unregister_region(self.base.as_ptr() as usize);
            }
            let _ = VirtualFree(self.base.as_ptr().cast(), 0, MEM_RELEASE);
        }
        #[cfg(target_os = "linux")]
        unsafe {
            let _ = munmap(self.base.as_ptr().cast(), self.mapped_len);
        }
    }
}

// The mapping owns its reservation and remains valid until Drop. Access to
// typed data is exposed through SparseLargeVector's borrow-checked API.
unsafe impl Send for PageMapping {}
unsafe impl Sync for PageMapping {}

/// A large vector backed by lazily committed host pages.
///
/// Methods that mutate elements require `&mut self`; read-only access is
/// available through `get_or_default`. Raw pointers from `data` must not be
/// dereferenced unless the relevant pages are committed and the caller upholds
/// Rust's aliasing requirements.
pub struct SparseLargeVector<T: SparseValue> {
    mapping: Option<PageMapping>,
    committed_pages: Vec<AtomicU64>,
    commit_lock: std::sync::Mutex<()>,
    length: usize,
    page_size: usize,
    #[cfg(windows)]
    default_value: T,
    marker: PhantomData<T>,
}

impl<T: SparseValue> SparseLargeVector<T> {
    /// Construct a vector with `count` zero-initialized, initially sparse elements.
    pub fn with_len(count: usize) -> Result<Self, SparseVectorError> {
        let page_size = host_page_size()?;
        let element_size = size_of::<T>();
        if element_size == 0 || align_of::<T>() > page_size || page_size % element_size != 0 {
            return Err(SparseVectorError::InvalidElementLayout {
                size: element_size,
                alignment: align_of::<T>(),
                page_size,
            });
        }
        let byte_len = count
            .checked_mul(element_size)
            .ok_or(SparseVectorError::LengthOverflow)?;
        if byte_len == 0 {
            return Ok(Self {
                mapping: None,
                committed_pages: Vec::new(),
                commit_lock: std::sync::Mutex::new(()),
                length: 0,
                page_size,
                #[cfg(windows)]
                default_value: T::ZERO,
                marker: PhantomData,
            });
        }
        let mapped_len = round_up(byte_len, page_size).ok_or(SparseVectorError::LengthOverflow)?;
        let page_count = mapped_len / page_size;
        let word_count = page_count.div_ceil(64);
        let (mapping, fully_committed) = PageMapping::allocate(mapped_len)?;
        let initial_word = if fully_committed { u64::MAX } else { 0 };
        let committed_pages = (0..word_count)
            .map(|_| AtomicU64::new(initial_word))
            .collect();
        Ok(Self {
            mapping: Some(mapping),
            committed_pages,
            commit_lock: std::sync::Mutex::new(()),
            length: count,
            page_size,
            #[cfg(windows)]
            default_value: T::ZERO,
            marker: PhantomData,
        })
    }

    /// Resize and clear the vector if its element count changes.
    pub fn resize_and_clear(&mut self, count: usize) -> Result<(), SparseVectorError> {
        if count == self.length {
            return Ok(());
        }
        let replacement = Self::with_len(count)?;
        *self = replacement;
        Ok(())
    }

    /// Return the number of elements.
    pub const fn len(&self) -> usize {
        self.length
    }

    /// Whether the vector is empty.
    pub const fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Return the host page size used for this vector.
    pub const fn page_size(&self) -> usize {
        self.page_size
    }

    /// Return the base pointer. It may refer to uncommitted pages.
    pub fn data(&self) -> *const T {
        self.base_ptr().cast_const().cast::<T>()
    }

    /// Return whether the page containing `index` is marked committed.
    pub fn is_committed(&self, index: usize) -> Option<bool> {
        if index >= self.length {
            return None;
        }
        Some(self.is_committed_page(self.element_page(index)))
    }

    /// Get an element, committing its page for read/write access if needed.
    pub fn get_and_fault(&mut self, index: usize) -> Result<&mut T, SparseVectorError> {
        self.check_index(index)?;
        let page = self.element_page(index);
        self.commit_page(page)?;
        // SAFETY: the index is in bounds, its page is committed and writable,
        // and `&mut self` guarantees exclusive access for the returned borrow.
        Ok(unsafe {
            self.base_ptr()
                .add(index)
                .as_mut()
                .unwrap()
                .assume_init_mut()
        })
    }

    /// Read an element, or return the per-vector zero value for an uncommitted
    /// Windows reservation.
    pub fn get_or_default(&self, index: usize) -> Option<&T> {
        if index >= self.length {
            return None;
        }
        #[cfg(windows)]
        let page = self.element_page(index);
        #[cfg(windows)]
        if !self.is_committed_page(page) {
            return Some(&self.default_value);
        }
        // SAFETY: Windows returns the initialized zero value above for an
        // uncommitted reservation. Committed Windows pages and Linux anonymous
        // mappings contain zero-initialized bytes, valid for SparseValue.
        Some(unsafe {
            self.base_ptr()
                .add(index)
                .as_ref()
                .unwrap()
                .assume_init_ref()
        })
    }

    /// Commit the element's page and store `value`.
    pub fn set(&mut self, index: usize, value: T) -> Result<(), SparseVectorError> {
        *self.get_and_fault(index)? = value;
        Ok(())
    }

    /// Commit pages intersecting the element range `[start, end)`.
    pub fn commit_region(&mut self, start: usize, end: usize) -> Result<(), SparseVectorError> {
        self.check_range(start, end)?;
        if start == end {
            return Ok(());
        }
        let first_page = (start * size_of::<T>()) / self.page_size;
        let end_byte = end * size_of::<T>();
        let last_page = end_byte.div_ceil(self.page_size);
        for page in first_page..last_page {
            self.commit_page(page)?;
        }
        Ok(())
    }

    /// Zero `[start, end)`, decommitting any fully covered committed page.
    pub fn zero_region(&mut self, start: usize, end: usize) -> Result<(), SparseVectorError> {
        self.check_range(start, end)?;
        if start == end {
            return Ok(());
        }
        let first_byte = start * size_of::<T>();
        let end_byte = end * size_of::<T>();
        let first_page = first_byte / self.page_size;
        let last_page = (end_byte - 1) / self.page_size;
        for page in first_page..=last_page {
            if !self.is_committed_page(page) {
                continue;
            }
            let page_start = page * self.page_size;
            let overlap_start = first_byte.max(page_start);
            let overlap_end = end_byte.min(page_start + self.page_size);
            if overlap_start == page_start && overlap_end == page_start + self.page_size {
                self.decommit_page(page)?;
            } else {
                // SAFETY: the page is committed, byte bounds lie within the
                // requested logical range, and SparseValue permits zeroed bits.
                unsafe {
                    std::ptr::write_bytes(
                        self.base_ptr().cast::<u8>().add(overlap_start),
                        0,
                        overlap_end - overlap_start,
                    );
                }
            }
        }
        Ok(())
    }

    /// Access a committed element without checking its page state.
    ///
    /// # Safety
    /// `index` must be in bounds, its page must already be committed, and no
    /// other reference may alias the returned mutable reference.
    pub unsafe fn get_unchecked(&mut self, index: usize) -> &mut T {
        assert!(index < self.length, "SparseLargeVector index out of bounds");
        // SAFETY: the caller guarantees page commitment and exclusive access;
        // the index check above guarantees the element is in the allocation.
        unsafe {
            self.base_ptr()
                .add(index)
                .as_mut()
                .unwrap()
                .assume_init_mut()
        }
    }

    fn base_ptr(&self) -> *mut MaybeUninit<T> {
        self.mapping
            .as_ref()
            .map_or(std::ptr::null_mut(), |mapping| mapping.base.as_ptr().cast())
    }

    fn element_page(&self, index: usize) -> usize {
        (index * size_of::<T>()) / self.page_size
    }

    fn is_committed_page(&self, page: usize) -> bool {
        let word = page / 64;
        let bit = page % 64;
        self.committed_pages
            .get(word)
            .is_some_and(|value| value.load(Ordering::Acquire) & (1_u64 << bit) != 0)
    }

    fn set_page_committed(&self, page: usize, committed: bool) {
        let word = page / 64;
        let bit = 1_u64 << (page % 64);
        if let Some(value) = self.committed_pages.get(word) {
            if committed {
                value.fetch_or(bit, Ordering::Release);
            } else {
                value.fetch_and(!bit, Ordering::Release);
            }
        }
    }

    fn commit_page(&self, page: usize) -> Result<(), SparseVectorError> {
        let _guard = self
            .commit_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.is_committed_page(page) {
            return Ok(());
        }
        let mapping = self
            .mapping
            .as_ref()
            .ok_or(SparseVectorError::OutOfBounds {
                index: page,
                length: self.length,
            })?;
        let address = mapping.base.as_ptr() as usize + page * self.page_size;
        os_commit_page(address, true)?;
        self.set_page_committed(page, true);
        Ok(())
    }

    fn commit_index(&self, index: usize) -> Result<(), SparseVectorError> {
        self.check_index(index)?;
        self.commit_page(self.element_page(index))
    }

    fn decommit_page(&mut self, page: usize) -> Result<(), SparseVectorError> {
        let mapping = self
            .mapping
            .as_ref()
            .ok_or(SparseVectorError::OutOfBounds {
                index: page,
                length: self.length,
            })?;
        let address = mapping.base.as_ptr() as usize + page * self.page_size;
        os_decommit_page(address, self.page_size)?;
        self.set_page_committed(page, false);
        Ok(())
    }

    fn check_index(&self, index: usize) -> Result<(), SparseVectorError> {
        if index >= self.length {
            Err(SparseVectorError::OutOfBounds {
                index,
                length: self.length,
            })
        } else {
            Ok(())
        }
    }

    fn check_range(&self, start: usize, end: usize) -> Result<(), SparseVectorError> {
        if start > end || end > self.length {
            Err(SparseVectorError::InvalidRange {
                start,
                end,
                length: self.length,
            })
        } else {
            Ok(())
        }
    }
}

/// Sparse 64-bit storage accessed only through atomic operations.
///
/// Unlike `SparseLargeVector<u64>`, this wrapper never exposes references to
/// the backing words, so concurrent loads/stores cannot mix atomic and
/// non-atomic accesses.
pub struct SparseAtomicU64Vector {
    storage: SparseLargeVector<u64>,
}

impl SparseAtomicU64Vector {
    /// Construct `count` zero-initialized atomic entries.
    pub fn with_len(count: usize) -> Result<Self, SparseVectorError> {
        Ok(Self {
            storage: SparseLargeVector::with_len(count)?,
        })
    }

    /// Return the number of entries.
    pub fn len(&self) -> usize {
        self.storage.len()
    }

    /// Whether the vector is empty.
    pub fn is_empty(&self) -> bool {
        self.storage.is_empty()
    }

    /// Atomically load an entry, returning `None` when out of bounds.
    pub fn load(&self, index: usize, ordering: Ordering) -> Option<u64> {
        if index >= self.storage.len() {
            return None;
        }
        #[cfg(windows)]
        if !self
            .storage
            .is_committed_page(self.storage.element_page(index))
        {
            return Some(0);
        }
        let pointer = unsafe { self.storage.base_ptr().add(index).cast::<u64>() };
        // SAFETY: storage is aligned for u64; all accesses exposed by this
        // wrapper are atomic, and the mapping outlives this temporary reference.
        Some(unsafe { AtomicU64::from_ptr(pointer).load(ordering) })
    }

    /// Atomically store an entry, committing its page if necessary.
    pub fn store(
        &self,
        index: usize,
        value: u64,
        ordering: Ordering,
    ) -> Result<(), SparseVectorError> {
        self.storage.commit_index(index)?;
        let pointer = unsafe { self.storage.base_ptr().add(index).cast::<u64>() };
        // SAFETY: `commit_index` ensures writable backing storage and the
        // wrapper prevents every non-atomic access to these words.
        unsafe { AtomicU64::from_ptr(pointer).store(value, ordering) };
        Ok(())
    }

    /// Atomically OR `value` into an entry and return its previous value.
    pub fn fetch_or(
        &self,
        index: usize,
        value: u64,
        ordering: Ordering,
    ) -> Result<u64, SparseVectorError> {
        self.storage.commit_index(index)?;
        let pointer = unsafe { self.storage.base_ptr().add(index).cast::<u64>() };
        // SAFETY: `commit_index` ensures writable backing storage and the
        // wrapper prevents every non-atomic access to these words.
        Ok(unsafe { AtomicU64::from_ptr(pointer).fetch_or(value, ordering) })
    }

    /// Commit all pages intersecting `[start, end)`.
    pub fn commit_region(&mut self, start: usize, end: usize) -> Result<(), SparseVectorError> {
        self.storage.commit_region(start, end)
    }

    /// Zero `[start, end)`, decommitting completely covered pages.
    pub fn zero_region(&mut self, start: usize, end: usize) -> Result<(), SparseVectorError> {
        self.storage.zero_region(start, end)
    }

    /// Resize and clear the vector when its length changes.
    pub fn resize_and_clear(&mut self, count: usize) -> Result<(), SparseVectorError> {
        self.storage.resize_and_clear(count)
    }

    /// Return whether the page containing `index` is marked committed.
    pub fn is_committed(&self, index: usize) -> Option<bool> {
        self.storage.is_committed(index)
    }
}

// Mutations require `&mut self`; shared access only reads zero-valid values and
// the atomic bitmap. The Windows fault callback changes page protection and
// commits zero-filled pages, but never mutates typed values.
unsafe impl<T: SparseValue> Send for SparseLargeVector<T> {}
unsafe impl<T: SparseValue> Sync for SparseLargeVector<T> {}

fn round_up(value: usize, alignment: usize) -> Option<usize> {
    value
        .checked_add(alignment - 1)
        .map(|v| v & !(alignment - 1))
}

#[cfg(windows)]
fn host_page_size() -> Result<usize, SparseVectorError> {
    Ok(4096)
}

#[cfg(target_os = "linux")]
fn host_page_size() -> Result<usize, SparseVectorError> {
    const SC_PAGESIZE: i32 = 30;
    let result = unsafe { sysconf(SC_PAGESIZE) };
    usize::try_from(result)
        .ok()
        .filter(|size| size.is_power_of_two())
        .ok_or(SparseVectorError::System {
            operation: "sysconf(_SC_PAGESIZE)",
            code: last_os_error_code(),
        })
}

#[cfg(not(any(windows, target_os = "linux")))]
fn host_page_size() -> Result<usize, SparseVectorError> {
    Err(SparseVectorError::UnsupportedPlatform)
}

#[cfg(windows)]
const PAGE_SIZE: usize = 4096;
#[cfg(windows)]
const PAGE_READONLY: u32 = 0x02;
#[cfg(windows)]
const PAGE_READWRITE: u32 = 0x04;
#[cfg(windows)]
const MEM_COMMIT: u32 = 0x1000;
#[cfg(windows)]
const MEM_RESERVE: u32 = 0x2000;
#[cfg(windows)]
const MEM_DECOMMIT: u32 = 0x4000;
#[cfg(windows)]
const MEM_RELEASE: u32 = 0x8000;
#[cfg(windows)]
const EXCEPTION_ACCESS_VIOLATION: u32 = 0xC000_0005;
#[cfg(windows)]
const EXCEPTION_CONTINUE_EXECUTION: i32 = -1;
#[cfg(windows)]
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;

#[cfg(windows)]
#[repr(C)]
struct ExceptionRecord {
    exception_code: u32,
    exception_flags: u32,
    exception_record: *mut ExceptionRecord,
    exception_address: *mut c_void,
    number_parameters: u32,
    exception_information: [usize; 15],
}

#[cfg(windows)]
#[repr(C)]
struct ExceptionPointers {
    exception_record: *mut ExceptionRecord,
    context_record: *mut c_void,
}

#[cfg(windows)]
type VectoredHandler = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(
        address: *mut c_void,
        size: usize,
        allocation_type: u32,
        protect: u32,
    ) -> *mut c_void;
    fn VirtualFree(address: *mut c_void, size: usize, free_type: u32) -> i32;
    fn VirtualProtect(
        address: *mut c_void,
        size: usize,
        protect: u32,
        old_protect: *mut u32,
    ) -> i32;
    fn AddVectoredExceptionHandler(first: u32, handler: Option<VectoredHandler>) -> *mut c_void;
    fn GetLastError() -> u32;
}

#[cfg(target_os = "linux")]
const PROT_READ: i32 = 0x1;
#[cfg(target_os = "linux")]
const PROT_WRITE: i32 = 0x2;
#[cfg(target_os = "linux")]
const MAP_PRIVATE: i32 = 0x02;
#[cfg(target_os = "linux")]
const MAP_ANONYMOUS: i32 = 0x20;
#[cfg(target_os = "linux")]
const MADV_DONTNEED: i32 = 4;

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn mmap(
        address: *mut c_void,
        length: usize,
        protection: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(address: *mut c_void, length: usize) -> i32;
    fn mprotect(address: *mut c_void, length: usize, protection: i32) -> i32;
    fn madvise(address: *mut c_void, length: usize, advice: i32) -> i32;
    fn sysconf(name: i32) -> isize;
}

#[cfg(windows)]
fn windows_allocate(length: usize) -> Result<(*mut c_void, bool), SparseVectorError> {
    let reserved =
        unsafe { VirtualAlloc(std::ptr::null_mut(), length, MEM_RESERVE, PAGE_READWRITE) };
    if !reserved.is_null() {
        return Ok((reserved, false));
    }
    let committed =
        unsafe { VirtualAlloc(std::ptr::null_mut(), length, MEM_COMMIT, PAGE_READWRITE) };
    if committed.is_null() {
        Err(SparseVectorError::System {
            operation: "VirtualAlloc reserve/commit",
            code: last_os_error_code(),
        })
    } else {
        Ok((committed, true))
    }
}

#[cfg(windows)]
fn windows_register_region(base: usize, length: usize) -> Result<(), SparseVectorError> {
    use std::sync::OnceLock;
    static HANDLER: OnceLock<Result<(), i32>> = OnceLock::new();

    let installed = HANDLER.get_or_init(|| {
        let handle = unsafe { AddVectoredExceptionHandler(1, Some(fake_page_fault_handler)) };
        if handle.is_null() {
            Err(last_os_error_code())
        } else {
            Ok(())
        }
    });
    if let Err(code) = installed {
        return Err(SparseVectorError::System {
            operation: "AddVectoredExceptionHandler",
            code: *code,
        });
    }

    register_region_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push((base >> 12, (base + length) >> 12));
    Ok(())
}

#[cfg(windows)]
fn windows_unregister_region(base: usize) {
    unregister_registered_region(base);
}

#[cfg(windows)]
fn register_region_store() -> &'static std::sync::Mutex<Vec<(usize, usize)>> {
    use std::sync::{Mutex, OnceLock};
    static REGIONS: OnceLock<Mutex<Vec<(usize, usize)>>> = OnceLock::new();
    REGIONS.get_or_init(|| Mutex::new(Vec::new()))
}

#[cfg(windows)]
fn unregister_registered_region(base: usize) {
    let start = base >> 12;
    register_region_store()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|(region_start, _)| *region_start != start);
}

#[cfg(windows)]
unsafe extern "system" fn fake_page_fault_handler(info: *mut ExceptionPointers) -> i32 {
    if info.is_null() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // SAFETY: Windows invokes this callback with a valid EXCEPTION_POINTERS.
    let pointers = unsafe { &*info };
    if pointers.exception_record.is_null() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // SAFETY: a non-null exception record is valid for the callback duration.
    let exception = unsafe { &*pointers.exception_record };
    if exception.exception_code != EXCEPTION_ACCESS_VIOLATION
        || exception.number_parameters < 2
        || exception.exception_information[0] == 1
    {
        return EXCEPTION_CONTINUE_SEARCH;
    }

    let address = exception.exception_information[1];
    let page = address >> 12;
    let next_address = address.saturating_add(0x3f);
    let next_page = next_address >> 12;
    let regions = register_region_store();
    let guard = regions
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let in_region = |candidate: usize| {
        guard
            .iter()
            .any(|(start, end)| *start <= candidate && candidate < *end)
    };
    let current_matches = in_region(page);
    let next_matches = next_page != page && in_region(next_page);
    if !current_matches && !next_matches {
        return EXCEPTION_CONTINUE_SEARCH;
    }

    // Keep the registry locked until commit completes so Drop cannot release a
    // matching reservation while this exception handler is operating on it.
    if current_matches && os_commit_page(page << 12, false).is_err() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    if next_matches && os_commit_page(next_page << 12, false).is_err() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    EXCEPTION_CONTINUE_EXECUTION
}

#[cfg(windows)]
fn last_os_error_code() -> i32 {
    unsafe { GetLastError() as i32 }
}

#[cfg(target_os = "linux")]
fn last_os_error_code() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn last_os_error_code() -> i32 {
    0
}

fn os_commit_page(address: usize, write: bool) -> Result<(), SparseVectorError> {
    #[cfg(windows)]
    {
        let protection = if write { PAGE_READWRITE } else { PAGE_READONLY };
        let mut old_protection = 0;
        if unsafe {
            VirtualProtect(
                address as *mut c_void,
                PAGE_SIZE,
                protection,
                &mut old_protection,
            )
        } != 0
        {
            return Ok(());
        }
        let committed =
            unsafe { VirtualAlloc(address as *mut c_void, PAGE_SIZE, MEM_COMMIT, protection) };
        if committed.is_null() {
            Err(SparseVectorError::System {
                operation: "VirtualProtect/VirtualAlloc commit",
                code: last_os_error_code(),
            })
        } else {
            Ok(())
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = write;
        if unsafe {
            mprotect(
                address as *mut c_void,
                host_page_size()?,
                PROT_READ | PROT_WRITE,
            )
        } != 0
        {
            Err(SparseVectorError::System {
                operation: "mprotect commit",
                code: last_os_error_code(),
            })
        } else {
            Ok(())
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (address, write);
        Err(SparseVectorError::UnsupportedPlatform)
    }
}

fn os_decommit_page(address: usize, page_size: usize) -> Result<(), SparseVectorError> {
    #[cfg(windows)]
    {
        if unsafe { VirtualFree(address as *mut c_void, page_size, MEM_DECOMMIT) } == 0 {
            Err(SparseVectorError::System {
                operation: "VirtualFree decommit",
                code: last_os_error_code(),
            })
        } else {
            Ok(())
        }
    }
    #[cfg(target_os = "linux")]
    {
        if unsafe { madvise(address as *mut c_void, page_size, MADV_DONTNEED) } != 0 {
            Err(SparseVectorError::System {
                operation: "madvise decommit",
                code: last_os_error_code(),
            })
        } else {
            Ok(())
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (address, page_size);
        Err(SparseVectorError::UnsupportedPlatform)
    }
}

#[cfg(test)]
mod tests {
    use super::{SparseAtomicU64Vector, SparseLargeVector, SparseVectorError, host_page_size};
    use std::sync::atomic::Ordering;

    #[test]
    fn reads_zero_default_then_commits_and_writes_a_page() {
        let mut vector = SparseLargeVector::<u32>::with_len(32).unwrap();
        assert_eq!(vector.get_or_default(7), Some(&0));
        assert_eq!(vector.is_committed(7), Some(false));

        vector.set(7, 0x1234_5678).unwrap();
        assert_eq!(vector.get_or_default(7), Some(&0x1234_5678));
        assert_eq!(vector.is_committed(7), Some(true));
    }

    #[test]
    fn atomic_u64_entries_support_sparse_initialization_and_zeroing() {
        let mut vector = SparseAtomicU64Vector::with_len(16).unwrap();
        assert_eq!(vector.load(2, Ordering::Relaxed), Some(0));
        vector.store(2, 0x1200, Ordering::Relaxed).unwrap();
        assert_eq!(vector.fetch_or(2, 0x34, Ordering::Relaxed), Ok(0x1200));
        assert_eq!(vector.load(2, Ordering::Relaxed), Some(0x1234));
        vector.zero_region(2, 3).unwrap();
        assert_eq!(vector.load(2, Ordering::Relaxed), Some(0));
    }

    #[test]
    fn commit_region_commits_every_page_intersecting_the_range() {
        let page_size = host_page_size().unwrap();
        let count = 3 * (page_size / std::mem::size_of::<u64>());
        let mut vector = SparseLargeVector::<u64>::with_len(count).unwrap();
        let per_page = vector.page_size() / std::mem::size_of::<u64>();
        vector.commit_region(per_page - 1, per_page + 1).unwrap();
        assert_eq!(vector.is_committed(per_page - 1), Some(true));
        assert_eq!(vector.is_committed(per_page), Some(true));
        assert_eq!(vector.is_committed(per_page * 2), Some(false));
    }

    #[test]
    fn zeroing_a_full_page_decommits_it_and_preserves_neighbors() {
        let page_size = host_page_size().unwrap();
        let per_page = page_size / std::mem::size_of::<u32>();
        let mut vector = SparseLargeVector::<u32>::with_len(per_page * 2).unwrap();
        vector.set(0, 11).unwrap();
        vector.set(per_page, 22).unwrap();
        vector.zero_region(0, per_page).unwrap();

        assert_eq!(vector.is_committed(0), Some(false));
        assert_eq!(vector.get_or_default(0), Some(&0));
        assert_eq!(vector.is_committed(per_page), Some(true));
        assert_eq!(vector.get_or_default(per_page), Some(&22));
    }

    #[test]
    fn zeroing_a_partial_page_clears_only_the_requested_elements() {
        let mut vector = SparseLargeVector::<u64>::with_len(16).unwrap();
        vector.set(3, 33).unwrap();
        vector.set(4, 44).unwrap();
        vector.zero_region(3, 4).unwrap();
        assert_eq!(vector.get_or_default(3), Some(&0));
        assert_eq!(vector.get_or_default(4), Some(&44));
        assert_eq!(vector.is_committed(3), Some(true));
    }

    #[test]
    fn resize_to_a_different_size_clears_storage_but_same_size_is_noop() {
        let mut vector = SparseLargeVector::<u32>::with_len(16).unwrap();
        vector.set(0, 9).unwrap();
        vector.resize_and_clear(16).unwrap();
        assert_eq!(vector.get_or_default(0), Some(&9));
        vector.resize_and_clear(32).unwrap();
        assert_eq!(vector.len(), 32);
        assert_eq!(vector.get_or_default(0), Some(&0));
        assert_eq!(vector.is_committed(0), Some(false));
    }

    #[test]
    fn empty_vectors_and_bounds_errors_are_explicit() {
        let mut empty = SparseLargeVector::<u8>::with_len(0).unwrap();
        assert!(empty.is_empty());
        assert!(empty.data().is_null());
        assert_eq!(
            empty.set(0, 1),
            Err(SparseVectorError::OutOfBounds {
                index: 0,
                length: 0
            })
        );

        let mut vector = SparseLargeVector::<u8>::with_len(2).unwrap();
        assert_eq!(vector.get_or_default(2), None);
        assert_eq!(
            vector.zero_region(0, 3),
            Err(SparseVectorError::InvalidRange {
                start: 0,
                end: 3,
                length: 2
            })
        );
    }
}
