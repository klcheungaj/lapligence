#ifndef LLG_VALUE_NARROW_H
#define LLG_VALUE_NARROW_H
/* Native evaluation of narrow packed expressions.
 *
 * A generated model evaluates an expression tree whose operands and results
 * are 1 to 64 bits wide in one of two ways, decided at every evaluation:
 *
 *     if (LLG_NV_EXACT((LLG_NV_B(&x, 8, 0) | LLG_NV_B(&y, 8, 0)) != 0)) {
 *         sv4_add_to(&t, &x, &y);                  // the exact 4-state routines
 *     } else {
 *         llg_nv_put(&t, LLG_NV_ADD(LLG_NV_A(&x, 8, 0), LLG_NV_A(&y, 8, 0), 8), 8, 0);
 *     }
 *
 * The exact routines define every operation. The macros below are the same
 * functions restricted to operands without X or Z: each takes and yields the
 * A-plane word of a value, canonical for its static width (zero above it), as
 * a `uint64_t` rvalue. Widths, signs and constant shift counts are literal
 * arguments, so a native tree is one C expression the compiler folds; the
 * exact routines read the same shapes from the descriptors at run time.
 * `tests/runtime_value_storage/narrow_differential_probe.c` compares every
 * macro with its exact routine at widths 1 to 64.
 *
 * They are macros, not inline functions, and use each value argument once
 * (an argument documented as "leaf" may be used again and must be a storage
 * read or a literal): nothing is declared and no helper call returns into a
 * temporary, so an unoptimized build's native frame does not grow with the
 * number of operations (`tests/sim_stack_bounds.rs`). Emitter:
 * `emit_c/owned/narrow.rs`. */

/* The test of a tree: true when a leaf has an X or Z bit or an operator is
 * undefined for the leaves' values, which is rare in a running design. */
#define LLG_NV_EXACT(condition) LLG_UNLIKELY(condition)

/* Planes of the selected representation for a descriptor of static width
 * 1..64: A is the value word of a known value, B is nonzero exactly when the
 * value has an X or Z bit. Only meaningful through the checked forms below. */
#if LLG_SV4_USE_GMP
#define LLG_NV_PLANE_A(p) ((p)->data.small.a)
#define LLG_NV_PLANE_B(p) ((p)->data.small.b)
#else
#define LLG_NV_PLANE_A(p) ((p)->bits[0])
#define LLG_NV_PLANE_B(p) ((p)->x[0] | (p)->z[0])
#endif

#ifdef LLG_CO_DEBUG
#include <stdio.h>
#include <stdlib.h>
/* The native path trusts the emitter's static shape of a leaf where the exact
 * routines read the descriptor; a debug build checks every read. */
static inline const sv4_t* llg_nv_leaf(const sv4_t* value, uint32_t width, int32_t is_signed) {
    if (llg_sv4_width(*value) != width || (llg_sv4_signed(*value) != 0) != (is_signed != 0)) {
        fprintf(stderr,
                "llg: narrow leaf shape mismatch: descriptor %u/%d, emitter %u/%d\n",
                (uint32_t)llg_sv4_width(*value), (int32_t)(llg_sv4_signed(*value) != 0), width,
                (int32_t)(is_signed != 0));
        abort();
    }
    return value;
}
#define LLG_NV_LEAF(p, w, s) llg_nv_leaf((p), (w), (s))
#else
#define LLG_NV_LEAF(p, w, s) (p)
#endif

/* A and B of the leaf `p`, a `const sv4_t*` of static width `w` (1..64) and
 * sign `s`. */
#define LLG_NV_A(p, w, s) LLG_NV_PLANE_A(LLG_NV_LEAF(p, w, s))
#define LLG_NV_B(p, w, s) LLG_NV_PLANE_B(LLG_NV_LEAF(p, w, s))

/* Bits `low .. low + count - 1` (count 1..64, inside the value) of the A plane
 * of a known value of any width, and of its unknown plane. */
