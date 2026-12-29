
// ── Signal writes and waiter scanning ─────────────────────────────────────────




static LLG_OUTLYING void force_dependency_changed(sv4_t* sig, double* real, int32_t is_real);
static void sig_write(sv4_t* target, sv4_t value);
static void sig_write_now(sv4_t* target, sv4_t value);
static int32_t marker_flip(sv4_t* marker, int32_t rowless);
// Passed as the row of a publication whose caller has just found that its
// storage has no row: the publication skips its own lookup. Never read.
static llg_wait_source_t wait_source_absent;
// Passed as the row of a write whose caller has not looked it up. Never read.
static llg_wait_source_t wait_source_unknown;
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
static void change_narrow_promote_all(void);
static inline sv4_t change_narrow_before(const struct llg_change_narrow* narrow);
// Set while a check settles deferred changes (change_flush).
static int32_t change_settling;
static LLG_NOINLINE int32_t publish_deps_wake(llg_wait_expression_payload_t* payload,
                                          sv4_t* target);

enum {
    LLG_DEPENDENCY_INITIAL_BINDINGS = 64u,
};

// Linear probing, at most half full: a lookup of storage without bindings
// reads index entries only. `hash` is address_hash(key).
static llg_dependency_slot_t* dependency_slot(const void* key, size_t hash) {
    size_t mask = llg_dependency_index_capacity - 1;
    size_t slot = hash & mask;
    while (llg_dependency_index[slot].key && llg_dependency_index[slot].key != key)
        slot = (slot + 1) & mask;
    return &llg_dependency_index[slot];
}

// The index entry of a storage the filter passed; out of line, since nearly
// every write stops at the filter.
static LLG_NOINLINE llg_dependency_binding_t* dependency_key_probe(const void* key) {
    return dependency_slot(key, address_hash(key))->first;
}

// The bindings of `key`, of every kind, or NULL. Every write without a
// record asks this, and nearly every such storage has no binding: the filter
// answers that from one bit, and only a set bit probes the index.
LLG_CO_INLINE llg_dependency_binding_t* dependency_key_head(const void* key) {
    if (!llg_dependency_index_capacity || !address_filter_maybe(&llg_dependency_filter, key))
        return NULL;
    return dependency_key_probe(key);
}

// Whether `key` has a binding of `kind`. Inlined: the common write's key has
// no entry, and it tests that without a call.
LLG_CO_INLINE int32_t dependency_bound(const void* key, uint8_t kind) {
    for (const llg_dependency_binding_t* binding = dependency_key_head(key); binding;
         binding = binding->key_next) {
        if (binding->kind == kind) return 1;
    }
    return 0;
}

// The index grows once the bindings reach half its capacity. Growth relinks
// each storage's bindings oldest first from the owning list, and later ones
// go in front. Marker toggles, and so wake order, follow this walk order:
// changing the growth points or the rule changes what models print. The
// filter is rebuilt with the index.
static void dependency_index_reserve(void) {
    size_t count = llg_dependency_index_capacity / 2;
    if (llg_dependency_binding_count < count) return;
    if (!count) count = LLG_DEPENDENCY_INITIAL_BINDINGS;
    while (count <= llg_dependency_binding_count) {
        if (count > SIZE_MAX / 4 / sizeof(llg_dependency_slot_t))
            llg_fatal_allocation("dependency binding index", count,
                                 2 * sizeof(llg_dependency_slot_t));
        count *= 2;
    }
    free(llg_dependency_index);
    llg_dependency_index = (llg_dependency_slot_t*)llg_checked_calloc(
        count * 2, sizeof(*llg_dependency_index), "dependency binding index");
    llg_dependency_index_capacity = count * 2;
    address_filter_reset(&llg_dependency_filter, count * 2, "dependency binding filter");
    for (llg_dependency_binding_t* binding = llg_dependency_bindings;
         binding; binding = binding->next) {
        llg_dependency_slot_t* slot = dependency_slot(binding->key, address_hash(binding->key));
        slot->key = binding->key;
        binding->key_next = slot->first;
        slot->first = binding;
        address_filter_set(&llg_dependency_filter, binding->key);
    }
}

// Advances with every new binding, so a change record can cache whether its
// storage has bound markers (change_bound).
static uint64_t dependency_bind_epoch;

