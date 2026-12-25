#include "llg_rt.c"
#include "probe.h"

/* The hot parts of concurrent assertions (scheduler/state.c,
 * llg_assertion_hot_t): one line-aligned array in registration order whose
 * entries and records point at each other through every growth of the
 * array, the per-publication walks that read them, the record of what each
 * clock signal clocks (g.clock_signals), which the clock walk follows, and
 * the list of the assertions with an asynchronous accept_on/reject_on
 * (g.async_aborts). */

#define CLOCKS 3u
#define ASSERTIONS 37u

static unsigned abort_calls;

static int predicate_false(void* data) {
    (void)data;
    return 0;
}

static int abort_holds(void* data) {
    (void)data;
    abort_calls++;
    return 1;
}

static sv4_t* clock_of(sv4_t* clocks, unsigned index) { return &clocks[index % CLOCKS]; }
static int edge_of(unsigned index) { return index % 2u ? LLG_EV_NEGEDGE : LLG_EV_POSEDGE; }
static int kind_of(unsigned index) {
    return index % 3u == 2u ? LLG_ASSERTION_COVER : LLG_ASSERTION_ASSERT;
}
static int disabled_by(unsigned index) { return index % 5u == 4u; }
/* Every fourth assertion has an accept_on/reject_on control; every other
 * one of those is synchronous. */
static int has_abort(unsigned index) { return index % 4u == 1u; }
static int abort_sync_of(unsigned index) { return index % 8u == 5u; }
/* Every seventh assertion is a sequence assertion (indices 3, 10, 17, ...),
 * whose one step is clocked by a posedge of clock 2: none of them has that
 * leading clock edge, so each takes it as an extra clock. */
static int sequence_of(unsigned index) { return index % 7u == 3u; }
#define EXTRA_CLOCK 2u

/* The references of the probe's registration tables (llg_rt.h): every
 * table shares them, so a table is built just before its call, once its
 * rows have taken every reference they name. Each distinct one is kept
 * once. */
#define PROBE_REFS 64u
static llg_reg_ref_t probe_refs[PROBE_REFS];
static int probe_ref_functions[PROBE_REFS];
static uint32_t probe_ref_count;
/* The text every row names: "a" (1), "l" (3) and "s" (5). */
static const llg_reg_pool_t probe_pool[6] = "a\0l\0s";
#define PROBE_LABEL 1u
#define PROBE_LOCATION 3u
#define PROBE_SCOPE 5u

static void probe_store(volatile llg_reg_ref_t* refs) {
    for (uint32_t index = 0; index < probe_ref_count; index++) refs[index] = probe_refs[index];
}

static uint16_t probe_reference(llg_reg_ref_t ref, int function) {
    for (uint32_t index = 0; index < probe_ref_count; index++)
        if (probe_ref_functions[index] == function &&
            (function ? probe_refs[index].function == ref.function
                      : probe_refs[index].object == ref.object))
            return (uint16_t)(index + 1u);
    CHECK(probe_ref_count < PROBE_REFS);
    probe_refs[probe_ref_count] = ref;
    probe_ref_functions[probe_ref_count] = function;
    return (uint16_t)++probe_ref_count;
}

static uint16_t probe_object(void* object) {
    if (!object) return 0;
    llg_reg_ref_t ref = {.object = object};
    return probe_reference(ref, 0);
}

static uint16_t probe_function(llg_reg_fn function) {
    if (!function) return 0;
    llg_reg_ref_t ref;
    ref.function = function;
    return probe_reference(ref, 1);
}

/* A table of `count` rows over the references taken so far. */
static llg_reg_table_t probe_table(const void* rows, uint32_t count) {
    return (llg_reg_table_t){.rows = rows, .pool = probe_pool, .refs = probe_store,
                             .count = count, .pool_bytes = sizeof(probe_pool),
                             .ref_count = probe_ref_count};
}

/* `count` rows through one table (llg_assertion_register_table). */
static int register_rows(const llg_assertion_row_t* rows, uint32_t count) {
    const llg_reg_table_t table = probe_table(rows, count);
    return llg_assertion_register_table(&table, 1);
}

static int register_row(const llg_assertion_row_t* row) { return register_rows(row, 1); }

/* A plain predicate assertion with no actions. */
static llg_assertion_row_t predicate_row(sv4_t* clock, llg_concurrent_assertion_predicate_fn
                                         antecedent, llg_concurrent_assertion_predicate_fn
                                         consequent, int overlapped, uint64_t identity) {
    return (llg_assertion_row_t){
        .clock = probe_object(clock), .antecedent = probe_function((llg_reg_fn)antecedent),
        .consequent = probe_function((llg_reg_fn)consequent), .label = PROBE_LABEL,
        .location = PROBE_LOCATION, .scope = PROBE_SCOPE, .identity = identity,
        .form = LLG_ASSERTION_FORM_PREDICATE, .kind = LLG_ASSERTION_ASSERT,
        .edge = LLG_EV_POSEDGE, .flags = overlapped ? LLG_ASSERTION_ROW_OVERLAPPED : 0u};
}

static sv4_t probe_clocks[CLOCKS];
static const llg_sequence_transition_t extra_step = {
    .from = 0, .to = 1, .min_delay = 1, .max_delay = 1, .atom = LLG_SEQUENCE_EPSILON,
    .clock = &probe_clocks[EXTRA_CLOCK], .edge = LLG_EV_POSEDGE};
static const llg_sequence_graph_t extra_clocked = {
    .states = 2, .start = 0, .accept = 1, .transition_count = 1, .transitions = &extra_step};

static void check_layout(size_t count) {
    CHECK(g.assertion_count == count);
    CHECK(g.assertion_hot_capacity >= count);
    CHECK((uintptr_t)g.assertion_hot % LLG_ASSERTION_HOT_ALIGN == 0);
    size_t index = 0;
    const llg_concurrent_assertion_t* previous = NULL;
    for (llg_concurrent_assertion_t* assertion = g.assertions; assertion;
         assertion = assertion->next, index++) {
        CHECK(index < count);
        CHECK(assertion->hot == &g.assertion_hot[index]);
        CHECK(assertion->hot->record == assertion);
        /* Records sit on line boundaries; within a block, one stride after
         * the record registered before. */
        CHECK((uintptr_t)assertion % LLG_ASSERTION_HOT_ALIGN == 0);
        if (previous && (uintptr_t)assertion > (uintptr_t)previous)
            CHECK((uintptr_t)assertion - (uintptr_t)previous >= sizeof(*assertion));
        previous = assertion;
    }
    CHECK(index == count);
    CHECK(count == 0 || g.assertion_tail->hot == &g.assertion_hot[count - 1u]);
    /* The asynchronous-abort list holds exactly the assertions with an
     * asynchronous control, in registration order. */
    const llg_concurrent_assertion_t* next_async = g.async_aborts;
    for (const llg_concurrent_assertion_t* assertion = g.assertions; assertion;
         assertion = assertion->next) {
        if (!assertion->hot->abort_condition || assertion->hot->abort_sync) continue;
        CHECK(next_async == assertion);
        if (!assertion->async_abort_next) CHECK(g.async_aborts_tail == assertion);
        next_async = assertion->async_abort_next;
    }
    CHECK(next_async == NULL);
    CHECK((g.async_aborts == NULL) == (g.async_aborts_tail == NULL));
}

