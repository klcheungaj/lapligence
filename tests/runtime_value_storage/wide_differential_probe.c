/* Differential check of the wide-value word kernels (value/words.h) against
 * the exact four-state routines of the selected backend.
 *
 * For every operator a generated model evaluates on the words of a wide
 * tree (emit_c/owned/wide.rs), widths from 65 to 4096 bits across word
 * boundaries and both signs, the kernel composed as the emitter composes it
 * must give the words of the exact routine on operands without X or Z: edge
 * values (0, 1, all ones, the sign bit and its neighbours, alternating bits)
 * and values from a fixed-seed generator. A descriptor's A plane is read in
 * place (LLG_WV_A) and its unknown test (LLG_WV_U) is nonzero exactly when
 * the value has an X or Z bit. Only llg_value.h names are used, so the same
 * source checks the legacy and the compact backend. */
#include "llg_value.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

static uint64_t failures;
static uint64_t checks;
static uint64_t random_state = UINT64_C(0x9e3779b97f4a7c15);

static uint64_t next_random(void) {
    random_state ^= random_state >> 12;
    random_state ^= random_state << 25;
    random_state ^= random_state >> 27;
    return random_state * UINT64_C(0x2545f4914f6cdd1d);
}

enum { MAX_WORDS = 64, EDGES = 8, VALUES = EDGES + 4 };

static const uint32_t widths[] = {65, 100, 127, 128, 129, 191, 192, 256, 333, 512, 1000, 1024, 4096};

static void top_masked(uint64_t* words, uint32_t width) {
    size_t n = LLG_CW_WORDS(width);
    words[n - 1u] &= LLG_CW_TOP(width);
}

/* Value `index` of a `width`-bit operand into `words`: edges first, then
 * random words. */
static void operand(uint64_t* words, uint32_t width, uint32_t index) {
    size_t n = LLG_CW_WORDS(width);
    uint32_t top = (width - 1u) % 64u;
    for (size_t i = 0; i < n; ++i) {
        switch (index) {
        case 0:
            words[i] = 0;
            break;
        case 1:
            words[i] = i == 0;
            break;
        case 2:
            words[i] = UINT64_MAX;
            break;
        case 3: /* The sign bit alone. */
            words[i] = i == n - 1u ? UINT64_C(1) << top : 0;
            break;
        case 4: /* Every bit below the sign bit. */
            words[i] = i == n - 1u ? (UINT64_C(1) << top) - 1u : UINT64_MAX;
            break;
        case 5: /* All ones but bit 0. */
            words[i] = i == 0 ? ~UINT64_C(1) : UINT64_MAX;
            break;
        case 6:
            words[i] = UINT64_C(0x5555555555555555);
            break;
        case 7:
            words[i] = UINT64_C(0xaaaaaaaaaaaaaaaa);
            break;
        default:
            words[i] = next_random();
            break;
        }
    }
    top_masked(words, width);
}

static sv4_t known(const uint64_t* words, uint32_t width, int32_t sign) {
    return sv4_from_limbs(words, NULL, NULL, width, (int8_t)sign);
}

static void fail(const char* op, uint32_t width, int32_t sign, const char* what) {
    if (failures++ < 40)
        fprintf(stderr, "wide_differential: %s at %u bits (signed %d): %s\n", op, width, sign,
                what);
}

/* The exact result must be known, have the given shape and the words
 * `native`. Consumes `exact`. */
static void expect(const char* op, sv4_t exact, const uint64_t* native, uint32_t width,
                   int32_t sign) {
    ++checks;
    if (llg_sv4_width(exact) != width || (llg_sv4_signed(exact) != 0) != (sign != 0))
        fail(op, width, sign, "shape differs from the exact routine");
    else if (sv4_is_unknown(exact) || LLG_WV_U(&exact, width, sign))
        fail(op, width, sign, "exact result is not known");
    else if (!llg_cw_same(LLG_WV_A(&exact, width, sign), native, LLG_CW_WORDS(width)))
        fail(op, width, sign, "words differ from the exact routine");
    sv4_destroy(&exact);
}

/* The narrow result of an exact routine must be known and equal `native`.
 * Consumes `exact`. */
static void expect_bit(const char* op, sv4_t exact, uint64_t native, uint32_t width,
                       int32_t sign) {
    ++checks;
    llg_sv4_vpi_word_t word = llg_sv4_vpi_word(exact, 0);
    if (sv4_is_unknown(exact) || word.bval)
        fail(op, width, sign, "exact result is not known");
    else if (word.aval != native)
        fail(op, width, sign, "bit differs from the exact routine");
    sv4_destroy(&exact);
}

