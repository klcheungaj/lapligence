
// ── Signal writes and waiter scanning ─────────────────────────────────────────




static LLG_OUTLYING void force_dependency_changed(sv4_t* sig, double* real, int32_t is_real);
static void sig_write(sv4_t* target, sv4_t value);
static void sig_write_now(sv4_t* target, sv4_t value);
static int32_t marker_flip(sv4_t* marker, int32_t rowless);
// Passed as the row of a publication whose caller has just found that its
// storage has no row: the publication skips its own lookup. Never read.
static llg_wait_source_t wait_source_absent;
struct llg_fixed_block;
static struct llg_fixed_block* fixed_array_block(const sv4_t* target);
// Marked fixed arrays and dense sampled images (fixed_arrays.c); the packed
// publication tests the count itself (sig_publish).
static size_t fixed_marked_arrays;
static struct llg_fixed_block* fixed_marked_written(const sv4_t* target);
static void fixed_dense_written(const void* target);
static sv4_t* fixed_block_contents(const struct llg_fixed_block* block);
static void fixed_block_sampled_changed(struct llg_fixed_block* block,
                                        sv4_t* target, sv4_t old);
static int32_t fixed_array_contents_waited(const sv4_t* target);
static sv4_t* fixed_array_contents_marker(const sv4_t* target);
static void change_forget(const void* key);
static void change_forget_history(llg_clocking_edge_t* edge);
static llg_change_t* change_find_unrowed(const void* target);
// Set while a check settles deferred changes (change_flush).
static int32_t change_settling;

// The bits a publication may have changed. A selected dependency of the
// published storage outside them keeps its snapshot without a comparison
// (publish_deps_wake). `before` and `after`, when set, are the complete
// values it is found from when needed (publish_span_ready); else `low` to
// `high` hold it, `low` above `high` when no bit changed.
typedef struct {
    const sv4_t* before;
    const sv4_t* after;
    uint32_t low;
    uint32_t high;
    // The publication reached a selected dependency before the span.
    int32_t reached;
} publish_span_t;

// Set by the first store that does not publish (llg_store_unpublished,
// VPI vpiPropagateOff, A20-D7): from then on a selected snapshot can lag
// its storage by bits a later publication does not change, so the
// comparison, not the span, decides every selected dependency for the rest
// of the run.
static int32_t publish_spans_off;

static publish_span_t publish_span_whole(void) {
    publish_span_t span = {.before = NULL, .after = NULL, .low = 0u, .high = UINT32_MAX};
    return span;
}

static publish_span_t publish_span_between(const sv4_t* before, const sv4_t* after) {
    publish_span_t span = {.before = before, .after = after, .low = 0u, .high = UINT32_MAX};
    return span;
}

static LLG_NOINLINE int32_t publish_deps_wake(llg_wait_expression_payload_t* payload,
                                          sv4_t* target, publish_span_t* span);

enum { LLG_DEPENDENCY_INITIAL_BUCKETS = 64u };

static size_t dependency_bucket(const void* target) {
    uint64_t hash = (uint64_t)(uintptr_t)target;
    hash ^= hash >> 30;
    hash *= UINT64_C(0xbf58476d1ce4e5b9);
    hash ^= hash >> 27;
    hash *= UINT64_C(0x94d049bb133111eb);
    hash ^= hash >> 31;
    return (size_t)hash & (llg_dependency_bucket_count - 1);
}

static const void* dependency_key(const llg_dependency_binding_t* binding) {
    return binding->key;
}

static llg_dependency_binding_t* dependency_bucket_head(const void* target) {
    return llg_dependency_bucket_count
        ? llg_dependency_buckets[dependency_bucket(target)] : NULL;
}

// Whether `key` has a binding of `kind`. A bucket also holds the bindings
// of other keys whose addresses hash to it. Inlined: the common write's
// bucket is empty, and it tests that with one load instead of a call.
LLG_CO_INLINE int32_t dependency_bound(const void* key, uint8_t kind) {
    for (const llg_dependency_binding_t* binding = dependency_bucket_head(key); binding;
         binding = binding->bucket_next) {
        if (binding->key == key && binding->kind == kind) return 1;
    }
    return 0;
}

/* Keep the load factor at most one; growth rehashes from the owning list. */
static void dependency_index_reserve(void) {
    if (llg_dependency_binding_count < llg_dependency_bucket_count) return;
    size_t count = llg_dependency_bucket_count
        ? llg_dependency_bucket_count : LLG_DEPENDENCY_INITIAL_BUCKETS;
    while (count <= llg_dependency_binding_count) {
        if (count > SIZE_MAX / 2)
            llg_fatal_allocation("dependency binding index", count, 2);
        count *= 2;
    }
    llg_dependency_binding_t** buckets = (llg_dependency_binding_t**)llg_checked_calloc(
        count, sizeof(*buckets), "dependency binding index");
    free(llg_dependency_buckets);
    llg_dependency_buckets = buckets;
    llg_dependency_bucket_count = count;
    for (llg_dependency_binding_t* binding = llg_dependency_bindings;
         binding; binding = binding->next) {
        size_t bucket = dependency_bucket(dependency_key(binding));
        binding->bucket_next = buckets[bucket];
        buckets[bucket] = binding;
    }
}

// Advances with every new binding, so a change record can cache whether its
// storage has bound markers (change_bound).
static uint64_t dependency_bind_epoch;

static void dependency_bind(const void* key, uint8_t kind, sv4_t* dependency,
                            const char* what) {
    for (llg_dependency_binding_t* binding = dependency_bucket_head(key);
         binding; binding = binding->bucket_next) {
        if (binding->key == key && binding->kind == kind &&
            binding->dependency == dependency) return;
    }
    dependency_index_reserve();
    llg_dependency_binding_t* binding = (llg_dependency_binding_t*)llg_checked_malloc(
        1, sizeof(*binding), what);
    binding->key = key;
    binding->kind = kind;
    binding->dependency = dependency;
    binding->next = llg_dependency_bindings;
    llg_dependency_bindings = binding;
    size_t bucket = dependency_bucket(key);
    binding->bucket_next = llg_dependency_buckets[bucket];
    llg_dependency_buckets[bucket] = binding;
    ++llg_dependency_binding_count;
    ++dependency_bind_epoch;
}

void llg_dependency_bind(sv4_t* target, sv4_t* dependency) {
    if (!target || !dependency) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid dependency binding");
        abort();
    }
    dependency_bind(target, LLG_DEPENDENCY_BINDING_PACKED, dependency, "dependency binding");
}

void llg_dependency_bind_real(double* target, sv4_t* dependency) {
    if (!target || !dependency) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid real dependency binding");
        abort();
    }
    dependency_bind(target, LLG_DEPENDENCY_BINDING_REAL, dependency, "real dependency binding");
}

/* Destroy hook of a change marker owned by a frame object slot. */
void llg_dependency_marker_destroy(void* object) {
    sv4_t* marker = (sv4_t*)object;
    if (!marker) return;
    llg_clocking_forget_signal(marker);
    sv4_destroy(marker);
}

sv4_t* llg_dependency_or_never(sv4_t* dependency) {
    static sv4_t never = SV4_EMPTY;
    return dependency ? dependency : &never;
}

void llg_dependency_changed(sv4_t* dependency) {
    if (!dependency || marker_flip(dependency, 0)) return;
    uint64_t bit = llg_sv4_word(*dependency, 0, LLG_SV4_BITS) & 1u;
    /* A reference marker keeps its width: the value already stored through
     * the reference reaches its element before readers wake. */
    int32_t reference = llg_sv4_width(*dependency) == LLG_NATIVE_REF_MARKER_WIDTH;
    if (LLG_CO_UNLIKELY(reference)) llg_native_ref_stored(dependency);
    /* Native strings and containers publish through this marker. A subscriber
     * may terminate the writer without returning through this function. */
    llg_value_scope_t* scope = llg_value_scope_begin(1);
    sv4_t* value = llg_value_scope_values(scope);
    value[0] = reference ? sv4_from_u64(2u | (bit ^ 1u),
                                        LLG_NATIVE_REF_MARKER_WIDTH, 0)
                         : sv4_from_u64(bit ^ 1u, 1, 0);
    sig_write_now(dependency, value[0]);
    llg_value_scope_end(scope);
}

void llg_dependency_notify(sv4_t* contents, sv4_t* shape, int32_t change) {
    if (change & 1)
        llg_dependency_changed(contents);
    if (change & 2)
        llg_dependency_changed(shape);
}

// Always inlined into clocking_edge_note, which every publication of a
// signal with clocking history runs: left to GCC's unit-growth limits, the
// out-of-line call there cost the clocking-block row about 5%.
LLG_CO_INLINE int32_t ev_matches_inline(sv4_t old, sv4_t new, int32_t kind) {
    if (kind == LLG_EV_ANY) return !sv4_same(old, new);
    // Edge controls use only the LSB. Read without allocating one-bit values.
    uint32_t a = llg_sv4_state(old, 0);
    uint32_t b = llg_sv4_state(new, 0);
    if (a == 3) a = 2;
    if (b == 3) b = 2;
    return kind == LLG_EV_POSEDGE ? (a == 0 && b != 0) || (a == 2 && b == 1)
                                  : (a == 1 && b != 1) || (a == 2 && b == 0);
}

static int32_t ev_matches(sv4_t old, sv4_t new, int32_t kind) {
    return ev_matches_inline(old, new, kind);
}

static int32_t ev_inline_matches(llg_wait_t* wait, sv4_t value, int32_t kind) {
    if (kind == LLG_EV_ANY) return !wait_inline_same(wait, value);
    const llg_wait_inline_payload_t* single = &wait->payload.single;
    uint32_t a = !single->width || (single->words[0].bval & 1u)
        ? 2u : (uint32_t)(single->words[0].aval & 1u);
    uint32_t b = llg_sv4_state(value, 0);
    if (b == 3) b = 2;
    return kind == LLG_EV_POSEDGE ? (a == 0 && b != 0) || (a == 2 && b == 1)
                                  : (a == 1 && b != 1) || (a == 2 && b == 0);
}

// Signal publication calls this only after establishing that some bit changed.
// Directional controls still inspect the packed value's LSB.
static int32_t ev_matches_changed(sv4_t old, sv4_t new, int32_t kind) {
    return kind == LLG_EV_ANY || ev_matches(old, new, kind);
}

/* Publication precedes callbacks and wait registration. Clocking drives and
 * ##0 may first query a descriptor AFTER its edge, so a descriptor they name
 * is registered before any process runs (llg_rt_clocking_history_signal) and
 * recorded without a current subscriber. Only registered descriptors are
 * recorded: those occurrence readers name, and the sequence, sampled-value
 * and assertion clocks that register themselves. Ordinary waits use
 * snapshots, sampled inputs use sampling.c, and named-event .triggered uses
 * event objects; none of those reads this table. Entries persist until their
 * owner forgets them; occurrence flags are stamped with their time step, so
 * they expire without a pass at time advance. Registered sequence clocks keep
 * cumulative directional ticks because same-clock delays subtract ticks
 * across slots. Scoped descriptors are forgotten at final owner release (not
 * lexical exit: an NBA may still retain them). External owners must forget
 * before freeing or reusing a descriptor. Equality is exact pointer identity,
 * never payload or ordering of unrelated pointers. The list owns entries; the
 * index borrows them.
 */
enum {
    CLOCKING_ANY = 1u,
    CLOCKING_POSEDGE = 2u,
    CLOCKING_NEGEDGE = 4u,
    CLOCKING_INDEX_INITIAL_CAPACITY = 16u
};

/* A private object supplies a portable tombstone without a fabricated pointer. */
static llg_clocking_edge_t clocking_deleted_entry;

static size_t clocking_edge_hash(const void* signal) {
    return address_hash(signal);
}

/* The lowest and highest address ever registered while the table held an
 * entry. A released descriptor outside them (the cells of a scope lie far
 * from the model's signals) was never registered: forgetting it is one
 * comparison instead of a probe. */
static uintptr_t clocking_low = UINTPTR_MAX;
static uintptr_t clocking_high;
static uintptr_t clocking_extent;