static void check_fields(sv4_t* clocks, sv4_t* disable) {
    for (unsigned index = 0; index < ASSERTIONS; index++) {
        const llg_assertion_hot_t* hot = &g.assertion_hot[index];
        CHECK(hot->clock == clock_of(clocks, index));
        CHECK(hot->edge == edge_of(index));
        CHECK(hot->kind == kind_of(index));
        CHECK(hot->disable == (disabled_by(index) ? disable : NULL));
        CHECK(hot->abort_condition == (has_abort(index) ? abort_holds : NULL));
        CHECK(hot->abort_sync == (has_abort(index) && abort_sync_of(index)));
        CHECK(hot->enabled == 1 && hot->expect_active == 0);
        CHECK(hot->clock_gate == NULL);
        CHECK(hot->extra_clock_count == (sequence_of(index) ? 1u : 0u));
        CHECK(!sequence_of(index) || hot->extra_clocks[0].signal == &clocks[EXTRA_CLOCK]);
        CHECK(hot->record->identity == 100u + index);
        CHECK(hot->record->consequent_sequence == (sequence_of(index) ? &extra_clocked : NULL));
    }
}

static int marked(size_t position) {
    return (int)((g.assertion_marks[position >> 6] >> (position & 63u)) & 1u);
}

/* A posedge of clock `clock` marks exactly the live assertions with that
 * leading or extra clock edge, whether or not their disable iff holds then:
 * a pending edge, or a clock event of a sequence assertion, and the mark that
 * makes the Observed pass visit it. The Observed region tests the condition
 * with its current value (decision SB-D1). A negedge reaches the assertions
 * on that edge alone. */
static void check_clock_walk(sv4_t* clocks, sv4_t* disable, unsigned off, unsigned clock) {
    sv4_t zero = sv4_zero(1, 0);
    sv4_t one = sv4_from_u64(1, 1, 0);
    for (int disabled = 0; disabled < 2; disabled++) {
        sv4_replace(disable, sv4_from_u64((uint64_t)disabled, 1, 0));
        for (int rising = 1; rising >= 0; rising--) {
            assertion_marks_preponed();
            for (unsigned index = 0; index < ASSERTIONS; index++) CHECK(!marked(index));
            g.assertion_edges_pending = 0;
            assertion_clock_signal_changed(clock_signal_find(&clocks[clock]), &clocks[clock],
                                           rising ? zero : one, rising ? one : zero);
            unsigned reached = 0;
            for (unsigned index = 0; index < ASSERTIONS; index++) {
                int leading = index % CLOCKS == clock &&
                              edge_of(index) == (rising ? LLG_EV_POSEDGE : LLG_EV_NEGEDGE);
                int extra = sequence_of(index) && clock == EXTRA_CLOCK && rising;
                int expected = (leading || extra) && index != off;
                const llg_concurrent_assertion_t* record = g.assertion_hot[index].record;
                CHECK(record->hot->edge_pending == (expected && !sequence_of(index)));
                CHECK(g.assertion_hot[index].events == sequence_of(index));
                CHECK((record->clock_events != NULL) == (expected && sequence_of(index)));
                CHECK(marked(index) == expected);
                reached += (unsigned)expected;
            }
            CHECK(reached != 0 && g.assertion_edges_pending == 1);
        }
    }
    assertion_marks_preponed();
    sv4_replace(disable, sv4_zero(1, 0));
    sv4_destroy(&zero);
    sv4_destroy(&one);
}

/* Each clock's record lists exactly the assertions with that leading or
 * extra clock, each once, by ascending position: an extra clock joins the
 * list of a signal that later assertions already took. A signal that clocks
 * nothing has no record, and its change marks no assertion. */
static void check_clock_records(sv4_t* clocks, sv4_t* disable) {
    for (unsigned clock = 0; clock < CLOCKS; clock++) {
        const llg_clock_signal_t* users = clock_signal_find(&clocks[clock]);
        CHECK(users != NULL);
        if (!users) continue;
        size_t at = 0;
        for (unsigned index = 0; index < ASSERTIONS; index++) {
            if (index % CLOCKS != clock && !(sequence_of(index) && clock == EXTRA_CLOCK)) continue;
            CHECK(at < users->assertion_count && users->assertions[at] == index);
            at++;
        }
        CHECK(at == users->assertion_count);
    }
    CHECK(clock_signal_find(disable) == NULL);
    sv4_t zero = sv4_zero(1, 0);
    sv4_t one = sv4_from_u64(1, 1, 0);
    for (llg_concurrent_assertion_t* a = g.assertions; a; a = a->next) {
        a->hot->edge_pending = 0;
        free_assertion_clock_events(a);
    }
    g.assertion_edges_pending = 0;
    uint64_t order = llg_assertion_event_order;
    assertion_clock_signal_changed(clock_signal_find(disable), disable, zero, one);
    /* Every publication still takes its place in the event order. */
    CHECK(llg_assertion_event_order == order + 1);
    CHECK(g.assertion_edges_pending == 0);
    for (const llg_concurrent_assertion_t* a = g.assertions; a; a = a->next)
        CHECK(!a->hot->edge_pending && !a->clock_events);
    sv4_destroy(&zero);
    sv4_destroy(&one);
}

/* A publication evaluates the control of every enabled assertion with an
 * asynchronous accept_on/reject_on, and of no other. */
static void check_abort_walk(unsigned off) {
    unsigned expected = 0;
    for (unsigned index = 0; index < ASSERTIONS; index++)
        expected += (unsigned)(has_abort(index) && !abort_sync_of(index) && index != off);
    abort_calls = 0;
    assertion_abort_condition_changed();
    CHECK(abort_calls == expected && expected != 0);
}

