// llg_rt_selftest.c — self-tests for the llg runtime: sv4 value semantics
// (vectors mirrored from src/core/elab.rs unit tests) plus scheduler behavior
// (delay ordering, NBA visibility, ping-pong via signal events).
//
// Build: gcc -std=c11 -O2 llg_rt_selftest.c llg_rt.c llg_co.c -o selftest

#include "llg_rt.h"
#include "selftest_co.h"

#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef LLG_SELFTEST_TRACK_STORAGE
// Counters of the tracking allocator that storage test builds link. Declared
// at file scope: MSVC /W4 rejects block-scope function declarations (C4210).
size_t value_test_live(void);
size_t value_test_bytes(void);
#endif

static int32_t failures = 0;

static llg_event_object_t lifecycle_event_object;
static llg_event_t lifecycle_event = { &lifecycle_event_object };
static int32_t lifecycle_triggered_inside_run;

static int32_t deferred_termination_seen;

// Self-test results use the model's message layout with id SIM-032: a failed
// check is an ERROR on stderr located at its selftest line, a pass an INFO on
// stdout, so the streams keep what they carried before.
LLG_MSG_PRINTF(4, 5)
static void selftest_report(FILE* stream, int32_t severity, int32_t line, const char* fmt, ...) {
    char location[64];
    llg_report_t text;
    llg_report_t out;
    va_list args;
    if (line > 0) snprintf(location, sizeof location, "llg_rt_selftest.c:%" PRId32, line);
    llg_report_init(&text);
    llg_report_init(&out);
    va_start(args, fmt);
    llg_report_vprintf(&text, fmt, args);
    va_end(args);
    llg_msg_append(&out, LLG_MSG_SELFTEST, severity, line > 0 ? location : NULL, NULL, NULL,
                   text.data, text.len, NULL);
    llg_report_free(&text);
    llg_report_emit(&out, stream);
}

#define CHECK(cond)                                                              \
    do {                                                                         \
        if (!(cond)) {                                                           \
            selftest_report(stderr, LLG_SEVERITY_ERROR, __LINE__, "check failed: %s", \
                            #cond);                                              \
            failures++;                                                          \
        }                                                                        \
    } while (0)

// sv4 helpers mirroring the elab.rs test helpers.
static sv4_t b4(const char* s) { // MSB-first bit string with 0/1/x/z
    int32_t n = (int32_t)strlen(s);
    sv4_t v = sv4_zero((uint32_t)n, 0);
    for (int32_t i = 0; i < n; i++) {
        int32_t lsb = n - 1 - i;
        char c = s[i];
        llg_sv4_set_state(&v, (uint64_t)lsb,
                          c == 'x' ? 2u : c == 'z' ? 3u : c == '1' ? 1u : 0u);
    }
    return v;
}

static uint64_t u(sv4_t v) { return sv4_to_u64(v); }
static int32_t isx(sv4_t v) { return sv4_is_unknown(v); }
static double real_from_bits(uint64_t bits) {
    double value;
    memcpy(&value, &bits, sizeof(value));
    return value;
}

// Wide-value helpers: build from raw limbs (LSB-first).
static sv4_t w128(uint64_t lo, uint64_t hi) {
    uint64_t b[2] = { lo, hi }, x[2] = { 0, 0 }, z[2] = { 0, 0 };
    return sv4_from_limbs(b, x, z, 128, 0);
}

static int32_t w_same(sv4_t a, uint64_t lo, uint64_t hi) {
    return llg_sv4_width(a) == 128 && !sv4_is_unknown(a) && llg_sv4_word(a, 0, LLG_SV4_BITS) == lo &&
           llg_sv4_word(a, 1, LLG_SV4_BITS) == hi;
}

// Test-only expression owners keep the original nested value vectors readable.
// The returned descriptor is a BORROW: only this list destroys it. Mutable
// scheduler targets are never registered here. Each test drains the list,
// including after coroutine termination; generated code must use value scopes.
typedef struct test_temp_owner {
    sv4_t value;
    struct test_temp_owner* next;
} test_temp_owner_t;
static test_temp_owner_t* test_temporaries;

static const sv4_t* test_temp_at(sv4_t owned) {
    test_temp_owner_t* node = (test_temp_owner_t*)malloc(sizeof(*node));
    if (!node) {
        sv4_destroy(&owned);
        selftest_report(stderr, LLG_SEVERITY_ERROR, __LINE__,
                        "selftest temporary allocation failed");
        exit(2);
    }
    node->value = (sv4_t)SV4_EMPTY;
    sv4_move(&node->value, &owned);
    node->next = test_temporaries;
    test_temporaries = node;
    return &node->value; // borrowed until test_clear_temporaries()
}

static sv4_t test_temp(sv4_t owned) {
    return *test_temp_at(owned);
}

static void test_clear_temporaries(void) {
    while (test_temporaries) {
        test_temp_owner_t* node = test_temporaries;
        test_temporaries = node->next;
        sv4_destroy(&node->value);
        free(node);
    }
}

static void test_sv4_ops(void) {
    CHECK(sv4_fits_i64(test_temp(b4("0"))));
    CHECK(sv4_fits_i64(test_temp(b4("1111"))));
    CHECK(!sv4_fits_i64(test_temp(b4("x"))));
    CHECK(!sv4_fits_i64(test_temp(sv4_from_limbs(
        (uint64_t[]){1, 1}, NULL, NULL, 128, 0))));
    CHECK(sv4_fits_i64(test_temp(sv4_from_limbs(
        (uint64_t[]){UINT64_MAX, UINT64_MAX}, NULL, NULL, 128, 1))));
    // Packed/real conversions: all limbs participate, signed values keep
    // two's complement semantics, and real-to-integer rounds to nearest.
    CHECK(sv4_to_real(test_temp(w128(0, 1))) == 18446744073709551616.0);
    CHECK(sv4_to_real(test_temp(b4("1x01"))) == 9.0);
    {
        sv4_t minus_one = test_temp(w128(UINT64_MAX, UINT64_MAX));
        llg_sv4_set_signed(&minus_one, 1);
        CHECK(sv4_to_real(minus_one) == -1.0);
    }
    CHECK(sv4_to_i64(test_temp(sv4_from_real(2.5, 32, 1))) == 3);
    CHECK(sv4_to_i64(test_temp(sv4_from_real(-2.5, 32, 1))) == -3);
    CHECK(sv4_to_u64(test_temp(sv4_from_real(2.49, 32, 0))) == 2);
    CHECK(sv4_to_u64(test_temp(sv4_from_real(-2.5, 8, 0))) == 253);
    CHECK(sv4_to_i64(test_temp(sv4_from_real(130.0, 8, 1))) == -126);
    CHECK(!llg_real_to_bool(0.0));
    CHECK(llg_real_to_bool(INFINITY));
    CHECK(llg_real_to_bool(NAN));
    // add: carry drop, unsigned
    CHECK(sv4_same(test_temp(sv4_add(test_temp(b4("1001")), test_temp(b4("0001")))), test_temp(b4("1010"))));
    // add: x propagation
    CHECK(isx(test_temp(sv4_add(test_temp(b4("10x1")), test_temp(b4("0001"))))));
    CHECK(sv4_same(test_temp(sv4_add(test_temp(b4("10x1")), test_temp(b4("0001")))), test_temp(SV4_X(4))));
    // signed add: 4'b1111 + 4'b0001 = 4'b0000
    {
        sv4_t a = test_temp(b4("1111"));
        llg_sv4_set_signed(&a, 1);
        sv4_t b = test_temp(b4("0001"));
        llg_sv4_set_signed(&b, 1);
        sv4_t r = test_temp(sv4_add(a, b));
        CHECK(sv4_same(r, test_temp(b4("0000"))));
        CHECK(llg_sv4_signed(r) == 1);
    }
    // sub
    CHECK(sv4_same(test_temp(sv4_sub(test_temp(b4("1010")), test_temp(b4("0011")))), test_temp(b4("0111"))));
    // mul truncated to max operand width
    CHECK(sv4_same(test_temp(sv4_mul(test_temp(b4("0110")), test_temp(b4("0011")))), test_temp(b4("0010"))));
    // div / rem
    CHECK(u(test_temp(sv4_div(test_temp(b4("00001010")), test_temp(b4("00000011"))))) == 3);
    CHECK(u(test_temp(sv4_mod(test_temp(b4("00001010")), test_temp(b4("00000011"))))) == 1);
    CHECK(u(test_temp(sv4_div(test_temp(SV4_C(10, 32)), test_temp(SV4_C(3, 32))))) == 3);
    CHECK(u(test_temp(sv4_mod(test_temp(SV4_C(10, 32)), test_temp(SV4_C(3, 32))))) == 1);
    // Signedness and common-width coercion apply to all binary arithmetic.
    {
        sv4_t signed_narrow = test_temp(b4("1111")); // -1 in four bits
        llg_sv4_set_signed(&signed_narrow, 1);
        sv4_t signed_wide = test_temp(SV4_S(1, 8));
        CHECK(sv4_same(test_temp(sv4_add(signed_narrow, signed_wide)), test_temp(SV4_C(0, 8))));
        CHECK(sv4_same(test_temp(sv4_sub(signed_narrow, signed_wide)), test_temp(SV4_S(0xfe, 8))));
        CHECK(sv4_same(test_temp(sv4_mul(signed_narrow, signed_wide)), test_temp(SV4_S(0xff, 8))));
        CHECK(llg_sv4_signed(test_temp(sv4_add(signed_narrow, signed_wide))) == 1);
        CHECK(llg_sv4_signed(test_temp(sv4_sub(signed_narrow, signed_wide))) == 1);
        CHECK(llg_sv4_signed(test_temp(sv4_mul(signed_narrow, signed_wide))) == 1);
        CHECK(sv4_to_i64(test_temp(sv4_div(signed_narrow, signed_wide))) == -1);
        CHECK(sv4_to_i64(test_temp(sv4_mod(signed_narrow, signed_wide))) == 0);
        CHECK(llg_sv4_signed(test_temp(sv4_div(signed_narrow, signed_wide))) == 1);

        sv4_t unsigned_wide = test_temp(SV4_C(1, 8));
        CHECK(sv4_same(test_temp(sv4_add(signed_narrow, unsigned_wide)), test_temp(SV4_C(16, 8))));
        CHECK(sv4_same(test_temp(sv4_sub(signed_narrow, unsigned_wide)), test_temp(SV4_C(14, 8))));
        CHECK(sv4_same(test_temp(sv4_mul(signed_narrow, unsigned_wide)), test_temp(SV4_C(15, 8))));
        CHECK(llg_sv4_signed(test_temp(sv4_add(signed_narrow, unsigned_wide))) == 0);
        CHECK(llg_sv4_signed(test_temp(sv4_sub(signed_narrow, unsigned_wide))) == 0);
        CHECK(llg_sv4_signed(test_temp(sv4_mul(signed_narrow, unsigned_wide))) == 0);
        CHECK(sv4_to_u64(test_temp(sv4_div(signed_narrow, unsigned_wide))) == 15);
        CHECK(sv4_to_u64(test_temp(sv4_mod(signed_narrow, unsigned_wide))) == 0);
        CHECK(llg_sv4_signed(test_temp(sv4_div(signed_narrow, unsigned_wide))) == 0);
    }
    // Mixed signed/unsigned -7 / 2 is unsigned (32'hffff_fff9 / 2).
    CHECK(sv4_to_u64(test_temp(sv4_div(test_temp(SV4_S((uint64_t)(int64_t)-7, 32)), test_temp(SV4_C(2, 32))))) ==
          2147483644ULL);
    CHECK(sv4_to_u64(test_temp(sv4_mod(test_temp(SV4_S((uint64_t)(int64_t)-7, 32)), test_temp(SV4_C(2, 32))))) == 1);
    CHECK(llg_sv4_signed(test_temp(sv4_div(test_temp(SV4_S((uint64_t)(int64_t)-7, 32)), test_temp(SV4_C(2, 32))))) == 0);
    // Avoid the host C overflow for the fixed-width INT64_MIN / -1 result.
    {
        sv4_t min = test_temp(SV4_S(1ULL << 63, 64));
        sv4_t neg_one = test_temp(SV4_S(UINT64_MAX, 64));
        CHECK(sv4_same(test_temp(sv4_div(min, neg_one)), min));
        CHECK(sv4_same(test_temp(sv4_mod(min, neg_one)), test_temp(SV4_S(0, 64))));
    }
    // div by zero -> X
    CHECK(isx(test_temp(sv4_div(test_temp(SV4_C(10, 32)), test_temp(SV4_C(0, 32))))));
    // shifts
    CHECK(sv4_same(test_temp(sv4_shl(test_temp(b4("0001")), test_temp(SV4_C(2, 8)))), test_temp(b4("0100"))));
    CHECK(sv4_same(test_temp(sv4_shr(test_temp(b4("1000")), test_temp(SV4_C(1, 8)))), test_temp(b4("0100"))));
    CHECK(sv4_same(test_temp(sv4_ashl(test_temp(b4("0001")), test_temp(SV4_C(2, 8)))), test_temp(b4("0100"))));
    CHECK(sv4_same(test_temp(sv4_shl(test_temp(b4("0001")), test_temp(SV4_C(4, 8)))), test_temp(b4("0000"))));
    // Known X/Z bits on the LHS move positionally; only an unknown shift
    // amount makes the entire result X.
    CHECK(sv4_same(test_temp(sv4_shl(test_temp(b4("10z1")), test_temp(SV4_C(1, 4)))), test_temp(b4("0z10"))));
    CHECK(sv4_same(test_temp(sv4_shr(test_temp(b4("10z1")), test_temp(SV4_C(1, 4)))), test_temp(b4("010z"))));
    CHECK(sv4_same(test_temp(sv4_shr(test_temp(b4("x001")), test_temp(SV4_C(1, 4)))), test_temp(b4("0x00"))));
    CHECK(sv4_same(test_temp(sv4_shl(test_temp(b4("0001")), test_temp(b4("0x01")))), test_temp(SV4_X(4))));
    {
        sv4_t a = test_temp(b4("10000000"));
        llg_sv4_set_signed(&a, 1);
        CHECK(sv4_same(test_temp(sv4_ashr(a, test_temp(SV4_C(4, 8)))), test_temp(b4("11111000"))));
    }
    {
        sv4_t z = test_temp(b4("z001"));
        llg_sv4_set_signed(&z, 1);
        CHECK(sv4_same(test_temp(sv4_ashr(z, test_temp(SV4_C(1, 4)))), test_temp(b4("zz00"))));
        CHECK(sv4_same(test_temp(sv4_ashr(test_temp(b4("z001")), test_temp(SV4_C(1, 4)))), test_temp(b4("0z00"))));
        CHECK(sv4_same(test_temp(sv4_ashr(z, test_temp(SV4_C(4, 4)))), test_temp(b4("zzzz"))));
    }
    // concat
    CHECK(sv4_same(test_temp(sv4_concat(test_temp(b4("1010")), test_temp(b4("0001")))), test_temp(b4("10100001"))));
    CHECK(sv4_same(test_temp(sv4_repeat(test_temp(b4("1010")), 2)), test_temp(b4("10101010"))));
    // comparisons
    CHECK(isx(test_temp(sv4_eq(test_temp(b4("10x0")), test_temp(b4("10x0"))))));
    CHECK(u(test_temp(sv4_case_eq(test_temp(b4("10x0")), test_temp(b4("10x0"))))) == 1);
    CHECK(u(test_temp(sv4_case_neq(test_temp(b4("10x0")), test_temp(b4("10x0"))))) == 0);
    CHECK(u(test_temp(sv4_lt(test_temp(SV4_C(3, 8)), test_temp(SV4_C(5, 8))))) == 1);
    CHECK(u(test_temp(sv4_le(test_temp(SV4_C(5, 8)), test_temp(SV4_C(3, 8))))) == 0);
    CHECK(u(test_temp(sv4_gt(test_temp(SV4_C(9, 8)), test_temp(SV4_C(5, 8))))) == 1);
    CHECK(u(test_temp(sv4_ge(test_temp(SV4_C(5, 8)), test_temp(SV4_C(5, 8))))) == 1);
    CHECK(u(test_temp(sv4_eq(test_temp(SV4_C(1, 8)), test_temp(SV4_C(1, 8))))) == 1);
    CHECK(u(test_temp(sv4_neq(test_temp(SV4_C(1, 8)), test_temp(SV4_C(2, 8))))) == 1);
    CHECK(isx(test_temp(sv4_lt(test_temp(b4("1x")), test_temp(b4("01"))))));
    // Comparisons use max width and a common signed type only when both
    // operands are signed; all comparison results remain 1-bit unsigned.
    {
        sv4_t signed_narrow = test_temp(b4("1111"));
        llg_sv4_set_signed(&signed_narrow, 1);
        sv4_t signed_wide = test_temp(SV4_S(0, 8));
        CHECK(u(test_temp(sv4_lt(signed_narrow, signed_wide))) == 1);
        CHECK(u(test_temp(sv4_eq(signed_narrow, signed_wide))) == 0);
        CHECK(llg_sv4_signed(test_temp(sv4_lt(signed_narrow, signed_wide))) == 0);
        sv4_t unsigned_wide = test_temp(SV4_C(0, 8));
        CHECK(u(test_temp(sv4_lt(signed_narrow, unsigned_wide))) == 0);
        CHECK(u(test_temp(sv4_gt(signed_narrow, unsigned_wide))) == 1);
        sv4_t signed_case_wide = test_temp(b4("zzzzz001"));
        llg_sv4_set_signed(&signed_case_wide, 1);
        CHECK(u(test_temp(sv4_case_eq(test_temp(sv4_from_limbs(
                   (uint64_t[]){1}, NULL, (uint64_t[]){8}, 4, 1)),
                   signed_case_wide))) == 1);
        CHECK(u(test_temp(sv4_case_eq(test_temp(sv4_from_limbs(
                   (uint64_t[]){1}, NULL, (uint64_t[]){8}, 4, 1)),
                   test_temp(b4("00000001"))))) == 0);
    }
    // reductions
    CHECK(u(test_temp(sv4_reduce_and(test_temp(b4("1111"))))) == 1);
    CHECK(u(test_temp(sv4_reduce_and(test_temp(b4("1011"))))) == 0);
    CHECK(u(test_temp(sv4_reduce_or(test_temp(b4("0000"))))) == 0);
    CHECK(u(test_temp(sv4_reduce_or(test_temp(b4("0100"))))) == 1);
    CHECK(u(test_temp(sv4_reduce_xor(test_temp(b4("1010"))))) == 0);
    CHECK(u(test_temp(sv4_reduce_xor(test_temp(b4("1011"))))) == 1);
    CHECK(isx(test_temp(sv4_reduce_and(test_temp(b4("1x11"))))));
    CHECK(u(test_temp(sv4_reduce_and(test_temp(b4("0x11"))))) == 0);
    CHECK(u(test_temp(sv4_reduce_and(test_temp(b4("0z11"))))) == 0);
    CHECK(u(test_temp(sv4_reduce_or(test_temp(b4("1x00"))))) == 1);
    CHECK(u(test_temp(sv4_reduce_or(test_temp(b4("1z00"))))) == 1);
    CHECK(isx(test_temp(sv4_reduce_xor(test_temp(b4("10x1"))))));
    CHECK(isx(test_temp(sv4_reduce_xor(test_temp(b4("10z1"))))));
    CHECK(u(test_temp(sv4_reduce_nand(test_temp(b4("1111"))))) == 0);
    CHECK(u(test_temp(sv4_reduce_nor(test_temp(b4("0000"))))) == 1);
    CHECK(u(test_temp(sv4_reduce_xnor(test_temp(b4("1010"))))) == 1);
    // logical ops
    CHECK(u(test_temp(sv4_lognot(test_temp(SV4_C(0, 8))))) == 1);
    CHECK(u(test_temp(sv4_lognot(test_temp(SV4_C(3, 8))))) == 0);
    CHECK(u(test_temp(sv4_logand(test_temp(SV4_C(3, 8)), test_temp(SV4_C(0, 8))))) == 0);
    CHECK(u(test_temp(sv4_logand(test_temp(SV4_C(3, 8)), test_temp(SV4_C(4, 8))))) == 1);
    CHECK(u(test_temp(sv4_logor(test_temp(SV4_C(0, 8)), test_temp(SV4_C(0, 8))))) == 0);
    CHECK(u(test_temp(sv4_logor(test_temp(SV4_C(0, 8)), test_temp(SV4_C(5, 8))))) == 1);
    CHECK(u(test_temp(sv4_lognot(test_temp(b4("1x"))))) == 0);
    CHECK(u(test_temp(sv4_logand(test_temp(b4("1x")), test_temp(b4("1"))))) == 1);
    CHECK(isx(test_temp(sv4_logor(test_temp(b4("00")), test_temp(b4("0x"))))));
    CHECK(u(test_temp(sv4_lognot(test_temp(b4("1x00"))))) == 0);
    CHECK(u(test_temp(sv4_lognot(test_temp(b4("1z00"))))) == 0);
    CHECK(u(test_temp(sv4_logand(test_temp(b4("0")), test_temp(b4("x"))))) == 0);
    CHECK(u(test_temp(sv4_logand(test_temp(b4("0")), test_temp(b4("z"))))) == 0);
    CHECK(u(test_temp(sv4_logor(test_temp(b4("1")), test_temp(b4("x"))))) == 1);
    CHECK(u(test_temp(sv4_logor(test_temp(b4("1")), test_temp(b4("z"))))) == 1);
    CHECK(isx(test_temp(sv4_logand(test_temp(b4("0x")), test_temp(b4("1"))))));
    CHECK(isx(test_temp(sv4_logor(test_temp(b4("0x")), test_temp(b4("0"))))));
    CHECK(sv4_same(test_temp(sv4_logimpl(test_temp(b4("0")), test_temp(b4("x")))), test_temp(b4("1"))));
    CHECK(sv4_same(test_temp(sv4_logimpl(test_temp(b4("1")), test_temp(b4("0")))), test_temp(b4("0"))));
    CHECK(sv4_same(test_temp(sv4_logimpl(test_temp(b4("x")), test_temp(b4("1")))), test_temp(b4("1"))));
    CHECK(isx(test_temp(sv4_logimpl(test_temp(b4("x")), test_temp(b4("0"))))));
    CHECK(isx(test_temp(sv4_logimpl(test_temp(b4("z")), test_temp(b4("z"))))));
    CHECK(sv4_same(test_temp(sv4_logequiv(test_temp(b4("0")), test_temp(b4("0")))), test_temp(b4("1"))));
    CHECK(sv4_same(test_temp(sv4_logequiv(test_temp(b4("0")), test_temp(b4("1")))), test_temp(b4("0"))));
    CHECK(isx(test_temp(sv4_logequiv(test_temp(b4("0")), test_temp(b4("x"))))));
    CHECK(isx(test_temp(sv4_logequiv(test_temp(b4("z")), test_temp(b4("1"))))));
    CHECK(sv4_same(test_temp(sv4_logequiv(test_temp(b4("0x01")), test_temp(b4("1")))), test_temp(b4("1"))));
    // bitwise ops
    CHECK(sv4_same(test_temp(sv4_and(test_temp(b4("1100")), test_temp(b4("1010")))), test_temp(b4("1000"))));
    CHECK(sv4_same(test_temp(sv4_or(test_temp(b4("1100")), test_temp(b4("1010")))), test_temp(b4("1110"))));
    CHECK(sv4_same(test_temp(sv4_xor(test_temp(b4("1100")), test_temp(b4("1010")))), test_temp(b4("0110"))));
    CHECK(sv4_same(test_temp(sv4_xnor(test_temp(b4("1100")), test_temp(b4("1010")))), test_temp(b4("1001"))));
    CHECK(sv4_same(test_temp(sv4_bitneg(test_temp(b4("1010")))), test_temp(b4("0101"))));
    CHECK(sv4_same(test_temp(sv4_bitneg(test_temp(b4("10xz")))), test_temp(b4("01xx"))));
    // 0 dominates AND; 1 dominates OR
    CHECK(sv4_same(test_temp(sv4_and(test_temp(b4("0x")), test_temp(b4("1x")))), test_temp(b4("0x"))));
    CHECK(sv4_same(test_temp(sv4_or(test_temp(b4("1x")), test_temp(b4("0x")))), test_temp(b4("1x"))));
    // Bitwise operands are resized to max width using a common signed type.
    {
        sv4_t signed_narrow = test_temp(b4("1111"));
        llg_sv4_set_signed(&signed_narrow, 1);
        CHECK(sv4_same(test_temp(sv4_and(signed_narrow, test_temp(SV4_C(0xf0, 8)))), test_temp(b4("00000000"))));
        CHECK(sv4_same(test_temp(sv4_or(signed_narrow, test_temp(SV4_C(0, 8)))), test_temp(b4("00001111"))));
        CHECK(sv4_same(test_temp(sv4_xor(signed_narrow, test_temp(SV4_C(0, 8)))), test_temp(b4("00001111"))));
        CHECK(sv4_same(test_temp(sv4_xnor(signed_narrow, test_temp(SV4_C(0, 8)))), test_temp(b4("11110000"))));
        CHECK(llg_sv4_signed(test_temp(sv4_or(signed_narrow, test_temp(SV4_S(0, 8))))) == 1);
        CHECK(sv4_same(test_temp(sv4_or(signed_narrow, test_temp(SV4_S(0, 8)))), test_temp(b4("11111111"))));
        sv4_t x = test_temp(b4("x001"));
        llg_sv4_set_signed(&x, 1);
        CHECK(sv4_same(test_temp(sv4_or(x, test_temp(SV4_S(0, 8)))), test_temp(b4("xxxxx001"))));
    }
    // unary minus
    {
        sv4_t a = test_temp(b4("0010"));
        llg_sv4_set_signed(&a, 1);
        CHECK(sv4_same(test_temp(sv4_neg(a)), test_temp(b4("1110"))));
    }
    CHECK(sv4_same(test_temp(sv4_neg(test_temp(b4("0011")))), test_temp(b4("1101"))));
    // power
    CHECK(u(test_temp(sv4_pow(test_temp(SV4_C(2, 32)), test_temp(SV4_C(8, 32))))) == 256);
    CHECK(u(test_temp(sv4_pow(test_temp(SV4_C(0, 32)), test_temp(SV4_C(0, 32))))) == 1);
    // Power keeps the base width/signedness; the exponent is self-determined.
    CHECK(sv4_same(test_temp(sv4_pow(test_temp(SV4_C(3, 4)), test_temp(SV4_C(2, 8)))), test_temp(SV4_C(9, 4))));
    {
        sv4_t signed_base = test_temp(SV4_S((uint64_t)(int64_t)-2, 4));
        sv4_t r = test_temp(sv4_pow(signed_base, test_temp(SV4_C(3, 8))));
        CHECK(sv4_same(r, test_temp(SV4_S(8, 4))) && llg_sv4_signed(r) == 1);
        CHECK(sv4_same(test_temp(sv4_pow(test_temp(SV4_S(2, 4)), test_temp(SV4_S(UINT64_MAX, 8)))), test_temp(SV4_S(0, 4))));
    }
    // clog2
    CHECK(u(test_temp(sv4_clog2(test_temp(SV4_C(256, 32))))) == 8);
    CHECK(u(test_temp(sv4_clog2(test_temp(SV4_C(0, 32))))) == 0);
    CHECK(u(test_temp(sv4_clog2(test_temp(SV4_C(1, 32))))) == 0);
    CHECK(u(test_temp(sv4_clog2(test_temp(SV4_C(255, 32))))) == 8);
    CHECK(u(test_temp(sv4_clog2(test_temp(SV4_C(3, 32))))) == 2);
    CHECK(u(test_temp(sv4_clog2(test_temp(SV4_C(2, 32))))) == 1);
    // resize sign/zero/fill
    {
        sv4_t s = test_temp(b4("1000"));
        llg_sv4_set_signed(&s, 1);
        CHECK(sv4_same(test_temp(sv4_resize(s, 8, 1)), test_temp(b4("11111000"))));
        CHECK(sv4_same(test_temp(sv4_resize(s, 8, 0)), test_temp(b4("00001000"))));
        sv4_t x = test_temp(b4("x00"));
        llg_sv4_set_signed(&x, 1);
        CHECK(sv4_same(test_temp(sv4_resize(x, 6, 1)), test_temp(b4("xxxx00"))));
        sv4_t z = test_temp(b4("z00"));
        llg_sv4_set_signed(&z, 1);
        CHECK(sv4_same(test_temp(sv4_resize(z, 6, 1)), test_temp(b4("zzzz00"))));
        CHECK(sv4_same(test_temp(sv4_resize(test_temp(b4("1001")), 2, 0)), test_temp(b4("01"))));
        CHECK(u(test_temp(sv4_resize(test_temp(SV4_C(7, 4)), 8, 0))) == 7);
        CHECK(sv4_same(test_temp(sv4_fill(1, 8, 0)), test_temp(b4("11111111"))));
        CHECK(isx(test_temp(sv4_fill(2, 8, 0))));
    }
    // value-preserving cast: extension follows the SOURCE's signedness
    // (LRM 1800-2009 §6.24.1 / §10.7)
    {
        sv4_t s = test_temp(b4("1000"));
        llg_sv4_set_signed(&s, 1);
        sv4_t ffu = test_temp(SV4_C(0xff, 8)); // unsigned 255
        CHECK(u(test_temp(sv4_cast(ffu, 16, 1))) == 255);   // int'(8'hFF) == 255
        CHECK(sv4_same(test_temp(sv4_cast(s, 8, 1)), test_temp(b4("11111000"))));      // sign-ext kept
        CHECK(u(test_temp(sv4_cast(s, 16, 0))) == 65528);                   // -8 -> unsigned wide
        CHECK(sv4_same(test_temp(sv4_cast(test_temp(b4("1001")), 8, 0)), test_temp(b4("00001001"))));
        CHECK(sv4_same(test_temp(sv4_cast(test_temp(b4("1010")), 3, 1)), test_temp(b4("010"))));  // narrowing truncates
    }
    // conditional op
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("1")), test_temp(b4("1010")), test_temp(b4("0101")))), test_temp(b4("1010"))));
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("0")), test_temp(b4("1010")), test_temp(b4("0101")))), test_temp(b4("0101"))));
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("x")), test_temp(b4("1010")), test_temp(b4("1010")))), test_temp(b4("1010"))));
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("x")), test_temp(b4("1010")), test_temp(b4("0101")))), test_temp(SV4_X(4))));
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("x")), test_temp(b4("1010")), test_temp(b4("1000")))), test_temp(b4("10x0"))));
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("z")), test_temp(b4("1010")), test_temp(b4("1000")))), test_temp(b4("10x0"))));
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("x")), test_temp(b4("10xz")), test_temp(b4("10xz")))), test_temp(b4("10xx"))));
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("x")), test_temp(b4("10xz")), test_temp(b4("10zz")))), test_temp(b4("10xx"))));
    CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("z")), test_temp(b4("z")), test_temp(b4("z")))), test_temp(b4("x"))));
    {
        sv4_t signed_narrow = test_temp(b4("1111"));
        llg_sv4_set_signed(&signed_narrow, 1);
        CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("1")), signed_narrow, test_temp(SV4_C(0, 8)))),
                       test_temp(b4("00001111"))));
        CHECK(llg_sv4_signed(test_temp(sv4_mux(test_temp(b4("1")), signed_narrow, test_temp(SV4_C(0, 8))))) == 0);
        CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("x")), signed_narrow, test_temp(SV4_C(0, 8)))),
                       test_temp(b4("0000xxxx"))));
        CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("1x")), test_temp(b4("1010")), test_temp(b4("1000")))),
                       test_temp(b4("1010"))));
    }
    // selects
    CHECK(u(test_temp(sv4_bit_select(test_temp(b4("1010")), 1))) == 1);
    CHECK(u(test_temp(sv4_bit_select(test_temp(b4("1010")), 0))) == 0);
    CHECK(sv4_same(test_temp(sv4_part_select(test_temp(b4("10100101")), 5, 2)), test_temp(b4("1001"))));
    CHECK(sv4_same(test_temp(sv4_part_select(test_temp(b4("10100101")), 2, 5)), test_temp(b4("1001"))));
    {
        sv4_t out = test_temp(sv4_part_select(test_temp(b4("10100101")), 4294967297LL, 4294967296LL));
        CHECK(llg_sv4_width(out) == 2 && sv4_is_unknown(out));
    }
    CHECK(u(test_temp(sv4_idx_part_select(test_temp(b4("10100101")), 2, 3, 0))) == 1); // [2 +: 3] = 001
    CHECK(u(test_temp(sv4_idx_part_select(test_temp(b4("10100101")), 5, 3, 1))) == 4); // [5 -: 3] = 100
    {
        sv4_t t = test_temp(b4("0000"));
        sv4_bit_select_set(&t, 2, test_temp(SV4_C(1, 1)));
        CHECK(sv4_same(t, test_temp(b4("0100"))));
        sv4_part_select_set(&t, 3, 2, test_temp(b4("11")));
        CHECK(sv4_same(t, test_temp(b4("1100"))));
    }
    // to_i64 two's complement
    {
        sv4_t s = test_temp(b4("1000"));
        CHECK(sv4_to_i64(s) == -8);
        CHECK(sv4_to_u64(test_temp(b4("10xz"))) == 8); // unknown bits read as 0
        CHECK(isx(test_temp(b4("10xz"))));
    }
    // format
    {
        char buf[64];
        sv4_format('b', test_temp(SV4_C(5, 8)), buf, sizeof(buf));
        CHECK(strcmp(buf, "00000101") == 0);
        sv4_format('h', test_temp(SV4_C(0xAB, 8)), buf, sizeof(buf));
        CHECK(strcmp(buf, "ab") == 0);
        sv4_format('h', test_temp(b4("1010x001")), buf, sizeof(buf));
        CHECK(strcmp(buf, "aX") == 0);
        sv4_format('d', test_temp(SV4_C(18, 9)), buf, sizeof(buf));
        CHECK(strcmp(buf, "18") == 0);
        sv4_format('o', test_temp(SV4_C(18, 8)), buf, sizeof(buf));
        CHECK(strcmp(buf, "022") == 0);
        sv4_format('d', test_temp(SV4_X(8)), buf, sizeof(buf));
        CHECK(strcmp(buf, "x") == 0);
        // X/Z distinguished: %b prints 'z' for Z bits
        sv4_format('b', test_temp(b4("10z1")), buf, sizeof(buf));
        CHECK(strcmp(buf, "10z1") == 0);
        sv4_format('b', test_temp(b4("10xz")), buf, sizeof(buf));
        CHECK(strcmp(buf, "10xz") == 0);
        // %h: all-X nibble -> 'x', all-Z -> 'z'; partial -> 'X'/'Z', X over Z
        sv4_format('h', test_temp(b4("zzzzxxxx")), buf, sizeof(buf));
        CHECK(strcmp(buf, "zx") == 0);
        sv4_format('h', test_temp(b4("zzzzzzzzxxxxxxxx")), buf, sizeof(buf));
        CHECK(strcmp(buf, "zzxx") == 0);
        sv4_format('h', test_temp(b4("zx01")), buf, sizeof(buf));
        CHECK(strcmp(buf, "X") == 0); // X wins over Z in a mixed nibble
        sv4_format('h', test_temp(b4("zz01")), buf, sizeof(buf));
        CHECK(strcmp(buf, "Z") == 0);
        sv4_format('h', test_temp(b4("zzxx")), buf, sizeof(buf));
        CHECK(strcmp(buf, "X") == 0);
        sv4_format('h', test_temp(b4("x")), buf, sizeof(buf));
        CHECK(strcmp(buf, "x") == 0); // a short top digit counts only its own bits
        // %o: 3-bit groups, same rule
        sv4_format('o', test_temp(b4("1z0")), buf, sizeof(buf));
        CHECK(strcmp(buf, "Z") == 0);
        sv4_format('o', test_temp(b4("1x0")), buf, sizeof(buf));
        CHECK(strcmp(buf, "X") == 0);
        sv4_format('o', test_temp(b4("zzz")), buf, sizeof(buf));
        CHECK(strcmp(buf, "z") == 0);
        // %d: x/z when every bit is unknown, X/Z (X first) when only some are
        sv4_format('d', test_temp(b4("10z1")), buf, sizeof(buf));
        CHECK(strcmp(buf, "Z") == 0);
        sv4_format('d', test_temp(b4("10x1")), buf, sizeof(buf));
        CHECK(strcmp(buf, "X") == 0);
        sv4_format('d', test_temp(b4("zzzz")), buf, sizeof(buf));
        CHECK(strcmp(buf, "z") == 0);
        sv4_format('d', test_temp(b4("xzxz")), buf, sizeof(buf));
        CHECK(strcmp(buf, "X") == 0);
    }
    // casez/casex wildcard matching (per-bit rules, LRM 12.5.1)
    {
        // casez: ?/z in the ITEM is a don't-care
        CHECK(u(test_temp(sv4_casez_eq(test_temp(b4("1000")), test_temp(b4("1z0z"))))) == 1); // ? bits don't-care
        CHECK(u(test_temp(sv4_casez_eq(test_temp(b4("1110")), test_temp(b4("1z0z"))))) == 0); // known 0 vs sel 1
        // casez: X is exact unless the opposite operand is Z
        CHECK(u(test_temp(sv4_casez_eq(test_temp(b4("1x00")), test_temp(b4("1x0z"))))) == 1); // item x vs sel x
        CHECK(u(test_temp(sv4_casez_eq(test_temp(b4("1010")), test_temp(b4("1x0z"))))) == 0); // item x vs sel 1
        CHECK(u(test_temp(sv4_casez_eq(test_temp(b4("1000")), test_temp(b4("100z"))))) == 1); // plain known match
        CHECK(u(test_temp(sv4_casez_eq(test_temp(b4("1z00")), test_temp(b4("1x0z"))))) == 1); // selector z vs item x
        CHECK(u(test_temp(sv4_casez_eq(test_temp(b4("zz00")), test_temp(b4("1000"))))) == 1); // selector z vs known item
        // casex: x/z/? in the ITEM are don't-cares
        CHECK(u(test_temp(sv4_casex_eq(test_temp(b4("1001")), test_temp(b4("1x0z"))))) == 1);
        CHECK(u(test_temp(sv4_casex_eq(test_temp(b4("1000")), test_temp(b4("1x0z"))))) == 1);
        // casex: a selector x/z is a don't-care against a known item bit
        CHECK(u(test_temp(sv4_casex_eq(test_temp(b4("1x0z")), test_temp(b4("1000"))))) == 1);
        CHECK(u(test_temp(sv4_casex_eq(test_temp(b4("1100")), test_temp(b4("1000"))))) == 0); // opposite known bit
        // matches are never X
        CHECK(!isx(test_temp(sv4_casez_eq(test_temp(b4("1x0z")), test_temp(b4("1x0z"))))));
        CHECK(!isx(test_temp(sv4_casex_eq(test_temp(b4("1x0z")), test_temp(b4("1x0z"))))));
    }
    // === / !==: X, Z and known bits are compared literally
    {
        CHECK(u(test_temp(sv4_case_eq(test_temp(b4("10xz")), test_temp(b4("10xz"))))) == 1); // X==X, Z==Z
        CHECK(u(test_temp(sv4_case_eq(test_temp(b4("10xz")), test_temp(b4("10zz"))))) == 0); // X != Z
        CHECK(u(test_temp(sv4_case_eq(test_temp(b4("10zz")), test_temp(b4("10zz"))))) == 1); // Z == Z
        CHECK(u(test_temp(sv4_case_neq(test_temp(b4("10xz")), test_temp(b4("10zz"))))) == 1);
    }
    // Z behaves as X in expression ops, but flows through copy ops
    {
        CHECK(isx(test_temp(sv4_eq(test_temp(b4("10z1")), test_temp(b4("10z1"))))));         // == with z -> X
        CHECK(isx(test_temp(sv4_add(test_temp(b4("10z1")), test_temp(b4("0001"))))));        // z -> x in arithmetic
        CHECK(isx(test_temp(sv4_mux(test_temp(b4("z")), test_temp(b4("1010")), test_temp(b4("0101")))))); // z select -> all-X
        CHECK(sv4_same(test_temp(sv4_mux(test_temp(b4("1")), test_temp(b4("10z1")), test_temp(b4("0000")))), test_temp(b4("10z1"))));
        CHECK(sv4_same(test_temp(sv4_concat(test_temp(b4("10z1")), test_temp(b4("0x01")))), test_temp(b4("10z10x01"))));
        CHECK(sv4_same(test_temp(sv4_resize(test_temp(b4("10z1")), 8, 0)), test_temp(b4("000010z1"))));
        CHECK(sv4_same(test_temp(sv4_bit_select(test_temp(b4("10z1")), 1)), test_temp(SV4_Z(1)))); // z select -> z
        CHECK(sv4_same(test_temp(sv4_bit_select(test_temp(b4("1x0z")), 2)), test_temp(SV4_X(1)))); // x select -> x
        CHECK(sv4_same(test_temp(sv4_part_select(test_temp(b4("10z1")), 2, 0)), test_temp(b4("0z1"))));
        CHECK(sv4_same(test_temp(sv4_fill(3, 4, 0)), test_temp(b4("zzzz"))));
        CHECK(isx(test_temp(sv4_fill(3, 4, 0))));
    }
}