static void clocking_bounds_reset(void) {
    clocking_low = UINTPTR_MAX;
    clocking_high = 0;
    clocking_extent = 0;
}

static void clocking_bounds_admit(const sv4_t* signal) {
    uintptr_t address = (uintptr_t)signal;
    if (address < clocking_low) clocking_low = address;
    if (address > clocking_high) clocking_high = address;
    clocking_extent = clocking_high - clocking_low + 1;
}

static void clocking_index_rebuild(size_t capacity) {
    llg_clocking_edge_t** index = (llg_clocking_edge_t**)llg_checked_calloc(
        capacity, sizeof(*index), "clocking history index");
    for (llg_clocking_edge_t* edge = g.clocking_edges; edge; edge = edge->next) {
        size_t slot = clocking_edge_hash(edge->signal) & (capacity - 1);
        while (index[slot]) slot = (slot + 1) & (capacity - 1);
        index[slot] = edge;
    }
    free(g.clocking_index);
    g.clocking_index = index;
    g.clocking_capacity = capacity;
    g.clocking_used = g.clocking_count;
}

static size_t clocking_edge_slot(sv4_t* signal) {
    size_t slot = clocking_edge_hash(signal) & (g.clocking_capacity - 1);
    while (g.clocking_index[slot]) {
        llg_clocking_edge_t* edge = g.clocking_index[slot];
        if (edge != &clocking_deleted_entry && edge->signal == signal) break;
        slot = (slot + 1) & (g.clocking_capacity - 1);
    }
    return slot;
}

static llg_clocking_edge_t* find_clocking_edge(sv4_t* signal) {
    if (!g.clocking_count || !signal) return NULL;
    return g.clocking_index[clocking_edge_slot(signal)];
}

static llg_clocking_edge_t* clocking_edge_get(sv4_t* signal) {
    llg_clocking_edge_t* edge = find_clocking_edge(signal);
    if (edge) return edge;
    size_t capacity = g.clocking_capacity ? g.clocking_capacity
                                         : CLOCKING_INDEX_INITIAL_CAPACITY;
    if (g.clocking_count >= capacity - capacity / 4) {
        if (capacity > SIZE_MAX / 2)
            llg_fatal_allocation("clocking history index", capacity, 2);
        capacity *= 2;
    }
    /* Rehash tombstones before occupied slots can make a probe unbounded. */
    if (capacity != g.clocking_capacity ||
        g.clocking_used >= capacity - capacity / 4)
        clocking_index_rebuild(capacity);
    size_t slot = clocking_edge_hash(signal) & (capacity - 1);
    while (g.clocking_index[slot] &&
           g.clocking_index[slot] != &clocking_deleted_entry)
        slot = (slot + 1) & (capacity - 1);
    if (!g.clocking_index[slot]) ++g.clocking_used;
    edge = (llg_clocking_edge_t*)llg_checked_calloc(
        1, sizeof(*edge), "clocking event history");
    edge->signal = signal;
    edge->next = g.clocking_edges;
    if (edge->next) edge->next->prev = edge;
    g.clocking_edges = edge;
    g.clocking_index[slot] = edge;
    ++g.clocking_count;
    clocking_bounds_admit(signal);
    return edge;
}

void llg_clocking_forget_signal(sv4_t* signal) {
    if (LLG_CO_UNLIKELY((g.change_rows | g.change_unrowed) != 0)) change_forget(signal);
    if (!g.clocking_count || !signal) return;
    if ((uintptr_t)signal - clocking_low >= clocking_extent) return;
    size_t slot = clocking_edge_slot(signal);
    llg_clocking_edge_t* edge = g.clocking_index[slot];
    if (!edge) return;
    if (LLG_CO_UNLIKELY(edge->change != NULL)) change_forget_history(edge);
    if (edge->prev) edge->prev->next = edge->next;
    else g.clocking_edges = edge->next;
    if (edge->next) edge->next->prev = edge->prev;
    g.clocking_index[slot] = &clocking_deleted_entry;
    if (!--g.clocking_count) clocking_bounds_reset();
    free(edge);
}

// Only designs with native records or fixed arrays release such leaves, so
// the hook stays out of the laid-out code (LLG_OUTLYING, LLG_COLD) and calls
// the packed path for a real leaf as well: neither lookup reads the storage.
LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_value_leaf_forget(void* leaf) {
    llg_clocking_forget_signal((sv4_t*)leaf);
}

// Every entry is registered and outlives the time step; only the index is
// compacted here, after forgotten scoped descriptors left tombstones.
static void clocking_advance_time(void) {
    if (!g.clocking_count) {
        free(g.clocking_index);
        g.clocking_index = NULL;
        g.clocking_capacity = 0;
        g.clocking_used = 0;
    } else {
        size_t capacity = CLOCKING_INDEX_INITIAL_CAPACITY;
        while (g.clocking_count > capacity - capacity / 4) capacity *= 2;
        /* Bound retained index storage to the surviving registrations. */
        if (capacity != g.clocking_capacity || g.clocking_used != g.clocking_count)
            clocking_index_rebuild(capacity);
    }
}

void llg_rt_clocking_history_signal(sv4_t* signal) {
    if (signal) (void)clocking_edge_get(signal);
}

/* A publication of unregistered storage is one empty-table test or one
 * index probe. */
static void clocking_edge_note(llg_clocking_edge_t* edge, sv4_t old, sv4_t value) {
    if (edge->time != g.now) edge->occurred = 0;
    edge->time = g.now;
    edge->occurred |= CLOCKING_ANY;
    if (ev_matches_inline(old, value, LLG_EV_POSEDGE)) {
        edge->occurred |= CLOCKING_POSEDGE;
        if (edge->keep_ticks && edge->posedge_count != UINT64_MAX)
            edge->posedge_count++;
    }
    if (ev_matches_inline(old, value, LLG_EV_NEGEDGE)) {
        edge->occurred |= CLOCKING_NEGEDGE;
        if (edge->keep_ticks && edge->negedge_count != UINT64_MAX)
            edge->negedge_count++;
    }
}

static void clocking_record_edge(sv4_t* signal, sv4_t old, sv4_t value) {
    llg_clocking_edge_t* edge = find_clocking_edge(signal);
    if (edge) clocking_edge_note(edge, old, value);
}

static uint64_t assertion_clock_tick(sv4_t* signal, int32_t edge_kind) {
    llg_clocking_edge_t* edge = find_clocking_edge(signal);
    if (!edge) return 0;
    return edge_kind == LLG_EV_POSEDGE ? edge->posedge_count
                                       : edge->negedge_count;
}

static int32_t clocking_event_current(const llg_wait_src_t* srcs, int32_t n) {
    if (!srcs || n <= 0) return 0;
    for (int32_t i = 0; i < n; i++) {
        if (srcs[i].sig) {
            // A change this turn has not published yet (T1-D11) is the
            // clocking event of this time step: its check follows in the
            // same slot, so a drive or cycle wait issued now treats it as
            // occurred instead of slipping to the next one.
            llg_clocking_edge_t* edge = find_clocking_edge(srcs[i].sig);
            if (LLG_CO_UNLIKELY(g.change_count)) {
                llg_wait_source_t* source = wait_source_find(srcs[i].sig);
                llg_change_t* change = source && source->change ? source->change
                                     : edge && edge->change ? edge->change
                                     : change_find_unrowed(srcs[i].sig);
                if (change && (change->kind == LLG_CHANGE_PACKED ||
                               change->kind == LLG_CHANGE_ROWLESS) &&
                    ev_matches(change->before, *srcs[i].sig, srcs[i].kind))
                    return 1;
            }
            if (!edge) continue;
            uint32_t occurred = srcs[i].kind == LLG_EV_POSEDGE
                                    ? CLOCKING_POSEDGE
                                    : srcs[i].kind == LLG_EV_NEGEDGE
                                          ? CLOCKING_NEGEDGE : CLOCKING_ANY;
            if (edge->time == g.now && (edge->occurred & occurred)) return 1;
        } else if (srcs[i].ev && llg_event_triggered(srcs[i].ev)) {
            return 1;
        }
    }
    return 0;
}

static void clocking_drive_sources_acquire(const llg_clocking_drive_t* drive) {
    for (int32_t i = 0; i < drive->n_specs; i++) {
        sv4_t* sig = drive->specs[i].sig;
        if (!sig) {
            g.clocking_drive_event_refs++;
            continue;
        }
        size_t at = 0;
        while (at < g.clocking_drive_source_count &&
               g.clocking_drive_sources[at].sig != sig)
            at++;
        if (at == g.clocking_drive_source_count) {
            if (at == g.clocking_drive_source_capacity) {
                size_t capacity = at ? at * 2 : 4;
                llg_clocking_drive_source_t* grown =
                    (llg_clocking_drive_source_t*)llg_checked_malloc(
                        capacity, sizeof(*grown), "clocking drive sources");
                if (at) memcpy(grown, g.clocking_drive_sources, at * sizeof(*grown));
                free(g.clocking_drive_sources);
                g.clocking_drive_sources = grown;
                g.clocking_drive_source_capacity = capacity;
            }
            g.clocking_drive_sources[at].sig = sig;
            g.clocking_drive_sources[at].refs = 0;
            g.clocking_drive_source_count++;
        }
        g.clocking_drive_sources[at].refs++;
    }
}

static void clocking_drive_sources_release(const llg_clocking_drive_t* drive) {
    for (int32_t i = 0; i < drive->n_specs; i++) {
        sv4_t* sig = drive->specs[i].sig;
        if (!sig) {
            if (g.clocking_drive_event_refs) g.clocking_drive_event_refs--;
            continue;
        }
        for (size_t at = 0; at < g.clocking_drive_source_count; at++) {
            if (g.clocking_drive_sources[at].sig != sig) continue;
            if (--g.clocking_drive_sources[at].refs == 0)
                g.clocking_drive_sources[at] =
                    g.clocking_drive_sources[--g.clocking_drive_source_count];
            break;
        }
    }
}

static int32_t clocking_drive_source_pending(const sv4_t* sig) {
    for (size_t at = 0; at < g.clocking_drive_source_count; at++)
        if (g.clocking_drive_sources[at].sig == sig) return 1;
    return 0;
}

static void free_clocking_drive(llg_clocking_drive_t* drive) {
    if (!drive) return;
    sv4_destroy(&drive->value);
    sv4_destroy(&drive->mask);
    value_scope_release(drive->target_scope);
    free(drive->specs);
    free(drive);
}

static void clocking_drive_enqueue(const llg_clocking_drive_t* drive) {
    llg_nba_t* n = new_clocking_nba(drive->ticks);
    if (!n) return;
    if (drive->is_real) {
        n->kind = LLG_NBA_KIND_REAL;
        n->real_target = drive->real_target;
        n->real_value = drive->real_value;
        enqueue_nba(n);
        return;
    }
    n->target = drive->target;
    n->target_scope = value_scope_retain_target(drive->target);
    n->net_target = drive->net_target;
    n->net_slot = drive->net_slot;
    sv4_copy(&n->value, &drive->value);
    if (drive->has_mask) {
        n->mask = (sv4_t*)llg_checked_malloc(1, sizeof(sv4_t), "clocking drive mask");
        *n->mask = sv4_clone(&drive->mask);
        n->has_mask = 1;
    }
    n->range_offset = drive->range_offset;
    n->range_width = drive->range_width;
    n->has_range = (uint8_t)drive->has_range;
    enqueue_nba(n);
}

static int32_t clocking_drive_source_matches_signal(
    const llg_clocking_drive_t* drive, sv4_t* signal, sv4_t old, sv4_t value) {
    for (int32_t i = 0; i < drive->n_specs; i++) {
        const llg_wait_src_t* source = &drive->specs[i];
        if (source->sig == signal &&
            ev_matches_changed(old, value, source->kind)) return 1;
    }
    return 0;
}

static int32_t clocking_drive_source_matches_event(
    const llg_clocking_drive_t* drive, llg_event_object_t* event) {
    for (int32_t i = 0; i < drive->n_specs; i++) {
        const llg_wait_src_t* source = &drive->specs[i];
        if (source->ev && source->ev->object == event) return 1;
    }
    return 0;
}

