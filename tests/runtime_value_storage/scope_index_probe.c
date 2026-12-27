/* Exercise address-index growth, tombstones, retained lexical scopes, globals,
 * empty scopes and repeated teardown without relying on wall-clock timings. */
#include "llg_rt.c"
#include "probe.h"

static void exercise_index(void) {
    const size_t count = 1024;
    llg_value_scope_t** scopes = calloc(count, sizeof(*scopes));
    CHECK(scopes != NULL);
    sv4_t global = sv4_zero(65, 0);
    sv4_t rhs = sv4_from_u64(7, 65, 0);
    llg_rt_init();
    for (size_t i = 0; i < count; ++i) {
        scopes[i] = llg_value_scope_begin(i % 17);
        for (size_t j = 0; j < scopes[i]->count; ++j) {
            sv4_t* target = &scopes[i]->values[j];
            sv4_copy(target, &rhs);
            CHECK(value_scope_index_find(target) == scopes[i]);
        }
    }
    CHECK(value_scope_retain_target(&global) == NULL);
    CHECK(value_scope_retain_target(NULL) == NULL);
    /* Non-LIFO scope exit, then growth must preserve every surviving key. */
    for (size_t i = 0; i < count; i += 2) {
        llg_value_scope_end(scopes[i]);
        scopes[i] = llg_value_scope_begin((i % 19) + 1);
    }
    for (size_t i = 0; i < count; ++i) {
        for (size_t j = 0; j < scopes[i]->count; ++j) {
            sv4_t* target = &scopes[i]->values[j];
            CHECK(value_scope_index_find(target) == scopes[i]);
            llg_value_scope_t* retained = value_scope_retain_target(target);
            CHECK(retained == scopes[i]);
            value_scope_release(retained);
        }
    }
    llg_value_scope_t* pending = llg_value_scope_begin(1);
    sv4_t* target = pending->values;
    sv4_copy(target, &rhs);
    llg_nba_after(target, rhs, 1);
    llg_value_scope_end(pending);
    CHECK(!pending->active && pending->references == 1);
    CHECK(value_scope_index_find(target) == pending);
    /* A second queued write can retain an already lexically closed scope. */
    llg_nba_after(target, rhs, 2);
    CHECK(pending->references == 2);
    llg_nba_after(&global, rhs, 3);
    for (size_t i = count; i > 0; --i) llg_value_scope_end(scopes[i - 1]);
    CHECK(value_scope_count == 1);
    g.now = 1;
    commit_nbas(LLG_REGION_NBA);
    CHECK(pending->references == 1 && PROBE_BITS(*target, 0) == 7);
    g.now = 2;
    commit_nbas(LLG_REGION_NBA);
    /* Do not read target/pending after their final owning NBA is released. */
    CHECK(value_scope_count == 0 && value_scope_index == NULL);
    llg_rt_cleanup();
    CHECK(all_value_scopes == NULL && root_value_scopes == NULL);
    sv4_destroy(&global);
    sv4_destroy(&rhs);
    free(scopes);
    CHECK(value_test_live() == 0);
}

/* Temporaries scopes take no index entry, release their (wide) payloads on
 * end and on unwind, and share the cache with indexed scopes both ways. */
static void exercise_temporaries(void) {
    sv4_t wide = sv4_from_u64(9, 130, 0);
    llg_rt_init();
    llg_value_scope_t* temps = llg_value_scope_begin_temporaries(3);
    CHECK(temps->count == 3 && value_scope_count == 0);
    for (size_t j = 0; j < temps->count; ++j) {
        sv4_copy(&temps->values[j], &wide);
        CHECK(value_scope_index_find(&temps->values[j]) == NULL);
        CHECK(value_scope_retain_target(&temps->values[j]) == NULL);
    }
    llg_value_scope_end(temps);
    llg_value_scope_t* reused = llg_value_scope_begin(3);
    CHECK(reused == temps && value_scope_count == 3);
    CHECK(value_scope_index_find(&reused->values[1]) == reused);
    llg_value_scope_end(reused);
    CHECK(value_scope_count == 0);
    llg_value_scope_t* again = llg_value_scope_begin_temporaries(3);
    CHECK(again == reused && value_scope_count == 0);
    static const sv4_t empty_cell = SV4_EMPTY;
    for (size_t j = 0; j < again->count; ++j)
        CHECK(memcmp(&again->values[j], &empty_cell, sizeof(empty_cell)) == 0);
    sv4_copy(&again->values[2], &wide);
    /* Left registered: runtime cleanup unwinds it and destroys the payload. */
    llg_rt_cleanup();
    CHECK(all_value_scopes == NULL && root_value_scopes == NULL);
    sv4_destroy(&wide);
    CHECK(value_test_live() == 0);
}

int main(void) {
    for (unsigned cycle = 0; cycle < 4; ++cycle) exercise_index();
    for (unsigned cycle = 0; cycle < 2; ++cycle) exercise_temporaries();
    puts("scope address index: OK");
    return 0;
}