// ── Wide (limb-based) value tests ─────────────────────────────────────────────

static void test_sv4_wide(void) {
    char buf[512];
    // Mixed-width signed operands must be resized before wide-limb arithmetic.
    {
        sv4_t narrow = test_temp(b4("1111")); // -1 in four bits
        llg_sv4_set_signed(&narrow, 1);
        sv4_t wide_one = test_temp(w128(1, 0));
        llg_sv4_set_signed(&wide_one, 1);
        CHECK(w_same(test_temp(sv4_add(narrow, wide_one)), 0, 0));
        CHECK(w_same(test_temp(sv4_sub(narrow, wide_one)), ~0ULL - 1, ~0ULL));
        CHECK(w_same(test_temp(sv4_mul(narrow, wide_one)), ~0ULL, ~0ULL));
    }
    // 128-bit add with carry across limbs: (2^64-1) + 1 = 2^64
    CHECK(w_same(test_temp(sv4_add(test_temp(w128(~0ULL, 0)), test_temp(w128(1, 0)))), 0, 1));
    // full-width wrap: 2^128 - 1 + 1 = 0
    CHECK(w_same(test_temp(sv4_add(test_temp(w128(~0ULL, ~0ULL)), test_temp(w128(1, 0)))), 0, 0));
    // add x propagation at 128 bits
    CHECK(isx(test_temp(sv4_add(test_temp(w128(1, 0)), test_temp(sv4_x(128, 0))))));
    // sub with borrow across limbs: 2^64 - 1 = 2^64-1
    CHECK(w_same(test_temp(sv4_sub(test_temp(w128(0, 1)), test_temp(w128(1, 0)))), ~0ULL, 0));
    // 128-bit mul, schoolbook: (2^64-1)^2 mod 2^128 = 1 + 2^64*(2^64-2)
    CHECK(w_same(test_temp(sv4_mul(test_temp(w128(~0ULL, 0)), test_temp(w128(~0ULL, 0)))), 1, ~0ULL - 1));
    // 2^64 * 2^64 mod 2^128 = 0
    CHECK(w_same(test_temp(sv4_mul(test_temp(w128(0, 1)), test_temp(w128(0, 1)))), 0, 0));
    CHECK(isx(test_temp(sv4_mul(test_temp(w128(1, 0)), test_temp(sv4_x(128, 0))))));
    // div/mod/pow on operands wider than 64 bits -> all-X
    CHECK(w_same(test_temp(sv4_div(test_temp(w128(100, 0)), test_temp(SV4_C(3, 32)))), 33, 0));
    CHECK(w_same(test_temp(sv4_mod(test_temp(w128(100, 0)), test_temp(SV4_C(3, 32)))), 1, 0));
    CHECK(w_same(test_temp(sv4_pow(test_temp(w128(100, 0)), test_temp(SV4_C(2, 32)))), 10000, 0));
    // 128-bit compares: 2^100 vs 2^100 - 1
    {
        sv4_t a = test_temp(w128(0, 1ULL << 36));              // 2^100
        sv4_t b = test_temp(w128(~0ULL, (1ULL << 36) - 1));    // 2^100 - 1
        CHECK(u(test_temp(sv4_gt(a, b))) == 1);
        CHECK(u(test_temp(sv4_lt(b, a))) == 1);
        CHECK(u(test_temp(sv4_eq(a, a))) == 1);
        CHECK(u(test_temp(sv4_eq(a, b))) == 0);
        CHECK(u(test_temp(sv4_ge(a, a))) == 1);
        CHECK(u(test_temp(sv4_le(a, a))) == 1);
    }
    // signed 128-bit compare: -2^127 < 0
    {
        sv4_t a = test_temp(w128(0, 0x8000000000000000ULL));
        llg_sv4_set_signed(&a, 1);
        sv4_t b = test_temp(w128(0, 0));
        llg_sv4_set_signed(&b, 1);
        CHECK(u(test_temp(sv4_lt(a, b))) == 1);
        CHECK(u(test_temp(sv4_gt(b, a))) == 1);
    }
    // 100-bit shifts across the limb boundary
    {
        sv4_t v = test_temp(sv4_from_u64(1ULL << 63, 100, 0));
        sv4_t r = test_temp(sv4_shl(v, test_temp(SV4_C(1, 8))));
        CHECK(llg_sv4_width(r) == 100 && !sv4_is_unknown(r));
        CHECK(llg_sv4_word(r, 0, LLG_SV4_BITS) == 0 && llg_sv4_word(r, 1, LLG_SV4_BITS) == 1); // bit 64
        CHECK(sv4_same(test_temp(sv4_shr(r, test_temp(SV4_C(1, 8)))), v));
        CHECK(u(test_temp(sv4_shl(v, test_temp(SV4_C(100, 8))))) == 0); // amount == width -> 0
        CHECK(!sv4_is_unknown(test_temp(sv4_shl(v, test_temp(SV4_C(100, 8))))));
        // arithmetic right shift sign-fills across the boundary: 2^99 >>> 5
        uint64_t vb[2] = { 0, 1ULL << 35 };
        uint64_t vx[2] = { 0, 0 }, vz[2] = { 0, 0 };
        sv4_t neg = test_temp(sv4_from_limbs(vb, vx, vz, 100, 1));
        sv4_t ar = test_temp(sv4_ashr(neg, test_temp(SV4_C(5, 8))));
        CHECK(!sv4_is_unknown(ar) && llg_sv4_word(ar, 1, LLG_SV4_BITS) == (63ULL << 30) && llg_sv4_word(ar, 0, LLG_SV4_BITS) == 0);
        // shift amount unknown -> all-X
        CHECK(isx(test_temp(sv4_shl(v, test_temp(SV4_X(8))))));
    }
    // concat 64 + 64 -> 128, hi above lo
    CHECK(w_same(test_temp(sv4_concat(test_temp(SV4_C(1, 64)), test_temp(SV4_C(2, 64)))), 2, 1));
    // repeat: 128-bit pattern twice -> 256 bits; maximum-width requests remain valid
    {
        sv4_t r = test_temp(sv4_repeat(test_temp(w128(0x1111111111111111ULL, 0x2222222222222222ULL)), 2));
        CHECK(llg_sv4_width(r) == 256);
        CHECK(llg_sv4_word(r, 0, LLG_SV4_BITS) == 0x1111111111111111ULL && llg_sv4_word(r, 1, LLG_SV4_BITS) == 0x2222222222222222ULL);
        CHECK(llg_sv4_word(r, 2, LLG_SV4_BITS) == 0x1111111111111111ULL && llg_sv4_word(r, 3, LLG_SV4_BITS) == 0x2222222222222222ULL);
        sv4_t boundary_repeat = test_temp(sv4_repeat(test_temp(SV4_C(1, 1)), (LLG_SUPPORTED_WIDTH_LIMIT - 2u)));
        CHECK(sv4_same(boundary_repeat, test_temp(sv4_fill(1, (LLG_SUPPORTED_WIDTH_LIMIT - 2u), 0))));
        sv4_t half = test_temp(sv4_fill(1, (LLG_SUPPORTED_WIDTH_LIMIT - 2u) / 2, 0));
        CHECK(sv4_same(test_temp(sv4_concat(half, half)), test_temp(sv4_fill(1, (LLG_SUPPORTED_WIDTH_LIMIT - 2u), 0))));
    }
    // part-select spanning the limb boundary (bits 63..70)
    {
        sv4_t v = test_temp(w128(0, 1ULL << 6)); // bit 70
        CHECK(u(test_temp(sv4_part_select(v, 70, 63))) == 128); // {v[70]..v[63]}
        CHECK(u(test_temp(sv4_part_select(v, 63, 70))) == 1);   // {v[63]..v[70]}
        CHECK(u(test_temp(sv4_idx_part_select(v, 64, 8, 0))) == 64); // [64 +: 8] = {v[71]..v[64]}
        CHECK(isx(test_temp(sv4_part_select(v, 200, 190))));    // out-of-range -> X
        sv4_t t = test_temp(w128(0, 0));
        sv4_part_select_set(&t, 70, 63, test_temp(SV4_C(128, 8)));
        CHECK(w_same(t, 0, 1ULL << 6));
    }
    // sign/zero extend 64 -> 128
    {
        sv4_t s = test_temp(SV4_S(0x8000000000000000ULL, 64));
        sv4_t r = test_temp(sv4_resize(s, 128, 1));
        CHECK(llg_sv4_word(r, 0, LLG_SV4_BITS) == 0x8000000000000000ULL && llg_sv4_word(r, 1, LLG_SV4_BITS) == ~0ULL);
        CHECK(!sv4_is_unknown(r));
        CHECK(llg_sv4_word(test_temp(sv4_resize(s, 128, 0)), 1, LLG_SV4_BITS) == 0);
    }
    // shrink 128 -> 64 keeps the low limb
    {
        sv4_t r = test_temp(sv4_resize(test_temp(w128(0xF, 0x123456789ULL)), 64, 0));
        CHECK(llg_sv4_width(r) == 64 && !sv4_is_unknown(r) && llg_sv4_word(r, 0, LLG_SV4_BITS) == 0xF);
    }
    // resize preserves unknown bits
    {
        uint64_t b[2] = { 0x7, 0 }, x[2] = { 0x8, 0 }, z[2] = { 0, 0 };
        sv4_t r = test_temp(sv4_resize(test_temp(sv4_from_limbs(b, x, z, 128, 0)), 64, 0));
        CHECK(sv4_is_unknown(r) && llg_sv4_word(r, 0, LLG_SV4_X) == 0x8);
    }
    // %b / %h of a 128-bit value (exact strings)
    {
        sv4_format('h', test_temp(w128(0x0123456789ABCDEFULL, 0xFEDCBA9876543210ULL)),
                   buf, sizeof(buf));
        CHECK(strcmp(buf, "fedcba98765432100123456789abcdef") == 0);
        sv4_format('b', test_temp(w128(0x0123456789ABCDEFULL, 0xFEDCBA9876543210ULL)),
                   buf, sizeof(buf));
        CHECK(strcmp(buf,
            "1111111011011100101110101001100001110110010101000011001000010000"
            "0000000100100011010001010110011110001001101010111100110111101111")
            == 0);
        // bit 70 unknown -> the nibble covering bits 68..71 prints 'X'
        uint64_t b[2] = { 0x0123456789ABCDEFULL, 0xFEDCBA9876543210ULL };
        uint64_t x[2] = { 0, 1ULL << 6 }, z[2] = { 0, 0 };
        sv4_format('h', test_temp(sv4_from_limbs(b, x, z, 128, 0)), buf, sizeof(buf));
        CHECK(strcmp(buf, "fedcba98765432X00123456789abcdef") == 0);
        // %o of 128 bits: 43 digits, value 1 -> 42 zeros then '1'
        char expect_o[44];
        memset(expect_o, '0', 42);
        expect_o[42] = '1';
        expect_o[43] = 0;
        sv4_format('o', test_temp(w128(1, 0)), buf, sizeof(buf));
        CHECK(strcmp(buf, expect_o) == 0);
    }
    // sv4_to_dec_string of 2^100, 2^64 and all-X
    {
        sv4_to_dec_string(test_temp(w128(0, 1ULL << 36)), buf, sizeof(buf));
        CHECK(strcmp(buf, "1267650600228229401496703205376") == 0);
        sv4_to_dec_string(test_temp(w128(0, 1)), buf, sizeof(buf));
        CHECK(strcmp(buf, "18446744073709551616") == 0);
        sv4_to_dec_string(test_temp(sv4_x(128, 0)), buf, sizeof(buf));
        CHECK(strcmp(buf, "x") == 0);
        sv4_format('d', test_temp(w128(0, 1ULL << 36)), buf, sizeof(buf));
        CHECK(strcmp(buf, "1267650600228229401496703205376") == 0);
    }
    // 128-bit mux
    {
        sv4_t a = test_temp(w128(1, 2)), b = test_temp(w128(3, 4));
        CHECK(sv4_same(test_temp(sv4_mux(test_temp(SV4_C(1, 1)), a, b)), a));
        CHECK(sv4_same(test_temp(sv4_mux(test_temp(SV4_C(0, 1)), a, b)), b));
        sv4_t mx = test_temp(sv4_mux(test_temp(SV4_X(1)), a, b));
        CHECK(sv4_is_unknown(mx) && llg_sv4_width(mx) == 128);
        CHECK(sv4_same(test_temp(sv4_mux(test_temp(SV4_X(1)), a, a)), a));
        sv4_t az = test_temp(SV4_Z(128));
        sv4_t mz = test_temp(sv4_mux(test_temp(SV4_X(1)), az, az));
        CHECK(llg_sv4_width(mz) == 128 && llg_sv4_word(mz, 0, LLG_SV4_X) == UINT64_MAX && llg_sv4_word(mz, 1, LLG_SV4_X) == UINT64_MAX &&
              llg_sv4_word(mz, 0, LLG_SV4_Z) == 0 && llg_sv4_word(mz, 1, LLG_SV4_Z) == 0);
    }
    // sv4_same across limbs (bits and xz in the high limb)
    {
        sv4_t a = test_temp(w128(0x1111111111111111ULL, 0x2222222222222222ULL));
        CHECK(sv4_same(a, test_temp(w128(0x1111111111111111ULL, 0x2222222222222222ULL))));
        CHECK(!sv4_same(a, test_temp(w128(0x1111111111111111ULL, 0x2222222222222223ULL))));
        uint64_t b[2] = { 0x1111111111111111ULL, 0x2222222222222222ULL };
        uint64_t x[2] = { 0, 1 }, z[2] = { 0, 0 };
        CHECK(!sv4_same(a, test_temp(sv4_from_limbs(b, x, z, 128, 0))));
    }
    // wide bitwise ops
    {
        sv4_t a = test_temp(w128(0x0F0F0F0F0F0F0F0FULL, 0xFFFF0000FFFF0000ULL));
        sv4_t b = test_temp(w128(0x00FF00FF00FF00FFULL, 0xFF00FF00FF00FF00ULL));
        CHECK(w_same(test_temp(sv4_and(a, b)), 0x000F000F000F000FULL, 0xFF000000FF000000ULL));
        CHECK(w_same(test_temp(sv4_or(a, b)), 0x0FFF0FFF0FFF0FFFULL, 0xFFFFFF00FFFFFF00ULL));
        CHECK(w_same(test_temp(sv4_xor(a, b)), 0x0FF00FF00FF00FF0ULL, 0x00FFFF0000FFFF00ULL));
    }
    // wide reductions and clog2
    CHECK(u(test_temp(sv4_reduce_or(test_temp(w128(0, 1))))) == 1);
    CHECK(u(test_temp(sv4_reduce_and(test_temp(sv4_fill(1, 100, 0))))) == 1);
    CHECK(u(test_temp(sv4_reduce_xor(test_temp(w128(3, 0))))) == 0);
    CHECK(u(test_temp(sv4_clog2(test_temp(w128(0, 1ULL << 36))))) == 100); // clog2(2^100)
    CHECK(u(test_temp(sv4_clog2(test_temp(w128(~0ULL, (1ULL << 36) - 1))))) == 100); // clog2(2^100 - 1)
}

// ── Deterministic cross-check vector table ────────────────────────────────────
//
// The expected values are computed by `core::elab::Value` (Rust); the loop in
// `check_vector_table` verifies the C `sv4_*` ops agree with them, so the two
// 4-state implementations are cross-checked on identical inputs.  Regenerate
// with:
//
//   cargo test --test general property_elab::gen_c_vectors -- --ignored --nocapture > /tmp/vectors.inc
//
// Field order: op, a_bits/a_x/a_z/a_w/a_s, b_bits/b_x/b_z/b_w/b_s,
// c_bits/c_x/c_z/c_w/c_s (mux selector / resize target), e_bits/e_x/e_z/e_w/e_s
// (expected).  All values fit limb 0 (width <= 64).

enum {
    V_ADD,
    V_SUB,
    V_MUL,
    V_DIV,
    V_MOD,
    V_POW,
    V_SHL,
    V_SHR,
    V_EQ,
    V_LT,
    V_MUX,
    V_RESIZE,
    V_CAST,
    V_CONCAT,
    V_CASEZ,
    V_CASEX,
};

typedef struct {
    int32_t op;
    uint64_t a_bits, a_x, a_z;
    uint16_t a_w;
    int8_t a_s;
    uint64_t b_bits, b_x, b_z;
    uint16_t b_w;
    int8_t b_s;
    uint64_t c_bits, c_x, c_z;
    uint16_t c_w;
    int8_t c_s;
    uint64_t e_bits, e_x, e_z;
    uint16_t e_w;
    int8_t e_s;
} sv4_vec_t;

