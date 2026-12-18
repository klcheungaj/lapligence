// llg_compiler.h — compiler-dependent attributes shared by the runtime and
// generated models.
//
// This header and llg_platform.h/llg_platform_native.h are the only runtime
// files that test compiler or operating-system macros; other runtime sources
// and generated code use the neutral names defined here. It includes no
// system header (only MSVC's SSE2 intrinsics header on x64), so public runtime
// headers and generated models may include it.
// llg_co.h stays self-contained (it ships as a standalone two-file library)
// and keeps its own LLG_CO_* equivalents.
#ifndef LLG_COMPILER_H
#define LLG_COMPILER_H

// MSVC's own C front end; clang-cl defines _MSC_VER too but accepts the
// GCC/Clang dialect.
#if defined(_MSC_VER) && !defined(__clang__)
#define LLG_COMPILER_MSVC 1
#else
#define LLG_COMPILER_MSVC 0
#endif

// Shared instance bodies and batched table rows are called from many sites. Keep
// each one out of line, and on GCC out of interprocedural cloning too, so the
// sharing that saved code size is not undone by the optimizer.
#if defined(__GNUC__) && !defined(__clang__)
#define LLG_MODEL_SHARED __attribute__((noipa))
#elif defined(__clang__)
#define LLG_MODEL_SHARED __attribute__((noinline))
#elif defined(_MSC_VER)
#define LLG_MODEL_SHARED __declspec(noinline)
#else
#define LLG_MODEL_SHARED
#endif

// A runtime helper kept out of line so a hot caller does not take on its
// registers and stack frame (a rare path of a per-sample call, for example).
#if defined(__GNUC__) || defined(__clang__)
#define LLG_NOINLINE __attribute__((noinline))
#elif defined(_MSC_VER)
#define LLG_NOINLINE __declspec(noinline)
#else
#define LLG_NOINLINE
#endif

// A runtime function only some designs reach, added to a unit whose hot paths
// are already laid out: out of line and, on ELF targets, in a section of its
// own that the linker puts behind the model's other code, so no other
// function moves. Hot paths are sensitive to where their functions sit
// relative to each other, and a function added among them shifts the ones
// behind it. Other object formats name sections differently; there the
// function is only out of line.
#if (defined(__GNUC__) || defined(__clang__)) && defined(__ELF__)
#define LLG_OUTLYING __attribute__((noinline, section("llg_outlying")))
#else
#define LLG_OUTLYING LLG_NOINLINE
#endif

// The scheduler unit's per-event path, placed so that no other code moves
// it (rt/readme.md, "Code placement"). LLG_HOT marks a function every design
// runs on each time step, process turn, store or wake; LLG_WARM one that runs
// on each event of a mechanism only some designs use, always out of line, so
// a change to it never changes a hot function. On ELF targets the marked
// functions go to `.text.hot.` sections of their own: GNU ld puts those
// ahead of the ordinary code, hot before warm, in a block that
// LLG_PLACEMENT_BLOCK opens and closes on a 4 KiB boundary. Each function
// starts on a cache line and, where the compiler has `no_reorder` (GCC),
// keeps its source order. So code added or changed elsewhere moves neither
// these functions nor the model's code behind the block, and a warm change
// moves no hot function. A function in a named section is not split into
// hot and cold parts, so its rare branches stay at its end. Other object
// formats name sections differently; there LLG_HOT has no effect and
// LLG_WARM only keeps the function out of line.
#if (defined(__GNUC__) || defined(__clang__)) && defined(__ELF__)
#if defined(__has_attribute)
#if __has_attribute(no_reorder)
#define LLG_PLACED_ORDER_ no_reorder,
#endif
#endif
#ifndef LLG_PLACED_ORDER_
#define LLG_PLACED_ORDER_
#endif
#define LLG_HOT __attribute__((LLG_PLACED_ORDER_ section(".text.hot.llg_hot"), aligned(64)))
#define LLG_WARM __attribute__((LLG_PLACED_ORDER_ noinline, section(".text.hot.llg_warm"), aligned(64)))
// Creates the unit's placed sections before any function is emitted, so
// that the linker meets them in this order: the hot and the empty end
// section of the block aligned to 4 KiB, so the block starts on a boundary
// and the code after it starts on the next one, and an empty section that
// the linker puts after the unit's ordinary code, so the units linked after
// it move only by whole pages, keeping each function's cache lines and
// cache sets, when that code changes. Used once, at file scope, ahead of
// every function of the scheduler unit.
#define LLG_PLACEMENT_BLOCK                                                                        \
    __asm__(".pushsection .text.hot.llg_hot,\"ax\",@progbits\n\t.balign 4096\n\t.popsection\n\t"  \
            ".pushsection .text.hot.llg_warm,\"ax\",@progbits\n\t.balign 64\n\t.popsection\n\t"   \
            ".pushsection .text.hot.llg_zend,\"ax\",@progbits\n\t.balign 4096\n\t.popsection\n\t" \
            ".pushsection .text.llg_unit_end,\"ax\",@progbits\n\t.balign 4096\n\t.popsection");
