// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later

use eden_memory_manager::{EntryType, MemoryBackend, MemoryManager, MemoryManagerError, PteKind};
use std::{ffi::c_void, ptr, sync::RwLock};

pub struct EdenRustMemoryManager {
    manager: RwLock<MemoryManager>,
}

#[unsafe(no_mangle)]
pub extern "C" fn eden_rust_mm_create(
    address_space_bits: usize,
    big_page_bits: usize,
    page_bits: usize,
) -> *mut EdenRustMemoryManager {
    match MemoryManager::with_geometry(address_space_bits, big_page_bits, page_bits) {
        Ok(manager) => Box::into_raw(Box::new(EdenRustMemoryManager {
            manager: RwLock::new(manager),
        })),
        Err(_) => ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
/// Release a manager handle created by `eden_rust_mm_create`.
///
/// # Safety
/// `handle` must be null or a live handle returned by `eden_rust_mm_create`,
/// and must not have been destroyed previously.
pub unsafe extern "C" fn eden_rust_mm_destroy(handle: *mut EdenRustMemoryManager) {
    if !handle.is_null() {
        // SAFETY: caller promises the handle came from eden_rust_mm_create and is destroyed once.
        drop(unsafe { Box::from_raw(handle) });
    }
}

pub type EdenRustMmCacheCallback = Option<unsafe extern "C" fn(*mut c_void, u64, usize, u32)>;
pub type EdenRustMmReadCallback = Option<unsafe extern "C" fn(*mut c_void, u64, *mut u8, usize)>;
pub type EdenRustMmWriteCallback = Option<unsafe extern "C" fn(*mut c_void, u64, *const u8, usize)>;

struct FfiMemoryBackend {
    context: *mut c_void,
    flush: EdenRustMmCacheCallback,
    invalidate: EdenRustMmCacheCallback,
    read: EdenRustMmReadCallback,
    write: EdenRustMmWriteCallback,
}

impl MemoryBackend for FfiMemoryBackend {
    fn flush_region(&mut self, address: u64, size: usize, cache_type: u32) {
        if let Some(callback) = self.flush {
            // SAFETY: the caller keeps the callback context alive for this synchronous call.
            unsafe { callback(self.context, address, size, cache_type) };
        }
    }

    fn invalidate_region(&mut self, address: u64, size: usize, cache_type: u32) {
        if let Some(callback) = self.invalidate {
            // SAFETY: the caller keeps the callback context alive for this synchronous call.
            unsafe { callback(self.context, address, size, cache_type) };
        }
    }

    fn read_block(&mut self, address: u64, destination: &mut [u8]) {
        if let Some(callback) = self.read {
            // SAFETY: the destination slice is writable and remains alive during the callback.
            unsafe {
                callback(
                    self.context,
                    address,
                    destination.as_mut_ptr(),
                    destination.len(),
                )
            };
        }
    }

    fn write_block(&mut self, address: u64, source: &[u8]) {
        if let Some(callback) = self.write {
            // SAFETY: the source slice is readable and remains alive during the callback.
            unsafe { callback(self.context, address, source.as_ptr(), source.len()) };
        }
    }
}

#[unsafe(no_mangle)]
/// Read a GPU virtual range using Rust page traversal and caller-provided backends.
///
/// # Safety
/// `handle` must be live; for nonzero `size`, `destination` must point to writable
/// storage of `size` bytes. Callback code and `context` must remain valid and
/// synchronous for the duration of the call, and must not mutate this manager.
pub unsafe extern "C" fn eden_rust_mm_read_block(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
    destination: *mut u8,
    size: usize,
    cache_type: u32,
    unsafe_access: u8,
    context: *mut c_void,
    flush: EdenRustMmCacheCallback,
    read: EdenRustMmReadCallback,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    if size == 0 {
        return 1;
    }
    let (Some(read), Some(flush)) = (read, flush) else {
        return 0;
    };
    if destination.is_null() {
        return 0;
    }
    let mut backend = FfiMemoryBackend {
        context,
        flush: Some(flush),
        invalidate: None,
        read: Some(read),
        write: None,
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: caller promises a writable destination range of `size` bytes.
    let destination = unsafe { std::slice::from_raw_parts_mut(destination, size) };
    u8::from(
        manager
            .read_block_with_backend(
                gpu_address,
                destination,
                cache_type,
                unsafe_access != 0,
                &mut backend,
            )
            .is_ok(),
    )
}

#[unsafe(no_mangle)]
/// Write a GPU virtual range using Rust page traversal and caller-provided backends.
///
/// # Safety
/// `handle` must be live; for nonzero `size`, `source` must point to readable
/// storage of `size` bytes. Callback code and `context` must remain valid and
/// synchronous for the duration of the call, and must not mutate this manager.
pub unsafe extern "C" fn eden_rust_mm_write_block(
    handle: *mut EdenRustMemoryManager,
    gpu_address: u64,
    source: *const u8,
    size: usize,
    cache_type: u32,
    unsafe_access: u8,
    context: *mut c_void,
    invalidate: EdenRustMmCacheCallback,
    write: EdenRustMmWriteCallback,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    if size == 0 {
        return 1;
    }
    let (Some(write), Some(invalidate)) = (write, invalidate) else {
        return 0;
    };
    if source.is_null() {
        return 0;
    }
    let mut backend = FfiMemoryBackend {
        context,
        flush: None,
        invalidate: Some(invalidate),
        read: None,
        write: Some(write),
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: caller promises a readable source range of `size` bytes.
    let source = unsafe { std::slice::from_raw_parts(source, size) };
    u8::from(
        manager
            .write_block_with_backend(
                gpu_address,
                source,
                cache_type,
                unsafe_access != 0,
                &mut backend,
            )
            .is_ok(),
    )
}

#[unsafe(no_mangle)]
/// Map GPU pages to a device-memory range.
///
/// # Safety
/// `handle` must point to a live manager created by `eden_rust_mm_create` and
/// must not be accessed concurrently while this function mutates it.
pub unsafe extern "C" fn eden_rust_mm_map(
    handle: *mut EdenRustMemoryManager,
    gpu_address: u64,
    device_address: u64,
    size: usize,
    big_pages: u8,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let big_pages = big_pages != 0;
    let mut manager = handle
        .manager
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let result = manager.map(gpu_address, device_address, size, big_pages);
    let result = if result == Err(MemoryManagerError::SmallPageTableDisabled) && !big_pages {
        manager.map(gpu_address, device_address, size, true)
    } else {
        result
    };
    u8::from(result.is_ok())
}

#[unsafe(no_mangle)]
/// Map GPU pages to device memory and assign the Eden PTEKind discriminant.
///
/// # Safety
/// `handle` must point to a live manager created by `eden_rust_mm_create` and
/// remain alive for the duration of the call; internal locking serializes access.
pub unsafe extern "C" fn eden_rust_mm_map_with_kind(
    handle: *mut EdenRustMemoryManager,
    gpu_address: u64,
    device_address: u64,
    size: usize,
    big_pages: u8,
    raw_kind: u8,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let Some(kind) = PteKind::from_raw(raw_kind) else {
        return 0;
    };
    let big_pages = big_pages != 0;
    let mut manager = handle
        .manager
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let result = manager.map_with_kind(gpu_address, device_address, size, kind, big_pages);
    let result = if result == Err(MemoryManagerError::SmallPageTableDisabled) && !big_pages {
        manager.map_with_kind(gpu_address, device_address, size, kind, true)
    } else {
        result
    };
    u8::from(result.is_ok())
}

#[unsafe(no_mangle)]
/// Read the PTEKind at a GPU address (0xff for invalid addresses/handles).
///
/// # Safety
/// `handle` must be null or point to a live manager and remain alive for the call.
pub unsafe extern "C" fn eden_rust_mm_get_page_kind(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return u8::MAX;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    manager.get_page_kind(gpu_address) as u8
}

#[unsafe(no_mangle)]
/// Return the contiguous byte count for a page-kind layout.
///
/// # Safety
/// `handle` must be null or point to a live manager and remain alive for the call.
pub unsafe extern "C" fn eden_rust_mm_get_memory_layout_size(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
    max_size: usize,
) -> usize {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    manager.get_memory_layout_size(gpu_address, max_size)
}

#[unsafe(no_mangle)]
/// Reserve a sparse GPU range.
///
/// # Safety
/// `handle` must point to a live manager created by `eden_rust_mm_create` and
/// must not be accessed concurrently while this function mutates it.
pub unsafe extern "C" fn eden_rust_mm_map_sparse(
    handle: *mut EdenRustMemoryManager,
    gpu_address: u64,
    size: usize,
    big_pages: u8,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let mut manager = handle
        .manager
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    u8::from(
        manager
            .map_sparse(gpu_address, size, big_pages != 0)
            .is_ok(),
    )
}

#[unsafe(no_mangle)]
/// Unmap a GPU range.
///
/// # Safety
/// `handle` must point to a live manager created by `eden_rust_mm_create` and
/// must not be accessed concurrently while this function mutates it.
pub unsafe extern "C" fn eden_rust_mm_unmap(
    handle: *mut EdenRustMemoryManager,
    gpu_address: u64,
    size: usize,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let mut manager = handle
        .manager
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    u8::from(manager.unmap(gpu_address, size).is_ok())
}

#[unsafe(no_mangle)]
/// Update one allocation-state entry from the C++ page-table operation loop.
///
/// # Safety
/// `handle` must point to a live manager created by `eden_rust_mm_create` and
/// must not be accessed concurrently while this function mutates it.
pub unsafe extern "C" fn eden_rust_mm_set_entry_type(
    handle: *mut EdenRustMemoryManager,
    gpu_address: u64,
    big_page: u8,
    entry_type: u8,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let entry_type = match entry_type {
        0 => EntryType::Free,
        1 => EntryType::Reserved,
        2 => EntryType::Mapped,
        _ => return 0,
    };
    let mut manager = handle
        .manager
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    u8::from(
        manager
            .set_entry_type(gpu_address, big_page != 0, entry_type)
            .is_ok(),
    )
}

#[unsafe(no_mangle)]
/// Query a page entry type, returning 255 for a null handle or invalid address.
///
/// # Safety
/// `handle` must be null or point to a live manager created by
/// `eden_rust_mm_create`; it must not be mutated concurrently.
pub unsafe extern "C" fn eden_rust_mm_entry_type(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
    big_page: u8,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return u8::MAX;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match manager.entry_type(gpu_address, big_page != 0) {
        Some(EntryType::Free) => 0,
        Some(EntryType::Reserved) => 1,
        Some(EntryType::Mapped) => 2,
        None => u8::MAX,
    }
}

#[unsafe(no_mangle)]
/// Set physical-contiguity metadata computed by the C++ device-memory manager.
///
/// # Safety
/// `handle` must point to a live manager and remain alive for the duration of
/// the call; internal locking serializes this update with other FFI operations.
pub unsafe extern "C" fn eden_rust_mm_set_big_page_continuous(
    handle: *mut EdenRustMemoryManager,
    gpu_address: u64,
    continuous: u8,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let mut manager = handle
        .manager
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    u8::from(
        manager
            .set_big_page_continuous(gpu_address, continuous != 0)
            .is_ok(),
    )
}

#[unsafe(no_mangle)]
/// Query physical-contiguity metadata; returns 255 for an invalid handle/address.
///
/// # Safety
/// `handle` must be null or point to a live manager and remain alive for the
/// duration of the call; internal locking serializes this query.
pub unsafe extern "C" fn eden_rust_mm_is_big_page_continuous(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return u8::MAX;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match manager.is_big_page_continuous(gpu_address) {
        Some(true) => 1,
        Some(false) => 0,
        None => u8::MAX,
    }
}

#[unsafe(no_mangle)]
/// Query whether a GPU range fits in one directly accessible physical page.
///
/// # Safety
/// `handle` must be null or point to a live manager and remain alive for the call.
pub unsafe extern "C" fn eden_rust_mm_is_granular_range(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
    size: usize,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    u8::from(manager.is_granular_range(gpu_address, size))
}

#[unsafe(no_mangle)]
/// Query whether every byte of a GPU virtual range is mapped.
///
/// # Safety
/// `handle` must be null or point to a live manager and remain alive for the call.
pub unsafe extern "C" fn eden_rust_mm_is_fully_mapped_range(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
    size: usize,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    u8::from(manager.is_fully_mapped_range(gpu_address, size))
}

#[unsafe(no_mangle)]
/// Query whether a GPU virtual range maps to contiguous device addresses.
///
/// # Safety
/// `handle` must be null or point to a live manager and remain alive for the call.
pub unsafe extern "C" fn eden_rust_mm_is_continuous_range(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
    size: usize,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    u8::from(manager.is_continuous_range(gpu_address, size))
}

#[unsafe(no_mangle)]
/// Return the longest mapped, physically contiguous prefix of a GPU range.
///
/// # Safety
/// `handle` must be null or point to a live manager and remain alive for the call.
pub unsafe extern "C" fn eden_rust_mm_max_continuous_range(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
    size: usize,
) -> usize {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    manager.max_continuous_range(gpu_address, size)
}

#[unsafe(no_mangle)]
/// Translate a GPU virtual address into a device address.
///
/// # Safety
/// `handle` must be null or point to a live, unmodified manager. When the
/// address is mapped, `device_address_out` must point to writable `u64` storage.
pub unsafe extern "C" fn eden_rust_mm_gpu_to_cpu(
    handle: *const EdenRustMemoryManager,
    gpu_address: u64,
    device_address_out: *mut u64,
) -> u8 {
    let Some(handle) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    let manager = handle
        .manager
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(device_address) = manager.gpu_to_cpu_address(gpu_address) else {
        return 0;
    };
    if device_address_out.is_null() {
        return 0;
    }
    // SAFETY: caller provides a writable u64 output slot for this call.
    unsafe { device_address_out.write(device_address) };
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct CallbackMemory {
        bytes: Vec<u8>,
        flushes: Vec<(u64, usize, u32)>,
        invalidations: Vec<(u64, usize, u32)>,
    }

    unsafe extern "C" fn callback_flush(
        context: *mut c_void,
        address: u64,
        size: usize,
        kind: u32,
    ) {
        // SAFETY: the test passes a live CallbackMemory as the callback context.
        let memory = unsafe { &mut *context.cast::<CallbackMemory>() };
        memory.flushes.push((address, size, kind));
    }

    unsafe extern "C" fn callback_invalidate(
        context: *mut c_void,
        address: u64,
        size: usize,
        kind: u32,
    ) {
        // SAFETY: the test passes a live CallbackMemory as the callback context.
        let memory = unsafe { &mut *context.cast::<CallbackMemory>() };
        memory.invalidations.push((address, size, kind));
    }

    unsafe extern "C" fn callback_read(
        context: *mut c_void,
        address: u64,
        destination: *mut u8,
        size: usize,
    ) {
        // SAFETY: the test passes a live CallbackMemory and a writable destination range.
        let memory = unsafe { &mut *context.cast::<CallbackMemory>() };
        let start = address as usize;
        // SAFETY: the fake backing vector and destination both cover `size` bytes.
        unsafe {
            ptr::copy_nonoverlapping(memory.bytes.as_ptr().add(start), destination, size);
        }
    }

    unsafe extern "C" fn callback_write(
        context: *mut c_void,
        address: u64,
        source: *const u8,
        size: usize,
    ) {
        // SAFETY: the test passes a live CallbackMemory and a readable source range.
        let memory = unsafe { &mut *context.cast::<CallbackMemory>() };
        let start = address as usize;
        // SAFETY: the fake backing vector and source both cover `size` bytes.
        unsafe {
            ptr::copy_nonoverlapping(source, memory.bytes.as_mut_ptr().add(start), size);
        }
    }

    #[test]
    fn ffi_block_operations_use_rust_page_state_and_callbacks() {
        let handle = eden_rust_mm_create(32, 16, 12);
        assert!(!handle.is_null());
        assert_eq!(
            unsafe { eden_rust_mm_map(handle, 0x1000, 0x4000, 0x1000, 0) },
            1
        );
        let mut backend = CallbackMemory {
            bytes: vec![0; 0x5000],
            ..CallbackMemory::default()
        };
        backend.bytes[0x4000..0x5000].fill(0x6d);
        let context = (&mut backend as *mut CallbackMemory).cast::<c_void>();
        let mut output = [0; 16];
        assert_eq!(
            unsafe {
                eden_rust_mm_read_block(
                    handle,
                    0x1000,
                    output.as_mut_ptr(),
                    output.len(),
                    7,
                    0,
                    context,
                    Some(callback_flush),
                    Some(callback_read),
                )
            },
            1
        );
        assert_eq!(output, [0x6d; 16]);
        assert_eq!(backend.flushes, vec![(0x4000, 16, 7)]);

        let input = [0xa2; 16];
        assert_eq!(
            unsafe {
                eden_rust_mm_write_block(
                    handle,
                    0x1000,
                    input.as_ptr(),
                    input.len(),
                    9,
                    0,
                    context,
                    Some(callback_invalidate),
                    Some(callback_write),
                )
            },
            1
        );
        assert_eq!(&backend.bytes[0x4000..0x4010], &input);
        assert_eq!(backend.invalidations, vec![(0x4000, 16, 9)]);
        unsafe { eden_rust_mm_destroy(handle) };
    }

    #[test]
    fn ffi_granular_range_query_uses_rust_page_state() {
        let handle = eden_rust_mm_create(32, 16, 12);
        assert!(!handle.is_null());
        assert_eq!(
            unsafe { eden_rust_mm_map(handle, 0x1_0000, 0x80_0000, 0x1000, 0) },
            1
        );
        assert_eq!(
            unsafe { eden_rust_mm_is_granular_range(handle, 0x1_0000, 0x1000) },
            1
        );
        assert_eq!(
            unsafe { eden_rust_mm_is_granular_range(handle, 0x1_0000, 0x1001) },
            0
        );
        unsafe { eden_rust_mm_destroy(handle) };
    }

    #[test]
    fn ffi_range_queries_use_rust_mapping_state_and_backing() {
        let handle = eden_rust_mm_create(32, 16, 12);
        assert!(!handle.is_null());
        assert_eq!(
            unsafe { eden_rust_mm_map(handle, 0x1_0000, 0x80_0000, 0x1000, 0) },
            1
        );
        assert_eq!(
            unsafe { eden_rust_mm_map(handle, 0x1_1000, 0x90_0000, 0x1000, 0) },
            1
        );
        assert_eq!(
            unsafe { eden_rust_mm_is_fully_mapped_range(handle, 0x1_0000, 0x2000) },
            1
        );
        assert_eq!(
            unsafe { eden_rust_mm_is_continuous_range(handle, 0x1_0000, 0x2000) },
            0
        );
        assert_eq!(
            unsafe { eden_rust_mm_max_continuous_range(handle, 0x1_0000, 0x2000) },
            0x1000
        );
        unsafe { eden_rust_mm_destroy(handle) };
    }

    #[test]
    fn ffi_maps_and_queries_pte_kind_and_layout_size() {
        let handle = eden_rust_mm_create(32, 16, 12);
        assert!(!handle.is_null());
        assert_eq!(
            unsafe { eden_rust_mm_map_with_kind(handle, 0x1_0000, 0x80_0000, 0x1000, 0, 0x01) },
            1
        );
        assert_eq!(
            unsafe { eden_rust_mm_get_page_kind(handle, 0x1_0000) },
            0x01
        );
        assert_eq!(
            unsafe { eden_rust_mm_get_memory_layout_size(handle, 0x1_0000, 0x4000) },
            0x1000
        );
        assert_eq!(
            unsafe { eden_rust_mm_map_with_kind(handle, 0x2_0000, 0x90_0000, 0x1000, 0, 0x2c) },
            0
        );
        unsafe { eden_rust_mm_destroy(handle) };
    }

    #[test]
    fn ffi_round_trips_big_page_continuity_metadata() {
        let handle = eden_rust_mm_create(32, 16, 12);
        assert!(!handle.is_null());
        assert_eq!(
            unsafe { eden_rust_mm_is_big_page_continuous(handle, 0x2_0000) },
            0
        );
        assert_eq!(
            unsafe { eden_rust_mm_set_big_page_continuous(handle, 0x2_0000, 1) },
            1
        );
        assert_eq!(
            unsafe { eden_rust_mm_is_big_page_continuous(handle, 0x2_0000) },
            1
        );
        unsafe { eden_rust_mm_destroy(handle) };
    }

    #[test]
    fn ffi_mapping_state_and_translation_follow_rust_core() {
        let handle = eden_rust_mm_create(32, 16, 12);
        assert!(!handle.is_null());
        assert_eq!(unsafe { eden_rust_mm_entry_type(handle, 0x4000, 0) }, 0);
        assert_eq!(
            unsafe { eden_rust_mm_map(handle, 0x4000, 0x80_0000, 0x1000, 0) },
            1
        );
        assert_eq!(unsafe { eden_rust_mm_entry_type(handle, 0x4000, 0) }, 2);
        let mut device = 0;
        assert_eq!(
            unsafe { eden_rust_mm_gpu_to_cpu(handle, 0x4123, &mut device) },
            1
        );
        assert_eq!(device, 0x80_0123);
        assert_eq!(unsafe { eden_rust_mm_unmap(handle, 0, 0x1_0000) }, 1);
        assert_eq!(
            unsafe { eden_rust_mm_gpu_to_cpu(handle, 0x4000, &mut device) },
            0
        );
        unsafe { eden_rust_mm_destroy(handle) };
    }

    #[test]
    fn ffi_supports_incremental_entry_updates() {
        let handle = eden_rust_mm_create(32, 16, 12);
        assert!(!handle.is_null());
        assert_eq!(unsafe { eden_rust_mm_entry_type(handle, 0x5000, 0) }, 0);
        assert_eq!(
            unsafe { eden_rust_mm_set_entry_type(handle, 0x5000, 0, 1) },
            1
        );
        assert_eq!(unsafe { eden_rust_mm_entry_type(handle, 0x5000, 0) }, 1);
        assert_eq!(
            unsafe { eden_rust_mm_set_entry_type(handle, 0x5000, 0, 2) },
            1
        );
        assert_eq!(unsafe { eden_rust_mm_entry_type(handle, 0x5000, 0) }, 2);
        unsafe { eden_rust_mm_destroy(handle) };
    }

    #[test]
    fn ffi_serializes_concurrent_page_state_queries_and_updates() {
        let handle = eden_rust_mm_create(32, 16, 12);
        assert!(!handle.is_null());
        let handle_address = handle as usize;
        let writer = std::thread::spawn(move || {
            let handle = handle_address as *mut EdenRustMemoryManager;
            for index in 0..2_000 {
                let state = if index % 2 == 0 { 1 } else { 2 };
                assert_eq!(
                    unsafe { eden_rust_mm_set_entry_type(handle, 0x5000, 0, state) },
                    1
                );
            }
        });
        let handle_address = handle as usize;
        let reader = std::thread::spawn(move || {
            let handle = handle_address as *const EdenRustMemoryManager;
            for _ in 0..2_000 {
                assert!(matches!(
                    unsafe { eden_rust_mm_entry_type(handle, 0x5000, 0) },
                    0..=2
                ));
            }
        });
        writer.join().unwrap();
        reader.join().unwrap();
        unsafe { eden_rust_mm_destroy(handle) };
    }
}

mod maxwell_decode;

/// Decode one Maxwell GPU instruction to its ordinal in `maxwell.inc`.
/// Returns `u32::MAX` when no encoding matches.
#[unsafe(no_mangle)]
pub extern "C" fn eden_rust_maxwell_decode(instruction: u64) -> u32 {
    maxwell_decode::decode(instruction).unwrap_or(u32::MAX)
}

mod play_time;

/// Split a stored play-time duration into total hours and minute/second remainders.
/// Returns zero when any output pointer is null.
///
/// # Safety
/// Every non-null output pointer must be valid, correctly aligned, and writable for one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eden_rust_play_time_split(
    total_seconds: u64,
    hours_out: *mut u64,
    minutes_out: *mut u32,
    seconds_out: *mut u32,
) -> u8 {
    if hours_out.is_null() || minutes_out.is_null() || seconds_out.is_null() {
        return 0;
    }
    let (hours, minutes, seconds) = play_time::split_play_time(total_seconds);
    // SAFETY: all three output pointers were checked for null and are caller-owned output slots.
    unsafe {
        hours_out.write(hours);
        minutes_out.write(minutes);
        seconds_out.write(seconds);
    }
    1
}

/// Combine the three values from the Qt spin boxes into seconds.
/// Returns zero when the output pointer is null.
///
/// # Safety
/// A non-null output pointer must be valid, correctly aligned, and writable for one `u64` value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eden_rust_play_time_total_seconds(
    hours: u32,
    minutes: u32,
    seconds: u32,
    total_seconds_out: *mut u64,
) -> u8 {
    if total_seconds_out.is_null() {
        return 0;
    }
    // SAFETY: the output pointer was checked for null and is a caller-owned output slot.
    unsafe {
        total_seconds_out.write(play_time::total_play_time_seconds(hours, minutes, seconds));
    }
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn eden_rust_play_time_is_valid(total_seconds: u64) -> u8 {
    u8::from(play_time::is_play_time_valid(total_seconds))
}

mod watchpoint;

/// Find the first watchpoint overlapping a memory access with a matching access mask.
/// Returns `u32::MAX` when the pointer is null or no watchpoint matches.
///
/// # Safety
/// When `watchpoint_count` is nonzero, `watchpoints` must point to that many contiguous
/// C++ records with the layout asserted by the caller and valid `u64, u64, u8` fields.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eden_rust_match_watchpoint(
    watchpoints: *const watchpoint::DebugWatchpoint,
    watchpoint_count: u32,
    address: u64,
    size: u64,
    access_type: u8,
) -> u32 {
    if watchpoints.is_null() || watchpoint_count == 0 {
        return u32::MAX;
    }
    // SAFETY: the caller promises a valid contiguous array for the supplied count.
    let watchpoints = unsafe { std::slice::from_raw_parts(watchpoints, watchpoint_count as usize) };
    watchpoint::matching_watchpoint_index(watchpoints, address, size, access_type)
        .map_or(u32::MAX, |index| index as u32)
}
mod maxwell_control_flow;

/// Map a Maxwell opcode ordinal to its control-flow stack token, or 255 if invalid.
#[unsafe(no_mangle)]
pub extern "C" fn eden_rust_maxwell_opcode_token(opcode: u32) -> u8 {
    maxwell_control_flow::opcode_token(opcode).unwrap_or(u8::MAX)
}

/// Return one when the opcode has an absolute jump target, otherwise zero.
#[unsafe(no_mangle)]
pub extern "C" fn eden_rust_maxwell_is_absolute_jump(opcode: u32) -> u8 {
    u8::from(maxwell_control_flow::is_absolute_jump(opcode))
}

/// Return zero/one for false/true and two when the opcode is not a supported branch.
#[unsafe(no_mangle)]
pub extern "C" fn eden_rust_maxwell_has_flow_test(opcode: u32) -> u8 {
    match maxwell_control_flow::has_flow_test(opcode) {
        Some(false) => 0,
        Some(true) => 1,
        None => 2,
    }
}

/// Find the newest stack entry with `token`, writing its raw Location offset.
///
/// # Safety
/// When `entry_count` is nonzero, `entries` must point to that many contiguous
/// `maxwell_control_flow::StackEntry` ABI records. `target_out` must be writable
/// `u32` storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eden_rust_maxwell_stack_peek(
    entries: *const c_void,
    entry_count: usize,
    token: u32,
    target_out: *mut u32,
) -> u8 {
    if target_out.is_null() || entry_count == 0 || entries.is_null() {
        return 0;
    }
    // SAFETY: the caller guarantees a contiguous array with the documented ABI layout.
    let entries = unsafe {
        std::slice::from_raw_parts(
            entries.cast::<maxwell_control_flow::StackEntry>(),
            entry_count,
        )
    };
    let Some(target) = maxwell_control_flow::stack_peek(entries, token) else {
        return 0;
    };
    // SAFETY: caller promises `target_out` is valid writable storage.
    unsafe { target_out.write(target) };
    1
}

/// Return the number of stack entries retained by Remove, or usize::MAX for an invalid pointer.
///
/// # Safety
/// When `entry_count` is nonzero, `entries` must point to that many contiguous
/// `maxwell_control_flow::StackEntry` ABI records.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn eden_rust_maxwell_stack_remove_prefix_len(
    entries: *const c_void,
    entry_count: usize,
    token: u32,
) -> usize {
    if entry_count == 0 {
        return 0;
    }
    if entries.is_null() {
        return usize::MAX;
    }
    // SAFETY: the caller guarantees a contiguous array with the documented ABI layout.
    let entries = unsafe {
        std::slice::from_raw_parts(
            entries.cast::<maxwell_control_flow::StackEntry>(),
            entry_count,
        )
    };
    maxwell_control_flow::stack_remove_prefix_len(entries, token)
}

