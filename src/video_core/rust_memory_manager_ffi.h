// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <cstddef>
#include <cstdint>

extern "C" {
struct EdenRustMemoryManager;

EdenRustMemoryManager* eden_rust_mm_create(std::size_t address_space_bits,
                                            std::size_t big_page_bits,
                                            std::size_t page_bits);
void eden_rust_mm_destroy(EdenRustMemoryManager* handle);
std::uint8_t eden_rust_mm_map(EdenRustMemoryManager* handle, std::uint64_t gpu_address,
                              std::uint64_t device_address, std::size_t size,
                              std::uint8_t big_pages);
std::uint8_t eden_rust_mm_map_sparse(EdenRustMemoryManager* handle, std::uint64_t gpu_address,
                                     std::size_t size, std::uint8_t big_pages);
std::uint8_t eden_rust_mm_unmap(EdenRustMemoryManager* handle, std::uint64_t gpu_address,
                                std::size_t size);
std::uint8_t eden_rust_mm_set_entry_type(EdenRustMemoryManager* handle,
                                        std::uint64_t gpu_address, std::uint8_t big_page,
                                        std::uint8_t entry_type);
std::uint8_t eden_rust_mm_entry_type(const EdenRustMemoryManager* handle,
                                     std::uint64_t gpu_address, std::uint8_t big_page);
std::uint8_t eden_rust_mm_gpu_to_cpu(const EdenRustMemoryManager* handle,
                                     std::uint64_t gpu_address,
                                     std::uint64_t* device_address_out);
}
