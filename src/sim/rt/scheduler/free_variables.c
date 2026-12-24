// A checker instance's free variables are solved at the top of each Observed set
// (17.7.2) by a registered callback, which costs one pointer test when no set is
// registered. A set with assumes solves when one of its assume clocks waits in
// this pass; a set without assumes solves once per time step. During the callback
// `llg_checker_assume_flag` reports which assumes see a clock event or owe a
// `|=>` consequent, and randomize steps draw from the set's own stream. An
// unsuccessful solve returns silently, and the assumptions report any resulting
// failure.

typedef struct llg_free_set {
    struct llg_free_set* next;
    llg_free_solve_fn solve;
    uint64_t* identities;               // owned copy of the assume identities
    llg_concurrent_assertion_t** assumes; // resolved on the first solve
    uint8_t* flags;               // per assume: bit 0 event, bit 1 due
    uint32_t count;
    uint64_t step;                      // g.now + 1 of the last implicit solve
    llg_rng_state_t rng;
} llg_free_set_t;

static int32_t free_assertion_identity_cmp(const void* left, const void* right) {
    const llg_concurrent_assertion_t* a = *(llg_concurrent_assertion_t* const*)left;
    const llg_concurrent_assertion_t* b = *(llg_concurrent_assertion_t* const*)right;
    if (a->identity != b->identity) return a->identity < b->identity ? -1 : 1;
    // The runtime does not require identities to be unique; the address makes
    // the order total, so what the lookup below finds does not depend on how
    // the C library's qsort orders ties.
    uintptr_t x = (uintptr_t)a, y = (uintptr_t)b;
    return x < y ? -1 : x > y;
}

/* Resolve every set's assume identities with one sorted pass over the
 * assertions, so registration stays linear in the design. */
static int32_t free_sets_resolve(void) {
    size_t total = 0;
    for (llg_concurrent_assertion_t* assertion = g.assertions; assertion;
         assertion = assertion->next)
        total++;
    llg_concurrent_assertion_t** sorted = NULL;
    if (total) {
        if (total > SIZE_MAX / sizeof(*sorted))
            llg_fatal_allocation("free variable assumes", total, sizeof(*sorted));
        sorted = (llg_concurrent_assertion_t**)llg_checked_calloc(
            total, sizeof(*sorted), "free variable assumes");
        size_t index = 0;
        for (llg_concurrent_assertion_t* assertion = g.assertions; assertion;
             assertion = assertion->next)
            sorted[index++] = assertion;
        llg_sort(sorted, total, sizeof(*sorted), free_assertion_identity_cmp);
    }
    int32_t ok = 1;
    for (llg_free_set_t* set = g.free_sets; set && ok; set = set->next) {
        for (uint32_t k = 0; k < set->count; ++k) {
            size_t low = 0, high = total;
            llg_concurrent_assertion_t* found = NULL;
            while (low < high) {
                size_t mid = low + (high - low) / 2;
                if (sorted[mid]->identity < set->identities[k]) low = mid + 1;
                else high = mid;
            }
            if (low < total && sorted[low]->identity == set->identities[k] &&
                sorted[low]->hot->kind == LLG_ASSERTION_ASSUME)
                found = sorted[low];
            if (!found) {
                llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "free variable set names unknown assume %llu", (unsigned long long)set->identities[k]);
                llg_last_failure = 1;
                g.finish = 1;
                ok = 0;
                break;
            }
            set->assumes[k] = found;
        }
    }
    free(sorted);
    g.free_sets_resolved = 1;
    return ok;
}

static LLG_OUTLYING int32_t free_set_refused(void) {
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid free variable set registration");
    llg_last_failure = 1;
    g.finish = 1;
    return 0;
}

static LLG_OUTLYING int32_t free_set_table_refused(uint32_t index) {
    (void)index;
    return free_set_refused();
}

