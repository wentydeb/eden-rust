// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <cstdint>

extern "C" {
std::uint8_t eden_rust_play_time_split(std::uint64_t total_seconds, std::uint64_t* hours_out,
                                       std::uint32_t* minutes_out,
                                       std::uint32_t* seconds_out);
std::uint8_t eden_rust_play_time_total_seconds(std::uint32_t hours, std::uint32_t minutes,
                                               std::uint32_t seconds,
                                               std::uint64_t* total_seconds_out);
std::uint8_t eden_rust_play_time_is_valid(std::uint64_t total_seconds);
}
