// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <cstdint>

extern "C" {
std::uint8_t eden_rust_maxwell_opcode_token(std::uint32_t opcode);
std::uint8_t eden_rust_maxwell_is_absolute_jump(std::uint32_t opcode);
std::uint8_t eden_rust_maxwell_has_flow_test(std::uint32_t opcode);
}