static const sv4_vec_t VECTORS[] = {
    // Generated by tests/property_elab.rs gen_c_vectors — do not edit by hand.
    { V_ADD, 0x9ULL, 0x0ULL, 0x0ULL, 4, 0, 0x1ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xaULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_ADD, 0x9ULL, 0x2ULL, 0x0ULL, 4, 0, 0x1ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0xfULL, 0x0ULL, 4, 0 },
    { V_ADD, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 4, 1 },
    { V_ADD, 0xffULL, 0x0ULL, 0x0ULL, 8, 0, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_ADD, 0xfULL, 0x0ULL, 0x0ULL, 4, 0, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x10ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_SUB, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x3ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x7ULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_SUB, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x2ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xffULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_SUB, 0x1ULL, 0x0ULL, 0x0ULL, 8, 1, 0x2ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xffULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_SUB, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x9ULL, 0x2ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0xfULL, 0x0ULL, 4, 0 },
    { V_MUL, 0x6ULL, 0x0ULL, 0x0ULL, 4, 0, 0x3ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x2ULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_MUL, 0x2ULL, 0x0ULL, 0x0ULL, 8, 0, 0x3ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x6ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_MUL, 0x0ULL, 0x80ULL, 0x0ULL, 8, 0, 0x3ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0xffULL, 0x0ULL, 8, 0 },
    { V_MUL, 0x0ULL, 0x0ULL, 0x80ULL, 8, 0, 0x3ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0xffULL, 0x0ULL, 8, 0 },
    { V_MUL, 0xffULL, 0x0ULL, 0x0ULL, 8, 1, 0x2ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xfeULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_ADD, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_ADD, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x10ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_SUB, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xfeULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_SUB, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xeULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_MUL, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xffULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_MUL, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xfULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_DIV, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xffULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_DIV, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xfULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_MOD, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_MOD, 0xfULL, 0x0ULL, 0x0ULL, 4, 1, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_POW, 0x3ULL, 0x0ULL, 0x0ULL, 4, 0, 0x2ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x9ULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_POW, 0xeULL, 0x0ULL, 0x0ULL, 4, 1, 0x3ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x8ULL, 0x0ULL, 0x0ULL, 4, 1 },
    { V_POW, 0x2ULL, 0x0ULL, 0x0ULL, 4, 1, 0xffULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 4, 1 },
    { V_DIV, 0x8000000000000000ULL, 0x0ULL, 0x0ULL, 64, 1, 0xffffffffffffffffULL, 0x0ULL, 0x0ULL, 64, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x8000000000000000ULL, 0x0ULL, 0x0ULL, 64, 1 },
    { V_MOD, 0x8000000000000000ULL, 0x0ULL, 0x0ULL, 64, 1, 0xffffffffffffffffULL, 0x0ULL, 0x0ULL, 64, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 64, 1 },
    { V_SHL, 0x1ULL, 0x0ULL, 0x0ULL, 4, 0, 0x2ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x4ULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_SHL, 0x1ULL, 0x0ULL, 0x0ULL, 4, 0, 0x4ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_SHL, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x8ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_SHL, 0x1ULL, 0x8ULL, 0x0ULL, 4, 0, 0x1ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x2ULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_SHL, 0x1ULL, 0x0ULL, 0x0ULL, 4, 0, 0x1ULL, 0x8ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0xfULL, 0x0ULL, 4, 0 },
    { V_SHR, 0x80ULL, 0x0ULL, 0x0ULL, 8, 0, 0x1ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x40ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_SHR, 0x80ULL, 0x0ULL, 0x0ULL, 8, 0, 0x8ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_SHR, 0x80ULL, 0x0ULL, 0x0ULL, 8, 0, 0x1ULL, 0x80ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0xffULL, 0x0ULL, 8, 0 },
    { V_EQ, 0x5ULL, 0x0ULL, 0x0ULL, 8, 0, 0x5ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_EQ, 0x5ULL, 0x0ULL, 0x0ULL, 8, 0, 0x6ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_EQ, 0x5ULL, 0x0ULL, 0x0ULL, 8, 0, 0x1ULL, 0x4ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x1ULL, 0x0ULL, 1, 0 },
    { V_EQ, 0x5ULL, 0x0ULL, 0x0ULL, 4, 0, 0x5ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_LT, 0x3ULL, 0x0ULL, 0x0ULL, 8, 0, 0x5ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_LT, 0x5ULL, 0x0ULL, 0x0ULL, 8, 0, 0x3ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_LT, 0xffULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_LT, 0x1ULL, 0x0ULL, 0x0ULL, 8, 1, 0xffULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_LT, 0xffULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_LT, 0xffULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x80ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x1ULL, 0x0ULL, 1, 0 },
    { V_LT, 0xffffffffffffffffULL, 0x0ULL, 0x0ULL, 64, 0, 0x1ULL, 0x0ULL, 0x0ULL, 64, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_MUX, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x5ULL, 0x0ULL, 0x0ULL, 4, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0, 0xaULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_MUX, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x5ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0, 0x5ULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_MUX, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x1ULL, 0x0ULL, 1, 0, 0xaULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_MUX, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x5ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x1ULL, 0x0ULL, 1, 0, 0x0ULL, 0xfULL, 0x0ULL, 4, 0 },
    { V_MUX, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x5ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x1ULL, 1, 0, 0x0ULL, 0xfULL, 0x0ULL, 4, 0 },
    { V_MUX, 0x0ULL, 0x0ULL, 0x1ULL, 1, 0, 0x0ULL, 0x0ULL, 0x1ULL, 1, 0, 0x0ULL, 0x1ULL, 0x0ULL, 1, 0, 0x0ULL, 0x1ULL, 0x0ULL, 1, 0 },
    { V_MUX, 0x8ULL, 0x2ULL, 0x1ULL, 4, 0, 0x8ULL, 0x2ULL, 0x1ULL, 4, 0, 0x0ULL, 0x0ULL, 0x1ULL, 1, 0, 0x8ULL, 0x3ULL, 0x0ULL, 4, 0 },
    { V_MUX, 0x9ULL, 0x0ULL, 0x2ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 4, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0, 0x9ULL, 0x0ULL, 0x2ULL, 4, 0 },
    { V_RESIZE, 0x8ULL, 0x0ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1, 0xf8ULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_RESIZE, 0x8ULL, 0x0ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0, 0x8ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_RESIZE, 0x9ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 2, 0, 0x1ULL, 0x0ULL, 0x0ULL, 2, 0 },
    { V_RESIZE, 0x9ULL, 0x0ULL, 0x2ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0, 0x9ULL, 0x0ULL, 0x2ULL, 8, 0 },
    { V_RESIZE, 0x9ULL, 0x2ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0, 0x9ULL, 0x2ULL, 0x0ULL, 8, 0 },
    { V_RESIZE, 0x8ULL, 0x0ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 4, 1, 0x8ULL, 0x0ULL, 0x0ULL, 4, 1 },
    { V_CAST, 0xffULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 16, 1, 0xffULL, 0x0ULL, 0x0ULL, 16, 1 },
    { V_CAST, 0x9ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1, 0x9ULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_CAST, 0xffULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 16, 0, 0xffffULL, 0x0ULL, 0x0ULL, 16, 0 },
    { V_CAST, 0xfeULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 16, 0, 0xfffeULL, 0x0ULL, 0x0ULL, 16, 0 },
    { V_CAST, 0x5ULL, 0x0ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1, 0x5ULL, 0x0ULL, 0x0ULL, 8, 1 },
    { V_CAST, 0x3ULL, 0x0ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0, 0x3ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_CAST, 0x8ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 4, 1, 0x8ULL, 0x0ULL, 0x0ULL, 4, 1 },
    { V_CAST, 0xaULL, 0x0ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 4, 0, 0xaULL, 0x0ULL, 0x0ULL, 4, 0 },
    { V_CAST, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 3, 1, 0x2ULL, 0x0ULL, 0x0ULL, 3, 1 },
    { V_CAST, 0x7ULL, 0x0ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 2, 0, 0x3ULL, 0x0ULL, 0x0ULL, 2, 0 },
    { V_CAST, 0x9ULL, 0x0ULL, 0x2ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1, 0xf9ULL, 0x0ULL, 0x2ULL, 8, 1 },
    { V_CAST, 0x9ULL, 0x2ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1, 0xf9ULL, 0x2ULL, 0x0ULL, 8, 1 },
    { V_CAST, 0x9ULL, 0x0ULL, 0x2ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1, 0x9ULL, 0x0ULL, 0x2ULL, 8, 1 },
    { V_CAST, 0x0ULL, 0x8ULL, 0x0ULL, 4, 1, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 1, 0x0ULL, 0xf8ULL, 0x0ULL, 8, 1 },
    { V_CONCAT, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x1ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xa1ULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_CONCAT, 0xffULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 8, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xff00ULL, 0x0ULL, 0x0ULL, 16, 0 },
    { V_CONCAT, 0x9ULL, 0x0ULL, 0x2ULL, 4, 0, 0x1ULL, 0x4ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x91ULL, 0x4ULL, 0x20ULL, 8, 0 },
    { V_CONCAT, 0x0ULL, 0x0ULL, 0x0ULL, 4, 0, 0xfULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0xfULL, 0x0ULL, 0x0ULL, 8, 0 },
    { V_CASEZ, 0x8ULL, 0x0ULL, 0x0ULL, 4, 0, 0x8ULL, 0x0ULL, 0x5ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEZ, 0xeULL, 0x0ULL, 0x0ULL, 4, 0, 0x8ULL, 0x0ULL, 0x5ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEZ, 0x8ULL, 0x4ULL, 0x0ULL, 4, 0, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEZ, 0xaULL, 0x0ULL, 0x0ULL, 4, 0, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEZ, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEZ, 0x8ULL, 0x0ULL, 0x0ULL, 8, 0, 0x8ULL, 0x0ULL, 0x5ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEZ, 0x8ULL, 0x0ULL, 0x4ULL, 4, 0, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEZ, 0x9ULL, 0x0ULL, 0x0ULL, 4, 0, 0x8ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEX, 0x9ULL, 0x0ULL, 0x0ULL, 4, 0, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEX, 0x8ULL, 0x0ULL, 0x0ULL, 4, 0, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEX, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x8ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEX, 0xcULL, 0x0ULL, 0x0ULL, 4, 0, 0x8ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEX, 0x9ULL, 0x0ULL, 0x0ULL, 4, 0, 0x8ULL, 0x0ULL, 0x0ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x0ULL, 0x0ULL, 0x0ULL, 1, 0 },
    { V_CASEX, 0x8ULL, 0x0ULL, 0x0ULL, 8, 0, 0x8ULL, 0x4ULL, 0x1ULL, 4, 0, 0x0ULL, 0x0ULL, 0x0ULL, 0, 0, 0x1ULL, 0x0ULL, 0x0ULL, 1, 0 },
};
static const int32_t N_VECTORS = (int32_t)(sizeof(VECTORS) / sizeof(VECTORS[0]));

static void check_vector_table(void) {
    for (int32_t i = 0; i < N_VECTORS; i++) {
        const sv4_vec_t* v = &VECTORS[i];
        sv4_t a = test_temp(SV4_INIT(v->a_bits, v->a_x, v->a_z, v->a_w, v->a_s));
        sv4_t b = test_temp(SV4_INIT(v->b_bits, v->b_x, v->b_z, v->b_w, v->b_s));
        sv4_t c = test_temp(SV4_INIT(v->c_bits, v->c_x, v->c_z, v->c_w, v->c_s));
        sv4_t got;
        switch (v->op) {
            case V_ADD: got = test_temp(sv4_add(a, b)); break;
            case V_SUB: got = test_temp(sv4_sub(a, b)); break;
            case V_MUL: got = test_temp(sv4_mul(a, b)); break;
            case V_DIV: got = test_temp(sv4_div(a, b)); break;
            case V_MOD: got = test_temp(sv4_mod(a, b)); break;
            case V_POW: got = test_temp(sv4_pow(a, b)); break;
            case V_SHL: got = test_temp(sv4_shl(a, b)); break;
            case V_SHR: got = test_temp(sv4_shr(a, b)); break;
            case V_EQ: got = test_temp(sv4_eq(a, b)); break;
            case V_LT: got = test_temp(sv4_lt(a, b)); break;
            case V_MUX: got = test_temp(sv4_mux(c, a, b)); break;
            case V_RESIZE: got = test_temp(sv4_resize(a, v->c_w, v->c_s)); break;
            case V_CAST: got = test_temp(sv4_cast(a, v->c_w, v->c_s)); break;
            case V_CONCAT: got = test_temp(sv4_concat(a, b)); break;
            case V_CASEZ: got = test_temp(sv4_casez_eq(a, b)); break;
            case V_CASEX: got = test_temp(sv4_casex_eq(a, b)); break;
            default: selftest_report(stderr, LLG_SEVERITY_ERROR, __LINE__, "vector %" PRId32 ": unknown op %" PRId32, i, v->op); failures++; test_clear_temporaries(); continue;
        }
        sv4_t exp = test_temp(SV4_INIT(v->e_bits, v->e_x, v->e_z, v->e_w, v->e_s));
        if (!sv4_same(got, exp)) {
            selftest_report(stderr, LLG_SEVERITY_ERROR, __LINE__,
                    "vector %" PRId32 " (op %" PRId32 "): got %016llx/%016llx/%016llx w=%" PRIu32 ", "
                    "expected %016llx/%016llx/%016llx w=%" PRIu32,
                    i, v->op,
                    (unsigned long long)llg_sv4_word(got, 0, LLG_SV4_BITS), (unsigned long long)llg_sv4_word(got, 0, LLG_SV4_X),
                    (unsigned long long)llg_sv4_word(got, 0, LLG_SV4_Z), (uint32_t)llg_sv4_width(got),
                    (unsigned long long)llg_sv4_word(exp, 0, LLG_SV4_BITS), (unsigned long long)llg_sv4_word(exp, 0, LLG_SV4_X),
                    (unsigned long long)llg_sv4_word(exp, 0, LLG_SV4_Z), (uint32_t)llg_sv4_width(exp));
            failures++;
        }
    }
    test_clear_temporaries();
    test_clear_temporaries();
    if (failures == 0)
        selftest_report(stdout, LLG_SEVERITY_INFO, 0, "vector table (%" PRId32 " vectors): ok", N_VECTORS);
}

// ── Scheduler tests ───────────────────────────────────────────────────────────

static sv4_t s_a = SV4_EMPTY, s_b = SV4_EMPTY; // ping-pong signals
static int32_t n_a, n_b;
static int32_t ping_done;

LLG_SELFTEST_PROCESS(proc_ping, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&s_b}, 1));
        n_a++;
        llg_ba(&s_a, test_temp(sv4_bitneg(s_a)));
        if (n_a >= 50) {
            LLG_SELFTEST_FINISH();
        }
    }
}

LLG_SELFTEST_PROCESS(proc_pong, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&s_a}, 1));
        n_b++;
        llg_ba(&s_b, test_temp(sv4_bitneg(s_b)));
    }
}

LLG_SELFTEST_PROCESS(proc_kick, 0) {
    LLG_SELFTEST_BEGIN(0);
    llg_ba(&s_a, test_temp(SV4_C(0, 1)));
    llg_ba(&s_b, test_temp(SV4_C(0, 1)));
    llg_ba(&s_a, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

static double real_dependency_value;
static int32_t real_dependency_wakes;
static int32_t real_expression_wakes;

static void real_expression_eval(double* out, void* context) {
    (void)context;
    *out = real_dependency_value + 1.0;
}

LLG_SELFTEST_PROCESS(real_dependency_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (F->index = 0; F->index < 3; F->index++) {
        LLG_SELFTEST_AWAIT(
            1, llg_arm_any_dependencies(
                   self,
                   (llg_wait_dependency_t[]){{.real = &real_dependency_value}},
                   1));
        real_dependency_wakes++;
    }
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(real_expression_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (F->index = 0; F->index < 3; F->index++) {
        LLG_SELFTEST_AWAIT(
            1, llg_arm_expressions(
                   self,
                   (llg_expr_event_spec_t[]){{
                       .real_eval = real_expression_eval,
                       .kind = LLG_EV_ANY,
                       .dependencies = (llg_wait_dependency_t[]){
                           {.real = &real_dependency_value}},
                       .n_dependencies = 1,
                       .real = 1,
                   }},
                   1));
        real_expression_wakes++;
    }
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(real_dependency_writer, 6) {
    LLG_SELFTEST_BEGIN(6);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_ba_d(&real_dependency_value, 0.0);
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    llg_ba_d(&real_dependency_value, 1.0);
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    llg_ba_d(&real_dependency_value, 1.0);
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    llg_ba_d(&real_dependency_value, -0.0);
    LLG_SELFTEST_AWAIT(5, llg_arm_time(self, 1));
    llg_ba_d(&real_dependency_value, real_from_bits(0x7ff8000000000000ULL));
    LLG_SELFTEST_AWAIT(6, llg_arm_time(self, 1));
    llg_ba_d(&real_dependency_value, real_from_bits(0x7ff8000000000000ULL));
    LLG_SELFTEST_DONE();
}

static void test_real_dependencies(void) {
    llg_rt_init();
    real_dependency_value = 0.0;
    real_dependency_wakes = 0;
    real_expression_wakes = 0;
    llg_spawn(&real_dependency_waiter_desc, "real-dependency-waiter");
    llg_spawn(&real_expression_waiter_desc, "real-expression-waiter");
    llg_spawn(&real_dependency_writer_desc, "real-dependency-writer");
    llg_rt_run();
    CHECK(real_dependency_wakes == 3);
    CHECK(real_expression_wakes == 3);
}

// Bindings of many cells to one contents marker: after the binding index and
// its filter grew several times, a write of every bound cell still toggles
// the marker and wakes its waiter, and a write of storage bound to nothing
// wakes nobody.
enum { BOUND_CELLS = 3000 };
static sv4_t bound_cells[BOUND_CELLS], bound_contents, bound_other;
static int32_t bound_wakes;

LLG_SELFTEST_PROCESS(bound_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_any_dependencies(
            self, (llg_wait_dependency_t[]){{.sig = &bound_contents}}, 1));
        bound_wakes++;
    }
}

LLG_SELFTEST_PROCESS(bound_writer, 2) {
    LLG_SELFTEST_BEGIN(2);
    for (F->index = 0; F->index < BOUND_CELLS; F->index++) {
        LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
        llg_ba(&bound_cells[F->index], test_temp(SV4_C(1, 8)));
    }
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    llg_ba(&bound_other, test_temp(SV4_C(1, 8)));
    LLG_SELFTEST_DONE();
}

static void test_bound_cells(void) {
    llg_rt_init();
    sv4_replace(&bound_contents, SV4_C(0, 1));
    sv4_replace(&bound_other, SV4_C(0, 8));
    for (int32_t i = 0; i < BOUND_CELLS; i++) {
        sv4_replace(&bound_cells[i], SV4_C(0, 8));
        llg_dependency_bind(&bound_cells[i], &bound_contents);
    }
    bound_wakes = 0;
    llg_spawn(&bound_waiter_desc, "bound-waiter");
    llg_spawn(&bound_writer_desc, "bound-writer");
    llg_rt_run();
    CHECK(bound_wakes == BOUND_CELLS);
    if (bound_wakes != BOUND_CELLS)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "bound cell wakes: %" PRId32, bound_wakes);
    llg_rt_cleanup();
    for (int32_t i = 0; i < BOUND_CELLS; i++) sv4_destroy(&bound_cells[i]);
    sv4_destroy(&bound_contents);
    sv4_destroy(&bound_other);
}

// Cells registered with llg_cells_settle_late: one turn writes cell 0 and
// restores it, writes cell 1 and then a variable. The variable's waiter wakes
// first; the waiter of the cells' contents marker, whose record the write of
// cell 0 opened, wakes before the waiter of cell 1, and does wake although
// cell 0 ended unchanged: cell 1 fired the marker in the first pass.
static sv4_t late_cells[4], late_contents, late_var;
static char late_log[8];
static int32_t late_n;

static void late_note(char id) {
    if (late_n < (int32_t)sizeof(late_log) - 1) late_log[late_n++] = id;
}

LLG_SELFTEST_PROCESS(late_cell0_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
        self, (llg_wait_dependency_t[]){{.sig = &late_cells[0]}}, 1));
    late_note('z');
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(late_cell1_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
        self, (llg_wait_dependency_t[]){{.sig = &late_cells[1]}}, 1));
    late_note('c');
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(late_contents_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_any_dependencies(
        self, (llg_wait_dependency_t[]){{.sig = &late_contents}}, 1));
    late_note('m');
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(late_var_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
        self, (llg_wait_dependency_t[]){{.sig = &late_var}}, 1));
    late_note('v');
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(late_writer, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_ba(&late_cells[0], test_temp(SV4_C(1, 8)));
    llg_ba(&late_cells[0], test_temp(SV4_C(0, 8)));
    llg_ba(&late_cells[1], test_temp(SV4_C(5, 8)));
    llg_ba(&late_var, test_temp(SV4_C(1, 8)));
    LLG_SELFTEST_DONE();
}

static void test_late_cells(void) {
    llg_rt_init();
    sv4_replace(&late_contents, SV4_C(0, 1));
    sv4_replace(&late_var, SV4_C(0, 8));
    for (int32_t i = 0; i < 4; i++) {
        sv4_replace(&late_cells[i], SV4_C(0, 8));
        llg_dependency_bind(&late_cells[i], &late_contents);
    }
    llg_cells_settle_late(&(llg_late_cells_t){late_cells, 4, sizeof(late_cells[0])}, 1);
    late_n = 0;
    memset(late_log, 0, sizeof(late_log));
    llg_spawn(&late_cell0_waiter_desc, "late-cell0-waiter");
    llg_spawn(&late_cell1_waiter_desc, "late-cell1-waiter");
    llg_spawn(&late_contents_waiter_desc, "late-contents-waiter");
    llg_spawn(&late_var_waiter_desc, "late-var-waiter");
    llg_spawn(&late_writer_desc, "late-writer");
    llg_rt_run();
    CHECK(strcmp(late_log, "vmc") == 0);
    if (strcmp(late_log, "vmc") != 0)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "late cell wakes: %s", late_log);
    llg_rt_cleanup();
    for (int32_t i = 0; i < 4; i++) sv4_destroy(&late_cells[i]);
    sv4_destroy(&late_contents);
    sv4_destroy(&late_var);
}

// Re-armed dependency waits keep their memberships between wakes. The wake
// order must match fresh registration: each re-arm moves the waiter to the
// head of its source lists, so waiters on one signal alternate their order.
// `rw_b` alternates between two lists, `rw_d` waits on one selected bit.
static sv4_t rw_x, rw_y, rw_v;
static char rw_log[32];
static int32_t rw_n;

static void rw_note(char id) {
    if (rw_n < (int32_t)sizeof(rw_log) - 1) rw_log[rw_n++] = id;
}

LLG_SELFTEST_PROCESS(rw_a, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (F->index = 0; F->index < 4; F->index++) {
        LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
            self, (llg_wait_dependency_t[]){{.sig = &rw_x}}, 1));
        rw_note('a');
    }
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(rw_b, 2) {
    LLG_SELFTEST_BEGIN(2);
    for (F->index = 0;; F->index++) {
        if (F->index % 2 == 0) {
            LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
                self, (llg_wait_dependency_t[]){{.sig = &rw_x}}, 1));
        } else {
            LLG_SELFTEST_AWAIT(2, llg_arm_event_dependencies(
                self, (llg_wait_dependency_t[]){{.sig = &rw_x}, {.sig = &rw_y}}, 2));
        }
        rw_note('b');
    }
}

LLG_SELFTEST_PROCESS(rw_c, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (F->index = 0; F->index < 4; F->index++) {
        LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
            self, (llg_wait_dependency_t[]){{.sig = &rw_x}}, 1));
        rw_note('c');
    }
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(rw_d, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (F->index = 0; F->index < 2; F->index++) {
        LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
            self, (llg_wait_dependency_t[]){
                {.sig = &rw_v, .value = &rw_v, .lsb = 2u, .width = 1u}}, 1));
        rw_note('d');
    }
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(rw_writer, 8) {
    LLG_SELFTEST_BEGIN(8);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_ba(&rw_x, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    llg_ba(&rw_x, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    llg_ba(&rw_y, test_temp(SV4_C(1, 1)));  // b waits on x alone
    llg_ba(&rw_v, test_temp(SV4_C(1, 4)));  // bit 2 unchanged
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    llg_ba(&rw_x, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(5, llg_arm_time(self, 1));
    llg_ba(&rw_y, test_temp(SV4_C(0, 1)));  // b waits on x and y
    LLG_SELFTEST_AWAIT(6, llg_arm_time(self, 1));
    llg_ba(&rw_v, test_temp(SV4_C(5, 4)));
    LLG_SELFTEST_AWAIT(7, llg_arm_time(self, 1));
    llg_ba(&rw_x, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(8, llg_arm_time(self, 1));
    llg_ba(&rw_v, test_temp(SV4_C(1, 4)));
    LLG_SELFTEST_DONE();
}

static void test_retained_dependency_waits(void) {
    llg_rt_init();
    sv4_replace(&rw_x, SV4_C(0, 1));
    sv4_replace(&rw_y, SV4_C(0, 1));
    sv4_replace(&rw_v, SV4_C(0, 4));
    rw_n = 0;
    llg_spawn(&rw_a_desc, "rw-a");
    llg_spawn(&rw_b_desc, "rw-b");
    llg_spawn(&rw_c_desc, "rw-c");
    llg_spawn(&rw_d_desc, "rw-d");
    llg_spawn(&rw_writer_desc, "rw-writer");
    llg_rt_run();
    rw_log[rw_n] = 0;
    CHECK(strcmp(rw_log, "cbaabccbabdbacd") == 0);
    if (strcmp(rw_log, "cbaabccbabdbacd") != 0)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "retained dependency wake order: %s",
                        rw_log);
    llg_rt_cleanup();
    sv4_destroy(&rw_x);
    sv4_destroy(&rw_y);
    sv4_destroy(&rw_v);
}

// Combinational members (decision T1-D15): a marked member runs before the
// Active queue, lowest rank first, whatever the order of the table and the
// marks. x = a (rank 1) and y = x ^ b (rank 2) stand y first; z = y (rank 3)
// also writes `fb` once through the ordinary write, which the rank 1 member
// reads again; `w` is a process that waits on a and y, and `yw` one that
// waits on y alone, so y's store publishes (the check must not mark z again).
// Members of one rank run in the order they were marked: `d` and `e` follow
// the order of the writes that marked them, and the CM_MANY members that one
// write marks, two to a rank, the order of the table.
// A member is not marked by its own store: the member that toggles `s`,
// which it reads, also when a waiter makes that store publish, and the one
// that toggles `s2`, which nothing else observes. `r` reads bits [3:2] of
// `v`, which member `vd` copies from `u`: a change of other bits of `v`
// does not mark it.
static sv4_t cm_a, cm_b, cm_x, cm_y, cm_fb, cm_all, cm_s, cm_s2, cm_t;
static sv4_t cm_d, cm_e, cm_u, cm_v, cm_wu, cm_wv, cm_h;
static int32_t cm_self_runs, cm_self2_runs, cm_s_seen, cm_y_seen, cm_r_runs;
static int32_t cm_wr_runs, cm_hr_runs;
static char cm_log[64];
static int32_t cm_n;
#define CM_MANY 200
static uint32_t cm_index[CM_MANY];
static uint32_t cm_seen[CM_MANY];
static uint32_t cm_seen_n;
static int32_t cm_fed;

static void cm_note(char c) {
    if (cm_n < (int32_t)sizeof(cm_log) - 1) cm_log[cm_n++] = c;
}

// Describe a member: `deps` and `outputs` as compound literals.
#define CM_DESCRIBE(describe, deps, n, outputs, n_outputs)                          \
    do {                                                                            \
        if (describe) {                                                             \
            if (llg_comb_describe(describe, deps, n, outputs, n_outputs, 0, 0)) return; \
            return;                                                                 \
        }                                                                           \
    } while (0)

static void cm_y_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_x}, {.sig = &cm_b}}), 2,
                ((sv4_t* const[]){&cm_y}), 1);
    // A narrow member stores by its words, as generated members do.
    sv4_t value = sv4_xor(cm_x, cm_b);
    llg_comb_store_v(&cm_y, LLG_NV_A(&value, 1, 0), LLG_NV_B(&value, 1, 0), 0);
    sv4_destroy(&value);
    cm_note('y');
}

static void cm_x_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_a}, {.sig = &cm_fb}}), 2,
                ((sv4_t* const[]){&cm_x}), 1);
    llg_comb_store(&cm_x, &cm_a, 0);
    cm_note('x');
}

static void cm_z_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_y}}), 1, NULL, 0);
    cm_note('z');
    // Once, a write that a member of lower rank reads.
    if (cm_fed == 1) {
        cm_fed = 2;
        llg_ba(&cm_fb, test_temp(SV4_C(1, 1)));
    }
}

// One of CM_MANY members that all read one signal; `context` is its index.
static void cm_many_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_all}}), 1, NULL, 0);
    if (cm_seen_n < CM_MANY) cm_seen[cm_seen_n++] = *(const uint32_t*)context;
}

static void cm_d_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_d}}), 1, NULL, 0);
    cm_note('d');
}

static void cm_e_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_e}}), 1, NULL, 0);
    cm_note('e');
}

static void cm_self_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_s}, {.sig = &cm_t}}), 2,
                ((sv4_t* const[]){&cm_s}), 1);
    cm_self_runs++;
    sv4_t value = sv4_bitneg(cm_s);
    llg_comb_store(&cm_s, &value, 0);
    sv4_destroy(&value);
}

static void cm_self2_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_s2}, {.sig = &cm_t}}), 2,
                ((sv4_t* const[]){&cm_s2}), 1);
    cm_self2_runs++;
    sv4_t value = sv4_bitneg(cm_s2);
    llg_comb_store(&cm_s2, &value, 0);
    sv4_destroy(&value);
}

static void cm_v_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_u}}), 1,
                ((sv4_t* const[]){&cm_v}), 1);
    llg_comb_store_v(&cm_v, LLG_NV_A(&cm_u, 4, 0), LLG_NV_B(&cm_u, 4, 0), 0);
}

static void cm_r_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe,
                ((llg_wait_dependency_t[]){{.sig = &cm_v, .value = &cm_v, .lsb = 2, .width = 2}}),
                1, NULL, 0);
    cm_r_runs++;
}

static void cm_wv_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &cm_wu}}), 1,
                ((sv4_t* const[]){&cm_wv}), 1);
    llg_comb_store(&cm_wv, &cm_wu, 0);
}

static void cm_wr_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe,
                ((llg_wait_dependency_t[]){{.sig = &cm_wv, .value = &cm_wv, .lsb = 70, .width = 2}}),
                1, NULL, 0);
    cm_wr_runs++;
}

static void cm_hr_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe,
                ((llg_wait_dependency_t[]){{.sig = &cm_h, .value = &cm_h, .lsb = 62, .width = 2}}),
                1, NULL, 0);
    cm_hr_runs++;
}

LLG_SELFTEST_PROCESS(cm_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
            self, (llg_wait_dependency_t[]){{.sig = &cm_a}, {.sig = &cm_y}}, 2));
        // The logic has settled when another process runs.
        cm_note(sv4_same(cm_y, test_temp(sv4_xor(cm_a, cm_b))) ? 'w' : '!');
    }
}

LLG_SELFTEST_PROCESS(cm_y_watch, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
            self, (llg_wait_dependency_t[]){{.sig = &cm_y}}, 1));
        cm_y_seen++;
    }
}