static void exercise(void) {
    llg_rt_init();
    probe_ref_count = 0;
    sv4_t* clocks = probe_clocks;
    for (unsigned index = 0; index < CLOCKS; index++) clocks[index] = sv4_zero(1, 0);
    sv4_t disable = sv4_zero(1, 0);
    check_layout(0);
    for (unsigned index = 0; index < ASSERTIONS; index++) {
        sv4_t* condition = disabled_by(index) ? &disable : NULL;
        llg_concurrent_assertion_predicate_fn control = has_abort(index) ? abort_holds : NULL;
        int sync = has_abort(index) && abort_sync_of(index);
        int reject = has_abort(index) && index % 3u == 0u && !sequence_of(index);
        llg_assertion_row_t row = {
            .clock = probe_object(clock_of(clocks, index)), .disable = probe_object(condition),
            .abort_condition = probe_function((llg_reg_fn)control), .label = PROBE_LABEL,
            .location = PROBE_LOCATION, .scope = PROBE_SCOPE, .identity = 100u + index,
            .kind = (uint8_t)kind_of(index), .edge = (uint8_t)edge_of(index),
            .flags = LLG_ASSERTION_ROW_OVERLAPPED | (reject ? LLG_ASSERTION_ROW_ABORT_REJECT : 0u) |
                     (sync ? LLG_ASSERTION_ROW_ABORT_SYNC : 0u)};
        if (sequence_of(index)) {
            row.form = LLG_ASSERTION_FORM_SEQUENCE;
            row.consequent = probe_object((void*)&extra_clocked);
        } else {
            row.form = LLG_ASSERTION_FORM_PREDICATE;
            row.consequent = probe_function((llg_reg_fn)predicate_false);
        }
        CHECK(register_row(&row) == 1);
        /* The array grows at 8, 16 and 32 entries and moves each time. */
        check_layout(index + 1u);
        /* The first asynchronous control is the second assertion's. */
        CHECK((g.async_aborts != NULL) == (index >= 1u));
    }
    CHECK(g.assertion_hot_capacity == 64);
    check_fields(clocks, &disable);
    check_clock_records(clocks, &disable);
    for (unsigned clock = 0; clock < CLOCKS; clock++)
        check_clock_walk(clocks, &disable, ASSERTIONS, clock);
    check_abort_walk(ASSERTIONS);
    /* A disabled assertion without attempts takes no part in either walk. */
    const unsigned abort_off = 9, clock_off = 12;
    CHECK(has_abort(abort_off) && !abort_sync_of(abort_off));
    g.assertion_hot[abort_off].enabled = 0;
    check_abort_walk(abort_off);
    g.assertion_hot[abort_off].enabled = 1;
    CHECK(clock_off % CLOCKS == 0 && edge_of(clock_off) == LLG_EV_POSEDGE);
    g.assertion_hot[clock_off].enabled = 0;
    check_clock_walk(clocks, &disable, clock_off, 0);
    llg_rt_cleanup();
    CHECK(g.assertions == NULL && g.assertion_tail == NULL);
    CHECK(g.assertion_hot == NULL && g.assertion_hot_block == NULL);
    CHECK(g.assertion_count == 0 && g.assertion_hot_capacity == 0);
    CHECK(g.async_aborts == NULL && g.async_aborts_tail == NULL);
    CHECK(g.clock_signals.count == 0 && g.clock_signal_records == NULL);
    for (unsigned index = 0; index < CLOCKS; index++) sv4_destroy(&clocks[index]);
    sv4_destroy(&disable);
}

static int many_predicate_true(void* data) {
    (void)data;
    return 1;
}

/* The fields an Observed visit of a predicate assertion reads lie in the
 * record's first two lines. */
static void check_record_fields(void) {
    const size_t lines = 2u * LLG_ASSERTION_HOT_ALIGN;
    CHECK(offsetof(llg_concurrent_assertion_t, hot) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, antecedent) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, consequent) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, data) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, pass_desc) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, fail_desc) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, attempts) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, acov) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, endpoint_event) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, future_clock) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, property) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, consequent_sequence) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, clock_events) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, procedural) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, single_attempt) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, lag_replaying) < lines);
    CHECK(offsetof(llg_concurrent_assertion_t, fail_action_off) < lines);
}

/* `|=>` attempts that end, by their consequent or by a kill, are reused by
 * the next ones; cleanup frees the reused ones too. */
static int attempt_antecedent(void* data) {
    (void)data;
    return 1;
}

static void exercise_attempts(void) {
    llg_rt_init();
    probe_ref_count = 0;
    sv4_t clock = sv4_zero(1, 0);
    const llg_assertion_row_t row =
        predicate_row(&clock, attempt_antecedent, many_predicate_true, 0, 1u);
    CHECK(register_row(&row) == 1);
    llg_concurrent_assertion_t* assertion = g.assertions;
    CHECK(g.assertion_attempt_free == NULL);
    assertion_attempt_enqueue(assertion);
    assertion_attempt_enqueue(assertion);
    llg_assertion_attempt_t* first = assertion->attempts;
    llg_assertion_attempt_t* second = first->next;
    CHECK(second && assertion->attempts_tail == second && !second->next);
    free_assertion_attempts(assertion);
    CHECK(assertion->attempts == NULL && assertion->attempts_tail == NULL);
    CHECK(g.assertion_attempt_free == second && second->next == first);
    assertion_attempt_enqueue(assertion);
    CHECK(assertion->attempts == second && !second->next && second->due == 1);
    CHECK(g.assertion_attempt_free == first);
    llg_rt_cleanup();
    CHECK(g.assertion_attempt_free == NULL && g.assertion_record_blocks == NULL);
    CHECK(g.assertion_record_left == 0 && g.assertion_record_block_size == 0);
    sv4_destroy(&clock);
}

/* The marks of many assertions: a walk finds exactly the marked positions in
 * ascending order across words and summary words, reaches a mark set ahead of
 * it during the walk and leaves one set behind it for the next walk. */
#define MANY 10000u


/* Rows per table of the many assertions: the last table is shorter. */
#define MANY_ROWS 1024u
#define MANY_TABLES ((MANY + MANY_ROWS - 1u) / MANY_ROWS)

static void exercise_marks(void) {
    llg_rt_init();
    probe_ref_count = 0;
    sv4_t clock = sv4_zero(1, 0);
    static llg_assertion_row_t rows[MANY];
    llg_reg_table_t tables[MANY_TABLES];
    for (unsigned index = 0; index < MANY; index++)
        rows[index] = predicate_row(&clock, NULL, many_predicate_true, 1, index);
    for (unsigned table = 0; table < MANY_TABLES; table++)
        tables[table] = probe_table(&rows[table * MANY_ROWS],
                                    table + 1u < MANY_TABLES ? MANY_ROWS
                                                             : MANY - table * MANY_ROWS);
    CHECK(llg_assertion_register_table(tables, MANY_TABLES) == 1);
    /* Row i of table t is assertion t * rows + i, in registration order. */
    CHECK(g.assertion_count == MANY);
    for (unsigned index = 0; index < MANY; index++)
        CHECK(g.assertion_hot[index].record->identity == index);
    CHECK(assertion_mark_next(0) == SIZE_MAX);
    static uint8_t expected[MANY];
    uint64_t state = 0x9e3779b97f4a7c15ULL;
    for (unsigned round = 0; round < 4; round++) {
        memset(expected, 0, sizeof(expected));
        /* Sparse rounds leave whole summary words empty; dense ones fill
         * whole words. */
        uint64_t density = round % 2u ? 3u : 997u;
        for (unsigned index = 0; index < MANY; index++) {
            state = state * 6364136223846793005ULL + 1442695040888963407ULL;
            if ((state >> 33) % density == 0 || index == MANY - 1u) {
                expected[index] = 1;
                assertion_mark(index);
            }
        }
        size_t at = 0, behind = SIZE_MAX, ahead = SIZE_MAX;
        for (size_t next = assertion_mark_next(0); next != SIZE_MAX;
             next = assertion_mark_next(next + 1)) {
            while (at < next) CHECK(!expected[at++]);
            CHECK(expected[next]);
            expected[next] = 0;
            assertion_unmark(next);
            at = next + 1;
            if (behind == SIZE_MAX && next > 5000u) {
                /* Marked during the walk: one behind it, one far ahead. */
                behind = next / 2;
                ahead = next + 2000u < MANY - 1u ? next + 2000u : MANY - 2u;
                if (!expected[ahead]) {
                    expected[ahead] = 1;
                    assertion_mark(ahead);
                }
                assertion_mark(behind);
            }
        }
        while (at < MANY) CHECK(!expected[at++]);
        CHECK(behind != SIZE_MAX);
        CHECK(assertion_mark_next(0) == behind);
        assertion_unmark(behind);
        CHECK(assertion_mark_next(0) == SIZE_MAX);
    }
    llg_rt_cleanup();
    CHECK(g.assertion_marks == NULL && g.assertion_mark_words == NULL);
    sv4_destroy(&clock);
}

