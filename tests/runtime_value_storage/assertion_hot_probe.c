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
    sv4_t* clocks = probe_clocks;
    for (unsigned index = 0; index < CLOCKS; index++) clocks[index] = sv4_zero(1, 0);
    sv4_t disable = sv4_zero(1, 0);
    check_layout(0);
    for (unsigned index = 0; index < ASSERTIONS; index++) {
        sv4_t* condition = disabled_by(index) ? &disable : NULL;
        llg_concurrent_assertion_predicate_fn control = has_abort(index) ? abort_holds : NULL;
        int sync = has_abort(index) && abort_sync_of(index);
        int reject = has_abort(index) && index % 3u == 0u;
        int ok;
        if (sequence_of(index))
            ok = llg_assertion_register_sequence_control(
                clock_of(clocks, index), edge_of(index), condition, NULL, &extra_clocked, control,
                NULL, NULL, NULL, kind_of(index), 1, 0, sync, 100u + index, "a", "l", "s");
        else
            ok = llg_assertion_register_control(
                clock_of(clocks, index), edge_of(index), condition, NULL, predicate_false,
                control, NULL, NULL, NULL, kind_of(index), 1, reject, sync, 100u + index, "a",
                "l", "s");
        CHECK(ok == 1);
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
    sv4_t clock = sv4_zero(1, 0);
    CHECK(llg_assertion_register(&clock, LLG_EV_POSEDGE, NULL, attempt_antecedent,
                                 many_predicate_true, NULL, NULL, NULL, LLG_ASSERTION_ASSERT, 0,
                                 1u, "a", "l", "s") == 1);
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


static void exercise_marks(void) {
    llg_rt_init();
    sv4_t clock = sv4_zero(1, 0);
    for (unsigned index = 0; index < MANY; index++)
        CHECK(llg_assertion_register(&clock, LLG_EV_POSEDGE, NULL, NULL, many_predicate_true, NULL,
                                     NULL, NULL, LLG_ASSERTION_ASSERT, 1, index, "a", "l",
                                     "s") == 1);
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

int main(void) {
    /* A second run after cleanup starts from an empty array again. */
    for (int run = 0; run < 2; run++) exercise();
    check_record_fields();
    exercise_attempts();
    exercise_marks();
    CHECK(value_test_live() == 0);
    puts("assertion hot parts: OK");
    return 0;
}
