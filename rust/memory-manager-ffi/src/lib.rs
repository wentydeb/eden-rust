// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later

use eden_memory_manager::{EntryType, MemoryManager, MemoryManagerError};
use std::ptr;

pub struct EdenRustMemoryManager {
    manager: MemoryManager,
}

#[unsafe(no_mangle)]
pub extern "C" fn eden_rust_mm_create(
    address_space_bits: usize,
    big_page_bits: usize,
    page_bits: usize,
) -> *mut EdenRustMemoryManager {
    match MemoryManager::with_geometry(address_space_bits, big_page_bits, page_bits) {
        Ok(manager) => Box::into_raw(Box::new(EdenRustMemoryManager { manager })),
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
    let Some(handle) = (unsafe { handle.as_mut() }) else {
        return 0;
    };
    let big_pages = big_pages != 0;
    let result = handle
        .manager
        .map(gpu_address, device_address, size, big_pages);
    let result = if result == Err(MemoryManagerError::SmallPageTableDisabled) && !big_pages {
        handle.manager.map(gpu_address, device_address, size, true)
    } else {
        result
    };
    u8::from(result.is_ok())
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
    let Some(handle) = (unsafe { handle.as_mut() }) else {
        return 0;
    };
    u8::from(
        handle
            .manager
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
    let Some(handle) = (unsafe { handle.as_mut() }) else {
        return 0;
    };
    u8::from(handle.manager.unmap(gpu_address, size).is_ok())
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
    let Some(handle) = (unsafe { handle.as_mut() }) else {
        return 0;
    };
    let entry_type = match entry_type {
        0 => EntryType::Free,
        1 => EntryType::Reserved,
        2 => EntryType::Mapped,
        _ => return 0,
    };
    u8::from(
        handle
            .manager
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
    match handle.manager.entry_type(gpu_address, big_page != 0) {
        Some(EntryType::Free) => 0,
        Some(EntryType::Reserved) => 1,
        Some(EntryType::Mapped) => 2,
        None => u8::MAX,
    }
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
    let Some(device_address) = handle.manager.gpu_to_cpu_address(gpu_address) else {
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
}
