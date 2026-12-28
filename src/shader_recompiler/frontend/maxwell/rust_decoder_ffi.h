// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later
#pragma once

#include <cstdint>

extern "C" {
// Returns the stable ordinal from maxwell.inc, or UINT32_MAX for invalid words.
std::uint32_t eden_rust_maxwell_decode(std::uint64_t instruction);
}