static inline uint64_t llg_nv_slice_a(const sv4_t* value, uint32_t low, uint32_t count) {
#if LLG_SV4_USE_GMP
    uint64_t mask = UINT64_MAX >> (64u - count);
    if (value->width <= 64)
        return (value->data.small.a >> low) & mask;
    size_t word = low / 64u;
    uint32_t shift = low % 64u;
    uint64_t result = value->data.wide.a[word] >> shift;
    if (shift && count > 64u - shift)
        result |= value->data.wide.a[word + 1u] << (64u - shift);
    return result & mask;
#else
    return llg_sv4_plane_slice(*value, low, count, LLG_SV4_BITS);
#endif
}
static inline uint64_t llg_nv_slice_b(const sv4_t* value, uint32_t low, uint32_t count) {
#if LLG_SV4_USE_GMP
    uint64_t mask = UINT64_MAX >> (64u - count);
    if (value->width <= 64)
        return (value->data.small.b >> low) & mask;
    if (!value->data.wide.b)
        return 0;
    size_t word = low / 64u;
    uint32_t shift = low % 64u;
    uint64_t result = value->data.wide.b[word] >> shift;
    if (shift && count > 64u - shift)
        result |= value->data.wide.b[word + 1u] << (64u - shift);
    return result & mask;
#else
    return llg_sv4_plane_slice(*value, low, count, LLG_SV4_X) |
           llg_sv4_plane_slice(*value, low, count, LLG_SV4_Z);
#endif
}
/* Nonzero when a value of any width has an X or Z bit anywhere. */
static inline uint64_t llg_nv_any_b(const sv4_t* value) {
    return (uint64_t)(sv4_is_unknown(*value) != 0);
}
#ifdef LLG_CO_DEBUG
#define LLG_NV_SLICE_A(p, pw, low, count) llg_nv_slice_a(LLG_NV_LEAF(p, pw, llg_sv4_signed(*(p))), (uint32_t)(low), (count))
#define LLG_NV_SLICE_B(p, pw, low, count) llg_nv_slice_b(LLG_NV_LEAF(p, pw, llg_sv4_signed(*(p))), (uint32_t)(low), (count))
#else
#define LLG_NV_SLICE_A(p, pw, low, count) llg_nv_slice_a((p), (uint32_t)(low), (count))
#define LLG_NV_SLICE_B(p, pw, low, count) llg_nv_slice_b((p), (uint32_t)(low), (count))
#endif

/* Store the known value `a` (canonical for `width`) with the given shape into
 * `dst`, an empty descriptor (SV4_EMPTY, destroyed or moved from). */
static inline void llg_nv_put(sv4_t* dst, uint64_t a, uint32_t width, int8_t is_signed) {
#if LLG_SV4_USE_GMP
    dst->data.small.a = a;
    dst->data.small.b = 0;
    dst->width = width;
    dst->is_signed = is_signed;
#else
    sv4_from_u64_to(dst, a, width, is_signed);
#endif
}

/* Even parity of a word (reduction XOR of a known value). */
static inline uint64_t llg_nv_parity(uint64_t x) {
    x ^= x >> 32;
    x ^= x >> 16;
    x ^= x >> 8;
    x ^= x >> 4;
    return (UINT64_C(0x6996) >> (x & 15u)) & 1u;
}

/* Widths `w`, `from`, `to` are literal 1..64. */
#define LLG_NV_MASK(w) (UINT64_MAX >> (64 - (w)))
#define LLG_NV_SIGN(w) (UINT64_C(1) << ((w) - 1))
/* The 64-bit two's complement value of a canonical signed `w`-bit word. */
#define LLG_NV_SEXT(a, w) ((((a) ^ LLG_NV_SIGN(w)) - LLG_NV_SIGN(w)))
/* Width changes: truncation, and sign extension from `from` to a wider `to`
 * (zero extension of a canonical word is the word itself). */
#define LLG_NV_TRUNC(a, to) ((a) & LLG_NV_MASK(to))
#define LLG_NV_SXT(a, from, to) (LLG_NV_SEXT(a, from) & LLG_NV_MASK(to))

/* Arithmetic and bitwise operators on operands already extended to the
 * result width `w`. Division only with a nonzero unsigned divisor. */
#define LLG_NV_ADD(a, b, w) (((a) + (b)) & LLG_NV_MASK(w))
#define LLG_NV_SUB(a, b, w) (((a) - (b)) & LLG_NV_MASK(w))
#define LLG_NV_MUL(a, b, w) (((a) * (b)) & LLG_NV_MASK(w))
#define LLG_NV_DIV(a, b) ((a) / (b))
#define LLG_NV_MOD(a, b) ((a) % (b))
#define LLG_NV_NEG(a, w) ((UINT64_C(0) - (a)) & LLG_NV_MASK(w))
#define LLG_NV_NOT(a, w) (~(a) & LLG_NV_MASK(w))
#define LLG_NV_AND(a, b) ((a) & (b))
#define LLG_NV_OR(a, b) ((a) | (b))
#define LLG_NV_XOR(a, b) ((a) ^ (b))
#define LLG_NV_XNOR(a, b, w) (~((a) ^ (b)) & LLG_NV_MASK(w))

/* Comparisons of operands extended to one width `w`; the signed forms
 * compare two's complement values by flipping the sign bit. */