static void binary_operators(uint32_t w, int32_t s, const uint64_t* a, const uint64_t* b) {
    size_t n = LLG_CW_WORDS(w);
    uint64_t r[MAX_WORDS];
    sv4_t x = known(a, w, s), y = known(b, w, s);
    expect("and", sv4_and(x, y), llg_cw_and(r, a, b, n), w, s);
    expect("or", sv4_or(x, y), llg_cw_or(r, a, b, n), w, s);
    expect("xor", sv4_xor(x, y), llg_cw_xor(r, a, b, n), w, s);
    expect("xnor", sv4_xnor(x, y), llg_cw_xnor(r, a, b, n, w), w, s);
    expect("add", sv4_add(x, y), llg_cw_add(r, a, b, n, w), w, s);
    expect("sub", sv4_sub(x, y), llg_cw_sub(r, a, b, n, w), w, s);
    expect_bit("eq", sv4_eq(x, y), (uint64_t)llg_cw_same(a, b, n), w, s);
    expect_bit("neq", sv4_neq(x, y), (uint64_t)!llg_cw_same(a, b, n), w, s);
    int32_t order = s ? llg_cw_signed_order(a, b, n, w) : llg_cw_order(a, b, n);
    expect_bit("lt", sv4_lt(x, y), (uint64_t)(order < 0), w, s);
    expect_bit("le", sv4_le(x, y), (uint64_t)(order <= 0), w, s);
    expect_bit("gt", sv4_gt(x, y), (uint64_t)(order > 0), w, s);
    expect_bit("ge", sv4_ge(x, y), (uint64_t)(order >= 0), w, s);
    sv4_destroy(&x);
    sv4_destroy(&y);
}

static void unary_operators(uint32_t w, int32_t s, const uint64_t* a) {
    size_t n = LLG_CW_WORDS(w);
    uint64_t r[MAX_WORDS];
    sv4_t x = known(a, w, s);
    if (LLG_WV_U(&x, w, s))
        fail("known test", w, s, "a known value tests unknown");
    expect("not", sv4_bitneg(x), llg_cw_not(r, a, n, w), w, s);
    expect_bit("reduce or", sv4_reduce_or(x), (uint64_t)llg_cw_any(a, n), w, s);
    expect_bit("reduce nor", sv4_reduce_nor(x), (uint64_t)!llg_cw_any(a, n), w, s);
    expect_bit("reduce and", sv4_reduce_and(x), (uint64_t)llg_cw_all(a, n, w), w, s);
    expect_bit("reduce nand", sv4_reduce_nand(x), (uint64_t)!llg_cw_all(a, n, w), w, s);
    expect_bit("reduce xor", sv4_reduce_xor(x), (uint64_t)llg_cw_parity(a, n), w, s);
    expect_bit("reduce xnor", sv4_reduce_xnor(x), (uint64_t)!llg_cw_parity(a, n), w, s);
    expect_bit("logical not", sv4_lognot(x), (uint64_t)!llg_cw_any(a, n), w, s);
    /* Constant shifts below the width, as the emitter folds them. */
    const uint32_t counts[] = {1u, 7u, 63u, 64u, 65u, w / 2u, w - 1u};
    for (size_t i = 0; i < sizeof counts / sizeof counts[0]; ++i) {
        uint32_t count = counts[i];
        if (!count || count >= w)
            continue;
        sv4_t amount = sv4_from_u64(count, 32, 0);
        expect("shl", sv4_shl(x, amount), llg_cw_shl(r, a, n, w, count), w, s);
        expect("shr", sv4_shr(x, amount), llg_cw_shr(r, a, n, w, count, 0), w, s);
        expect("ashr", sv4_ashr(x, amount), llg_cw_shr(r, a, n, w, count, s), w, s);
        sv4_destroy(&amount);
    }
    /* Width changes to other wide widths and the narrow sources of a wide
     * operand: extension by the given sign, truncation. */
    const uint32_t targets[] = {65u, 128u, w - 1u, w + 1u, w + 64u};
    for (size_t i = 0; i < sizeof targets / sizeof targets[0]; ++i) {
        uint32_t to = targets[i];
        if (to <= 64u || to > LLG_CLASS_WIDE_MAX_BITS)
            continue;
        size_t m = LLG_CW_WORDS(to);
        expect("cast", sv4_cast(x, to, 0), llg_cw_extend(r, m, to, a, w, s), to, 0);
        expect("resize", sv4_resize(x, to, (int8_t)s), llg_cw_extend(r, m, to, a, w, s), to, s);
    }
    uint64_t word = a[0];
    for (uint32_t from = 1; from <= 64u; from += 21u) {
        sv4_t narrow = sv4_from_u64(word & LLG_CW_MASK(from), from, (int8_t)s);
        expect("extend narrow", sv4_cast(narrow, w, 0),
               llg_cw_from_word(r, n, w, word & LLG_CW_MASK(from), from, s), w, 0);
        sv4_destroy(&narrow);
    }
    /* Constant part selects of at least 65 bits. */
    const uint32_t lows[] = {0u, 1u, 63u, 64u, 65u};
    for (size_t i = 0; i < sizeof lows / sizeof lows[0]; ++i) {
        uint32_t low = lows[i];
        if (low + 65u > w)
            continue;
        uint32_t part = w - low > 200u ? 200u : w - low;
        expect("part select", sv4_part_select(x, (int64_t)(low + part - 1u), (int64_t)low),
               llg_cw_extract(r, LLG_CW_WORDS(part), part, a, low), part, 0);
    }
    sv4_destroy(&x);
}

