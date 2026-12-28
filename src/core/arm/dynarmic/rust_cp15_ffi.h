// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later

#pragma once

#include <cstdint>

inline constexpr std::uint8_t EDEN_RUST_CP15_UNKNOWN = 0;
inline constexpr std::uint8_t EDEN_RUST_CP15_FLUSH_PREFETCH = 1;
inline constexpr std::uint8_t EDEN_RUST_CP15_DATA_SYNC_BARRIER = 2;
inline constexpr std::uint8_t EDEN_RUST_CP15_DATA_MEMORY_BARRIER = 3;
inline constexpr std::uint8_t EDEN_RUST_CP15_THREAD_UPRW = 4;

extern "C" std::uint8_t eden_rust_cp15_classify_send_one_word(std::uint8_t two, std::uint32_t opc1,
                                                               std::uint32_t crn, std::uint32_t crm,
                                                               std::uint32_t opc2);