static void clocking_drive_signal_match(sv4_t* signal, sv4_t old, sv4_t value) {
    if (!g.clocking_drives || !clocking_drive_source_pending(signal)) return;
    int32_t removed = 0;
    llg_clocking_drive_t** slot = &g.clocking_drives;
    while (*slot) {
        llg_clocking_drive_t* drive = *slot;
        if (!clocking_drive_source_matches_signal(drive, signal, old, value)) {
            slot = &drive->next;
            continue;
        }
        if (--drive->events) {
            slot = &drive->next;
            continue;
        }
        *slot = drive->next;
        drive->next = NULL;
        clocking_drive_enqueue(drive);
        clocking_drive_sources_release(drive);
        free_clocking_drive(drive);
        removed = 1;
    }
    if (!removed) return;
    g.clocking_drives_tail = g.clocking_drives;
    while (g.clocking_drives_tail && g.clocking_drives_tail->next)
        g.clocking_drives_tail = g.clocking_drives_tail->next;
}

static void clocking_drive_event_match(llg_event_object_t* event) {
    if (!g.clocking_drive_event_refs) return;
    int32_t removed = 0;
    llg_clocking_drive_t** slot = &g.clocking_drives;
    while (*slot) {
        llg_clocking_drive_t* drive = *slot;
        if (!clocking_drive_source_matches_event(drive, event)) {
            slot = &drive->next;
            continue;
        }
        if (--drive->events) {
            slot = &drive->next;
            continue;
        }
        *slot = drive->next;
        drive->next = NULL;
        clocking_drive_enqueue(drive);
        clocking_drive_sources_release(drive);
        free_clocking_drive(drive);
        removed = 1;
    }
    if (!removed) return;
    g.clocking_drives_tail = g.clocking_drives;
    while (g.clocking_drives_tail && g.clocking_drives_tail->next)
        g.clocking_drives_tail = g.clocking_drives_tail->next;
}

static int32_t real_same(double old, double new) {
    uint64_t old_bits;
    uint64_t new_bits;
    memcpy(&old_bits, &old, sizeof(old_bits));
    memcpy(&new_bits, &new, sizeof(new_bits));
    return old_bits == new_bits;
}

static int32_t real_ev_matches(double old, double new, int32_t kind) {
    // Edge descriptors are rejected by lowering for real values. Keep the
    // runtime defensive: real event controls are any-change only.
    return kind == LLG_EV_ANY && !real_same(old, new);
}

static int32_t dependency_matches(const llg_wait_dependency_t* dependency,
                              sv4_t* sig, double* real) {
    return (dependency->sig && dependency->sig == sig) ||
           (dependency->real && dependency->real == real);
}

static int32_t expression_dependency_changed(const llg_expr_event_spec_t* spec,
                                          sv4_t* sig, double* real) {
    if ((spec->sig && spec->sig == sig) ||
        (spec->real_sig && spec->real_sig == real))
        return 1;
    if (spec->n_dependencies > 0) {
        for (int32_t i = 0; i < spec->n_dependencies; i++) {
            if (dependency_matches(&spec->dependencies[i], sig, real)) return 1;
        }
    } else {
        for (int32_t i = 0; i < spec->n_reads; i++) {
            if (spec->reads[i] == sig) return 1;
        }
    }
    return 0;
}

static int32_t expression_gate(const llg_wait_t* wait, int32_t index) {
    const llg_wait_expression_payload_t* payload = &wait->payload.expression;
    if (change_settling && payload->gate_open && payload->expressions[index].condition &&
        (wait->proc->wait_gate & LLG_WAIT_GATE_ARMED))
        return payload->gate_open[index];
    return expression_qualifies(&payload->expressions[index]);
}

static int32_t expression_update(llg_wait_t* wait, int32_t index, sv4_t* sig,
                             double* real) {
    llg_wait_expression_payload_t* payload = &wait->payload.expression;
    llg_expr_event_spec_t* spec = &payload->expressions[index];
    if (spec->event || !expression_dependency_changed(spec, sig, real)) return 0;
    if (spec->real || spec->real_eval || spec->real_sig) {
        double value;
        if (spec->real_eval) {
            spec->real_eval(&value, spec->eval_context);
            if (evaluator_exiting()) return 0;
        }
        else if (spec->real_sig) value = *spec->real_sig;
        else return 0;
        int32_t matched = real_ev_matches(payload->real_last[index], value, spec->kind);
        payload->real_last[index] = value;
        return matched && expression_gate(wait, index);
    }
    if (!spec->eval && !spec->sig) return 0;
    llg_value_scope_t* scope = llg_value_scope_begin(1);
    sv4_t* value = llg_value_scope_values(scope);
    if (spec->eval) {
        spec->eval(value, spec->eval_context);
        if (evaluator_exiting()) {
            llg_value_scope_end(scope);
            return 0;
        }
    }
    else sv4_copy(value, spec->sig);
    int32_t matched = ev_matches(payload->last[index], *value, spec->kind);
    sv4_move(&payload->last[index], value);
    llg_value_scope_end(scope);
    return matched && expression_gate(wait, index);
}

// A gate-at-write wait latches its qualifier at each write after which the
// expression has its event against the value last seen (AA-D6); the check
// then uses the latch of the last such write.
static void expression_gate_latch(llg_wait_t* wait, int32_t index, sv4_t* sig,
                                  double* real) {
    llg_wait_expression_payload_t* payload = &wait->payload.expression;
    llg_expr_event_spec_t* spec = &payload->expressions[index];
    if (!payload->gate_open || !spec->condition || spec->event ||
        !expression_dependency_changed(spec, sig, real))
        return;
    int32_t matched;
    if (spec->real || spec->real_eval || spec->real_sig) {
        double value;
        if (spec->real_eval) {
            spec->real_eval(&value, spec->eval_context);
            if (evaluator_exiting()) return;
        } else if (spec->real_sig) value = *spec->real_sig;
        else return;
        matched = real_ev_matches(payload->real_last[index], value, spec->kind);
    } else {
        if (!spec->eval && !spec->sig) return;
        llg_value_scope_t* scope = llg_value_scope_begin(1);
        sv4_t* value = llg_value_scope_values(scope);
        if (spec->eval) {
            spec->eval(value, spec->eval_context);
            if (evaluator_exiting()) {
                llg_value_scope_end(scope);
                return;
            }
        } else sv4_copy(value, spec->sig);
        matched = ev_matches(payload->last[index], *value, spec->kind);
        llg_value_scope_end(scope);
    }
    if (matched) payload->gate_open[index] = (uint8_t)(expression_qualifies(spec) != 0);
}

static int32_t deferred_expression_update(llg_deferred_trigger_t* trigger,
                                      int32_t index, sv4_t* sig, double* real) {
    llg_expr_event_spec_t* spec = &trigger->specs[index];
    if (spec->event || !expression_dependency_changed(spec, sig, real)) return 0;
    if (spec->real || spec->real_eval || spec->real_sig) {
        double value;
        if (spec->real_eval) {
            spec->real_eval(&value, spec->eval_context);
            if (evaluator_exiting()) return 0;
        }
        else if (spec->real_sig) value = *spec->real_sig;
        else return 0;
        int32_t matched = real_ev_matches(trigger->real_last[index], value, spec->kind);
        trigger->real_last[index] = value;
        return matched && expression_qualifies(spec);
    }
    if (!spec->eval && !spec->sig) return 0;
    llg_value_scope_t* scope = llg_value_scope_begin(1);
    sv4_t* value = llg_value_scope_values(scope);
    if (spec->eval) {
        spec->eval(value, spec->eval_context);
        if (evaluator_exiting()) {
            llg_value_scope_end(scope);
            return 0;
        }
    }
    else sv4_copy(value, spec->sig);
    int32_t matched = ev_matches(trigger->last[index], *value, spec->kind);
    sv4_move(&trigger->last[index], value);
    llg_value_scope_end(scope);
    return matched && expression_qualifies(spec);
}

static void invoke_deferred_action(llg_event_assignment_fn action,
                                   llg_frame_t* frame) {
    if (!action) {
        if (frame) llg_frame_release(frame);
        return;
    }
    int32_t was_in_deferred_action = g.in_deferred_action;
    g.in_deferred_action = 1;
    action(frame);
    g.in_deferred_action = was_in_deferred_action;
    if (frame) llg_frame_release(frame);
}

static void deferred_trigger_fire(llg_deferred_trigger_t* trigger) {
    if (trigger->action) {
        llg_frame_t* frame = trigger->action_frame;
        trigger->action_frame = NULL;
        invoke_deferred_action(trigger->action, frame);
    } else {
        llg_nba_t* n = nba_event_queue(trigger->target, 0);
        if (n && trigger->bound) {
            bound_update_queued(trigger->bound, n);
            return;
        }
    }
    if (trigger->bound) bound_update_end(trigger->bound);
}

static void deferred_trigger_unlink(llg_deferred_trigger_t* trigger) {
    if (trigger->prev) trigger->prev->next = trigger->next;
    else g.deferred_triggers = trigger->next;
    if (trigger->next) trigger->next->prev = trigger->prev;
    else g.deferred_trigger_tail = trigger->prev;
}

// One occurrence of `trigger`'s control.
static void deferred_trigger_matched(llg_deferred_trigger_t* trigger) {
    if (trigger->remaining > 1) {
        trigger->remaining--;
        return;
    }
    deferred_trigger_unlink(trigger);
    deferred_trigger_fire(trigger);
    free_deferred_trigger(trigger);
}

static void deferred_trigger_occurrence(void* data) {
    llg_deferred_trigger_t* trigger = (llg_deferred_trigger_t*)data;
    trigger->occurred = 0;
    deferred_trigger_matched(trigger);
}

// A named event of `trigger`'s control. An assignment takes it as a process
// that waits for it does, after the turn that triggers it.
static void deferred_trigger_event_matched(llg_deferred_trigger_t* trigger) {
    if (!trigger->action) {
        deferred_trigger_matched(trigger);
        return;
    }
    llg_region_t region = trigger->region;
    if (g.current_region == LLG_REGION_INACTIVE && region == LLG_REGION_ACTIVE)
        region = LLG_REGION_INACTIVE;
    if (g.current_region == LLG_REGION_RE_INACTIVE && region == LLG_REGION_REACTIVE)
        region = LLG_REGION_RE_INACTIVE;
    trigger->occurred = 1;
    add_region_callback(region, deferred_trigger_occurrence, trigger, 0,
                        &trigger->occurrence);
}

static void deferred_trigger_source_change(sv4_t* sig, double* real) {
    llg_deferred_trigger_t* next;
    for (llg_deferred_trigger_t* trigger = g.deferred_triggers; trigger; trigger = next) {
        int32_t matched = 0;
        for (int32_t i = 0; i < trigger->n; i++) {
            if (deferred_expression_update(trigger, i, sig, real)) {
                matched = 1;
                break;
            }
        }
        next = trigger->next;
        if (matched && !trigger->occurred) deferred_trigger_matched(trigger);
    }
}

static void deferred_trigger_event(llg_event_object_t* ev) {
    if (!ev) return;
    llg_deferred_trigger_t* next;
    for (llg_deferred_trigger_t* trigger = g.deferred_triggers; trigger; trigger = next) {
        int32_t matched = 0;
        next = trigger->next;
        if (trigger->occurred) continue;
        for (int32_t i = 0; i < trigger->n; i++) {
            llg_expr_event_spec_t* spec = &trigger->specs[i];
            if (spec->event_object == ev && expression_qualifies(spec)) {
                matched = 1;
                break;
            }
        }
        if (matched) deferred_trigger_event_matched(trigger);
    }
}