LLG_SELFTEST_PROCESS(cm_s_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
            self, (llg_wait_dependency_t[]){{.sig = &cm_s}}, 1));
        cm_s_seen++;
    }
}

LLG_SELFTEST_PROCESS(cm_writer, 8) {
    LLG_SELFTEST_BEGIN(8);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    // Both inputs of y in one turn, the later level's input first.
    cm_n = 0;
    llg_ba(&cm_b, test_temp(SV4_C(1, 1)));
    llg_ba(&cm_a, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    cm_note('|');
    cm_fed = 1;
    llg_ba(&cm_a, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    // Their starts are seen; from here only the marks.
    CHECK(cm_seen_n == CM_MANY);
    cm_seen_n = 0;
    llg_ba(&cm_all, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    llg_ba(&cm_t, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(5, llg_arm_time(self, 1));
    // Bit 0 of v, then bit 2; bit 3 of the wide wv, then bit 70; bit 0 of
    // h, then bit 63.
    llg_ba(&cm_u, test_temp(SV4_C(1, 4)));
    llg_ba(&cm_wu, test_temp(SV4_C(8, 100)));
    llg_ba(&cm_h, test_temp(SV4_C(1, 64)));
    LLG_SELFTEST_AWAIT(6, llg_arm_time(self, 1));
    // Only the starts ran: no bit either reads changed.
    CHECK(cm_wr_runs == 1 && cm_hr_runs == 1);
    llg_ba(&cm_u, test_temp(SV4_C(5, 4)));
    llg_ba(&cm_wu, test_temp(sv4_shl(test_temp(SV4_C(1, 100)), test_temp(SV4_C(70, 8)))));
    llg_ba(&cm_h, test_temp(SV4_C(UINT64_C(0x8000000000000001), 64)));
    // One rank: the order of the writes, whichever stands first.
    cm_note('|');
    llg_ba(&cm_e, test_temp(SV4_C(1, 1)));
    llg_ba(&cm_d, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(7, llg_arm_time(self, 1));
    cm_note('|');
    llg_ba(&cm_d, test_temp(SV4_C(0, 1)));
    llg_ba(&cm_e, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(8, llg_arm_time(self, 1));
    LLG_SELFTEST_FINISH();
}

static void test_combinational_members(void) {
    llg_rt_init();
    sv4_t* values[] = {&cm_a, &cm_b, &cm_x, &cm_y, &cm_fb, &cm_all, &cm_s,
                       &cm_s2, &cm_t, &cm_d, &cm_e};
    for (size_t i = 0; i < sizeof(values) / sizeof(values[0]); i++)
        sv4_replace(values[i], SV4_C(0, 1));
    sv4_replace(&cm_u, SV4_C(0, 4));
    sv4_replace(&cm_v, SV4_C(0, 4));
    sv4_replace(&cm_wu, SV4_C(0, 100));
    sv4_replace(&cm_wv, SV4_C(0, 100));
    sv4_replace(&cm_h, SV4_C(0, 64));
    cm_wr_runs = cm_hr_runs = 0;
    cm_n = 0;
    cm_fed = 0;
    cm_seen_n = 0;
    cm_self_runs = cm_self2_runs = cm_s_seen = cm_y_seen = cm_r_runs = 0;
    // The table: y, x, z, then CM_MANY members whose ranks descend in table
    // order, two to a rank, across several words of the set, the two members
    // that toggle their input, v and r, and d and e, which share the rank of x,
    // then wv, wr and hr.
    enum { CM_MEMBERS = 14 + CM_MANY };
    static llg_comb_member_t members[CM_MEMBERS];
    members[0] = (llg_comb_member_t){cm_y_member, NULL, "cm-y", 2};
    members[1] = (llg_comb_member_t){cm_x_member, NULL, "cm-x", 1};
    members[2] = (llg_comb_member_t){cm_z_member, NULL, "cm-z", 3};
    for (uint32_t i = 0; i < CM_MANY; i++) {
        cm_index[i] = i;
        members[3 + i] = (llg_comb_member_t){cm_many_member, &cm_index[i], "cm-member",
                                             4 + (CM_MANY - 1 - i) / 2};
    }
    members[3 + CM_MANY] = (llg_comb_member_t){cm_self_member, NULL, "cm-self", 4 + CM_MANY / 2};
    members[4 + CM_MANY] = (llg_comb_member_t){cm_self2_member, NULL, "cm-self2", 1};
    members[5 + CM_MANY] = (llg_comb_member_t){cm_v_member, NULL, "cm-v", 1};
    members[6 + CM_MANY] = (llg_comb_member_t){cm_r_member, NULL, "cm-r", 2};
    members[7 + CM_MANY] = (llg_comb_member_t){cm_d_member, NULL, "cm-d", 1};
    members[8 + CM_MANY] = (llg_comb_member_t){cm_e_member, NULL, "cm-e", 1};
    members[9 + CM_MANY] = (llg_comb_member_t){cm_d_member, NULL, "cm-unstarted-d", 1};
    members[10 + CM_MANY] = (llg_comb_member_t){cm_e_member, NULL, "cm-unstarted-e", 1};
    members[11 + CM_MANY] = (llg_comb_member_t){cm_wv_member, NULL, "cm-wv", 1};
    members[12 + CM_MANY] = (llg_comb_member_t){cm_wr_member, NULL, "cm-wr", 2};
    members[13 + CM_MANY] = (llg_comb_member_t){cm_hr_member, NULL, "cm-hr", 1};
    llg_comb_register(members, CM_MEMBERS, 4 + CM_MANY / 2);
    // Startup order: x, y, z start, the waiters and the writer spawn, then
    // the other members start; the last two never do, so marks skip them.
    llg_comb_start(0, 3);
    llg_spawn(&cm_waiter_desc, "cm-w");
    llg_spawn(&cm_y_watch_desc, "cm-yw");
    llg_spawn(&cm_writer_desc, "cm-writer");
    llg_comb_start(3, CM_MANY);
    llg_spawn(&cm_s_waiter_desc, "cm-s-waiter");
    llg_comb_start(3 + CM_MANY, 6);
    llg_comb_start(11 + CM_MANY, 3);
    llg_rt_run();
    cm_log[cm_n] = 0;
    // First step: x, then y once with both inputs new (1 ^ 1 leaves y at 0,
    // so z does not run), then the waiter. Second step: x, y, z, whose
    // write marks x again (no change), then the waiter. Then e and d in the
    // order of the writes, both ways.
    const char* expected = "xyw|xyzxw|ed|de";
    CHECK(strcmp(cm_log, expected) == 0);
    if (strcmp(cm_log, expected) != 0)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "combinational member order: %s",
                        cm_log);
    // y changed at time 0 (none), at time 2 only.
    CHECK(cm_y_seen == 1);
    CHECK(cm_seen_n == CM_MANY);
    // Ascending ranks: the pairs from the last one in the table to the
    // first, within a pair the first one in the table.
    for (uint32_t i = 0; i < cm_seen_n; i++)
        CHECK(cm_seen[i] == CM_MANY - 2u - (i & ~1u) + (i & 1u));
    // Its start and the change of t; s toggled twice.
    CHECK(cm_self_runs == 2);
    CHECK(cm_self2_runs == 2);
    CHECK(cm_s_seen == 2);
    // Its start and the change of bit 2 of v.
    CHECK(cm_r_runs == 2);
    // Their starts and the changes of the bits they read.
    CHECK(cm_wr_runs == 2);
    CHECK(cm_hr_runs == 2);
    llg_rt_cleanup();
    for (size_t i = 0; i < sizeof(values) / sizeof(values[0]); i++) sv4_destroy(values[i]);
    sv4_destroy(&cm_u);
    sv4_destroy(&cm_wu);
    sv4_destroy(&cm_wv);
    sv4_destroy(&cm_h);
    sv4_destroy(&cm_v);
}

// Plain net groups (codegen IrNetGroup::plain): drivers store their bits
// into the resolved value of a net with no driver slot. Two members drive
// the halves of pg_net, two read one half each: a store marks only the
// reader whose bits change. A third member drives pg_pub whole, which a
// process also waits on, so its stores publish.
static llg_net_t pg_net, pg_pub;
static sv4_t pg_a, pg_b;
static char pg_log[64];
static int32_t pg_n;

static void pg_note(char c) {
    if (pg_n < (int32_t)sizeof(pg_log) - 1) pg_log[pg_n++] = c;
}

// The value of bits [lsb, lsb + 4) of `value`: a hex digit, x or z.
static char pg_nibble(const sv4_t* value, uint32_t lsb) {
    sv4_t part = sv4_part_select(*value, lsb + 3u, lsb);
    char digit = sv4_same(part, test_temp(SV4_Z(4)))   ? 'z'
                 : sv4_is_unknown(part)                ? 'x'
                                                       : "0123456789abcdef"[sv4_to_u64(part) & 15u];
    sv4_destroy(&part);
    return digit;
}

static void pg_low_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &pg_a}}), 1,
                ((sv4_t* const[]){&pg_net.resolved}), 1);
    llg_net_store_bits(&pg_net, 0, 4u, &pg_a, 0u);
}

static void pg_high_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &pg_b}}), 1,
                ((sv4_t* const[]){&pg_net.resolved}), 1);
    llg_net_store_bits(&pg_net, 4, 4u, &pg_b, 0u);
}

static void pg_pub_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &pg_a}}), 1,
                ((sv4_t* const[]){&pg_pub.resolved}), 1);
    llg_net_store_bits(&pg_pub, 0, 4u, &pg_a, 0u);
}

static void pg_low_reader(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe,
                ((llg_wait_dependency_t[]){
                    {.sig = &pg_net.resolved, .value = &pg_net.resolved, .lsb = 0u, .width = 4u}}),
                1, NULL, 0);
    pg_note('l');
    pg_note(pg_nibble(&pg_net.resolved, 0));
}

static void pg_high_reader(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe,
                ((llg_wait_dependency_t[]){
                    {.sig = &pg_net.resolved, .value = &pg_net.resolved, .lsb = 4u, .width = 4u}}),
                1, NULL, 0);
    pg_note('h');
    pg_note(pg_nibble(&pg_net.resolved, 4));
}

LLG_SELFTEST_PROCESS(pg_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&pg_pub.resolved}, 1));
        pg_note('w');
        pg_note(pg_nibble(&pg_pub.resolved, 0));
    }
}

LLG_SELFTEST_PROCESS(pg_writer, 6) {
    LLG_SELFTEST_BEGIN(6);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    // The starts are done; from here only the stores.
    pg_n = 0;
    pg_note('|');
    llg_ba(&pg_a, test_temp(SV4_C(5, 4)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    pg_note('|');
    llg_ba(&pg_b, test_temp(SV4_C(0xa, 4)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    // A whole store from outside the members (a constant driver) of the
    // bits pg_net holds already: no change, no reader.
    pg_note('|');
    llg_net_store_bits_v(&pg_net, 0, 8u, 0xa5, 0, LLG_COMB_PUBLISH);
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    pg_note('|');
    llg_ba(&pg_a, test_temp(SV4_X(4)));
    LLG_SELFTEST_AWAIT(5, llg_arm_time(self, 1));
    // A driver that turns its half off.
    pg_note('|');
    llg_ba(&pg_b, test_temp(SV4_Z(4)));
    LLG_SELFTEST_AWAIT(6, llg_arm_time(self, 1));
    LLG_SELFTEST_FINISH();
}

static void test_plain_groups(void) {
    llg_rt_init();
    sv4_replace(&pg_a, SV4_C(0, 4));
    sv4_replace(&pg_b, SV4_C(0, 4));
    pg_net = (llg_net_t){.width = 8, .resolution = LLG_RESOLVE_WIRE, .index_root = -1};
    pg_pub = (llg_net_t){.width = 4, .resolution = LLG_RESOLVE_WIRE, .index_root = -1};
    // A driven bit starts X (decision T0-D3).
    sv4_replace(&pg_net.resolved, SV4_X(8));
    sv4_replace(&pg_pub.resolved, SV4_X(4));
    pg_n = 0;
    static llg_comb_member_t members[5];
    members[0] = (llg_comb_member_t){pg_low_member, NULL, "pg-low", 1};
    members[1] = (llg_comb_member_t){pg_high_member, NULL, "pg-high", 1};
    members[2] = (llg_comb_member_t){pg_pub_member, NULL, "pg-pub", 1};
    members[3] = (llg_comb_member_t){pg_low_reader, NULL, "pg-low-reader", 2};
    members[4] = (llg_comb_member_t){pg_high_reader, NULL, "pg-high-reader", 2};
    llg_comb_register(members, 5, 2);
    llg_spawn(&pg_waiter_desc, "pg-waiter");
    llg_comb_start(0, 5);
    llg_spawn(&pg_writer_desc, "pg-writer");
    llg_rt_run();
    pg_log[pg_n] = 0;
    // Each store marks the reader of its half alone, and the published
    // store of pg_pub wakes its waiter after the members settle.
    const char* expected = "|l5w5|ha||lxwx|hz";
    CHECK(strcmp(pg_log, expected) == 0);
    if (strcmp(pg_log, expected) != 0)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "plain group stores: %s", pg_log);
    sv4_t net = sv4_concat(test_temp(SV4_Z(4)), test_temp(SV4_X(4)));
    CHECK(sv4_same(pg_net.resolved, net));
    sv4_destroy(&net);
    CHECK(sv4_same(pg_pub.resolved, test_temp(SV4_X(4))));
    llg_rt_cleanup();
    sv4_destroy(&pg_net.resolved);
    sv4_destroy(&pg_pub.resolved);
    sv4_destroy(&pg_a);
    sv4_destroy(&pg_b);
}

// Plain-group stores of parts that leave the net store only the bits inside
// (IEEE 1800-2009 11.5.1), INT64_MIN stores none, and a part of more than 64
// bits stores like a narrow one, also partly outside the net.
// Stores by words into parts of variables and proven locals of any width:
// only the bits inside are written (IEEE 1800-2009 11.5.1), and the low bits
// of unknown or far negative indices select none.
static void test_variable_part_windows(void) {
    CHECK(llg_nv_bit_low(5u) == 5);
    CHECK(llg_nv_bit_low(UINT64_MAX) == INT64_MIN);
    CHECK(llg_nv_part_low(1, -1, 7u) == -8);
    CHECK(llg_nv_part_low(1, 9, 7u) == 2);
    CHECK(llg_nv_part_low(0, 9, 0u) == INT64_MIN);
    CHECK(llg_nv_part_low(1, INT64_MIN, 0u) == INT64_MIN);
    CHECK(llg_nv_part_low(1, INT64_MIN + 6, 7u) == INT64_MIN);
    CHECK(llg_nv_part_low(1, INT64_MIN + 7, 7u) == INT64_MIN);
    llg_rt_init();
    sv4_t narrow = SV4_C(0, 8);
    llg_ba_bits_v(&narrow, -2, 4u, 0xd, 0);
    CHECK(sv4_same(narrow, test_temp(SV4_C(0x03, 8))));
    llg_ba_local_bits_v(&narrow, 6, 4u, 0x5, 0);
    CHECK(sv4_same(narrow, test_temp(SV4_C(0x43, 8))));
    llg_ba_bits_v(&narrow, INT64_MIN, 4u, 0xf, 0xf);
    llg_ba_local_bits_v(&narrow, 8, 1u, 1, 1);
    llg_ba_bits_v(&narrow, -4, 4u, 0xf, 0);
    CHECK(sv4_same(narrow, test_temp(SV4_C(0x43, 8))));
    // Bits 2 and 3 become x and z, and known again.
    llg_ba_bits_v(&narrow, 2, 2u, 0x1, 0x3);
    CHECK(sv4_same(narrow, test_temp(sv4_from_masks(0x43, 0x04, 0x08, 8, 0))));
    llg_ba_local_bits_v(&narrow, 2, 2u, 0x3, 0);
    CHECK(sv4_same(narrow, test_temp(SV4_C(0x4f, 8))));
    sv4_t wide = SV4_C(0, 200);
    llg_ba_bits_v(&wide, 190, 64u, UINT64_MAX, 0);
    llg_ba_local_bits_v(&wide, -30, 64u, UINT64_MAX, 0);
    llg_ba_bits_v(&wide, -64, 64u, UINT64_MAX, 0);
    llg_ba_local_bits_v(&wide, INT64_MIN, 64u, UINT64_MAX, 0);
    sv4_t expected = sv4_concat(test_temp(sv4_fill(1, 10, 0)),
                                test_temp(sv4_concat(test_temp(SV4_C(0, 156)),
                                                     test_temp(sv4_fill(1, 34, 0)))));
    CHECK(sv4_same(wide, expected));
    // X in a known wide variable, and out again.
    llg_ba_bits_v(&wide, 100, 3u, 0x7, 0x7);
    CHECK(sv4_is_unknown(wide));
    llg_ba_local_bits_v(&wide, 100, 3u, 0, 0);
    CHECK(sv4_same(wide, expected));
    sv4_destroy(&expected);
    llg_rt_cleanup();
    sv4_destroy(&narrow);
    sv4_destroy(&wide);
}

static void test_plain_group_windows(void) {
    llg_rt_init();
    llg_net_t narrow = {.width = 8, .resolution = LLG_RESOLVE_WIRE, .index_root = -1};
    sv4_replace(&narrow.resolved, SV4_C(0, 8));
    llg_net_store_bits_v(&narrow, -2, 4u, 0xd, 0, LLG_COMB_PUBLISH);
    CHECK(sv4_same(narrow.resolved, test_temp(SV4_C(0x03, 8))));
    llg_net_store_bits_v(&narrow, 6, 4u, 0x5, 0, LLG_COMB_PUBLISH);
    CHECK(sv4_same(narrow.resolved, test_temp(SV4_C(0x43, 8))));
    llg_net_store_bits_v(&narrow, INT64_MIN, 4u, 0xf, 0xf, LLG_COMB_PUBLISH);
    llg_net_store_bits_v(&narrow, 8, 1u, 1, 1, LLG_COMB_PUBLISH);
    llg_net_store_bits_v(&narrow, -4, 4u, 0xf, 0, LLG_COMB_PUBLISH);
    CHECK(sv4_same(narrow.resolved, test_temp(SV4_C(0x43, 8))));
    // Bits 2 and 3 become x and z, and known again.
    llg_net_store_bits_v(&narrow, 2, 2u, 0x1, 0x3, LLG_COMB_PUBLISH);
    CHECK(sv4_same(narrow.resolved, test_temp(sv4_from_masks(0x43, 0x04, 0x08, 8, 0))));
    sv4_t known = SV4_C(0x3, 2);
    llg_net_store_bits(&narrow, 2, 2u, &known, LLG_COMB_PUBLISH);
    CHECK(sv4_same(narrow.resolved, test_temp(SV4_C(0x4f, 8))));
    llg_net_t wide = {.width = 200, .resolution = LLG_RESOLVE_WIRE, .index_root = -1};
    sv4_replace(&wide.resolved, SV4_C(0, 200));
    sv4_t ones = sv4_fill(1, 100, 0);
    llg_net_store_bits(&wide, 150, 100u, &ones, LLG_COMB_PUBLISH);
    llg_net_store_bits(&wide, -30, 100u, &ones, LLG_COMB_PUBLISH);
    llg_net_store_bits(&wide, -100, 100u, &ones, LLG_COMB_PUBLISH);
    llg_net_store_bits(&wide, INT64_MIN, 100u, &ones, LLG_COMB_PUBLISH);
    sv4_t expected = sv4_concat(test_temp(sv4_fill(1, 50, 0)),
                                test_temp(sv4_concat(test_temp(SV4_C(0, 80)),
                                                     test_temp(sv4_fill(1, 70, 0)))));
    CHECK(sv4_same(wide.resolved, expected));
    // X in a known wide net, and out again.
    llg_net_store_bits_v(&wide, 100, 3u, 0x7, 0x7, LLG_COMB_PUBLISH);
    CHECK(sv4_is_unknown(wide.resolved));
    llg_net_store_bits_v(&wide, 100, 3u, 0, 0, LLG_COMB_PUBLISH);
    CHECK(sv4_same(wide.resolved, expected));
    sv4_destroy(&expected);
    sv4_destroy(&ones);
    sv4_destroy(&known);
    llg_rt_cleanup();
    sv4_destroy(&narrow.resolved);
    sv4_destroy(&wide.resolved);
}

// Member groups (llg_comb_fuse): fg_mid = ~fg_in is absorbed into the group
// of fg_out = fg_mid. Through the time-0 hold both evaluate alone (m, o);
// from then on a change of fg_in queues the root, which computes ~fg_in
// itself (O), and fg_mid keeps its last value.
static sv4_t fg_in, fg_mid, fg_out;
static char fg_log[32];
static int32_t fg_n;

static void fg_note(char c) {
    if (fg_n < (int32_t)sizeof(fg_log) - 1) fg_log[fg_n++] = c;
}

static void fg_mid_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &fg_in}}), 1,
                ((sv4_t* const[]){&fg_mid}), 1);
    fg_note('m');
    llg_comb_store(&fg_mid, test_temp_at(sv4_bitneg(fg_in)), 0u);
}

static void fg_out_member(void* context, sv4_t* temps, llg_comb_describe_t* describe) {
    (void)context;
    (void)temps;
    CM_DESCRIBE(describe, ((llg_wait_dependency_t[]){{.sig = &fg_mid}}), 1,
                ((sv4_t* const[]){&fg_out}), 1);
    if (llg_comb_fused) {
        fg_note('O');
        llg_comb_store(&fg_out, test_temp_at(sv4_bitneg(fg_in)), 0u);
    } else {
        fg_note('o');
        llg_comb_store(&fg_out, &fg_mid, 0u);
    }
}

LLG_SELFTEST_PROCESS(fg_writer, 3) {
    LLG_SELFTEST_BEGIN(3);
    // At time 0, behind the members' starts: still in the hold.
    fg_note('|');
    llg_ba(&fg_in, test_temp(SV4_C(3, 4)));
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    fg_note('|');
    llg_ba(&fg_in, test_temp(SV4_C(5, 4)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    // No change: nothing evaluates.
    fg_note('|');
    llg_ba(&fg_in, test_temp(SV4_C(5, 4)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    LLG_SELFTEST_FINISH();
}

static void test_member_groups(void) {
    llg_rt_init();
    sv4_replace(&fg_in, SV4_C(0, 4));
    sv4_replace(&fg_mid, SV4_X(4));
    sv4_replace(&fg_out, SV4_X(4));
    fg_n = 0;
    static llg_comb_member_t members[2];
    members[0] = (llg_comb_member_t){fg_mid_member, NULL, "fg-mid", 1};
    members[1] = (llg_comb_member_t){fg_out_member, NULL, "fg-out", 2};
    static const llg_comb_group_t groups[1] = {{0u, 1u}};
    llg_comb_register(members, 2, 2);
    llg_comb_fuse(groups, 1);
    llg_comb_start(0, 2);
    llg_spawn(&fg_writer_desc, "fg-writer");
    CHECK(!llg_comb_fused);
    llg_rt_run();
    fg_log[fg_n] = 0;
    const char* expected = "mo|mo|O|";
    CHECK(strcmp(fg_log, expected) == 0);
    if (strcmp(fg_log, expected) != 0)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "member groups: %s", fg_log);
    CHECK(sv4_same(fg_out, test_temp(SV4_C(0xa, 4))));
    CHECK(sv4_same(fg_mid, test_temp(SV4_C(0xc, 4))));
    llg_rt_cleanup();
    CHECK(!llg_comb_fused);
    sv4_destroy(&fg_in);
    sv4_destroy(&fg_mid);
    sv4_destroy(&fg_out);
}

// Clock domains (decision T1-D16): the members that arm one event list wait
// as one process and run back to back in spawn order behind the processes
// that wait on the signal themselves; a member that ends leaves its domain.
// A member arms once, joining, and each turn ends suspended at that arm's
// resume point, as the model emits members.
static sv4_t dm_a, dm_b;
static char dm_log[64];
static int32_t dm_n;

static void dm_note(char c) {
    if (dm_n < (int32_t)sizeof(dm_log) - 1) dm_log[dm_n++] = c;
}

// An ordinary waiter on the posedge of a.
LLG_SELFTEST_PROCESS(dm_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_edge(self, &dm_a, 1));
        dm_note('o');
    }
}

// Members of the posedge domain of a.
LLG_SELFTEST_PROCESS(dm_first, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_domain_join_edge(self, &dm_a, 1));
    dm_note('1');
    LLG_CO_SUSPEND_AT(co, 1);
}

LLG_SELFTEST_PROCESS(dm_ending, 1) {
    LLG_SELFTEST_BEGIN(1);
    F->index = 0;
    LLG_SELFTEST_AWAIT(1, llg_domain_join_edge(self, &dm_a, 1));
    dm_note('3');
    if (++F->index < 2) LLG_CO_SUSPEND_AT(co, 1);
    LLG_SELFTEST_DONE();
}

// The only member of the domain of the list (posedge a, negedge b).
LLG_SELFTEST_PROCESS(dm_list, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_domain_join_any_events(
        self, (llg_event_spec_t[]){{&dm_a, LLG_EV_POSEDGE}, {&dm_b, LLG_EV_NEGEDGE}}, 2));
    dm_note('2');
    LLG_CO_SUSPEND_AT(co, 1);
}

// The only member of the domain of any change of a.
LLG_SELFTEST_PROCESS(dm_change, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_domain_join_any(self, (sv4_t*[]){&dm_a}, 1));
    dm_note('4');
    LLG_CO_SUSPEND_AT(co, 1);
}

