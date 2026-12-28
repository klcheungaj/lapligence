/* Differential check of the native narrow-value macros (value/narrow.h)
 * against the exact four-state routines of the selected backend.
 *
 * For every operator a generated model evaluates natively, every operand width
 * 1 to 64 and both signs, the native formula (composed exactly as
 * emit_c/owned/narrow.rs composes it) must give the value and the shape of the
 * exact routine on operands without X or Z: edge values (0, 1, all ones, the
 * sign bit and its neighbours, alternating bits) and values from a fixed-seed
 * generator. Operands with X or Z, or of another width or sign than the tree
 * was planned with, never reach a native formula: the word the test reads
 * must be nonzero exactly then, and a run-time select index passes the test
 * exactly when the exact select is fully known. The narrow stores, copies and
 * compares keep every plane and the shape. The value-class kernels
 * (value/class.h) give the words of a value with X and Z as the VPI words of
 * the exact routines, store words back into a descriptor of the type's shape,
 * and convert words to an index as the exact index conversions do; the
 * range kernels read and store the words of a range of a value as the exact
 * selects and range copies do. Only
 * llg_value.h names are used, so the same source checks the legacy and the
 * compact backend. */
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

static uint64_t width_mask(uint32_t width) { return LLG_NV_MASK(width); }

enum { EDGES = 8, VALUES = EDGES + 3 };

/* Value `index` of a `width`-bit operand: edges first, then random words. */
static uint64_t operand(uint32_t width, uint32_t index) {
    uint64_t m = width_mask(width), sign = UINT64_C(1) << (width - 1u);
    switch (index) {
    case 0:
        return 0;
    case 1:
        return 1u & m;
    case 2:
        return m;
    case 3:
        return sign;
    case 4:
        return (sign - 1u) & m;
    case 5:
        return (m - 1u) & m;
    case 6:
        return UINT64_C(0x5555555555555555) & m;
    case 7:
        return UINT64_C(0xaaaaaaaaaaaaaaaa) & m;
    default:
        return next_random() & m;
    }
}

static sv4_t known(uint64_t bits, uint32_t width, int32_t sign) {
    return sv4_from_masks(bits, 0, 0, width, (int8_t)sign);
}

static void fail(const char* op, uint32_t wa, int32_t sa, uint64_t a, uint32_t wb, int32_t sb,
                 uint64_t b, const char* what) {
    if (failures++ < 40)
        fprintf(stderr,
                "narrow_differential: %s %s: a=%" PRIx64 " (%u/%d) b=%" PRIx64 " (%u/%d)\n", op,
                what, a, wa, sa, b, wb, sb);
}

/* The exact result must be known and equal `native` with the given shape.
 * Consumes `exact`. */
static void expect(const char* op, sv4_t exact, uint64_t native, uint32_t width, int32_t sign,
                   uint32_t wa, int32_t sa, uint64_t a, uint32_t wb, int32_t sb, uint64_t b) {
    ++checks;
    llg_sv4_vpi_word_t word = llg_sv4_vpi_word(exact, 0);
    if (llg_sv4_width(exact) != width || (llg_sv4_signed(exact) != 0) != (sign != 0))
        fail(op, wa, sa, a, wb, sb, b, "shape differs from the exact routine");
    else if (sv4_is_unknown(exact) || word.bval)
        fail(op, wa, sa, a, wb, sb, b, "exact result is not known");
    else if (word.aval != native)
        fail(op, wa, sa, a, wb, sb, b, "value differs from the exact routine");
    sv4_destroy(&exact);
}

/* Operand extension to a common width, as the emitter writes it. */
static uint64_t extend(uint64_t a, uint32_t from, uint32_t to, int32_t sign) {
    return sign && from < to ? LLG_NV_SXT(a, from, to) : a;
}

/* Width change to a target shape: `by_sign` is the target sign for a resize
 * and the source sign for a cast. */
static uint64_t convert(uint64_t a, uint32_t from, uint32_t to, int32_t by_sign) {
    if (to < from)
        return LLG_NV_TRUNC(a, to);
    return extend(a, from, to, by_sign);
}

