#ifndef LLG_VALUE_NARROW_H
#define LLG_VALUE_NARROW_H
/* Native evaluation of narrow packed expressions.
 *
 * A tree of 1- to 64-bit operands is evaluated by the exact 4-state routines
 * (sv4_*), which define every operation, unless no operand has X or Z (and
 * every temporary has the planned shape); then the LLG_NV_* macros evaluate it as one
 * C expression; with X or Z, the LLG_NX_* forms below compute what the routines
 * would for a tree whose operators all have one. Each LLG_NV_* macro takes and
 * yields a value's A-plane word, canonical for its static width (zero above), as a
 * `uint64_t` rvalue; widths, signs and constant
 * shifts are literals the compiler folds. The macros use each value argument once
 * (leaf arguments are storage reads or literals; the exceptions say so), and on
 * the compact backend they hold no call and no branch: an unoptimized build gives
 * every value live across either a stack slot of its own at every site, so a
 * frame would grow with the operations (tests/sim_stack_bounds.rs). The test of a
 * tree ORs plain words; a test that calls is a disjunct of its own in the
 * emitted `if`. Differential check:
 * tests/runtime_value_storage/narrow_differential_probe.c. Emitter:
 * emit_c/owned/narrow.rs. */

/* The test of a tree: true when a leaf has an X or Z bit or an operator is
 * undefined for the leaves' values, which is rare in a running design. */
#define LLG_NV_EXACT(condition) LLG_UNLIKELY(condition)

/* A leaf is a descriptor the emitter planned as `w` bits wide (1..64) with
 * sign `s`. Storage, locals, formals and pooled constants keep the shape of
 * their type (class.h), so the test of a tree reads only a leaf's unknown
 * plane, `LLG_NV_B`, and `LLG_NV_A` its value word (both in class.h). A
 * temporary has the shape its exact routine gave it: its test is `LLG_NV_TB`,
 * nonzero as well when that shape is not the planned one. */

/* Bits `low .. low + count - 1` (count 1..64, inside the value) of the A plane
 * of a known value of `pw` bits, and of its unknown plane; the latter is
 * nonzero as well when the value is not `pw` bits wide. A select's result
 * does not depend on its base's sign. */
#if LLG_SV4_USE_GMP
/* The A slice without a call or a branch (an unoptimized build keeps the
 * values around either in stack slots of their own at every site): `pw` is a
 * literal, and the second word read is that of the slice's last bit, which a
 * slice within one word repeats into bits the mask drops. `low` is a literal
 * or a leaf's word (the emitter cuts a run-time index), named three times. */
#define LLG_NV_WORDS_SLICE(words, low, count)                                               \
    ((((words)[(low) / 64u] >> ((low) % 64u)) |                                             \
      ((words)[((low) + (count) - 1u) / 64u] << 1 << (63u - (low) % 64u))) &                \
     (UINT64_MAX >> (64u - (count))))
#define LLG_NV_SLICE_A(p, pw, low, count)                                                   \
    ((pw) > 64u ? LLG_NV_WORDS_SLICE((p)->data.wide.a, (uint32_t)(low), (uint32_t)(count))  \
                : (((p)->data.small.a >> (uint32_t)(low)) & (UINT64_MAX >> (64u - (count)))))
#else
static inline uint64_t llg_nv_slice_a(const sv4_t* value, uint32_t low, uint32_t count) {
    return llg_sv4_plane_slice(*value, low, count, LLG_SV4_BITS);
}
#define LLG_NV_SLICE_A(p, pw, low, count) llg_nv_slice_a((p), (uint32_t)(low), (count))
#endif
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
 * control flow; both operands are pure. A comparison is cast before `&` or
 * `|` (here and in LLG_NX_SAME): Clang takes two uncast ones that call for a
 * misspelt `&&` or `||` (-Wbitwise-instead-of-logical). */
#define LLG_NV_BOOL(a) ((uint64_t)((a) != 0))
#define LLG_NV_LNOT(a) ((uint64_t)((a) == 0))
#define LLG_NV_LAND(a, b) ((uint64_t)((a) != 0) & (uint64_t)((b) != 0))
#define LLG_NV_LOR(a, b) ((uint64_t)((a) != 0) | (uint64_t)((b) != 0))
#define LLG_NV_LIMPL(a, b) ((uint64_t)((a) == 0) | (uint64_t)((b) != 0))
#define LLG_NV_LEQV(a, b) ((uint64_t)(((a) != 0) == ((b) != 0)))
#define LLG_NV_RAND(a, w) ((uint64_t)((a) == LLG_NV_MASK(w)))
#define LLG_NV_RNAND(a, w) ((uint64_t)((a) != LLG_NV_MASK(w)))
#if defined(__GNUC__) || defined(__clang__)
/* Inline instructions, not a call (see LLG_NV_SLICE_A). */
#define LLG_NV_RXOR(a) ((uint64_t)__builtin_parityll(a))
#else
#define LLG_NV_RXOR(a) llg_nv_parity(a)
#endif
#define LLG_NV_RXNOR(a) (LLG_NV_RXOR(a) ^ UINT64_C(1))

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

