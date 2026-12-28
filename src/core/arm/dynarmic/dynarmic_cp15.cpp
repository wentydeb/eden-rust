// SPDX-FileCopyrightText: Copyright 2026 Eden Emulator Project
// SPDX-License-Identifier: GPL-3.0-or-later

// SPDX-FileCopyrightText: 2017 Citra Emulator Project
// SPDX-License-Identifier: GPL-2.0-or-later

#include <format>
#include "common/logging.h"
#include "core/arm/dynarmic/arm_dynarmic_32.h"
#include "core/arm/dynarmic/dynarmic_cp15.h"
#ifdef EDEN_RUST_CP15_CLASSIFIER
#include "core/arm/dynarmic/rust_cp15_ffi.h"
#endif
#include "core/core.h"
#include "core/core_timing.h"

#ifdef _MSC_VER
#include <intrin.h>
#endif

using Callback = Dynarmic::A32::Coprocessor::Callback;
using CallbackOrAccessOneWord = Dynarmic::A32::Coprocessor::CallbackOrAccessOneWord;
using CallbackOrAccessTwoWords = Dynarmic::A32::Coprocessor::CallbackOrAccessTwoWords;

template <>
struct std::formatter<Dynarmic::A32::CoprocReg> {
    constexpr auto parse(format_parse_context& ctx) {
        return ctx.begin();
    }
    template <typename FormatContext>
    auto format(const Dynarmic::A32::CoprocReg& reg, FormatContext& ctx) const {
        return std::format_to(ctx.out(), "cp{}", static_cast<size_t>(reg));
    }
};