// A publication of `target` seen by an ordered dependency wait, armed or
// between wakes: like W_DEPS, a whole dependency changes on every
// publication and a selected one only when its bits changed. Each changed
// dependency is logged with its offset; returns whether any changed.
static int32_t wait_change_log_packed(llg_wait_change_log_t* log, sv4_t* target) {
    llg_wait_retained_t* retained = log->sink.proc->retained_wait;
    int32_t changed = 0;
    for (int32_t i = 0; i < retained->n; i++) {
        const llg_wait_dependency_t* dependency = &retained->dependencies[i];
        if (dependency->sig != target) continue;
        if (!dependency->width) {
            wait_change_note(log, target, LLG_WAIT_CHANGE_WHOLE);
            changed = 1;
            continue;
        }
        sv4_t selected = sv4_part_select(
            dependency->value ? *dependency->value : *target,
            (int64_t)dependency->lsb + dependency->width - 1, dependency->lsb);
        if (!sv4_same(retained->last[i], selected)) {
            wait_change_note(log, target, dependency->lsb);
            changed = 1;
        }
        sv4_move(&retained->last[i], &selected);
    }
    return changed;
}

// ── Checks (T1-D11) ──────────────────────────────────────────────────────────
//
// A process turn or an NBA region stores each write at once and runs the
// per-write consumers, but what depends on the change itself waits for a
// check: the first write of a row opens a record (llg_change_t) holding the
// value before it, and the check compares that value with the current one.
// Equal values publish nothing, so only the first and the last value count.
// What runs at the check is `sig_settle`/`real_settle`: clock history, clocking
// drives, sampled and assertion clocks, waiters, deferred triggers, and the
// change markers of cells and bound storage. Waiter snapshots already hold the
// value at the last check, so edges compare first to last with no extra logic.
//
// Writes outside both (startup, region callbacks, net settling after a turn) and
// every other change marker publish at once, as do strings and containers.
//
// A write that nothing depends on opens no record: a signal nobody waits on
// pays the row lookup it always paid.

// Set during a process turn and during an NBA region's commit.
static int32_t change_defer_active;

static int32_t wait_source_armed(const llg_wait_source_t* source) {
    if (!source) return 0;
    for (const llg_wait_subscription_t* node = source->head; node; node = node->next)
        if (node->wait) return 1;
    return 0;
}

// The consumers of a check that its row counts in `checks`, after the
// waiters: force expressions that read the storage, the direct switch
// controls it drives (their networks are solved like any other switch
// change, scheduler/switches.c), then, last, value watches at the check.
// `target` is packed storage, else `real` is real storage. `checked` is 0
// for a write outside a turn, whose publication runs the watches itself
// after its other consumers.
static LLG_OUTLYING void check_consumers_changed(llg_wait_source_t* source, sv4_t* target,
                                                 double* real, int32_t checked) {
    if (source->force_reads) force_dependency_changed(target, real, real != NULL);
    if (source->switches) switch_controls_changed(source->switches);
    if (checked) value_watch_checked(source, real ? (const void*)real : (const void*)target);
}

// Whether a waiter or a consumer that runs at the check observes the row.
static int32_t wait_source_observed(const llg_wait_source_t* source) {
    return wait_source_armed(source) || (source && source->checks);
}

static int32_t change_marker_is_reference(const sv4_t* marker) {
    return llg_sv4_width(*marker) == LLG_NATIVE_REF_MARKER_WIDTH;
}

// A reference marker carries the stored value on to its element, so it runs at
// the write. Other bound markers count when something waits on them now: a
// waiter that arms later in this turn has no change to see.
static int32_t dependency_bindings_waited(const void* target, uint8_t kind) {
    for (llg_dependency_binding_t* binding = dependency_bucket_head(target);
         binding; binding = binding->bucket_next) {
        if (binding->key != target || binding->kind != kind ||
            change_marker_is_reference(binding->dependency))
            continue;
        if (wait_source_observed(wait_source_find(binding->dependency))) return 1;
    }
    return 0;
}

static llg_change_t* change_take(llg_change_kind_t kind) {
    llg_change_t* change = g.change_free;
    if (change) g.change_free = (llg_change_t*)change->cursor.next;
    else change = llg_checked_calloc(1, sizeof(*change), "value change");
    if (g.change_count == g.change_capacity) {
        size_t capacity = g.change_capacity ? g.change_capacity * 2 : 16;
        llg_change_t** grown = llg_checked_malloc(capacity, sizeof(*grown), "value changes");
        if (g.change_count) memcpy(grown, g.changes, g.change_count * sizeof(*grown));
        free(g.changes);
        g.changes = grown;
        g.change_capacity = capacity;
    }
    change->kind = kind;
    change->fire = 0;
    change->edge = NULL;
    change->owner = NULL;
    change->bind_epoch = UINT64_MAX;
    change->contents_known = 0;
    change->fires_exact = 0;
    change->serial = ++g.change_serial;
    change->index = g.change_count;
    g.changes[g.change_count++] = change;
    return change;
}

static void change_attach(llg_change_t* change, llg_wait_source_t* source) {
    ++g.change_rows;
    change->key = source->key;
    change->cursor.source = source;
    change->cursor.wait = NULL;
    wait_subscription_insert(&change->cursor, &source->head);
    source->change = change;
}

// The serial of the record whose check walks from `cursor`: a check passes
// the cursor of its record, the first member of llg_change_t.
static inline uint64_t change_cursor_serial(const llg_wait_subscription_t* cursor) {
    return ((const llg_change_t*)(const void*)cursor)->serial;
}

static llg_change_t* change_open(llg_wait_source_t* source, llg_change_kind_t kind) {
    llg_change_t* change = change_take(kind);
    change_attach(change, source);
    return change;
}

// Unlinking the cursor may free the row. `before` keeps its limbs for the next
// record of the same width: most writes need no allocation.
static void change_close(llg_change_t* change) {
    if (change->kind == LLG_CHANGE_ROWLESS) {
        if (change->edge) change->edge->change = NULL;
        else --g.change_unrowed;
    } else {
        --g.change_rows;
        change->cursor.source->change = NULL;
        wait_subscription_unlink(&change->cursor);
    }
    // A cleared serial invalidates the references marker records and
    // storage records keep to this one (`owner`, `fires`).
    change->serial = 0;
    change->cursor.next = (llg_wait_subscription_t*)g.change_free;
    g.change_free = change;
}

// The rowless record that opened `marker`, while it is open.
static llg_change_t* change_marker_owner(const llg_change_t* marker) {
    if (!marker || marker->kind != LLG_CHANGE_MARKER || !marker->owner) return NULL;
    return marker->owner->serial == marker->owner_serial ? marker->owner : NULL;
}

// The rowless record of `target` that no clocking history entry holds: found
// through the marker records it opened (its bound markers or its array's
// contents marker). NULL when none is open.
static llg_change_t* change_find_unrowed(const void* target) {
    if (LLG_CO_LIKELY(!g.change_unrowed)) return NULL;
    for (llg_dependency_binding_t* binding = dependency_bucket_head(target);
         binding; binding = binding->bucket_next) {
        if (binding->key != target || binding->kind != LLG_DEPENDENCY_BINDING_PACKED)
            continue;
        llg_wait_source_t* source = wait_source_find(binding->dependency);
        llg_change_t* owner = change_marker_owner(source ? source->change : NULL);
        if (owner && owner->key == target) return owner;
    }
    sv4_t* contents = fixed_array_contents_marker((const sv4_t*)target);
    llg_wait_source_t* source = contents ? wait_source_find(contents) : NULL;
    llg_change_t* owner = change_marker_owner(source ? source->change : NULL);
    return owner && owner->key == target ? owner : NULL;
}

// A copy of a value of at most 64 bits is a plain store on the compact
// backends; a wider one reuses the limbs of the pooled record when the width
// matches, so most writes allocate nothing.
static void change_save_before(llg_change_t* change, const sv4_t* before) {
    uint32_t width = llg_sv4_width(*before);
    if (width > 64 && llg_sv4_width(change->before) == width)
        llg_sv4_range_copy(&change->before, 0, *before);
    else
        sv4_copy(&change->before, before);
}

// Whether packed markers are bound to the record's storage: looked up once
// per record unless a binding was added since.
static int32_t change_bound(llg_change_t* change, const void* key) {
    if (change->bind_epoch != dependency_bind_epoch) {
        change->bind_epoch = dependency_bind_epoch;
        change->bound = (uint8_t)dependency_bound(key, LLG_DEPENDENCY_BINDING_PACKED);
    }
    return change->bound;
}

// Whether a deferred write of the row's storage needs a change record for
// what observes the row. In the turn of a combinational member that stores
// each target once (g.comb.direct), the value at the check is the value at
// the write, so the members waiting on the row are marked at the write
// (comb_mark_readers) and only the other observers count: a consumer that
// runs at the check, or another subscriber. The members' subscriptions stand
// behind every other subscriber (comb_subscriptions_gather), so the first
// armed subscription tells which kind the row has.
static inline int32_t change_observed(const llg_wait_source_t* source) {
    if (LLG_CO_LIKELY(!g.comb.direct) || !source) return wait_source_observed(source);
    if (source->checks) return 1;
    for (const llg_wait_subscription_t* node = source->head; node; node = node->next)
        if (node->wait) return !node->wait->proc || !node->wait->proc->comb_state;
    return 0;
}

// A deferred write that opened no record, in the turn of a member that
// stores each target once: the members waiting on the row see the change
// now, exactly as the check of a record would show it to them. Every
// member's subscription takes the publication, so a selected dependency
// keeps its snapshot current; only an armed member wakes (the writer is not
// armed).
static void comb_mark_readers(llg_wait_source_t* source, sv4_t* target, publish_span_t* span) {
    for (llg_wait_subscription_t* node = source->head; node; node = node->next) {
        llg_wait_t* w = node->wait;
        // A publication cursor, or a subscription that is no member's.
        if (!w || !w->proc || !w->proc->comb_state) continue;
        if (publish_deps_wake(&w->payload.expression, target, span)) comb_wake(w->proc, UINT64_MAX);
    }
}

// The record of a packed storage something waits on now. A rowless record
// opened by an earlier write of this turn moves to the row, keeping its
// before value, so that the storage keeps one record.
// `source` is the storage's row, or NULL when it has none.
static llg_wait_source_t* change_open_packed(llg_wait_source_t* source,
                                             sv4_t* target, const sv4_t* before) {
    if (!source) source = wait_source_insert(target);
    // Only a turn with a rowless record open can hold one for this storage.
    llg_change_t* moved = NULL;
    if (g.change_count > g.change_rows) {
        llg_clocking_edge_t* edge = find_clocking_edge(target);
        if (edge && edge->change) {
            moved = edge->change;
            edge->change = NULL;
            moved->edge = NULL;
        } else if ((moved = change_find_unrowed(target)) != NULL) {
            --g.change_unrowed;
        }
    }
    if (moved) {
        moved->kind = LLG_CHANGE_PACKED;
        change_attach(moved, source);
    } else {
        change_save_before(change_open(source, LLG_CHANGE_PACKED), before);
    }
    return source;
}

// Called before a deferred packed write stores, or with the old value after
// it. Returns the row, whose `change` tells whether a check will settle it.
// `eager` also opens the record for waited bound markers and array contents
// markers; otherwise sig_publish opens it while it routes them (one pass over
// the bindings instead of two). A storage that only clocking history observes
// gets a history record, kept on its history entry: no row is created and
// freed per write.
static llg_wait_source_t* change_begin(sv4_t* target, const sv4_t* before, int32_t eager) {
    llg_wait_source_t* source = wait_source_find(target);
    if (source && source->change) return source;
    if (change_observed(source) || g.deferred_triggers ||
        (eager && (dependency_bindings_waited(target, LLG_DEPENDENCY_BINDING_PACKED) ||
                   fixed_array_contents_waited(target))))
        return change_open_packed(source, target, before);
    llg_clocking_edge_t* edge = find_clocking_edge(target);
    if (edge && !edge->change) {
        llg_change_t* change = change_take(LLG_CHANGE_ROWLESS);
        change->key = target;
        change->edge = edge;
        edge->change = change;
        change_save_before(change, before);
    }
    return source;
}