/* Conditional operator with a known selector, without control flow (see
 * LLG_NV_SLICE_A): both alternatives are pure and evaluated, and the selector,
 * which holds no conditional (the emitter cuts one that does), is named
 * twice. */
#define LLG_NV_MUX(s, a, b)                                                                 \
    (((a) & (UINT64_C(0) - LLG_NV_BOOL(s))) | ((b) & (LLG_NV_BOOL(s) - UINT64_C(1))))

/* Concatenation `{hi, lo}` with `lo` of `lo_w` bits, replication by the
 * literal multiplier `1 + 2^w + 2^2w + ...`, and the `w` bits from bit `low`
 * (inside the operand). */
#define LLG_NV_CONCAT(hi, lo, lo_w) (((hi) << (lo_w)) | (lo))
#define LLG_NV_REPEAT(a, k) ((a) * (k))
#define LLG_NV_PART(a, low, w) (((a) >> (low)) & LLG_NV_MASK(w))



/* In-line exact forms (emit_c/owned/narrow/xforms.rs): the exact branch of a
 * tree, run when a leaf holds X or Z, on both planes of canonical operands of
 * the planned shapes (A and B words, B the unknown plane: X is A=1 B=1, Z is
 * A=0 B=1). Each form yields one word, the A or B word the compact backend's
 * routine gives for those operands (value_gmp/), which stays the definition.
 * Operands may be named several times: they are leaf reads, literals or the
 * scratch words each operator node writes, the second often from the first
 * (`r`, `x` below). No call and no branch, as above; the generated model
 * never selects a form on the legacy backend.
 *
 * Most forms read an operand's M word, the bits that may be 1 (1, X or Z),
 * and its K word, the bits known to be 1. An operand that holds no Z (a
 * literal, a two-state leaf or an operator's result; xforms.rs knows which)
 * has its A word as M word and the shorter LLG_NX_KNZ. */
#define LLG_NX_M(a, b) ((a) | (b))
#define LLG_NX_K(a, b) ((a) & ~(b))
#define LLG_NX_KNZ(a, b) ((a) ^ (b))
/* The unknown bits of either operand. */
#define LLG_NX_U(xb, yb) ((xb) | (yb))
#define LLG_NX_ANY(b) ((uint64_t)((b) != 0))
/* `r` where some bit of `b` is unknown, else 0. */
#define LLG_NX_AND_ANY(r, b) ((r) & LLG_NX_ANY(b))
/* Arithmetic: every bit is X when any operand bit is unknown; the A word is
 * the native result ORed with this B word. */
#define LLG_NX_ARITH_B(u, w) ((UINT64_C(0) - LLG_NX_ANY(u)) & LLG_NV_MASK(w))
#define LLG_NX_NOT_A(a, b, w) (((a) ^ LLG_NV_MASK(w)) | (b))
/* Truth of a value from its K and M words: true with a known 1 bit, false
 * when no bit may be 1, else unknown. */
#define LLG_NX_ONE(k) ((uint64_t)((k) != 0))
#define LLG_NX_ZERO(m) ((uint64_t)((m) == 0))
#define LLG_NX_UNKNOWN(k, m) ((uint64_t)((k) == 0) & (uint64_t)((m) != 0))
#define LLG_NX_TRUE(k) ((k) != 0)
/* Reductions of a `w`-bit operand: logical not is reduction nor, whose B
 * word is reduction or's. */
#define LLG_NX_LNOT_A(k) ((uint64_t)((k) == 0))
#define LLG_NX_LNOT_B(k, b) LLG_NX_AND_ANY(LLG_NX_LNOT_A(k), b)
#define LLG_NX_ROR_A(m) ((uint64_t)((m) != 0))
#define LLG_NX_RAND_A(m, w) ((uint64_t)((m) == LLG_NV_MASK(w)))
#define LLG_NX_RNAND_A(m, x, w) ((uint64_t)((m) != LLG_NV_MASK(w)) | (x))
/* Bitwise operators on operands extended to one width `w`: AND is 0 where
 * an operand is known 0, OR is 1 where one is known 1, and the other bits
 * where an operand may be 1 are X when one is unknown. */
#define LLG_NX_AND_B(r, xb, yb) ((r) & LLG_NX_U(xb, yb))
#define LLG_NX_OR_B(r, kx, ky) ((r) & ~((kx) | (ky)))
#define LLG_NX_XOR_A(xa, ya, x) (((xa) ^ (ya)) | (x))
#define LLG_NX_XNOR_A(xa, ya, x, w) (((xa) ^ (ya) ^ LLG_NV_MASK(w)) | (x))
/* Comparisons of operands extended to one width: equality is X unless a
 * known bit differs (`u` LLG_NX_U); case equality compares both planes; a
 * wildcard comparison ignores the right operand's unknown bits. */