LLG_SELFTEST_PROCESS(dm_writer, 7) {
    LLG_SELFTEST_BEGIN(7);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    dm_note('|');
    llg_ba(&dm_a, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    dm_note('|');
    llg_ba(&dm_a, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    dm_note('|');
    llg_ba(&dm_a, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    dm_note('|');
    llg_ba(&dm_b, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(5, llg_arm_time(self, 1));
    dm_note('|');
    llg_ba(&dm_a, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(6, llg_arm_time(self, 1));
    dm_note('|');
    llg_ba(&dm_a, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(7, llg_arm_time(self, 1));
    LLG_SELFTEST_FINISH();
}

static void test_clock_domains(void) {
    llg_rt_init();
    sv4_replace(&dm_a, SV4_C(0, 1));
    sv4_replace(&dm_b, SV4_C(1, 1));
    dm_n = 0;
    // Spawn order: the waiter, the first member, the list's member, the
    // member that ends, the change member, the writer.
    llg_spawn(&dm_waiter_desc, "dm-waiter");
    llg_spawn(&dm_first_desc, "dm-first");
    llg_spawn(&dm_list_desc, "dm-list");
    llg_spawn(&dm_ending_desc, "dm-ending");
    llg_spawn(&dm_change_desc, "dm-change");
    llg_spawn(&dm_writer_desc, "dm-writer");
    llg_rt_run();
    dm_log[dm_n] = 0;
    // The waiter first, then the domains in the order their first members
    // armed: posedge a (first, ending), the list, any change of a. The
    // member that ends runs twice.
    const char* expected = "|o1324|4|o1324|2|4|o124";
    CHECK(strcmp(dm_log, expected) == 0);
    if (strcmp(dm_log, expected) != 0)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "clock domain order: %s", dm_log);
    llg_rt_cleanup();
    sv4_destroy(&dm_a);
    sv4_destroy(&dm_b);
}

// Ordered dependency waits (llg_wait_changes) log their dependencies in the
// order they changed: the one that woke the waiter, then the others the first
// time each changes before it runs. A selected dependency logs its offset and
// only when its bits change; an undone change keeps its first position.
static sv4_t ow_x, ow_y, ow_v;
static char ow_log[64];
static int32_t ow_n;

static void ow_record(llg_wait_changes_t changes) {
    for (size_t i = 0; i < changes.n && ow_n < (int32_t)sizeof(ow_log) - 3; i++) {
        const llg_wait_change_t* change = &changes.changes[i];
        ow_log[ow_n++] = change->key == (const void*)&ow_x ? 'x'
                         : change->key == (const void*)&ow_y ? 'y' : 'v';
        if (change->bit != LLG_WAIT_CHANGE_WHOLE) ow_log[ow_n++] = (char)('0' + change->bit);
    }
    ow_log[ow_n++] = '|';
}

LLG_SELFTEST_PROCESS(ow_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (F->index = 0; F->index < 4; F->index++) {
        ow_record(llg_wait_changes(self));
        LLG_SELFTEST_AWAIT(1, llg_arm_event_dependencies(
            self, (llg_wait_dependency_t[]){
                {.sig = &ow_x}, {.sig = &ow_y},
                {.sig = &ow_v, .value = &ow_v, .lsb = 0u, .width = 1u},
                {.sig = &ow_v, .value = &ow_v, .lsb = 2u, .width = 1u}}, 4));
    }
    ow_record(llg_wait_changes(self));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(ow_writer, 3) {
    LLG_SELFTEST_BEGIN(3);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_ba(&ow_y, test_temp(SV4_C(1, 1)));
    llg_ba(&ow_x, test_temp(SV4_C(1, 1)));
    llg_ba(&ow_y, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    llg_ba(&ow_v, test_temp(SV4_C(2, 4)));  // neither selected bit
    llg_ba(&ow_v, test_temp(SV4_C(6, 4)));  // bit 2
    llg_ba(&ow_v, test_temp(SV4_C(7, 4)));  // bit 0
    llg_ba(&ow_x, test_temp(SV4_C(0, 1)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    llg_ba(&ow_v, test_temp(SV4_C(2, 4)));  // bits 2 and 0 in one write
    LLG_SELFTEST_DONE();
}

static void test_ordered_dependency_waits(void) {
    llg_rt_init();
    sv4_replace(&ow_x, SV4_C(0, 1));
    sv4_replace(&ow_y, SV4_C(0, 1));
    sv4_replace(&ow_v, SV4_C(0, 4));
    ow_n = 0;
    llg_spawn(&ow_waiter_desc, "ow-waiter");
    llg_spawn(&ow_writer_desc, "ow-writer");
    llg_rt_run();
    ow_log[ow_n] = 0;
    CHECK(strcmp(ow_log, "|yx|v2v0x|v0v2|") == 0);
    if (strcmp(ow_log, "|yx|v2v0x|v0v2|") != 0)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "ordered dependency changes: %s",
                        ow_log);
    llg_rt_cleanup();
    sv4_destroy(&ow_x);
    sv4_destroy(&ow_y);
    sv4_destroy(&ow_v);
}

// Delay ordering: two processes with staggered #delays must wake in time order.
static uint64_t order_log[8];
static int32_t order_n;
static int32_t delay_ok;

LLG_SELFTEST_PROCESS(proc_delay_a, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 10));
    order_log[order_n++] = llg_time();
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 5));
    order_log[order_n++] = llg_time();
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(proc_delay_b, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 5));
    order_log[order_n++] = llg_time();
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 10));
    order_log[order_n++] = llg_time();
    LLG_SELFTEST_DONE();
}

// NBA visibility: writer does `a = 1` (blocking) then `b <= 1` (NBA) at t=1.
// A reader woken by the edge of `a` must still see the OLD `b` (0); a level
// waiter on b must only fire after the NBA region commits.
static sv4_t n_sig_a = SV4_EMPTY, n_sig_b = SV4_EMPTY;
static int32_t nba_read_old_ok;
static int32_t nba_level_ok;

LLG_SELFTEST_PROCESS(proc_nba_write, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_ba(&n_sig_a, test_temp(SV4_C(1, 1)));
    llg_nba(&n_sig_b, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    nba_level_ok = nba_level_ok && u(n_sig_b) == 1; // committed by now
    LLG_SELFTEST_FINISH();
}

LLG_SELFTEST_PROCESS(proc_nba_read, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_edge(self, &n_sig_a, 1));
    // NBA region for t=1 has NOT run yet: b must still hold its old value 0.
    nba_read_old_ok = u(n_sig_b) == 0;
    LLG_SELFTEST_AWAIT(
        2, llg_arm_level(self, &n_sig_b, test_temp(SV4_C(1, 1))));
    nba_level_ok = u(n_sig_b) == 1;
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(lifecycle_trigger_proc, 0) {
    LLG_SELFTEST_BEGIN(0);
    llg_event_trigger(&lifecycle_event);
    lifecycle_triggered_inside_run = llg_event_triggered(&lifecycle_event);
    LLG_SELFTEST_FINISH();
}

static void test_event_triggered_lifecycle(void) {
    // Event objects are generated as static storage. A completed run must
    // invalidate their persistent state before a later run starts, including
    // when the trigger happened at time zero.
    llg_rt_init();
    memset(&lifecycle_event_object, 0, sizeof(lifecycle_event_object));
    lifecycle_event.object = &lifecycle_event_object;
    lifecycle_triggered_inside_run = 0;
    llg_spawn(&lifecycle_trigger_proc_desc, "event-lifecycle");
    llg_rt_run();
    CHECK(lifecycle_triggered_inside_run);
    CHECK(!llg_event_triggered(&lifecycle_event));
    // The trigger count survives the time slot but not reinitialization.
    CHECK(llg_event_trigger_count(lifecycle_event.object) == 1);
    CHECK(llg_event_trigger_count(NULL) == 0);

    llg_rt_init();
    CHECK(!llg_event_triggered(&lifecycle_event));
    llg_event_object_reset(&lifecycle_event_object);
    CHECK(llg_event_trigger_count(lifecycle_event.object) == 0);
    llg_rt_cleanup();
}

static void test_scheduler(void) {
    // ping-pong
    llg_rt_init();
    llg_spawn(&proc_ping_desc, "ping");
    llg_spawn(&proc_pong_desc, "pong");
    llg_spawn(&proc_kick_desc, "kick");
    llg_rt_run();
    ping_done = 1;
    CHECK(n_a > 0 && n_b > 0);
    CHECK(n_a >= 50);           // ping finished after its own count
    CHECK(n_a - n_b <= 1 && n_b - n_a <= 1);

    // delay ordering
    llg_rt_init();
    order_n = 0;
    llg_spawn(&proc_delay_a_desc, "da");
    llg_spawn(&proc_delay_b_desc, "db");
    llg_rt_run();
    CHECK(order_n == 4);
    if (order_n == 4) {
        CHECK(order_log[0] == 5 && order_log[1] == 10 && order_log[2] == 15 &&
              order_log[3] == 15);
    }
    delay_ok = 1;

    // NBA visibility
    llg_rt_init();
    nba_read_old_ok = 0;
    nba_level_ok = 0;
    llg_spawn(&proc_nba_write_desc, "nw");
    llg_spawn(&proc_nba_read_desc, "nr");
    llg_rt_run();
    CHECK(nba_read_old_ok);
    CHECK(nba_level_ok);
}

// ── fork/join tests ───────────────────────────────────────────────────────────

// (1) fork...join: two children waiting #5 / #10.  The parent resumes only
// after BOTH have finished, in completion order (5, 10, then the parent).
static sv4_t fj1_sig_a = SV4_EMPTY, fj1_sig_b = SV4_EMPTY;
static uint64_t fj1_log[8];
static int32_t fj1_log_n;
static int32_t fj1_ok;

LLG_SELFTEST_PROCESS(fj1_child_a, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 5));
    llg_ba(&fj1_sig_a, test_temp(SV4_C(1, 1)));
    fj1_log[fj1_log_n++] = llg_time();
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj1_child_b, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 10));
    llg_ba(&fj1_sig_b, test_temp(SV4_C(1, 1)));
    fj1_log[fj1_log_n++] = llg_time();
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj1_parent, 1) {
    LLG_SELFTEST_BEGIN(1);
    F->group = llg_fork_group_new(LLG_JOIN);
    llg_fork(&fj1_child_a_desc, "fj1a", F->group);
    llg_fork(&fj1_child_b_desc, "fj1b", F->group);
    LLG_SELFTEST_AWAIT(1, llg_arm_join(self, F->group));
    fj1_log[fj1_log_n++] = llg_time();
    fj1_ok = u(fj1_sig_a) == 1 && u(fj1_sig_b) == 1;
    LLG_SELFTEST_FINISH();
}

// (2) join_any: the parent resumes on the FIRST completion; the other child
// keeps running and both signals end up written.
static sv4_t fj2_sig_a = SV4_EMPTY, fj2_sig_b = SV4_EMPTY;
static int32_t fj2_ok;

LLG_SELFTEST_PROCESS(fj2_child_a, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 5));
    llg_ba(&fj2_sig_a, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj2_child_b, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 10));
    llg_ba(&fj2_sig_b, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj2_parent, 2) {
    LLG_SELFTEST_BEGIN(2);
    F->group = llg_fork_group_new(LLG_JOIN_ANY);
    llg_fork(&fj2_child_a_desc, "fj2a", F->group);
    llg_fork(&fj2_child_b_desc, "fj2b", F->group);
    LLG_SELFTEST_AWAIT(1, llg_arm_join(self, F->group));
    F->flag = u(fj2_sig_a) == 1 && u(fj2_sig_b) == 0;
    LLG_SELFTEST_AWAIT(2, llg_arm_wait_fork(self));
    fj2_ok = F->flag && u(fj2_sig_a) == 1 && u(fj2_sig_b) == 1;
    LLG_SELFTEST_FINISH();
}

// (3) join_none: llg_join returns immediately (children still pending) and
// the children complete on their own.
static sv4_t fj3_sig_a = SV4_EMPTY, fj3_sig_b = SV4_EMPTY;
static int32_t fj3_immediate_ok, fj3_done_ok;

LLG_SELFTEST_PROCESS(fj3_child_a, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 5));
    llg_ba(&fj3_sig_a, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj3_child_b, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 10));
    llg_ba(&fj3_sig_b, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj3_parent, 2) {
    LLG_SELFTEST_BEGIN(2);
    F->group = llg_fork_group_new(LLG_JOIN_NONE);
    llg_fork(&fj3_child_a_desc, "fj3a", F->group);
    llg_fork(&fj3_child_b_desc, "fj3b", F->group);
    F->time = llg_time();
    LLG_SELFTEST_AWAIT(1, llg_arm_join(self, F->group));
    fj3_immediate_ok = (llg_time() == F->time) && u(fj3_sig_a) == 0 &&
                       u(fj3_sig_b) == 0;
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 15));
    fj3_done_ok = u(fj3_sig_a) == 1 && u(fj3_sig_b) == 1;
    LLG_SELFTEST_FINISH();
}

// (4) wait_fork after join_none: blocks until the group completes.
static sv4_t fj4_sig_a = SV4_EMPTY, fj4_sig_b = SV4_EMPTY;
static int32_t fj4_ok;

LLG_SELFTEST_PROCESS(fj4_child_a, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 5));
    llg_ba(&fj4_sig_a, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj4_child_b, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 10));
    llg_ba(&fj4_sig_b, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj4_parent, 2) {
    LLG_SELFTEST_BEGIN(2);
    F->group = llg_fork_group_new(LLG_JOIN_NONE);
    llg_fork(&fj4_child_a_desc, "fj4a", F->group);
    llg_fork(&fj4_child_b_desc, "fj4b", F->group);
    LLG_SELFTEST_AWAIT(1, llg_arm_join(self, F->group));
    LLG_SELFTEST_AWAIT(2, llg_arm_wait_fork(self));
    fj4_ok = (llg_time() == 10) && u(fj4_sig_a) == 1 && u(fj4_sig_b) == 1;
    LLG_SELFTEST_FINISH();
}

// (5) disable_fork: a child waiting on a long delay is killed; its signal
// stays unset and the simulation ends without hanging (no $finish below: the
// run loop must terminate on its own once the killed child's wait is gone).
static sv4_t fj5_sig = SV4_EMPTY;
static int32_t fj5_ok;

LLG_SELFTEST_PROCESS(fj5_child, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 100));
    llg_ba(&fj5_sig, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj5_parent, 2) {
    LLG_SELFTEST_BEGIN(2);
    F->group = llg_fork_group_new(LLG_JOIN_NONE);
    llg_fork(&fj5_child_desc, "fj5", F->group);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 5));
    llg_disable_fork(self);
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 5));
    fj5_ok = u(fj5_sig) == 0;
    LLG_SELFTEST_DONE();
}

// (6) a killed child's pending NBA commits (S09-D8): the child records a
// non-blocking assignment, wakes the parent, then is killed before the NBA
// region runs.  fj6_sig becomes 1, and nothing the child would do later runs.
static sv4_t fj6_go = SV4_EMPTY, fj6_sig = SV4_EMPTY;
static int32_t fj6_ok;

LLG_SELFTEST_PROCESS(fj6_child, 1) {
    LLG_SELFTEST_BEGIN(1);
    llg_nba(&fj6_sig, test_temp(SV4_C(1, 1))); // pending non-blocking assignment
    llg_ba(&fj6_go, test_temp(SV4_C(1, 1)));   // wake the parent before being killed
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 2));
    llg_ba(&fj6_sig, test_temp(SV4_C(0, 1)));  // never reached
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj6_parent, 2) {
    LLG_SELFTEST_BEGIN(2);
    F->group = llg_fork_group_new(LLG_JOIN_NONE);
    llg_fork(&fj6_child_desc, "fj6", F->group);
    LLG_SELFTEST_AWAIT(1, llg_arm_edge(self, &fj6_go, 1));
    llg_disable_fork(self);
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 5));
    fj6_ok = u(fj6_sig) == 1;   // committed, and not cleared by the killed child
    LLG_SELFTEST_FINISH();
}

// (7) nested join_none: a completed child stays alive while its detached
// descendant still uses the child as its fork-group parent.
static int32_t fj7_descendant_done, fj7_ok;

LLG_SELFTEST_PROCESS(fj7_grandchild, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 2));
    fj7_descendant_done = 1;
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj7_child, 1) {
    LLG_SELFTEST_BEGIN(1);
    F->group = llg_fork_group_new(LLG_JOIN_NONE);
    llg_fork(&fj7_grandchild_desc, "fj7g", F->group);
    LLG_SELFTEST_AWAIT(1, llg_arm_join(self, F->group));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj7_parent, 3) {
    LLG_SELFTEST_BEGIN(3);
    F->group = llg_fork_group_new(LLG_JOIN);
    llg_fork(&fj7_child_desc, "fj7c", F->group);
    LLG_SELFTEST_AWAIT(1, llg_arm_join(self, F->group));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    F->flag = llg_rt_process_count() == 3;
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 2));
    fj7_ok = F->flag && fj7_descendant_done &&
             llg_rt_process_count() == 1 && llg_time() == 3;
    LLG_SELFTEST_FINISH();
}

// (8) completed fork slots are reusable across more than the process-table
// capacity when only one child is live at a time.
static int32_t fj8_count, fj8_ok;

LLG_SELFTEST_PROCESS(fj8_child, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    fj8_count++;
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(fj8_parent, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (F->index = 0; F->index < LLG_MAX_PROCS + 64; F->index++) {
        F->group = llg_fork_group_new(LLG_JOIN);
        llg_fork(&fj8_child_desc, "fj8c", F->group);
        LLG_SELFTEST_AWAIT(1, llg_arm_join(self, F->group));
    }
    fj8_ok = fj8_count == LLG_MAX_PROCS + 64;
    LLG_SELFTEST_FINISH();
}

// (9) an empty fork group is finalized even though no child can issue the
// completion callback; a following wait_fork therefore returns immediately.
static int32_t fj9_ok;

LLG_SELFTEST_PROCESS(fj9_parent, 2) {
    LLG_SELFTEST_BEGIN(2);
    F->group = llg_fork_group_new(LLG_JOIN_NONE);
    LLG_SELFTEST_AWAIT(1, llg_arm_join(self, F->group));
    F->time = llg_time();
    LLG_SELFTEST_AWAIT(2, llg_arm_wait_fork(self));
    fj9_ok = llg_time() == F->time && llg_rt_process_count() == 1;
    LLG_SELFTEST_FINISH();
}

static void test_fork_join(void) {
    // (1) fork...join, children in completion order
    llg_rt_init();
    fj1_log_n = 0;
    fj1_ok = 0;
    llg_spawn(&fj1_parent_desc, "fj1p");
    llg_rt_run();
    CHECK(fj1_ok);
    if (fj1_log_n == 3) {
        CHECK(fj1_log[0] == 5 && fj1_log[1] == 10 && fj1_log[2] == 10);
    } else {
        CHECK(fj1_log_n == 3); // log length
    }

    // (2) join_any
    llg_rt_init();
    fj2_ok = 0;
    llg_spawn(&fj2_parent_desc, "fj2p");
    llg_rt_run();
    CHECK(fj2_ok);

    // (3) join_none
    llg_rt_init();
    fj3_immediate_ok = 0;
    fj3_done_ok = 0;
    llg_spawn(&fj3_parent_desc, "fj3p");
    llg_rt_run();
    CHECK(fj3_immediate_ok);
    CHECK(fj3_done_ok);

    // (4) wait_fork after join_none
    llg_rt_init();
    fj4_ok = 0;
    llg_spawn(&fj4_parent_desc, "fj4p");
    llg_rt_run();
    CHECK(fj4_ok);

    // (5) disable_fork
    llg_rt_init();
    fj5_ok = 0;
    llg_spawn(&fj5_parent_desc, "fj5p");
    llg_rt_run();
    CHECK(fj5_ok);

    // (6) killed child's pending NBA commits
    llg_rt_init();
    fj6_ok = 0;
    llg_spawn(&fj6_parent_desc, "fj6p");
    llg_rt_run();
    CHECK(fj6_ok);

    // (7) a detached grandchild outlives its completed parent safely
    llg_rt_init();
    fj7_descendant_done = 0;
    fj7_ok = 0;
    llg_spawn(&fj7_parent_desc, "fj7p");
    llg_rt_run();
    CHECK(fj7_ok);

    // (8) cumulative children reuse completed process-table slots
    llg_rt_init();
    fj8_count = 0;
    fj8_ok = 0;
    llg_spawn(&fj8_parent_desc, "fj8p");
    llg_rt_run();
    CHECK(fj8_ok);

    // (9) an empty join_none group does not block a following wait_fork
    llg_rt_init();
    fj9_ok = 0;
    llg_spawn(&fj9_parent_desc, "fj9p");
    llg_rt_run();
    CHECK(fj9_ok);

    if (failures == 0) selftest_report(stdout, LLG_SEVERITY_INFO, 0, "fork/join: ok");
}

// ── Collapsed inout-net tests ─────────────────────────────────────────────────

// A net with one driver takes its driver's bits unresolved when the driver
// can drive both values on a wire, wand or wor net; every other single-driver
// net resolves. Either way each write must leave the net equal to the full
// resolution of its driver, the oracle here, for whole and selected writes.
static uint64_t single_driver_word(uint64_t* state) {
    *state = *state * UINT64_C(6364136223846793005) + UINT64_C(1442695040888963407);
    return *state ^ (*state >> 29);
}

static void test_single_driver_nets(void) {
    const uint32_t widths[] = { 1, 31, 64, 65, 130 };
    const int32_t modes[] = {
        LLG_RESOLVE_WIRE, LLG_RESOLVE_WAND, LLG_RESOLVE_WOR, LLG_RESOLVE_TRI0,
        LLG_RESOLVE_TRI1, LLG_RESOLVE_SUPPLY0, LLG_RESOLVE_SUPPLY1
    };
    const uint8_t strengths[][2] = {
        { LLG_STRENGTH_STRONG, LLG_STRENGTH_STRONG },
        { LLG_STRENGTH_PULL, LLG_STRENGTH_WEAK },
        { LLG_STRENGTH_HIGHZ, LLG_STRENGTH_STRONG },
        { LLG_STRENGTH_STRONG, LLG_STRENGTH_HIGHZ },
    };
    uint64_t state = 1;
    for (size_t w = 0; w < sizeof(widths) / sizeof(widths[0]); w++) {
        for (size_t m = 0; m < sizeof(modes) / sizeof(modes[0]); m++) {
            for (size_t s = 0; s < sizeof(strengths) / sizeof(strengths[0]); s++) {
                uint32_t width = widths[w];
                sv4_t cell = sv4_fill(3, width, 0);
                sv4_t* const drivers[] = { &cell };
                llg_net_driver_index_t index[1];
                int32_t scratch[1];
                llg_net_t net = { .resolved = SV4_EMPTY, .width = width,
                                  .resolution = (int8_t)modes[m], .n_drivers = 1,
                                  .drivers = drivers, .strength0 = &strengths[s][0],
                                  .strength1 = &strengths[s][1], .driver_index = index,
                                  .overlap_scratch = scratch, .index_root = -1 };
                // The start value of the undriven net (0 or 1 with a pull or
                // supply source of its own).
                sv4_replace(&net.resolved,
                            sv4_resolve_strengths((const sv4_t* const*)drivers,
                                                  &strengths[s][0], &strengths[s][1], 1,
                                                  width, 0, modes[m]));
                llg_net_index_reset(&net);
                for (int32_t step = 0; step < 12; step++) {
                    uint64_t bits[3], x[3], z[3];
                    for (int32_t limb = 0; limb < 3; limb++) {
                        bits[limb] = single_driver_word(&state);
                        // Steps alternate known values with X and Z bits.
                        x[limb] = step % 3 == 1 ? single_driver_word(&state) : 0;
                        z[limb] = step % 3 == 2 ? single_driver_word(&state) : 0;
                    }
                    if (step == 5) z[0] = z[1] = z[2] = UINT64_MAX; // all Z: no drive
                    sv4_t value = sv4_from_limbs(bits, x, z, width, 0);
                    if (step % 4 == 3 && width > 4) {
                        // Selected driver: the slot restarts from Z around it.
                        sv4_t part = sv4_part_select(value, 3, 1);
                        llg_net_write_selected(&net, 0, part,
                                               (sv4_select_plan_t[]){sv4_select_plan_part(width, 3, 1)}, 0);
                        sv4_destroy(&part);
                    } else {
                        llg_net_write(&net, 0, value);
                    }
                    sv4_destroy(&value);
                    sv4_t expected = sv4_resolve_strengths(
                        (const sv4_t* const*)drivers, &strengths[s][0], &strengths[s][1], 1,
                        width, 0, modes[m]);
                    CHECK(sv4_same(net.resolved, expected));
                    sv4_destroy(&expected);
                }
                sv4_destroy(&net.resolved);
                sv4_destroy(&cell);
            }
        }
    }
}

static void test_llg_net(void) {
    // A range result is exactly the corresponding slice of full resolution,
    // including unaligned limbs, selected driver indices and strength rules.
    {
        const uint64_t d0_bits[] = {
            UINT64_C(0x0123456789abcdef), UINT64_C(0xfedcba9876543210), 2
        };
        const uint64_t d0_x[] = { UINT64_C(0x00000000f0000000), 0, 0 };
        const uint64_t d0_z[] = { UINT64_C(0x0000f00000000000), 0, 0 };
        const uint64_t d1_bits[] = {
            UINT64_C(0xaaaaaaaaaaaaaaaa), UINT64_C(0x5555555555555555), 1
        };
        const uint64_t d1_x[] = { 0, UINT64_C(0x00000000000000f0), 0 };
        const uint64_t d1_z[] = { 0, UINT64_C(0x00000000000f0000), 0 };
        const uint64_t d2_bits[] = {
            UINT64_C(0x0f0f0f0f0f0f0f0f), UINT64_C(0xf0f0f0f0f0f0f0f0), 3
        };
        const uint64_t zero[] = { 0, 0, 0 };
        sv4_t d0 = sv4_from_limbs(d0_bits, d0_x, d0_z, 130, 0);
        sv4_t d1 = sv4_from_limbs(d1_bits, d1_x, d1_z, 130, 0);
        sv4_t d2 = sv4_from_limbs(d2_bits, zero, zero, 130, 0);
        const sv4_t* all[] = { &d0, &d1, &d2 };
        const sv4_t* subset[] = { &d0, &d2 };
        const uint8_t strength0[] = {
            LLG_STRENGTH_WEAK, LLG_STRENGTH_PULL, LLG_STRENGTH_STRONG
        };
        const uint8_t strength1[] = {
            LLG_STRENGTH_STRONG, LLG_STRENGTH_WEAK, LLG_STRENGTH_PULL
        };
        const uint8_t subset0[] = {
            LLG_STRENGTH_WEAK, LLG_STRENGTH_STRONG
        };
        const uint8_t subset1[] = {
            LLG_STRENGTH_STRONG, LLG_STRENGTH_PULL
        };
        const int32_t indices[] = { 0, 2 };
        const int32_t modes[] = {
            LLG_RESOLVE_WIRE, LLG_RESOLVE_WAND, LLG_RESOLVE_WOR,
            LLG_RESOLVE_TRI0, LLG_RESOLVE_TRI1,
            LLG_RESOLVE_SUPPLY0, LLG_RESOLVE_SUPPLY1
        };
        for (size_t mode = 0; mode < sizeof(modes) / sizeof(modes[0]); ++mode) {
            sv4_t full = sv4_resolve_strengths(
                subset, subset0, subset1, 2, 130, 0, modes[mode]);
            sv4_t expected = sv4_part_select(full, 128, 61);
            sv4_t range = sv4_resolve_strengths_range(
                all, strength0, strength1, indices, 2, 130, 61, 68, 0,
                modes[mode]);
            CHECK(sv4_same(range, expected));
            sv4_destroy(&range);
            sv4_destroy(&expected);
            sv4_destroy(&full);
        }
        sv4_destroy(&d2);
        sv4_destroy(&d1);
        sv4_destroy(&d0);
    }
    // Resolution vectors (LRM wire/tri, equal strengths, 1-bit):
    //   z+z -> z, z+0 -> 0, z+1 -> 1, 0+1 -> x, x+0 -> x, equal -> same,
    //   all-z -> z.
    {
        sv4_t d0 = SV4_Z(1), d1 = SV4_Z(1);
        llg_net_t net = { .resolved = SV4_Z(1), .width = 1,
                          .resolution = LLG_RESOLVE_WIRE, .n_drivers = 2,
                          .drivers = (sv4_t* const[]){ &d0, &d1 },
                          .strength0 = (const uint8_t[]){ 6, 6 },
                          .strength1 = (const uint8_t[]){ 6, 6 } };
        llg_net_resolve(&net);
        CHECK(sv4_same(net.resolved, test_temp(SV4_Z(1)))); // z+z -> z
        sv4_replace(&d0, SV4_C(0, 1));
        llg_net_resolve(&net);
        CHECK(sv4_same(net.resolved, test_temp(SV4_C(0, 1)))); // z+0 -> 0
        sv4_replace(&d1, SV4_C(1, 1));
        llg_net_resolve(&net);
        CHECK(sv4_same(net.resolved, test_temp(SV4_X(1)))); // 0+1 -> x
        sv4_replace(&d0, SV4_X(1));
        sv4_replace(&d1, SV4_C(0, 1));
        llg_net_resolve(&net);
        CHECK(sv4_same(net.resolved, test_temp(SV4_X(1)))); // x+0 -> x
        sv4_replace(&d0, SV4_C(1, 1));
        sv4_replace(&d1, SV4_C(1, 1));
        llg_net_resolve(&net);
        CHECK(sv4_same(net.resolved, test_temp(SV4_C(1, 1)))); // equal -> same
        sv4_replace(&d0, SV4_Z(1));
        sv4_replace(&d1, SV4_Z(1));
        llg_net_resolve(&net);
        CHECK(sv4_same(net.resolved, test_temp(SV4_Z(1)))); // all-z -> z
        sv4_destroy(&net.resolved);
        sv4_destroy(&d1);
        sv4_destroy(&d0);
    }
    // No driver -> all-Z.
    {
        llg_net_t net = { .resolved = SV4_Z(4), .width = 4,
                          .resolution = LLG_RESOLVE_WIRE, .n_drivers = 0,
                          .drivers = NULL, .strength0 = NULL,
                          .strength1 = NULL };
        llg_net_resolve(&net);
        CHECK(sv4_same(net.resolved, test_temp(SV4_Z(4))));
        sv4_destroy(&net.resolved);
    }
    // Driver-slot early-out: an unchanged slot write must not re-resolve or
    // disturb the resolved value.
    {
        sv4_t d0 = SV4_Z(8), d1 = SV4_Z(8);
        llg_net_t net = { .resolved = SV4_Z(8), .width = 8,
                          .resolution = LLG_RESOLVE_WIRE, .n_drivers = 2,
                          .drivers = (sv4_t* const[]){ &d0, &d1 },
                          .strength0 = (const uint8_t[]){ 6, 6 },
                          .strength1 = (const uint8_t[]){ 6, 6 } };
        llg_net_resolve(&net);
        sv4_t before = sv4_clone(&net.resolved);
        llg_net_write(&net, 0, test_temp(SV4_Z(8))); // same value -> early-out
        CHECK(sv4_same(net.resolved, before));
        CHECK(sv4_same(d0, test_temp(SV4_Z(8))));
        sv4_destroy(&before);
        sv4_destroy(&net.resolved);
        sv4_destroy(&d1);
        sv4_destroy(&d0);
    }
    // Write path: 0x5a onto a Z slot resolves to 0x5a; a repeat write is an
    // early-out (the resolved cell is untouched).
    {
        sv4_t d0 = SV4_Z(8), d1 = SV4_Z(8);
        llg_net_t net = { .resolved = SV4_Z(8), .width = 8,
                          .resolution = LLG_RESOLVE_WIRE, .n_drivers = 2,
                          .drivers = (sv4_t* const[]){ &d0, &d1 },
                          .strength0 = (const uint8_t[]){ 6, 6 },
                          .strength1 = (const uint8_t[]){ 6, 6 } };
        llg_net_resolve(&net);
        llg_net_write(&net, 0, test_temp(SV4_C(0x5a, 8)));
        CHECK(sv4_same(d0, test_temp(SV4_C(0x5a, 8))));
        CHECK(sv4_same(net.resolved, test_temp(SV4_C(0x5a, 8))));
        llg_net_write(&net, 0, test_temp(SV4_C(0x5a, 8)));
        CHECK(sv4_same(net.resolved, test_temp(SV4_C(0x5a, 8))));
        sv4_destroy(&net.resolved);
        sv4_destroy(&d1);
        sv4_destroy(&d0);
    }
    // Multi-bit: 0x0a + 0x0b conflicts only in bit 0 (low nibble) -> 0x0a
    // with bit 0 X, which %h prints as "0x".
    {
        sv4_t d0 = SV4_C(0x0a, 8), d1 = SV4_C(0x0b, 8);
        llg_net_t net = { .resolved = SV4_Z(8), .width = 8,
                          .resolution = LLG_RESOLVE_WIRE, .n_drivers = 2,
                          .drivers = (sv4_t* const[]){ &d0, &d1 },
                          .strength0 = (const uint8_t[]){ 6, 6 },
                          .strength1 = (const uint8_t[]){ 6, 6 } };
        llg_net_resolve(&net);
        char buf[64];
        sv4_format('h', net.resolved, buf, sizeof(buf));
        CHECK(strcmp(buf, "0X") == 0);
        sv4_destroy(&net.resolved);
        sv4_destroy(&d1);
        sv4_destroy(&d0);
    }
    // A Z driver loses to a known driver: z+0x5a -> 0x5a (already covered
    // above); a known driver loses to X: 0x5a + X -> X.
    {
        sv4_t d0 = SV4_C(0x5a, 8), d1 = SV4_X(8);
        llg_net_t net = { .resolved = SV4_Z(8), .width = 8,
                          .resolution = LLG_RESOLVE_WIRE, .n_drivers = 2,
                          .drivers = (sv4_t* const[]){ &d0, &d1 },
                          .strength0 = (const uint8_t[]){ 6, 6 },
                          .strength1 = (const uint8_t[]){ 6, 6 } };
        llg_net_resolve(&net);
        CHECK(sv4_same(net.resolved, test_temp(SV4_X(8))));
        sv4_destroy(&net.resolved);
        sv4_destroy(&d1);
        sv4_destroy(&d0);
    }
    // Indexed writes keep one interval per driver. Moving a selected driver
    // releases its old range, overlap resolution considers only intersecting
    // drivers, and an all-Z update removes the interval entirely.
    {
        sv4_t d0 = sv4_fill(3, 257, 0);
        sv4_t d1 = sv4_fill(3, 257, 0);
        sv4_t d2 = sv4_fill(3, 257, 0);
        sv4_t* const drivers[] = { &d0, &d1, &d2 };
        const uint8_t strength0[] = {
            LLG_STRENGTH_WEAK, LLG_STRENGTH_STRONG, LLG_STRENGTH_PULL
        };
        const uint8_t strength1[] = {
            LLG_STRENGTH_WEAK, LLG_STRENGTH_STRONG, LLG_STRENGTH_PULL
        };
        llg_net_driver_index_t index[3];
        int32_t scratch[3];
        llg_net_t net = { .resolved = SV4_EMPTY, .width = 257,
                          .resolution = LLG_RESOLVE_WIRE, .n_drivers = 3,
                          .drivers = drivers, .strength0 = strength0,
                          .strength1 = strength1, .driver_index = index,
                          .overlap_scratch = scratch, .index_root = -1 };
        sv4_replace(&net.resolved, sv4_fill(3, net.width, 0));
        llg_net_index_reset(&net);

        llg_net_write_selected(
            &net, 0, test_temp(SV4_C(0xf, 4)),
            (sv4_select_plan_t[]){sv4_select_plan_part(net.width, 7, 4)}, 0);
        llg_net_write_selected(
            &net, 1, test_temp(SV4_C(0, 1)),
            (sv4_select_plan_t[]){sv4_select_plan_bit(net.width, 5)}, 0);
        CHECK(sv4_same(test_temp(sv4_part_select(net.resolved, 7, 4)),
                       test_temp(SV4_C(0xd, 4))));

        // Move the weak four-bit driver across limb boundaries. The strong
        // bit remains at its own site and every released old bit returns to Z.
        llg_net_write_selected(
            &net, 0, test_temp(SV4_C(0xa, 4)),
            (sv4_select_plan_t[]){sv4_select_plan_indexed(
                net.width, test_temp(SV4_C(63, 32)), 4, 0)}, 0);
        CHECK(sv4_same(test_temp(sv4_bit_select(net.resolved, 4)),
                       test_temp(SV4_Z(1))));
        CHECK(sv4_same(test_temp(sv4_bit_select(net.resolved, 5)),
                       test_temp(SV4_C(0, 1))));
        CHECK(sv4_same(test_temp(sv4_part_select(net.resolved, 66, 63)),
                       test_temp(SV4_C(0xa, 4))));

        // A distant third driver exercises a wide net without expanding the
        // affected range to the full 257-bit value.
        llg_net_write_selected(
            &net, 2, test_temp(SV4_C(1, 1)),
            (sv4_select_plan_t[]){sv4_select_plan_bit(net.width, 256)}, 0);
        CHECK(sv4_same(test_temp(sv4_bit_select(net.resolved, 256)),
                       test_temp(SV4_C(1, 1))));
        CHECK(sv4_same(test_temp(sv4_bit_select(net.resolved, 200)),
                       test_temp(SV4_Z(1))));

        llg_net_write_selected(
            &net, 0, test_temp(SV4_Z(4)),
            (sv4_select_plan_t[]){sv4_select_plan_indexed(
                net.width, test_temp(SV4_C(63, 32)), 4, 0)}, 0);
        CHECK(sv4_same(test_temp(sv4_part_select(net.resolved, 66, 63)),
                       test_temp(SV4_Z(4))));
        // Turning off over its own range keeps the node; Z adds no drive.
        CHECK(index[0].active && index[0].low == 63 && index[0].high == 66 &&
              index[1].active && index[2].active);

        // A Z write over another range releases it.
        llg_net_write_selected(
            &net, 0, test_temp(SV4_Z(4)),
            (sv4_select_plan_t[]){sv4_select_plan_indexed(
                net.width, test_temp(SV4_C(10, 32)), 4, 0)}, 0);
        CHECK(sv4_same(test_temp(sv4_part_select(net.resolved, 66, 63)),
                       test_temp(SV4_Z(4))));
        CHECK(!index[0].active && index[1].active && index[2].active);

        sv4_destroy(&net.resolved);
        sv4_destroy(&d2);
        sv4_destroy(&d1);
        sv4_destroy(&d0);
    }
}

// ── force / release tests ─────────────────────────────────────────────────────

static sv4_t f_sig = SV4_EMPTY;

static sv4_t f_live_target = SV4_EMPTY;
static sv4_t f_live_source = SV4_EMPTY;

static void f_live_eval(sv4_t* out) {
    sv4_copy(out, &f_live_source);
}

static void test_force_live_expression(void) {
    llg_rt_init();
    sv4_replace(&f_live_target, SV4_C(0, 1));
    sv4_replace(&f_live_source, SV4_C(1, 1));
    llg_force_read_t reads[] = {{&f_live_source, NULL, 0}};
    llg_force_part_t part = {&f_live_target, NULL, 0, 0, 1, 0, 0};
    llg_force_expr_parts(&part, 1, 0, 0, f_live_eval, reads, 1);
    CHECK(u(f_live_target) == 1);
    llg_ba(&f_live_source, test_temp(SV4_C(0, 1)));
    CHECK(u(f_live_target) == 0);
    llg_release_parts(&part, 1, 0, 0);
    CHECK(u(f_live_target) == 0);
}

static sv4_t f_other_source = SV4_EMPTY;

static void f_other_eval(sv4_t* out) {
    sv4_copy(out, &f_other_source);
}

static void test_force_source_active(void) {
    // An effectful force site's guard evaluates only while some live binding
    // still reads its hidden source: release and replacement both end it.
    llg_rt_init();
    sv4_replace(&f_live_target, SV4_C(0, 1));
    sv4_replace(&f_live_source, SV4_C(1, 1));
    sv4_replace(&f_other_source, SV4_C(0, 1));
    llg_force_read_t reads[] = {{&f_live_source, NULL, 0}};
    llg_force_read_t other_reads[] = {{&f_other_source, NULL, 0}};
    llg_force_part_t part = {&f_live_target, NULL, 0, 0, 1, 0, 0};
    CHECK(!llg_force_source_active(&f_live_source, NULL));
    llg_force_expr_parts(&part, 1, 0, 0, f_live_eval, reads, 1);
    CHECK(llg_force_source_active(&f_live_source, NULL));
    CHECK(!llg_force_source_active(&f_other_source, NULL));
    llg_force_expr_parts(&part, 1, 0, 0, f_other_eval, other_reads, 1);
    CHECK(!llg_force_source_active(&f_live_source, NULL));
    CHECK(llg_force_source_active(&f_other_source, NULL));
    llg_release_parts(&part, 1, 0, 0);
    CHECK(!llg_force_source_active(&f_other_source, NULL));
}

static void test_force_release(void) {
    // A procedural variable retains the currently forced value on release.
    llg_rt_init();
    sv4_replace(&f_sig, SV4_C(0x11, 8));
    llg_force(&f_sig, test_temp(SV4_C(0xff, 8)));
    CHECK(u(f_sig) == 0xff);
    llg_ba(&f_sig, test_temp(SV4_C(0x22, 8))); // dropped while forced
    CHECK(u(f_sig) == 0xff);
    llg_release(&f_sig);
    CHECK(u(f_sig) == 0xff); // no stale pre-force value is restored

    // force twice: the second force replaces the live value and release keeps
    // that replacement.
    llg_rt_init();
    sv4_replace(&f_sig, SV4_C(0x11, 8));
    llg_force(&f_sig, test_temp(SV4_C(0xaa, 8)));
    llg_force(&f_sig, test_temp(SV4_C(0xbb, 8)));
    CHECK(u(f_sig) == 0xbb);
    llg_ba(&f_sig, test_temp(SV4_C(0xcc, 8))); // still dropped
    CHECK(u(f_sig) == 0xbb);
    llg_release(&f_sig);
    CHECK(u(f_sig) == 0xbb); // the latest forced value is retained

    // releasing an unforced signal is a no-op (LRM 10.6.2)
    llg_rt_init();
    sv4_replace(&f_sig, SV4_C(0x55, 8));
    llg_release(&f_sig);
    CHECK(u(f_sig) == 0x55);

    if (failures == 0) selftest_report(stdout, LLG_SEVERITY_INFO, 0, "force/release: ok");
}

// NBA to a forced target is dropped at commit: the writer forces x, records
// `x <= 8'h5a`, and the NBA region must NOT overwrite the forced value.
static sv4_t f_nba_sig = SV4_EMPTY;
static int32_t f_nba_ok;

LLG_SELFTEST_PROCESS(f_nba_writer, 1) {
    LLG_SELFTEST_BEGIN(1);
    llg_force(&f_nba_sig, test_temp(SV4_C(0xff, 8)));
    llg_nba(&f_nba_sig, test_temp(SV4_C(0x5a, 8)));
    // The NBA region commits before t=1.
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    f_nba_ok = u(f_nba_sig) == 0xff;
    LLG_SELFTEST_FINISH();
}

// A shadow commits once, at the position of its target's first changing
// update among the queued updates, with the value of the last: the waiters
// of four targets updated in one batch wake in the order of those first
// updates, the order that queueing each update as a record gives. A selected
// update copies the target first; an out-of-range one writes nothing.
static sv4_t sh_sig_a = SV4_EMPTY, sh_sig_b = SV4_EMPTY, sh_sig_c = SV4_EMPTY;
static sv4_t sh_sig_m = SV4_EMPTY, sh_sig_p = SV4_EMPTY;
static llg_nba_shadow_t sh_a = {.target = &sh_sig_a};
static llg_nba_shadow_t sh_b = {.target = &sh_sig_b};
static llg_nba_shadow_t sh_c = {.target = &sh_sig_c};
static char sh_log[8];
static int32_t sh_log_n;
static int32_t sh_issue_ok, sh_commit_ok;

#define SH_WAITER(name, signal, mark)                                          \
    LLG_SELFTEST_PROCESS(name, 1) {                                            \
        LLG_SELFTEST_BEGIN(1);                                                 \
        LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&signal}, 1));      \
        if (sh_log_n < (int32_t)sizeof sh_log) sh_log[sh_log_n++] = mark;      \
        LLG_SELFTEST_DONE();                                                   \
    }