/* Batches (llg_assertion_batch): a clock edge reaches a batch's members
 * through their state bytes alone, without marks or pending edges; the
 * Observed pass runs the batch's chunk functions, counts the vacuous
 * successes they return and visits only the members they hand over, which
 * read the values handed over. The state bytes follow controls and
 * attempts. Position 0 is a plain predicate assertion on the same clock;
 * batch 0 is positions 1 (`|->`), 2 (`|=>`) and 3 (no antecedent) on the
 * posedge, batch 1 position 4 on the negedge. */
#define BATCH_CHUNKS 2u

static unsigned batch_calls;
static unsigned plain_calls;
static uint8_t batch_seen[5];
/* Per position: whether the antecedent and the consequent hold. */
static int batch_antecedent[5];
static int batch_consequent[5];

static int plain_consequent(void* data) {
    (void)data;
    plain_calls++;
    return 1;
}

/* What a generated chunk function does for its members, from the state
 * bytes alone. */
static uint64_t batch_member(uint8_t* state, uint32_t position, int has_antecedent,
                             int overlapped) {
    const uint8_t s = state[position];
    batch_seen[position] = s;
    if (s != LLG_ASSERTION_BATCH_EDGE &&
        (s & (LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_ATTEMPTS)) !=
            (LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_ATTEMPTS))
        return 0;
    const int a = !has_antecedent || batch_antecedent[position];
    if (!a && s == LLG_ASSERTION_BATCH_EDGE) return 1;
    uint32_t values = has_antecedent ? (a ? LLG_ASSERTION_BATCH_ANTECEDENT : 0u) |
                                           LLG_ASSERTION_BATCH_ANTECEDENT_READ
                                     : 0u;
    if (!overlapped && s == LLG_ASSERTION_BATCH_EDGE) {
        llg_assertion_batch_values(position, values);
        return 0;
    }
    const int c = batch_consequent[position];
    values |= (c ? LLG_ASSERTION_BATCH_CONSEQUENT : 0u) | LLG_ASSERTION_BATCH_CONSEQUENT_READ;
    if (!overlapped || s != LLG_ASSERTION_BATCH_EDGE || !c)
        llg_assertion_batch_values(position, values);
    return 0;
}

static uint64_t batch_chunk_0(uint8_t* state) {
    batch_calls++;
    return batch_member(state, 1, 1, 1) + batch_member(state, 2, 1, 0);
}
static uint64_t batch_chunk_1(uint8_t* state) {
    batch_calls++;
    return batch_member(state, 3, 0, 1);
}
static uint64_t batch_chunk_neg(uint8_t* state) {
    batch_calls++;
    return batch_member(state, 4, 1, 1);
}

/* Batches 0 (three members, posedge) and 1 (one member, negedge), their
 * chunk functions `chunks` rows across two tables, the last `missing` of
 * them left out. */
static int register_batches_but(sv4_t* clock, uint32_t members, uint32_t missing) {
    static llg_assertion_batch_row_t rows[2];
    static llg_assertion_chunk_row_t chunks[3];
    rows[0] = (llg_assertion_batch_row_t){.clock = probe_object(clock), .members = members,
                                          .chunk_count = BATCH_CHUNKS, .chunk_members = 2,
                                          .edge = LLG_EV_POSEDGE};
    rows[1] = (llg_assertion_batch_row_t){.clock = probe_object(clock), .members = 1,
                                          .chunk_count = 1, .chunk_members = 2,
                                          .edge = LLG_EV_NEGEDGE};
    chunks[0].chunk = probe_function((llg_reg_fn)batch_chunk_0);
    chunks[1].chunk = probe_function((llg_reg_fn)batch_chunk_1);
    chunks[2].chunk = probe_function((llg_reg_fn)batch_chunk_neg);
    /* One batch per table; the chunks of batch 0 straddle two tables. */
    const llg_reg_table_t tables[2] = {probe_table(&rows[0], 1), probe_table(&rows[1], 1)};
    const llg_reg_table_t chunk_tables[2] = {probe_table(&chunks[0], 1),
                                             probe_table(&chunks[1], 2u - missing)};
    return llg_assertion_register_batches(tables, 2, chunk_tables, 2);
}

static int register_batches(sv4_t* clock) { return register_batches_but(clock, 3, 0); }

static llg_assertion_row_t batched_row(uint32_t batch, int has_antecedent, int32_t kind,
                                       int overlapped, uint64_t identity) {
    return (llg_assertion_row_t){
        .label = PROBE_LABEL, .location = PROBE_LOCATION, .scope = PROBE_SCOPE,
        .identity = identity, .batch = batch,
        .form = LLG_ASSERTION_FORM_BATCHED, .kind = (uint8_t)kind,
        .flags = (overlapped ? LLG_ASSERTION_ROW_OVERLAPPED : 0u) |
                 (has_antecedent ? LLG_ASSERTION_ROW_ANTECEDENT : 0u)};
}

static void batch_edge(sv4_t* clock, int rising) {
    sv4_t zero = sv4_zero(1, 0);
    sv4_t one = sv4_from_u64(1, 1, 0);
    sv4_replace(clock, rising ? sv4_from_u64(1, 1, 0) : sv4_zero(1, 0));
    assertion_clock_signal_changed(clock_signal_find(clock), clock, rising ? zero : one,
                                   rising ? one : zero);
    sv4_destroy(&zero);
    sv4_destroy(&one);
}