/* {a, b, c}: a wide part, a narrow word and a select of a wide base, placed
 * as the emitter places them. */
static void concatenation(uint32_t w, const uint64_t* a, const uint64_t* b) {
    uint32_t narrow = 13u, part = w - 1u < 70u ? w - 1u : 70u, total = w + narrow + part;
    if (total > LLG_CLASS_WIDE_MAX_BITS)
        return;
    uint64_t r[MAX_WORDS];
    size_t n = LLG_CW_WORDS(total);
    uint64_t word = b[0] & LLG_CW_MASK(narrow);
    sv4_t x = known(a, w, 0), y = known(b, w, 0);
    sv4_t middle = sv4_from_u64(word, narrow, 0);
    sv4_t low = sv4_part_select(y, (int64_t)part, 1);
    sv4_t high = sv4_concat(x, middle);
    sv4_t exact = sv4_concat(high, low);
    (void)(llg_cw_zeroed(r, n), llg_cw_put_bits(r, narrow + part, a, 0u, w),
           llg_cw_put_word(r, part, narrow, word), llg_cw_put_bits(r, 0u, b, 1u, part));
    expect("concatenation", exact, r, total, 0);
    sv4_destroy(&x);
    sv4_destroy(&y);
    sv4_destroy(&middle);
    sv4_destroy(&low);
    sv4_destroy(&high);
}

/* An X or Z bit anywhere makes the unknown test nonzero; the same value
 * without it makes it zero again. */
static void unknown_tests(uint32_t w, int32_t s, const uint64_t* a) {
    uint64_t z[MAX_WORDS] = {0};
    const uint32_t bits[] = {0u, 63u, 64u, w - 1u};
    for (size_t i = 0; i < sizeof bits / sizeof bits[0]; ++i) {
        z[bits[i] / 64u] = UINT64_C(1) << (bits[i] % 64u);
        sv4_t x = sv4_from_limbs(a, NULL, z, w, (int8_t)s);
        ++checks;
        if (!LLG_WV_U(&x, w, s))
            fail("unknown test", w, s, "a value with Z tests known");
        sv4_t cleared = sv4_to_two_state(x);
        if (LLG_WV_U(&cleared, w, s))
            fail("unknown test", w, s, "a two-state value tests unknown");
        sv4_destroy(&x);
        sv4_destroy(&cleared);
        z[bits[i] / 64u] = 0;
    }
}

int main(void) {
    uint64_t a[MAX_WORDS], b[MAX_WORDS];
    for (size_t i = 0; i < sizeof widths / sizeof widths[0]; ++i) {
        uint32_t w = widths[i];
        for (int32_t s = 0; s <= 1; ++s) {
            for (uint32_t ia = 0; ia < VALUES; ++ia) {
                operand(a, w, ia);
                unary_operators(w, s, a);
                unknown_tests(w, s, a);
                for (uint32_t ib = 0; ib < VALUES; ++ib) {
                    operand(b, w, ib);
                    binary_operators(w, s, a, b);
                    if (!s)
                        concatenation(w, a, b);
                }
            }
        }
    }
    printf("wide_differential: %" PRIu64 " checks, %" PRIu64 " failures\n", checks, failures);
    return failures ? 1 : 0;
}
