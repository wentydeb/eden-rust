// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <cstddef>
#include <cstdint>

extern "C" {
struct EdenRustMemoryManager;
using EdenRustMmCacheCallback = void (*)(void*, std::uint64_t, std::size_t, std::uint32_t);
using EdenRustMmReadCallback = void (*)(void*, std::uint64_t, std::uint8_t*, std::size_t);
using EdenRustMmWriteCallback = void (*)(void*, std::uint64_t, const std::uint8_t*, std::size_t);

EdenRustMemoryManager* eden_rust_mm_create(std::size_t address_space_bits,
                                            std::size_t big_page_bits,
                                            std::size_t page_bits);
void eden_rust_mm_destroy(EdenRustMemoryManager* handle);
std::uint8_t eden_rust_mm_read_block(const EdenRustMemoryManager* handle,
                                    std::uint64_t gpu_address, std::uint8_t* destination,
                                    std::size_t size, std::uint32_t cache_type,
                                    std::uint8_t unsafe_access, void* context,
                                    EdenRustMmCacheCallback flush,
                                    EdenRustMmReadCallback read);
std::uint8_t eden_rust_mm_write_block(EdenRustMemoryManager* handle,
                                     std::uint64_t gpu_address, const std::uint8_t* source,
                                     std::size_t size, std::uint32_t cache_type,
                                     std::uint8_t unsafe_access, void* context,
                                     EdenRustMmCacheCallback invalidate,
                                     EdenRustMmWriteCallback write);
std::uint8_t eden_rust_mm_map(EdenRustMemoryManager* handle, std::uint64_t gpu_address,
                              std::uint64_t device_address, std::size_t size,
                              std::uint8_t big_pages);
std::uint8_t eden_rust_mm_map_with_kind(EdenRustMemoryManager* handle,
                                        std::uint64_t gpu_address,
                                        std::uint64_t device_address, std::size_t size,
                                        std::uint8_t big_pages, std::uint8_t pte_kind);
std::uint8_t eden_rust_mm_get_page_kind(const EdenRustMemoryManager* handle,
                                        std::uint64_t gpu_address);
std::size_t eden_rust_mm_get_memory_layout_size(const EdenRustMemoryManager* handle,
                                                std::uint64_t gpu_address,
                                                std::size_t max_size);
std::uint8_t eden_rust_mm_map_sparse(EdenRustMemoryManager* handle, std::uint64_t gpu_address,
                                     std::size_t size, std::uint8_t big_pages);
std::uint8_t eden_rust_mm_unmap(EdenRustMemoryManager* handle, std::uint64_t gpu_address,
                                std::size_t size);
std::uint8_t eden_rust_mm_set_entry_type(EdenRustMemoryManager* handle,
                                        std::uint64_t gpu_address, std::uint8_t big_page,
                                        std::uint8_t entry_type);
std::uint8_t eden_rust_mm_entry_type(const EdenRustMemoryManager* handle,
                                     std::uint64_t gpu_address, std::uint8_t big_page);
std::uint8_t eden_rust_mm_set_big_page_continuous(EdenRustMemoryManager* handle,
                                                  std::uint64_t gpu_address,
                                                  std::uint8_t continuous);
std::uint8_t eden_rust_mm_is_big_page_continuous(const EdenRustMemoryManager* handle,
                                                 std::uint64_t gpu_address);
std::uint8_t eden_rust_mm_is_granular_range(const EdenRustMemoryManager* handle,
                                            std::uint64_t gpu_address, std::size_t size);
std::uint8_t eden_rust_mm_is_fully_mapped_range(const EdenRustMemoryManager* handle,
                                                std::uint64_t gpu_address, std::size_t size);
std::uint8_t eden_rust_mm_is_continuous_range(const EdenRustMemoryManager* handle,
                                              std::uint64_t gpu_address, std::size_t size);
std::size_t eden_rust_mm_max_continuous_range(const EdenRustMemoryManager* handle,
                                              std::uint64_t gpu_address, std::size_t size);
std::uint8_t eden_rust_mm_gpu_to_cpu(const EdenRustMemoryManager* handle,
                                     std::uint64_t gpu_address,
                                     std::uint64_t* device_address_out);
}
