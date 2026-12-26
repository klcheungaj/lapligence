#ifndef LLG_VALUE_CLASS_H
#define LLG_VALUE_CLASS_H
/* Value classes: the representation a packed value takes from two static
 * facts of its type, its width and whether it is four-state. The emitter's
 * `ValueClass::of` (emit_c/owned/value_class.rs) is the single source of that
 * mapping; this header holds the C side: the class types, canonical masks and
 * the kernels between class values and descriptors. Layouts and the phases
 * that adopt them: values.md, "Value classes".
 *
 * A narrow value (1 to 64 bits) is two words, the A and B planes of the
 * compact encoding (0 = (0,0), 1 = (1,0), X = (1,1), Z = (0,1)), canonical
 * for its static width: zero above it. A two-state value has B = 0. Width and
 * sign are facts of the site that names the value, never stored with it.
 * Generated code hands a narrow result to its consumer as these two words in
 * registers (`_v` entries of llg_rt.h) instead of through a descriptor.
 *
 * Storage keeps descriptors while it waits for its own class (values.md):
 * the defaults give each storage descriptor the shape of its type, and every
 * writer keeps it, so the words of storage are read and written without a
 * shape test. LLG_CO_DEBUG builds check the shape at every such access
 * (llg_nv_shaped). */

#include "words.h"

/* The narrow classes. `l1` holds both planes in one byte, A | B << 1. */
typedef uint8_t llg_b1_t;
typedef uint8_t llg_l1_t;
typedef uint8_t llg_b8_t;
typedef uint16_t llg_b16_t;
typedef uint32_t llg_b32_t;
typedef uint64_t llg_b64_t;
typedef struct {
    uint8_t a, b;
} llg_l8_t;
typedef struct {
    uint16_t a, b;
} llg_l16_t;
typedef struct {
    uint32_t a, b;
} llg_l32_t;
typedef struct {
    uint64_t a, b;
} llg_l64_t;

/* Widest value of a wide class; wider values keep the descriptor (`g`).
 * `bw` holds the A plane in `n` words; `lw` keeps B out of line, allocated
 * only while the value has an X or Z bit, as the compact descriptor does. */
#define LLG_CLASS_WIDE_MAX_BITS 4096u
#define LLG_CLASS_BW_T(n)                                                                          \
    struct {                                                                                       \
        uint64_t a[(n)];                                                                           \
    }
#define LLG_CLASS_LW_T(n)                                                                          \
    struct {                                                                                       \
        uint64_t* b;                                                                               \
        uint64_t a[(n)];                                                                           \
    }

/* The canonical mask of a narrow width `w` (1..64): the bits a word holds. */
#define LLG_CLASS_MASK(w) (UINT64_MAX >> (64u - (w)))
/* An `l1` byte from its planes, and back. */
#define LLG_L1_CODE(a, b) ((uint8_t)(((a) & 1u) | ((b) & 1u) << 1))
#define LLG_L1_A(code) ((uint64_t)((code) & 1u))
#define LLG_L1_B(code) ((uint64_t)((code) >> 1 & 1u))

/* LLG_CO_DEBUG: stop when a descriptor read or written as `w` bits with sign
 * `s` has another shape; the static shape is what the word accesses below
 * rest on. */
#ifdef LLG_CO_DEBUG
#include <stdlib.h>
static inline const sv4_t* llg_nv_shaped(const sv4_t* value, uint32_t w, int32_t s) {
    if (llg_sv4_width(*value) != w || (llg_sv4_signed(*value) != 0) != (s != 0)) {
        llg_msg(LLG_MSG_INTERNAL, NULL,
                "narrow value of %" PRIu32 " bits (signed %" PRId32 ") has the shape %" PRIu32
                " bits (signed %" PRId32 ")",
                w, (int32_t)(s != 0), llg_sv4_width(*value),
                (int32_t)(llg_sv4_signed(*value) != 0));
        abort();
    }
    return value;
}
#define LLG_NV_SHAPED(p, w, s) llg_nv_shaped((p), (uint32_t)(w), (int32_t)(s))
/* A store of `value` into `target`, which has the shape of its type once
 * the model's defaults ran (width nonzero), keeps that shape. */