namespace Core {

static u32 dummy_value;

std::optional<Callback> DynarmicCP15::CompileInternalOperation(bool two, unsigned opc1,
                                                               CoprocReg CRd, CoprocReg CRn,
                                                               CoprocReg CRm, unsigned opc2) {
    LOG_CRITICAL(Core_ARM, "CP15: cdp{} p15, {}, {}, {}, {}, {}", two ? "2" : "", opc1, CRd, CRn,
                 CRm, opc2);
    return std::nullopt;
}

CallbackOrAccessOneWord DynarmicCP15::CompileSendOneWord(bool two, unsigned opc1, CoprocReg CRn,
                                                         CoprocReg CRm, unsigned opc2) {
    bool flush_prefetch_buffer;
    bool data_sync_barrier;
    bool data_memory_barrier;
    bool thread_uprw;
#ifdef EDEN_RUST_CP15_CLASSIFIER
    static_assert(static_cast<std::uint32_t>(CoprocReg::C0) == 0);
    static_assert(static_cast<std::uint32_t>(CoprocReg::C5) == 5);
    static_assert(static_cast<std::uint32_t>(CoprocReg::C7) == 7);
    static_assert(static_cast<std::uint32_t>(CoprocReg::C10) == 10);
    static_assert(static_cast<std::uint32_t>(CoprocReg::C13) == 13);
    const auto operation = eden_rust_cp15_classify_send_one_word(
        static_cast<std::uint8_t>(two), opc1, static_cast<std::uint32_t>(CRn),
        static_cast<std::uint32_t>(CRm), opc2);
    flush_prefetch_buffer = operation == EDEN_RUST_CP15_FLUSH_PREFETCH;
    data_sync_barrier = operation == EDEN_RUST_CP15_DATA_SYNC_BARRIER;
    data_memory_barrier = operation == EDEN_RUST_CP15_DATA_MEMORY_BARRIER;
    thread_uprw = operation == EDEN_RUST_CP15_THREAD_UPRW;
#else
    flush_prefetch_buffer = !two && CRn == CoprocReg::C7 && opc1 == 0 && CRm == CoprocReg::C5 &&
                           opc2 == 4;
    data_sync_barrier = !two && CRn == CoprocReg::C7 && opc1 == 0 && CRm == CoprocReg::C10 &&
                        opc2 == 4;
    data_memory_barrier = !two && CRn == CoprocReg::C7 && opc1 == 0 && CRm == CoprocReg::C10 &&
                          opc2 == 5;
    thread_uprw = !two && CRn == CoprocReg::C13 && opc1 == 0 && CRm == CoprocReg::C0 && opc2 == 2;
#endif

    if (flush_prefetch_buffer) {
        // CP15_FLUSH_PREFETCH_BUFFER
        // This is a dummy write, we ignore the value written here.
        return &dummy_value;
    }

    if (data_sync_barrier) {
        // CP15_DATA_SYNC_BARRIER
        return Callback{
            [](void*, std::uint32_t, std::uint32_t) -> std::uint64_t {
#if defined(_MSC_VER) && defined(ARCHITECTURE_x86_64)
                _mm_mfence();
                _mm_lfence();
#elif defined(_MSC_VER) && defined(ARCHITECTURE_arm64)
                _Memory_barrier();
#else
                __sync_synchronize();
#endif
                return 0;
            },
            std::nullopt,
        };
    }

    if (data_memory_barrier) {
        // CP15_DATA_MEMORY_BARRIER
        return Callback{
            [](void*, std::uint32_t, std::uint32_t) -> std::uint64_t {
#if defined(_MSC_VER) && defined(ARCHITECTURE_x86_64)
                _mm_mfence();
#elif defined(_MSC_VER) && defined(ARCHITECTURE_arm64)
                _Memory_barrier();
#else
                __sync_synchronize();
#endif
                return 0;
            },
            std::nullopt,
        };
    }

    if (thread_uprw) {
        // CP15_THREAD_UPRW
        return &uprw;
    }

    LOG_CRITICAL(Core_ARM, "CP15: mcr{} p15, {}, <Rt>, {}, {}, {}", two ? "2" : "", opc1, CRn, CRm,
                 opc2);
    return {};
}

CallbackOrAccessTwoWords DynarmicCP15::CompileSendTwoWords(bool two, unsigned opc, CoprocReg CRm) {
    LOG_CRITICAL(Core_ARM, "CP15: mcrr{} p15, {}, <Rt>, <Rt2>, {}", two ? "2" : "", opc, CRm);
    return {};
}

CallbackOrAccessOneWord DynarmicCP15::CompileGetOneWord(bool two, unsigned opc1, CoprocReg CRn,
                                                        CoprocReg CRm, unsigned opc2) {
    if (!two && CRn == CoprocReg::C13 && opc1 == 0 && CRm == CoprocReg::C0) {
        switch (opc2) {
        case 2:
            // CP15_THREAD_UPRW
            return &uprw;
        case 3:
            // CP15_THREAD_URO
            return &uro;
        }
    }

    LOG_CRITICAL(Core_ARM, "CP15: mrc{} p15, {}, <Rt>, {}, {}, {}", two ? "2" : "", opc1, CRn, CRm,
                 opc2);
    return {};
}

CallbackOrAccessTwoWords DynarmicCP15::CompileGetTwoWords(bool two, unsigned opc, CoprocReg CRm) {
    if (!two && opc == 0 && CRm == CoprocReg::C14) {
        // CNTPCT
        const auto callback = [](void* arg, u32, u32) -> u64 {
            const auto& parent_arg = *static_cast<ArmDynarmic32*>(arg);
            return parent_arg.m_system.CoreTiming().GetClockTicks();
        };
        return Callback{callback, &parent};
    }

    LOG_CRITICAL(Core_ARM, "CP15: mrrc{} p15, {}, <Rt>, <Rt2>, {}", two ? "2" : "", opc, CRm);
    return {};
}

std::optional<Callback> DynarmicCP15::CompileLoadWords(bool two, bool long_transfer, CoprocReg CRd,
                                                       std::optional<u8> option) {
    if (option) {
        LOG_CRITICAL(Core_ARM, "CP15: mrrc{}{} p15, {}, [...], {}", two ? "2" : "",
                     long_transfer ? "l" : "", CRd, *option);
    } else {
        LOG_CRITICAL(Core_ARM, "CP15: mrrc{}{} p15, {}, [...]", two ? "2" : "",
                     long_transfer ? "l" : "", CRd);
    }
    return std::nullopt;
}

std::optional<Callback> DynarmicCP15::CompileStoreWords(bool two, bool long_transfer, CoprocReg CRd,
                                                        std::optional<u8> option) {
    if (option) {
        LOG_CRITICAL(Core_ARM, "CP15: mrrc{}{} p15, {}, [...], {}", two ? "2" : "",
                     long_transfer ? "l" : "", CRd, *option);
    } else {
        LOG_CRITICAL(Core_ARM, "CP15: mrrc{}{} p15, {}, [...]", two ? "2" : "",
                     long_transfer ? "l" : "", CRd);
    }
    return std::nullopt;
}

} // namespace Core