// A marker with a waiter now toggles at the check: its record's cursor leaves
// out waiters armed after this write, as a toggle at the write would. NULL
// for a marker nothing waits on, which toggles at once; and for a reference
// marker, which carries the stored value on and so runs at the write. A
// marker bound to further markers counts only its own waiters: those further
// markers toggle at its check when it has a record (LLG_BOUND_SETTLE), and
// at each write otherwise, which keeps this test to one row lookup.
// `rowless`, when given, is set when the marker has no row, so that the
// caller toggling it now skips a second lookup (marker_toggle).
// `opened`, when given, is set when this call opened the record.
static llg_change_t* change_marker_defer(sv4_t* marker, int32_t* rowless, int32_t* opened) {
    llg_wait_source_t* source = wait_source_find(marker);
    if (rowless) *rowless = source == NULL;
    if (opened) *opened = 0;
    if (source && source->change)
        return source->change->kind == LLG_CHANGE_MARKER ? source->change : NULL;
    if (!(g.deferred_triggers || wait_source_observed(source)) ||
        change_marker_is_reference(marker))
        return NULL;
    if (!source) source = wait_source_get(marker);
    llg_change_t* change = change_open(source, LLG_CHANGE_MARKER);
    change->slot = NULL;
    change->fire = 0;
    if (opened) *opened = 1;
    return change;
}

// Toggles a marker now; `rowless` as for marker_flip.
static void marker_toggle(sv4_t* marker, int32_t rowless) {
    if (!(rowless && marker_flip(marker, 1))) llg_dependency_changed(marker);
}

// A deferred write of storage bound to markers: those with a record wait for
// the storage's own check, the others toggle now.
static void defer_bound_markers(const void* target, uint8_t kind) {
    for (llg_dependency_binding_t* binding = dependency_bucket_head(target);
         binding; binding = binding->bucket_next) {
        if (binding->key != target || binding->kind != kind) continue;
        int32_t rowless;
        if (!change_marker_defer(binding->dependency, &rowless, NULL))
            marker_toggle(binding->dependency, rowless);
    }
}

void llg_handle_changed(sv4_t* dependency, void* const* slot, void* previous) {
    if (!dependency) return;
    if (change_defer_active && slot) {
        llg_wait_source_t* source = wait_source_find(dependency);
        llg_change_t* change = source ? source->change : NULL;
        if (change && change->kind == LLG_CHANGE_MARKER) {
            // One record per marker: another slot sharing it (two handle
            // properties of one object) or a bound cell toggles it.
            if (change->slot != slot) change->fire = 1;
            return;
        }
        if (!change && (change = change_marker_defer(dependency, NULL, NULL)) != NULL) {
            change->slot = slot;
            change->before_handle = previous;
            return;
        }
    }
    llg_dependency_changed(dependency);
}

LLG_OUTLYING void llg_record_changed(sv4_t* dependency) {
    if (!dependency) return;
    if (change_defer_active) {
        llg_wait_source_t* source = wait_source_find(dependency);
        llg_change_t* change = source ? source->change : NULL;
        if (!change) change = change_marker_defer(dependency, NULL, NULL);
        if (change && change->kind == LLG_CHANGE_MARKER) {
            // Every store of the turn settles as one toggle at the check.
            change->fire = 1;
            return;
        }
    }
    llg_dependency_changed(dependency);
}

// The check of changed storage: its deferred markers will toggle.
// A marker whose record is open toggles at its check.
static void fire_marker(sv4_t* marker) {
    llg_wait_source_t* source = wait_source_find(marker);
    if (source && source->change && source->change->kind == LLG_CHANGE_MARKER)
        source->change->fire = 1;
}

static void fire_bound_markers(const void* target, uint8_t kind, int32_t toggle_rest) {
    for (llg_dependency_binding_t* binding = dependency_bucket_head(target);
         binding; binding = binding->bucket_next) {
        if (binding->key != target || binding->kind != kind) continue;
        llg_wait_source_t* source = wait_source_find(binding->dependency);
        if (source && source->change && source->change->kind == LLG_CHANGE_MARKER)
            source->change->fire = 1;
        else if (toggle_rest)
            marker_toggle(binding->dependency, source == NULL);
    }
}

static llg_wait_source_t* change_begin_real(double* target, double before) {
    llg_wait_source_t* source = wait_source_find(target);
    if (source && source->change) return source;
    if (wait_source_observed(source) || g.deferred_triggers ||
        dependency_bindings_waited(target, LLG_DEPENDENCY_BINDING_REAL)) {
        if (!source) source = wait_source_get(target);
        change_open(source, LLG_CHANGE_REAL)->before_real = before;
    }
    return source;
}

static void change_forget_history(llg_clocking_edge_t* edge) {
    g.changes[edge->change->index] = NULL;
    change_close(edge->change);
}

// Storage that ends before its check has nothing left to publish. Value
// scopes forget every value they release, mostly temporaries, while a turn
// has records open: a few records are scanned instead of a row lookup.
static void change_forget(const void* key) {
    llg_change_t* change = NULL;
    if (g.change_count <= 8) {
        for (size_t i = 0; i < g.change_count; i++) {
            llg_change_t* open = g.changes[i];
            if (open && open->key == key) {
                change = open;
                break;
            }
        }
    } else {
        llg_wait_source_t* source = wait_source_find(key);
        if (source) change = source->change;
        if (!change) change = change_find_unrowed(key);
    }
    if (!change) return;
    g.changes[change->index] = NULL;
    change_close(change);
}

static void changes_release(void) {
    for (size_t i = 0; i < g.change_count; i++)
        if (g.changes[i]) change_close(g.changes[i]);
    g.change_count = 0;
    free(g.changes);
    g.changes = NULL;
    g.change_capacity = 0;
    while (g.change_free) {
        llg_change_t* next = (llg_change_t*)g.change_free->cursor.next;
        sv4_destroy(&g.change_free->before);
        free(g.change_free);
        g.change_free = next;
    }
}

// Ordered waits see each write in the order of the writes (S3-D5), bit by bit
// on one vector, so they log and wake here and find nothing new at the check.
// Gate-at-write waits latch their qualifiers here and wake at the check.
// Nothing here unlinks a membership: a woken ordered wait keeps its retained
// memberships in place (they point at its log), and latching only evaluates
// effect-free callbacks. So the walk needs no cursor.
static void wait_write_walk(llg_wait_source_t* source, sv4_t* sig, double* real) {
    for (llg_wait_subscription_t *node = source->head, *next; node; node = next) {
        next = node->next;
        llg_wait_t* w = node->wait;
        if (!w) continue;
        if (w->kind == W_EXPR && (w->proc->wait_gate & LLG_WAIT_GATE_ARMED)) {
            for (int32_t i = 0; i < w->payload.expression.n; i++)
                expression_gate_latch(w, i, sig, real);
            continue;
        }
        llg_wait_change_log_t* log = NULL;
        if (w->kind == W_CHANGE_LOG) log = (llg_wait_change_log_t*)w;
        else if (w->kind == W_DEPS && w->proc->wait_ordered)
            log = w->proc->retained_wait->changes;
        if (!log) continue;
        int32_t changed = 1;
        if (sig) changed = wait_change_log_packed(log, sig);
        else wait_change_note(log, real, LLG_WAIT_CHANGE_WHOLE);
        if (changed && w->kind == W_DEPS && !wait_held_by_suspension(w)) wake_proc(w->proc);
    }
}

// The waiter kinds a publication rarely meets: mixed event lists, general
// level waits, ordered dependency waits and change logs, and an inline
// snapshot that must grow to hold a wider value. Kept out of
// publish_waiters_packed so that the common kinds stay on a few dense cache
// lines. Returns whether `w` wakes.
static LLG_OUTLYING int32_t publish_waiter_rare(llg_wait_t* w, sv4_t* target) {
    int32_t wake = 0;
    if (w->kind == W_EVENTS_INLINE) {
        wait_inline_promote(w, target);
    } else if (w->kind == W_MIXED) {
        llg_wait_mixed_payload_t* payload = &w->payload.rare->mixed;
        for (int32_t i = 0; i < payload->n; i++) {
            if (payload->specs[i].sig == target) {
                if (ev_matches(payload->last[i], *target,
                               payload->specs[i].kind))
                    wake = 1;
                sv4_copy(&payload->last[i], target);
            }
        }
    } else if (w->kind == W_DEPS) {
        // An ordered wait shares its lists with its retained record.
        wake = wait_change_log_packed(w->proc->retained_wait->changes, target);
    } else if (w->kind == W_LEVEL) {
        llg_wait_level_payload_t* level = &w->payload.rare->level;
        if (level->sig == target && sv4_same(*target, level->value)) wake = 1;
    } else if (w->kind == W_CHANGE_LOG) {
        (void)wait_change_log_packed((llg_wait_change_log_t*)w, target);
    }
    return wake;
}

// An edge or change list over several signals: whether one of its entries
// for `target` matched. Updates each entry's snapshot.
static LLG_NOINLINE int32_t publish_events_wake(llg_wait_expression_payload_t* payload,
                                            sv4_t* target) {
    int32_t wake = 0;
    for (int32_t i = 0; i < payload->n; i++) {
        if (payload->specs[i].sig == target) {
            if (ev_matches(payload->last[i], *target, payload->specs[i].kind)) wake = 1;
            sv4_copy(&payload->last[i], target);
        }
    }
    return wake;
}

// Position of the highest set bit of a nonzero word: the lowest bit of the
// word with every lower bit cleared (comb_lowest_bit).
static inline uint32_t bit_highest(uint64_t word) {
    word |= word >> 1;
    word |= word >> 2;
    word |= word >> 4;
    word |= word >> 8;
    word |= word >> 16;
    word |= word >> 32;
    return comb_lowest_bit(word ^ (word >> 1));
}

// The bits of one 64-bit word where two values of one width differ.
static inline uint64_t publish_word_changed(sv4_t before, sv4_t after, size_t word) {
#if LLG_SV4_USE_GMP
    // Compact values are canonical: two values differ in a bit exactly
    // when their VPI words do.
    llg_sv4_vpi_word_t old = llg_sv4_vpi_word(before, word);
    llg_sv4_vpi_word_t now = llg_sv4_vpi_word(after, word);
    return (old.aval ^ now.aval) | (old.bval ^ now.bval);
#else
    // Legacy planes need not be canonical: compare each bit's state as
    // llg_sv4_state reads it (x, then z, then the bit).
    uint64_t x0 = llg_sv4_word(before, word, LLG_SV4_X);
    uint64_t x1 = llg_sv4_word(after, word, LLG_SV4_X);
    uint64_t z0 = llg_sv4_word(before, word, LLG_SV4_Z) & ~x0;
    uint64_t z1 = llg_sv4_word(after, word, LLG_SV4_Z) & ~x1;
    uint64_t b0 = llg_sv4_word(before, word, LLG_SV4_BITS) & ~(x0 | z0);
    uint64_t b1 = llg_sv4_word(after, word, LLG_SV4_BITS) & ~(x1 | z1);
    return (x0 ^ x1) | (z0 ^ z1) | (b0 ^ b1);
#endif
}

// Find the span from its two values: the lowest and highest bit where
// they differ. Values of different widths (an image published by its edge
// bits) give every bit.
static void publish_span_find(publish_span_t* span) {
    const sv4_t* before = span->before;
    const sv4_t* after = span->after;
    span->before = NULL;
    span->low = 0u;
    span->high = UINT32_MAX;
    uint32_t width = llg_sv4_width(*after);
    if (llg_sv4_width(*before) != width) return;
    int32_t found = 0;
    size_t words = ((size_t)width + 63u) / 64u;
    for (size_t word = 0; word < words; word++) {
        uint64_t changed = publish_word_changed(*before, *after, word);
        uint32_t base = (uint32_t)word * 64u;
        if (width - base < 64u) changed &= (UINT64_C(1) << (width - base)) - 1u;
        if (!changed) continue;
        if (!found) span->low = base + comb_lowest_bit(changed);
        span->high = base + bit_highest(changed);
        found = 1;
    }
    if (!found) {
        span->low = UINT32_MAX;
        span->high = 0u;
    }
}