static inline void llg_nv_keeps_shape(const sv4_t* target, const sv4_t* value) {
    if (llg_sv4_width(*target))
        (void)llg_nv_shaped(value, llg_sv4_width(*target), llg_sv4_signed(*target));
}
#define LLG_NV_KEEPS_SHAPE(target, value) llg_nv_keeps_shape((target), (value))
#else
#define LLG_NV_SHAPED(p, w, s) (p)
#define LLG_NV_KEEPS_SHAPE(target, value) ((void)0)
#endif

/* The A and B words of a descriptor of `w` bits (1..64) with sign `s`. */
#if LLG_SV4_USE_GMP
#define LLG_NV_A(p, w, s) (LLG_NV_SHAPED((p), (w), (s))->data.small.a)
#define LLG_NV_B(p, w, s) (LLG_NV_SHAPED((p), (w), (s))->data.small.b)
#else
static inline uint64_t llg_nv_planes_a(const sv4_t* value) { return value->bits[0] | value->x[0]; }
static inline uint64_t llg_nv_planes_b(const sv4_t* value) { return value->x[0] | value->z[0]; }
#define LLG_NV_A(p, w, s) llg_nv_planes_a(LLG_NV_SHAPED((p), (w), (s)))
#define LLG_NV_B(p, w, s) llg_nv_planes_b(LLG_NV_SHAPED((p), (w), (s)))
#endif

/* The B word of a value an exact routine wrote into a temporary, or nonzero
 * when the temporary does not have the planned shape: a temporary's shape is
 * the routine's, which only the routines define. */
#if LLG_SV4_USE_GMP
/* Without a call or a branch, as LLG_WV_TU: the test of a tree ORs it with
 * other leaves' words, and an unoptimized build keeps a partial OR live across
 * either in a stack slot of its own at every site. A temporary of another
 * width may hold a wide value, whose B pointer this reads instead; the shape
 * terms make the test nonzero then. */
#define LLG_NV_TB(p, w, s)                                                                  \
    ((p)->data.small.b | (uint64_t)((p)->width != (uint32_t)(w)) |                          \
     (uint64_t)(((p)->is_signed != 0) != ((s) != 0)))
#else
static inline uint64_t llg_nv_temporary_b(const sv4_t* value, uint32_t w, int32_t s) {
    if (llg_sv4_width(*value) != w || (llg_sv4_signed(*value) != 0) != (s != 0))
        return 1;
    return value->x[0] | value->z[0];
}
#define LLG_NV_TB(p, w, s) llg_nv_temporary_b((p), (uint32_t)(w), (int32_t)(s))
#endif

/* Store the narrow value (`a`, `b`) as `w` bits with sign `s` into `dst`, an
 * empty descriptor (SV4_EMPTY, destroyed or moved from) or one of at most 64
 * bits. */
LLG_STRINGOP_OVERFLOW_BEGIN
static inline void llg_nv_put4(sv4_t* dst, uint64_t a, uint64_t b, uint32_t w, int8_t s) {
#if LLG_SV4_USE_GMP
    llg_gmp_sv4_put(dst, a, b, w, s);
#else
    sv4_replace(dst, sv4_from_masks(a & ~b, a & b, ~a & b, w, s));
#endif
}
/* Store the words (`a`, `b`) into `dst`, which has the static shape of the
 * value (`w` bits, sign `s`), keeping that shape: one store of the words. */
static inline void llg_nv_store_words(sv4_t* dst, uint64_t a, uint64_t b, uint32_t w, int8_t s) {
#if LLG_SV4_USE_GMP
    (void)LLG_NV_SHAPED(dst, w, s);
    (void)w;
    (void)s;
    LLG_STORE_WORDS((uint8_t*)dst + offsetof(sv4_t, data), a, b);
#else
    llg_nv_put4(dst, a, b, w, s);
#endif
}
LLG_STRINGOP_OVERFLOW_END
/* A descriptor of the narrow value (`a`, `b`), `w` bits with sign `s`, for a
 * routine that takes one; llg_nv_descriptor_end releases it (the compact
 * descriptor of a narrow value owns nothing). */
