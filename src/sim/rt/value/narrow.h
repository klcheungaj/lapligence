#ifndef LLG_VALUE_NARROW_H
#define LLG_VALUE_NARROW_H
/* Native evaluation of narrow packed expressions.
 *
 * A tree of 1- to 64-bit operands is evaluated by the exact 4-state routines
 * (sv4_*), which define every operation, unless no operand has X or Z and the
 * descriptors match the planned shape; then the LLG_NV_* macros evaluate it as one
 * C expression. Each macro takes and yields a value's A-plane word, canonical for
 * its static width (zero above), as a `uint64_t` rvalue; widths, signs and constant
 * shifts are literals the compiler folds. The macros use each value argument once
 * (leaf arguments are storage reads or literals), so no helper frame grows with
 * the operations (tests/sim_stack_bounds.rs). Differential check:
 * tests/runtime_value_storage/narrow_differential_probe.c. Emitter:
 * emit_c/owned/narrow.rs. */

/* The test of a tree: true when a leaf has an X or Z bit or an operator is
 * undefined for the leaves' values, which is rare in a running design. */
#define LLG_NV_EXACT(condition) LLG_UNLIKELY(condition)

/* A leaf is a descriptor the emitter planned as `w` bits wide (1..64) with
 * sign `s`. The exact routines read a value's shape from its descriptor, and
 * a descriptor can differ from what the emitter recorded for it (a cell not
 * yet written keeps its default's sign, a select yields an unsigned value),
 * so the test of a tree compares both: `LLG_NV_B` is nonzero when the leaf
 * has an X or Z bit or is not of the planned shape, and only when it is zero
 * for every leaf does `LLG_NV_A` read the value word. */
#if LLG_SV4_USE_GMP
#define LLG_NV_A(p, w, s) ((p)->data.small.a)
#define LLG_NV_B(p, w, s)                                                                          \
    ((p)->data.small.b | (uint64_t)((p)->width ^ (uint32_t)(w)) |                                  \
     (uint64_t)(uint8_t)((p)->is_signed ^ (s)))
#else
#define LLG_NV_A(p, w, s) ((p)->bits[0])
static inline uint64_t llg_nv_leaf_b(const sv4_t* value, uint32_t width, int32_t is_signed) {
    if (value->width != width || (value->is_signed != 0) != (is_signed != 0))
        return 1;
    return value->x[0] | value->z[0];
}
#define LLG_NV_B(p, w, s) llg_nv_leaf_b((p), (w), (s))
#endif

/* Bits `low .. low + count - 1` (count 1..64, inside the value) of the A plane
 * of a known value of any width, and of its unknown plane; the latter is
 * nonzero as well when the value is not `width` bits wide. A select's result
 * does not depend on its base's sign. */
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
static inline uint64_t llg_nv_slice_b(const sv4_t* value, uint32_t width, uint32_t low,
                                      uint32_t count) {
    if (llg_sv4_width(*value) != width)
        return 1;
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
/* Nonzero when a value has an X or Z bit anywhere or is not `width` bits
 * wide: the test of a select whose low bit is known only at run time. */
static inline uint64_t llg_nv_any_b(const sv4_t* value, uint32_t width) {
    return (uint64_t)(llg_sv4_width(*value) != width || sv4_is_unknown(*value) != 0);
}
#define LLG_NV_SLICE_A(p, pw, low, count) llg_nv_slice_a((p), (uint32_t)(low), (count))
#define LLG_NV_SLICE_B(p, pw, low, count) llg_nv_slice_b((p), (pw), (uint32_t)(low), (count))

/* Store the known value `a` (canonical for `width`) with the given shape into
 * `dst`, an empty descriptor (SV4_EMPTY, destroyed or moved from) or one of
 * at most 64 bits; llg_nv_put_x stores X of `width` (1..64) bits. */
LLG_STRINGOP_OVERFLOW_BEGIN
static inline void llg_nv_put(sv4_t* dst, uint64_t a, uint32_t width, int8_t is_signed) {
#if LLG_SV4_USE_GMP
    llg_gmp_sv4_put(dst, a, 0, width, is_signed);
#else
    sv4_from_u64_to(dst, a, width, is_signed);
#endif
}
static inline void llg_nv_put_x(sv4_t* dst, uint32_t width, int8_t is_signed) {
#if LLG_SV4_USE_GMP
    uint64_t planes = UINT64_MAX >> (64u - width);
    llg_gmp_sv4_put(dst, planes, planes, width, is_signed);
#else
    sv4_x_to(dst, width, is_signed);
#endif
}
LLG_STRINGOP_OVERFLOW_END

/* Whether `a` and `b` have one width of at most 64 bits and the same bits, X
 * and Z included (sv4_same of narrow values of one width); 0 for wider
 * values, which the caller compares itself. Through pointers, so a caller in
 * generated code copies no descriptor; each word is read on its own
 * (llg_compiler.h, "Access widths"), whatever stores wrote it. */
static inline int32_t llg_nv_same(const sv4_t* a, const sv4_t* b) {
    if (a->width != b->width || a->width > 64)
        return 0;
#if LLG_SV4_USE_GMP
    uint64_t aa = a->data.small.a, ab = a->data.small.b, ba = b->data.small.a, bb = b->data.small.b;
    LLG_WORD_APART(aa);
    LLG_WORD_APART(ab);
    LLG_WORD_APART(ba);
    LLG_WORD_APART(bb);
    return aa == ba && ab == bb;
#else
    return a->bits[0] == b->bits[0] && a->x[0] == b->x[0] && a->z[0] == b->z[0];
#endif
}

/* Copy `source` into `dst`, both of at most 64 bits: the words, width and
 * sign, read and stored as llg_nv_same and llg_nv_put do. */
static inline void llg_nv_copy(sv4_t* dst, const sv4_t* source) {
#if LLG_SV4_USE_GMP
    llg_gmp_sv4_put_copy(dst, source);
#else
    sv4_copy(dst, source);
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