// Whether `span` can decide a selected dependency. A span found from the
// values waits for the second selected dependency a publication reaches:
// a publication that reaches one compares it and scans nothing, and the
// scan pays off once it saves comparisons.
static inline int32_t publish_span_ready(publish_span_t* span) {
    if (!span->before) return 1;
    if (!span->reached) {
        span->reached = 1;
        return 0;
    }
    publish_span_find(span);
    return 1;
}

// A dependency list (`@*` and inferred sensitivity): a whole dependency
// changes on every publication, a selected one when its bits changed. A
// selected dependency of `target` itself whose bits lie outside `span`
// did not change: every changing write of packed storage publishes, and a
// wait in this publication took its snapshot at the value the span starts
// from or saw each later publication (a woken member's selected
// subscriptions stay live), so the comparison would find its bits equal.
static LLG_NOINLINE int32_t publish_deps_wake(llg_wait_expression_payload_t* payload,
                                          sv4_t* target, publish_span_t* span) {
    int32_t wake = 0;
    for (int32_t i = 0; i < payload->n; i++) {
        const llg_wait_dependency_t* dependency = &payload->dependencies[i];
        if (dependency->sig == target) {
            if (dependency->width) {
                // A marker's dependency reads other storage: the span of the
                // marker's own bits says nothing about it.
                if ((!dependency->value || dependency->value == target) &&
                    LLG_CO_LIKELY(!publish_spans_off) && publish_span_ready(span) &&
                    (dependency->lsb > span->high ||
                     dependency->lsb + (dependency->width - 1u) < span->low))
                    continue;
                const sv4_t* value = dependency->value ? dependency->value : target;
#if LLG_SV4_USE_GMP
                // The snapshot has the width of the selection (the arm takes
                // it) and compact values are canonical, so the bits are
                // compared where they are and extracted only when they
                // changed: most publications of a vector leave most of its
                // selections as they were.
                if (llg_sv4_range_same(*value, dependency->lsb, payload->last[i])) continue;
                wake = 1;
                sv4_replace(&payload->last[i], sv4_part_select(
                    *value, (int64_t)dependency->lsb + dependency->width - 1,
                    dependency->lsb));
#else
                sv4_t selected = sv4_part_select(
                    *value, (int64_t)dependency->lsb + dependency->width - 1, dependency->lsb);
                if (!sv4_same(payload->last[i], selected)) wake = 1;
                sv4_move(&payload->last[i], &selected);
#endif
            } else wake = 1;
        }
    }
    return wake;
}

// One out-of-line copy shared by every settle and publication: each inlined
// copy put its own lines in the cache although a step runs few of them. The
// walk keeps the one-signal waits inline and calls out for the lists, so a
// design that uses one kind runs a few dense lines.
// `serial` is the serial of the change record being checked, or UINT64_MAX
// for a publication outside a record: a combinational member whose wait
// stays registered is in the range of a record only if it armed before the
// record opened (comb_wake).
static LLG_NOINLINE void publish_waiters_packed(llg_wait_subscription_t* cursor,
                                                sv4_t* target, uint64_t serial,
                                                publish_span_t* span) {
    llg_wait_t* w;
    while ((w = wait_source_next(cursor)) != NULL) {
        int32_t wake = 0;
        if (w->kind == W_EVENTS_INLINE) {
            llg_wait_inline_payload_t* single = &w->payload.single;
            if (single->specs[0].sig == target) {
                wake = ev_inline_matches(w, *target, single->specs[0].kind);
                if (wake && wait_held_by_suspension(w)) wake = 0;
                if (!wake) {
                    if (LLG_CO_LIKELY(wait_inline_fits(target))) wait_inline_copy(w, target);
                    else (void)publish_waiter_rare(w, target);
                }
            }
        } else if (w->kind == W_LEVEL_INLINE) {
            if (w->payload.single.specs[0].sig == target &&
                wait_inline_same(w, *target)) wake = 1;
        } else if (w->kind == W_EVENTS) {
            wake = publish_events_wake(&w->payload.expression, target);
        } else if (w->kind == W_DEPS && LLG_CO_LIKELY(!w->proc->wait_ordered)) {
            wake = publish_deps_wake(&w->payload.expression, target, span);
        } else if (w->kind == W_EXPR) {
            for (int32_t i = 0; i < w->payload.expression.n; i++) {
                if (expression_update(w, i, target, NULL)) wake = 1;
            }
        } else if (w->kind != W_MIXED || w->payload.rare) {
            wake = publish_waiter_rare(w, target);
        }
        if (wake && !wait_held_by_suspension(w)) wake_proc_at(w->proc, serial);
    }
}

static void publish_bound_markers(const void* target, uint8_t kind) {
    for (llg_dependency_binding_t* binding = dependency_bucket_head(target);
         binding; binding = binding->bucket_next) {
        if (binding->key == target && binding->kind == kind)
            llg_dependency_changed(binding->dependency);
    }
}

static llg_clock_signal_t* clock_signal_find(const sv4_t* signal) {
    return (llg_clock_signal_t*)address_index_find(&g.clock_signals, signal,
                                                   offsetof(llg_clock_signal_t, signal));
}

// The record of what `signal` clocks, created empty on first use.
static llg_clock_signal_t* clock_signal_get(const sv4_t* signal) {
    llg_clock_signal_t* users = clock_signal_find(signal);
    if (users) return users;
    users = (llg_clock_signal_t*)llg_checked_calloc(1, sizeof(*users), "clock signal");
    users->signal = signal;
    address_index_insert(&g.clock_signals, users, offsetof(llg_clock_signal_t, signal));
    users->next = g.clock_signal_records;
    g.clock_signal_records = users;
    return users;
}

// Note that the assertion at `position` of g.assertion_hot consumes edges of
// `signal`. The positions stay ascending and unique: an extra clock can be
// added to an assertion after later assertions took the same signal.
static void clock_signal_add_assertion(const sv4_t* signal, size_t position) {
    llg_clock_signal_t* users = clock_signal_get(signal);
    size_t at = users->assertion_count;
    while (at && users->assertions[at - 1] > position) at--;
    if (at && users->assertions[at - 1] == position) return;
    if (users->assertion_count == users->assertion_capacity) {
        size_t capacity = users->assertion_capacity ? users->assertion_capacity * 2 : 4;
        size_t* grown = (size_t*)llg_checked_malloc(capacity, sizeof(*grown),
                                                    "clock signal assertions");
        if (users->assertion_count)
            memcpy(grown, users->assertions, users->assertion_count * sizeof(*grown));
        free(users->assertions);
        users->assertions = grown;
        users->assertion_capacity = capacity;
    }
    memmove(&users->assertions[at + 1], &users->assertions[at],
            (users->assertion_count - at) * sizeof(*users->assertions));
    users->assertions[at] = position;
    users->assertion_count++;
}

static void free_clock_signals(void) {
    while (g.clock_signal_records) {
        llg_clock_signal_t* next = g.clock_signal_records->next;
        free(g.clock_signal_records->assertions);
        free(g.clock_signal_records);
        g.clock_signal_records = next;
    }
    address_index_release(&g.clock_signals);
}

// Clocking drives, sampled-value clocks and assertion clocks. Each is called
// only when it has entries: `sv4_t` arguments passed by value cost a copy
// per call on the hottest path. The tests are predicted not taken so that
// they sit together on the settle's hot path, with the calls behind it.
// One lookup of the signal serves both kinds of clock: most changes are of
// signals that clock nothing.
LLG_CO_INLINE void clock_consumers_changed(sv4_t* target, sv4_t old, sv4_t value,
                                          int32_t deferred) {
    if (LLG_CO_UNLIKELY(g.clocking_drives != NULL) && clocking_drive_source_pending(target))
        clocking_drive_signal_match(target, old, value);
    const llg_clock_signal_t* users =
        LLG_CO_UNLIKELY(g.clock_signals.count != 0) ? clock_signal_find(target) : NULL;
    if (LLG_CO_UNLIKELY(users != NULL) && users->sampled)
        sampled_domain_clock_signal_changed(users, old, value, deferred);
    // Queue the clock event after asynchronous controls have seen the new
    // value. This keeps a clock that also changes an accept/reject condition
    // from being discarded before its sampled control can resolve it.
    if (LLG_CO_UNLIKELY(g.assertions != NULL))
        assertion_clock_signal_changed(users, target, old, value);
}

// How a publication reaches the markers bound to its storage.
enum {
    LLG_BOUND_PUBLISH,   // toggle each now (a write outside a turn)
    LLG_BOUND_FIRE,      // a storage's check: markers without a record
                         // toggled at the write; those with one toggle at
                         // their own check
    LLG_BOUND_SETTLE,    // a marker's check: as FIRE, but the markers
                         // without a record toggle now
    LLG_BOUND_NONE,      // a check of storage no marker is bound to
};

// Everything that depends on the change itself. `cursor`, when given, is an
// open record's and excludes waiters armed since the write. `old` and `value`
// need only their LSB unless the record compared them.
// `contents` is the contents marker of the array holding the storage, or NULL.
// `span` holds the bits that may have changed.
LLG_CO_INLINE void sig_settle(sv4_t* target, llg_wait_source_t* source,
                              llg_wait_subscription_t* cursor, sv4_t old, sv4_t value,
                              int32_t bound, sv4_t* contents, publish_span_t* span) {
    if (LLG_CO_UNLIKELY(g.clocking_count != 0)) clocking_record_edge(target, old, value);
    clock_consumers_changed(target, old, value, cursor != NULL);
    if (cursor) {
        publish_waiters_packed(cursor, target, change_cursor_serial(cursor), span);
    } else if (source) {
        llg_wait_subscription_t own = {0};
        own.source = source;
        wait_subscription_insert(&own, &source->head);
        publish_waiters_packed(&own, target, UINT64_MAX, span);
        wait_subscription_unlink(&own);
    }
    if (LLG_CO_UNLIKELY(g.deferred_triggers)) deferred_trigger_source_change(target, NULL);
    if (bound == LLG_BOUND_PUBLISH) {
        publish_bound_markers(target, LLG_DEPENDENCY_BINDING_PACKED);
        if (contents) llg_dependency_changed(contents);
    } else {
        if (LLG_CO_UNLIKELY(bound != LLG_BOUND_NONE))
            fire_bound_markers(target, LLG_DEPENDENCY_BINDING_PACKED,
                               bound == LLG_BOUND_SETTLE);
        if (LLG_CO_UNLIKELY(contents != NULL)) fire_marker(contents);
    }
    if (LLG_CO_UNLIKELY(source && source->checks))
        check_consumers_changed(source, target, NULL, cursor != NULL);
}

// The check of a history record: nothing waited on the storage or its bound
// markers at the write, and its writes already ran every per-write consumer.
static void history_settle(llg_clocking_edge_t* edge, sv4_t* target, sv4_t old,
                           sv4_t value) {
    clocking_edge_note(edge, old, value);
    clock_consumers_changed(target, old, value, 1);
}

// Routes the markers bound to a deferred write's storage, and the contents
// marker of its array, when its row holds no record: a marker something waits
// on gets a record and so does the storage, with `before`; the others toggle
// at once. Returns whether the storage now has a record.
// `row` is the storage's row, or NULL when it has none. A storage without a
// row has no waiter to walk at its check, so its record is rowless: it is
// found again through its clocking history entry, when it has one, or
// through a marker record this write opened (`owner`). A storage whose
// waited markers all have records opened by other storage takes a row.
typedef struct {
    llg_change_t* fires[2];
    llg_change_t* opened[2];
    llg_change_t* found; // This storage's rowless record, from an earlier write.
    int32_t fired;
    int32_t n_opened;
} llg_route_t;

static void change_route_note(llg_route_t* route, const sv4_t* target,
                              llg_change_t* marker, int32_t opened) {
    if (opened) {
        if (route->n_opened < 2) route->opened[route->n_opened++] = marker;
    } else if (!route->found) {
        llg_change_t* owner = change_marker_owner(marker);
        if (owner && owner->key == target) route->found = owner;
    }
    if (route->fired < 2) route->fires[route->fired] = marker;
    ++route->fired;
}