static void exercise_batches(void) {
    llg_rt_init();
    probe_ref_count = 0;
    sv4_t clock = sv4_zero(1, 0);
    CHECK(register_batches(&clock) == 1);
    /* Five rows in tables of two: the last table has one row. */
    const llg_assertion_row_t first[2] = {
        predicate_row(&clock, NULL, plain_consequent, 1, 10u),
        batched_row(0, 1, LLG_ASSERTION_ASSERT, 1, 11u)};
    const llg_assertion_row_t second[2] = {batched_row(0, 1, LLG_ASSERTION_ASSERT, 0, 12u),
                                           batched_row(0, 0, LLG_ASSERTION_ASSUME, 1, 13u)};
    const llg_assertion_row_t third[1] = {batched_row(1, 1, LLG_ASSERTION_ASSERT, 1, 14u)};
    const llg_reg_table_t tables[3] = {probe_table(first, 2), probe_table(second, 2),
                                       probe_table(third, 1)};
    CHECK(llg_assertion_register_table(tables, 3) == 1);
    /* Each member's position is its row's; each batch owns its chunks. */
    const llg_assertion_batch_t* batch = &g.assertion_batches[0];
    CHECK(batch->chunks[0] == batch_chunk_0 && batch->chunks[1] == batch_chunk_1);
    CHECK(g.assertion_batches[1].chunks[0] == batch_chunk_neg);
    CHECK(batch->registered == 3 && batch->positions[0] == 1 && batch->positions[1] == 2 &&
          batch->positions[2] == 3);
    CHECK(g.assertion_batches[1].registered == 1 && g.assertion_batches[1].positions[0] == 4);
    /* The clock's record lists the plain assertion and the two batches. */
    const llg_clock_signal_t* users = clock_signal_find(&clock);
    CHECK(users && users->assertion_count == 1 && users->assertions[0] == 0);
    CHECK(users && users->batch_count == 2 && users->batches[0] == &g.assertion_batches[0]);
    for (uint32_t position = 0; position < 5; position++)
        CHECK(g.assertion_hot[position].batched == (position != 0));

    /* Posedge: the plain assertion is marked, the members get the edge bit. */
    batch_antecedent[1] = 0;
    batch_antecedent[2] = 1;
    batch_consequent[3] = 1;
    batch_edge(&clock, 1);
    CHECK(marked(0) && !marked(1) && !marked(2) && !marked(3) && !marked(4));
    CHECK(g.assertion_state[1] == LLG_ASSERTION_BATCH_EDGE);
    CHECK(g.assertion_state[3] == LLG_ASSERTION_BATCH_EDGE && g.assertion_state[4] == 0);
    CHECK(g.assertion_edges_pending == 1 && g.assertion_batches_pending == &g.assertion_batches[0]);
    uint64_t vacuous = llg_assertion_vacuous_total;
    CHECK(run_concurrent_assertions_pass() == 1);
    /* Position 1 succeeds vacuously, 3 passes: both quiet. Position 2's
     * `|=>` attempt is handed over and lives on. */
    CHECK(batch_calls == BATCH_CHUNKS && plain_calls == 1);
    CHECK(llg_assertion_vacuous_total == vacuous + 1u);
    CHECK(!g.assertion_hot[1].record->attempts && !g.assertion_hot[3].record->attempts);
    CHECK(g.assertion_hot[2].record->attempts != NULL);
    CHECK(g.assertion_state[1] == 0 && g.assertion_state[3] == 0);
    CHECK(g.assertion_state[2] == LLG_ASSERTION_BATCH_ATTEMPTS);
    CHECK(assertion_mark_next(0) == SIZE_MAX && g.assertion_batches_pending == NULL);

    /* $assertoff: the attempt in progress of position 2 still matures at
     * the next posedge, which starts none; the other members see no edge. */
    CHECK(llg_assertion_control(LLG_ASSERTION_CONTROL_OFF, NULL, 0, NULL, 0) == 1);
    CHECK(g.assertion_state[1] == LLG_ASSERTION_BATCH_OFF);
    CHECK(g.assertion_state[2] == (LLG_ASSERTION_BATCH_OFF | LLG_ASSERTION_BATCH_ATTEMPTS));
    batch_edge(&clock, 0);
    CHECK(g.assertion_state[4] == LLG_ASSERTION_BATCH_OFF && g.assertion_batches_pending == NULL);
    batch_consequent[2] = 0;
    batch_edge(&clock, 1);
    CHECK(g.assertion_state[1] == LLG_ASSERTION_BATCH_OFF);
    CHECK(g.assertion_state[2] ==
          (LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_OFF | LLG_ASSERTION_BATCH_ATTEMPTS));
    uint64_t failed = llg_assertion_failure_counts[LLG_ASSERTION_ASSERT];
    batch_calls = 0;
    CHECK(run_concurrent_assertions_pass() == 1);
    /* Chunk 1's only member has no edge: nothing calls it. */
    CHECK(batch_calls == 1);
    CHECK(batch_seen[2] ==
          (LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_OFF | LLG_ASSERTION_BATCH_ATTEMPTS));
    CHECK(llg_assertion_failure_counts[LLG_ASSERTION_ASSERT] == failed + 1u);
    CHECK(!g.assertion_hot[2].record->attempts);
    CHECK(g.assertion_state[2] == LLG_ASSERTION_BATCH_OFF);

    /* $asserton, an edge, then $assertkill before the Observed region: the
     * edge starts nothing. */
    CHECK(llg_assertion_control(LLG_ASSERTION_CONTROL_ON, NULL, 0, NULL, 0) == 1);
    CHECK(g.assertion_state[1] == 0 && g.assertion_state[2] == 0);
    batch_antecedent[1] = 1;
    batch_consequent[1] = 0;
    batch_edge(&clock, 0);
    batch_edge(&clock, 1);
    CHECK(g.assertion_state[1] == LLG_ASSERTION_BATCH_EDGE);
    CHECK(llg_assertion_control(LLG_ASSERTION_CONTROL_KILL, NULL, 0, NULL, 0) == 1);
    CHECK(g.assertion_state[1] == LLG_ASSERTION_BATCH_OFF);
    CHECK(g.assertion_state[4] == LLG_ASSERTION_BATCH_OFF);
    failed = llg_assertion_failure_counts[LLG_ASSERTION_ASSERT];
    batch_calls = 0;
    CHECK(run_concurrent_assertions_pass() == 1);
    CHECK(llg_assertion_failure_counts[LLG_ASSERTION_ASSERT] == failed);
    CHECK(batch_calls == 0);
    llg_rt_cleanup();
    CHECK(g.assertion_state == NULL && g.assertion_batches == NULL);
    CHECK(g.assertion_batch_count == 0 && g.assertion_batches_pending == NULL);
    sv4_destroy(&clock);
}

/* Every batch registers in one call before any assertion; each table call
 * ends with every batch complete, its members asserts or assumes of a
 * known batch, and a row of a known form with known roles. A table is well
 * formed and its fields name its references and text. Anything else is
 * refused. */