#[cfg(test)]
mod maxwell_flow_ffi_tests {
    use super::*;

    #[test]
    fn ffi_stack_helpers_match_latest_entry_and_remove_prefix() {
        let entries = [
            maxwell_control_flow::StackEntry {
                token: 1,
                target: 0x1008,
            },
            maxwell_control_flow::StackEntry {
                token: 2,
                target: 0x2014,
            },
            maxwell_control_flow::StackEntry {
                token: 1,
                target: 0x3008,
            },
        ];
        let entries_ptr = entries.as_ptr().cast::<c_void>();
        let mut target = 0;

        assert_eq!(
            unsafe { eden_rust_maxwell_stack_peek(entries_ptr, entries.len(), 1, &mut target) },
            1
        );
        assert_eq!(target, 0x3008);
        assert_eq!(
            unsafe { eden_rust_maxwell_stack_remove_prefix_len(entries_ptr, entries.len(), 1) },
            2
        );
        assert_eq!(
            unsafe { eden_rust_maxwell_stack_remove_prefix_len(entries_ptr, entries.len(), 3) },
            entries.len()
        );
    }

    #[test]
    fn ffi_stack_helpers_reject_null_buffers_without_panicking() {
        let mut target = 0;
        assert_eq!(
            unsafe { eden_rust_maxwell_stack_peek(ptr::null(), 1, 1, &mut target) },
            0
        );
        assert_eq!(
            unsafe { eden_rust_maxwell_stack_remove_prefix_len(ptr::null(), 1, 1) },
            usize::MAX
        );
        assert_eq!(
            unsafe { eden_rust_maxwell_stack_peek(ptr::null(), 0, 1, &mut target) },
            0
        );
        assert_eq!(
            unsafe { eden_rust_maxwell_stack_remove_prefix_len(ptr::null(), 0, 1) },
            0
        );
    }
}

mod arm_cp15;

#[unsafe(no_mangle)]
pub extern "C" fn eden_rust_cp15_classify_send_one_word(
    two: u8,
    opc1: u32,
    crn: u32,
    crm: u32,
    opc2: u32,
) -> u8 {
    arm_cp15::classify_send_one_word(two, opc1, crn, crm, opc2)
}