static inline sv4_t llg_nv_descriptor(uint64_t a, uint64_t b, uint32_t w, int8_t s) {
    sv4_t value = SV4_EMPTY;
    llg_nv_put4(&value, a, b, w, s);
    return value;
}
static inline void llg_nv_descriptor_end(sv4_t* value) {
#if LLG_SV4_USE_GMP
    (void)value;
#else
    sv4_destroy(value);
#endif
}

/* Whether the narrow value (`a`, `b`) of `w` bits with sign `s` is a known
 * index that fits int64_t, and that index (sv4_to_index_i64 of the value). */
static inline int32_t llg_nv_index_i64(uint64_t a, uint64_t b, uint32_t w, int32_t s,
                                       int64_t* out) {
    if (b || (!s && w == 64u && (a >> 63) != 0))
        return 0;
    *out = s && ((a >> (w - 1u)) & 1u) ? (int64_t)(a | ~LLG_CLASS_MASK(w)) : (int64_t)a;
    return 1;
}
/* The index sv4_to_index takes from (`a`, `b`): UINT64_MAX when unknown or
 * negative. */
static inline uint64_t llg_nv_index(uint64_t a, uint64_t b, uint32_t w, int32_t s) {
    return b || (s && ((a >> (w - 1u)) & 1u)) ? UINT64_MAX : a;
}

/* The low bit a select stores from (the `low` of llg_ba_bits_v and
 * llg_net_store_bits_v), INT64_MIN for none: of a bit select at `index`
 * (llg_nv_index, so UINT64_MAX selects none), and of an indexed part whose
 * index (llg_nv_index_i64) is `index` when `known`, `back` bits below it
 * (`-:` selects `width - 1` below). An index below INT64_MIN + `back` is
 * negative, so its part, `back` + 1 bits wide at most, selects no bit. */
static inline int64_t llg_nv_bit_low(uint64_t index) {
    return index > (uint64_t)INT64_MAX ? INT64_MIN : (int64_t)index;
}
static inline int64_t llg_nv_part_low(int32_t known, int64_t index, uint32_t back) {
    return known && index >= INT64_MIN + (int64_t)back ? index - (int64_t)back : INT64_MIN;
}
/* The bits of a store of `*count` (1 to 64) bits from bit `low` that lie
 * inside a value of `width` bits (IEEE 1800-2009 11.5.1: bits outside are
 * not written): their low bit in `*lsb`, their count, and the words `*a`,
 * `*b` moved to them and masked. Returns 0 when no bit lies inside. */
static inline int32_t llg_nv_window(uint32_t width, int64_t low, uint32_t* count, uint64_t* a,
                                    uint64_t* b, uint32_t* lsb) {
    if (low >= (int64_t)width || low <= -(int64_t)*count)
        return 0;
    if (low < 0) {
        uint32_t cut = (uint32_t)-low;
        *a >>= cut;
        *b >>= cut;
        *count -= cut;
        low = 0;
    }
    *lsb = (uint32_t)low;
    if (*count > width - *lsb)
        *count = width - *lsb;
    *a &= LLG_CW_MASK(*count);
    *b &= LLG_CW_MASK(*count);
    return 1;
}

/* A wide descriptor of `w` bits (65 to LLG_CLASS_WIDE_MAX_BITS) with sign
 * `s`, read in place as narrow descriptors are: LLG_WV_A is its A plane,
 * which is its value while LLG_WV_U is zero (no X or Z bit); LLG_WV_TU is the
 * test of a temporary, nonzero also when its shape is not the planned one. */