SH_WAITER(sh_wait_a, sh_sig_a, 'a')
SH_WAITER(sh_wait_b, sh_sig_b, 'b')
SH_WAITER(sh_wait_m, sh_sig_m, 'm')
SH_WAITER(sh_wait_p, sh_sig_p, 'p')
#undef SH_WAITER

LLG_SELFTEST_PROCESS(sh_producer, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_nba_after(&sh_sig_p, test_temp(SV4_C(1, 8)), 0);
    llg_nba_shadow_v(&sh_a, sh_a.target, 1, 0, 8, 0);
    llg_nba_after(&sh_sig_m, test_temp(SV4_C(2, 8)), 0);
    llg_nba_shadow_v(&sh_b, sh_b.target, 3, 0, 8, 0);
    llg_nba_shadow_v(&sh_a, sh_a.target, 4, 0, 8, 0);
    llg_nba_shadow_selected(&sh_c, test_temp(SV4_C(1, 1)), (sv4_select_plan_t[]){sv4_select_plan_bit(8, 0)}, 0);
    llg_nba_shadow_selected(&sh_c, test_temp(SV4_C(1, 1)), (sv4_select_plan_t[]){sv4_select_plan_bit(8, 1)}, 0);
    llg_nba_shadow_selected(&sh_c, test_temp(SV4_C(1, 1)), (sv4_select_plan_t[]){sv4_select_plan_bit(8, 9)}, 0);
    // Reads before the commit see the old values.
    sh_issue_ok = u(sh_sig_a) == 0 && u(sh_sig_b) == 0 && u(sh_sig_c) == 0xf0 &&
                  sh_a.next != NULL && sh_c.next != NULL;
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    sh_commit_ok = u(sh_sig_a) == 4 && u(sh_sig_b) == 3 && u(sh_sig_c) == 0xf3 &&
                   u(sh_sig_m) == 2 && u(sh_sig_p) == 1 && sh_a.next == NULL &&
                   sh_b.next == NULL && sh_c.next == NULL;
    LLG_SELFTEST_FINISH();
}

LLG_SELFTEST_PROCESS(sh_finisher, 0) {
    LLG_SELFTEST_BEGIN(0);
    llg_nba_shadow(&sh_a, test_temp_at(SV4_C(9, 8)));
    llg_nba_shadow_v(&sh_b, sh_b.target, 9, 0, 8, 0);
    LLG_SELFTEST_FINISH();
}

// Many storage rows at once: the odd signals are written first and their
// waiters leave, so their rows leave the index while the rows of the even
// signals stay untouched; then the even signals are written twice. The rows
// are indexed (no storage span), linked (the signals noted as static storage
// before anything waits), or indexed first and then linked: the span is
// noted once every waiter is armed, and the next row created, that of a
// value watch, moves their rows to their links, where a watch of one of them
// joins its row; the runtime's cleanup drops both watches.
enum { WS_SIGNALS = 300 };
static sv4_t ws_sig[WS_SIGNALS];
static int32_t ws_wakes[WS_SIGNALS];
static int32_t ws_next_id;
static int32_t ws_mode;
static sv4_t ws_watched = SV4_EMPTY;
static int32_t ws_watch_hits;

static void ws_watch(const void* key) {
    if (key == &ws_watched || key == &ws_sig[1]) ws_watch_hits++;
}

LLG_SELFTEST_PROCESS(ws_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    F->index = ws_next_id++;
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&ws_sig[F->index]}, 1));
        ws_wakes[F->index]++;
        if (F->index & 1) LLG_SELFTEST_DONE();
    }
}

LLG_SELFTEST_PROCESS(ws_writer, 4) {
    LLG_SELFTEST_BEGIN(4);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    if (ws_mode == 2) {
        llg_storage_span(ws_sig, sizeof ws_sig);
        llg_value_watch_add_at_check(&ws_watched);
        llg_value_watch_add_at_check(&ws_sig[1]);
        llg_ba(&ws_watched, test_temp(SV4_C(1, 8)));
    }
    for (F->index = 1; F->index < WS_SIGNALS; F->index += 2)
        llg_ba(&ws_sig[F->index], test_temp(SV4_C(1, 8)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    for (F->index = 0; F->index < WS_SIGNALS; F->index += 2)
        llg_ba(&ws_sig[F->index], test_temp(SV4_C(1, 8)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    for (F->index = 0; F->index < WS_SIGNALS; F->index += 2)
        llg_ba(&ws_sig[F->index], test_temp(SV4_C(2, 8)));
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    LLG_SELFTEST_FINISH();
}

static void test_wait_source_rows(void) {
    llg_value_watch_hook(ws_watch);
    for (ws_mode = 0; ws_mode < 3; ws_mode++) {
        llg_rt_init();
        ws_next_id = 0;
        ws_watch_hits = 0;
        sv4_replace(&ws_watched, SV4_C(0, 8));
        for (int32_t i = 0; i < WS_SIGNALS; i++) {
            ws_sig[i] = (sv4_t)SV4_EMPTY;
            sv4_replace(&ws_sig[i], SV4_C(0, 8));
            ws_wakes[i] = 0;
        }
        if (ws_mode == 1) llg_storage_span(ws_sig, sizeof ws_sig);
        for (int32_t i = 0; i < WS_SIGNALS; i++) llg_spawn(&ws_waiter_desc, "ws");
        llg_spawn(&ws_writer_desc, "ws-writer");
        llg_rt_run();
        int32_t ok = 1;
        for (int32_t i = 0; i < WS_SIGNALS; i++) ok &= ws_wakes[i] == ((i & 1) ? 1 : 2);
        CHECK(ok);
        CHECK(ws_watch_hits == (ws_mode == 2 ? 2 : 0));
        for (int32_t i = 0; i < WS_SIGNALS; i++) sv4_destroy(&ws_sig[i]);
        llg_rt_cleanup();
    }
    llg_value_watch_hook(NULL);
    sv4_destroy(&ws_watched);
}

// Narrow records (dependencies.c): a waiter of a narrow signal sees one
// change per turn, none for a change undone in the turn; a marker bound and
// a value watch added while the record is open make it a full record in
// place, so the marker fires and the watch runs at the check, and the
// waiters keep their order.
static sv4_t nr_sig = SV4_EMPTY, nr_other = SV4_EMPTY, nr_marker = SV4_EMPTY;
static char nr_log[16];
static int32_t nr_n, nr_watch_hits;

static void nr_note(char id) {
    if (nr_n < (int32_t)sizeof(nr_log) - 1) nr_log[nr_n++] = id;
}

static void nr_watch(const void* key) {
    if (key == &nr_other) nr_watch_hits++;
}

LLG_SELFTEST_PROCESS(nr_sig_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&nr_sig}, 1));
        nr_note('s');
    }
}

LLG_SELFTEST_PROCESS(nr_other_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&nr_other}, 1));
        nr_note('o');
    }
}

LLG_SELFTEST_PROCESS(nr_marker_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    for (;;) {
        LLG_SELFTEST_AWAIT(1, llg_arm_any_dependencies(
            self, (llg_wait_dependency_t[]){{.sig = &nr_marker}}, 1));
        nr_note('m');
    }
}

LLG_SELFTEST_PROCESS(nr_writer, 4) {
    LLG_SELFTEST_BEGIN(4);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    // Undone in the turn: nothing wakes.
    llg_ba(&nr_sig, test_temp(SV4_C(1, 8)));
    llg_ba(&nr_sig, test_temp(SV4_C(0, 8)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    nr_note('|');
    // Bound while open: the marker's waiter wakes after the signal's.
    llg_ba(&nr_other, test_temp(SV4_C(3, 8)));
    llg_ba(&nr_sig, test_temp(SV4_C(1, 8)));
    llg_dependency_bind(&nr_sig, &nr_marker);
    llg_ba(&nr_sig, test_temp(SV4_C(2, 8)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    nr_note('|');
    // Watched while open: the watch runs once, at the check.
    llg_ba(&nr_other, test_temp(SV4_C(4, 8)));
    llg_value_watch_add_at_check(&nr_other);
    llg_ba(&nr_other, test_temp(SV4_C(5, 8)));
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    LLG_SELFTEST_FINISH();
}

static void test_narrow_records(void) {
    llg_rt_init();
    llg_value_watch_hook(nr_watch);
    sv4_replace(&nr_sig, SV4_C(0, 8));
    sv4_replace(&nr_other, SV4_C(0, 8));
    sv4_replace(&nr_marker, SV4_C(0, 1));
    nr_n = 0;
    nr_watch_hits = 0;
    llg_spawn(&nr_sig_waiter_desc, "nr-sig");
    llg_spawn(&nr_other_waiter_desc, "nr-other");
    llg_spawn(&nr_marker_waiter_desc, "nr-marker");
    llg_spawn(&nr_writer_desc, "nr-writer");
    llg_rt_run();
    nr_log[nr_n] = '\0';
    CHECK(strcmp(nr_log, "|osm|o") == 0);
    CHECK(nr_watch_hits == 1);
    if (strcmp(nr_log, "|osm|o") != 0 || nr_watch_hits != 1)
        selftest_report(stderr, LLG_SEVERITY_INFO, __LINE__, "narrow records: %s, %" PRId32 " watch hits",
                        nr_log, nr_watch_hits);
    llg_value_watch_hook(NULL);
    llg_rt_cleanup();
    sv4_destroy(&nr_sig);
    sv4_destroy(&nr_other);
    sv4_destroy(&nr_marker);
}

// Row links at scale: 100,003 cells noted as static storage, a value watch
// (a row each) on every third, then on every sixth after half of them are
// removed; each write of a cell outside a turn reaches the watch of its own
// cell alone. The watches left end with the runtime.
enum { RL_CELLS = 100003 };
static sv4_t rl_cells[RL_CELLS];
static int32_t rl_hits;

static void rl_watch(const void* key) {
    const sv4_t* cell = (const sv4_t*)key;
    if (cell >= rl_cells && cell < rl_cells + RL_CELLS && (cell - rl_cells) % 3 == 0) rl_hits++;
}

static int32_t rl_write_all(uint64_t value) {
    rl_hits = 0;
    for (int32_t i = 0; i < RL_CELLS; i++) llg_ba(&rl_cells[i], test_temp(SV4_C(value, 8)));
    return rl_hits;
}

static void test_row_links_scale(void) {
    llg_rt_init();
    llg_value_watch_hook(rl_watch);
    llg_storage_span(rl_cells, sizeof rl_cells);
    for (int32_t i = 0; i < RL_CELLS; i++) {
        rl_cells[i] = (sv4_t)SV4_EMPTY;
        sv4_replace(&rl_cells[i], SV4_C(0, 8));
    }
    for (int32_t i = 0; i < RL_CELLS; i += 3) llg_value_watch_add_at_check(&rl_cells[i]);
    CHECK(rl_write_all(1) == (RL_CELLS + 2) / 3);
    for (int32_t i = 3; i < RL_CELLS; i += 6) llg_value_watch_remove_at_check(&rl_cells[i]);
    CHECK(rl_write_all(2) == (RL_CELLS + 5) / 6);
    for (int32_t i = 3; i < RL_CELLS; i += 6) llg_value_watch_add_at_check(&rl_cells[i]);
    CHECK(rl_write_all(3) == (RL_CELLS + 2) / 3);
    llg_rt_cleanup();
    llg_value_watch_hook(NULL);
    for (int32_t i = 0; i < RL_CELLS; i++) sv4_destroy(&rl_cells[i]);
}

// Updates that leave their target as it is hold nothing and take no
// position; a later update of the batch that changes the target commits at
// its own position, after the updates issued in between, also when two such
// changes come in the reverse order of the unchanged first updates. A time
// step whose updates change nothing has nothing to commit.
static sv4_t un_sig[7] = {SV4_EMPTY, SV4_EMPTY, SV4_EMPTY, SV4_EMPTY,
                          SV4_EMPTY, SV4_EMPTY, SV4_EMPTY};
static llg_nba_shadow_t un_sh[7] = {{.target = &un_sig[0]}, {.target = &un_sig[1]},
                                    {.target = &un_sig[2]}, {.target = &un_sig[3]},
                                    {.target = &un_sig[4]}, {.target = &un_sig[5]},
                                    {.target = &un_sig[6]}};
static sv4_t un_rec_p = SV4_EMPTY, un_rec_q = SV4_EMPTY;
static char un_log[24];
static int32_t un_log_n;
static int32_t un_issue_ok, un_skip_ok, un_commit_ok;

#define UN_WAITER(name, signal, mark)                                          \
    LLG_SELFTEST_PROCESS(name, 1) {                                            \
        LLG_SELFTEST_BEGIN(1);                                                 \
        for (;;) {                                                             \
            LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&signal}, 1));  \
            if (un_log_n < (int32_t)sizeof un_log) un_log[un_log_n++] = mark;  \
        }                                                                      \
    }
UN_WAITER(un_wait_a, un_sig[0], 'a')
UN_WAITER(un_wait_b, un_sig[1], 'b')
UN_WAITER(un_wait_c, un_sig[2], 'c')
UN_WAITER(un_wait_d, un_sig[3], 'd')
UN_WAITER(un_wait_e, un_sig[4], 'e')
UN_WAITER(un_wait_x, un_sig[5], 'x')
UN_WAITER(un_wait_w, un_sig[6], 'w')
UN_WAITER(un_wait_p, un_rec_p, 'p')
UN_WAITER(un_wait_q, un_rec_q, 'q')
#undef UN_WAITER

LLG_SELFTEST_PROCESS(un_producer, 4) {
    LLG_SELFTEST_BEGIN(4);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    // Narrow updates by their words, X included; the wide one by descriptor.
    llg_nba_shadow_v(&un_sh[0], un_sh[0].target, 0, 0, 8, 0);
    llg_nba_after(&un_rec_p, test_temp(SV4_C(1, 8)), 0);
    llg_nba_shadow_v(&un_sh[1], un_sh[1].target, 3, 0, 8, 0);
    llg_nba_shadow_v(&un_sh[3], un_sh[3].target, 0, 0, 8, 0);
    llg_nba_shadow_v(&un_sh[4], un_sh[4].target, 0, 0, 8, 0);
    llg_nba_shadow_selected(&un_sh[2], test_temp(SV4_C(0, 1)), (sv4_select_plan_t[]){sv4_select_plan_bit(8, 0)}, 0);
    llg_nba_shadow_v(&un_sh[5], un_sh[5].target, 0xff, 0xff, 8, 0);
    llg_nba_shadow(&un_sh[6], test_temp_at(SV4_C(0x5a5a5a5a5aULL, 100)));
    // Only `b` holds an update.
    un_skip_ok = un_sh[1].next != NULL && un_sh[0].next == NULL && un_sh[2].next == NULL &&
                 un_sh[3].next == NULL && un_sh[4].next == NULL && un_sh[5].next == NULL &&
                 un_sh[6].next == NULL && u(un_sig[0]) == 0;
    llg_nba_shadow_v(&un_sh[0], un_sh[0].target, 4, 0, 8, 0);
    llg_nba_shadow_v(&un_sh[4], un_sh[4].target, 5, 0, 8, 0);
    llg_nba_shadow_v(&un_sh[3], un_sh[3].target, 6, 0, 8, 0);
    llg_nba_shadow_selected(&un_sh[2], test_temp(SV4_C(1, 1)), (sv4_select_plan_t[]){sv4_select_plan_bit(8, 1)}, 0);
    llg_nba_shadow(&un_sh[6], test_temp_at(SV4_C(1, 100)));
    un_issue_ok = u(un_sig[0]) == 0 && u(un_sig[3]) == 0;
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    un_commit_ok = u(un_sig[0]) == 4 && u(un_sig[1]) == 3 && u(un_sig[2]) == 2 &&
                   u(un_sig[3]) == 6 && u(un_sig[4]) == 5 && u(un_sig[6]) == 1 &&
                   un_sh[0].next == NULL && un_sh[2].next == NULL;
    // Time 2: unchanged updates only, so the NBA region has nothing to
    // commit; at time 3 a record and then a change of `a`.
    llg_nba_shadow_v(&un_sh[0], un_sh[0].target, 4, 0, 8, 0);
    llg_nba_shadow_v(&un_sh[5], un_sh[5].target, 0xff, 0xff, 8, 0);
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    llg_nba_after(&un_rec_q, test_temp(SV4_C(1, 8)), 0);
    llg_nba_shadow_v(&un_sh[0], un_sh[0].target, 7, 0, 8, 0);
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    LLG_SELFTEST_FINISH();
}

static void test_nba_shadows_unchanged(void) {
    llg_rt_init();
    for (int32_t i = 0; i < 7; ++i)
        sv4_replace(&un_sig[i], i == 5 ? sv4_x(8, 0) : i == 6 ? SV4_C(0x5a5a5a5a5aULL, 100)
                                                             : SV4_C(0, 8));
    sv4_replace(&un_rec_p, SV4_C(0, 8));
    sv4_replace(&un_rec_q, SV4_C(0, 8));
    un_log_n = 0;
    un_issue_ok = un_skip_ok = un_commit_ok = 0;
    llg_spawn(&un_wait_a_desc, "una");
    llg_spawn(&un_wait_b_desc, "unb");
    llg_spawn(&un_wait_c_desc, "unc");
    llg_spawn(&un_wait_d_desc, "und");
    llg_spawn(&un_wait_e_desc, "une");
    llg_spawn(&un_wait_x_desc, "unx");
    llg_spawn(&un_wait_w_desc, "unw");
    llg_spawn(&un_wait_p_desc, "unp");
    llg_spawn(&un_wait_q_desc, "unq");
    llg_spawn(&un_producer_desc, "unprod");
    llg_rt_run();
    CHECK(un_skip_ok);
    CHECK(un_issue_ok);
    CHECK(un_commit_ok);
    // Time 1 in the order of the changing updates: p, b, a, e, d, c, w;
    // time 3: q, a.
    CHECK(un_log_n == 9 && memcmp(un_log, "pbaedcwqa", 9) == 0);
    for (int32_t i = 0; i < 7; ++i) {
        llg_nba_shadow_destroy(&un_sh[i]);
        sv4_destroy(&un_sig[i]);
    }
    sv4_destroy(&un_rec_p);
    sv4_destroy(&un_rec_q);
}

// A shadow's commit takes its target's row from the shadow while no row has
// been created or freed since it looked: a waiter that arms after a commit
// that found no row wakes on the next commit, and after that waiter's row is
// freed and reused for another signal (the pool hands it out again), a
// commit wakes only its own target's waiters.
static sv4_t rc_sig = SV4_EMPTY, rc_other = SV4_EMPTY;
static llg_nba_shadow_t rc_shadow = {.target = &rc_sig};
static char rc_log[8];
static int32_t rc_log_n;
static uint64_t rc_other_woke;

LLG_SELFTEST_PROCESS(rc_waiter_sig, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 2));
    LLG_SELFTEST_AWAIT(2, llg_arm_any(self, (sv4_t*[]){&rc_sig}, 1));
    if (rc_log_n < (int32_t)sizeof rc_log) rc_log[rc_log_n++] = (char)('0' + u(rc_sig));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(rc_waiter_other, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 3));
    LLG_SELFTEST_AWAIT(2, llg_arm_any(self, (sv4_t*[]){&rc_other}, 1));
    rc_other_woke = llg_time();
    if (rc_log_n < (int32_t)sizeof rc_log) rc_log[rc_log_n++] = 'o';
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(rc_producer, 5) {
    LLG_SELFTEST_BEGIN(5);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_nba_shadow(&rc_shadow, test_temp_at(SV4_C(1, 8)));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    llg_nba_shadow(&rc_shadow, test_temp_at(SV4_C(2, 8)));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    llg_nba_shadow(&rc_shadow, test_temp_at(SV4_C(3, 8)));
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 1));
    llg_ba(&rc_other, test_temp(SV4_C(1, 8)));
    LLG_SELFTEST_AWAIT(5, llg_arm_time(self, 1));
    LLG_SELFTEST_FINISH();
}