#define LLG_NX_EQ_A(xa, ya, u) ((uint64_t)((((xa) ^ (ya)) & ~(u)) == 0))
#define LLG_NX_NE_A(xa, ya, u) ((uint64_t)((((xa) ^ (ya)) | (u)) != 0))
#define LLG_NX_SAME(xa, xb, ya, yb) ((uint64_t)((xa) == (ya)) & (uint64_t)((xb) == (yb)))
/* Case items of the selector's width (12.5.1): casez ignores the bits where
 * either operand holds Z, casex those where either holds X or Z. */
#define LLG_NX_CASEZ(xa, xb, ya, yb)                                                        \
    ((uint64_t)(((((xa) ^ (ya)) | ((xb) ^ (yb))) & ~((~(xa) & (xb)) | (~(ya) & (yb)))) == 0))
#define LLG_NX_CASEX(xa, xb, ya, yb) ((uint64_t)((((xa) ^ (ya)) & ~((xb) | (yb))) == 0))
#define LLG_NX_WEQ_B(r, xb, yb) LLG_NX_AND_ANY(r, (xb) & ~(yb))
#define LLG_NX_WNE_A(xa, xb, ya, yb) ((uint64_t)(((((xa) ^ (ya)) | (xb)) & ~(yb)) != 0))
/* Logical operators: three-valued on the operands' truth (K and M words). */
#define LLG_NX_LAND_A(mx, my) (LLG_NX_ROR_A(mx) & LLG_NX_ROR_A(my))
#define LLG_NX_LAND_B(r, kx, ky) ((r) & (LLG_NX_LNOT_A(kx) | LLG_NX_LNOT_A(ky)))
#define LLG_NX_LOR_A(mx, my) LLG_NX_ROR_A((mx) | (my))
#define LLG_NX_LOR_B(r, kx, ky) ((r) & LLG_NX_LNOT_A((kx) | (ky)))
#define LLG_NX_LIMPL_A(kx, my) (LLG_NX_LNOT_A(kx) | LLG_NX_ROR_A(my))
#define LLG_NX_LIMPL_B(r, mx, ky) ((r) & LLG_NX_ROR_A(mx) & LLG_NX_LNOT_A(ky))
#define LLG_NX_LEQV_B(kx, mx, ky, my) (LLG_NX_UNKNOWN(kx, mx) | LLG_NX_UNKNOWN(ky, my))
#define LLG_NX_LEQV_A(x, kx, ky) ((x) | (uint64_t)(LLG_NX_ONE(kx) == LLG_NX_ONE(ky)))
/* Selects at a run-time index (11.5.1): `v` the base's word shifted to the
 * selected bit and `ok` 1 when the index is known and inside the base, else
 * the bit is X. A window of `w` bits from bit `low` (a 64-bit two's
 * complement word) of a base of `bw` bits: `in` marks the result bits inside
 * the base when `any` (the index is valid and the window overlaps the base),
 * the others are X. Shifts stay below 64 whatever the index. */
#define LLG_NX_BIT(v, ok) (((v) & (ok)) | ((ok) ^ UINT64_C(1)))
#define LLG_NX_WINDOW_SHR(low) ((low) & (((low) >> 63) - UINT64_C(1)) & 63u)
#define LLG_NX_WINDOW_SHL(low) ((UINT64_C(0) - (low)) & (UINT64_C(0) - ((low) >> 63)) & 63u)
#define LLG_NX_MIN64(x) ((x) ^ (((x) ^ UINT64_C(64)) & (UINT64_C(0) - (uint64_t)((x) > 64u))))
#define LLG_NX_WINDOW_IN(low, any, bw, w)                                                   \
    (~((UINT64_C(1) << LLG_NX_WINDOW_SHL(low)) - UINT64_C(1)) &                             \
     (UINT64_MAX >> ((UINT64_C(64) - LLG_NX_MIN64((uint64_t)(bw) - (low))) & 63u)) &        \
     LLG_NV_MASK(w) & (UINT64_C(0) - (any)))
#define LLG_NX_WINDOW(v, low, in, w)                                                        \
    (((((v) >> LLG_NX_WINDOW_SHR(low)) << LLG_NX_WINDOW_SHL(low)) & (in)) |                 \
     (LLG_NV_MASK(w) & ~(in)))
/* Conditional operator: `s1` all ones when the selector is true (from its K
 * word), `sx` when it is unknown (from `s1` and its M word); an unknown one
 * merges the alternatives, equal known bits kept. */
#define LLG_NX_SEL1(k) (UINT64_C(0) - LLG_NX_ONE(k))
#define LLG_NX_SELX(s1, m) (~(s1) & (UINT64_C(0) - LLG_NX_ROR_A(m)))
#define LLG_NX_MUX_U(aa, ab, ba, bb) (((aa) ^ (ba)) | (ab) | (bb))
#define LLG_NX_MUX_A(s1, sx, aa, ab, ba, bb)                                                \
    (((ba) ^ (((aa) ^ (ba)) & (s1))) | (LLG_NX_MUX_U(aa, ab, ba, bb) & (sx)))
#define LLG_NX_MUX_B(s1, sx, aa, ab, ba, bb)                                                \
    (((bb) ^ (((ab) ^ (bb)) & (s1))) | (LLG_NX_MUX_U(aa, ab, ba, bb) & (sx)))

#endif