#if LLG_SV4_USE_GMP
#define LLG_WV_A(p, w, s) ((const uint64_t*)LLG_NV_SHAPED((p), (w), (s))->data.wide.a)
#define LLG_WV_U(p, w, s) ((uint64_t)(uintptr_t)LLG_NV_SHAPED((p), (w), (s))->data.wide.b)
#else
static inline uint64_t llg_wv_planes_unknown(const sv4_t* value) {
    uint64_t unknown = 0;
    for (size_t i = 0; i < LLG_CW_WORDS(value->width); ++i)
        unknown |= value->x[i] | value->z[i];
    return unknown;
}
#define LLG_WV_A(p, w, s) ((const uint64_t*)LLG_NV_SHAPED((p), (w), (s))->bits)
#define LLG_WV_U(p, w, s) llg_wv_planes_unknown(LLG_NV_SHAPED((p), (w), (s)))
#endif
#if LLG_SV4_USE_GMP
/* Without a call or a branch: an unoptimized build gives a value live across
 * either a stack slot of its own at every site. A temporary of another shape
 * may hold a narrow value, whose B word the wide read sees instead; the shape
 * terms make the test nonzero then. */
#define LLG_WV_TU(p, w, s)                                                                  \
    ((uint64_t)(uintptr_t)(p)->data.wide.b | (uint64_t)((p)->width != (uint32_t)(w)) |      \
     (uint64_t)(((p)->is_signed != 0) != ((s) != 0)))
#else
static inline uint64_t llg_wv_temporary_u(const sv4_t* value, uint32_t w, int32_t s) {
    if (llg_sv4_width(*value) != w || (llg_sv4_signed(*value) != 0) != (s != 0))
        return 1;
    return LLG_WV_U(value, w, s);
}
#define LLG_WV_TU(p, w, s) llg_wv_temporary_u((p), (uint32_t)(w), (int32_t)(s))
#endif

/* A descriptor of the wide value whose planes are `a` and `b` (NULL: no X
 * or Z bit), `w` bits with sign `s`, that borrows them, as a by-value
 * operand does; llg_wv_descriptor is that of a known value. The plane
 * accessors read a descriptor's planes in place: B is NULL for a wide value
 * without X or Z, and a narrow value's B word is read through its pointer. */
#if LLG_SV4_USE_GMP
static inline sv4_t llg_wv_descriptor_planes(const uint64_t* a, const uint64_t* b, uint32_t w,
                                             int8_t s) {
    sv4_t value = SV4_EMPTY;
    value.data.wide.a = (uint64_t*)(uintptr_t)a;
    value.data.wide.b = (uint64_t*)(uintptr_t)b;
    value.width = w;
    value.is_signed = s != 0;
    return value;
}
static inline sv4_t llg_wv_descriptor(const uint64_t* a, uint32_t w, int8_t s) {
    return llg_wv_descriptor_planes(a, NULL, w, s);
}
static inline const uint64_t* llg_wv_plane_a(const sv4_t* value) {
    return value->width <= 64u ? &value->data.small.a : value->data.wide.a;
}
static inline const uint64_t* llg_wv_plane_b(const sv4_t* value) {
    return value->width <= 64u ? &value->data.small.b : value->data.wide.b;
}
#endif

/* Bits [low, low + count) of `value`, a range of 1 to 64 bits inside its
 * width: their A and B words, read in place, and their store from words.
 * llg_nv_range_put stores in place where no B plane appears or goes (a value
 * of at most 64 bits, or known bits into a wide value without X or Z) and
 * otherwise returns 0 and stores nothing: the caller then stores the bits
 * with llg_sv4_range_copy, which adds or drops the plane. */
