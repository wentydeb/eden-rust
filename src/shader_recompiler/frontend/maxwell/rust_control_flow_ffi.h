// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <cstddef>
#include <cstdint>

struct EdenRustMaxwellStackEntry {
    std::uint32_t token;
    std::uint32_t target;
};

extern "C" {
std::uint8_t eden_rust_maxwell_opcode_token(std::uint32_t opcode);
std::uint8_t eden_rust_maxwell_is_absolute_jump(std::uint32_t opcode);
std::uint8_t eden_rust_maxwell_has_flow_test(std::uint32_t opcode);
std::uint8_t eden_rust_maxwell_stack_peek(const EdenRustMaxwellStackEntry* entries,
                                         std::size_t entry_count, std::uint32_t token,
                                         std::uint32_t* target_out);
std::size_t eden_rust_maxwell_stack_remove_prefix_len(const EdenRustMaxwellStackEntry* entries,
                                                      std::size_t entry_count,
                                                      std::uint32_t token);
}
