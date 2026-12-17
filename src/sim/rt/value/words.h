#ifndef LLG_VALUE_WORDS_H
#define LLG_VALUE_WORDS_H
/* Word kernels of wide values, free of any descriptor. A wide value is the
 * A plane in `n` words and, only while it has an X or Z bit, the B plane in
 * `n` more, both zero above the width (class.h). These kernels are the word
 * work on such planes, written once: the compact value library (value_gmp/)
 * and the scheduler call them for wide copies and compares, and generated
 * code with a constant `n`, so that the compiler unrolls or vectorises each
 * loop at the model's baseline ISA (SSE2 on x86-64, NEON on Arm64). No loop
 * carries a dependency from one word to the next. */
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define LLG_CW_WORDS(w) (((size_t)(w) + 63u) / 64u)
/* The low `count` (1..64) bits of a word. */
#define LLG_CW_MASK(count) (UINT64_MAX >> (64u - (count)))
static inline int32_t llg_cw_same(const uint64_t* a, const uint64_t* b, size_t n) {
    uint64_t diff = 0;
    for (size_t i = 0; i < n; ++i)
        diff |= a[i] ^ b[i];
    return diff == 0;
}
static inline int32_t llg_cw_any(const uint64_t* a, size_t n) {
    uint64_t any = 0;
    for (size_t i = 0; i < n; ++i)
        any |= a[i];
    return any != 0;
}
static inline void llg_cw_copy(uint64_t* dst, const uint64_t* src, size_t n) {
    if (n)
        memcpy(dst, src, n * sizeof(uint64_t));
}
static inline void llg_cw_zero(uint64_t* dst, size_t n) {
    if (n)
        memset(dst, 0, n * sizeof(uint64_t));
}
/* Bits [low, low + count) of `src`, `count` 1..64, zero above `count`. */
static inline uint64_t llg_cw_bits(const uint64_t* src, size_t low, uint32_t count) {
    size_t word = low / 64u;
    uint32_t shift = (uint32_t)(low % 64u);
    uint64_t bits = src[word] >> shift;
    if (shift && count > 64u - shift)
        bits |= src[word + 1u] << (64u - shift);
    return bits & LLG_CW_MASK(count);
}
/* Write the `count` (1..64) low bits of `bits` into `dst` from bit `low`. */
static inline void llg_cw_set_bits(uint64_t* dst, size_t low, uint32_t count, uint64_t bits) {
    size_t word = low / 64u;
    uint32_t shift = (uint32_t)(low % 64u);
    uint64_t mask = LLG_CW_MASK(count);
    bits &= mask;
    dst[word] = (dst[word] & ~(mask << shift)) | bits << shift;
    if (shift && count > 64u - shift) {
        uint32_t rest = 64u - shift;
        dst[word + 1u] = (dst[word + 1u] & ~(mask >> rest)) | bits >> rest;
    }
}
/* Copy `count` bits of `src` from bit `from` into `dst` from bit `to`; the
 * two ranges do not overlap. */
static inline void llg_cw_copy_bits(uint64_t* dst, size_t to, const uint64_t* src, size_t from,
                                    size_t count) {
    if (to % 64u == 0 && from % 64u == 0) {
        llg_cw_copy(dst + to / 64u, src + from / 64u, count / 64u);
        to += count & ~(size_t)63u;
        from += count & ~(size_t)63u;
        count %= 64u;
    }
    while (count) {
        uint32_t chunk = count < 64u ? (uint32_t)count : 64u;
        llg_cw_set_bits(dst, to, chunk, llg_cw_bits(src, from, chunk));
        to += chunk;
        from += chunk;
        count -= chunk;
    }
}
/* Whether any of `count` bits of `src` from bit `low` is set. */
static inline int32_t llg_cw_any_bits(const uint64_t* src, size_t low, size_t count) {
    uint64_t any = 0;
    while (count) {
        uint32_t chunk = count < 64u ? (uint32_t)count : 64u;
        any |= llg_cw_bits(src, low, chunk);
        low += chunk;
        count -= chunk;
    }
    return any != 0;
}
/* Clear `count` bits of `dst` from bit `low`. */
static inline void llg_cw_clear_bits(uint64_t* dst, size_t low, size_t count) {
    while (count) {
        uint32_t chunk = count < 64u ? (uint32_t)count : 64u;
        llg_cw_set_bits(dst, low, chunk, 0);
        low += chunk;
        count -= chunk;
    }
}
/* Whether `count` bits of `a` from bit `a_low` equal those of `b` from bit
 * `b_low`. */
