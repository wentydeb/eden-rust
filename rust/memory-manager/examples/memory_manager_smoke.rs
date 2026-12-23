// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later

use eden_memory_manager::{EntryType, MemoryManager, PteKind};
use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let mut manager = MemoryManager::with_geometry(32, 16, 12)?;

    manager.map_with_kind(0x4000, 0x10_0000, 0x2000, PteKind::Z16, false)?;
    manager.map(0x6000, 0x50_0000, 0x1000, false)?;

    assert_eq!(manager.gpu_to_cpu_address(0x4123), Some(0x10_0123));
    assert_eq!(
        manager.gpu_to_cpu_address_in_range(0x3000, 0x4000),
        Some(0x10_0000)
    );
    assert!(manager.is_fully_mapped_range(0x4000, 0x3000));
    assert!(manager.is_continuous_range(0x4000, 0x2000));
    assert_eq!(manager.max_continuous_range(0x4000, 0x3000), 0x2000);
    assert_eq!(manager.get_memory_layout_size(0x4000, 1), 0x2000);
    assert_eq!(
        manager.get_submapped_ranges(0x4000, 0x4000)?,
        vec![(0x4000, 0x2000), (0x6000, 0x1000)]
    );
    assert_eq!(
        manager.get_submapped_device_ranges(0x4000, 0x4000)?,
        vec![(0x10_0000, 0x2000), (0x50_0000, 0x1000)]
    );

    manager.map_sparse(0x2_0000, 0x1_0000, true)?;
    assert_eq!(
        manager.entry_type(0x2_0000, true),
        Some(EntryType::Reserved)
    );
    assert!(!manager.is_fully_mapped_range(0x2_0000, 0x1000));
    assert!(manager.get_submapped_ranges(0x2_0000, 0x1_0000)?.is_empty());

    manager.unmap(0x0000, 0x1_0000)?;
    assert_eq!(manager.gpu_to_cpu_address(0x4000), None);

    println!("PASS: Rust MemoryManager smoke test completed.");
    println!("Scope: incremental mapping core only; this is not a runnable Eden emulator.");
    Ok(())
}