static void binary_operators(uint32_t wa, int32_t sa, uint64_t a, uint32_t wb, int32_t sb,
                             uint64_t b) {
    sv4_t x = known(a, wa, sa), y = known(b, wb, sb);
    uint32_t w = wa > wb ? wa : wb;
    int32_t s = sa && sb;
    uint64_t xa = extend(a, wa, w, s), xb = extend(b, wb, w, s);
#define CHECK(name, exact, native, width, sign)                                                    \
    expect(name, exact, native, width, sign, wa, sa, a, wb, sb, b)
    CHECK("add", sv4_add(x, y), LLG_NV_ADD(xa, xb, w), w, s);
    CHECK("sub", sv4_sub(x, y), LLG_NV_SUB(xa, xb, w), w, s);
    CHECK("mul", sv4_mul(x, y), LLG_NV_MUL(xa, xb, w), w, s);
    CHECK("and", sv4_and(x, y), LLG_NV_AND(xa, xb), w, s);
    CHECK("or", sv4_or(x, y), LLG_NV_OR(xa, xb), w, s);
    CHECK("xor", sv4_xor(x, y), LLG_NV_XOR(xa, xb), w, s);
    CHECK("xnor", sv4_xnor(x, y), LLG_NV_XNOR(xa, xb, w), w, s);
    if (!s && xb) {
        CHECK("div", sv4_div(x, y), LLG_NV_DIV(xa, xb), w, s);
        CHECK("mod", sv4_mod(x, y), LLG_NV_MOD(xa, xb), w, s);
    }
    CHECK("eq", sv4_eq(x, y), LLG_NV_EQ(xa, xb), 1, 0);
    CHECK("neq", sv4_neq(x, y), LLG_NV_NE(xa, xb), 1, 0);
    CHECK("case_eq", sv4_case_eq(x, y), LLG_NV_EQ(xa, xb), 1, 0);
    CHECK("case_neq", sv4_case_neq(x, y), LLG_NV_NE(xa, xb), 1, 0);
    CHECK("wild_eq", sv4_wild_eq(x, y), LLG_NV_EQ(xa, xb), 1, 0);
    CHECK("wild_neq", sv4_wild_neq(x, y), LLG_NV_NE(xa, xb), 1, 0);
    CHECK("lt", sv4_lt(x, y), s ? LLG_NV_SLT(xa, xb, w) : LLG_NV_LT(xa, xb), 1, 0);
    CHECK("le", sv4_le(x, y), s ? LLG_NV_SLE(xa, xb, w) : LLG_NV_LE(xa, xb), 1, 0);
    CHECK("gt", sv4_gt(x, y), s ? LLG_NV_SGT(xa, xb, w) : LLG_NV_GT(xa, xb), 1, 0);
    CHECK("ge", sv4_ge(x, y), s ? LLG_NV_SGE(xa, xb, w) : LLG_NV_GE(xa, xb), 1, 0);
    CHECK("logand", sv4_logand(x, y), LLG_NV_LAND(a, b), 1, 0);
    CHECK("logor", sv4_logor(x, y), LLG_NV_LOR(a, b), 1, 0);
    CHECK("logimpl", sv4_logimpl(x, y), LLG_NV_LIMPL(a, b), 1, 0);
    CHECK("logequiv", sv4_logequiv(x, y), LLG_NV_LEQV(a, b), 1, 0);
    /* Run-time shift counts are unsigned bit patterns of the right operand. */
    CHECK("shl", sv4_shl(x, y), LLG_NV_SHLV(a, b, wa), wa, sa);
    CHECK("ashl", sv4_ashl(x, y), LLG_NV_SHLV(a, b, wa), wa, sa);
    CHECK("shr", sv4_shr(x, y), LLG_NV_SHRV(a, b, wa), wa, sa);
    CHECK("ashr", sv4_ashr(x, y), sa ? LLG_NV_ASHRV(a, b, wa) : LLG_NV_SHRV(a, b, wa), wa, sa);
    if (wa + wb <= 64)
        CHECK("concat", sv4_concat(x, y), LLG_NV_CONCAT(a, b, wb), wa + wb, 0);
    /* A conditional resizes the selected alternative to the result type by
     * the result's sign (`a` is the selector's value here as well). */
    {
        sv4_t chosen = sv4_resize(a ? x : y, w, (int8_t)s);
        CHECK("mux", chosen,
              LLG_NV_MUX(a, convert(a, wa, w, s), convert(b, wb, w, s)), w, s);
    }
    /* Run-time bit and indexed part selects of `x` by the index `y`. */
    {
        uint64_t index = sb ? LLG_NV_SEXT(b, wb) : b;
        int32_t in_range = LLG_NV_BELOW(index, wa) != 0;
        sv4_t bit = sv4_bit_select(x, sv4_to_index(y));
        ++checks;
        if (in_range != !sv4_is_unknown(bit))
            fail("bit_select", wa, sa, a, wb, sb, b, "guard differs from the exact result");
        if (in_range)
            CHECK("bit_select", bit, LLG_NV_PART(a, index, 1), 1, 0);
        else
            sv4_destroy(&bit);
        for (uint32_t width = 1; width <= wa; width += width < 3 ? 1 : 7) {
            for (int32_t negative = 0; negative < 2; ++negative) {
                uint64_t low = index - (negative ? (uint64_t)width - 1u : 0u);
                int32_t inside = LLG_NV_BELOW(low, wa - width + 1u) != 0;
                sv4_t part = sv4_idx_part_select_value(x, y, width, negative);
                ++checks;
                if (inside != !sv4_is_unknown(part))
                    fail(negative ? "idx_part_select-" : "idx_part_select+", wa, sa, a, wb, sb, b,
                         "guard differs from the exact result");
                if (inside)
                    CHECK(negative ? "idx_part_select-" : "idx_part_select+", part,
                          LLG_NV_PART(a, low, width), width, 0);
                else
                    sv4_destroy(&part);
            }
        }
    }
#undef CHECK
    sv4_destroy(&x);
    sv4_destroy(&y);
}

static void unary_operators(uint32_t w, int32_t s, uint64_t a) {
    sv4_t x = known(a, w, s);
#define CHECK(name, exact, native, width, sign)                                                    \
    expect(name, exact, native, width, sign, w, s, a, 0, 0, 0)
    CHECK("neg", sv4_neg(x), LLG_NV_NEG(a, w), w, s);
    CHECK("bitneg", sv4_bitneg(x), LLG_NV_NOT(a, w), w, s);
    CHECK("lognot", sv4_lognot(x), LLG_NV_LNOT(a), 1, 0);
    CHECK("reduce_and", sv4_reduce_and(x), LLG_NV_RAND(a, w), 1, 0);
    CHECK("reduce_nand", sv4_reduce_nand(x), LLG_NV_RNAND(a, w), 1, 0);
    CHECK("reduce_or", sv4_reduce_or(x), LLG_NV_BOOL(a), 1, 0);
    CHECK("reduce_nor", sv4_reduce_nor(x), LLG_NV_LNOT(a), 1, 0);
    CHECK("reduce_xor", sv4_reduce_xor(x), LLG_NV_RXOR(a), 1, 0);
    CHECK("reduce_xnor", sv4_reduce_xnor(x), LLG_NV_RXNOR(a), 1, 0);
    CHECK("to_two_state", sv4_to_two_state(x), a, w, s);
    for (uint32_t to = 1; to <= 64; ++to) {
        for (int32_t ts = 0; ts < 2; ++ts) {
            CHECK("resize", sv4_resize(x, to, (int8_t)ts), convert(a, w, to, ts), to, ts);
            CHECK("cast", sv4_cast(x, to, (int8_t)ts), convert(a, w, to, s), to, ts);
        }
    }
    /* Constant shift counts: the emitter folds a count at or above the width
     * to zero, or to the sign fill of a signed arithmetic right shift. */
    static const uint32_t counts[] = {0, 1, 2, 31, 32, 33, 62, 63, 64, 65, 200};
    for (size_t i = 0; i < sizeof(counts) / sizeof(counts[0]); ++i) {
        for (uint32_t pass = 0; pass < 3; ++pass) {
            uint32_t c = pass == 0 ? counts[i] : pass == 1 ? w - 1u : w;
            sv4_t count = known(c, 32, 0);
            uint32_t arithmetic = c < 63u ? c : 63u;
            CHECK("shl const", sv4_shl(x, count), c < w ? LLG_NV_SHL(a, c, w) : 0, w, s);
            CHECK("shr const", sv4_shr(x, count), c < w ? LLG_NV_SHR(a, c) : 0, w, s);
            CHECK("ashr const", sv4_ashr(x, count),
                  s ? LLG_NV_ASHR(a, arithmetic, w) : c < w ? LLG_NV_SHR(a, c) : 0, w, s);
            sv4_destroy(&count);
        }
    }
    /* Constant part and bit selects inside the value. */
    for (uint32_t right = 0; right < w; right += right < 2 ? 1 : 5) {
        for (uint32_t left = right; left < w; left += left - right < 2 ? 1 : 9)
            CHECK("part_select", sv4_part_select(x, left, right),
                  LLG_NV_PART(a, right, left - right + 1u), left - right + 1u, 0);
        CHECK("bit_select const", sv4_bit_select(x, right), LLG_NV_PART(a, right, 1), 1, 0);
    }
    /* Replication by the constant multiplier 1 + 2^w + 2^2w + ... */
    for (uint32_t n = 1; n * w <= 64; ++n) {
        uint64_t multiplier = 0;
        for (uint32_t i = 0; i < n; ++i)
            multiplier |= UINT64_C(1) << (i * w);
        CHECK("repeat", sv4_repeat(x, n), LLG_NV_REPEAT(a, multiplier), n * w, 0);
    }
    /* The leaf accessors and the store. */
    ++checks;
    if (LLG_NV_A(&x, w, s) != a || LLG_NV_B(&x, w, s) != 0)
        fail("leaf", w, s, a, 0, 0, 0, "planes of a known value");
    {
        sv4_t stored = SV4_EMPTY, reference = sv4_from_u64(a, w, (int8_t)s);
        llg_nv_put(&stored, a, w, (int8_t)s);
        ++checks;
        if (!sv4_same(stored, reference) || llg_sv4_width(stored) != w ||
            (llg_sv4_signed(stored) != 0) != (s != 0))
            fail("put", w, s, a, 0, 0, 0, "stored descriptor");
        sv4_destroy(&stored);
        sv4_destroy(&reference);
    }
#undef CHECK
    sv4_destroy(&x);
}

