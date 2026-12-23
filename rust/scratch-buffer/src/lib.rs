// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: Copyright 2022 yuzu Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
//
// Rust adaptation of common.memory:scratch_buffer. The source uses memcpy for
// preservation, so this implementation limits T to Copy and exposes uninitialized
// slots as MaybeUninit<T> rather than allowing safe reads of uninitialized values.

use std::mem::MaybeUninit;

/// Heap-allocated scratch storage whose slots are initially uninitialized.
///
/// `resize` grows without clearing and preserves existing slots. Shrinking only
/// changes the visible length; capacity and contents remain intact. The
/// `resize_destructive` method discards contents only when growth is required.
pub struct ScratchBuffer<T: Copy> {
    last_requested_size: usize,
    buffer_capacity: usize,
    buffer: Vec<MaybeUninit<T>>,
}

impl<T: Copy> ScratchBuffer<T> {
    /// Create an empty buffer.
    pub fn new() -> Self {
        Self {
            last_requested_size: 0,
            buffer_capacity: 0,
            buffer: Vec::new(),
        }
    }

    /// Allocate `initial_capacity` uninitialized slots and make them visible.
    pub fn with_capacity(initial_capacity: usize) -> Self {
        let mut buffer = Vec::with_capacity(initial_capacity);
        buffer.resize_with(initial_capacity, MaybeUninit::uninit);
        Self {
            last_requested_size: initial_capacity,
            buffer_capacity: initial_capacity,
            buffer,
        }
    }

    /// Change the visible size, growing storage only when necessary.
    ///
    /// Existing initialized and uninitialized slots are preserved when growing.
    pub fn resize(&mut self, size: usize) {
        if size > self.buffer_capacity {
            self.buffer.resize_with(size, MaybeUninit::uninit);
            self.buffer_capacity = size;
        }
        self.last_requested_size = size;
    }

    /// Change visible size, discarding previous contents if storage must grow.
    pub fn resize_destructive(&mut self, size: usize) {
        if size > self.buffer_capacity {
            self.buffer.clear();
            self.buffer.resize_with(size, MaybeUninit::uninit);
            self.buffer_capacity = size;
        }
        self.last_requested_size = size;
    }

    /// Borrow the visible slots without assuming they have been initialized.
    pub fn as_uninit_slice(&self) -> &[MaybeUninit<T>] {
        &self.buffer[..self.last_requested_size]
    }

    /// Mutably borrow the visible slots without assuming they have been initialized.
    pub fn as_uninit_slice_mut(&mut self) -> &mut [MaybeUninit<T>] {
        &mut self.buffer[..self.last_requested_size]
    }

    /// Return an uninitialized-capable reference to a visible slot.
    pub fn get(&self, index: usize) -> Option<&MaybeUninit<T>> {
        self.as_uninit_slice().get(index)
    }

    /// Return a mutable uninitialized-capable reference to a visible slot.
    pub fn get_mut(&mut self, index: usize) -> Option<&mut MaybeUninit<T>> {
        self.as_uninit_slice_mut().get_mut(index)
    }

    /// Pointer to the first slot, which may be uninitialized.
    pub fn as_ptr(&self) -> *const MaybeUninit<T> {
        self.buffer.as_ptr()
    }

    /// Mutable pointer to the first slot, which may be uninitialized.
    pub fn as_mut_ptr(&mut self) -> *mut MaybeUninit<T> {
        self.buffer.as_mut_ptr()
    }

    /// Number of currently visible slots.
    pub const fn len(&self) -> usize {
        self.last_requested_size
    }

    /// Whether the visible range is empty.
    pub const fn is_empty(&self) -> bool {
        self.last_requested_size == 0
    }

    /// Logical capacity retained by this buffer.
    pub const fn capacity(&self) -> usize {
        self.buffer_capacity
    }