static inline int32_t llg_cw_same_bits(const uint64_t* a, size_t a_low, const uint64_t* b,
                                       size_t b_low, size_t count) {
    uint64_t diff = 0;
    if (a_low % 64u == 0 && b_low % 64u == 0) {
        size_t full = count / 64u;
        for (size_t i = 0; i < full; ++i)
            diff |= a[a_low / 64u + i] ^ b[b_low / 64u + i];
        a_low += count & ~(size_t)63u;
        b_low += count & ~(size_t)63u;
        count %= 64u;
    }
    while (count) {
        uint32_t chunk = count < 64u ? (uint32_t)count : 64u;
        diff |= llg_cw_bits(a, a_low, chunk) ^ llg_cw_bits(b, b_low, chunk);
        a_low += chunk;
        b_low += chunk;
        count -= chunk;
    }
    return diff == 0;
}


/* Kernels of known wide values for generated code (emit_c/owned/wide.rs):
 * each writes the canonical `w`-bit result into `dst` (`n` words) and
 * returns `dst`, so that a tree of them is one C expression. Operands have
 * the result's width unless said otherwise; `dst` may be an operand. */
/* The valid bits of the top word of a `w`-bit value. */
#define LLG_CW_TOP(w) ((w) % 64u ? LLG_CW_MASK((w) % 64u) : UINT64_MAX)
static inline uint64_t* llg_cw_and(uint64_t* dst, const uint64_t* a, const uint64_t* b,
                                   size_t n) {
    for (size_t i = 0; i < n; ++i)
        dst[i] = a[i] & b[i];
    return dst;
}
static inline uint64_t* llg_cw_or(uint64_t* dst, const uint64_t* a, const uint64_t* b, size_t n) {
    for (size_t i = 0; i < n; ++i)
        dst[i] = a[i] | b[i];
    return dst;
}
static inline uint64_t* llg_cw_xor(uint64_t* dst, const uint64_t* a, const uint64_t* b,
                                   size_t n) {
    for (size_t i = 0; i < n; ++i)
        dst[i] = a[i] ^ b[i];
    return dst;
}
static inline uint64_t* llg_cw_xnor(uint64_t* dst, const uint64_t* a, const uint64_t* b,
                                    size_t n, uint32_t w) {
    for (size_t i = 0; i < n; ++i)
        dst[i] = ~(a[i] ^ b[i]);
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
static inline uint64_t* llg_cw_not(uint64_t* dst, const uint64_t* a, size_t n, uint32_t w) {
    for (size_t i = 0; i < n; ++i)
        dst[i] = ~a[i];
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
/* The carry chains of add and subtract, modulo 2**w. */
static inline uint64_t* llg_cw_add(uint64_t* dst, const uint64_t* a, const uint64_t* b,
                                   size_t n, uint32_t w) {
    uint64_t carry = 0;
    for (size_t i = 0; i < n; ++i) {
        uint64_t x = a[i], sum = x + b[i];
        uint64_t out = sum + carry;
        carry = (uint64_t)(sum < x) | (uint64_t)(out < sum);
        dst[i] = out;
    }
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
static inline uint64_t* llg_cw_sub(uint64_t* dst, const uint64_t* a, const uint64_t* b,
                                   size_t n, uint32_t w) {
    uint64_t borrow = 0;
    for (size_t i = 0; i < n; ++i) {
        uint64_t x = a[i], y = b[i];
        uint64_t diff = x - y;
        uint64_t out = diff - borrow;
        borrow = (uint64_t)(x < y) | (uint64_t)(diff < borrow);
        dst[i] = out;
    }
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
/* `src` of `from` bits (`from` >= 1, any number of words) at `w` bits:
 * truncated, or extended by its top bit when `sign`, else by zeros. */
static inline uint64_t* llg_cw_extend(uint64_t* dst, size_t n, uint32_t w, const uint64_t* src,
                                      uint32_t from, int32_t sign) {
    size_t m = LLG_CW_WORDS(from);
    uint64_t fill = sign && ((src[m - 1u] >> ((from - 1u) % 64u)) & 1u) ? UINT64_MAX : 0;
    for (size_t i = 0; i < n; ++i) {
        uint64_t word = i < m ? src[i] : fill;
        if (i == m - 1u && from % 64u)
            word = (word & LLG_CW_MASK(from % 64u)) | (fill & ~LLG_CW_MASK(from % 64u));
        dst[i] = word;
    }
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
/* The narrow value `word` of `from` bits (1..64) at `w` bits, extended as
 * llg_cw_extend extends. */
static inline uint64_t* llg_cw_from_word(uint64_t* dst, size_t n, uint32_t w, uint64_t word,
                                         uint32_t from, int32_t sign) {
    uint64_t fill = sign && ((word >> (from - 1u)) & 1u) ? UINT64_MAX : 0;
    dst[0] = (word & LLG_CW_MASK(from)) | (fill & ~LLG_CW_MASK(from));
    for (size_t i = 1; i < n; ++i)
        dst[i] = fill;
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
/* Bits [low, low + w) of `src`, which holds them. */
static inline uint64_t* llg_cw_extract(uint64_t* dst, size_t n, uint32_t w, const uint64_t* src,
                                       size_t low) {
    if (low % 64u == 0) {
        for (size_t i = 0; i < n; ++i)
            dst[i] = src[low / 64u + i];
    } else {
        for (size_t i = 0; i + 1u < n; ++i)
            dst[i] = llg_cw_bits(src, low + 64u * i, 64u);
        size_t top = w - 64u * (n - 1u);
        dst[n - 1u] = llg_cw_bits(src, low + 64u * (n - 1u), (uint32_t)top);
    }
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
/* `dst` cleared, the start of a concatenation. */
static inline uint64_t* llg_cw_zeroed(uint64_t* dst, size_t n) {
    for (size_t i = 0; i < n; ++i)
        dst[i] = 0;
    return dst;
}
/* `count` bits of `src` from bit `from` placed into `dst` from bit `to`. */
static inline uint64_t* llg_cw_put_bits(uint64_t* dst, size_t to, const uint64_t* src,
                                        size_t from, size_t count) {
    llg_cw_copy_bits(dst, to, src, from, count);
    return dst;
}
/* The `width` (1..64) low bits of `word` placed into `dst` from bit `low`. */
static inline uint64_t* llg_cw_put_word(uint64_t* dst, size_t low, uint32_t width,
                                        uint64_t word) {
    llg_cw_set_bits(dst, low, width, word);
    return dst;
}
/* Shifts by a constant `count`, below `w`. */
static inline uint64_t* llg_cw_shl(uint64_t* dst, const uint64_t* a, size_t n, uint32_t w,
                                   uint32_t count) {
    size_t words = count / 64u;
    uint32_t bits = count % 64u;
    for (size_t k = n; k-- > 0;) {
        uint64_t word = k >= words ? a[k - words] << bits : 0;
        if (bits && k >= words + 1u)
            word |= a[k - words - 1u] >> (64u - bits);
        dst[k] = word;
    }
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
static inline uint64_t* llg_cw_shr(uint64_t* dst, const uint64_t* a, size_t n, uint32_t w,
                                   uint32_t count, int32_t arithmetic) {
    size_t words = count / 64u;
    uint32_t bits = count % 64u;
    uint64_t fill = arithmetic && ((a[n - 1u] >> ((w - 1u) % 64u)) & 1u) ? UINT64_MAX : 0;
    // The top word with the fill above the width, which a right shift brings in.
    uint64_t top = a[n - 1u] | (fill & ~LLG_CW_TOP(w));
    for (size_t k = 0; k < n; ++k) {
        size_t from = k + words;
        uint64_t low = from < n ? (from == n - 1u ? top : a[from]) : fill;
        uint64_t high = from + 1u < n ? (from + 1u == n - 1u ? top : a[from + 1u]) : fill;
        dst[k] = bits ? low >> bits | high << (64u - bits) : low;
    }
    dst[n - 1u] &= LLG_CW_TOP(w);
    return dst;
}
/* Unsigned order of two values of `n` words: -1, 0 or 1. Signed values
 * compare by their top bits first (llg_cw_signed_order). */
static inline int32_t llg_cw_order(const uint64_t* a, const uint64_t* b, size_t n) {
    for (size_t i = n; i-- > 0;)
        if (a[i] != b[i])
            return a[i] < b[i] ? -1 : 1;
    return 0;
}
static inline int32_t llg_cw_signed_order(const uint64_t* a, const uint64_t* b, size_t n,
                                          uint32_t w) {
    uint32_t top = (w - 1u) % 64u;
    int32_t an = (int32_t)((a[n - 1u] >> top) & 1u), bn = (int32_t)((b[n - 1u] >> top) & 1u);
    if (an != bn)
        return an ? -1 : 1;
    return llg_cw_order(a, b, n);
}
/* Reductions of a known value: whether every one of its `w` bits is 1, and
 * the parity of its bits. */
static inline int32_t llg_cw_all(const uint64_t* a, size_t n, uint32_t w) {
    uint64_t all = UINT64_MAX;
    for (size_t i = 0; i + 1u < n; ++i)
        all &= a[i];
    return all == UINT64_MAX && a[n - 1u] == LLG_CW_TOP(w);
}
static inline int32_t llg_cw_parity(const uint64_t* a, size_t n) {
    uint64_t parity = 0;
    for (size_t i = 0; i < n; ++i)
        parity ^= a[i];
    parity ^= parity >> 32;
    parity ^= parity >> 16;
    parity ^= parity >> 8;
    parity ^= parity >> 4;
    parity ^= parity >> 2;
    parity ^= parity >> 1;
    return (int32_t)(parity & 1u);
}

#endif