#else
#define LLG_HOT
#define LLG_WARM LLG_NOINLINE
#define LLG_PLACEMENT_BLOCK
#endif

// A condition that is rarely true: the compiler lays its branch out of the
// straight path.
#if defined(__GNUC__) || defined(__clang__)
#define LLG_UNLIKELY(x) __builtin_expect(!!(x), 0)
#else
#define LLG_UNLIKELY(x) (x)
#endif

// A hint that the line holding `addr` is read soon: the load is requested
// without waiting for it. A hint never faults, so any address may be named,
// one past an allocation's end or NULL included. MSVC on x64 uses its SSE
// intrinsic (emmintrin.h, included below, declares it); Windows on ARM builds
// no models (docs/cross_platform.md), and other compilers take no hint.
#if defined(__GNUC__) || defined(__clang__)
#define LLG_PREFETCH(addr) __builtin_prefetch((const void*)(addr))
#elif LLG_COMPILER_MSVC && defined(_M_X64)
#define LLG_PREFETCH(addr) _mm_prefetch((const char*)(const void*)(addr), _MM_HINT_T0)
#else
#define LLG_PREFETCH(addr) ((void)0)
#endif

// A function that runs rarely: optimized for size and, on GCC, left out of
// the unit size its inliner budgets from, so adding one to a unit that sits
// at that budget does not change what is inlined elsewhere in the unit.
#if defined(__GNUC__) || defined(__clang__)
#define LLG_COLD __attribute__((cold))
#else
#define LLG_COLD
#endif

// A runtime function only the generated model calls (never a VPI or DPI
// library), or a symbol shared by the units of a split model: on ELF targets
// hidden from the dynamic symbol table that models export for those
// libraries, so adding one does not grow that table and move the model's
// data. The runtime is always linked statically into the model.
#if (defined(__GNUC__) || defined(__clang__)) && defined(__ELF__)
#define LLG_INTERNAL __attribute__((visibility("hidden")))
#else
#define LLG_INTERNAL
#endif

// A runtime function every model exports by name, so tools can read it from
// the executable: ELF and Mach-O models already export every global symbol,
// while a Windows executable exports only what is marked dllexport (its other
// names stay in no symbol table of the image).
#if defined(_MSC_VER) || defined(__MINGW32__) || defined(__CYGWIN__)
#define LLG_MODEL_EXPORT __declspec(dllexport)
#else
#define LLG_MODEL_EXPORT
#endif

// A file-scope object of a split model's unit: kept in source order under
// link-time optimization. GCC's partitioner otherwise places the model's
// objects partition by partition, and that layout alone made a design run
// 5-12% slower (docs/sim_performance_tradeoffs.md). Compilers without the
// attribute keep their own order.
#if defined(__has_attribute)
#if __has_attribute(no_reorder)
#define LLG_ORDERED __attribute__((no_reorder))
#endif
#endif
#ifndef LLG_ORDERED
#define LLG_ORDERED
#endif