/* A value with X or Z never passes the guard, whatever its other bits. */
static void unknown_operands(uint32_t w, int32_t s) {
    for (uint32_t round = 0; round < 6; ++round) {
        uint64_t m = width_mask(w);
        uint64_t bits = next_random() & m, x = 0, z = 0;
        uint64_t one = UINT64_C(1) << (next_random() % w);
        switch (round) {
        case 0:
            x = m;
            break;
        case 1:
            z = m;
            break;
        case 2:
            x = one;
            break;
        case 3:
            z = one;
            break;
        case 4:
            x = next_random() & m;
            z = next_random() & m & ~x;
            break;
        default:
            break;
        }
        sv4_t value = sv4_from_masks(bits, x, z, w, (int8_t)s);
        int32_t unknown = sv4_is_unknown(value) != 0;
        ++checks;
        if ((LLG_NV_B(&value, w, s) != 0) != unknown || unknown != ((x | z) != 0))
            fail("guard", w, s, bits, w, s, x | z, "unknown plane of a leaf");
        if (!unknown && LLG_NV_A(&value, w, s) != (bits & m))
            fail("guard", w, s, bits, w, s, 0, "value plane of a known leaf");
        if ((llg_nv_any_b(&value, w) != 0) != unknown || !llg_nv_any_b(&value, w + 1u))
            fail("guard", w, s, bits, w, s, x | z, "whole-value unknown test");
        /* The truth of a leaf condition read from its words in place
         * (emit_c `Value::truth`): a known 1 bit, as sv4_to_bool. */
        uint64_t ones = LLG_NV_A(&value, w, s) & ~LLG_NV_B(&value, w, s);
        ++checks;
        if ((ones != 0) != (sv4_to_bool(value) != 0) ||
            (ones == 0 && LLG_NV_B(&value, w, s) != 0) !=
                (!sv4_to_bool(value) && sv4_is_unknown(value)))
            fail("truth", w, s, bits, w, s, x | z, "truth of a leaf from its words");
        /* A temporary of another width or sign than planned fails its test
         * whatever it holds: only the exact routines read its own shape. */
        ++checks;
        if ((LLG_NV_TB(&value, w, s) != 0) != unknown || !LLG_NV_TB(&value, w, !s) ||
            !LLG_NV_TB(&value, w == 64 ? 63u : w + 1u, s) || !llg_nv_slice_b(&value, w + 1u, 0, 1))
            fail("guard", w, s, bits, w, s, x | z, "shape other than planned");
        for (uint32_t low = 0; low < w; low += 1 + low / 3) {
            uint32_t count = 1 + (uint32_t)(next_random() % (w - low));
            sv4_t part = sv4_part_select(value, (int64_t)low + count - 1, low);
            llg_sv4_vpi_word_t word = llg_sv4_vpi_word(part, 0);
            ++checks;
            if ((llg_nv_slice_b(&value, w, low, count) != 0) != (word.bval != 0))
                fail("slice", w, s, bits, low, 0, count, "unknown plane of a slice");
            if (!word.bval && LLG_NV_SLICE_A(&value, w, low, count) != word.aval)
                fail("slice", w, s, bits, low, 0, count, "value plane of a slice");
            sv4_destroy(&part);
        }
        sv4_destroy(&value);
    }
}

/* Whether `value` has width `w`, sign `s` and the planes `bits`, `x`, `z`. */
static int32_t holds(sv4_t value, uint32_t w, int32_t s, uint64_t bits, uint64_t x, uint64_t z) {
    sv4_t expected = sv4_from_masks(bits, x, z, w, (int8_t)s);
    llg_sv4_vpi_word_t got = llg_sv4_vpi_word(value, 0), want = llg_sv4_vpi_word(expected, 0);
    int32_t same = llg_sv4_width(value) == w && (llg_sv4_signed(value) != 0) == (s != 0) &&
                   got.aval == want.aval && got.bval == want.bval;
    sv4_destroy(&expected);
    return same;
}

/* The narrow writers and readers (llg_nv_put, llg_nv_put_x, llg_nv_copy,
 * llg_nv_same, and the moves, destroys and replacements every destination
 * form stores its narrow result with)
 * keep every bit, X and Z included, and the shape, whatever the destination
 * held before: a known value, an unknown one, another shape or nothing. */