static void exercise_batch_refusals(void) {
    sv4_t clock = sv4_zero(1, 0);
    for (int variant = 0; variant < 13; variant++) {
        llg_rt_init();
        probe_ref_count = 0;
        int ok = 1;
        const llg_assertion_row_t plain = predicate_row(&clock, NULL, plain_consequent, 1, 1u);
        if (variant == 0) {
            ok = register_batches_but(&clock, 0, 0);
        } else if (variant == 1) {
            CHECK(register_row(&plain) == 1);
            ok = register_batches(&clock);
        } else if (variant == 2) {
            CHECK(register_batches(&clock) == 1);
            ok = register_batches(&clock);
        } else if (variant <= 5) {
            CHECK(register_batches(&clock) == 1);
            /* A cover member, a member of no batch, one member too many, or
             * batch 1 left without its member. */
            llg_assertion_row_t rows[5] = {
                batched_row(0, 1, LLG_ASSERTION_ASSERT, 1, 2u),
                batched_row(0, 1, LLG_ASSERTION_ASSERT, 1, 3u),
                batched_row(0, 1, LLG_ASSERTION_ASSERT, 1, 4u),
                batched_row(1, 1, LLG_ASSERTION_ASSERT, 1, 5u),
                batched_row(0, 1, LLG_ASSERTION_ASSERT, 1, 6u)};
            uint32_t count = 4;
            if (variant == 3) rows[1].kind = LLG_ASSERTION_COVER;
            if (variant == 4) rows[3].batch = 2;
            if (variant == 5) count = 5;
            ok = register_rows(rows, count);
            if (variant == 5) {
                CHECK(ok == 0);
                llg_last_failure = 0;
                llg_rt_cleanup();
                llg_rt_init();
                CHECK(register_batches(&clock) == 1);
                ok = register_rows(rows, 3);
            }
        } else if (variant == 6) {
            llg_assertion_row_t unknown = plain;
            unknown.form = 9;
            ok = register_row(&unknown);
        } else if (variant == 7) {
            static const llg_assertion_extra_t extra = {.flags = 8u};
            llg_assertion_row_t row = plain;
            row.extra = probe_object((void*)&extra);
            ok = register_row(&row);
        } else if (variant == 8) {
            /* A reference the table does not hold. */
            llg_assertion_row_t row = plain;
            row.disable = (uint16_t)(probe_ref_count + 1u);
            ok = register_row(&row);
        } else if (variant == 9) {
            /* Text past the pool. */
            llg_assertion_row_t row = plain;
            row.scope = (uint16_t)(sizeof(probe_pool) + 1u);
            ok = register_row(&row);
        } else if (variant == 10) {
            /* A pool of no bytes. */
            llg_reg_table_t table = probe_table(&plain, 1);
            table.pool_bytes = 0;
            ok = llg_assertion_register_table(&table, 1);
        } else if (variant == 11) {
            /* References without the function that stores them. */
            llg_reg_table_t table = probe_table(&plain, 1);
            table.refs = NULL;
            ok = llg_assertion_register_table(&table, 1);
        } else {
            /* A batch left without one of its chunk functions. */
            ok = register_batches_but(&clock, 3, 1);
        }
        CHECK(ok == 0 && g.finish && llg_last_failure);
        llg_last_failure = 0;
        llg_rt_cleanup();
    }
    sv4_destroy(&clock);
}

/* Actions whose body many assertions share (llg_assertion_action_class_t):
 * a row's member selects the instance record its action process starts
 * with. Registration refuses a member past its class, a member of an
 * action that is not shared and a class whose body frame has no room for
 * the record. */
typedef struct {
    llg_co_frame_t co;
    const void* _llg_instance;
} shared_action_frame_t;
static const void* shared_action_seen;
static llg_co_status_t shared_action_body(llg_co_frame_t* co, llg_co_chain_t* ch) {
    (void)ch;
    shared_action_seen = ((shared_action_frame_t*)co)->_llg_instance;
    return LLG_CO_DONE;
}
static const llg_co_desc_t shared_action_desc = {
    shared_action_body, NULL, sizeof(shared_action_frame_t), NULL, 0, 0};
static const llg_co_desc_t small_action_desc = {
    shared_action_body, NULL, sizeof(llg_co_frame_t), NULL, 0, 0};
static const uint32_t shared_action_records[3] = {7u, 8u, 9u};
static const llg_assertion_action_class_t shared_actions = {
    &shared_action_desc, shared_action_records, sizeof(uint32_t), 3u};
static const llg_assertion_action_class_t small_actions = {
    &small_action_desc, shared_action_records, sizeof(uint32_t), 3u};

/* Settled members (LLG_ASSERTION_BATCH_SETTLED): one batch of one chunk
 * whose member, `settle_image |-> 1` disabled by `settle_disable`, reads the
 * Preponed image of `settle_input` (its input row). A quiet outcome repeats
 * at later edges without a call (each call is checked under LLG_CO_DEBUG)
 * until the image changes, the condition changes or a control task runs. */
static unsigned settle_calls;
static sv4_t settle_input;
static sv4_t settle_disable;
static const sv4_t* settle_image;

static uint64_t settle_chunk(uint8_t* state) {
    settle_calls++;
    const uint8_t b = state[0];
    const uint8_t s = (uint8_t)(b & ~LLG_ASSERTION_BATCH_SETTLED_BITS);
    if (s == LLG_ASSERTION_BATCH_EDGE && (b & LLG_ASSERTION_BATCH_SETTLED))
        return (b & LLG_ASSERTION_BATCH_SETTLED_VACUOUS) != 0;
    if (s != LLG_ASSERTION_BATCH_EDGE) return 0;
    if (sv4_to_bool(settle_disable)) {
        state[0] = LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_SETTLED;
        return 0;
    }
    if (!sv4_to_bool(*settle_image)) {
        state[0] = LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_SETTLED_BITS;
        return 1;
    }
    state[0] = LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_SETTLED;
    return 0;
}

static void settle_sample(int value) {
    sv4_replace(&settle_input, sv4_from_u64((uint64_t)value, 1, 0));
    g.now++;
    sample_preponed_values();
}

/* An edge and its Observed pass: whether the chunk ran, and the vacuous
 * successes counted. */
static int settle_edge(sv4_t* clock, uint64_t* vacuous) {
    const unsigned calls = settle_calls;
    const uint64_t before = llg_assertion_vacuous_total;
    batch_edge(clock, 0);
    batch_edge(clock, 1);
    CHECK(run_concurrent_assertions_pass() == 1);
    *vacuous = llg_assertion_vacuous_total - before;
    return settle_calls != calls;
}