static LLG_NOINLINE int32_t change_route_markers(sv4_t* target, const sv4_t* before,
                                             sv4_t* contents, llg_wait_source_t* row) {
    llg_route_t route = {{NULL, NULL}, {NULL, NULL}, NULL, 0, 0};
    int32_t bound = 0;
    for (llg_dependency_binding_t* binding = dependency_bucket_head(target);
         binding; binding = binding->bucket_next) {
        if (binding->key != target || binding->kind != LLG_DEPENDENCY_BINDING_PACKED)
            continue;
        int32_t rowless, opened;
        llg_change_t* marker = change_marker_defer(binding->dependency, &rowless, &opened);
        if (marker) {
            bound = 1;
            change_route_note(&route, target, marker, opened);
        } else {
            marker_toggle(binding->dependency, rowless);
        }
    }
    if (contents) {
        int32_t rowless, opened;
        llg_change_t* marker = change_marker_defer(contents, &rowless, &opened);
        if (marker) change_route_note(&route, target, marker, opened);
        else marker_toggle(contents, rowless);
    }
    if (!route.fired) return 0;
    llg_change_t* storage = route.found;
    llg_clocking_edge_t* edge = !storage && g.change_count > g.change_rows
                                    ? find_clocking_edge(target) : NULL;
    if (edge && edge->change && edge->change->contents_known) storage = edge->change;
    if (storage) {
        // An earlier write of this turn routed the storage. A marker record
        // opened since is not among its direct fires: the check looks the
        // markers up instead.
        if (route.n_opened) storage->fires_exact = 0;
        return 1;
    }
    if (edge && edge->change) {
        // The history record change_begin opened.
        storage = edge->change;
    } else if (!row && route.n_opened) {
        storage = change_take(LLG_CHANGE_ROWLESS);
        storage->key = target;
        ++g.change_unrowed;
        change_save_before(storage, before);
    } else {
        storage = change_open_packed(row, target, before)->change;
    }
    for (int32_t i = 0; i < route.n_opened; i++) {
        route.opened[i]->owner = storage;
        route.opened[i]->owner_serial = storage->serial;
    }
    if (bound) {
        storage->bound = 1;
        storage->bind_epoch = dependency_bind_epoch;
    }
    storage->contents = contents;
    storage->contents_known = 1;
    if (route.fired <= 2) {
        // The check fires these records directly instead of looking the
        // markers up again.
        storage->fires_exact = 1;
        for (int32_t i = 0; i < 2; i++) {
            storage->fires[i] = route.fires[i];
            storage->fires_serial[i] = route.fires[i] ? route.fires[i]->serial : 0;
        }
    }
    return 1;
}

// Whether a deferred write of `target` without a record has markers to
// route (change_route_markers): its array's contents marker or a packed
// binding of its own. The common write has neither and makes no call. Its
// bucket of the dependency index can hold the bindings of other storage
// (bucket positions follow the addresses), so only the key decides: a
// test of the bucket alone would make the calls depend on where the
// storage lies.
LLG_CO_INLINE int32_t publish_routes_markers(const void* target, const sv4_t* contents) {
    return contents != NULL || dependency_bound(target, LLG_DEPENDENCY_BINDING_PACKED);
}

// `source` is the row after change_begin for a deferred write, else unused.
// `before`, when given, is the complete value before the write: with it a
// record can still open here for waited markers (change_route_markers).
// `cursor`, for a marker's check (marker_settle), is its record's: the
// publication then runs at once from that cursor.
static void sig_publish(sv4_t* target, sv4_t old, sv4_t value,
                        llg_wait_source_t* source, int32_t deferred,
                        const sv4_t* before, llg_wait_subscription_t* cursor,
                        publish_span_t* span) {
    // Each per-write consumer below is predicted absent, so that a write
    // runs its tests on a few lines and the consumers sit behind them.
    if (LLG_CO_UNLIKELY(g.sampled != NULL)) sampled_record_write(target);
    if (LLG_CO_UNLIKELY(deferred && g.sampled_edge_clocks))
        sampled_clock_gates_latch(target, old, value);
    // Ordinary accept_on/reject_on controls are also asynchronous. Their
    // predicate is evaluated only after the write is visible, while the
    // synchronous variants are checked at the sampled assertion edge below.
    if (LLG_CO_UNLIKELY(g.property_async_count || g.async_aborts))
        assertion_abort_condition_changed();
    if (LLG_CO_UNLIKELY(g.monitors != NULL)) llg_monitor_target_changed(target, LLG_FMT_PACKED);
#ifdef LLG_WAVEFORM
    llg_wave_changed_sv4(target);
#endif
    // The block holding `target` when that is a cell of a marked descriptor
    // array, `fixed_dense_block` when it lies within the cells of the dense
    // arrays with an image, else NULL. The gate is this one expression,
    // predicted unmarked: through a helper or as an `if`, GCC kept `block` in
    // another register and added a copy and a jump to the common write's path.
    struct llg_fixed_block* block =
        LLG_CO_LIKELY(!fixed_marked_arrays) ? NULL : fixed_marked_written(target);
    sv4_t* contents = fixed_block_contents(block);
    // Consumers above can drop a row no record keeps alive.
    if (cursor) source = cursor->source;
    else if (source == &wait_source_absent) source = NULL;
    else if (!deferred || (source && !source->change)) source = wait_source_find(target);
    int32_t watched = source && source->watchers;
    llg_timing_watch_t* timing = source ? source->timing : NULL;
    if (cursor) {
        sig_settle(target, source, cursor, old, value,
                   change_bound(source->change, target) ? LLG_BOUND_SETTLE : LLG_BOUND_NONE,
                   contents, span);
    } else if (!deferred) {
        sig_settle(target, source, NULL, old, value, LLG_BOUND_PUBLISH, contents, span);
    } else {
        int32_t noted = source && source->change;
        if (LLG_CO_UNLIKELY(source && source->write_walkers)) wait_write_walk(source, target, NULL);
        if (LLG_CO_UNLIKELY(g.comb.direct) && source && !noted)
            comb_mark_readers(source, target, span);
        if (noted) {
            source->change->contents = contents;
            source->change->contents_known = 1;
            if (change_bound(source->change, target))
                defer_bound_markers(target, LLG_DEPENDENCY_BINDING_PACKED);
            int32_t rowless;
            if (contents && !change_marker_defer(contents, &rowless, NULL))
                marker_toggle(contents, rowless);
        } else if (before) {
            if (publish_routes_markers(target, contents))
                (void)change_route_markers(target, before, contents, source);
        } else {
            publish_bound_markers(target, LLG_DEPENDENCY_BINDING_PACKED);
            if (contents) llg_dependency_changed(contents);
        }
    }
    fixed_block_sampled_changed(block, target, old);
    // Timing check terminals only mark their sets; the checks run later in
    // the time step (llg_timing_checks_run).
    if (LLG_CO_UNLIKELY(timing != NULL)) timing_terminals_changed(timing);
    // Watches run last, after every runtime consumer saw the new value; a
    // watch at the check sees a deferred write at its record's check. The
    // consumers can drop the row, so a write outside a turn looks it up again.
    if (LLG_CO_UNLIKELY(watched)) {
        value_watch_notify(target);
        if (!deferred && !cursor) value_watch_checked(wait_source_find(target), target);
    }
}

// `old` must be complete: the first write's record keeps it.
static void sig_publish_changed(sv4_t* target, sv4_t old, sv4_t value) {
    int32_t deferred = change_defer_active;
    llg_wait_source_t* source = deferred ? change_begin(target, &old, 0) : NULL;
    publish_span_t span = publish_span_between(&old, target);
    sig_publish(target, old, value, source, deferred, &old, NULL, &span);
}

// Set while a clocking block publishes its own sampled clockvars. #0 inputs
// update in the Observed region (IEEE 1800-2009 14.13), whose user code is
// otherwise read-only, and `@(cb.x)` waiters must still see the change.
static int32_t clocking_sample_publication;

static void sig_write_as(sv4_t* target, sv4_t value, int32_t deferred) {
    if (region_is_read_only_now(g.current_region) && !clocking_sample_publication) {
        if (region_private_store("signal write")) {
            sv4_copy(target, &value);
            fixed_dense_written(target);
        }
        return;
    }
    if (llg_sv4_width(*target) == llg_sv4_width(value) && sv4_same(*target, value)) return;
#if LLG_SV4_USE_GMP
    // On the compact backend a value of at most 64 bits lives in its
    // descriptor: a copy owns no allocation, so a callback that abandons the
    // writer leaves nothing behind and no registered snapshot is needed.
    if (llg_sv4_width(*target) <= 64 && llg_sv4_width(value) <= 64) {
        llg_value_scope_t* target_pin = value_target_pin(target);
        sv4_t old = SV4_EMPTY;
        sv4_copy(&old, target);
        sv4_copy(target, &value);
        llg_wait_source_t* source = deferred ? change_begin(target, &old, 0) : NULL;
        publish_span_t span = publish_span_between(&old, target);
        sig_publish(target, old, value, source, deferred, &old, NULL, &span);
        if (target_pin) llg_value_scope_end(target_pin);
        return;
    }
#endif
    // Callbacks can finish/disable the writer without returning through here.
    // Heap-backed registered owners survive both suspension and stack discard.
    llg_value_scope_t* target_pin = value_target_pin(target);
    llg_value_scope_t* snapshots = value_scope_begin_private(2);
    sv4_t* owned = llg_value_scope_values(snapshots);
    sv4_copy(&owned[0], &value);
    sv4_copy(&owned[1], target);
    value = owned[0]; /* Borrows the registered snapshot until scope end. */
    sv4_t old = owned[1];
    sv4_copy(target, &value);
    llg_wait_source_t* source = deferred ? change_begin(target, &old, 0) : NULL;
    publish_span_t span = publish_span_between(&old, target);
    sig_publish(target, old, value, source, deferred, &old, NULL, &span);
    llg_value_scope_end(snapshots);
    if (target_pin) llg_value_scope_end(target_pin);
}

static void sig_write(sv4_t* target, sv4_t value) {
    sig_write_as(target, value, change_defer_active);
}

static void sig_write_now(sv4_t* target, sv4_t value) {
    sig_write_as(target, value, 0);
}

// The two values of a one-bit marker: permanent and never changed, so a
// callback that abandons the writer leaves nothing to release.
static sv4_t marker_values[2];

// A marker flips on every change of what it stands for, and sig_write's owned
// snapshots would cost more than the rest of the publication. A marker holding
// a known bit flips in place; anything else takes the general write.
// `rowless` tells that the caller has just found no row for the marker:
// nothing the publication runs before its walk arms a wait, so it skips the
// lookup.
static int32_t marker_flip(sv4_t* marker, int32_t rowless) {
    if (llg_sv4_width(*marker) != 1 || region_is_read_only_now(g.current_region))
        return 0;
    uint32_t old = llg_sv4_state(*marker, 0);
    if (old > 1u) return 0;
    if (!llg_sv4_width(marker_values[0])) {
        marker_values[0] = sv4_from_u64(0u, 1, 0);
        marker_values[1] = sv4_from_u64(1u, 1, 0);
    }
    llg_value_scope_t* target_pin = value_target_pin(marker);
    llg_sv4_set_state(marker, 0, old ^ 1u);
    publish_span_t span = publish_span_whole();
    sig_publish(marker, marker_values[old], marker_values[old ^ 1u],
                rowless ? &wait_source_absent : NULL, 0, NULL, NULL, &span);
    if (target_pin) llg_value_scope_end(target_pin);
    return 1;
}

static int32_t sig_range_same(const sv4_t* target, uint32_t offset,
                          const sv4_t* value) {
    return llg_sv4_range_same(*target, offset, *value);
}

static void sig_range_copy(sv4_t* target, uint32_t offset,
                           const sv4_t* value) {
    llg_sv4_range_copy(target, offset, *value);
}