static void stores(uint32_t w, int32_t s) {
    uint64_t m = width_mask(w);
    for (uint32_t round = 0; round < 8; ++round) {
        uint64_t bits = next_random() & m, x = 0, z = 0;
        if (round & 1u)
            x = next_random() & m;
        if (round & 2u)
            z = next_random() & m & ~x;
        uint32_t other_w = 1u + (uint32_t)(next_random() % 64u);
        sv4_t earlier[3] = {SV4_EMPTY, sv4_from_masks(next_random(), next_random(), 0, other_w, 1),
                            sv4_from_u64(next_random(), other_w, 0)};
        sv4_t source = sv4_from_masks(bits, x, z, w, (int8_t)s);
        for (size_t k = 0; k < 3; ++k) {
            ++checks;
            sv4_t copy = sv4_clone(&earlier[k]);
            llg_nv_copy(&copy, &source);
            if (!holds(copy, w, s, bits, x, z) || !llg_nv_same(&copy, &source) ||
                !holds(source, w, s, bits, x, z))
                fail("copy", w, s, bits, other_w, (int32_t)k, x | z, "copied value");
            sv4_t moved = sv4_clone(&earlier[k]), from = sv4_clone(&source);
            sv4_move(&moved, &from);
            if (!holds(moved, w, s, bits, x, z) || llg_sv4_width(from) != 0)
                fail("move", w, s, bits, other_w, (int32_t)k, x | z, "moved value");
            sv4_t unknown = sv4_clone(&earlier[k]), put_x = sv4_clone(&earlier[k]);
            sv4_replace(&unknown, sv4_x(w, (int8_t)s));
            llg_nv_put_x(&put_x, w, (int8_t)s);
            if (!holds(unknown, w, s, m, m, 0) || !holds(put_x, w, s, m, m, 0))
                fail("x", w, s, 0, other_w, (int32_t)k, 0, "X initialization");
            sv4_t cast = sv4_clone(&earlier[k]);
            sv4_replace(&cast, sv4_cast(source, w, (int8_t)s));
            if (!holds(cast, w, s, bits, x, z))
                fail("cast", w, s, bits, other_w, (int32_t)k, x | z, "destination form");
            sv4_destroy(&copy);
            sv4_destroy(&moved);
            sv4_destroy(&unknown);
            sv4_destroy(&put_x);
            sv4_destroy(&cast);
            sv4_destroy(&from);
        }
        if (!x && !z) {
            ++checks;
            sv4_t put = SV4_EMPTY;
            llg_nv_put(&put, bits, w, (int8_t)s);
            if (!holds(put, w, s, bits, 0, 0) || !llg_nv_same(&put, &source))
                fail("put", w, s, bits, w, s, 0, "stored value");
            sv4_destroy(&put);
            /* A C word put as the emitter puts it (`Frame::word_value`): cut
             * to the width, it is sv4_from_u64 of the whole word. */
            ++checks;
            uint64_t word = next_random();
            sv4_t from_word = sv4_from_u64(word, w, (int8_t)s), put_word = SV4_EMPTY;
            llg_nv_put(&put_word, word & m, w, (int8_t)s);
            if (!llg_nv_same(&put_word, &from_word) ||
                llg_sv4_signed(put_word) != llg_sv4_signed(from_word))
                fail("put_word", w, s, word, w, s, 0, "differs from sv4_from_u64");
            sv4_destroy(&from_word);
            sv4_destroy(&put_word);
            if (llg_sv4_width(put) != 0)
                fail("destroy", w, s, bits, w, s, 0, "destroyed value is not empty");
        }
        /* A compare sees each plane, and never equates two widths. */
        ++checks;
        uint64_t flip = UINT64_C(1) << (next_random() % w);
        sv4_t other_bits = sv4_from_masks(bits ^ flip, x, z, w, (int8_t)s);
        sv4_t other_x = sv4_from_masks(bits, x ^ flip, z & ~flip, w, (int8_t)s);
        sv4_t other_sign = sv4_from_masks(bits, x, z, w, (int8_t)!s);
        /* Flipping a known bit's value, or any bit's unknown plane, changes
         * the value; under an X or Z only the legacy planes keep the flip. */
        if (llg_nv_same(&source, &other_bits) != (sv4_same(source, other_bits) != 0) ||
            ((flip & ~(x | z)) && llg_nv_same(&source, &other_bits)) ||
            llg_nv_same(&source, &other_x) || !llg_nv_same(&source, &other_sign) ||
            llg_nv_same(&source, &earlier[1]) !=
                (other_w == w && sv4_same(source, earlier[1]) != 0) ||
            llg_nv_same(&earlier[2], &earlier[1]) != (sv4_same(earlier[2], earlier[1]) != 0))
            fail("same", w, s, bits, other_w, s, x | z, "compare");
        sv4_destroy(&other_bits);
        sv4_destroy(&other_x);
        sv4_destroy(&other_sign);
        sv4_destroy(&source);
        for (size_t k = 0; k < 3; ++k)
            sv4_destroy(&earlier[k]);
    }
}

/* The value-class kernels on words with X and Z: the words of a value are
 * its VPI words; storing words into a descriptor of the type's shape, or
 * building one from them, gives the value back with that shape; an index
 * conversion of words agrees with the exact one. */
static void class_kernels(uint32_t w, int32_t s) {
    uint64_t m = width_mask(w);
    for (uint32_t round = 0; round < 8; ++round) {
        uint64_t bits = round == 4 ? m : round == 5 ? UINT64_C(1) << (w - 1u) : next_random() & m;
        uint64_t x = 0, z = 0;
        if (round & 1u)
            x = next_random() & m;
        if (round & 2u)
            z = next_random() & m & ~x;
        sv4_t value = sv4_from_masks(bits, x, z, w, (int8_t)s);
        llg_sv4_vpi_word_t word = llg_sv4_vpi_word(value, 0);
        uint64_t a = LLG_NV_A(&value, w, s), b = LLG_NV_B(&value, w, s);
        ++checks;
        if (a != word.aval || b != word.bval)
            fail("words", w, s, bits, w, s, x | z, "words of a value");
        /* A store keeps the destination's shape and replaces every plane. */
        sv4_t stored = sv4_from_masks(next_random(), next_random() & m, 0, w, (int8_t)s);
        llg_nv_store_words(&stored, a, b, w, (int8_t)s);
        sv4_t put = sv4_from_u64(next_random(), 1u + (uint32_t)(next_random() % 64u), 1);
        llg_nv_put4(&put, a, b, w, (int8_t)s);
        sv4_t built = llg_nv_descriptor(a, b, w, (int8_t)s);
        ++checks;
        if (!holds(stored, w, s, bits, x, z) || !holds(put, w, s, bits, x, z) ||
            !holds(built, w, s, bits, x, z))
            fail("store words", w, s, bits, w, s, x | z, "stored value");
        llg_nv_descriptor_end(&built);
        /* Index conversions. */
        int64_t exact = 0, native = 0;
        int32_t exact_ok = sv4_to_index_i64(value, &exact) != 0;
        int32_t native_ok = llg_nv_index_i64(a, b, w, (int8_t)s, &native) != 0;
        ++checks;
        if (exact_ok != native_ok || (exact_ok && exact != native) ||
            sv4_to_index(value) != llg_nv_index(a, b, w, (int8_t)s))
            fail("index", w, s, bits, w, s, x | z, "index of words");
        sv4_destroy(&stored);
        sv4_destroy(&put);
        sv4_destroy(&value);
    }
}

/* Slices of 1 to 64 bits of values wider than a word, across word seams. */
static void wide_slices(void) {
    static const uint32_t widths[] = {65, 66, 127, 128, 129, 200, 320, 512};
    for (size_t i = 0; i < sizeof(widths) / sizeof(widths[0]); ++i) {
        uint32_t width = widths[i];
        for (uint32_t round = 0; round < 4; ++round) {
            uint64_t bits[8], x[8], z[8];
            for (size_t word = 0; word < 8; ++word) {
                bits[word] = next_random();
                /* Round 0 is known; later rounds place X and Z in single
                 * words so most slices of an unknown value are still known. */
                x[word] = round && word == round % 3u ? next_random() & next_random() : 0;
                z[word] = round > 1 && word == (round + 1u) % 5u ? UINT64_C(1) << 63 : 0;
            }
            sv4_t value = sv4_from_limbs(bits, x, z, width, 0);
            ++checks;
            if ((llg_nv_any_b(&value, width) != 0) != (sv4_is_unknown(value) != 0) ||
                !llg_nv_any_b(&value, width - 1u) || !llg_nv_slice_b(&value, width + 64u, 0, 8))
                fail("wide", width, 0, round, 0, 0, 0, "whole-value unknown test");
            for (uint32_t low = 0; low < width; low += 1 + (low % 7u) + low / 16u) {
                for (uint32_t count = 1; count <= 64 && low + count <= width;
                     count += count < 3 || count == 63 ? 1 : 30) {
                    sv4_t part = sv4_part_select(value, (int64_t)low + count - 1, low);
                    llg_sv4_vpi_word_t word = llg_sv4_vpi_word(part, 0);
                    ++checks;
                    if ((llg_nv_slice_b(&value, width, low, count) != 0) != (word.bval != 0))
                        fail("wide slice", width, 0, low, count, 0, round, "unknown plane");
                    if (!word.bval && LLG_NV_SLICE_A(&value, width, low, count) != word.aval)
                        fail("wide slice", width, 0, low, count, 0, round, "value plane");
                    sv4_destroy(&part);
                }
            }
            sv4_destroy(&value);
        }
    }
}