#if LLG_SV4_USE_GMP
static inline uint64_t llg_nv_range_a(const sv4_t* value, uint32_t low, uint32_t count) {
    return llg_cw_bits(llg_wv_plane_a(value), low, count);
}
static inline uint64_t llg_nv_range_b(const sv4_t* value, uint32_t low, uint32_t count) {
    const uint64_t* b = llg_wv_plane_b(value);
    return b ? llg_cw_bits(b, low, count) : 0;
}
static inline int32_t llg_nv_range_put(sv4_t* value, uint32_t low, uint32_t count, uint64_t a,
                                       uint64_t b) {
    if (value->width <= 64u) {
        llg_cw_set_bits(&value->data.small.a, low, count, a);
        llg_cw_set_bits(&value->data.small.b, low, count, b);
        return 1;
    }
    if (value->data.wide.b || b)
        return 0;
    llg_cw_set_bits(value->data.wide.a, low, count, a);
    return 1;
}
#else
static inline uint64_t llg_nv_range_a(const sv4_t* value, uint32_t low, uint32_t count) {
    return llg_sv4_plane_slice(*value, low, count, LLG_SV4_BITS) |
           llg_sv4_plane_slice(*value, low, count, LLG_SV4_X);
}
static inline uint64_t llg_nv_range_b(const sv4_t* value, uint32_t low, uint32_t count) {
    return llg_sv4_plane_slice(*value, low, count, LLG_SV4_X) |
           llg_sv4_plane_slice(*value, low, count, LLG_SV4_Z);
}
static inline int32_t llg_nv_range_put(sv4_t* value, uint32_t low, uint32_t count, uint64_t a,
                                       uint64_t b) {
    (void)value;
    (void)low;
    (void)count;
    (void)a;
    (void)b;
    return 0;
}
#endif

/* Bind `view`, a descriptor the emitter declares, to the known wide value
 * whose A plane is `a` for a store that reads a descriptor: on the compact
 * backend it borrows `a`; the legacy one copies it into `slot`, a temporary
 * the emitter destroys after the store, and borrows that. A function, not an
 * expression: the descriptor it builds is a temporary of its own frame, where
 * an unoptimized build would give each site's its own slot in the caller. */
static inline void llg_wv_bind(sv4_t* view, sv4_t* slot, const uint64_t* a, uint32_t w,
                               int8_t s) {
#if LLG_SV4_USE_GMP
    (void)slot;
    *view = llg_wv_descriptor(a, w, s);
#else
    sv4_replace(slot, sv4_from_limbs(a, NULL, NULL, w, s));
    *view = *slot;
#endif
}
#define LLG_WV_BIND(view, slot, a, w, s) llg_wv_bind((view), (slot), (a), (uint32_t)(w), (int8_t)(s))

/* Scratch words of the known branch of a wide tree (emit_c/owned/wide.rs):
 * each operator writes its result into its own words of one tree's at most
 * LLG_CLASS_TREE_WORDS, and the tree's consumer reads them before it runs
 * anything else, so no two trees ever use them at once. */
#define LLG_CLASS_TREE_WORDS 256u
extern uint64_t llg_class_words[LLG_CLASS_TREE_WORDS];
/* The descriptor a whole store reads a wide tree's value through, bound
 * by LLG_WV_BIND or to the exact result, under the same rule. */
extern sv4_t llg_class_view;

#if LLG_SV4_USE_GMP
/* The words a snapshot of `value` takes (llg_wv_snapshot): none for a value
 * of at most 64 bits, which lives in its descriptor. */
static inline size_t llg_wv_snapshot_words(const sv4_t* value) {
    uint32_t width = llg_sv4_width(*value);
    if (width <= 64u)
        return 0;
    return LLG_CW_WORDS(width) * (value->data.wide.b ? 2u : 1u);
}
/* `*out` becomes a descriptor of `value` that borrows `words` for the planes
 * of a value wider than 64 bits (as a by-value operand borrows); returns the
 * words it took. `out` may be `value`. */
static inline size_t llg_wv_snapshot(sv4_t* out, const sv4_t* value, uint64_t* words) {
    *out = *value;
    uint32_t width = llg_sv4_width(*value);
    if (width <= 64u)
        return 0;
    size_t n = LLG_CW_WORDS(width);
    llg_cw_copy(words, value->data.wide.a, n);
    out->data.wide.a = words;
    if (!value->data.wide.b)
        return n;
    llg_cw_copy(words + n, value->data.wide.b, n);
    out->data.wide.b = words + n;
    return 2 * n;
}
#endif

#endif
