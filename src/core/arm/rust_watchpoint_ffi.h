// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <cstdint>

extern "C" {
std::uint32_t eden_rust_match_watchpoint(const void* watchpoints, std::uint32_t watchpoint_count,
                                         std::uint64_t address, std::uint64_t size,
                                         std::uint8_t access_type);
}