// Publish a changed slice without cloning the full packed signal. Waiters
// still subscribe to the canonical full-net address: full-value and selected
// dependency checks below read the already-updated target exactly as before.
static int32_t sig_write_ranges(sv4_t* target,
                            uint32_t first_offset, sv4_t first,
                            uint32_t second_offset, sv4_t second,
                            int32_t has_second) {
    int32_t private_store = 0;
    if (region_is_read_only_now(g.current_region)) {
        if (!region_private_store("signal write")) return 0;
        private_store = 1;
    }
    if (!llg_sv4_width(first) || first_offset > llg_sv4_width(*target) ||
        llg_sv4_width(first) > llg_sv4_width(*target) - first_offset ||
        (has_second &&
         (!llg_sv4_width(second) || second_offset > llg_sv4_width(*target) ||
          llg_sv4_width(second) > llg_sv4_width(*target) - second_offset))) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid signal write range");
        abort();
    }
    int32_t first_changed = !sig_range_same(target, first_offset, &first);
    int32_t second_changed = has_second &&
        !sig_range_same(target, second_offset, &second);
    if (!first_changed && !second_changed) return 0;
    if (private_store) {
        if (first_changed) sig_range_copy(target, first_offset, &first);
        if (second_changed) sig_range_copy(target, second_offset, &second);
        fixed_dense_written(target);
        return 0;
    }
    llg_value_scope_t* target_pin = value_target_pin(target);
#if LLG_SV4_USE_GMP
    // One-bit values own no allocation on the compact backend (see
    // sig_write_as), so the snapshots need no registered owner.
    sv4_t edges[2] = {SV4_EMPTY, SV4_EMPTY};
#else
    llg_value_scope_t* snapshots = value_scope_begin_private(2);
    sv4_t* edges = llg_value_scope_values(snapshots);
#endif
    // Every directional packed edge rule consumes only the LSB. Publication
    // has already established that some bit changed, so these stable one-bit
    // snapshots also preserve any-change behavior through nested callbacks.
    // A check compares whole values, so a record is opened before the store.
    int32_t deferred = change_defer_active;
    llg_wait_source_t* source = deferred ? change_begin(target, target, 1) : NULL;
    sv4_replace(&edges[0], sv4_bit_select(*target, 0));
    if (first_changed) sig_range_copy(target, first_offset, &first);
    if (second_changed) sig_range_copy(target, second_offset, &second);
    sv4_replace(&edges[1], sv4_bit_select(*target, 0));
    // Only the bits of the changed ranges can have changed.
    publish_span_t span = {.before = NULL, .after = NULL, .low = UINT32_MAX, .high = 0u};
    if (first_changed) {
        span.low = first_offset;
        span.high = first_offset + llg_sv4_width(first) - 1u;
    }
    if (second_changed) {
        uint32_t second_high = second_offset + llg_sv4_width(second) - 1u;
        if (second_offset < span.low) span.low = second_offset;
        if (second_high > span.high) span.high = second_high;
    }
    sig_publish(target, edges[0], edges[1], source, deferred, NULL, NULL, &span);
#if !LLG_SV4_USE_GMP
    llg_value_scope_end(snapshots);
#endif
    if (target_pin) llg_value_scope_end(target_pin);
    return 1;
}

static int32_t sig_write_range(sv4_t* target, uint32_t offset, sv4_t value) {
    return sig_write_ranges(target, offset, value, 0, (sv4_t)SV4_EMPTY, 0);
}

static void publish_waiters_real(llg_wait_subscription_t* cursor, double* target,
                                 uint64_t serial) {
    llg_wait_t* w;
    while ((w = wait_source_next(cursor)) != NULL) {
        int32_t wake = 0;
        if (w->kind == W_DEPS) {
            llg_wait_expression_payload_t* payload = &w->payload.expression;
            for (int32_t i = 0; i < payload->n; i++) {
                if (payload->dependencies[i].real == target) {
                    wake = 1;
                    break;
                }
            }
        } else if (w->kind == W_EXPR) {
            for (int32_t i = 0; i < w->payload.expression.n; i++) {
                if (expression_update(w, i, NULL, target)) wake = 1;
            }
        } else if (w->kind == W_CHANGE_LOG) {
            wait_change_note((llg_wait_change_log_t*)w, target,
                             LLG_WAIT_CHANGE_WHOLE);
        }
        if (wake && !wait_held_by_suspension(w)) {
            if (LLG_CO_UNLIKELY(w->proc->wait_ordered))
                wait_change_note(w->proc->retained_wait->changes, target,
                                 LLG_WAIT_CHANGE_WHOLE);
            wake_proc_at(w->proc, serial);
        }
    }
}

// Out of line: only models with real storage reach it, and an inlined copy
// in each caller would sit among the packed paths' hot lines.
static LLG_NOINLINE void real_settle(double* target, llg_wait_source_t* source,
                                     llg_wait_subscription_t* cursor) {
    if (cursor) {
        publish_waiters_real(cursor, target, change_cursor_serial(cursor));
    } else if (source) {
        llg_wait_subscription_t own = {0};
        own.source = source;
        wait_subscription_insert(&own, &source->head);
        publish_waiters_real(&own, target, UINT64_MAX);
        wait_subscription_unlink(&own);
    }
    if (LLG_CO_UNLIKELY(g.deferred_triggers)) deferred_trigger_source_change(NULL, target);
    if (cursor) fire_bound_markers(target, LLG_DEPENDENCY_BINDING_REAL, 0);
    else publish_bound_markers(target, LLG_DEPENDENCY_BINDING_REAL);
    if (LLG_CO_UNLIKELY(source && source->checks))
        check_consumers_changed(source, NULL, target, cursor != NULL);
}

// Real equality is bitwise: repeated NaNs with the same payload are
// suppressed, while changes in NaN payload and signed zero are observable.
static void real_write(double* target, double value) {
    if (region_is_read_only_now(g.current_region) && !clocking_sample_publication) {
        if (region_private_store("real write")) {
            *target = value;
            fixed_dense_written(target);
        }
        return;
    }
    double old = *target;
    if (real_same(old, value)) return;
    /* Real locals have stable native owner slots, just like packed descriptors.
     * Keep the slot alive if a callback cancels its receiving process. */
    llg_value_scope_t* target_pin = value_target_pin(target);
    int32_t deferred = change_defer_active;
    llg_wait_source_t* source = deferred ? change_begin_real(target, old) : NULL;
    *target = value;
    fixed_dense_written(target);
    if (g.monitors) llg_monitor_target_changed(target, LLG_FMT_REAL);
#ifdef LLG_WAVEFORM
    llg_wave_changed_real(target);
#endif
    if (!deferred || (source && !source->change)) source = wait_source_find(target);
    int32_t watched = source && source->watchers;
    if (!deferred) {
        real_settle(target, source, NULL);
    } else {
        int32_t noted = source && source->change;
        if (LLG_CO_UNLIKELY(source && source->write_walkers)) wait_write_walk(source, NULL, target);
        if (noted) defer_bound_markers(target, LLG_DEPENDENCY_BINDING_REAL);
        else publish_bound_markers(target, LLG_DEPENDENCY_BINDING_REAL);
    }
    if (LLG_CO_UNLIKELY(llg_native_real_refs_live)) llg_native_ref_real_stored(target);
    if (LLG_CO_UNLIKELY(watched)) {
        value_watch_notify(target);
        if (!deferred) value_watch_checked(wait_source_find(target), target);
    }
    if (target_pin) llg_value_scope_end(target_pin);
}

// A deferred marker toggles once, publishing from its record's cursor.
static void marker_settle(sv4_t* marker, llg_wait_subscription_t* cursor) {
    uint32_t old = llg_sv4_state(*marker, 0);
    if (llg_sv4_width(*marker) != 1 || old > 1u) {
        // A marker not yet holding a known bit takes the general write.
        llg_dependency_changed(marker);
        return;
    }
    if (!llg_sv4_width(marker_values[0])) {
        marker_values[0] = sv4_from_u64(0u, 1, 0);
        marker_values[1] = sv4_from_u64(1u, 1, 0);
    }
    llg_sv4_set_state(marker, 0, old ^ 1u);
    publish_span_t span = publish_span_whole();
    sig_publish(marker, marker_values[old], marker_values[old ^ 1u], NULL, 0, NULL, cursor, &span);
}

// The check of a rowless record that routed markers: as sig_settle, with no
// waiter to walk.
static void rowless_settle(llg_change_t* change, sv4_t* target) {
    sv4_t old = change->before;
    if (change->edge) clocking_edge_note(change->edge, old, *target);
    else clocking_record_edge(target, old, *target);
    clock_consumers_changed(target, old, *target, 1);
    if (LLG_CO_UNLIKELY(g.deferred_triggers)) deferred_trigger_source_change(target, NULL);
    if (change->fires_exact) {
        for (int32_t i = 0; i < 2; i++) {
            llg_change_t* marker = change->fires[i];
            if (marker && marker->serial == change->fires_serial[i]) marker->fire = 1;
        }
    } else {
        if (change_bound(change, target))
            fire_bound_markers(target, LLG_DEPENDENCY_BINDING_PACKED, 0);
        if (change->contents) fire_marker(change->contents);
    }
}

// The check of every record but a packed storage's with a row: history and
// rowless records, real storage and markers.
static LLG_NOINLINE void change_settle_other(llg_change_t* change) {
    llg_wait_subscription_t* cursor = &change->cursor;
    if (change->kind == LLG_CHANGE_ROWLESS) {
        sv4_t* target = (sv4_t*)change->key;
        if (llg_sv4_width(change->before) == llg_sv4_width(*target) &&
            sv4_same(change->before, *target))
            return;
        // A history record (no markers routed) always has its entry.
        if (!change->contents_known) history_settle(change->edge, target, change->before, *target);
        else rowless_settle(change, target);
    } else if (change->kind == LLG_CHANGE_REAL) {
        double* target = (double*)change->key;
        if (!real_same(change->before_real, *target))
            real_settle(target, cursor->source, cursor);
    } else if (change->fire || (change->slot && *change->slot != change->before_handle)) {
        marker_settle((sv4_t*)change->key, cursor);
    }
}

static void change_settle(llg_change_t* change) {
    if (LLG_CO_UNLIKELY(change->kind != LLG_CHANGE_PACKED)) {
        change_settle_other(change);
        return;
    }
    llg_wait_subscription_t* cursor = &change->cursor;
    sv4_t* target = (sv4_t*)change->key;
    if (llg_sv4_width(change->before) == llg_sv4_width(*target) &&
        sv4_same(change->before, *target))
        return;
    int32_t bound = LLG_BOUND_NONE;
    sv4_t* contents = NULL;
    if (change->fires_exact) {
        for (int32_t i = 0; i < 2; i++) {
            llg_change_t* marker = change->fires[i];
            if (marker && marker->serial == change->fires_serial[i]) marker->fire = 1;
        }
    } else {
        if (change_bound(change, target)) bound = LLG_BOUND_FIRE;
        contents = change->contents_known ? change->contents
                                          : fixed_array_contents_marker(target);
    }
    publish_span_t span = publish_span_between(&change->before, target);
    sig_settle(target, cursor->source, cursor, change->before, *target, bound, contents, &span);
}

// Publishes in first-write order, with deferral off: what a walk evaluates or
// triggers publishes at once and so cannot add a record.
// Storage records settle first and marker records after them, so that every
// storage a marker stands for has fired it, whatever the opening order (an
// array's contents marker is shared by its cells). A marker firing a further
// marker whose record already settled toggles it at once (LLG_BOUND_SETTLE).
static void change_flush(void) {
    int32_t deferred = change_defer_active;
    int32_t settling = change_settling;
    change_defer_active = 0;
    change_settling = 1;
    int32_t markers_left = 0;
    for (size_t i = 0; i < g.change_count; i++) {
        llg_change_t* change = g.changes[i];
        if (!change) continue;
        if (change->kind == LLG_CHANGE_MARKER) {
            markers_left = 1;
            continue;
        }
        g.changes[i] = NULL;
        change_settle(change);
        change_close(change);
    }
    for (size_t i = 0; markers_left && i < g.change_count; i++) {
        llg_change_t* change = g.changes[i];
        if (!change) continue;
        g.changes[i] = NULL;
        change_settle(change);
        change_close(change);
    }
    g.change_count = 0;
    change_settling = settling;
    change_defer_active = deferred;
}

// ── Procedural force / release ───────────────────────────────────────────────