static void exercise_settled_members(void) {
    llg_rt_init();
    probe_ref_count = 0;
    sv4_t clock = sv4_zero(1, 0);
    settle_input = sv4_zero(1, 0);
    settle_disable = sv4_zero(1, 0);
    settle_image = llg_sampled_register_value(&settle_input);
    static llg_assertion_batch_row_t batch_rows[1];
    static llg_assertion_chunk_row_t chunk_rows[1];
    batch_rows[0] = (llg_assertion_batch_row_t){.clock = probe_object(&clock), .members = 1,
                                                .chunk_count = 1, .chunk_members = 8,
                                                .edge = LLG_EV_POSEDGE};
    chunk_rows[0].chunk = probe_function((llg_reg_fn)settle_chunk);
    const llg_reg_table_t batches = probe_table(batch_rows, 1);
    const llg_reg_table_t chunks = probe_table(chunk_rows, 1);
    CHECK(llg_assertion_register_batches(&batches, 1, &chunks, 1) == 1);
    llg_assertion_row_t member = batched_row(0, 1, LLG_ASSERTION_ASSERT, 1, 21u);
    member.disable = probe_object(&settle_disable);
    CHECK(register_row(&member) == 1);
    static llg_assertion_input_row_t inputs[1];
    inputs[0] = (llg_assertion_input_row_t){.position = 0, .signal = probe_object(&settle_input)};
    const llg_reg_table_t input_table = probe_table(inputs, 1);
    CHECK(llg_assertion_register_inputs(&input_table, 1) == 1);
    /* The watched image leaves the copy list. */
    CHECK(g.sampled_watch_count == 1 && g.sampled_values == NULL);
    CHECK(g.sampled_watches[0].reader_count == 1 && g.sampled_watches[0].readers[0] == 0);
    CHECK(llg_assertion_register_inputs(&input_table, 1) == 0);
    llg_last_failure = 0;
    g.finish = 0;
#ifdef LLG_CO_DEBUG
    const int skips = 0;
#else
    const int skips = 1;
#endif
    uint64_t vacuous = 0;
    settle_sample(0);
    CHECK(settle_edge(&clock, &vacuous) && vacuous == 1);
    CHECK(g.assertion_state[0] == LLG_ASSERTION_BATCH_SETTLED_BITS);
    CHECK(settle_edge(&clock, &vacuous) == !skips && vacuous == 1);
    /* An unchanged image keeps the outcome; a changed one ends it. */
    settle_sample(0);
    CHECK(settle_edge(&clock, &vacuous) == !skips && vacuous == 1);
    settle_sample(1);
    CHECK(sv4_to_bool(*settle_image));
    CHECK(g.assertion_state[0] == 0);
    CHECK(settle_edge(&clock, &vacuous) && vacuous == 0);
    CHECK(g.assertion_state[0] == LLG_ASSERTION_BATCH_SETTLED);
    CHECK(settle_edge(&clock, &vacuous) == !skips && vacuous == 0);
    /* The disable condition: no attempt while it holds, then again one. */
    sv4_replace(&settle_disable, sv4_from_u64(1, 1, 0));
    assertion_disable_signal_changed(&settle_disable);
    CHECK(g.assertion_state[0] == 0);
    CHECK(settle_edge(&clock, &vacuous) && vacuous == 0);
    settle_sample(0);
    CHECK(settle_edge(&clock, &vacuous) && vacuous == 0);
    CHECK(settle_edge(&clock, &vacuous) == !skips && vacuous == 0);
    sv4_replace(&settle_disable, sv4_zero(1, 0));
    assertion_disable_signal_changed(&settle_disable);
    CHECK(settle_edge(&clock, &vacuous) && vacuous == 1);
    /* $assertoff and $asserton end the outcome as well. */
    CHECK(llg_assertion_control(LLG_ASSERTION_CONTROL_OFF, NULL, 0, NULL, 0) == 1);
    CHECK(llg_assertion_control(LLG_ASSERTION_CONTROL_ON, NULL, 0, NULL, 0) == 1);
    CHECK(g.assertion_state[0] == 0);
    CHECK(settle_edge(&clock, &vacuous) && vacuous == 1);
    llg_rt_cleanup();
    CHECK(g.sampled_watches == NULL && g.sampled_watch_count == 0);
    CHECK(g.assertion_input_readers == NULL);
    sv4_destroy(&clock);
    sv4_destroy(&settle_input);
    sv4_destroy(&settle_disable);
}

static unsigned follow_calls;
static unsigned follow_wide_calls;
static sv4_t follow_input;
static sv4_t follow_wide;
static const sv4_t* follow_image;
static const sv4_t* follow_wide_image;

static void follow_value(void* data, sv4_t* out) {
    (void)data;
    follow_calls++;
    sv4_copy(out, follow_image);
}

static void follow_wide_value(void* data, sv4_t* out) {
    (void)data;
    follow_wide_calls++;
    sv4_copy(out, follow_wide_image);
}

static void follow_sample(uint64_t value) {
    sv4_replace(&follow_input, sv4_from_u64(value, 8, 0));
    g.now++;
    sample_preponed_values();
}

static uint64_t follow_past(uint64_t ticks) {
    sv4_t value = SV4_EMPTY;
    llg_sampled_domain_past_to(&value, 0, ticks);
    const uint64_t known = sv4_to_u64(value);
    sv4_destroy(&value);
    return known;
}

/* A followed history domain (llg_sampled_register_domain_inputs) evaluates
 * only after its input image changed: a new time step extends its newest
 * run of ticks and a tick repeated within a step leaves it. LLG_CO_DEBUG
 * evaluates every tick and checks the repeated sample. */
static void exercise_followed_domains(void) {
    llg_rt_init();
    probe_ref_count = 0;
    sv4_t clock = sv4_zero(1, 0);
    follow_input = sv4_from_u64(3, 8, 0);
    follow_wide = sv4_zero(100, 0);
    follow_image = llg_sampled_register_value(&follow_input);
    follow_wide_image = llg_sampled_register_value(&follow_wide);
    CHECK(llg_sampled_clock_register_edge(0, &clock, LLG_EV_POSEDGE, NULL, NULL) == 1);
    follow_calls = 0;
    follow_wide_calls = 0;
    CHECK(llg_sampled_domain_register(0, 0, follow_value, NULL, 3) == 1);
    CHECK(llg_sampled_domain_register(1, 0, follow_wide_value, NULL, 1) == 1);
    CHECK(follow_calls == 1 && follow_wide_calls == 1);
    static llg_sampled_domain_input_row_t rows[2];
    rows[0] = (llg_sampled_domain_input_row_t){.domain = 0, .signal = probe_object(&follow_input)};
    rows[1] = (llg_sampled_domain_input_row_t){.domain = 1, .signal = probe_object(&follow_wide)};
    const llg_reg_table_t table = probe_table(rows, 2);
    CHECK(llg_sampled_register_domain_inputs(&table, 1) == 1);
    llg_sampled_domain_t* domain = find_sampled_domain(0);
    CHECK(domain->followed && domain->stale);
    CHECK(g.sampled_watch_count == 2 && g.sampled_values == NULL);
    CHECK(g.sampled_watches[0].domain_count == 1 && g.sampled_watches[0].domains[0] == domain);
    CHECK(g.sampled_watches[0].reader_count == 0);
    /* The compare reads each image and its signal from one dense pair. */
    CHECK(g.sampled_watch_pairs[0].image == follow_image &&
          g.sampled_watch_pairs[0].signal == &follow_input);
    CHECK(g.sampled_watch_pairs[1].image == follow_wide_image &&
          g.sampled_watch_pairs[1].signal == &follow_wide);
    CHECK(llg_sampled_register_domain_inputs(&table, 1) == 0);
    llg_last_failure = 0;
    g.finish = 0;
    llg_sampled_clock_t* sampled = find_sampled_clock(0);
#ifdef LLG_CO_DEBUG
    const unsigned checks = 1;
#else
    const unsigned checks = 0;
#endif
    follow_sample(3);
    sampled_clock_record(sampled);
    CHECK(follow_calls == 2 && !domain->stale);
    follow_sample(3);
    sampled_clock_record(sampled);
    CHECK(follow_calls == 2 + checks);
    /* A repeated tick of the step leaves the sample. */
    sampled_clock_record(sampled);
    CHECK(follow_calls == 2 + 2 * checks && domain->count == 1 && domain->tick_count == 2);
    follow_sample(9);
    CHECK(domain->stale);
    sampled_clock_record(sampled);
    CHECK(follow_calls == 3 + 2 * checks && !domain->stale);
    follow_sample(9);
    sampled_clock_record(sampled);
    CHECK(follow_calls == 3 + 3 * checks && domain->count == 2 && domain->tick_count == 4);
    /* Two runs: ticks 1 and 2 sampled 3, ticks 3 and 4 sample 9; the tick of
     * this step is not a prior one. */
    CHECK(follow_past(1) == 9 && follow_past(2) == 3 && follow_past(3) == 3);
    /* The wide image: every bit changes, then none. */
    CHECK(follow_wide_calls == 2 + 4 * checks);
    sv4_replace(&follow_wide, sv4_fill(1, 100, 0));
    follow_sample(9);
    CHECK(follow_calls == 3 + 3 * checks && find_sampled_domain(1)->stale);
    CHECK(sv4_same(*follow_wide_image, follow_wide));
    sampled_clock_record(sampled);
    CHECK(follow_calls == 3 + 4 * checks && follow_wide_calls == 3 + 4 * checks);
    follow_sample(9);
    sampled_clock_record(sampled);
    CHECK(follow_wide_calls == 3 + 5 * checks);
    /* The latest `limit` (4) ticks are kept, in one run; a read deeper than
     * that gives the initial value. */
    g.now++;
    CHECK(domain->count == 2 && domain->tick_count == 6);
    CHECK(follow_past(1) == 9 && follow_past(2) == 9 && follow_past(3) == 9);
    CHECK(follow_past(4) == 9 && follow_past(5) == 3);
    llg_rt_cleanup();
    CHECK(g.sampled_domain_readers == NULL && g.sampled_watches == NULL);
    CHECK(g.sampled_watch_pairs == NULL);
    sv4_destroy(&clock);
    sv4_destroy(&follow_input);
    sv4_destroy(&follow_wide);
}