/* The range kernels (value/class.h) on values of 1 to 512 bits with X and
 * Z: the words of bits [low, low + count) are the VPI words of the exact
 * select, and a put of words either stores them as the exact range copy
 * does or reports that it stored nothing and leaves the value as it was. */
static void range_kernels(void) {
    static const uint32_t widths[] = {1, 7, 63, 64, 65, 127, 128, 129, 200, 512};
    for (size_t i = 0; i < sizeof(widths) / sizeof(widths[0]); ++i) {
        uint32_t width = widths[i];
        for (uint32_t round = 0; round < 6; ++round) {
            uint64_t bits[8], x[8], z[8];
            for (size_t word = 0; word < 8; ++word) {
                bits[word] = next_random();
                x[word] = round & 1u ? next_random() & next_random() : 0;
                z[word] = round & 2u ? next_random() & next_random() & ~x[word] : 0;
                // The canonical planes every operation leaves (the legacy
                // sv4_from_limbs copies its input as given).
                bits[word] &= ~(x[word] | z[word]);
            }
            sv4_t value = sv4_from_limbs(bits, x, z, width, 0);
            for (uint32_t low = 0; low < width; low += 1 + (low % 5u) + low / 8u) {
                for (uint32_t count = 1; count <= 64 && low + count <= width;
                     count += count < 3 || count == 63 ? 1 : 29) {
                    sv4_t part = sv4_part_select(value, (int64_t)low + count - 1, low);
                    llg_sv4_vpi_word_t word = llg_sv4_vpi_word(part, 0);
                    ++checks;
                    if (llg_nv_range_a(&value, low, count) != word.aval ||
                        llg_nv_range_b(&value, low, count) != word.bval)
                        fail("range", width, 0, low, count, 0, round, "words of a range");
                    uint64_t m = width_mask(count);
                    uint64_t a = next_random() & m;
                    uint64_t b = round >= 4 ? next_random() & m : 0;
                    sv4_t stored = sv4_clone(&value);
                    sv4_t expected = sv4_clone(&value);
                    sv4_t words = llg_nv_descriptor(a, b, count, 0);
                    llg_sv4_range_copy(&expected, low, words);
                    int32_t put = llg_nv_range_put(&stored, low, count, a, b);
                    ++checks;
                    if (!sv4_same(stored, put ? expected : value) ||
                        (sv4_is_unknown(stored) != 0) !=
                            (sv4_is_unknown(put ? expected : value) != 0))
                        fail("range put", width, 0, low, count, 0, round, "stored range");
                    llg_nv_descriptor_end(&words);
                    sv4_destroy(&expected);
                    sv4_destroy(&stored);
                    sv4_destroy(&part);
                }
            }
            sv4_destroy(&value);
        }
    }
}

/* The in-line exact forms (value/narrow.h LLG_NX_*), composed exactly as
 * emit_c/owned/narrow/xforms.rs composes them, against the exact routines
 * on operands with X and Z: both planes and the shape. */
typedef struct {
    uint64_t a, b;
    uint32_t w;
    int32_t s;
} planes_t;

/* Operand planes of pattern `k`: known, sparse or dense unknown bits, all X,
 * all Z, one Z bit, an X sign bit, or one unknown bit in a random value. */
static planes_t unknown_planes(uint32_t w, int32_t s, uint32_t k) {
    uint64_t m = width_mask(w), a, b;
    switch (k % 8u) {
    case 0:
        a = next_random();
        b = 0;
        break;
    case 1:
        a = next_random();
        b = next_random() & next_random() & next_random();
        break;
    case 2:
        a = next_random();
        b = next_random();
        break;
    case 3:
        a = m;
        b = m;
        break;
    case 4:
        a = 0;
        b = m;
        break;
    case 5:
        a = 0;
        b = UINT64_C(1) << (next_random() % w);
        break;
    case 6:
        a = UINT64_C(1) << (w - 1u);
        b = a;
        break;
    default:
        b = (k & 8u) ? UINT64_C(1) << (next_random() % w) : 0;
        a = (next_random() & m) | ((k & 16u) ? b : 0);
        break;
    }
    planes_t p = {a & m, b & m, w, s};
    return p;
}

static sv4_t from_planes(planes_t p) {
    return sv4_from_masks(p.a & ~p.b, p.a & p.b, ~p.a & p.b, p.w, (int8_t)p.s);
}

/* The exact result `exact` (consumed) must have the shape `w`, `s` and the
 * planes `a`, `b` of the form. */
static void expect_form(const char* op, sv4_t exact, uint64_t a, uint64_t b, uint32_t w,
                        int32_t s, planes_t x, planes_t y) {
    ++checks;
    llg_sv4_vpi_word_t word = llg_sv4_vpi_word(exact, 0);
    if (llg_sv4_width(exact) != w || (llg_sv4_signed(exact) != 0) != (s != 0) ||
        word.aval != a || word.bval != b) {
        if (failures++ < 40)
            fprintf(stderr,
                    "narrow_differential: form %s: x %" PRIx64 "/%" PRIx64 " (%u/%d) y %" PRIx64
                    "/%" PRIx64 " (%u/%d): exact %" PRIx64 "/%" PRIx64 " (%u/%d), form %" PRIx64
                    "/%" PRIx64 " (%u/%d)\n",
                    op, x.a, x.b, x.w, x.s, y.a, y.b, y.w, y.s, (uint64_t)word.aval,
                    (uint64_t)word.bval, llg_sv4_width(exact), llg_sv4_signed(exact) != 0, a, b,
                    w, s);
    }
    sv4_destroy(&exact);
}

/* `resized` of the emitter on one plane: truncation, or extension by `sign`. */
static uint64_t form_resized(uint64_t v, uint32_t from, uint32_t to, int32_t sign) {
    if (from > to)
        return LLG_NV_TRUNC(v, to);
    return sign && from < to ? LLG_NV_SXT(v, from, to) : v;
}

/* The M and K words of an operand (value/narrow.h), with the shorter forms
 * the emitter uses when it knows the operand holds no Z (`nz`). */
static uint64_t form_may(planes_t p, int32_t nz) {
    return nz ? p.a : LLG_NX_M(p.a, p.b);
}

static uint64_t form_ones(planes_t p, int32_t nz) {
    return nz ? LLG_NX_KNZ(p.a, p.b) : LLG_NX_K(p.a, p.b);
}

static int32_t holds_no_z(planes_t p) {
    return (p.b & ~p.a) == 0;
}