#define LLG_NV_EQ(a, b) ((uint64_t)((a) == (b)))
#define LLG_NV_NE(a, b) ((uint64_t)((a) != (b)))
#define LLG_NV_LT(a, b) ((uint64_t)((a) < (b)))
#define LLG_NV_LE(a, b) ((uint64_t)((a) <= (b)))
#define LLG_NV_GT(a, b) ((uint64_t)((a) > (b)))
#define LLG_NV_GE(a, b) ((uint64_t)((a) >= (b)))
#define LLG_NV_SLT(a, b, w) ((uint64_t)(((a) ^ LLG_NV_SIGN(w)) < ((b) ^ LLG_NV_SIGN(w))))
#define LLG_NV_SLE(a, b, w) ((uint64_t)(((a) ^ LLG_NV_SIGN(w)) <= ((b) ^ LLG_NV_SIGN(w))))
#define LLG_NV_SGT(a, b, w) ((uint64_t)(((a) ^ LLG_NV_SIGN(w)) > ((b) ^ LLG_NV_SIGN(w))))
#define LLG_NV_SGE(a, b, w) ((uint64_t)(((a) ^ LLG_NV_SIGN(w)) >= ((b) ^ LLG_NV_SIGN(w))))

/* Logical operators and reductions: one known bit. The binary forms have no
 * control flow; both operands are pure. */
#define LLG_NV_BOOL(a) ((uint64_t)((a) != 0))
#define LLG_NV_LNOT(a) ((uint64_t)((a) == 0))
#define LLG_NV_LAND(a, b) ((uint64_t)(((a) != 0) & ((b) != 0)))
#define LLG_NV_LOR(a, b) ((uint64_t)(((a) != 0) | ((b) != 0)))
#define LLG_NV_LIMPL(a, b) ((uint64_t)(((a) == 0) | ((b) != 0)))
#define LLG_NV_LEQV(a, b) ((uint64_t)(((a) != 0) == ((b) != 0)))
#define LLG_NV_RAND(a, w) ((uint64_t)((a) == LLG_NV_MASK(w)))
#define LLG_NV_RNAND(a, w) ((uint64_t)((a) != LLG_NV_MASK(w)))
#define LLG_NV_RXOR(a) llg_nv_parity(a)
#define LLG_NV_RXNOR(a) (llg_nv_parity(a) ^ UINT64_C(1))

/* Shifts of a `w`-bit left operand. Constant counts: `c` literal, below `w`
 * for the logical forms and at most 63 for the arithmetic one. */
#define LLG_NV_SHL(a, c, w) (((a) << (c)) & LLG_NV_MASK(w))
#define LLG_NV_SHR(a, c) ((a) >> (c))
#define LLG_NV_ASR64(s, n) ((((s) ^ LLG_NV_SIGN(64)) >> (n)) - (LLG_NV_SIGN(64) >> (n)))
#define LLG_NV_ASHR(a, c, w) (LLG_NV_ASR64(LLG_NV_SEXT(a, w), c) & LLG_NV_MASK(w))
/* Run-time counts: `c` is a leaf, an unsigned bit pattern of any value; a
 * count at or above the width shifts every bit out. */
#define LLG_NV_BELOW(i, n) ((uint64_t)((i) < (uint64_t)(n)))
#define LLG_NV_SHLV(a, c, w)                                                                       \
    (((a) << ((c) & 63u)) & LLG_NV_MASK(w) & (UINT64_C(0) - LLG_NV_BELOW(c, w)))
#define LLG_NV_SHRV(a, c, w) (((a) >> ((c) & 63u)) & (UINT64_C(0) - LLG_NV_BELOW(c, w)))
#define LLG_NV_MIN63(c) (((c) | (UINT64_C(0) - (uint64_t)((c) > 63u))) & 63u)
#define LLG_NV_ASHRV(a, c, w) (LLG_NV_ASR64(LLG_NV_SEXT(a, w), LLG_NV_MIN63(c)) & LLG_NV_MASK(w))

/* Conditional operator with a known selector; C evaluates one alternative. */
#define LLG_NV_MUX(s, a, b) ((s) ? (a) : (b))

/* Concatenation `{hi, lo}` with `lo` of `lo_w` bits, replication by the
 * literal multiplier `1 + 2^w + 2^2w + ...`, and the `w` bits from bit `low`
 * (inside the operand). */
#define LLG_NV_CONCAT(hi, lo, lo_w) (((hi) << (lo_w)) | (lo))
#define LLG_NV_REPEAT(a, k) ((a) * (k))
#define LLG_NV_PART(a, low, w) (((a) >> (low)) & LLG_NV_MASK(w))

#endif