/* 100K assertions, most with a disable iff condition of their own, every
 * hundredth on one shared condition and some on none: each condition's
 * change visits only the assertions it disables, in registration order. A
 * walk of every assertion per change would make the loop below quadratic. */
static void exercise_disable_index(void) {
    enum { CONDITIONS_MANY = 100000u, CONDITIONS_SPREAD = 100u };
    llg_rt_init();
    sv4_t clock = sv4_zero(1, 0);
    sv4_t shared = sv4_zero(1, 0);
    sv4_t* own = (sv4_t*)calloc(CONDITIONS_MANY, sizeof(*own));
    CHECK(own != NULL);
    size_t conditions = 1;
    for (uint32_t index = 0; index < CONDITIONS_MANY; index++) {
        own[index] = sv4_zero(1, 0);
        sv4_t* disable = index % CONDITIONS_SPREAD == 0 ? &shared : index % CONDITIONS_SPREAD == 1 ? NULL : &own[index];
        conditions += disable == &own[index];
        llg_concurrent_assertion_t* assertion =
            assertion_record_new(&clock, LLG_EV_POSEDGE, disable, LLG_ASSERTION_ASSERT, 1, "probe");
        assertion_disable_watch(assertion);
        g.assertion_state[index] = LLG_ASSERTION_BATCH_SETTLED_BITS;
    }
    CHECK(g.assertion_count == CONDITIONS_MANY && g.assertion_disable_count == conditions);
    const llg_assertion_disable_t* entry = (const llg_assertion_disable_t*)address_index_find(
        &g.assertion_disable_index, &shared, offsetof(llg_assertion_disable_t, signal));
    CHECK(entry && entry->count == CONDITIONS_MANY / CONDITIONS_SPREAD);
    for (uint32_t index = 0; index < entry->count; index++)
        CHECK(entry->positions[index] == index * CONDITIONS_SPREAD);
    /* A watched signal that disables nothing changes nothing. */
    assertion_disable_signal_changed(&clock);
    CHECK(g.assertion_state[2] == LLG_ASSERTION_BATCH_SETTLED_BITS);
    for (uint32_t index = 0; index < CONDITIONS_MANY; index++) {
        if (index % CONDITIONS_SPREAD < 2) continue;
        sv4_replace(&own[index], sv4_from_u64(index & 1u, 1, 0));
        assertion_disable_signal_changed(&own[index]);
        CHECK(!(g.assertion_state[index] & LLG_ASSERTION_BATCH_SETTLED_BITS));
        if (index + 1u < CONDITIONS_MANY)
            CHECK(g.assertion_state[index + 1u] == LLG_ASSERTION_BATCH_SETTLED_BITS);
    }
    CHECK(g.assertion_state[0] == LLG_ASSERTION_BATCH_SETTLED_BITS &&
          g.assertion_state[1] == LLG_ASSERTION_BATCH_SETTLED_BITS);
    sv4_replace(&shared, sv4_from_u64(1, 1, 0));
    assertion_disable_signal_changed(&shared);
    for (uint32_t index = 0; index < CONDITIONS_MANY; index += CONDITIONS_SPREAD) {
        CHECK(!(g.assertion_state[index] & LLG_ASSERTION_BATCH_SETTLED_BITS));
        CHECK(g.assertion_state[index + 1u] == LLG_ASSERTION_BATCH_SETTLED_BITS);
    }
    llg_rt_cleanup();
    CHECK(g.assertion_disables == NULL && g.assertion_disable_count == 0);
    CHECK(g.assertion_disable_index.count == 0);
    for (uint32_t index = 0; index < CONDITIONS_MANY; index++) sv4_destroy(&own[index]);
    free(own);
    sv4_destroy(&shared);
    sv4_destroy(&clock);
}

static void exercise_shared_actions(void) {
    sv4_t clock = sv4_zero(1, 0);
    for (int variant = 0; variant < 4; variant++) {
        llg_rt_init();
        probe_ref_count = 0;
        llg_assertion_row_t row = predicate_row(&clock, NULL, plain_consequent, 1, 1u);
        row.pass_desc = probe_object((void*)&shared_actions);
        row.pass_member = 2u;
        row.fail_desc = probe_object((void*)&shared_action_desc);
        row.flags |= LLG_ASSERTION_ROW_PASS_SHARED;
        if (variant == 1) row.pass_member = 3u;
        if (variant == 2) row.fail_member = 1u;
        if (variant == 3) row.pass_desc = probe_object((void*)&small_actions);
        const int ok = register_row(&row);
        if (variant == 0) {
            llg_concurrent_assertion_t* assertion = g.assertions;
            CHECK(ok == 1 && assertion);
            CHECK(assertion->pass_desc == &shared_action_desc);
            CHECK(assertion->pass_record == &shared_action_records[2]);
            CHECK(assertion->fail_desc == &shared_action_desc && !assertion->fail_record);
            shared_action_seen = NULL;
            assertion_action(assertion, assertion->pass_desc, assertion->pass_record);
            llg_rt_run();
            CHECK(shared_action_seen == &shared_action_records[2]);
        } else {
            CHECK(ok == 0 && g.finish && llg_last_failure);
            llg_last_failure = 0;
        }
        llg_rt_cleanup();
    }
    sv4_destroy(&clock);
}

int main(void) {
    /* A second run after cleanup starts from an empty array again. */
    for (int run = 0; run < 2; run++) exercise();
    check_record_fields();
    exercise_attempts();
    exercise_marks();
    exercise_batches();
    exercise_batch_refusals();
    exercise_settled_members();
    exercise_followed_domains();
    exercise_disable_index();
    exercise_shared_actions();
    CHECK(value_test_live() == 0);
    puts("assertion hot parts: OK");
    return 0;
}