/* The forms that read M or K words, once for each way the emitter may know
 * the operands: as possibly holding Z, and as holding none when they do not. */
static void truth_forms(planes_t x, planes_t y, planes_t ex, planes_t ey, uint32_t cw,
                        int32_t cs) {
    sv4_t X = from_planes(x), Y = from_planes(y);
    for (int32_t fx = 0; fx <= holds_no_z(x); ++fx) {
        for (int32_t fy = 0; fy <= holds_no_z(y); ++fy) {
#define FORM(name, exact, a, b, w, s) expect_form(name, exact, (a), (b), (w), (s), x, y)
            /* Bitwise operators read the extended operands' words. */
            uint64_t mx = form_may(ex, fx), my = form_may(ey, fy);
            uint64_t kx = form_ones(ex, fx), ky = form_ones(ey, fy);
            uint64_t r = mx & my;
            FORM("and", sv4_and(X, Y), r, LLG_NX_AND_B(r, ex.b, ey.b), cw, cs);
            r = mx | my;
            FORM("or", sv4_or(X, Y), r, LLG_NX_OR_B(r, kx, ky), cw, cs);
            /* Logical operators read the operands as they are. */
            mx = form_may(x, fx);
            my = form_may(y, fy);
            kx = form_ones(x, fx);
            ky = form_ones(y, fy);
            r = LLG_NX_LAND_A(mx, my);
            FORM("logand", sv4_logand(X, Y), r, LLG_NX_LAND_B(r, kx, ky), 1, 0);
            r = LLG_NX_LOR_A(mx, my);
            FORM("logor", sv4_logor(X, Y), r, LLG_NX_LOR_B(r, kx, ky), 1, 0);
            r = LLG_NX_LIMPL_A(kx, my);
            FORM("logimpl", sv4_logimpl(X, Y), r, LLG_NX_LIMPL_B(r, mx, ky), 1, 0);
            uint64_t q = LLG_NX_LEQV_B(kx, mx, ky, my);
            FORM("logequiv", sv4_logequiv(X, Y), LLG_NX_LEQV_A(q, kx, ky), q, 1, 0);
#undef FORM
        }
    }
    sv4_destroy(&X);
    sv4_destroy(&Y);
}

static void unary_truth_forms(planes_t x, int32_t nz) {
    uint32_t w = x.w;
    uint64_t m = form_may(x, nz), k = form_ones(x, nz), r, q;
    sv4_t X = from_planes(x);
    planes_t none = {0, 0, 0, 0};
#define FORM(name, exact, a, b, rw, rs) expect_form(name, exact, (a), (b), (rw), (rs), x, none)
    r = LLG_NX_LNOT_A(k);
    FORM("lognot", sv4_lognot(X), r, LLG_NX_AND_ANY(r, x.b), 1, 0);
    FORM("red_nor", sv4_reduce_nor(X), r, LLG_NX_AND_ANY(r, x.b), 1, 0);
    FORM("red_or", sv4_reduce_or(X), LLG_NX_ROR_A(m), LLG_NX_LNOT_B(k, x.b), 1, 0);
    r = LLG_NX_RAND_A(m, w);
    FORM("red_and", sv4_reduce_and(X), r, LLG_NX_AND_ANY(r, x.b), 1, 0);
    q = LLG_NX_AND_ANY(LLG_NX_RAND_A(m, w), x.b);
    FORM("red_nand", sv4_reduce_nand(X), LLG_NX_RNAND_A(m, q, w), q, 1, 0);
    FORM("two_state", sv4_to_two_state(X), k, 0, w, x.s);
    /* A condition is true when its reduction or is a known 1 (12.4). */
    {
        sv4_t any = sv4_reduce_or(X);
        llg_sv4_vpi_word_t word = llg_sv4_vpi_word(any, 0);
        ++checks;
        if (LLG_NX_TRUE(k) != (word.aval == 1 && word.bval == 0))
            fail("true", w, x.s, x.a, 0, 0, x.b, "differs from the truth of the value");
        /* Not true but unknown (`Value::unknown_truth`, an ambiguous
         * predicate's state): no known 1 and an X or Z bit. */
        ++checks;
        if ((k == 0 && x.b != 0) != (!sv4_to_bool(X) && sv4_is_unknown(X) != 0))
            fail("unknown", w, x.s, x.a, 0, 0, x.b, "differs from the unknown truth");
        sv4_destroy(&any);
    }
#undef FORM
    sv4_destroy(&X);
}