static void test_nba_shadow_rows(void) {
    // The second lifetime links the rows of both signals (storage span), the
    // third indexes them again.
    for (int32_t lifetime = 0; lifetime < 3; ++lifetime) {
        llg_rt_init();
        if (lifetime == 1) {
            llg_storage_span(&rc_sig, sizeof rc_sig);
            llg_storage_span(&rc_other, sizeof rc_other);
        }
        sv4_replace(&rc_sig, SV4_C(0, 8));
        sv4_replace(&rc_other, SV4_C(0, 8));
        rc_log_n = 0;
        rc_other_woke = 0;
        llg_spawn(&rc_waiter_sig_desc, "rc-sig");
        llg_spawn(&rc_waiter_other_desc, "rc-other");
        llg_spawn(&rc_producer_desc, "rc-producer");
        llg_rt_run();
        // A second lifetime starts with the shadow's row from the first.
        CHECK(rc_log_n == 2 && memcmp(rc_log, "2o", 2) == 0);
        CHECK(rc_other_woke == 4 && u(rc_sig) == 3);
    }
    llg_nba_shadow_destroy(&rc_shadow);
    sv4_destroy(&rc_sig);
    sv4_destroy(&rc_other);
}

// The shadows of an array's cells are scalar shadows on the same list: each
// cell is written once, at its first changing update's position among the
// queued updates and the other shadows, with its last value; a selected
// update copies the cell first; a cell no changing update reaches keeps an
// untouched entry.
static sv4_t es_cells[4] = {SV4_EMPTY, SV4_EMPTY, SV4_EMPTY, SV4_EMPTY};
static llg_nba_shadow_t es_shadows[4];
static sv4_t es_sig_a = SV4_EMPTY, es_sig_p = SV4_EMPTY;
static llg_nba_shadow_t es_a = {.target = &es_sig_a};
static char es_log[8];
static int32_t es_log_n;
static int32_t es_issue_ok, es_commit_ok;

#define ES_WAITER(name, signal, mark)                                          \
    LLG_SELFTEST_PROCESS(name, 1) {                                            \
        LLG_SELFTEST_BEGIN(1);                                                 \
        LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&signal}, 1));      \
        if (es_log_n < (int32_t)sizeof es_log) es_log[es_log_n++] = mark;      \
        LLG_SELFTEST_DONE();                                                   \
    }
ES_WAITER(es_wait_0, es_cells[0], '0')
ES_WAITER(es_wait_1, es_cells[1], '1')
ES_WAITER(es_wait_2, es_cells[2], '2')
ES_WAITER(es_wait_a, es_sig_a, 'a')
ES_WAITER(es_wait_p, es_sig_p, 'p')
#undef ES_WAITER

LLG_SELFTEST_PROCESS(es_producer, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_nba_after(&es_sig_p, test_temp(SV4_C(1, 8)), 0);
    llg_nba_element_shadow_v(&es_shadows[2], &es_cells[2], 5, 0, 8, 0);
    llg_nba_shadow_v(&es_a, es_a.target, 1, 0, 8, 0);
    llg_nba_element_shadow(&es_shadows[0], &es_cells[0], test_temp_at(SV4_C(7, 8)));
    llg_nba_element_shadow_v(&es_shadows[2], &es_cells[2], 6, 0, 8, 0);
    llg_nba_element_shadow_v(&es_shadows[3], &es_cells[3], 0, 0, 8, 0);
    llg_nba_element_shadow_selected(&es_shadows[1], &es_cells[1], test_temp(SV4_C(1, 1)),
                                    (sv4_select_plan_t[]){sv4_select_plan_bit(8, 3)}, 0);
    // Reads before the commit see the old values.
    es_issue_ok = u(es_cells[0]) == 0 && u(es_cells[1]) == 0xf0 && u(es_cells[2]) == 0 &&
                  es_shadows[2].next != NULL && es_shadows[3].target == NULL;
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    es_commit_ok = u(es_cells[0]) == 7 && u(es_cells[1]) == 0xf8 && u(es_cells[2]) == 6 &&
                   u(es_cells[3]) == 0 && u(es_sig_a) == 1 && u(es_sig_p) == 1 &&
                   es_shadows[0].next == NULL && es_shadows[1].next == NULL &&
                   es_shadows[2].next == NULL && es_shadows[3].target == NULL;
    LLG_SELFTEST_FINISH();
}

static void test_nba_element_shadows(void) {
    llg_rt_init();
    for (int32_t cell = 0; cell < 4; ++cell)
        sv4_replace(&es_cells[cell], SV4_C(cell == 1 ? 0xf0 : 0, 8));
    sv4_replace(&es_sig_a, SV4_C(0, 8));
    sv4_replace(&es_sig_p, SV4_C(0, 8));
    es_log_n = 0;
    es_issue_ok = es_commit_ok = 0;
    llg_spawn(&es_wait_0_desc, "es0");
    llg_spawn(&es_wait_1_desc, "es1");
    llg_spawn(&es_wait_2_desc, "es2");
    llg_spawn(&es_wait_a_desc, "esa");
    llg_spawn(&es_wait_p_desc, "esp");
    llg_spawn(&es_producer_desc, "esw");
    llg_rt_run();
    CHECK(es_issue_ok);
    CHECK(es_commit_ok);
    CHECK(es_log_n == 5 && memcmp(es_log, "p2a01", 5) == 0);
    llg_nba_shadows_destroy(es_shadows, 4);
    llg_nba_shadow_destroy(&es_a);
    for (int32_t cell = 0; cell < 4; ++cell) sv4_destroy(&es_cells[cell]);
    sv4_destroy(&es_sig_a);
    sv4_destroy(&es_sig_p);
}

// An unobserved local stores by its words: the type's shape stays, every
// plane is replaced, X and Z included.
static void test_local_words(void) {
    llg_rt_init();
    sv4_t local = SV4_EMPTY;
    sv4_replace(&local, sv4_x(8, 1));
    llg_ba_local_v(&local, 0x85, 0);
    llg_sv4_vpi_word_t word = llg_sv4_vpi_word(local, 0);
    CHECK(llg_sv4_width(local) == 8 && llg_sv4_signed(local) && word.aval == 0x85 &&
          word.bval == 0);
    llg_ba_local_v(&local, 0xf1, 0x30);
    word = llg_sv4_vpi_word(local, 0);
    CHECK(llg_sv4_width(local) == 8 && llg_sv4_signed(local) && word.aval == 0xf1 &&
          word.bval == 0x30);
    sv4_destroy(&local);
}

static void test_nba_shadows(void) {
    llg_rt_init();
    sv4_replace(&sh_sig_a, SV4_C(0, 8));
    sv4_replace(&sh_sig_b, SV4_C(0, 8));
    sv4_replace(&sh_sig_c, SV4_C(0xf0, 8));
    sv4_replace(&sh_sig_m, SV4_C(0, 8));
    sv4_replace(&sh_sig_p, SV4_C(0, 8));
    sh_log_n = 0;
    sh_issue_ok = sh_commit_ok = 0;
    llg_spawn(&sh_wait_a_desc, "sha");
    llg_spawn(&sh_wait_b_desc, "shb");
    llg_spawn(&sh_wait_m_desc, "shm");
    llg_spawn(&sh_wait_p_desc, "shp");
    llg_spawn(&sh_producer_desc, "shw");
    llg_rt_run();
    CHECK(sh_issue_ok);
    CHECK(sh_commit_ok);
    CHECK(sh_log_n == 4 && memcmp(sh_log, "pamb", 4) == 0);

    // A run that ends with a shadow held commits nothing; the cleanup at
    // its end unlinks the shadow.
    llg_rt_init();
    sv4_replace(&sh_sig_a, SV4_C(0, 8));
    sv4_replace(&sh_sig_b, SV4_C(0, 8));
    llg_spawn(&sh_finisher_desc, "shf");
    llg_rt_run();
    CHECK(sh_a.next == NULL && u(sh_sig_a) == 0);
    CHECK(sh_b.next == NULL && u(sh_sig_b) == 0);
    llg_nba_shadow_destroy(&sh_a);
    llg_nba_shadow_destroy(&sh_b);
    llg_nba_shadow_destroy(&sh_c);
    sv4_destroy(&sh_sig_a);
    sv4_destroy(&sh_sig_b);
    sv4_destroy(&sh_sig_c);
    sv4_destroy(&sh_sig_m);
    sv4_destroy(&sh_sig_p);
}

static void test_force_nba_dropped(void) {
    llg_rt_init();
    sv4_replace(&f_nba_sig, SV4_C(0, 8));
    f_nba_ok = 0;
    llg_spawn(&f_nba_writer_desc, "fnba");
    llg_rt_run();
    CHECK(f_nba_ok);
}

// A `wait_any` on the signal fires when `force` writes the forced value.
static sv4_t f_wait_sig = SV4_EMPTY;
static int32_t f_wait_woken;
static uint64_t f_wait_seen;

LLG_SELFTEST_PROCESS(f_wait_consumer, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_any(self, (sv4_t*[]){&f_wait_sig}, 1));
    f_wait_woken = 1;
    f_wait_seen = u(f_wait_sig);
    LLG_SELFTEST_FINISH();
}

LLG_SELFTEST_PROCESS(f_wait_producer, 1) {
    LLG_SELFTEST_BEGIN(1);
    // Let the consumer register its wait first.
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    llg_force(&f_wait_sig, test_temp(SV4_C(0xaa, 8)));
    LLG_SELFTEST_DONE();
}

static void test_force_wakes_waiters(void) {
    llg_rt_init();
    sv4_replace(&f_wait_sig, SV4_C(0, 8));
    f_wait_woken = 0;
    f_wait_seen = 0;
    llg_spawn(&f_wait_consumer_desc, "fwc");
    llg_spawn(&f_wait_producer_desc, "fwp");
    llg_rt_run();
    CHECK(f_wait_woken);
    CHECK(f_wait_seen == 0xaa);
}

// Boundary probe run by a separate Rust subprocess test: the first delay
// reaches the largest scheduler timestamp and the second must terminate with
// the runtime's explicit overflow diagnostic instead of wrapping to zero.
LLG_SELFTEST_PROCESS(time_overflow_proc, 2) {
    LLG_SELFTEST_BEGIN(2);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, UINT64_MAX));
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    LLG_SELFTEST_DONE();
}

static llg_inertial_t* inertial_handle;
static sv4_t inertial_target = SV4_EMPTY;

LLG_SELFTEST_PROCESS(inertial_producer, 0) {
    LLG_SELFTEST_BEGIN(0);
    llg_inertial_assign(&inertial_handle, &inertial_target, test_temp(SV4_C(1, 1)), 2, 2, 2);
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(inertial_observer, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 3));
    CHECK(sv4_same(inertial_target, test_temp(SV4_C(1, 1))));
    LLG_SELFTEST_FINISH();
}

static void test_inertial_lifetime(void) {
    for (int32_t run = 0; run < 2; run++) {
        llg_rt_init();
        sv4_replace(&inertial_target, sv4_x(1, 0));
        llg_spawn(&inertial_producer_desc, "inertial-producer");
        llg_spawn(&inertial_observer_desc, "inertial-observer");
        llg_rt_run();
        CHECK(inertial_handle == NULL);
    }
    llg_rt_init();
    sv4_replace(&inertial_target, sv4_x(1, 0));
    llg_inertial_assign(&inertial_handle, &inertial_target, test_temp(SV4_C(0, 1)), 100, 100, 100);
    CHECK(inertial_handle != NULL);
    llg_rt_init();
    CHECK(inertial_handle == NULL);
    llg_rt_cleanup();
}

// Module paths: a two-bit source `a`, a one-bit destination net `y`, the
// parallel path a[0] => y (rise 3, fall 5) and the full path a[1] *> y (7).
static sv4_t path_source = SV4_EMPTY;
static sv4_t path_cell = SV4_EMPTY;
static llg_inertial_t* path_bits[1];
static llg_net_t path_net;
static llg_module_path_t path_rows[2] = {
    { 0, 0, 1, 0, 1, 0, 1, { 3, 5, 3, 3, 5, 5, 3, 3, 5, 5, 5, 3 }, "t.v:1:1", .edge = 0 },
    { 0, 1, 1, 0, 1, 1, 2, { 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7 }, "t.v:2:1", .edge = 0 },
};
static llg_module_path_dest_t path_dest = { &path_net, path_rows, 2, NULL, NULL,
                                            .styles = NULL };
static sv4_t* const path_sources[] = { &path_source };
static llg_module_path_set_t path_set = { "tb.u", path_sources, 1, &path_dest, 1,
                                          NULL, NULL, NULL, .conditions = NULL };

static void path_check_pending(uint64_t time, int32_t state) {
    uint64_t due = 0;
    int32_t value = -1;
    CHECK(llg_net_path_pending(&path_net, 0, &due, &value));
    CHECK(due == time);
    CHECK(value == state);
}

LLG_SELFTEST_PROCESS(module_path_proc, 3) {
    LLG_SELFTEST_BEGIN(3);
    // t=0: a[1] rises with the destination. Both inputs count as changed at
    // time 0, so the smaller rise delay (3) of the simultaneous paths wins.
    sv4_replace(&path_source, SV4_C(2, 2));
    llg_net_write(&path_net, 0, test_temp(SV4_C(1, 1)));
    path_check_pending(3, 1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 10));
    CHECK(!llg_net_path_pending(&path_net, 0, NULL, NULL));
    CHECK(sv4_same(path_net.resolved, test_temp(SV4_C(1, 1))));
    // t=10: a[0] changes and the stamp process records it; the destination
    // follows at 12, so the latest input's fall delay counts from 10.
    sv4_replace(&path_source, SV4_C(3, 2));
    llg_module_path_stamp(&path_set);
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 2));
    llg_net_write(&path_net, 0, test_temp(SV4_C(0, 1)));
    path_check_pending(15, 0);
    // A rewritten delay applies to the next scheduled transition.
    CHECK(llg_module_path_sets() == &path_set);
    CHECK(path_set.next == NULL && strcmp(path_set.scope, "tb.u") == 0);
    llg_module_path_sets()->dests[0].paths[0].delays[0] = 20;
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 8));
    CHECK(sv4_same(path_net.resolved, test_temp(SV4_C(0, 1))));
    llg_net_write(&path_net, 0, test_temp(SV4_C(1, 1)));
    path_check_pending(30, 1);
    LLG_SELFTEST_FINISH();
}

static void test_module_paths(void) {
    llg_rt_init();
    sv4_replace(&path_source, SV4_C(0, 2));
    sv4_replace(&path_cell, SV4_Z(1));
    path_net = (llg_net_t){ .resolved = SV4_EMPTY, .width = 1,
                            .resolution = LLG_RESOLVE_WIRE, .n_drivers = 1,
                            .drivers = (sv4_t* const[]){ &path_cell },
                            .strength0 = (const uint8_t[]){ 6 },
                            .strength1 = (const uint8_t[]){ 6 },
                            .index_root = -1, .propagation_enabled = 1,
                            .propagation_bits = path_bits };
    sv4_replace(&path_net.resolved, SV4_Z(1));
    llg_module_paths_start(&path_set);
    CHECK(path_net.path_dest == &path_dest && path_dest.set == &path_set);
    llg_spawn(&module_path_proc_desc, "module-paths");
    llg_rt_run();
    CHECK(!llg_rt_failed());
    llg_rt_cleanup();
    // Cleanup releases the runtime state and unbinds the net.
    CHECK(path_net.path_dest == NULL && path_set.last == NULL);
    CHECK(llg_module_path_sets() == NULL);
    CHECK(path_bits[0] == NULL);
    sv4_destroy(&path_net.resolved);
    sv4_destroy(&path_cell);
    sv4_destroy(&path_source);
}

// Timing checks (31.3): data `d`, clock `c`, $setup(d, posedge c, 10) and
// $hold(posedge c, d, 3) sharing notifier `n`, plus a delayed copy `dd` of
// `d` (rise 4, fall 2; 31.9). Writes publish through the watched storage
// rows; with no doorbell registered the test runs the queued sets itself.
static sv4_t timing_d = SV4_EMPTY;
static sv4_t timing_c = SV4_EMPTY;
static sv4_t timing_dd = SV4_EMPTY;
static sv4_t timing_n = SV4_EMPTY;
static sv4_t* const timing_notifiers[] = { &timing_n };
static llg_timing_terminal_t timing_terminals[] = {
    { .value = &timing_d, .lsb = 0, .n_bits = 1 },
    { .value = &timing_c, .lsb = 0, .n_bits = 1 },
    { .value = &timing_dd, .lsb = 0, .n_bits = 1, .line = 1 },
};
static llg_timing_line_t timing_lines[] = {
    { .source = 0, .target = 2, .rise = 4, .fall = 2 },
};
static llg_timing_check_t timing_rows[] = {
    { .kind = LLG_TIMING_SETUP, .reference = { .terminal = 1, .edges = 0x23 },
      .data = { .terminal = 0 }, .limit = 10, .notifier = 1, .origin = "t.v:4:1",
      .text = "$setup(d:\002, posedge c:\001, 10)" },
    { .kind = LLG_TIMING_HOLD, .reference = { .terminal = 1, .edges = 0x23 },
      .data = { .terminal = 0 }, .limit = 3, .notifier = 1, .origin = "t.v:5:1",
      .text = "$hold(posedge c:\001, d:\002, 3)" },
};
static llg_timing_check_set_t timing_set = { .scope = "tb.u", .terminals = timing_terminals,
                                             .n_terminals = 3, .checks = timing_rows,
                                             .n_checks = 2, .notifiers = timing_notifiers,
                                             .n_notifiers = 1, .lines = timing_lines,
                                             .n_lines = 1 };

static uint32_t timing_bit(const sv4_t* value) { return llg_sv4_state(*value, 0); }

LLG_SELFTEST_PROCESS(timing_check_proc, 6) {
    LLG_SELFTEST_BEGIN(6);
    // t=0: the initial values are no events; the delayed copy follows d.
    llg_ba(&timing_d, test_temp(SV4_C(1, 1)));
    llg_timing_checks_run();
    CHECK(timing_bit(&timing_n) == 2u && timing_bit(&timing_dd) == 2u);
    CHECK(timing_rows[0].data_time == 0);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 95));
    CHECK(timing_bit(&timing_dd) == 1u);
    llg_ba(&timing_d, test_temp(SV4_C(0, 1)));
    llg_timing_checks_run();
    CHECK(timing_bit(&timing_n) == 2u);
    CHECK(timing_rows[0].data_time == 95);
    // t=100: posedge c, data 5 before: setup violates and n goes x -> 0;
    // the delayed copy fell 2 after d.
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 5));
    CHECK(timing_bit(&timing_dd) == 0u);
    llg_ba(&timing_c, test_temp(SV4_C(1, 1)));
    llg_timing_checks_run();
    CHECK(timing_bit(&timing_n) == 0u);
    CHECK(timing_rows[1].reference_time == 100);
    // t=102: data 2 after the clock: hold violates, n goes 0 -> 1.
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 2));
    llg_ba(&timing_d, test_temp(SV4_C(1, 1)));
    llg_timing_checks_run();
    CHECK(timing_bit(&timing_n) == 1u);
    // t=110: the clock falls (no event) and d goes 1 -> x (a data event).
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 8));
    llg_ba(&timing_c, test_temp(SV4_C(0, 1)));
    llg_ba(&timing_d, test_temp(sv4_x(1, 0)));
    llg_timing_checks_run();
    CHECK(timing_bit(&timing_n) == 1u);
    CHECK(timing_rows[0].data_time == 110);
    // t=112: x -> z is no transition, so the timestamp stays at 110.
    LLG_SELFTEST_AWAIT(5, llg_arm_time(self, 2));
    llg_ba(&timing_d, test_temp(SV4_Z(1)));
    llg_timing_checks_run();
    CHECK(timing_rows[0].data_time == 110);
    // t=121: 11 after the data event, within the limit rewritten to 12:
    // both checks share n, which changes once (1 -> 0).
    LLG_SELFTEST_AWAIT(6, llg_arm_time(self, 9));
    llg_timing_check_sets()->checks[0].limit = 12;
    llg_ba(&timing_c, test_temp(SV4_C(1, 1)));
    llg_timing_checks_run();
    CHECK(timing_bit(&timing_n) == 0u);
    LLG_SELFTEST_FINISH();
}

static void test_timing_checks(void) {
    llg_rt_init();
    sv4_replace(&timing_d, sv4_x(1, 0));
    sv4_replace(&timing_c, SV4_C(0, 1));
    sv4_replace(&timing_dd, sv4_x(1, 0));
    sv4_replace(&timing_n, sv4_x(1, 0));
    llg_timing_checks_configure(0);
    llg_timing_checks_start(&timing_set);
    CHECK(llg_timing_check_sets() == &timing_set && timing_set.next == NULL);
    llg_spawn(&timing_check_proc_desc, "timing-checks");
    llg_rt_run();
    CHECK(!llg_rt_failed());
    llg_rt_cleanup();
    CHECK(llg_timing_check_sets() == NULL && timing_set.last == NULL);
    CHECK(timing_set.notify == NULL && timing_set.offsets == NULL);
    CHECK(timing_lines[0].pending == NULL);
    sv4_destroy(&timing_d);
    sv4_destroy(&timing_c);
    sv4_destroy(&timing_dd);
    sv4_destroy(&timing_n);
}

// $timeskew(posedge a, negedge b, 10, n) timer-based (31.4.2): a limit
// rewritten while the window is open moves its expiry, so the old expiry
// leaves no stale report and a shortened one past expires at once.
static sv4_t skew_a = SV4_EMPTY;
static sv4_t skew_b = SV4_EMPTY;
static sv4_t skew_n = SV4_EMPTY;
static sv4_t* const skew_notifiers[] = { &skew_n };
static llg_timing_terminal_t skew_terminals[] = {
    { .value = &skew_a, .lsb = 0, .n_bits = 1 },
    { .value = &skew_b, .lsb = 0, .n_bits = 1 },
};
static llg_timing_check_t skew_rows[] = {
    { .kind = LLG_TIMING_TIMESKEW, .reference = { .terminal = 0, .edges = 0x23 },
      .data = { .terminal = 1, .edges = 0x1c }, .limit = 10, .notifier = 1,
      .origin = "t.v:9:1", .text = "$timeskew(posedge a:\001, negedge b:\002, 10)" },
};
static llg_timing_check_set_t skew_set = { .scope = "tb.s", .terminals = skew_terminals,
                                           .n_terminals = 2, .checks = skew_rows,
                                           .n_checks = 1, .notifiers = skew_notifiers,
                                           .n_notifiers = 1 };

LLG_SELFTEST_PROCESS(skew_timer_proc, 8) {
    LLG_SELFTEST_BEGIN(8);
    llg_ba(&skew_a, test_temp(SV4_C(0, 1)));
    llg_ba(&skew_b, test_temp(SV4_C(1, 1)));
    llg_timing_checks_run();
    // t=5: the reference event opens the window until 15.
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 5));
    llg_ba(&skew_a, test_temp(SV4_C(1, 1)));
    llg_timing_checks_run();
    CHECK(skew_rows[0].state == 1u && skew_rows[0].deadline == 15);
    // t=8: back-annotation widens the limit to 20: the window ends at 25.
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 3));
    skew_rows[0].limit = 20;
    llg_timing_check_limits_changed(&skew_set);
    CHECK(skew_rows[0].deadline == 25);
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 8));
    CHECK(timing_bit(&skew_n) == 2u);
    LLG_SELFTEST_AWAIT(4, llg_arm_time(self, 10));
    CHECK(timing_bit(&skew_n) == 0u && skew_rows[0].state == 0u);
    // t=35: a new window; at 40 the limit shrinks to 3, already past.
    LLG_SELFTEST_AWAIT(5, llg_arm_time(self, 4));
    llg_ba(&skew_a, test_temp(SV4_C(0, 1)));
    llg_timing_checks_run();
    LLG_SELFTEST_AWAIT(6, llg_arm_time(self, 5));
    llg_ba(&skew_a, test_temp(SV4_C(1, 1)));
    llg_timing_checks_run();
    CHECK(skew_rows[0].deadline == 55);
    LLG_SELFTEST_AWAIT(7, llg_arm_time(self, 5));
    skew_rows[0].limit = 3;
    llg_timing_check_limits_changed(&skew_set);
    CHECK(skew_rows[0].deadline == 40);
    LLG_SELFTEST_AWAIT(8, llg_arm_time(self, 1));
    CHECK(timing_bit(&skew_n) == 1u && skew_rows[0].state == 0u);
    LLG_SELFTEST_FINISH();
}

static void test_timing_skew_timers(void) {
    llg_rt_init();
    sv4_replace(&skew_a, sv4_x(1, 0));
    sv4_replace(&skew_b, sv4_x(1, 0));
    sv4_replace(&skew_n, sv4_x(1, 0));
    llg_timing_checks_configure(0);
    llg_timing_checks_start(&skew_set);
    llg_spawn(&skew_timer_proc_desc, "timing-skew");
    llg_rt_run();
    CHECK(!llg_rt_failed());
    llg_rt_cleanup();
    CHECK(llg_timing_check_sets() == NULL);
    sv4_destroy(&skew_a);
    sv4_destroy(&skew_b);
    sv4_destroy(&skew_n);
}

// Pulse limits (30.7): one-bit source `b`, destination `q`, path b => q with
// delay 10. Row 0 has PATHPULSE$-style limits of 0 (every pulse passes), so
// transitions queue; the second set takes configured percentages.
static sv4_t pulse_source = SV4_EMPTY;
static sv4_t pulse_cell = SV4_EMPTY;
static llg_inertial_t* pulse_bits[1];
static llg_net_t pulse_net;
static uint64_t pulse_limits[2 * LLG_PATH_TRANSITIONS];
static llg_module_path_t pulse_rows[1] = {
    { 0, 0, 1, 0, 1, 0, 0, { 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10 },
      "t.v:3:1", .limits = pulse_limits },
};
static llg_module_path_dest_t pulse_dest = { &pulse_net, pulse_rows, 1, NULL, NULL,
                                             .styles = NULL };
static sv4_t* const pulse_sources[] = { &pulse_source };
static llg_module_path_set_t pulse_set = { "tb.p", pulse_sources, 1, &pulse_dest, 1,
                                           NULL, NULL, NULL, .conditions = NULL };

static void pulse_check_event(uint32_t index, uint64_t time, int32_t state) {
    uint64_t due = 0;
    int32_t value = -1;
    CHECK(llg_net_path_event(&pulse_net, 0, index, &due, &value));
    CHECK(due == time);
    CHECK(value == state);
}

static void pulse_drive(uint32_t value) {
    sv4_replace(&pulse_source, SV4_C(value, 1));
    llg_module_path_stamp(&pulse_set);
    llg_net_write(&pulse_net, 0, test_temp(SV4_C(value, 1)));
}

LLG_SELFTEST_PROCESS(pulse_queue_proc, 3) {
    LLG_SELFTEST_BEGIN(3);
    // t=1, 2: two transitions 1 apart both stay scheduled.
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 1));
    pulse_drive(1);
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    pulse_drive(0);
    pulse_drive(0); // an unchanged value schedules nothing
    pulse_check_event(0, 11, 1);
    pulse_check_event(1, 12, 0);
    CHECK(!llg_net_path_event(&pulse_net, 0, 2, NULL, NULL));
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 9));
    // t=11: the head committed and the queued transition became the head.
    CHECK(sv4_same(pulse_net.resolved, test_temp(SV4_C(1, 1))));
    pulse_check_event(0, 12, 0);
    CHECK(!llg_net_path_event(&pulse_net, 0, 1, NULL, NULL));
    LLG_SELFTEST_FINISH();
}

LLG_SELFTEST_PROCESS(pulse_percent_proc, 1) {
    LLG_SELFTEST_BEGIN(1);
    // Reject 0%, error 50% of 10: a pulse of width 2 turns x at its leading
    // edge's time (on-event), then returns to 0 at its trailing edge's time.
    pulse_drive(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 2));
    pulse_drive(0);
    pulse_check_event(0, 10, 2);
    pulse_check_event(1, 12, 0);
    LLG_SELFTEST_FINISH();
}

static void pulse_run(const llg_co_desc_t* desc, uint64_t* limits,
                      uint32_t error_percent) {
    llg_rt_init();
    // Cleanup restores the default percentages, so configure after init.
    llg_module_paths_configure(0, error_percent, -1, -1);
    pulse_rows[0].limits = limits;
    sv4_replace(&pulse_source, SV4_C(0, 1));
    sv4_replace(&pulse_cell, SV4_C(0, 1));
    pulse_net = (llg_net_t){ .resolved = SV4_EMPTY, .width = 1,
                             .resolution = LLG_RESOLVE_WIRE, .n_drivers = 1,
                             .drivers = (sv4_t* const[]){ &pulse_cell },
                             .strength0 = (const uint8_t[]){ 6 },
                             .strength1 = (const uint8_t[]){ 6 },
                             .index_root = -1, .propagation_enabled = 1,
                             .propagation_bits = pulse_bits };
    sv4_replace(&pulse_net.resolved, SV4_C(0, 1));
    llg_module_paths_start(&pulse_set);
    llg_spawn(desc, "module-path-pulses");
    llg_rt_run();
    CHECK(!llg_rt_failed());
    llg_rt_cleanup();
    CHECK(pulse_net.path_dest == NULL && pulse_bits[0] == NULL);
    sv4_destroy(&pulse_net.resolved);
}