    /// Exchange contents, sizes, and capacities with another buffer.
    pub fn swap(&mut self, other: &mut Self) {
        std::mem::swap(self, other);
    }
}

impl<T: Copy> Default for ScratchBuffer<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::ScratchBuffer;

    #[test]
    fn default_is_empty_and_exposes_no_slots() {
        let buffer = ScratchBuffer::<u32>::new();
        assert!(buffer.is_empty());
        assert_eq!(buffer.len(), 0);
        assert_eq!(buffer.capacity(), 0);
        assert!(buffer.as_uninit_slice().is_empty());
    }

    #[test]
    fn grow_preserves_initialized_slots_and_adds_uninitialized_slots() {
        let mut buffer = ScratchBuffer::with_capacity(2);
        buffer.get_mut(0).unwrap().write(0x1234_u32);
        buffer.get_mut(1).unwrap().write(0x5678_u32);

        buffer.resize(5);
        assert_eq!(buffer.len(), 5);
        assert_eq!(buffer.capacity(), 5);
        // SAFETY: slots 0 and 1 were explicitly initialized above and resize
        // preserves their MaybeUninit values.
        unsafe {
            assert_eq!(*buffer.get(0).unwrap().assume_init_ref(), 0x1234);
            assert_eq!(*buffer.get(1).unwrap().assume_init_ref(), 0x5678);
        }
    }

    #[test]
    fn shrink_and_regrow_within_capacity_preserves_slots() {
        let mut buffer = ScratchBuffer::with_capacity(4);
        buffer.get_mut(3).unwrap().write(99_u32);
        buffer.resize(2);
        assert_eq!(buffer.capacity(), 4);
        assert!(buffer.get(3).is_none());

        buffer.resize(4);
        // SAFETY: slot 3 was initialized before shrinking; no growth allocation
        // or destructive resize occurred while it was hidden.
        unsafe {
            assert_eq!(*buffer.get(3).unwrap().assume_init_ref(), 99);
        }
    }

    #[test]
    fn destructive_resize_discards_contents_only_when_growth_is_needed() {
        let mut buffer = ScratchBuffer::with_capacity(2);
        buffer.get_mut(0).unwrap().write(7_u32);
        buffer.resize_destructive(1);
        // No growth occurred, so the old slot remains available.
        // SAFETY: slot 0 was initialized and resize_destructive did not grow.
        unsafe {
            assert_eq!(*buffer.get(0).unwrap().assume_init_ref(), 7);
        }

        buffer.resize_destructive(3);
        assert_eq!(buffer.len(), 3);
        assert_eq!(buffer.capacity(), 3);
        buffer.get_mut(0).unwrap().write(11_u32);
        // SAFETY: slot 0 was explicitly initialized after destructive growth.
        unsafe {
            assert_eq!(*buffer.get(0).unwrap().assume_init_ref(), 11);
        }
    }

    #[test]
    fn zero_size_retains_allocated_capacity() {
        let mut buffer = ScratchBuffer::<u8>::with_capacity(16);
        buffer.resize(0);
        assert!(buffer.is_empty());
        assert_eq!(buffer.capacity(), 16);
        buffer.resize(16);
        assert_eq!(buffer.as_uninit_slice().len(), 16);
    }

    #[test]
    fn swap_exchanges_storage_and_visible_sizes() {
        let mut left = ScratchBuffer::with_capacity(2);
        let mut right = ScratchBuffer::with_capacity(5);
        left.get_mut(0).unwrap().write(3_u8);
        right.get_mut(4).unwrap().write(8_u8);

        left.swap(&mut right);
        assert_eq!(left.capacity(), 5);
        assert_eq!(right.capacity(), 2);
        // SAFETY: the initialized slots move with their respective buffers.
        unsafe {
            assert_eq!(*left.get(4).unwrap().assume_init_ref(), 8);
            assert_eq!(*right.get(0).unwrap().assume_init_ref(), 3);
        }
    }
}