/* The next set: `context` is the link the set goes into. */
static LLG_OUTLYING int32_t free_set_row(llg_reg_reader_t* reader, const void* data,
                                         uint32_t index, void* context) {
    const llg_free_set_row_t* row = (const llg_free_set_row_t*)data;
    llg_free_set_t*** tail = (llg_free_set_t***)context;
    (void)index;
    llg_free_solve_fn solve = (llg_free_solve_fn)reg_function(reader, row->solve);
    const uint64_t* assumes = (const uint64_t*)reg_object(reader, row->assumes);
    const char* label = reg_text(reader, row->label);
    if (reader->bad || !solve || (row->count && !assumes)) return free_set_refused();
    llg_free_set_t* set = (llg_free_set_t*)llg_checked_calloc(1, sizeof(*set),
                                                              "free variable set");
    set->solve = solve;
    set->count = row->count;
    if (row->count) {
        set->identities = (uint64_t*)llg_checked_calloc(row->count, sizeof(uint64_t),
                                                        "free variable set");
        memcpy(set->identities, assumes, row->count * sizeof(uint64_t));
        set->assumes = (llg_concurrent_assertion_t**)llg_checked_calloc(
            row->count, sizeof(*set->assumes), "free variable set");
        set->flags = (uint8_t*)llg_checked_calloc(row->count, 1, "free variable set");
    }
    // The set draws like a static process of its checker instance (18.14.1).
    llg_rng_state_t* parent = g.rng_instance_streams && label
        ? &rng_instance_stream(label)->rng
        : &g.rng_root;
    llg_rng_state_child(parent, &set->rng);
    **tail = set;
    *tail = &set->next;
    return 1;
}

/* Registration order is the solving order: each set goes after the last. */
LLG_OUTLYING int32_t llg_checker_register_free_sets(const llg_reg_table_t* tables,
                                                    uint32_t count) {
    if (!g.initialized || g.running || g.config_error) return free_set_refused();
    llg_free_set_t** tail = &g.free_sets;
    while (*tail) tail = &(*tail)->next;
    return reg_tables_register(tables, count, sizeof(llg_free_set_row_t), free_set_row, &tail,
                               free_set_table_refused);
}

int32_t llg_checker_assume_flag(uint32_t assume, int32_t due) {
    const llg_free_set_t* set = g.free_solving;
    if (!set || assume >= set->count) return 0;
    return (set->flags[assume] >> (due ? 1 : 0)) & 1;
}

/* The assume set clock events of `set` in this Observed pass: a leading
 * clock event waits and the assume is enabled and not disabled. `due` also
 * needs a pending attempt of a predicate `|=>` assume, whose consequent this
 * event evaluates. */
static int32_t free_set_events(llg_free_set_t* set) {
    int32_t any = 0;
    for (uint32_t k = 0; k < set->count; ++k) {
        llg_concurrent_assertion_t* assume = set->assumes[k];
        int32_t event = assertion_root_event_pending(assume) && assertion_clock_live(assume->hot) &&
                    !(assume->hot->disable && sv4_to_bool(*assume->hot->disable));
        int32_t due = event && !assume->property && !assume->consequent_sequence &&
                  !assume->overlapped && assume->attempts != NULL;
        set->flags[k] = (uint8_t)(event | (due << 1));
        any |= event;
    }
    return any;
}

static void solve_free_variables(void) {
    if (!g.free_sets_resolved && !free_sets_resolve()) return;
    for (llg_free_set_t* set = g.free_sets; set && !g.finish; set = set->next) {
        if (set->count) {
            if (!free_set_events(set)) continue;
        } else {
            // "Implicitly clocked active variables may be updated with
            // unconstrained random values at every time step. Once updated,
            // the variables stay constant until the end of the time step."
            if (set->step == g.now + 1) continue;
            set->step = g.now + 1;
        }
        g.free_solving = set;
        g.free_rng = &set->rng;
        set->solve(NULL);
        g.free_solving = NULL;
        g.free_rng = NULL;
    }
}

static void free_sets_release(void) {
    while (g.free_sets) {
        llg_free_set_t* set = g.free_sets;
        g.free_sets = set->next;
        free(set->identities);
        free(set->assumes);
        free(set->flags);
        free(set);
    }
    g.free_sets_resolved = 0;
    g.free_solving = NULL;
    g.free_rng = NULL;
}