static void test_module_path_pulses(void) {
    pulse_run(&pulse_queue_proc_desc, pulse_limits, 100);
    pulse_run(&pulse_percent_proc_desc, NULL, 50);
    sv4_destroy(&pulse_cell);
    sv4_destroy(&pulse_source);
}

static int32_t run_time_overflow_probe(void) {
    llg_rt_init();
    llg_spawn(&time_overflow_proc_desc, "time-overflow");
    llg_rt_run();
    // The second wait ends the run with a fatal error (decision S01-D2).
    return llg_rt_failed() ? 2 : 0;
}

LLG_SELFTEST_PROCESS(scaled_time_overflow_proc, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, UINT64_MAX));
    (void)llg_time_scaled(2, 1);
    LLG_SELFTEST_DONE();
}

static int32_t run_scaled_time_overflow_probe(void) {
    llg_rt_init();
    llg_spawn(&scaled_time_overflow_proc_desc, "scaled-time-overflow");
    llg_rt_run();
    return 2; // llg_time_scaled must abort before the scheduler returns
}

static int32_t budget_finite_count;

LLG_SELFTEST_PROCESS(budget_finite_proc, 0) {
    LLG_SELFTEST_BEGIN(0);
    for (F->index = 0; F->index < 4; F->index++) {
        if (llg_budget_check("selftest.sv:1:1")) return LLG_CO_EXIT;
        budget_finite_count++;
    }
    LLG_SELFTEST_FINISH();
}

LLG_SELFTEST_PROCESS(budget_infinite_proc, 0) {
    LLG_SELFTEST_BEGIN(0);
    for (;;) {
        if (llg_budget_check("selftest.sv:2:1")) return LLG_CO_EXIT;
    }
}

static int32_t run_budget_finite_probe(void) {
    llg_rt_init();
    budget_finite_count = 0;
    llg_spawn(&budget_finite_proc_desc, "budget-finite");
    llg_rt_run();
    return !llg_rt_failed() && budget_finite_count == 4 ? 0 : 1;
}

// Whether initialization found a process step limit: the flag every
// generated check tests first.
static int32_t run_budget_flag_probe(void) {
    llg_rt_init();
    printf("limited=%" PRId32 "\n", llg_process_steps_limited);
    return llg_rt_failed() ? 1 : 0;
}

static int32_t run_budget_infinite_probe(void) {
    llg_rt_init();
    llg_spawn(&budget_infinite_proc_desc, "budget-infinite");
    llg_rt_run();
    return llg_rt_failed() ? 0 : 1;
}

static int32_t stop_resume_stage;
static int32_t stop_resume_future_seen;

static void stop_resume_future(void* data) {
    (void)data;
    stop_resume_future_seen = 1;
}

LLG_SELFTEST_PROCESS(stop_resume_proc, 2) {
    LLG_SELFTEST_BEGIN(2);
    stop_resume_stage = 1;
    LLG_SELFTEST_AWAIT(1, llg_arm_stop(self, 0, NULL));
    stop_resume_stage = 2;
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 3));
    CHECK(stop_resume_future_seen);
    stop_resume_stage = 3;
    llg_rt_request_finish();
    LLG_CO_EXIT_CHECK(ch);
    LLG_SELFTEST_DONE();
}

static int32_t run_stop_resume_probe(void) {
    CHECK(llg_rt_set_stop_policy(LLG_STOP_POLICY_EXIT) == 1);
    llg_rt_init();
    stop_resume_stage = 0;
    stop_resume_future_seen = 0;
    CHECK(llg_schedule_region_callback_after(
              LLG_REGION_ACTIVE, stop_resume_future, NULL, 2) == 1);
    llg_spawn(&stop_resume_proc_desc, "stop-resume");
    llg_rt_run();
    CHECK(llg_rt_is_suspended());
    CHECK(stop_resume_stage == 1);
    CHECK(llg_time() == 0);
    llg_rt_run();
    CHECK(llg_rt_is_suspended());
    CHECK(stop_resume_stage == 1);
    CHECK(llg_time() == 0);
    CHECK(llg_rt_stop_policy() == LLG_STOP_POLICY_EXIT);
    CHECK(llg_rt_resume() == 1);
    CHECK(!llg_rt_is_suspended());
    llg_rt_run();
    CHECK(stop_resume_stage == 3);
    CHECK(!llg_rt_failed());
    return failures == 0 ? 0 : 1;
}

LLG_SELFTEST_PROCESS(time_scaled_rounding_proc, 3) {
    LLG_SELFTEST_BEGIN(3);
    CHECK(llg_time_scaled(1, 10) == 0);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 14));
    CHECK(llg_time_scaled(1, 10) == 1);
    LLG_SELFTEST_AWAIT(2, llg_arm_time(self, 1));
    CHECK(llg_time_scaled(1, 10) == 2);
    LLG_SELFTEST_AWAIT(3, llg_arm_time(self, 1));
    CHECK(llg_time_scaled(1, 10) == 2);
    LLG_SELFTEST_FINISH();
}

static void test_time_scaled_rounding(void) {
    llg_rt_init();
    llg_spawn(&time_scaled_rounding_proc_desc, "time-scaled-rounding");
    llg_rt_run();
}

static void test_activation_frames(void) {
    sv4_t target = SV4_C(0, 8);
    double real_target = 1.25;
    llg_frame_t* frame = llg_frame_new(3);
    llg_frame_capture_value(frame, 0, test_temp(SV4_C(0x5a, 8)));
    llg_frame_alias_value(frame, 1, &target);
    llg_frame_capture_real(frame, 2, real_target);
    CHECK(sv4_same(test_temp(llg_frame_read_value(frame, 0)), test_temp(SV4_C(0x5a, 8))));
    CHECK(sv4_same(test_temp(llg_frame_read_value(frame, 1)), test_temp(SV4_C(0, 8))));
    CHECK(llg_frame_slot_kind(frame, 2) == LLG_FRAME_REAL);
    CHECK(llg_frame_read_real(frame, 2) == 1.25);
    llg_frame_retain(frame);
    llg_frame_release(frame);
    llg_frame_write_value(frame, 1, test_temp(SV4_C(0xa5, 8)));
    llg_frame_write_real(frame, 2, 2.5);
    CHECK(sv4_same(target, test_temp(SV4_C(0xa5, 8))));
    CHECK(llg_frame_read_real(frame, 2) == 2.5);
    llg_frame_release(frame);

    llg_frame_t* source = llg_frame_new(1);
    llg_frame_capture_real(source, 0, 3.5);
    llg_frame_t* alias = llg_frame_new(1);
    llg_frame_alias_slot(alias, 0, source, 0);
    llg_frame_release(source);
    CHECK(llg_frame_read_real(alias, 0) == 3.5);
    llg_frame_write_real(alias, 0, 4.5);
    CHECK(llg_frame_read_real(alias, 0) == 4.5);
    llg_frame_release(alias);
    sv4_destroy(&target);
}

static sv4_t activation_cancel_target = SV4_EMPTY;

LLG_SELFTEST_PROCESS(activation_cancel_child, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(1, llg_arm_time(self, 100));
    llg_frame_write_value(llg_proc_frame(self), 0, test_temp(SV4_C(1, 1)));
    LLG_SELFTEST_DONE();
}

LLG_SELFTEST_PROCESS(activation_cancel_parent, 0) {
    LLG_SELFTEST_BEGIN(0);
    llg_frame_t* frame = llg_frame_new(1);
    llg_frame_alias_value(frame, 0, &activation_cancel_target);
    llg_fork_group_t* group = llg_fork_group_new(LLG_JOIN_NONE);
    llg_fork_with_frame(&activation_cancel_child_desc, "activation-cancel-child", group, frame);
    llg_frame_release(frame);
    llg_disable_fork(self);
    llg_rt_request_finish();
    LLG_CO_EXIT_CHECK(ch);
    LLG_SELFTEST_DONE();
}

static void test_activation_frame_cancellation(void) {
    llg_rt_init();
    sv4_replace(&activation_cancel_target, SV4_C(0, 1));
    llg_spawn(&activation_cancel_parent_desc, "activation-cancel-parent");
    llg_rt_run();
    CHECK(sv4_same(activation_cancel_target, test_temp(SV4_C(0, 1))));
    CHECK(!llg_rt_failed());
}

static int32_t region_trace[LLG_REGION_COUNT];
static int32_t region_trace_args[LLG_REGION_COUNT];
static int32_t region_trace_n;
static int32_t region_reentry_seen;
static int32_t region_timed_seen;
static int32_t region_pre_postponed_reentry_seen;
static int32_t region_observed_reactive_seen;
static sv4_t region_sample_signal = SV4_EMPTY;
static sv4_t region_resume_signal = SV4_EMPTY;
static int32_t region_resume_seen;

static void region_trace_callback(void* data) {
    int32_t expected = *(const int32_t*)data;
    int32_t actual = (int32_t)llg_current_region();
    CHECK(actual == expected);
    region_trace[actual]++;
    region_trace_n++;
    if (actual == LLG_REGION_PREPONED) {
        sv4_t sampled = SV4_EMPTY;
        llg_sampled_copy(&region_sample_signal, &sampled);
        CHECK(sv4_same(sampled, test_temp(SV4_C(0, 1))));
        sv4_destroy(&sampled);
    }
    if (actual == LLG_REGION_REACTIVE) {
        CHECK(llg_schedule_region_callback(
            LLG_REGION_ACTIVE, region_trace_callback,
            &region_trace_args[LLG_REGION_ACTIVE]) == 1);
    }
    if (actual == LLG_REGION_POSTPONED_PLI) llg_rt_request_finish();
}

static void region_read_only_callback(void* data) {
    (void)data;
    llg_ba(&region_sample_signal, test_temp(SV4_C(1, 1)));
}

static void region_illegal_schedule_callback(void* data) {
    (void)data;
    CHECK(llg_schedule_region_callback(
              LLG_REGION_ACTIVE, region_trace_callback,
              &region_trace_args[LLG_REGION_ACTIVE]) == 0);
}

static void region_pre_postponed_write_callback(void* data) {
    (void)data;
    llg_ba(&region_sample_signal, test_temp(SV4_C(1, 1)));
}

LLG_SELFTEST_PROCESS(region_pre_postponed_waiter, 1) {
    LLG_SELFTEST_BEGIN(1);
    LLG_SELFTEST_AWAIT(
        1, llg_arm_level(self, &region_sample_signal,
                         test_temp(SV4_C(1, 1))));
    CHECK(llg_current_region() == LLG_REGION_ACTIVE);
    region_pre_postponed_reentry_seen = 1;
    LLG_SELFTEST_DONE();
}

static void region_reactive_followup(void* data) {
    (void)data;
    CHECK(llg_current_region() == LLG_REGION_REACTIVE);
    region_observed_reactive_seen = 1;
    CHECK(llg_schedule_region_callback(
              LLG_REGION_ACTIVE, region_trace_callback,
              &region_trace_args[LLG_REGION_ACTIVE]) == 1);
}

static void region_observed_callback(void* data) {
    (void)data;
    CHECK(llg_current_region() == LLG_REGION_OBSERVED);
    CHECK(llg_schedule_region_callback(
              LLG_REGION_REACTIVE, region_reactive_followup, NULL) == 1);
}

static void deferred_termination_action(llg_frame_t* frame) {
    CHECK(llg_current_region() == LLG_REGION_REACTIVE);
    CHECK(frame != NULL);
    CHECK(sv4_same(test_temp(llg_frame_read_value(frame, 0)), test_temp(SV4_C(1, 1))));
    deferred_termination_seen++;
}

static void deferred_termination_issue(void* data) {
    (void)data;
    llg_frame_t* frame = llg_frame_new(1);
    llg_frame_capture_value(frame, 0, test_temp(SV4_C(1, 1)));
    llg_deferred_assertion(LLG_ASSERTION_ASSERT, 1, 0xD3, NULL,
                           "selftest:deferred", deferred_termination_action,
                           frame);
    llg_rt_request_finish();
}

// Sampled records are found by address, whatever their number and whichever
// list holds them: value-only, with history, promoted, or real.
#define SAMPLED_PROBE_SIGNALS 300
#define SAMPLED_PROBE_REALS 40
static sv4_t sampled_probe_signals[SAMPLED_PROBE_SIGNALS];
static double sampled_probe_reals[SAMPLED_PROBE_REALS];
static int32_t sampled_probe_checks;

static void sampled_probe_check(uint64_t offset) {
    for (int32_t i = 0; i < SAMPLED_PROBE_SIGNALS; i++) {
        const sv4_t* sampled = llg_sampled_value(&sampled_probe_signals[i]);
        CHECK(sampled && sv4_same(*sampled, test_temp(SV4_C((uint64_t)i + offset, 16))));
    }
    for (int32_t i = 0; i < SAMPLED_PROBE_REALS; i++)
        CHECK(llg_sampled_real(&sampled_probe_reals[i]) == (double)i + (double)offset);
    sampled_probe_checks++;
}

static void sampled_probe_later(void* data) {
    (void)data;
    // The next step's Preponed sample holds what the first step wrote.
    sampled_probe_check(1);
}

static void sampled_probe_first(void* data) {
    (void)data;
    for (int32_t i = 0; i < SAMPLED_PROBE_SIGNALS; i++)
        llg_ba(&sampled_probe_signals[i], test_temp(SV4_C((uint64_t)i + 1u, 16)));
    for (int32_t i = 0; i < SAMPLED_PROBE_REALS; i++) sampled_probe_reals[i] += 1.0;
    // Writes of this step do not reach its Preponed values.
    sampled_probe_check(0);
    CHECK(llg_schedule_region_callback_after(
              LLG_REGION_ACTIVE, sampled_probe_later, NULL, 1) == 1);
}

static void test_sampled_records(void) {
    llg_rt_init();
    for (int32_t i = 0; i < SAMPLED_PROBE_SIGNALS; i++) {
        sv4_replace(&sampled_probe_signals[i], SV4_C((uint64_t)i, 16));
        if (i % 3 == 0) llg_sampled_register(&sampled_probe_signals[i]);
        else llg_sampled_register_value(&sampled_probe_signals[i]);
    }
    // Promotions and repeated registrations keep one record per signal.
    for (int32_t i = 0; i < SAMPLED_PROBE_SIGNALS; i += 5)
        llg_sampled_register_history(&sampled_probe_signals[i], 4);
    for (int32_t i = 0; i < SAMPLED_PROBE_SIGNALS; i++)
        llg_sampled_register_value(&sampled_probe_signals[i]);
    for (int32_t i = 0; i < SAMPLED_PROBE_REALS; i++) {
        sampled_probe_reals[i] = (double)i;
        llg_sampled_register_real(&sampled_probe_reals[i]);
        llg_sampled_register_real(&sampled_probe_reals[i]);
    }
    sampled_probe_checks = 0;
    sampled_probe_check(0);
    CHECK(llg_schedule_region_callback(
              LLG_REGION_ACTIVE, sampled_probe_first, NULL) == 1);
    llg_rt_run();
    CHECK(sampled_probe_checks == 3);
    CHECK(!llg_rt_failed());
    // A signal nobody registered has no record: the read reports it.
    sv4_t stray = SV4_C(0, 16);
    CHECK(llg_sampled_value(&stray) == NULL);
    CHECK(llg_rt_failed());
    sv4_destroy(&stray);
    llg_rt_init();
    for (int32_t i = 0; i < SAMPLED_PROBE_SIGNALS; i++)
        sv4_destroy(&sampled_probe_signals[i]);
}

static void test_deferred_assertion_termination(void) {
    llg_rt_init();
    deferred_termination_seen = 0;
    CHECK(llg_schedule_region_callback(LLG_REGION_POST_OBSERVED,
                                       deferred_termination_issue, NULL) == 1);
    llg_rt_run();
    // A report still pending at $finish never executes (S36-D6).
    CHECK(deferred_termination_seen == 0);
    CHECK(!llg_rt_failed());
}

static void region_resume_write(void* data) {
    (void)data;
    llg_ba(&region_resume_signal, test_temp(SV4_C(1, 1)));
}

LLG_SELFTEST_PROCESS(region_resume_proc, 1) {
    LLG_SELFTEST_BEGIN(1);
    CHECK(llg_schedule_region_callback(
              LLG_REGION_ACTIVE, region_resume_write, NULL) == 1);
    llg_wait_resume_in_region(LLG_REGION_REACTIVE);
    LLG_SELFTEST_AWAIT(
        1, llg_arm_any(self, (sv4_t*[]){&region_resume_signal}, 1));
    CHECK(llg_current_region() == LLG_REGION_REACTIVE);
    region_resume_seen++;
    llg_rt_request_finish();
    LLG_CO_EXIT_CHECK(ch);
    LLG_SELFTEST_DONE();
}

static void region_timed_callback(void* data) {
    int32_t expected = *(const int32_t*)data;
    CHECK(llg_current_region() == (llg_region_t)expected);
    CHECK(llg_time() == 1);
    region_timed_seen++;
    llg_rt_request_finish();
}

static int32_t region_cancel_runs;
static llg_region_callback_id_t region_cancel_ran_id;
static llg_region_callback_id_t region_cancel_future_id;

static void region_cancel_count_callback(void* data) {
    (void)data;
    region_cancel_runs++;
}

// Runs after the Active callback in the same slot: that one has already run,
// while the timed callback is still queued and is removed unrun.
static void region_cancel_late_callback(void* data) {
    (void)data;
    CHECK(llg_cancel_region_callback(region_cancel_ran_id) == 0);
    CHECK(llg_cancel_region_callback(region_cancel_future_id) == 1);
    CHECK(llg_cancel_region_callback(region_cancel_future_id) == 0);
}

static int32_t run_region_probe(void) {
    llg_rt_init();
    sv4_replace(&region_sample_signal, SV4_C(0, 1));
    llg_sampled_register(&region_sample_signal);
    memset(region_trace, 0, sizeof(region_trace));
    region_trace_n = 0;
    region_reentry_seen = 0;
    for (int32_t i = 0; i < LLG_REGION_COUNT; i++) {
        region_trace_args[i] = i;
        CHECK(llg_schedule_region_callback(
                  (llg_region_t)i, region_trace_callback, &region_trace_args[i]) == 1);
    }
    CHECK(llg_register_pli_callback(
              LLG_REGION_PRE_ACTIVE_PLI, region_trace_callback,
              &region_trace_args[LLG_REGION_PRE_ACTIVE_PLI]) == 1);
    llg_rt_run();
    for (int32_t i = 0; i < LLG_REGION_COUNT; i++) CHECK(region_trace[i] >= 1);
    CHECK(region_trace[LLG_REGION_ACTIVE] == 2);
    CHECK(region_trace_n == LLG_REGION_COUNT + 2);
    region_reentry_seen = region_trace[LLG_REGION_ACTIVE] == 2;
    CHECK(region_reentry_seen);
    CHECK(!llg_rt_failed());

    llg_rt_init();
    sv4_replace(&region_resume_signal, SV4_C(0, 1));
    region_resume_seen = 0;
    llg_spawn(&region_resume_proc_desc, "explicit-region-resume");
    llg_rt_run();
    CHECK(region_resume_seen == 1);
    CHECK(!llg_rt_failed());

    llg_rt_init();
    region_timed_seen = 0;
    region_trace_args[LLG_REGION_ACTIVE] = LLG_REGION_ACTIVE;
    CHECK(llg_schedule_region_callback_after(
              LLG_REGION_ACTIVE, region_timed_callback,
              &region_trace_args[LLG_REGION_ACTIVE], 1) == 1);
    llg_rt_run();
    CHECK(region_timed_seen == 1);
    CHECK(!llg_rt_failed());

    llg_rt_init();
    memset(region_trace, 0, sizeof(region_trace));
    region_observed_reactive_seen = 0;
    region_trace_args[LLG_REGION_POSTPONED_PLI] = LLG_REGION_POSTPONED_PLI;
    CHECK(llg_schedule_region_callback(
              LLG_REGION_OBSERVED, region_observed_callback, NULL) == 1);
    CHECK(llg_schedule_region_callback(
              LLG_REGION_POSTPONED_PLI, region_trace_callback,
              &region_trace_args[LLG_REGION_POSTPONED_PLI]) == 1);
    llg_rt_run();
    CHECK(region_observed_reactive_seen);
    CHECK(region_trace[LLG_REGION_ACTIVE] == 1);
    CHECK(!llg_rt_failed());

    llg_rt_init();
    sv4_replace(&region_sample_signal, SV4_C(0, 1));
    region_pre_postponed_reentry_seen = 0;
    llg_spawn(&region_pre_postponed_waiter_desc, "pre-postponed-waiter");
    CHECK(llg_schedule_region_callback(
              LLG_REGION_PRE_POSTPONED, region_pre_postponed_write_callback, NULL) == 1);
    CHECK(llg_schedule_region_callback(
              LLG_REGION_POSTPONED_PLI, region_trace_callback,
              &region_trace_args[LLG_REGION_POSTPONED_PLI]) == 1);
    llg_rt_run();
    CHECK(sv4_same(region_sample_signal, test_temp(SV4_C(1, 1))));
    CHECK(region_pre_postponed_reentry_seen);
    CHECK(!llg_rt_failed());

    llg_rt_init();
    sv4_replace(&region_sample_signal, SV4_C(0, 1));
    llg_schedule_region_callback(
        LLG_REGION_OBSERVED, region_read_only_callback, NULL);
    llg_rt_run();
    CHECK(llg_rt_failed());
    CHECK(sv4_same(region_sample_signal, test_temp(SV4_C(0, 1))));

    llg_rt_init();
    CHECK(llg_schedule_region_callback(
              LLG_REGION_OBSERVED, region_illegal_schedule_callback, NULL) == 1);
    llg_rt_run();
    CHECK(llg_rt_failed());

    // Cancellation removes only queued callbacks of the current lifetime.
    llg_rt_init();
    region_cancel_runs = 0;
    llg_region_callback_id_t cancelled = {0, 0};
    CHECK(llg_schedule_region_callback_id(
              LLG_REGION_ACTIVE, region_cancel_count_callback, NULL, 0,
              &region_cancel_ran_id) == 1);
    CHECK(llg_schedule_region_callback_id(
              LLG_REGION_ACTIVE, region_cancel_count_callback, NULL, 0,
              &cancelled) == 1);
    CHECK(llg_schedule_region_callback_id(
              LLG_REGION_ACTIVE, region_cancel_count_callback, NULL, 5,
              &region_cancel_future_id) == 1);
    CHECK(llg_schedule_region_callback(
              LLG_REGION_POST_NBA_PLI, region_cancel_late_callback, NULL) == 1);
    CHECK(llg_cancel_region_callback(cancelled) == 1);
    CHECK(llg_cancel_region_callback(cancelled) == 0);
    llg_rt_run();
    CHECK(region_cancel_runs == 1);
    CHECK(!llg_rt_failed());
    // The next lifetime reuses sequence numbers; an old identity is stale.
    llg_rt_init();
    region_cancel_runs = 0;
    llg_region_callback_id_t fresh = {0, 0};
    CHECK(llg_schedule_region_callback_id(
              LLG_REGION_ACTIVE, region_cancel_count_callback, NULL, 0,
              &fresh) == 1);
    CHECK(fresh.sequence == region_cancel_ran_id.sequence);
    CHECK(fresh.generation != region_cancel_ran_id.generation);
    CHECK(llg_cancel_region_callback(region_cancel_ran_id) == 0);
    llg_rt_run();
    CHECK(region_cancel_runs == 1);
    CHECK(!llg_rt_failed());
    return failures == 0 ? 0 : 1;
}

static int32_t run_selftests(int32_t argc, char** argv) {
    if (argc == 2 && strcmp(argv[1], "--time-overflow-probe") == 0)
        return run_time_overflow_probe();
    if (argc == 2 && strcmp(argv[1], "--scaled-time-overflow-probe") == 0)
        return run_scaled_time_overflow_probe();
    if (argc == 2 && strcmp(argv[1], "--budget-finite-probe") == 0)
        return run_budget_finite_probe();
    if (argc == 2 && strcmp(argv[1], "--budget-infinite-probe") == 0)
        return run_budget_infinite_probe();
    if (argc == 2 && strcmp(argv[1], "--budget-flag-probe") == 0)
        return run_budget_flag_probe();
    if (argc == 2 && strcmp(argv[1], "--stop-resume-probe") == 0)
        return run_stop_resume_probe();
    if (argc == 2 && strcmp(argv[1], "--region-probe") == 0)
        return run_region_probe();
    if (argc == 2 && strcmp(argv[1], "--value-only-probe") == 0) {
        test_sv4_ops(); test_clear_temporaries();
        test_sv4_wide(); test_clear_temporaries();
        check_vector_table(); test_clear_temporaries();
        test_llg_net(); test_clear_temporaries();
        test_activation_frames(); test_clear_temporaries();
        return failures == 0 ? 0 : 1;
    }
    test_sv4_ops();
    test_clear_temporaries();
    test_sv4_wide();
    test_clear_temporaries();
    check_vector_table();
    test_clear_temporaries();
    test_real_dependencies();
    test_clear_temporaries();
    test_retained_dependency_waits();
    test_bound_cells();
    test_late_cells();
    test_combinational_members();
    test_plain_groups();
    test_plain_group_windows();
    test_variable_part_windows();
    test_member_groups();
    test_clock_domains();
    test_ordered_dependency_waits();
    test_clear_temporaries();
    test_llg_net();
    test_clear_temporaries();
    test_single_driver_nets();
    test_clear_temporaries();
    test_scheduler();
    test_clear_temporaries();
    test_event_triggered_lifecycle();
    test_clear_temporaries();
    test_fork_join();
    test_clear_temporaries();
    test_force_release();
    test_force_source_active();
    test_clear_temporaries();
    test_force_live_expression();
    test_clear_temporaries();
    test_force_nba_dropped();
    test_clear_temporaries();
    test_local_words();
    test_nba_shadows();
    test_nba_element_shadows();
    test_nba_shadows_unchanged();
    test_nba_shadow_rows();
    test_wait_source_rows();
    test_narrow_records();
    test_row_links_scale();
    test_clear_temporaries();
    test_force_wakes_waiters();
    test_clear_temporaries();
    test_inertial_lifetime();
    test_module_paths();
    test_timing_checks();
    test_timing_skew_timers();
    test_clear_temporaries();
    test_module_path_pulses();
    test_clear_temporaries();
    test_time_scaled_rounding();
    test_clear_temporaries();
    test_activation_frames();
    test_clear_temporaries();
    test_activation_frame_cancellation();
    test_clear_temporaries();
    test_deferred_assertion_termination();
    test_clear_temporaries();
    test_sampled_records();
    test_clear_temporaries();
    if (failures == 0) {
        selftest_report(stdout, LLG_SEVERITY_INFO, 0, "llg_rt selftest: all ok");
        return 0;
    }
    selftest_report(stderr, LLG_SEVERITY_ERROR, 0, "llg_rt selftest: %" PRId32 " failure(s)", failures);
    return 1;
}

// All exits through a normally returning probe share model and fixture cleanup.
int main(int argc, char** argv) {
    sv4_replace(&s_a, SV4_C(0, 1));
    sv4_replace(&s_b, SV4_C(0, 1));
    sv4_replace(&n_sig_a, SV4_C(0, 1));
    sv4_replace(&n_sig_b, SV4_C(0, 1));
    sv4_replace(&fj1_sig_a, SV4_C(0, 1));
    sv4_replace(&fj1_sig_b, SV4_C(0, 1));
    sv4_replace(&fj2_sig_a, SV4_C(0, 1));
    sv4_replace(&fj2_sig_b, SV4_C(0, 1));
    sv4_replace(&fj3_sig_a, SV4_C(0, 1));
    sv4_replace(&fj3_sig_b, SV4_C(0, 1));
    sv4_replace(&fj4_sig_a, SV4_C(0, 1));
    sv4_replace(&fj4_sig_b, SV4_C(0, 1));
    sv4_replace(&fj5_sig, SV4_C(0, 1));
    sv4_replace(&fj6_go, SV4_C(0, 1));
    sv4_replace(&fj6_sig, SV4_C(0, 1));
    sv4_replace(&f_sig, SV4_C(0, 8));
    sv4_replace(&f_live_target, SV4_C(0, 1));
    sv4_replace(&f_live_source, SV4_C(1, 1));
    sv4_replace(&f_nba_sig, SV4_C(0, 8));
    sv4_replace(&f_wait_sig, SV4_C(0, 8));
    int32_t result = run_selftests(argc, argv);
    llg_rt_cleanup();
    test_clear_temporaries();
    sv4_destroy(&s_a);
    sv4_destroy(&s_b);
    sv4_destroy(&n_sig_a);
    sv4_destroy(&n_sig_b);
    sv4_destroy(&fj1_sig_a);
    sv4_destroy(&fj1_sig_b);
    sv4_destroy(&fj2_sig_a);
    sv4_destroy(&fj2_sig_b);
    sv4_destroy(&fj3_sig_a);
    sv4_destroy(&fj3_sig_b);
    sv4_destroy(&fj4_sig_a);
    sv4_destroy(&fj4_sig_b);
    sv4_destroy(&fj5_sig);
    sv4_destroy(&fj6_go);
    sv4_destroy(&fj6_sig);
    sv4_destroy(&f_sig);
    sv4_destroy(&f_live_target);
    sv4_destroy(&f_live_source);
    sv4_destroy(&f_other_source);
    sv4_destroy(&f_nba_sig);
    sv4_destroy(&f_wait_sig);
    sv4_destroy(&inertial_target);
    sv4_destroy(&activation_cancel_target);
    sv4_destroy(&region_sample_signal);
    sv4_destroy(&region_resume_signal);
#ifdef LLG_SELFTEST_TRACK_STORAGE
    CHECK(value_test_live() == 0);
    CHECK(value_test_bytes() == 0);
#endif
    return result || failures ? 1 : 0;
}