static void binary_forms(planes_t x, planes_t y) {
    uint32_t cw = x.w > y.w ? x.w : y.w;
    int32_t cs = x.s && y.s;
    uint64_t xa = form_resized(x.a, x.w, cw, cs), xb = form_resized(x.b, x.w, cw, cs);
    uint64_t ya = form_resized(y.a, y.w, cw, cs), yb = form_resized(y.b, y.w, cw, cs);
    planes_t ex = {xa, xb, cw, cs}, ey = {ya, yb, cw, cs};
    uint64_t unknown = LLG_NX_U(x.b, y.b), u = LLG_NX_U(xb, yb), r, q;
    sv4_t X = from_planes(x), Y = from_planes(y);
#define FORM(name, exact, a, b, w, s) expect_form(name, exact, (a), (b), (w), (s), x, y)
    q = LLG_NX_ARITH_B(unknown, cw);
    FORM("add", sv4_add(X, Y), LLG_NV_ADD(xa, ya, cw) | q, q, cw, cs);
    FORM("sub", sv4_sub(X, Y), LLG_NV_SUB(xa, ya, cw) | q, q, cw, cs);
    FORM("mul", sv4_mul(X, Y), LLG_NV_MUL(xa, ya, cw) | q, q, cw, cs);
    if (!cs && !y.b && ya) {
        FORM("div", sv4_div(X, Y), LLG_NV_DIV(xa, ya) | q, q, cw, cs);
        FORM("mod", sv4_mod(X, Y), LLG_NV_MOD(xa, ya) | q, q, cw, cs);
    }
    truth_forms(x, y, ex, ey, cw, cs);
    FORM("xor", sv4_xor(X, Y), LLG_NX_XOR_A(xa, ya, u), u, cw, cs);
    FORM("xnor", sv4_xnor(X, Y), LLG_NX_XNOR_A(xa, ya, u, cw), u, cw, cs);
    r = LLG_NX_EQ_A(xa, ya, u);
    FORM("eq", sv4_eq(X, Y), r, LLG_NX_AND_ANY(r, u), 1, 0);
    FORM("wild_eq", sv4_wild_eq(X, Y), r, LLG_NX_WEQ_B(r, xb, yb), 1, 0);
    q = LLG_NX_NE_A(xa, ya, u);
    FORM("neq", sv4_neq(X, Y), q, q & r, 1, 0);
    q = LLG_NX_WNE_A(xa, xb, ya, yb);
    FORM("wild_neq", sv4_wild_neq(X, Y), q, q & r, 1, 0);
    FORM("case_eq", sv4_case_eq(X, Y), LLG_NX_SAME(xa, xb, ya, yb), 0, 1, 0);
    FORM("case_neq", sv4_case_neq(X, Y), LLG_NX_SAME(xa, xb, ya, yb) ^ UINT64_C(1), 0, 1, 0);
    /* A case item of the selector's width against the selector (statements.rs,
     * Frame::case_item_hit), the item as the right operand. */
    if (x.w == y.w) {
        FORM("casez", sv4_casez_eq(X, Y), LLG_NX_CASEZ(x.a, x.b, y.a, y.b), 0, 1, 0);
        FORM("casex", sv4_casex_eq(X, Y), LLG_NX_CASEX(x.a, x.b, y.a, y.b), 0, 1, 0);
    }
    q = LLG_NX_ANY(unknown);
    FORM("lt", sv4_lt(X, Y), (cs ? LLG_NV_SLT(xa, ya, cw) : LLG_NV_LT(xa, ya)) | q, q, 1, 0);
    FORM("le", sv4_le(X, Y), (cs ? LLG_NV_SLE(xa, ya, cw) : LLG_NV_LE(xa, ya)) | q, q, 1, 0);
    FORM("gt", sv4_gt(X, Y), (cs ? LLG_NV_SGT(xa, ya, cw) : LLG_NV_GT(xa, ya)) | q, q, 1, 0);
    FORM("ge", sv4_ge(X, Y), (cs ? LLG_NV_SGE(xa, ya, cw) : LLG_NV_GE(xa, ya)) | q, q, 1, 0);
    if (x.w + y.w <= 64)
        FORM("concat", sv4_concat(X, Y), LLG_NV_CONCAT(x.a, y.a, y.w),
             LLG_NV_CONCAT(x.b, y.b, y.w), x.w + y.w, 0);
    /* Shifts of `x` by `y` as a run-time count, which may be unknown. */
    {
        uint32_t w = x.w;
        q = LLG_NX_ARITH_B(y.b, w);
        FORM("shl_v", sv4_shl(X, Y), LLG_NV_SHLV(x.a, y.a, w) | q, LLG_NV_SHLV(x.b, y.a, w) | q, w,
             x.s);
        FORM("shr_v", sv4_shr(X, Y), LLG_NV_SHRV(x.a, y.a, w) | q, LLG_NV_SHRV(x.b, y.a, w) | q, w,
             x.s);
        if (x.s)
            FORM("ashr_v", sv4_ashr(X, Y), LLG_NV_ASHRV(x.a, y.a, w) | q,
                 LLG_NV_ASHRV(x.b, y.a, w) | q, w, x.s);
    }
    /* Constant shifts: the count is a known literal. */
    {
        uint64_t c = next_random() % 70u;
        sv4_t C = known(c, 32, 0);
        uint32_t w = x.w;
        int32_t out = c >= w;
        FORM("shl", sv4_shl(X, C), out ? 0 : LLG_NV_SHL(x.a, c, w), out ? 0 : LLG_NV_SHL(x.b, c, w),
             w, x.s);
        FORM("shr", sv4_shr(X, C), out ? 0 : LLG_NV_SHR(x.a, c), out ? 0 : LLG_NV_SHR(x.b, c), w,
             x.s);
        if (x.s)
            FORM("ashr", sv4_ashr(X, C), LLG_NV_ASHR(x.a, c < 63 ? c : 63, w),
                 LLG_NV_ASHR(x.b, c < 63 ? c : 63, w), w, x.s);
        sv4_destroy(&C);
    }
    /* A conditional with the selector `x`: the alternatives are resized to
     * their common shape by its sign. */
    {
        planes_t p = unknown_planes(y.w, y.s, (uint32_t)next_random());
        planes_t o = unknown_planes(1 + (uint32_t)(next_random() % 64u), (int32_t)(next_random() & 1u),
                                    (uint32_t)next_random());
        uint32_t mw = p.w > o.w ? p.w : o.w;
        int32_t ms = p.s && o.s;
        uint64_t pa = form_resized(p.a, p.w, mw, ms), pb = form_resized(p.b, p.w, mw, ms);
        uint64_t oa = form_resized(o.a, o.w, mw, ms), ob = form_resized(o.b, o.w, mw, ms);
        sv4_t P = from_planes(p), O = from_planes(o);
        for (int32_t nz = 0; nz <= holds_no_z(x); ++nz) {
            uint64_t s1 = LLG_NX_SEL1(form_ones(x, nz));
            uint64_t sx = LLG_NX_SELX(s1, form_may(x, nz));
            FORM("mux", sv4_mux(X, P, O), LLG_NX_MUX_A(s1, sx, pa, pb, oa, ob),
                 LLG_NX_MUX_B(s1, sx, pa, pb, oa, ob), mw, ms);
        }
        sv4_destroy(&P);
        sv4_destroy(&O);
    }
    /* Selects of `x` at the run-time index `y`, which may be unknown, out of
     * range or negative. */
    {
        uint64_t at = y.s ? LLG_NV_SEXT(y.a, y.w) : y.a;
        uint64_t ok = (uint64_t)(y.b == 0) & LLG_NV_BELOW(at, x.w);
        uint64_t low = at & (UINT64_C(0) - ok);
        FORM("bit_v", sv4_bit_select_value(X, Y), LLG_NX_BIT(x.a >> low, ok),
             LLG_NX_BIT(x.b >> low, ok), 1, 0);
        for (uint32_t width = 1; width <= x.w; width += width < 3 ? 1 : 7) {
            for (int32_t negative = 0; negative < 2; ++negative) {
                uint64_t valid = (uint64_t)(y.b == 0);
                if ((!y.s && y.w == 64) || (y.s && negative))
                    valid &= (at >> 63) ^ UINT64_C(1);
                uint64_t from = negative ? at - (width - 1u) : at;
                uint64_t in = LLG_NX_WINDOW_IN(from, valid & LLG_NV_BELOW(from + (width - 1u),
                                                                       x.w + width - 1u),
                                               x.w, width);
                FORM(negative ? "idx_v-" : "idx_v+", sv4_idx_part_select_value(X, Y, width, negative),
                     LLG_NX_WINDOW(x.a, from, in, width), LLG_NX_WINDOW(x.b, from, in, width), width,
                     0);
            }
        }
    }
#undef FORM
    sv4_destroy(&X);
    sv4_destroy(&Y);
}