// A model definition that may be unreferenced, such as the descriptor of a
// process that only hosts runtime-called callbacks.
#if defined(__GNUC__) || defined(__clang__)
#define LLG_MAYBE_UNUSED __attribute__((unused))
#else
#define LLG_MAYBE_UNUSED
#endif

// Silence GCC's -Wmaybe-uninitialized over a region where a variable is read
// only after the helper that writes it reported success (GCC 13 false
// positive). Initializing the variable instead changes register allocation
// on the hot path, so the generated code is left exactly as it was.
#if defined(__GNUC__) && !defined(__clang__)
#define LLG_MAYBE_UNINIT_BEGIN \
    _Pragma("GCC diagnostic push") _Pragma("GCC diagnostic ignored \"-Wmaybe-uninitialized\"")
#define LLG_MAYBE_UNINIT_END _Pragma("GCC diagnostic pop")
#else
#define LLG_MAYBE_UNINIT_BEGIN
#define LLG_MAYBE_UNINIT_END
#endif

// Access widths of a packed value's descriptor. A load is forwarded from one
// younger store that contains it; a load that spans two younger stores waits
// until both reach the cache. So a writer stores the two value words with one
// 16-byte store (LLG_STORE_WORDS, at `dst` of any alignment) and the shape
// with one 8-byte store, and a reader of words other code wrote loads each
// word on its own: LLG_WORD_APART keeps the compiler from merging two
// adjacent 8-byte loads into one 16-byte load. LLG_LITTLE_ENDIAN is 1 where
// the compiler reports little-endian byte order (every MSVC target is), else 0.
#if defined(__GNUC__) || defined(__clang__)
typedef __UINT64_TYPE__ llg_words2_t __attribute__((vector_size(16)));
#define LLG_STORE_WORDS(dst, lo, hi)                                                               \
    do {                                                                                           \
        llg_words2_t llg_words_ = {(lo), (hi)};                                                    \
        __builtin_memcpy((dst), &llg_words_, 16);                                                  \
    } while (0)
#define LLG_WORD_APART(word) __asm__("" : "+r"(word))
#elif LLG_COMPILER_MSVC && defined(_M_X64)
#include <emmintrin.h>
#define LLG_STORE_WORDS(dst, lo, hi)                                                               \
    _mm_storeu_si128((__m128i*)(void*)(dst), _mm_set_epi64x((int64_t)(hi), (int64_t)(lo)))
#define LLG_WORD_APART(word) ((void)0)
#else
#define LLG_STORE_WORDS(dst, lo, hi)                                                               \
    do {                                                                                           \
        uint64_t llg_words_[2] = {(lo), (hi)};                                                     \
        memcpy((dst), llg_words_, 16);                                                             \
    } while (0)
#define LLG_WORD_APART(word) ((void)0)
#endif
#if LLG_COMPILER_MSVC ||                                                                           \
    (defined(__BYTE_ORDER__) && defined(__ORDER_LITTLE_ENDIAN__) &&                                \
     __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__)
#define LLG_LITTLE_ENDIAN 1
#else
#define LLG_LITTLE_ENDIAN 0
#endif

// Silence GCC's -Wstringop-overflow over an inline store into an element of
// a runtime-owned temporary array. After `sv4_move(&G, &t[0])`, whose
// self-move test compares the two addresses, GCC threads the infeasible path
// on which the array is the model global `G` and reports a store into `t[1]`
// as a write past `G` (GCC 13 and 14 at -O3).
#if defined(__GNUC__) && !defined(__clang__)
#define LLG_STRINGOP_OVERFLOW_BEGIN \
    _Pragma("GCC diagnostic push") _Pragma("GCC diagnostic ignored \"-Wstringop-overflow\"")
#define LLG_STRINGOP_OVERFLOW_END _Pragma("GCC diagnostic pop")
#else
#define LLG_STRINGOP_OVERFLOW_BEGIN
#define LLG_STRINGOP_OVERFLOW_END
#endif

#endif