static void dependency_bind(const void* key, uint8_t kind, sv4_t* dependency,
                            const char* what) {
    for (llg_dependency_binding_t* binding = dependency_key_head(key);
         binding; binding = binding->key_next) {
        if (binding->kind == kind && binding->dependency == dependency) return;
    }
    dependency_index_reserve();
    llg_dependency_binding_t* binding = (llg_dependency_binding_t*)llg_checked_malloc(
        1, sizeof(*binding), what);
    binding->key = key;
    binding->kind = kind;
    binding->dependency = dependency;
    binding->next = llg_dependency_bindings;
    llg_dependency_bindings = binding;
    llg_dependency_slot_t* slot = dependency_slot(key, address_hash(key));
    slot->key = key;
    binding->key_next = slot->first;
    slot->first = binding;
    address_filter_set(&llg_dependency_filter, key);
    ++llg_dependency_binding_count;
    ++dependency_bind_epoch;
    ++comb_observer_epoch;
    if (LLG_CO_UNLIKELY(g.change_narrows)) change_narrow_promote_all();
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

static LLG_HOT int32_t ev_matches(sv4_t old, sv4_t new, int32_t kind) {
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

/* Publication precedes callbacks and wait registration. Clocking drives and ##0
 * may query a descriptor after its edge, so such descriptors are registered before
 * any process runs (llg_rt_clocking_history_signal). Only registered descriptors
 * are recorded; ordinary waits, sampled inputs and `.triggered` never read this
 * table. Occurrence flags are stamped with their time step, so they expire without
 * a pass at time advance. Registered sequence clocks keep cumulative directional
 * ticks, since same-clock delays subtract ticks across slots. Entries persist until
 * their owner forgets them: scoped descriptors at final owner release (not lexical
 * exit, since an NBA may still retain them), and external owners before freeing or
 * reusing a descriptor. Equality is pointer identity, never payload or ordering of
 * unrelated pointers; the list owns entries and the index borrows them. */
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
    address_filter_reset(&g.clocking_filter, capacity, "clocking history filter");
    for (llg_clocking_edge_t* edge = g.clocking_edges; edge; edge = edge->next) {
        size_t slot = clocking_edge_hash(edge->signal) & (capacity - 1);
        while (index[slot]) slot = (slot + 1) & (capacity - 1);
        index[slot] = edge;
        address_filter_set(&g.clocking_filter, edge->signal);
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

// Most writes stop at the count or filter test of find_clocking_edge, which
// is inlined into every write; only a key the filter passes probes.
static LLG_WARM LLG_NOINLINE llg_clocking_edge_t* clocking_edge_probe(sv4_t* signal) {
    return g.clocking_index[clocking_edge_slot(signal)];
}

LLG_CO_INLINE llg_clocking_edge_t* find_clocking_edge(sv4_t* signal) {
    if (!g.clocking_count || !signal || !address_filter_maybe(&g.clocking_filter, signal))
        return NULL;
    return clocking_edge_probe(signal);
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
    address_filter_set(&g.clocking_filter, signal);
    ++g.clocking_count;
    ++comb_observer_epoch;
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
static LLG_WARM void clocking_advance_time(void) {
    if (!g.clocking_count) {
        free(g.clocking_index);
        g.clocking_index = NULL;
        address_filter_release(&g.clocking_filter);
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
                if (source && source->narrow_open) {
                    sv4_t before = change_narrow_before(source->narrow);
                    int32_t occurred = ev_matches(before, *srcs[i].sig, srcs[i].kind);
                    llg_nv_descriptor_end(&before);
                    if (occurred) return 1;
                }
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

static LLG_WARM int32_t expression_update(llg_wait_t* wait, int32_t index, sv4_t* sig,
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
static LLG_WARM void expression_gate_latch(llg_wait_t* wait, int32_t index, sv4_t* sig,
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
// A write in a process turn or NBA commit stores at once and runs the per-write
// consumers; what depends on the change waits for a check, which compares the
// first pre-write value with the current one (only the first and last values
// count). The check runs `sig_settle`/`real_settle`: clock history, clocking
// drives, sampled and assertion clocks, waiters, deferred triggers and change
// markers. Writes outside both (startup, region callbacks, net settling), other
// change markers, strings and containers publish at once. A write nothing
// depends on opens no record.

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
    for (llg_dependency_binding_t* binding = dependency_key_head(target);
         binding; binding = binding->key_next) {
        if (binding->kind != kind || change_marker_is_reference(binding->dependency))
            continue;
        if (wait_source_observed(wait_source_find(binding->dependency))) return 1;
    }
    return 0;
}

// Records whose `before` is wide go to the list of its word count (one per
// wide class, value/class.h), so that a write of a wide value takes a record
// that already holds limbs of its size; every other record goes to
// `change_free`. Bit `words - 1` of `change_free_wide_used` marks a nonempty
// list, so a take that misses its own list looks for another only when one
// holds a record.
_Static_assert(LLG_CLASS_WIDE_MAX_BITS / 64u <= 64u, "a bit per wide free list");

static void change_give_wide(llg_change_t* change, size_t words) {
    change->cursor.next = (llg_wait_subscription_t*)g.change_free_wide[words];
    g.change_free_wide[words] = change;
    g.change_free_wide_used |= UINT64_C(1) << (words - 1u);
}

static llg_change_t* change_take_wide(size_t words) {
    llg_change_t* change = g.change_free_wide[words];
    g.change_free_wide[words] = (llg_change_t*)change->cursor.next;
    if (!g.change_free_wide[words]) g.change_free_wide_used &= ~(UINT64_C(1) << (words - 1u));
    return change;
}

// A recycled record when the take's own list is empty: from any other list,
// so that the records never outnumber those once open together, as with one
// list. Out of line: the take of a record from its own list stays small.
static LLG_NOINLINE llg_change_t* change_reuse(void) {
    llg_change_t* change = g.change_free;
    if (change) {
        g.change_free = (llg_change_t*)change->cursor.next;
        return change;
    }
    if (g.change_free_wide_used) {
        size_t any = 1;
        while (!(g.change_free_wide_used >> (any - 1u) & 1u)) ++any;
        return change_take_wide(any);
    }
    return llg_checked_calloc(1, sizeof(*change), "value change");
}

static LLG_NOINLINE void change_grow(void) {
    size_t capacity = g.change_capacity ? g.change_capacity * 2 : 16;
    llg_change_entry_t* grown = llg_checked_malloc(capacity, sizeof(*grown), "value changes");
    if (g.change_count) memcpy(grown, g.changes, g.change_count * sizeof(*grown));
    free(g.changes);
    g.changes = grown;
    g.change_capacity = capacity;
}

// Appends a record to the records of this check, in first-write order.
static inline void change_push(llg_change_entry_t entry) {
    if (LLG_CO_UNLIKELY(g.change_count == g.change_capacity)) change_grow();
    g.changes[g.change_count++] = entry;
}

// The record of an entry of g.changes that is no narrow record, else NULL.
static inline llg_change_t* change_entry_full(llg_change_entry_t entry) {
    return entry & LLG_CHANGE_ENTRY_NARROW ? NULL : (llg_change_t*)entry;
}

// The narrow record of an entry of g.changes, else NULL.
static inline llg_change_narrow_t* change_entry_narrow(llg_change_entry_t entry) {
    return entry & LLG_CHANGE_ENTRY_NARROW
               ? (llg_change_narrow_t*)(entry & ~LLG_CHANGE_ENTRY_NARROW)
               : NULL;
}

// A record for a value of `width` bits (0: no packed value).
static LLG_HOT llg_change_t* change_take(llg_change_kind_t kind, uint32_t width) {
    llg_change_t* change;
    if (LLG_CO_LIKELY(width <= 64u)) {
        change = g.change_free;
        if (LLG_CO_LIKELY(change != NULL)) g.change_free = (llg_change_t*)change->cursor.next;
        else change = change_reuse();
    } else if (LLG_CW_WORDS(width) <= LLG_CLASS_WIDE_MAX_BITS / 64u &&
               g.change_free_wide[LLG_CW_WORDS(width)]) {
        change = change_take_wide(LLG_CW_WORDS(width));
    } else {
        change = change_reuse();
    }
    change->kind = kind;
    change->fire = 0;
    change->edge = NULL;
    change->owner = NULL;
    change->bind_epoch = UINT64_MAX;
    change->contents_known = 0;
    change->fires_exact = 0;
    change->comb_marked = 0;
    change->comb_writer = g.comb.evaluating;
    change->serial = ++g.change_serial;
    change->index = g.change_count;
    change_push((llg_change_entry_t)(uintptr_t)change);
    return change;
}

static LLG_HOT void change_attach(llg_change_t* change, llg_wait_source_t* source) {
    ++g.change_rows;
    change->key = source->key;
    change->cursor.source = source;
    change->cursor.wait = NULL;
    wait_subscription_insert(&change->cursor, &source->head);
    source->change = change;
}

// The narrow record whose cursor `cursor` is, else NULL (a cursor of an
// llg_change_t, the first member of both).
static inline const llg_change_narrow_t* change_cursor_narrow(
    const llg_wait_subscription_t* cursor) {
    const llg_wait_source_t* row = cursor->source;
    return row->narrow_open && cursor == &row->narrow->cursor ? row->narrow : NULL;
}

// The serial of the record whose check walks from `cursor`: a check passes
// the cursor of its record.
static inline uint64_t change_cursor_serial(const llg_wait_subscription_t* cursor) {
    const llg_change_narrow_t* narrow = change_cursor_narrow(cursor);
    return narrow ? narrow->serial : ((const llg_change_t*)(const void*)cursor)->serial;
}

static llg_change_t* change_open(llg_wait_source_t* source, llg_change_kind_t kind,
                                 uint32_t width) {
    llg_change_t* change = change_take(kind, width);
    change_attach(change, source);
    return change;
}

// Unlinking the cursor may free the row. `before` keeps its limbs for the next
// record of the same width: most writes need no allocation.
static LLG_HOT void change_close(llg_change_t* change) {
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
    uint32_t width = llg_sv4_width(change->before);
    if (LLG_CO_UNLIKELY(width > 64u) && LLG_CW_WORDS(width) <= LLG_CLASS_WIDE_MAX_BITS / 64u) {
        change_give_wide(change, LLG_CW_WORDS(width));
        return;
    }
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
static LLG_HOT llg_change_t* change_find_unrowed(const void* target) {
    if (LLG_CO_LIKELY(!g.change_unrowed)) return NULL;
    for (llg_dependency_binding_t* binding = dependency_key_head(target);
         binding; binding = binding->key_next) {
        if (binding->kind != LLG_DEPENDENCY_BINDING_PACKED) continue;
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

// ── Narrow records ──────────────────────────────────────────────────────────
//
// A packed storage of at most 64 bits whose row needs nothing of a record but
// the value before, a cursor and a serial keeps one llg_change_narrow_t from
// its first record on, until the row is freed (memory on use): a deferred
// write opens it with a few stores into one line (change_narrow_open), and
// the check settles it like the record of a packed storage with a row
// (change_settle_narrow; sig_settle with its cursor and serial), so the
// waiters, the members' marks and every consumer of the check see what a
// full record gives them. A row needs a full record when its storage has
// bound markers or a contents marker (routed at the write, fired at the
// check), is a late cell (settled in two parts), has write walkers or value
// watches (VPI value-change callbacks, coverage), or has a rowless record of
// this turn to move onto the row (change_open_packed). A marker bound, an
// array marked or a watch added while narrow records are open makes them
// full records first, in place (change_narrow_promote, _all), so later
// writes and the check see what a full record gives them. Records come from
// blocks of lines and go back to g.change_narrow_free with their row.

static LLG_NOINLINE llg_change_narrow_t* change_narrow_cut(void) {
    enum { LLG_CHANGE_NARROW_BLOCK = 64u };
    _Static_assert(sizeof(llg_change_narrow_t) <= LLG_CHANGE_NARROW_ALIGN,
                   "a narrow record fits one line");
    uint8_t* block = (uint8_t*)llg_checked_calloc(LLG_CHANGE_NARROW_BLOCK + 1u,
                                                  LLG_CHANGE_NARROW_ALIGN, "narrow value changes");
    *(void**)block = g.change_narrow_blocks;
    g.change_narrow_blocks = block;
    uintptr_t first = ((uintptr_t)block + sizeof(void*) + LLG_CHANGE_NARROW_ALIGN - 1u) &
                      ~(uintptr_t)(LLG_CHANGE_NARROW_ALIGN - 1u);
    uint8_t* at = block + (first - (uintptr_t)block);
    for (uint32_t i = 1; i < LLG_CHANGE_NARROW_BLOCK; i++) {
        llg_change_narrow_t* spare = (llg_change_narrow_t*)(void*)(at + i * LLG_CHANGE_NARROW_ALIGN);
        spare->cursor.next = (llg_wait_subscription_t*)g.change_narrow_free;
        g.change_narrow_free = spare;
    }
    return (llg_change_narrow_t*)(void*)at;
}

static void change_narrow_blocks_release(void) {
    while (g.change_narrow_blocks) {
        void* next = *(void**)g.change_narrow_blocks;
        free(g.change_narrow_blocks);
        g.change_narrow_blocks = next;
    }
    g.change_narrow_free = NULL;
}

// The narrow record `row` keeps, given to it now if it has none.
static LLG_NOINLINE llg_change_narrow_t* change_narrow_attach(llg_wait_source_t* row) {
    llg_change_narrow_t* narrow = g.change_narrow_free;
    if (narrow) g.change_narrow_free = (llg_change_narrow_t*)(void*)narrow->cursor.next;
    else narrow = change_narrow_cut();
    narrow->cursor = (llg_wait_subscription_t){0};
    narrow->cursor.source = row;
    row->narrow = narrow;
    return narrow;
}

// Whether a deferred write of `target`, whose row is `row`, with the value
// `before` before it, may open the row's narrow record (above).
static inline int32_t change_narrow_fits(const llg_wait_source_t* row, const sv4_t* target,
                                         const sv4_t* before) {
    uint32_t width = llg_sv4_width(*target);
    return width - 1u < 64u && llg_sv4_width(*before) == width && !row->late &&
           !row->write_walkers && !row->watchers &&
           !dependency_bound(target, LLG_DEPENDENCY_BINDING_PACKED) &&
           !(fixed_marked_arrays && fixed_marked_written(target));
}

static LLG_HOT void change_narrow_open(llg_wait_source_t* row, const sv4_t* target,
                                       const sv4_t* before) {
#ifdef LLG_CO_DEBUG
    if (row->change || row->narrow_open || row->key != target) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "narrow change record on a row with a record");
        abort();
    }
#endif
    llg_change_narrow_t* narrow = row->narrow;
    if (LLG_CO_UNLIKELY(narrow == NULL)) narrow = change_narrow_attach(row);
    // The shape only feeds LLG_CO_DEBUG's check of the read.
    (void)target;
    narrow->before_a = LLG_NV_A(before, llg_sv4_width(*target), llg_sv4_signed(*target));
    narrow->before_b = LLG_NV_B(before, llg_sv4_width(*target), llg_sv4_signed(*target));
    narrow->serial = ++g.change_serial;
    narrow->comb_writer = g.comb.evaluating;
    narrow->index = (uint32_t)g.change_count;
    row->narrow_open = 1;
    row->narrow_marked = 0;
    wait_subscription_insert(&narrow->cursor, &row->head);
    ++g.change_rows;
    ++g.change_narrows;
    change_push((llg_change_entry_t)(uintptr_t)narrow | LLG_CHANGE_ENTRY_NARROW);
}

// The value before of an open narrow record, as a descriptor of its
// storage's shape; llg_nv_descriptor_end releases it.
static inline sv4_t change_narrow_before(const llg_change_narrow_t* narrow) {
    const sv4_t* target = (const sv4_t*)narrow->cursor.source->key;
    return llg_nv_descriptor(narrow->before_a, narrow->before_b, llg_sv4_width(*target),
                             llg_sv4_signed(*target));
}

// Unlinking the cursor may free the row, which takes the record back.
static LLG_HOT void change_close_narrow(llg_change_narrow_t* narrow) {
    narrow->cursor.source->narrow_open = 0;
    --g.change_rows;
    --g.change_narrows;
    wait_subscription_unlink(&narrow->cursor);
}

// The open narrow record of `row` as an llg_change_t in its place: the same
// position among the subscribers, serial, place in g.changes, value before
// and marks.
// A record the check is settling now has left g.changes: its check runs
// every consumer the row has by then, as a full record's would.
static LLG_COLD LLG_NOINLINE void change_narrow_promote(llg_wait_source_t* row) {
    llg_change_narrow_t* narrow = row->narrow;
    if (narrow->index >= g.change_count ||
        g.changes[narrow->index] !=
            ((llg_change_entry_t)(uintptr_t)narrow | LLG_CHANGE_ENTRY_NARROW))
        return;
    llg_change_t* change = change_take(LLG_CHANGE_PACKED, llg_sv4_width(*(const sv4_t*)row->key));
    --g.change_count;
    change->index = narrow->index;
    g.changes[narrow->index] = (llg_change_entry_t)(uintptr_t)change;
    change->serial = narrow->serial;
    change->comb_writer = narrow->comb_writer;
    change->comb_marked = row->narrow_marked;
    change->key = row->key;
    change->cursor.source = row;
    change->cursor.wait = NULL;
    wait_subscription_insert(&change->cursor, narrow->cursor.prev_link);
    sv4_t before = change_narrow_before(narrow);
    change_save_before(change, &before);
    llg_nv_descriptor_end(&before);
    row->change = change;
    row->narrow_open = 0;
    --g.change_narrows;
    // The new cursor keeps the row.
    wait_subscription_unlink(&narrow->cursor);
}

static LLG_COLD LLG_NOINLINE void change_narrow_promote_all(void) {
    for (size_t i = 0; g.change_narrows && i < g.change_count; i++) {
        llg_change_narrow_t* narrow = change_entry_narrow(g.changes[i]);
        if (narrow) change_narrow_promote(narrow->cursor.source);
    }
}

// Whether `row` has no open record, or one every write of which was a
// member's store that marked the members reading the storage.
static inline uint8_t change_row_marked(const llg_wait_source_t* row) {
    if (row->narrow_open) return row->narrow_marked;
    return (uint8_t)(!row->change || row->change->comb_marked);
}

// Sets comb_marked of the open record of `row`, if any.
static inline void change_row_mark(llg_wait_source_t* row, uint8_t marked) {
    if (row->narrow_open) row->narrow_marked = marked;
    else if (row->change) row->change->comb_marked = marked;
}

// Whether packed markers are bound to the record's storage: looked up once
// per record unless a binding was added since.
static LLG_HOT int32_t change_bound(llg_change_t* change, const void* key) {
    if (change->bind_epoch != dependency_bind_epoch) {
        change->bind_epoch = dependency_bind_epoch;
        change->bound = (uint8_t)dependency_bound(key, LLG_DEPENDENCY_BINDING_PACKED);
    }
    return change->bound;
}

// The record of a packed storage something waits on now. A rowless record
// opened by an earlier write of this turn moves to the row, keeping its
// before value, so that the storage keeps one record.
// `source` is the storage's row, or NULL when it has none.
// A row of its own for a narrow storage (change_narrow_fits) opens the
// row's narrow record instead, unless a rowless record moves.
static LLG_HOT llg_wait_source_t* change_open_packed(llg_wait_source_t* source,
                                                     sv4_t* target, const sv4_t* before) {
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
        if (!source) source = wait_source_insert(target);
        moved->kind = LLG_CHANGE_PACKED;
        change_attach(moved, source);
    } else if (source && change_narrow_fits(source, target, before)) {
        change_narrow_open(source, target, before);
    } else {
        if (!source) source = wait_source_insert(target);
        change_save_before(change_open(source, LLG_CHANGE_PACKED, llg_sv4_width(*before)), before);
    }
    return source;
}

// Called before a deferred packed write stores, or with the old value after
// it. Returns the row, whose `change` or `narrow_open` tells whether a check
// will settle it.
// `eager` also opens the record for waited bound markers and array contents
// markers; otherwise sig_publish opens it while it routes them (one pass over
// the bindings instead of two). A storage that only clocking history observes
// gets a history record, kept on its history entry: no row is created and
// freed per write.
// `source` is the storage's row, or NULL when it has none.
static LLG_HOT llg_wait_source_t* change_begin_at(sv4_t* target, const sv4_t* before, int32_t eager,
                                                  llg_wait_source_t* source) {
    if (source && (source->change || source->narrow_open)) return source;
    if (wait_source_observed(source) || g.deferred_triggers ||
        (eager && (dependency_bindings_waited(target, LLG_DEPENDENCY_BINDING_PACKED) ||
                   fixed_array_contents_waited(target))))
        return change_open_packed(source, target, before);
    llg_clocking_edge_t* edge = find_clocking_edge(target);
    if (edge && !edge->change) {
        llg_change_t* change = change_take(LLG_CHANGE_ROWLESS, llg_sv4_width(*before));
        change->key = target;
        change->edge = edge;
        edge->change = change;
        change_save_before(change, before);
    }
    return source;
}

static llg_wait_source_t* change_begin(sv4_t* target, const sv4_t* before, int32_t eager) {
    return change_begin_at(target, before, eager, wait_source_find(target));
}

// A marker with a waiter toggles at the check, so its record's cursor leaves out
// waiters armed after this write. Returns NULL for a marker nothing waits on,
// which toggles at once, and for a reference marker, which carries the stored
// value and runs at the write. Markers bound to further markers count only their
// own waiters (LLG_BOUND_SETTLE). `rowless`/`opened` report a missing row or a new
// record so that the caller skips a second lookup.
static llg_change_t* change_marker_defer(sv4_t* marker, int32_t* rowless, int32_t* opened) {
    llg_wait_source_t* source = wait_source_find(marker);
    if (LLG_CO_UNLIKELY(source && source->narrow_open)) change_narrow_promote(source);
    if (rowless) *rowless = source == NULL;
    if (opened) *opened = 0;
    if (source && source->change)
        return source->change->kind == LLG_CHANGE_MARKER ? source->change : NULL;
    if (!(g.deferred_triggers || wait_source_observed(source)) ||
        change_marker_is_reference(marker))
        return NULL;
    if (!source) source = wait_source_get(marker);
    llg_change_t* change = change_open(source, LLG_CHANGE_MARKER, 0);
    change->slot = NULL;
    change->fire = 0;
    if (opened) *opened = 1;
    return change;
}

// Toggles a marker now; `rowless` as for marker_flip. Only storage bound to
// markers gets here: out of line, so the write paths that test for that stay
// as small as they are.
static LLG_NOINLINE void marker_toggle(sv4_t* marker, int32_t rowless) {
    if (!(rowless && marker_flip(marker, 1))) llg_dependency_changed(marker);
}

// A deferred write of storage bound to markers: those with a record wait for
// the storage's own check, the others toggle now.
static void defer_bound_markers(const void* target, uint8_t kind) {
    for (llg_dependency_binding_t* binding = dependency_key_head(target);
         binding; binding = binding->key_next) {
        if (binding->kind != kind) continue;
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
// A marker whose record is open toggles at its check. Out of line, as
// marker_toggle.
static LLG_NOINLINE void fire_marker(sv4_t* marker) {
    llg_wait_source_t* source = wait_source_find(marker);
    if (source && source->change && source->change->kind == LLG_CHANGE_MARKER)
        source->change->fire = 1;
}

static void fire_bound_markers(const void* target, uint8_t kind, int32_t toggle_rest) {
    for (llg_dependency_binding_t* binding = dependency_key_head(target);
         binding; binding = binding->key_next) {
        if (binding->kind != kind) continue;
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
        change_open(source, LLG_CHANGE_REAL, 0)->before_real = before;
    }
    return source;
}

static void change_forget_history(llg_clocking_edge_t* edge) {
    g.changes[edge->change->index] = 0;
    change_close(edge->change);
}

// Storage that ends before its check has nothing left to publish. Value
// scopes forget every value they release, mostly temporaries, while a turn
// has records open: a few records are scanned instead of a row lookup.
static void change_forget(const void* key) {
    llg_change_t* change = NULL;
    llg_change_narrow_t* narrow = NULL;
    if (g.change_count <= 8) {
        for (size_t i = 0; i < g.change_count; i++) {
            llg_change_narrow_t* open_narrow = change_entry_narrow(g.changes[i]);
            llg_change_t* open = change_entry_full(g.changes[i]);
            if (open_narrow && open_narrow->cursor.source->key == key) {
                narrow = open_narrow;
                break;
            }
            if (open && open->key == key) {
                change = open;
                break;
            }
        }
    } else {
        llg_wait_source_t* source = wait_source_find(key);
        if (source) {
            change = source->change;
            if (source->narrow_open) narrow = source->narrow;
        }
        if (!change && !narrow) change = change_find_unrowed(key);
    }
    if (narrow) {
        g.changes[narrow->index] = 0;
        change_close_narrow(narrow);
        return;
    }
    if (!change) return;
    g.changes[change->index] = 0;
    change_close(change);
}

static void changes_release(void) {
    for (size_t i = 0; i < g.change_count; i++) {
        llg_change_narrow_t* narrow = change_entry_narrow(g.changes[i]);
        if (narrow) change_close_narrow(narrow);
        else if (g.changes[i]) change_close(change_entry_full(g.changes[i]));
    }
    g.change_count = 0;
    free(g.changes);
    g.changes = NULL;
    g.change_capacity = 0;
    for (size_t words = 0; words <= LLG_CLASS_WIDE_MAX_BITS / 64u; ++words) {
        llg_change_t** list = words ? &g.change_free_wide[words] : &g.change_free;
        while (*list) {
            llg_change_t* next = (llg_change_t*)(*list)->cursor.next;
            sv4_destroy(&(*list)->before);
            free(*list);
            *list = next;
        }
    }
    g.change_free_wide_used = 0;
}

// Ordered waits see each write in the order of the writes (S3-D5), bit by bit
// on one vector, so they log and wake here and find nothing new at the check.
// Gate-at-write waits latch their qualifiers here and wake at the check.
// Nothing here unlinks a membership: a woken ordered wait keeps its retained
// memberships in place (they point at its log), and latching only evaluates
// effect-free callbacks. So the walk needs no cursor.
static LLG_HOT void wait_write_walk(llg_wait_source_t* source, sv4_t* sig, double* real) {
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
static LLG_HOT LLG_NOINLINE int32_t publish_events_wake(llg_wait_expression_payload_t* payload,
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

// A dependency list (`@*` and inferred sensitivity): a whole dependency
// changes on every publication, a selected one when its bits changed.
static LLG_HOT LLG_NOINLINE int32_t publish_deps_wake(llg_wait_expression_payload_t* payload,
                                                  sv4_t* target) {
    int32_t wake = 0;
    for (int32_t i = 0; i < payload->n; i++) {
        const llg_wait_dependency_t* dependency = &payload->dependencies[i];
        if (dependency->sig == target) {
            if (dependency->width) {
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
// `serial` is the serial of the change record being checked, whose cursor
// `cursor` is, or UINT64_MAX for a publication outside a record. `old` is
// the value before the change; only the combinational members' subscription
// reads more than its LSB, and only when it has the width of `target`.
static LLG_HOT LLG_NOINLINE void publish_waiters_packed(llg_wait_subscription_t* cursor,
                                                        sv4_t* target, const sv4_t* old,
                                                        uint64_t serial) {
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
            wake = publish_deps_wake(&w->payload.expression, target);
        } else if (w->kind == W_EXPR) {
            for (int32_t i = 0; i < w->payload.expression.n; i++) {
                if (expression_update(w, i, target, NULL)) wake = 1;
            }
        } else if (w->kind == W_COMB) {
            comb_published(cursor, target, old, serial);
        } else if (w->kind != W_MIXED || w->payload.rare) {
            wake = publish_waiter_rare(w, target);
        }
        if (wake && !wait_held_by_suspension(w)) wake_proc_at(w->proc, serial);
    }
}

static void publish_bound_markers(const void* target, uint8_t kind) {
    for (llg_dependency_binding_t* binding = dependency_key_head(target);
         binding; binding = binding->key_next) {
        if (binding->kind == kind) llg_dependency_changed(binding->dependency);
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
    ++comb_observer_epoch;
    users->signal = signal;
    address_index_insert(&g.clock_signals, users, offsetof(llg_clock_signal_t, signal));
    users->next = g.clock_signal_records;
    g.clock_signal_records = users;
    return users;
}

// Note that the assertion at `position` of g.assertion_hot consumes `edge`
// events of `signal`. The positions stay ascending and unique: an extra clock
// can be added to an assertion after later assertions took the same signal.
static void clock_signal_add_assertion(const sv4_t* signal, size_t position, int32_t edge) {
    llg_clock_signal_t* users = clock_signal_get(signal);
    users->assertion_edges |= (uint8_t)(1u << edge);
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
        free(g.clock_signal_records->batches);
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
    llg_clock_signal_t* users =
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
LLG_CO_INLINE void sig_settle(sv4_t* target, llg_wait_source_t* source,
                              llg_wait_subscription_t* cursor, sv4_t old, sv4_t value,
                              int32_t bound, sv4_t* contents) {
    if (LLG_CO_UNLIKELY(g.clocking_count != 0)) clocking_record_edge(target, old, value);
    clock_consumers_changed(target, old, value, cursor != NULL);
    if (cursor) {
        publish_waiters_packed(cursor, target, &old, change_cursor_serial(cursor));
    } else if (source) {
        llg_wait_subscription_t own = {0};
        own.source = source;
        wait_subscription_insert(&own, &source->head);
        publish_waiters_packed(&own, target, &old, UINT64_MAX);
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

// Routes the markers bound to a deferred write's storage, and its contents
// marker, when its row holds no record: waited-on markers get one (with `before`),
// others toggle at once. Returns whether the storage now has a record. Storage
// without a row has no waiter to walk, so its record is rowless and found again
// through its clocking history entry or `owner`; storage whose waited markers all
// have records opened by other storage takes a row.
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

static LLG_WARM LLG_NOINLINE int32_t change_route_markers(sv4_t* target, const sv4_t* before,
                                                      sv4_t* contents, llg_wait_source_t* row) {
    llg_route_t route = {{NULL, NULL}, {NULL, NULL}, NULL, 0, 0};
    int32_t bound = 0;
    for (llg_dependency_binding_t* binding = dependency_key_head(target);
         binding; binding = binding->key_next) {
        if (binding->kind != LLG_DEPENDENCY_BINDING_PACKED) continue;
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
        storage = change_take(LLG_CHANGE_ROWLESS, llg_sv4_width(*before));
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
// binding of its own. The common write has neither and makes no call.
LLG_CO_INLINE int32_t publish_routes_markers(const void* target, const sv4_t* contents) {
    return contents != NULL || dependency_bound(target, LLG_DEPENDENCY_BINDING_PACKED);
}

// `source` is the row after change_begin for a deferred write, else unused.
// `before`, when given, is the complete value before the write: with it a
// record can still open here for waited markers (change_route_markers).
// `cursor`, for a marker's check (marker_settle), is its record's: the
// publication then runs at once from that cursor.
static LLG_HOT void sig_publish(sv4_t* target, sv4_t old, sv4_t value,
                                llg_wait_source_t* source, int32_t deferred,
                                const sv4_t* before, llg_wait_subscription_t* cursor) {
    // Each per-write consumer below is predicted absent, so that a write
    // runs its tests on a few lines and the consumers sit behind them.
    if (LLG_CO_UNLIKELY(g.sampled != NULL)) sampled_record_write(target);
    if (LLG_CO_UNLIKELY(deferred && g.sampled_edge_gates))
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
    else if (!deferred || (source && !source->change && !source->narrow_open))
        source = wait_source_find(target);
    int32_t watched = source && source->watchers;
    llg_timing_watch_t* timing = source ? source->timing : NULL;
    if (cursor) {
        sig_settle(target, source, cursor, old, value,
                   change_bound(source->change, target) ? LLG_BOUND_SETTLE : LLG_BOUND_NONE,
                   contents);
    } else if (!deferred) {
        sig_settle(target, source, NULL, old, value, LLG_BOUND_PUBLISH, contents);
    } else {
        int32_t noted = source && source->change;
        if (LLG_CO_UNLIKELY(source && source->write_walkers)) wait_write_walk(source, target, NULL);
        if (source && source->narrow_open) {
            // As below: a storage with a narrow record routes no markers.
            source->narrow_marked = 0;
        } else if (noted) {
            // A member's store sets it again after this write
            // (comb_store_published); any other write leaves the check to
            // mark the members that read the storage.
            source->change->comb_marked = 0;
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
    sig_publish(target, old, value, source, deferred, &old, NULL);
}

// Set while a clocking block publishes its own sampled clockvars. #0 inputs
// update in the Observed region (IEEE 1800-2009 14.13), whose user code is
// otherwise read-only, and `@(cb.x)` waiters must still see the change.
static int32_t clocking_sample_publication;

// Words of the snapshots of a write of a value wider than 64 bits, pooled by
// power-of-two size class, so that such a write allocates nothing once its
// class holds a buffer. A buffer is taken for one write and given back after
// it; a callback that never returns (a DPI guard's jump) leaves it out of the
// pool, and llg_rt_cleanup frees every buffer through `all`.
typedef struct llg_words_buffer {
    struct llg_words_buffer* next;
    struct llg_words_buffer* all;
    uint32_t size_class;
    uint64_t words[];
} llg_words_buffer_t;

#if LLG_SV4_USE_GMP
static llg_words_buffer_t* words_take(size_t count) {
    uint32_t size_class = 0;
    while (((size_t)1 << size_class) < count) ++size_class;
    llg_words_buffer_t* buffer = g.words_free[size_class];
    if (LLG_CO_LIKELY(buffer != NULL)) {
        g.words_free[size_class] = buffer->next;
        return buffer;
    }
    buffer = (llg_words_buffer_t*)llg_checked_malloc(
        1, sizeof(*buffer) + ((size_t)1 << size_class) * sizeof(uint64_t), "value snapshot");
    buffer->size_class = size_class;
    buffer->all = g.words_all;
    g.words_all = buffer;
    return buffer;
}

static void words_give(llg_words_buffer_t* buffer) {
    buffer->next = g.words_free[buffer->size_class];
    g.words_free[buffer->size_class] = buffer;
}
#endif

static void words_release(void) {
    while (g.words_all) {
        llg_words_buffer_t* next = g.words_all->all;
        free(g.words_all);
        g.words_all = next;
    }
    memset(g.words_free, 0, sizeof(g.words_free));
}


// `row` is the target's row (or NULL for none) when the caller knows it,
// else wait_source_unknown.
#if LLG_SV4_USE_GMP
// sig_write_at of a value wider than 64 bits: the publication reads snapshots
// of the new and the old value, which callbacks cannot change, in pooled
// words. A callback that abandons the writer leaves only the buffer out of
// the pool. Out of line, so the narrow write keeps its own code.
static LLG_WARM LLG_NOINLINE void sig_write_wide(sv4_t* target, sv4_t value, int32_t deferred,
                                                 llg_wait_source_t* row) {
    llg_value_scope_t* target_pin = value_target_pin(target);
    llg_words_buffer_t* buffer = words_take(llg_wv_snapshot_words(&value) + llg_wv_snapshot_words(target));
    sv4_t old;
    size_t used = llg_wv_snapshot(&value, &value, buffer->words);
    (void)llg_wv_snapshot(&old, target, buffer->words + used);
    sv4_copy(target, &value);
    llg_wait_source_t* source =
        deferred ? change_begin_at(target, &old, 0,
                                   row == &wait_source_unknown ? wait_source_find(target) : row)
                 : NULL;
    sig_publish(target, old, value, source, deferred, &old, NULL);
    words_give(buffer);
    if (target_pin) llg_value_scope_end(target_pin);
}
#endif

static LLG_HOT void sig_write_at(sv4_t* target, sv4_t value, int32_t deferred, llg_wait_source_t* row) {
    LLG_NV_KEEPS_SHAPE(target, &value);
    if (region_is_read_only_now(g.current_region) && !clocking_sample_publication) {
        if (region_private_store("signal write")) {
            sv4_copy(target, &value);
            fixed_dense_written(target);
        }
        return;
    }
    if (llg_sv4_width(*target) == llg_sv4_width(value) &&
        (llg_sv4_width(value) <= 64 ? llg_nv_same(target, &value) : sv4_same(*target, value)))
        return;
#if LLG_SV4_USE_GMP
    // On the compact backend a value of at most 64 bits lives in its
    // descriptor: a copy owns no allocation, so a callback that abandons the
    // writer leaves nothing behind and no registered snapshot is needed.
    if (llg_sv4_width(*target) <= 64 && llg_sv4_width(value) <= 64) {
        llg_value_scope_t* target_pin = value_target_pin(target);
        sv4_t old = SV4_EMPTY;
        sv4_copy(&old, target);
        sv4_copy(target, &value);
        llg_wait_source_t* source =
            deferred ? change_begin_at(target, &old, 0,
                                       row == &wait_source_unknown ? wait_source_find(target) : row)
                     : NULL;
        sig_publish(target, old, value, source, deferred, &old, NULL);
        if (target_pin) llg_value_scope_end(target_pin);
        return;
    }
    sig_write_wide(target, value, deferred, row);
#else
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
    llg_wait_source_t* source =
        deferred ? change_begin_at(target, &old, 0,
                                   row == &wait_source_unknown ? wait_source_find(target) : row)
                 : NULL;
    sig_publish(target, old, value, source, deferred, &old, NULL);
    llg_value_scope_end(snapshots);
    if (target_pin) llg_value_scope_end(target_pin);
#endif
}

#if LLG_SV4_USE_GMP
// The write of `slice` into bits [lsb, lsb + width of `slice`) of `target`,
// a value wider than 64 bits outside a read-only region, with the effects of
// sig_write_at of the whole updated value: the bits are stored in place and
// the publication reads pooled snapshots of the old and the new value, so no
// temporary holds the updated value.
static LLG_WARM void sig_write_selected(sv4_t* target, uint32_t lsb, sv4_t slice, int32_t deferred) {
    if (llg_sv4_range_same(*target, lsb, slice)) return;
    llg_value_scope_t* target_pin = value_target_pin(target);
    size_t old_words = llg_wv_snapshot_words(target);
    llg_words_buffer_t* buffer =
        words_take(old_words + 2u * LLG_CW_WORDS(llg_sv4_width(*target)));
    sv4_t old, value;
    (void)llg_wv_snapshot(&old, target, buffer->words);
    llg_sv4_range_copy(target, lsb, slice);
    (void)llg_wv_snapshot(&value, target, buffer->words + old_words);
    llg_wait_source_t* source = deferred ? change_begin_at(target, &old, 0, wait_source_find(target)) : NULL;
    sig_publish(target, old, value, source, deferred, &old, NULL);
    words_give(buffer);
    if (target_pin) llg_value_scope_end(target_pin);
}
#endif

static void sig_write_as(sv4_t* target, sv4_t value, int32_t deferred) {
    sig_write_at(target, value, deferred, &wait_source_unknown);
}

static void sig_write(sv4_t* target, sv4_t value) {
    sig_write_as(target, value, change_defer_active);
}

static void sig_write_now(sv4_t* target, sv4_t value) {
    sig_write_as(target, value, 0);
}

// The two values of a one-bit marker: never changed while the runtime runs,
// so a callback that abandons the writer leaves nothing to release; made on
// first use and released by llg_rt_cleanup.
static sv4_t marker_values[2];

// A marker flips on every change of what it stands for, and sig_write's owned
// snapshots would cost more than the rest of the publication. A marker holding
// a known bit flips in place; anything else takes the general write.
// `rowless` tells that the caller has just found no row for the marker:
// nothing the publication runs before its walk arms a wait, so it skips the
// lookup.
static LLG_WARM int32_t marker_flip(sv4_t* marker, int32_t rowless) {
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
    sig_publish(marker, marker_values[old], marker_values[old ^ 1u],
                rowless ? &wait_source_absent : NULL, 0, NULL, NULL);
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
// dependency checks below read the already-updated target.
static LLG_HOT int32_t sig_write_ranges(sv4_t* target,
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
    sig_publish(target, edges[0], edges[1], source, deferred, NULL, NULL);
#if !LLG_SV4_USE_GMP
    llg_value_scope_end(snapshots);
#endif
    if (target_pin) llg_value_scope_end(target_pin);
    return 1;
}

static LLG_HOT int32_t sig_write_range(sv4_t* target, uint32_t offset, sv4_t value) {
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
        } else if (w->kind == W_COMB) {
            comb_published(cursor, NULL, NULL, serial);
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
    sig_publish(marker, marker_values[old], marker_values[old ^ 1u], NULL, 0, NULL, cursor);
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

// A narrow record's check: change_settle's for a packed storage with a row,
// whose storage has no bound markers and no contents marker.
static LLG_HOT void change_settle_narrow(llg_change_narrow_t* narrow) {
    llg_wait_source_t* row = narrow->cursor.source;
    sv4_t* target = (sv4_t*)(uintptr_t)row->key;
    uint32_t width = llg_sv4_width(*target);
    int8_t is_signed = llg_sv4_signed(*target);
    if (LLG_NV_A(target, width, is_signed) == narrow->before_a &&
        LLG_NV_B(target, width, is_signed) == narrow->before_b)
        return;
    sv4_t before = llg_nv_descriptor(narrow->before_a, narrow->before_b, width, is_signed);
    sig_settle(target, row, &narrow->cursor, before, *target, LLG_BOUND_NONE, NULL);
    llg_nv_descriptor_end(&before);
}

// The check of every record but a packed storage's with a row: history and
// rowless records, real storage and markers.
static LLG_WARM LLG_NOINLINE void change_settle_other(llg_change_t* change) {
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

static LLG_HOT void change_settle(llg_change_t* change) {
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
    sig_settle(target, cursor->source, cursor, change->before, *target, bound, contents);
}

// A late cell's record (llg_cells_settle_late) settles in two parts. The
// first, in the first pass, runs what the cell's own record ran when per-cell
// markers stood for its waiters: clocking history, clock consumers, deferred
// triggers, the markers bound to the cell (so that every marker record has
// seen all of its storage before the second pass settles it), switch
// controls and VPI value-change callbacks. Returns whether the cell changed.
static LLG_NOINLINE uint8_t change_settle_late_first(llg_change_t* change) {
    llg_wait_source_t* source = change->cursor.source;
    if (change->kind == LLG_CHANGE_REAL) {
        double* target = (double*)change->key;
        if (real_same(change->before_real, *target)) return 0;
        if (LLG_CO_UNLIKELY(g.deferred_triggers)) deferred_trigger_source_change(NULL, target);
        fire_bound_markers(target, LLG_DEPENDENCY_BINDING_REAL, 0);
        if (source->switches) switch_controls_changed(source->switches);
        value_watch_checked(source, target);
        return 1;
    }
    sv4_t* target = (sv4_t*)change->key;
    if (llg_sv4_width(change->before) == llg_sv4_width(*target) &&
        sv4_same(change->before, *target))
        return 0;
    if (LLG_CO_UNLIKELY(g.clocking_count != 0))
        clocking_record_edge(target, change->before, *target);
    clock_consumers_changed(target, change->before, *target, 1);
    if (LLG_CO_UNLIKELY(g.deferred_triggers)) deferred_trigger_source_change(target, NULL);
    if (change->fires_exact) {
        for (int32_t i = 0; i < 2; i++) {
            llg_change_t* marker = change->fires[i];
            if (marker && marker->serial == change->fires_serial[i]) marker->fire = 1;
        }
    } else {
        if (change_bound(change, target))
            fire_bound_markers(target, LLG_DEPENDENCY_BINDING_PACKED, 0);
        sv4_t* contents =
            change->contents_known ? change->contents : fixed_array_contents_marker(target);
        if (contents) fire_marker(contents);
    }
    if (source->switches) switch_controls_changed(source->switches);
    value_watch_checked(source, target);
    return 1;
}

// The second part, in the second pass among the marker records: the cell's
// waiters and the force expressions that read it, which per-cell markers
// reached there. A record whose first part saw no change settles whole: a
// consumer of the first pass may have written the cell since.
static LLG_NOINLINE void change_settle_late_second(llg_change_t* change) {
    if (!change->late_changed) {
        change_settle(change);
        return;
    }
    llg_wait_subscription_t* cursor = &change->cursor;
    llg_wait_source_t* source = cursor->source;
    if (change->kind == LLG_CHANGE_REAL) {
        double* target = (double*)change->key;
        if (real_same(change->before_real, *target)) return;
        publish_waiters_real(cursor, target, change_cursor_serial(cursor));
        if (source->force_reads) force_dependency_changed(NULL, target, 1);
        return;
    }
    sv4_t* target = (sv4_t*)change->key;
    if (llg_sv4_width(change->before) == llg_sv4_width(*target) &&
        sv4_same(change->before, *target))
        return;
    publish_waiters_packed(cursor, target, &change->before, change_cursor_serial(cursor));
    if (source->force_reads) force_dependency_changed(target, NULL, 0);
}

// Publishes in first-write order, with deferral off: what a walk evaluates or
// triggers publishes at once and so cannot add a record.
// Storage records settle first and marker records after them, so that every
// storage a marker stands for has fired it, whatever the opening order (an
// array's contents marker is shared by its cells). A marker firing a further
// marker whose record already settled toggles it at once (LLG_BOUND_SETTLE).
// The records of late cells (llg_cells_settle_late) settle in two parts, one
// in each pass (change_settle_late_first): their waiters wake in opening order
// among the marker records, where the waiters of per-cell markers once woke.
static LLG_HOT void change_flush(void) {
    int32_t deferred = change_defer_active;
    int32_t settling = change_settling;
    change_defer_active = 0;
    change_settling = 1;
    int32_t late_left = 0;
    for (size_t i = 0; i < g.change_count; i++) {
        llg_change_entry_t entry = g.changes[i];
        if (!entry) continue;
        llg_change_narrow_t* narrow = change_entry_narrow(entry);
        if (narrow) {
            g.changes[i] = 0;
            change_settle_narrow(narrow);
            change_close_narrow(narrow);
            continue;
        }
        llg_change_t* change = (llg_change_t*)entry;
        if (change->kind == LLG_CHANGE_MARKER) {
            late_left = 1;
            continue;
        }
        if (change->kind != LLG_CHANGE_ROWLESS && change->cursor.source->late) {
            change->late_changed = change_settle_late_first(change);
            late_left = 1;
            continue;
        }
        g.changes[i] = 0;
        change_settle(change);
        change_close(change);
    }
    for (size_t i = 0; late_left && i < g.change_count; i++) {
        // Narrow records settled in the first pass.
        llg_change_t* change = change_entry_full(g.changes[i]);
        if (!change) continue;
        g.changes[i] = 0;
        if (change->kind != LLG_CHANGE_MARKER) change_settle_late_second(change);
        else change_settle(change);
        change_close(change);
    }
    g.change_count = 0;
    change_settling = settling;
    change_defer_active = deferred;
}

// ── Procedural force / release ───────────────────────────────────────────────