static void unary_forms(planes_t x, uint32_t to, int32_t ts) {
    uint32_t w = x.w;
    sv4_t X = from_planes(x);
    planes_t none = {0, 0, 0, 0};
    uint64_t q;
#define FORM(name, exact, a, b, rw, rs) expect_form(name, exact, (a), (b), (rw), (rs), x, none)
    q = LLG_NX_ARITH_B(x.b, w);
    FORM("neg", sv4_neg(X), LLG_NV_NEG(x.a, w) | q, q, w, x.s);
    FORM("bitneg", sv4_bitneg(X), LLG_NX_NOT_A(x.a, x.b, w), x.b, w, x.s);
    for (int32_t nz = 0; nz <= holds_no_z(x); ++nz)
        unary_truth_forms(x, nz);
    q = LLG_NX_ANY(x.b);
    FORM("red_xor", sv4_reduce_xor(X), q | LLG_NV_RXOR(x.a), q, 1, 0);
    FORM("red_xnor", sv4_reduce_xnor(X), q | LLG_NV_RXNOR(x.a), q, 1, 0);
    /* Casts extend by the source's sign, resizes by the target's. */
    FORM("cast", sv4_cast(X, to, (int8_t)ts), form_resized(x.a, w, to, x.s),
         form_resized(x.b, w, to, x.s), to, ts);
    FORM("resize", sv4_resize(X, to, (int8_t)ts), form_resized(x.a, w, to, ts),
         form_resized(x.b, w, to, ts), to, ts);
    {
        uint32_t count = 1 + (uint32_t)(next_random() % w);
        uint32_t low = (uint32_t)(next_random() % (w - count + 1u));
        FORM("part", sv4_part_select(X, (int64_t)low + count - 1, low),
             LLG_NV_PART(x.a, low, count), LLG_NV_PART(x.b, low, count), count, 0);
        uint32_t copies = 1 + (uint32_t)(next_random() % (64u / w));
        uint64_t multiplier = 0;
        for (uint32_t i = 0; i < copies; ++i)
            multiplier |= UINT64_C(1) << (i * w);
        FORM("repeat", sv4_repeat(X, copies), LLG_NV_REPEAT(x.a, multiplier),
             LLG_NV_REPEAT(x.b, multiplier), copies * w, 0);
    }
#undef FORM
    sv4_destroy(&X);
}

/* Operands whose bit `i` holds the pair `(i + turn) % (n * n)` of the first
 * `n` values 0, 1, X, Z: over `n * n` turns every bit position meets every
 * pair (all 16, or the 9 without Z). */
static void pair_operands(uint32_t w, int32_t s, uint32_t n, uint32_t turn, planes_t* x,
                          planes_t* y) {
    static const uint64_t a[4] = {0, 1, 1, 0}, b[4] = {0, 0, 1, 1};
    planes_t p = {0, 0, w, s}, q = {0, 0, w, s};
    for (uint32_t i = 0; i < w; ++i) {
        uint32_t pair = (i + turn) % (n * n);
        p.a |= a[pair / n] << i;
        p.b |= b[pair / n] << i;
        q.a |= a[pair % n] << i;
        q.b |= b[pair % n] << i;
    }
    *x = p;
    *y = q;
}

#if LLG_SV4_USE_GMP
/* A bit of a wide base at a run-time index: the slices of both planes at a
 * clamped index (the model selects forms only on the compact backend). */
static void wide_bit_forms(void) {
    for (uint32_t pw = 65; pw <= 300; pw += 47) {
        for (uint32_t round = 0; round < 40; ++round) {
            uint64_t bits[5] = {0}, x[5] = {0}, z[5] = {0};
            for (uint32_t i = 0; i < 5; ++i) {
                bits[i] = next_random();
                x[i] = round % 3 == 0 ? 0 : next_random() & next_random();
                z[i] = round % 4 == 0 ? 0 : next_random() & next_random() & ~x[i];
            }
            sv4_t base = sv4_from_limbs(bits, x, z, pw, 0);
            planes_t y = unknown_planes(9, (int32_t)(round & 1u), round);
            sv4_t Y = from_planes(y);
            uint64_t at = y.s ? LLG_NV_SEXT(y.a, y.w) : y.a;
            uint64_t ok = (uint64_t)(y.b == 0) & LLG_NV_BELOW(at, pw);
            uint64_t low = at & (UINT64_C(0) - ok);
            planes_t none = {0, 0, pw, 0};
            expect_form("wide_bit_v", sv4_bit_select_value(base, Y),
                        LLG_NX_BIT(LLG_NV_SLICE_A(&base, pw, low, 1), ok),
                        LLG_NX_BIT(LLG_NV_SLICE_B(&base, pw, low, 1), ok), 1, 0, none, y);
            sv4_destroy(&Y);
            sv4_destroy(&base);
        }
    }
}
#endif

static void forms(void) {
    for (uint32_t w = 1; w <= 64; ++w) {
        for (int32_t s = 0; s < 2; ++s) {
            for (uint32_t n = 3; n <= 4; ++n) {
                for (uint32_t turn = 0; turn < n * n; ++turn) {
                    planes_t x, y;
                    pair_operands(w, s, n, turn, &x, &y);
                    unary_forms(x, w, s);
                    binary_forms(x, y);
                }
            }
            for (uint32_t k = 0; k < 160; ++k) {
                planes_t x = unknown_planes(w, s, k);
                unary_forms(x, 1 + (uint32_t)(next_random() % 64u), (int32_t)(next_random() & 1u));
                uint32_t wy = (k & 1u) ? w : 1 + (uint32_t)(next_random() % 64u);
                int32_t sy = (k & 2u) ? s : (int32_t)(next_random() & 1u);
                planes_t y = unknown_planes(wy, sy, (uint32_t)next_random());
                /* Small known counts and indices as well. */
                if (k % 5u == 0) {
                    y.a = (next_random() % (w + 3u)) & width_mask(wy);
                    y.b = 0;
                }
                binary_forms(x, y);
            }
        }
    }
#if LLG_SV4_USE_GMP
    wide_bit_forms();
#endif
}

int main(void) {
    for (uint32_t w = 1; w <= 64; ++w) {
        for (int32_t s = 0; s < 2; ++s) {
            for (uint32_t i = 0; i < VALUES; ++i)
                unary_operators(w, s, operand(w, i));
            unknown_operands(w, s);
            stores(w, s);
            class_kernels(w, s);
        }
    }
    /* Every pair of operand widths and signs: edge values against edge
     * values, and one pair of random values. */
    for (uint32_t wa = 1; wa <= 64; ++wa) {
        for (uint32_t wb = 1; wb <= 64; ++wb) {
            for (int32_t signs = 0; signs < 4; ++signs) {
                int32_t sa = signs & 1, sb = signs >> 1;
                for (uint32_t i = 0; i < EDGES; ++i)
                    for (uint32_t j = 0; j < EDGES; j += wa == wb ? 1 : 3)
                        binary_operators(wa, sa, operand(wa, i), wb, sb, operand(wb, j));
                binary_operators(wa, sa, operand(wa, EDGES), wb, sb, operand(wb, EDGES));
                /* Small right operands: shift counts and indices in range. */
                binary_operators(wa, sa, operand(wa, EDGES), wb, sb,
                                 (next_random() % (wa + 2u)) & width_mask(wb));
            }
        }
    }
    wide_slices();
    range_kernels();
    forms();
    if (failures) {
        fprintf(stderr, "narrow_differential: %" PRIu64 " of %" PRIu64 " checks failed\n", failures,
                checks);
        return 1;
    }
    printf("narrow_differential: %" PRIu64 " checks passed\n", checks);
    return 0;
}
