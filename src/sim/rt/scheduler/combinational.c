// Combinational members (decision T1-D15).
//
// The model ranks the processes that only compute stores from what they are
// sensitive to (zero-delay continuous assignments, port links, gates,
// always_comb and always @* procedures without another effect): a member's
// rank is its level in the logic, so a member that feeds another has the
// lower rank and members with no path between them can share one.
//
// A member is no process. It is a plain function of the model, and one
// settle pass evaluates every member whose input changed: the lowest rank
// first and the members of one rank in the order they were marked, until
// none is left. The pass is the turn of one runtime process, the carrier,
// which the Active region runs before anything in its queue once a member
// is pending. Its turn ends with the ordinary check (T1-D11) and net
// deferral, so a waiter that is no member sees what the pass settled once.
// The order is no correctness property of the ranks: a member that a lower
// rank did not reach first is simply evaluated again when its input changes.
//
// What a member reads and stores is known once: when the model registers its
// members, each one describes its dependency list and the packed signals it
// stores (llg_comb_describe). For every storage address among them the
// runtime keeps a fanout: the members that read it, each with the bits it
// reads, and one permanent subscription at the end of the storage's wait
// source row. The subscription's waiter is the sentinel of kind W_COMB, so a
// publication of the storage by anything else (a process, a nonblocking
// update, VPI, force and release, a net update, a store a member makes
// through another runtime call) marks the members whose bits changed
// (comb_published). A member's own store (llg_comb_store) marks them at the
// store and, when nothing but members observes the signal, is only a store:
// no change record, no row lookup, no publication. A member is never marked
// by its own store, as a process never woke on what it wrote in the turn its
// wait was armed.
//
// Until the first Active queue of the run has emptied (the hold), a mark
// does not run before that queue: the carrier waits in it like an ordinary
// woken process, so every process starts in spawn order (T0-D2) and what a
// start changes is evaluated behind the starts still queued. Members start
// in the Active event their startup spawns took (llg_comb_start); before
// that a mark ignores them, as an unarmed process was not woken. A token
// evaluates its members once each in spawn order, as their processes' first
// turns did, and what those evaluations change waits behind the starts still
// queued like any other change.
//
// Groups (llg_comb_fuse, execution/fusion.rs): logic of one instance whose
// intermediate outputs nothing but the group reads, and the iterations of a
// generate loop's statement (T1-D19). Through the hold every member evaluates
// alone, so time 0 is that of the members. When the hold ends, each fanout
// reader that names an absorbed member names its root instead, consecutive
// readers of one root whose bits touch become one (comb_fuse_groups), and
// llg_comb_fused is set: a change of what an absorbed member read queues the
// root, and the root's evaluation computes the absorbed members' values itself
// in place of reading their outputs, which nothing writes from then on. The
// settle pass is the same with and without groups.

// Position of the lowest set bit of a nonzero word. A de Bruijn product
// needs no compiler builtin, so the runtime keeps one source for every
// compiler.
static inline uint32_t comb_lowest_bit(uint64_t word) {
    static const uint8_t position[64] = {
        0,  1,  2,  53, 3,  7,  54, 27, 4,  38, 41, 8,  34, 55, 48, 28,
        62, 5,  39, 46, 44, 42, 22, 9,  24, 35, 59, 56, 49, 18, 29, 11,
        63, 52, 6,  26, 37, 40, 33, 47, 61, 45, 43, 21, 23, 58, 17, 10,
        51, 25, 36, 32, 60, 20, 57, 16, 50, 31, 19, 15, 30, 14, 13, 12,
    };
    return position[((word & (~word + 1u)) * UINT64_C(0x022fdd63cc95386d)) >> 58];
}

// No output: an entry that names a dependency; also the bound on members.
#define LLG_COMB_NONE UINT32_MAX

// The line a fanout fills (llg_comb_fanout_t).
#define LLG_COMB_FANOUT_ALIGN 64u

static void report_zero_delay_loop(void); // scheduler/scheduler.c

struct llg_comb_describe {
    uint32_t member;
    // Nonzero: the member runs its start (llg_comb_describe returns 0).
    uint32_t start;
    uint32_t described;
};

// One dependency or output while the members describe themselves: sorted by
// storage, the entries of one storage become its fanout.
typedef struct {
    const void* key;
    uint32_t member;
    uint32_t lsb;
    uint32_t width;
    // LLG_COMB_NONE for a dependency, else the output's index in g.comb.outputs.
    uint32_t output;
} llg_comb_entry_t;

typedef struct {
    llg_comb_entry_t* items;
    size_t count;
    size_t capacity;
} llg_comb_entries_t;

static llg_comb_entries_t comb_entries;

static void comb_entry_add(const void* key, uint32_t member, uint32_t lsb, uint32_t width,
                           uint32_t output) {
    llg_comb_entries_t* list = &comb_entries;
    if (list->count == list->capacity) {
        size_t capacity = list->capacity ? list->capacity * 2u : 1024u;
        llg_comb_entry_t* grown = (llg_comb_entry_t*)llg_checked_malloc(
            capacity, sizeof(*grown), "combinational member descriptions");
        if (list->count) memcpy(grown, list->items, list->count * sizeof(*grown));
        free(list->items);
        list->items = grown;
        list->capacity = capacity;
    }
    list->items[list->count++] = (llg_comb_entry_t){key, member, lsb, width, output};
}

// By storage, dependencies before outputs, then by member, bits and output:
// no two distinct entries tie.
static int32_t comb_entry_compare(const void* left, const void* right) {
    const llg_comb_entry_t* first = (const llg_comb_entry_t*)left;
    const llg_comb_entry_t* second = (const llg_comb_entry_t*)right;
    uintptr_t first_key = (uintptr_t)first->key, second_key = (uintptr_t)second->key;
    if (first_key != second_key) return first_key < second_key ? -1 : 1;
    if (first->output != second->output) return first->output < second->output ? -1 : 1;
    if (first->member != second->member) return first->member < second->member ? -1 : 1;
    if (first->lsb != second->lsb) return first->lsb < second->lsb ? -1 : 1;
    if (first->width != second->width) return first->width < second->width ? -1 : 1;
    return 0;
}

// llg_comb_describe and llg_comb_describe_runs: output entry k names
// `counts[k]` (1 without `counts`) consecutive cells from `outputs[k]`.
static int32_t comb_describe(llg_comb_describe_t* describe, const llg_wait_dependency_t* deps,
                             int32_t n, sv4_t* const* outputs, const uint32_t* counts,
                             uint32_t n_entries, uint32_t temps, uint32_t flags) {
    llg_comb_t* comb = &g.comb;
    if (!describe) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational member described without a request");
        abort();
    }
    if (describe->start) return 0;
    uint32_t member = describe->member;
    if (member >= comb->count || describe->described || n < 0 || (n && !deps) ||
        (n_entries && !outputs) || (flags & ~LLG_COMB_WAITS_FIRST) != 0) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational member description");
        abort();
    }
    for (int32_t i = 0; i < n; i++) {
        const llg_wait_dependency_t* dependency = &deps[i];
        if ((dependency->sig == NULL) == (dependency->real == NULL)) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "typed wait dependency must name one storage kind");
            abort();
        }
        uint32_t width = 0;
        if (dependency->width) {
            const sv4_t* value = dependency->value ? dependency->value : dependency->sig;
            if (!value || dependency->real || dependency->lsb >= llg_sv4_width(*value) ||
                dependency->width > llg_sv4_width(*value) - dependency->lsb) {
                llg_msg(LLG_MSG_INTERNAL, NULL, "invalid packed-prefix wait dependency");
                abort();
            }
            // Bits of a cell behind its change marker: the marker's change
            // carries no old value of the cell, so the member reads it whole.
            if (!dependency->value || dependency->value == dependency->sig)
                width = dependency->width;
        }
        const void* key = dependency->sig ? (const void*)dependency->sig
                                          : (const void*)dependency->real;
        comb_entry_add(key, member, width ? dependency->lsb : 0, width, LLG_COMB_NONE);
    }
    llg_comb_slot_t* slot = &comb->members[member];
    uint32_t n_outputs = 0;
    for (uint32_t k = 0; k < n_entries; k++) {
        uint32_t cells = counts ? counts[k] : 1u;
        if (!outputs[k] || !cells || cells > UINT32_MAX - comb->n_outputs - n_outputs) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational member output");
            abort();
        }
        for (uint32_t cell = 0; cell < cells; cell++, n_outputs++)
            comb_entry_add(outputs[k] + cell, member, 0, 0, comb->n_outputs + n_outputs);
    }
    slot->outputs = comb->n_outputs;
    comb->n_outputs += n_outputs;
    slot->flags = (uint8_t)flags;
    if (temps > comb->n_temps) comb->n_temps = temps;
    describe->described = 1;
    return 1;
}

LLG_INTERNAL int32_t llg_comb_describe(llg_comb_describe_t* describe,
                                       const llg_wait_dependency_t* deps, int32_t n,
                                       sv4_t* const* outputs, uint32_t n_outputs,
                                       uint32_t temps, uint32_t flags) {
    return comb_describe(describe, deps, n, outputs, NULL, n_outputs, temps, flags);
}

LLG_INTERNAL int32_t llg_comb_describe_runs(llg_comb_describe_t* describe,
                                            const llg_wait_dependency_t* deps, int32_t n,
                                            sv4_t* const* outputs, const uint32_t* counts,
                                            uint32_t n_entries, uint32_t temps, uint32_t flags) {
    if (n_entries && !counts) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational member output runs");
        abort();
    }
    return comb_describe(describe, deps, n, outputs, counts, n_entries, temps, flags);
}

// Give each storage among the descriptions its fanout and permanent
// subscription, each output its fanout.
static LLG_COLD LLG_OUTLYING void comb_build_fanouts(void) {
    llg_comb_t* comb = &g.comb;
    llg_comb_entries_t* list = &comb_entries;
    llg_sort(list->items, list->count, sizeof(*list->items), comb_entry_compare);
    size_t keys = 0, readers = 0;
    for (size_t i = 0; i < list->count; i++) {
        if (!i || list->items[i].key != list->items[i - 1].key) keys++;
        if (list->items[i].output == LLG_COMB_NONE) readers++;
    }
    // On a line boundary, as aligned_alloc is not in the MSVC C library: a
    // line of slack in front, whose last bytes keep the block's address for
    // comb_release (calloc aligns the block at least to a pointer, so the
    // first fanout starts at least a pointer into it).
    _Static_assert(sizeof(llg_comb_fanout_t) <= LLG_COMB_FANOUT_ALIGN, "a fanout fits a line");
    size_t slack = (LLG_COMB_FANOUT_ALIGN + sizeof(*comb->fanouts) - 1u) / sizeof(*comb->fanouts);
    uint8_t* block = (uint8_t*)llg_checked_calloc((keys ? keys : 1u) + slack,
                                                  sizeof(*comb->fanouts), "combinational fanouts");
    uint8_t* start =
        block + (LLG_COMB_FANOUT_ALIGN - (size_t)((uintptr_t)block % LLG_COMB_FANOUT_ALIGN));
    memcpy(start - sizeof block, &block, sizeof block);
    comb->fanouts = (llg_comb_fanout_t*)(void*)start;
    comb->readers = (llg_comb_reader_t*)llg_checked_calloc(
        readers ? readers : 1u, sizeof(*comb->readers), "combinational readers");
    comb->outputs = (llg_comb_fanout_t**)llg_checked_calloc(
        comb->n_outputs ? comb->n_outputs : 1u, sizeof(*comb->outputs),
        "combinational outputs");
    uint32_t n_readers = 0;
    for (size_t first = 0, end; first < list->count; first = end) {
        const void* key = list->items[first].key;
        llg_comb_fanout_t* fanout = &comb->fanouts[comb->n_fanouts++];
        fanout->first = n_readers;
        for (end = first; end < list->count && list->items[end].key == key; end++) {
            const llg_comb_entry_t* entry = &list->items[end];
            if (entry->output != LLG_COMB_NONE) {
                comb->outputs[entry->output] = fanout;
                continue;
            }
            // The same bits of one storage read twice by a member.
            if (n_readers > fanout->first) {
                const llg_comb_reader_t* last = &comb->readers[n_readers - 1];
                if (last->member == entry->member && last->lsb == entry->lsb &&
                    last->width == entry->width)
                    continue;
            }
            comb->readers[n_readers++] = (llg_comb_reader_t){
                entry->member, comb->member_ranks[entry->member], entry->lsb, entry->width};
        }
        fanout->count = n_readers - fanout->first;
        if (fanout->count) fanout->reader = comb->readers[fanout->first];
        if (fanout->count > LLG_COMB_READERS) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "too many combinational readers of one storage");
            abort();
        }
        // Behind every other subscriber: a publication walks the row from its
        // head, so the processes it wakes come first and the members' own
        // subscriptions last.
        llg_wait_source_t* row = wait_source_get(key);
        llg_wait_subscription_t** tail = &row->head;
        while (*tail) tail = &(*tail)->next;
        fanout->node.source = row;
        fanout->node.wait = &comb->sentinel;
        wait_subscription_insert(&fanout->node, tail);
        row->comb = 1;
    }
    free(list->items);
    *list = (llg_comb_entries_t){0};
}

// ── Rank queues ─────────────────────────────────────────────────────────────

// Member `member` of rank `rank`, idle, joins the queue of its rank. The
// counts are read before the slot is written: a slot may alias them, which
// would make the compiler read them again behind the store.
static inline void comb_enqueue(llg_comb_t* comb, uint32_t member, uint32_t rank) {
    uint32_t index = rank - 1u;
    llg_comb_queue_t* queue = &comb->queues[index];
    uint32_t tail = queue->tail, head = queue->head;
    comb->states[member] = LLG_COMB_QUEUED;
    comb->pending_count++;
    queue->tail = tail + 1u;
    comb->slots[queue->first + (tail & queue->mask)] = member;
    if (tail != head) return;
    uint32_t word = index >> 6;
    comb->pending[word] |= UINT64_C(1) << (index & 63u);
    comb->summary[word >> 6] |= UINT64_C(1) << (word & 63u);
    if (index < comb->low) comb->low = index;
}

// The first queued member of the lowest pending rank; the caller has seen
// pending_count. `low` is that rank or a bound below it: it moves down when
// a rank below it becomes pending and up when its queue empties, so a pass
// that finds the next rank pending touches no bitmap word to find it.
static LLG_HOT uint32_t comb_take_member(llg_comb_t* comb) {
    uint32_t index = comb->low;
    llg_comb_queue_t* queue = &comb->queues[index];
    if (queue->head == queue->tail) {
        uint32_t word = index >> 6;
        // The word may hold bits below `low` only if they are clear.
        if (!comb->pending[word]) {
            uint32_t group = word >> 6;
            uint64_t rest = comb->summary[group] & (UINT64_MAX << (word & 63u));
            while (!rest) rest = comb->summary[++group];
            word = (group << 6) + comb_lowest_bit(rest);
        }
        index = (word << 6) + comb_lowest_bit(comb->pending[word]);
        comb->low = index;
        queue = &comb->queues[index];
    }
    uint32_t head = queue->head + 1u, tail = queue->tail;
    uint32_t member = comb->slots[queue->first + ((head - 1u) & queue->mask)];
    queue->head = head;
    comb->pending_count--;
    if (head == tail) {
        uint32_t word = index >> 6;
        comb->pending[word] &= ~(UINT64_C(1) << (index & 63u));
        if (!comb->pending[word]) comb->summary[word >> 6] &= ~(UINT64_C(1) << (word & 63u));
        comb->low = index + 1u;
    }
    return member;
}

// A change of what member `member` of rank `rank` reads: an idle member
// joins its rank's queue; one not started, already queued or running (its
// own store) does not. Held, the carrier waits in the Active queue like a
// woken process.
static inline void comb_mark(uint32_t member, uint32_t rank) {
    llg_comb_t* comb = &g.comb;
    if (comb->states[member] != LLG_COMB_IDLE) return;
    comb_enqueue(comb, member, rank);
    if (LLG_CO_LIKELY(!comb->hold)) comb->ready = 1;
    else if (!comb->passing) enqueue_region(comb->carrier, LLG_REGION_ACTIVE);
}

// Whether bits [lsb, lsb + width) of `a` and `b`, of one width, are the same.
static inline int32_t comb_bits_same(sv4_t a, sv4_t b, uint32_t lsb, uint32_t width) {
    uint32_t end = lsb + width;
    size_t last = (size_t)(end - 1u) / 64u;
    for (size_t word = lsb / 64u; word <= last; word++) {
        uint64_t mask = word == lsb / 64u ? UINT64_MAX << (lsb % 64u) : UINT64_MAX;
        if (word == last && end % 64u) mask &= UINT64_MAX >> (64u - end % 64u);
        llg_sv4_vpi_word_t x = llg_sv4_vpi_word(a, word), y = llg_sv4_vpi_word(b, word);
        if (((x.aval ^ y.aval) | (x.bval ^ y.bval)) & mask) return 0;
    }
    return 1;
}

// The index of `fanout` among those clock domain members read (domains.c,
// "Skipping idle turns"): a combinational one by its place among them, one
// of its own after those.
LLG_CO_INLINE uint32_t domain_fanout_index(const llg_comb_fanout_t* fanout) {
    uintptr_t at = (uintptr_t)fanout - (uintptr_t)g.comb.fanouts;
    if (at < (uintptr_t)g.domain_skips.n_comb_fanouts * sizeof(*fanout))
        return (uint32_t)(at / sizeof(*fanout));
    uintptr_t own = (uintptr_t)fanout - (uintptr_t)g.domain_skips.fanouts;
#ifdef LLG_CO_DEBUG
    if (own >= (uintptr_t)g.domain_skips.n_fanouts * sizeof(*fanout) || own % sizeof(*fanout)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "clock domain readers on an unknown fanout");
        abort();
    }
#endif
    return g.domain_skips.n_comb_fanouts + (uint32_t)(own / sizeof(*fanout));
}

// The clock domain readers of `fanout` (domains.c, "Skipping idle turns")
// whose bits differ between `old` and `value`, every one when `old` is NULL:
// their members' next turns run.
static LLG_WARM LLG_NOINLINE void domain_mark_readers(const llg_comb_fanout_t* fanout,
                                                     const sv4_t* old, const sv4_t* value) {
    uint32_t at = domain_fanout_index(fanout);
    const llg_comb_reader_t* reader = &g.domain_skips.readers[g.domain_skips.reader_first[at]];
    const llg_comb_reader_t* end = &g.domain_skips.readers[g.domain_skips.reader_first[at + 1u]];
    // As in comb_mark_readers_of: the changed bits of one word are found once.
    int32_t narrow = old && llg_sv4_width(*value) <= 64u;
    uint64_t changed = 0;
    if (narrow) {
        llg_sv4_vpi_word_t x = llg_sv4_vpi_word(*old, 0), y = llg_sv4_vpi_word(*value, 0);
        changed = (x.aval ^ y.aval) | (x.bval ^ y.bval);
    }
    for (; reader < end; reader++) {
        if (reader->width && old &&
            (narrow ? !((changed >> reader->lsb) & (UINT64_MAX >> (64u - reader->width)))
                    : comb_bits_same(*old, *value, reader->lsb, reader->width)))
            continue;
        g.domain_skips.skip_state[reader->member] |= LLG_DOMAIN_SKIP_RUN;
    }
}

// One reader of comb_mark_readers_of: `changed` holds the changed bits of a
// `narrow` value.
LLG_CO_INLINE void comb_mark_reader(const llg_comb_reader_t* reader, int32_t complete,
                                     int32_t narrow, uint64_t changed, const sv4_t* old,
                                     const sv4_t* value, uint32_t writer) {
    if (reader->width && complete &&
        (narrow ? !((changed >> reader->lsb) & (UINT64_MAX >> (64u - reader->width)))
                : comb_bits_same(*old, *value, reader->lsb, reader->width)))
        return;
    if (reader->member + 1u == writer) return;
    comb_mark(reader->member, reader->rank);
}

// Mark the `count` readers of `fanout` whose bits differ between `old` and
// `value`, every reader when `old` is not the complete old value (NULL, or
// another width than `value`), except member `writer` - 1 (none when `writer`
// is 0). Returns whether `old` was complete.
LLG_CO_INLINE int32_t comb_mark_readers_of(const llg_comb_fanout_t* fanout, uint32_t count,
                                           const sv4_t* old, const sv4_t* value,
                                           uint32_t writer) {
    int32_t complete = old && value && llg_sv4_width(*old) == llg_sv4_width(*value);
    // A value of at most 64 bits is one word: its changed bits are found once.
    // Registration keeps each reader's bits inside the storage, so shifts stay
    // below 64.
    int32_t narrow = complete && llg_sv4_width(*value) <= 64u;
    uint64_t changed = 0;
    if (narrow) {
        llg_sv4_vpi_word_t x = llg_sv4_vpi_word(*old, 0), y = llg_sv4_vpi_word(*value, 0);
        changed = (x.aval ^ y.aval) | (x.bval ^ y.bval);
    }
    if (!count) return complete;
    // The first from the fanout's copy, the others from the table.
    comb_mark_reader(&fanout->reader, complete, narrow, changed, old, value, writer);
    const llg_comb_reader_t* reader = &g.comb.readers[fanout->first + 1u];
    const llg_comb_reader_t* end = reader + (count - 1u);
    for (; reader < end; reader++)
        comb_mark_reader(reader, complete, narrow, changed, old, value, writer);
    return complete;
}

// comb_mark_readers of a fanout a subscribed clock domain member reads.
static LLG_WARM LLG_NOINLINE void comb_mark_readers_domain(const llg_comb_fanout_t* fanout,
                                                           const sv4_t* old, const sv4_t* value,
                                                           uint32_t writer) {
    int32_t complete =
        comb_mark_readers_of(fanout, fanout->count & LLG_COMB_READERS, old, value, writer);
    domain_mark_readers(fanout, complete ? old : NULL, value);
}

// comb_mark_readers of a fanout with readers. The readers of clock domain
// members are marked out of line, so that the walk of the others keeps its
// code.
static LLG_HOT LLG_NOINLINE void comb_mark_readers_walk(const llg_comb_fanout_t* fanout,
                                                        const sv4_t* old, const sv4_t* value,
                                                        uint32_t writer) {
    if (LLG_CO_UNLIKELY(fanout->count & LLG_COMB_DOMAIN_READERS)) {
        comb_mark_readers_domain(fanout, old, value, writer);
        return;
    }
    (void)comb_mark_readers_of(fanout, fanout->count, old, value, writer);
}

// Mark the readers of `fanout` whose bits differ between `old` and `value`,
// every reader when `old` is not the complete old value (NULL, or another
// width than `value`), except member `writer` - 1 (none when `writer` is 0).
// The fanout of an output no member reads costs its store one test.
LLG_CO_INLINE void comb_mark_readers(const llg_comb_fanout_t* fanout, const sv4_t* old,
                                     const sv4_t* value, uint32_t writer) {
    if (fanout->count) comb_mark_readers_walk(fanout, old, value, writer);
}

// A publication of a storage members read reached its subscription, which
// stands just before `cursor`, the walk's cursor: that of the record being
// checked when `serial` is not UINT64_MAX. When every write the record
// covers was a member's store, those stores marked the readers already; a
// record a member's evaluation opened does not mark that member.
// `old` is the value before the change (or NULL); `target` the packed
// storage, or NULL for a real one.
static LLG_HOT void comb_published(const llg_wait_subscription_t* cursor, const sv4_t* target,
                                   const sv4_t* old, uint64_t serial) {
    // The walk inserts its cursor right behind the subscription it returns,
    // so `prev_link` is that subscription's `next`, its first member; the
    // subscription is the fanout's first member.
    const llg_comb_fanout_t* fanout = (const llg_comb_fanout_t*)(const void*)cursor->prev_link;
    uint32_t writer = 0;
    if (serial != UINT64_MAX) {
        const llg_change_narrow_t* narrow = change_cursor_narrow(cursor);
        if (narrow) {
            if (cursor->source->narrow_marked) return;
            writer = narrow->comb_writer;
        } else {
            const llg_change_t* change = (const llg_change_t*)(const void*)cursor;
            if (change->comb_marked) return;
            writer = change->comb_writer;
        }
    }
    comb_mark_readers(fanout, target ? old : NULL, target, writer);
}

// ── Stores ──────────────────────────────────────────────────────────────────
//
// The plain-store rule (the one place it lives): a store into a packed
// storage needs no change record, row lookup or publication when every
// reader is merged code and nothing else observes the storage. Merged code
// is the members today. A clocked domain body or an NBA (shadow) commit that
// stores into such a storage takes the same rule through the same calls:
// it registers its targets once as outputs (llg_comb_describe), which gives
// each target a fanout whether or not a member reads it, keeps the handle
// (g.comb.outputs[k]) and stores through
//
//   if (comb_plain(fanout, target, &value)) comb_plain_store(fanout, target, &value);
//   else <its ordinary write, which publishes; the subscription marks the readers>
//
// comb_plain_store is also the dirty mark that triggers the settle pass from
// outside the Active region: it marks the readers whose bits changed, which
// sets g.comb.ready, and region_pending(Active) then counts the pass, so the
// scheduler returns to the Active region and runs it first (after an NBA
// commit too). Waves, $monitor and asynchronous aborts see every write, so a
// plain store runs them itself (plain_store_consumers); they do not make a
// store publish. A nonblocking commit of a shadow whose target has no row
// takes the rule with no reader to mark (nba_shadow_plain, nonblocking.c).

// The plain-store fact of a storage: nothing observes it at a write outside
// its row, that is no clocking history, bound marker, sampled history, clock
// signal, marked array cell or value-scope cell. Every registration of one of
// the former bumps comb_observer_epoch (storage.c), so a fact holds for one
// epoch; a value scope keys only cells of frames and of its own, never
// storage a fanout or a shadow names. Its holder keeps it as one word, the
// epoch shifted left by two, the fact in bit 1 and bit 0 set (a shadow's
// `row` word tells a row from the fact by that bit); a zeroed word is of no
// epoch.
static LLG_NOINLINE int32_t plain_store_learn(uint64_t* fact, sv4_t* target) {
    int32_t quiet = !find_clocking_edge(target) &&
                    !dependency_bound(target, LLG_DEPENDENCY_BINDING_PACKED) &&
                    !find_sampled_value(target) && !clock_signal_find(target) &&
                    !(fixed_marked_arrays && fixed_marked_written(target)) &&
                    !value_scope_index_find(target);
    *fact = comb_observer_epoch << 2 | (uint64_t)quiet << 1 | 1u;
    return quiet;
}

// The plain-store rule: whether a store into `target` may be a plain store.
// `alone` is the caller's test that only members observe the storage's row:
// their subscription is the row's only one, or the storage has no row, so no
// record is open and no consumer of the row runs at a write or a check
// (checks, write walkers, value watches such as VPI callbacks and coverage,
// timing terminals). `fits` is its test that the value fits the target. And
// nothing is forced, no deferred trigger collects writes, and `fact`, the
// plain-store fact of `target`, holds.
static inline int32_t plain_store_rule(int32_t alone, int32_t fits, uint64_t* fact,
                                       sv4_t* target) {
    uint64_t seen = *fact;
    int32_t plain =
        LLG_CO_LIKELY(alone && !g.deferred_triggers && !g.forces_active && fits) &&
        LLG_CO_LIKELY(seen >> 2 == comb_observer_epoch ? (int32_t)(seen >> 1 & 1u)
                                                        : plain_store_learn(fact, target));
#ifdef LLG_CO_DEBUG
    uint64_t now;
    if (plain && !plain_store_learn(&now, target)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "plain store into storage a registration observes");
        abort();
    }
#endif
    return plain;
}

// The consumers a plain store runs itself: they see every write of any
// storage.
static inline void plain_store_consumers(sv4_t* target) {
    if (LLG_CO_UNLIKELY(g.property_async_count || g.async_aborts))
        assertion_abort_condition_changed();
    if (LLG_CO_UNLIKELY(g.monitors != NULL)) llg_monitor_target_changed(target, LLG_FMT_PACKED);
#ifdef LLG_WAVEFORM
    llg_wave_changed_sv4(target);
#endif
}

// The plain-store rule for a store into `target`, the storage of `fanout`.
// Every other subscriber (waiter, record cursor, keep-alive, value watch,
// retained membership) stands in front of the subscription and every consumer
// the row counts holds one, so the subscription is alone exactly when its
// back-link is the row's head: no load of the row.
static inline int32_t comb_plain_rule(llg_comb_fanout_t* fanout, sv4_t* target, int32_t fits) {
    const llg_wait_subscription_t* node = &fanout->node;
    int32_t alone = node->prev_link == &node->source->head;
#ifdef LLG_CO_DEBUG
    const llg_wait_source_t* row = node->source;
    if (alone && (row->change || row->narrow_open || row->checks || row->write_walkers ||
                  row->watchers || row->timing)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational fanout alone on a row with consumers");
        abort();
    }
#endif
    return plain_store_rule(alone, fits, &fanout->quiet, target);
}

// The plain-store rule for a whole store of `value` into `target`.
static inline int32_t comb_plain(llg_comb_fanout_t* fanout, sv4_t* target, const sv4_t* value) {
    return comb_plain_rule(fanout, target, llg_sv4_width(*target) == llg_sv4_width(*value));
}

// The plain-store rule for a store of `width` bits into `target` from bit
// `lsb`.
static inline int32_t comb_plain_part(llg_comb_fanout_t* fanout, sv4_t* target, uint32_t lsb,
                                      uint32_t width) {
    return comb_plain_rule(fanout, target,
                           lsb <= llg_sv4_width(*target) &&
                               width <= llg_sv4_width(*target) - lsb);
}

// A plain store (comb_plain holds): mark the readers whose bits change, copy,
// and run the consumers that see every write of any storage.
static inline void comb_plain_store(llg_comb_fanout_t* fanout, sv4_t* target,
                                    const sv4_t* value) {
    LLG_NV_KEEPS_SHAPE(target, value);
    comb_mark_readers(fanout, target, value, 0u);
    sv4_copy(target, value);
    plain_store_consumers(target);
}

// A member's store into a signal something else observes, which is forced,
// or whose width the value does not have: the ordinary write. Its readers
// are marked here, except for a forced target, whose unforced bits alone
// change; the record of the write then tells its check that every write it
// covers marked them (llg_change_t.comb_marked), unless another writer
// changed the signal in this turn.
static LLG_HOT LLG_NOINLINE void comb_store_published(llg_comb_fanout_t* fanout, sv4_t* target,
                                                      sv4_t value) {
    llg_wait_source_t* row = fanout->node.source;
#ifdef LLG_CO_DEBUG
    if (row->key != target) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational output stored outside its fanout's row");
        abort();
    }
#endif
    if ((g.forces_active && llg_is_forced(target)) ||
        llg_sv4_width(*target) != llg_sv4_width(value)) {
        llg_ba(target, value);
        return;
    }
    uint8_t marked = change_row_marked(row);
    comb_mark_readers(fanout, target, &value, 0u);
    // The fanout's subscription keeps the row, so the write needs no lookup.
    sig_write_at(target, value, change_defer_active, row);
    change_row_mark(row, marked);
}

// A nonblocking commit of `value` into `target`, whose row is `row`
// (commit_nbas, which calls it only while no record whose check marks members
// is open): when the members' subscription is the row's only one, the commit
// marks the readers itself instead of leaving them to the check. A value
// under the plain-store rule is a member's plain store; any other is the
// ordinary write, and the record it opens (the value changed) is marked for
// now, as its check would mark it (comb_published), so the check marks
// nobody. The readers still run after the commit, in the settle pass.
// A late cell (marked in the check's second pass), a forced target and the
// time-0 hold, where a mark queues the carrier among the processes the check
// wakes, keep the ordinary commit. Returns whether the commit is done. Out of
// line, so that the commit loop and the functions behind it keep their layout.
static LLG_HOT LLG_NOINLINE int32_t comb_commit_store(llg_wait_source_t* row, sv4_t* target,
                                                      const sv4_t* value) {
    llg_wait_subscription_t* head = row->head;
    if (!head || head->wait != &g.comb.sentinel || row->late || g.comb.hold) return 0;
    uint32_t width = llg_sv4_width(*target);
    if (width != llg_sv4_width(*value) || (g.forces_active && llg_is_forced(target))) return 0;
    // The subscription is the fanout's first member.
    llg_comb_fanout_t* fanout = (llg_comb_fanout_t*)(void*)head;
    if (comb_plain(fanout, target, value)) {
        if (width <= 64u ? !llg_nv_same(target, value) : !sv4_same(*target, *value))
            comb_plain_store(fanout, target, value);
        return 1;
    }
    llg_change_t* open = row->change;
    uint8_t narrow_open = row->narrow_open;
    sig_write_at(target, *value, change_defer_active, row);
    llg_change_t* change = row->change;
    if (change && change != open && change->kind == LLG_CHANGE_PACKED) {
        comb_mark_readers(fanout, &change->before, target, 0u);
        change->comb_marked = 1;
    } else if (row->narrow_open && !narrow_open) {
        sv4_t before = change_narrow_before(row->narrow);
        comb_mark_readers(fanout, &before, target, 0u);
        llg_nv_descriptor_end(&before);
        row->narrow_marked = 1;
    }
    return 1;
}

// A changing store of `value` into a member's output `output`.
static LLG_HOT void comb_store_changed(sv4_t* target, const sv4_t* value, uint32_t output) {
    llg_comb_t* comb = &g.comb;
    llg_comb_fanout_t* fanout = comb->outputs[comb->output_base + output];
    if (comb_plain(fanout, target, value)) {
        comb_plain_store(fanout, target, value);
        return;
    }
    comb_store_published(fanout, target, *value);
}

LLG_INTERNAL LLG_HOT void llg_comb_store(sv4_t* target, const sv4_t* value, uint32_t output) {
    if (llg_sv4_width(*target) == llg_sv4_width(*value) && sv4_same(*target, *value)) return;
    comb_store_changed(target, value, output);
}

// Out of line for llg_comb_store_bits_v, as llg_ba_local_v is.
LLG_INTERNAL LLG_HOT LLG_NOINLINE void llg_comb_store_v(sv4_t* target, uint64_t a, uint64_t b,
                                                     uint32_t output) {
    uint32_t width = llg_sv4_width(*target);
    int8_t is_signed = llg_sv4_signed(*target);
    if (LLG_NV_A(target, width, is_signed) == a && LLG_NV_B(target, width, is_signed) == b) return;
    sv4_t value = llg_nv_descriptor(a, b, width, is_signed);
    comb_store_changed(target, &value, output);
    llg_nv_descriptor_end(&value);
}

LLG_INTERNAL LLG_WARM void llg_comb_store_bits_v(sv4_t* target, int64_t low, uint32_t count,
                                                 uint64_t a, uint64_t b, uint32_t output) {
    uint32_t width = llg_sv4_width(*target);
    if (width <= 64u) {
        bits_merged(target, low, count, &a, &b);
        llg_comb_store_v(target, a, b, output);
        return;
    }
    uint32_t lsb = 0;
    if (!llg_nv_window(width, low, &count, &a, &b, &lsb) || bits_same(target, lsb, count, a, b))
        return;
    llg_value_scope_t* scope = value_scope_begin_private(1);
    sv4_t* updated = llg_value_scope_values(scope);
    sv4_copy(updated, target);
    bits_put(updated, lsb, count, a, b);
    comb_store_changed(target, updated, output);
    llg_value_scope_end(scope);
}

// ── Plain groups ────────────────────────────────────────────────────────────
//
// A plain group (IrNetGroup::plain) is a net group whose every bit has one
// strong, undelayed driver and nothing that reads drivers or strengths: a
// single driver resolves to its own value (IEEE 1800-2009 6.6.1), so its
// drivers store into the group's resolved value and the group has no driver
// slot, resolution or deferred update. A member's store takes the plain-store
// rule like llg_comb_store, with `&net->resolved` among its outputs; a
// writer that is no member (a constant driver) publishes. The alias views
// that read the stored bits refresh from them, as after a resolution.

// The clock domain readers of `fanout` whose bits among [lsb, lsb + width of
// `value`) differ between `target` and `value`: their members' next turns run.
static LLG_WARM LLG_NOINLINE void domain_mark_readers_part(const llg_comb_fanout_t* fanout,
                                                          const sv4_t* target, uint32_t lsb,
                                                          const sv4_t* value) {
    uint32_t end = lsb + llg_sv4_width(*value);
    uint32_t at = domain_fanout_index(fanout);
    const llg_comb_reader_t* reader = &g.domain_skips.readers[g.domain_skips.reader_first[at]];
    const llg_comb_reader_t* last = &g.domain_skips.readers[g.domain_skips.reader_first[at + 1u]];
    for (; reader < last; reader++) {
        if (reader->width) {
            uint32_t low = reader->lsb > lsb ? reader->lsb : lsb;
            uint32_t high = reader->lsb + reader->width < end ? reader->lsb + reader->width : end;
            if (low >= high || llg_net_bits_same(target, low, value, low - lsb, high - low))
                continue;
        }
        g.domain_skips.skip_state[reader->member] |= LLG_DOMAIN_SKIP_RUN;
    }
}

// The clock domain readers of `fanout` whose bits among [lsb, lsb + count)
// are set in `diff`: their members' next turns run.
static LLG_WARM LLG_NOINLINE void domain_mark_readers_bits(const llg_comb_fanout_t* fanout,
                                                          uint32_t lsb, uint32_t count,
                                                          uint64_t diff) {
    uint32_t end = lsb + count;
    uint32_t at = domain_fanout_index(fanout);
    const llg_comb_reader_t* reader = &g.domain_skips.readers[g.domain_skips.reader_first[at]];
    const llg_comb_reader_t* last = &g.domain_skips.readers[g.domain_skips.reader_first[at + 1u]];
    for (; reader < last; reader++) {
        if (reader->width) {
            uint32_t low = reader->lsb > lsb ? reader->lsb : lsb;
            uint32_t high = reader->lsb + reader->width < end ? reader->lsb + reader->width : end;
            if (low >= high || !((diff >> (low - lsb)) & LLG_CW_MASK(high - low))) continue;
        }
        g.domain_skips.skip_state[reader->member] |= LLG_DOMAIN_SKIP_RUN;
    }
}

// Mark the `count` readers of `fanout` whose bits among [lsb, lsb + width of
// `value`) differ between `target` and `value`.
LLG_CO_INLINE void comb_mark_readers_part_of(const llg_comb_fanout_t* fanout, uint32_t count,
                                             const sv4_t* target, uint32_t lsb,
                                             const sv4_t* value) {
    uint32_t end = lsb + llg_sv4_width(*value);
    // The first from the fanout's copy, the others from the table.
    for (uint32_t k = 0; k < count; k++) {
        const llg_comb_reader_t* reader =
            k ? &g.comb.readers[fanout->first + k] : &fanout->reader;
        if (reader->width) {
            uint32_t low = reader->lsb > lsb ? reader->lsb : lsb;
            uint32_t high = reader->lsb + reader->width < end ? reader->lsb + reader->width : end;
            if (low >= high || llg_net_bits_same(target, low, value, low - lsb, high - low))
                continue;
        }
        comb_mark(reader->member, reader->rank);
    }
}

// comb_mark_readers_part of a fanout a subscribed clock domain member reads.
static LLG_WARM LLG_NOINLINE void comb_mark_readers_part_domain(const llg_comb_fanout_t* fanout,
                                                                const sv4_t* target,
                                                                uint32_t lsb,
                                                                const sv4_t* value) {
    comb_mark_readers_part_of(fanout, fanout->count & LLG_COMB_READERS, target, lsb, value);
    domain_mark_readers_part(fanout, target, lsb, value);
}

// comb_mark_readers_part of a fanout with readers; those of clock domain
// members out of line, as comb_mark_readers does.
static LLG_HOT LLG_NOINLINE void comb_mark_readers_part_walk(const llg_comb_fanout_t* fanout,
                                                             const sv4_t* target, uint32_t lsb,
                                                             const sv4_t* value) {
    if (LLG_CO_UNLIKELY(fanout->count & LLG_COMB_DOMAIN_READERS)) {
        comb_mark_readers_part_domain(fanout, target, lsb, value);
        return;
    }
    comb_mark_readers_part_of(fanout, fanout->count, target, lsb, value);
}

// Mark the readers of `fanout` whose bits among [lsb, lsb + width of
// `value`) differ between `target` and `value`, which is to be stored there.
LLG_CO_INLINE void comb_mark_readers_part(const llg_comb_fanout_t* fanout, const sv4_t* target,
                                          uint32_t lsb, const sv4_t* value) {
    if (fanout->count) comb_mark_readers_part_walk(fanout, target, lsb, value);
}

// Store `value` into bits [lsb, lsb + width of `value`) of plain group
// `net`, which hold other bits (the caller checked that they fit).
static void llg_net_store_part(llg_net_t* net, const sv4_t* value, uint32_t lsb,
                               uint32_t output) {
    sv4_t* target = &net->resolved;
    if (llg_sv4_range_same(*target, lsb, *value)) return;
    if (output == LLG_COMB_PUBLISH) {
        sig_write_range(target, lsb, *value);
    } else {
        llg_comb_t* comb = &g.comb;
        llg_comb_fanout_t* fanout = comb->outputs[comb->output_base + output];
        if (comb_plain_part(fanout, target, lsb, llg_sv4_width(*value))) {
            comb_mark_readers_part(fanout, target, lsb, value);
            llg_sv4_range_copy(target, lsb, *value);
            plain_store_consumers(target);
        } else {
            // As comb_store_published: the record tells its check that every
            // write it covers marked the readers.
            llg_wait_source_t* row = fanout->node.source;
            uint8_t marked = change_row_marked(row);
            comb_mark_readers_part(fanout, target, lsb, value);
            sig_write_range(target, lsb, *value);
            change_row_mark(row, marked);
        }
    }
    if (net->n_aliases) llg_net_alias_refresh_range(net, lsb, lsb + llg_sv4_width(*value) - 1u);
}

// Mark the `readers` readers of `fanout` whose bits among [lsb, lsb + count)
// are set in `diff`.
LLG_CO_INLINE void comb_mark_readers_bits_of(const llg_comb_fanout_t* fanout, uint32_t readers,
                                             uint32_t lsb, uint32_t count, uint64_t diff) {
    uint32_t end = lsb + count;
    // The first from the fanout's copy, the others from the table.
    for (uint32_t k = 0; k < readers; k++) {
        const llg_comb_reader_t* reader =
            k ? &g.comb.readers[fanout->first + k] : &fanout->reader;
        if (reader->width) {
            uint32_t low = reader->lsb > lsb ? reader->lsb : lsb;
            uint32_t high = reader->lsb + reader->width < end ? reader->lsb + reader->width : end;
            if (low >= high || !((diff >> (low - lsb)) & LLG_CW_MASK(high - low))) continue;
        }
        comb_mark(reader->member, reader->rank);
    }
}

// comb_mark_readers_bits of a fanout a subscribed clock domain member reads.
static LLG_WARM LLG_NOINLINE void comb_mark_readers_bits_domain(const llg_comb_fanout_t* fanout,
                                                                uint32_t lsb, uint32_t count,
                                                                uint64_t diff) {
    comb_mark_readers_bits_of(fanout, fanout->count & LLG_COMB_READERS, lsb, count, diff);
    domain_mark_readers_bits(fanout, lsb, count, diff);
}

// comb_mark_readers_bits of a fanout with readers; those of clock domain
// members out of line, as comb_mark_readers does.
static LLG_WARM LLG_NOINLINE void comb_mark_readers_bits_walk(const llg_comb_fanout_t* fanout,
                                                              uint32_t lsb, uint32_t count,
                                                              uint64_t diff) {
    if (LLG_CO_UNLIKELY(fanout->count & LLG_COMB_DOMAIN_READERS)) {
        comb_mark_readers_bits_domain(fanout, lsb, count, diff);
        return;
    }
    comb_mark_readers_bits_of(fanout, fanout->count, lsb, count, diff);
}

// comb_mark_readers_part for a store of `count` bits from `lsb` whose
// changed bits are the set bits of `diff`.
LLG_CO_INLINE void comb_mark_readers_bits(const llg_comb_fanout_t* fanout, uint32_t lsb,
                                          uint32_t count, uint64_t diff) {
    if (fanout->count) comb_mark_readers_bits_walk(fanout, lsb, count, diff);
}

// llg_net_store_part of the words (`a`, `b`) of `count` (1..64) bits from
// `lsb`, all inside the net, the words masked to them: the bits are
// compared, marked and set on the words of the resolved value, without a
// descriptor where the value keeps its planes (value/class.h).
LLG_CO_INLINE void net_store_inside(llg_net_t* net, uint32_t lsb, uint32_t count, uint64_t a,
                                    uint64_t b, uint32_t output) {
    sv4_t* target = &net->resolved;
    uint64_t diff =
        (llg_nv_range_a(target, lsb, count) ^ a) | (llg_nv_range_b(target, lsb, count) ^ b);
    if (!diff) return;
    sv4_t value;
    llg_wait_source_t* row = NULL;
    uint8_t marked = 0;
    if (output != LLG_COMB_PUBLISH) {
        llg_comb_t* comb = &g.comb;
        llg_comb_fanout_t* fanout = comb->outputs[comb->output_base + output];
        if (comb_plain_part(fanout, target, lsb, count)) {
            comb_mark_readers_bits(fanout, lsb, count, diff);
            if (!llg_nv_range_put(target, lsb, count, a, b)) {
                value = llg_nv_descriptor(a, b, count, 0);
                llg_sv4_range_copy(target, lsb, value);
                llg_nv_descriptor_end(&value);
            }
            plain_store_consumers(target);
            if (net->n_aliases) llg_net_alias_refresh_range(net, lsb, lsb + count - 1u);
            return;
        }
        // As comb_store_published: the record tells its check that every
        // write it covers marked the readers.
        row = fanout->node.source;
        marked = change_row_marked(row);
        comb_mark_readers_bits(fanout, lsb, count, diff);
    }
    value = llg_nv_descriptor(a, b, count, 0);
    sig_write_range(target, lsb, value);
    llg_nv_descriptor_end(&value);
    if (row) change_row_mark(row, marked);
    if (net->n_aliases) llg_net_alias_refresh_range(net, lsb, lsb + count - 1u);
}

// net_store_inside of bits a driver names inside the net (llg_net_store_in).
LLG_CO_INLINE void net_store_in(llg_net_t* net, int64_t low, uint32_t count, uint64_t a,
                                uint64_t b, uint32_t output) {
    if (!net || !region_can_mutate("net write")) return;
#ifdef LLG_CO_DEBUG
    if (low < 0 || !count || count > 64u || (uint64_t)low + count > net->width) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "plain net store outside its net");
        abort();
    }
#endif
    net_store_inside(net, (uint32_t)low, count, a & LLG_CW_MASK(count), b & LLG_CW_MASK(count),
                     output);
}

LLG_INTERNAL LLG_WARM void llg_net_store_bits_v(llg_net_t* net, int64_t low, uint32_t count,
                                                uint64_t a, uint64_t b, uint32_t output) {
    if (!net || !region_can_mutate("net write")) return;
    uint32_t lsb;
    if (!llg_nv_window(net->width, low, &count, &a, &b, &lsb)) return;
    net_store_inside(net, lsb, count, a, b, output);
}

LLG_INTERNAL LLG_WARM void llg_net_store_in_v(llg_net_t* net, int64_t low, uint32_t count,
                                              uint64_t a, uint64_t b, uint32_t output) {
    net_store_in(net, low, count, a, b, output);
}

LLG_INTERNAL LLG_WARM void llg_net_store_in(llg_net_t* net, int64_t low, uint32_t count,
                                            const sv4_t* value, uint32_t output) {
    // The sign only feeds LLG_CO_DEBUG's shape check of the read.
    net_store_in(net, low, count, LLG_NV_A(value, count, llg_sv4_signed(*value)),
                 LLG_NV_B(value, count, llg_sv4_signed(*value)), output);
}

LLG_INTERNAL LLG_WARM void llg_net_store_bits(llg_net_t* net, int64_t low, uint32_t count,
                                              const sv4_t* value, uint32_t output) {
    if (count <= 64u) {
        // The sign only feeds LLG_CO_DEBUG's shape check of the read.
        llg_net_store_bits_v(net, low, count, LLG_NV_A(value, count, llg_sv4_signed(*value)),
                             LLG_NV_B(value, count, llg_sv4_signed(*value)), output);
        return;
    }
    if (!net || !region_can_mutate("net write")) return;
    uint32_t width = net->width;
    if (low >= (int64_t)width || low <= -(int64_t)count) return;
    if (low >= 0 && (uint64_t)low + count <= width) {
        llg_net_store_part(net, value, (uint32_t)low, output);
        return;
    }
    // A part partly outside the net stores the bits inside, a value of their
    // own.
    uint32_t skip = low < 0 ? (uint32_t)-low : 0u;
    uint32_t lsb = low < 0 ? 0u : (uint32_t)low;
    uint32_t inside = count - skip < width - lsb ? count - skip : width - lsb;
    llg_value_scope_t* scope = value_scope_begin_private(1);
    sv4_t* owned = llg_value_scope_values(scope);
    sv4_replace(owned, sv4_part_select(*value, (int64_t)skip + inside - 1, (int64_t)skip));
    llg_net_store_part(net, owned, lsb, output);
    llg_value_scope_end(scope);
}

// ── Kept waits of clock domains ─────────────────────────────────────────────

// Move the `n` subscriptions of a clock domain's kept wait (domains.c), which
// registered at the head of each source's list, behind the other
// subscribers: in front of the members' subscription, which stands at the
// tail of a list (comb_build_fanouts), else to the end.
static LLG_COLD LLG_OUTLYING void comb_subscriptions_gather(llg_wait_subscription_t* nodes,
                                                            size_t n) {
    for (size_t i = 0; i < n; i++) {
        llg_wait_subscription_t* node = &nodes[i];
        *node->prev_link = node->next;
        if (node->next) node->next->prev_link = node->prev_link;
        llg_wait_subscription_t** slot = &node->source->head;
        while (*slot && (*slot)->wait != &g.comb.sentinel) slot = &(*slot)->next;
        wait_subscription_insert(node, slot);
    }
}

// ── The settle pass ─────────────────────────────────────────────────────────

// Evaluate pending members until none is left, as the turn of `runner` (the
// carrier). Each evaluation is one pass of the zero-delay
// limit and runs with a fresh process step budget, as one member turn did;
// messages name the member. Stops early when the run ends, stops or the
// runner must exit; members still pending wait for the next pass.
static LLG_HOT void comb_settle(llg_proc_t* runner) {
    llg_comb_t* comb = &g.comb;
    comb->passing = 1;
    while (comb->pending_count) {
        uint32_t member = comb_take_member(comb);
        llg_comb_slot_t* slot = &comb->members[member];
        runner->name = slot->label;
        g.last_process_name = slot->label;
        if (!consume_limit(&g.region_passes, g.zero_loop_limit)) {
            comb->states[member] = LLG_COMB_IDLE;
            report_zero_delay_loop();
            break;
        }
        comb->states[member] = LLG_COMB_RUNNING;
        comb->output_base = slot->outputs;
        runner->budget_time = g.now;
        runner->budget_steps = 0;
        comb->evaluating = member + 1u;
        slot->fn(slot->context, comb->temps, NULL);
        comb->evaluating = 0;
        comb->states[member] = LLG_COMB_IDLE;
        if (LLG_CO_UNLIKELY(runner->chain.exiting != LLG_EXIT_NONE || g.finish ||
                            g.deferred_stop))
            break;
    }
    comb->passing = 0;
    if (!comb->pending_count) comb->ready = 0;
    else if (!comb->hold) comb->ready = 1;
    else enqueue_region(comb->carrier, LLG_REGION_ACTIVE);
}

static LLG_HOT llg_co_status_t comb_carrier_body(llg_co_frame_t* co, llg_co_chain_t* ch) {
    llg_proc_t* self = LLG_CO_OWNER(ch, llg_proc_t);
    co->state = 0;
    comb_settle(self);
    return self->chain.exiting != LLG_EXIT_NONE ? LLG_CO_EXIT : LLG_CO_PENDING;
}

static const llg_co_desc_t comb_carrier_desc = {
    comb_carrier_body, "combinational members", sizeof(llg_co_frame_t), NULL, 0, 0};

// A start token: the members of one run of startup spawns.
typedef struct {
    llg_co_frame_t co;
    uint32_t first;
    uint32_t count;
} llg_comb_token_frame_t;
LLG_CO_ROOT_FRAME_OK(llg_comb_token_frame_t);

// Start the members of a token in order, as their processes' first turns:
// one that evaluates first is evaluated, and one that waits first runs the
// statements in front of its wait. Each is armed from its start on, so what
// a later start changes marks it.
static void comb_start_members(llg_proc_t* runner, uint32_t first, uint32_t count) {
    llg_comb_t* comb = &g.comb;
    for (uint32_t member = first; member < first + count; member++) {
        llg_comb_slot_t* slot = &comb->members[member];
        if (comb->states[member] != LLG_COMB_UNSTARTED) continue;
        llg_comb_describe_t start = {member, 1, 0};
        int32_t waits = (slot->flags & LLG_COMB_WAITS_FIRST) != 0;
        runner->name = slot->label;
        g.last_process_name = slot->label;
        runner->budget_time = g.now;
        runner->budget_steps = 0;
        comb->output_base = slot->outputs;
        comb->states[member] = LLG_COMB_RUNNING;
        comb->evaluating = member + 1u;
        slot->fn(slot->context, comb->temps, waits ? &start : NULL);
        comb->evaluating = 0;
        comb->states[member] = LLG_COMB_IDLE;
        if (LLG_CO_UNLIKELY(runner->chain.exiting != LLG_EXIT_NONE || g.finish ||
                            g.deferred_stop))
            break;
    }
}

static LLG_HOT llg_co_status_t comb_token_body(llg_co_frame_t* co, llg_co_chain_t* ch) {
    llg_comb_token_frame_t* F = (llg_comb_token_frame_t*)co;
    llg_proc_t* self = LLG_CO_OWNER(ch, llg_proc_t);
    co->state = 0;
    uint32_t count = F->count;
    F->count = 0;
    comb_start_members(self, F->first, count);
    return self->chain.exiting != LLG_EXIT_NONE ? LLG_CO_EXIT : LLG_CO_PENDING;
}

static const llg_co_desc_t comb_token_desc = {
    comb_token_body, "combinational member start", sizeof(llg_comb_token_frame_t), NULL, 0, 0};

// A runtime-owned runner of passes: an unregistered process record (no
// registry slot, handle, program or random stream), like a delayed-call
// carrier, that never completes; comb_release frees it.
static llg_proc_t* comb_runner(const llg_co_desc_t* desc) {
    llg_proc_t* p = (llg_proc_t*)llg_checked_calloc(1, sizeof(*p) + desc->frame_size,
                                                    "combinational member runner");
#ifdef LLG_CO_DEBUG
    memset(LLG_CO_ROOT(&p->chain), LLG_CO_POISON_BYTE, desc->frame_size);
#endif
    p->name = desc->name;
    llg_co_start(&p->chain, desc, p);
    p->registry_slot = -1;
    p->status = LLG_PROCESS_RUNNING;
    p->budget_time = g.now;
    p->region = LLG_REGION_ACTIVE;
    return p;
}

LLG_INTERNAL uint8_t llg_comb_fused;

// The hold is over: every reader entry of an absorbed member names its root
// from now on, and roots compute what their absorbed members did. A member
// queued now still evaluates once, alone. A fanout keeps its first entry and
// may hold fewer readers.
static LLG_COLD LLG_OUTLYING void comb_fuse_groups(void) {
    llg_comb_t* comb = &g.comb;
#ifdef LLG_CO_DEBUG
    // Members start in the first Active queue (llg_comb_start).
    for (uint32_t member = 0; member < comb->count; member++) {
        uint32_t root = comb->fused_into[member];
        if (root && (comb->states[member] == LLG_COMB_UNSTARTED ||
                     comb->states[root - 1u] == LLG_COMB_UNSTARTED)) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "combinational member group fused before its start");
            abort();
        }
    }
#endif
    for (uint32_t i = 0; i < comb->n_fanouts; i++) {
        llg_comb_fanout_t* fanout = &comb->fanouts[i];
        llg_comb_reader_t* readers = &comb->readers[fanout->first];
        uint32_t count = fanout->count & LLG_COMB_READERS, kept = 0;
        for (uint32_t k = 0; k < count; k++) {
            llg_comb_reader_t reader = readers[k];
            uint32_t root = comb->fused_into[reader.member];
            if (root) {
                reader.member = root - 1u;
                reader.rank = comb->member_ranks[reader.member];
            }
            // Consecutive readers of one member whose bits touch (the
            // iterations of a group reading slices of one storage) become one,
            // at the place of the first: a change walks one entry per group
            // and marks the members in the same order.
            llg_comb_reader_t* last = kept ? &readers[kept - 1u] : NULL;
            if (last && last->member == reader.member) {
                if (!last->width || !reader.width) {
                    last->lsb = 0;
                    last->width = 0;
                    continue;
                }
                uint64_t low = last->lsb < reader.lsb ? last->lsb : reader.lsb;
                uint64_t last_end = (uint64_t)last->lsb + last->width;
                uint64_t end = (uint64_t)reader.lsb + reader.width;
                if (reader.lsb <= last_end && last->lsb <= end) {
                    last->lsb = (uint32_t)low;
                    last->width = (uint32_t)((end > last_end ? end : last_end) - low);
                    continue;
                }
            }
            readers[kept++] = reader;
        }
        fanout->count = (fanout->count & LLG_COMB_DOMAIN_READERS) | kept;
        if (kept) fanout->reader = readers[0];
    }
    free(comb->fused_into);
    comb->fused_into = NULL;
    llg_comb_fused = 1;
}

// The region callback llg_comb_register scheduled: the first Active queue of
// the run has emptied. From here a pending member runs before that queue.
static LLG_COLD LLG_OUTLYING void comb_release_hold(void* unused) {
    (void)unused;
    llg_comb_t* comb = &g.comb;
    comb->hold = 0;
    if (comb->carrier->queued) remove_region_entry(comb->carrier);
    if (comb->fused_into) comb_fuse_groups();
    if (comb->pending_count) comb->ready = 1;
}

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_comb_fuse(const llg_comb_group_t* groups,
                                                      uint32_t count) {
    llg_comb_t* comb = &g.comb;
    if (!comb->members || !comb->hold || comb->fused_into || !groups || !count ||
        count > comb->count) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational member groups");
        abort();
    }
    comb->fused_into = (uint32_t*)llg_checked_calloc(comb->count, sizeof(*comb->fused_into),
                                                     "combinational member groups");
    for (uint32_t k = 0; k < count; k++) {
        uint32_t absorbed = groups[k].absorbed, root = groups[k].root;
        // Ascending absorbed rows; a root is absorbed by no group.
        if (absorbed >= comb->count || root >= comb->count || absorbed == root ||
            (k && absorbed <= groups[k - 1u].absorbed)) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational member group %" PRIu32, k);
            abort();
        }
        comb->fused_into[absorbed] = root + 1u;
    }
    for (uint32_t k = 0; k < count; k++) {
        if (comb->fused_into[groups[k].root]) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational member group %" PRIu32, k);
            abort();
        }
    }
}

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_comb_register(const llg_comb_member_t* members,
                                                          uint32_t count, uint32_t highest) {
    llg_comb_t* comb = &g.comb;
    if (comb->members || !members || !count || count == LLG_COMB_NONE || !highest ||
        highest == UINT32_MAX) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational members registered twice or empty");
        abort();
    }
    comb->table = members;
    comb->count = count;
    comb->members = (llg_comb_slot_t*)llg_checked_calloc(count, sizeof(*comb->members),
                                                         "combinational members");
    comb->member_ranks = (uint32_t*)llg_checked_malloc(count, sizeof(*comb->member_ranks),
                                                       "combinational member ranks");
    comb->states = (uint8_t*)llg_checked_calloc(count, sizeof(*comb->states),
                                                "combinational member states");
    // One queue and one bit more than the ranks: `low` may point behind the
    // last rank. A ring is a power of two at least the members of its rank.
    size_t words = ((size_t)highest + 64u) / 64u;
    comb->queues = (llg_comb_queue_t*)llg_checked_calloc(
        (size_t)highest + 1u, sizeof(*comb->queues), "combinational rank queues");
    for (uint32_t member = 0; member < count; member++) {
        uint32_t rank = members[member].rank;
        if (!members[member].fn || !rank || rank > highest) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational member %" PRIu32, member);
            abort();
        }
        comb->member_ranks[member] = rank;
        comb->queues[rank - 1u].mask++;
    }
    size_t n_slots = 0;
    for (size_t index = 0; index <= highest; index++) {
        llg_comb_queue_t* queue = &comb->queues[index];
        uint32_t size = 1u;
        while (size < queue->mask) size <<= 1;
        if (n_slots > UINT32_MAX - size) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "too many combinational members");
            abort();
        }
        queue->first = (uint32_t)n_slots;
        queue->mask = size - 1u;
        n_slots += size;
    }
    comb->slots = (uint32_t*)llg_checked_malloc(n_slots, sizeof(*comb->slots),
                                                "combinational rank queues");
    comb->pending = (uint64_t*)llg_checked_calloc(words + (words + 63u) / 64u,
                                                  sizeof(*comb->pending),
                                                  "combinational pending set");
    comb->summary = comb->pending + words;
    comb->ranks = highest;
    comb->low = highest;
    comb->sentinel.kind = W_COMB;
    comb->sentinel.proc = NULL;
    for (uint32_t member = 0; member < count; member++) {
        const llg_comb_member_t* row = &members[member];
        llg_comb_slot_t* slot = &comb->members[member];
        slot->fn = row->fn;
        slot->context = (void*)(uintptr_t)row->context;
        slot->label = row->label ? row->label : "combinational member";
        llg_comb_describe_t describe = {member, 0, 0};
        row->fn(slot->context, NULL, &describe);
        if (!describe.described) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "combinational member %" PRIu32 " did not describe itself",
                    member);
            abort();
        }
    }
    comb_build_fanouts();
    comb->temps = (sv4_t*)llg_checked_calloc(comb->n_temps ? comb->n_temps : 1u,
                                             sizeof(*comb->temps), "combinational temporaries");
    for (size_t i = 0; i < comb->n_temps; i++) comb->temps[i] = (sv4_t)SV4_EMPTY;
    comb->carrier = comb_runner(&comb_carrier_desc);
    comb->hold = 1;
    if (!llg_schedule_region_callback(LLG_REGION_INACTIVE, comb_release_hold, NULL)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational members cannot schedule their start");
        abort();
    }
}

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_comb_start(uint32_t first, uint32_t count) {
    llg_comb_t* comb = &g.comb;
    if (!comb->members || !count || first >= comb->count || count > comb->count - first) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational member start");
        abort();
    }
    if (comb->n_tokens == comb->token_capacity) {
        size_t capacity = comb->token_capacity ? comb->token_capacity * 2u : 4u;
        llg_proc_t** grown = (llg_proc_t**)llg_checked_malloc(capacity, sizeof(*grown),
                                                              "combinational member starts");
        if (comb->n_tokens) memcpy(grown, comb->tokens, comb->n_tokens * sizeof(*grown));
        free(comb->tokens);
        comb->tokens = grown;
        comb->token_capacity = capacity;
    }
    // Each member is a static process created here, in spawn order: its
    // creation draws from its instance's initialization stream as a spawn
    // does (18.14.1), which keeps the seeds of the processes created after.
    for (uint32_t member = first; member < first + count; member++) {
        llg_rng_state_t seed;
        rng_seed_static_named(comb->members[member].label, &seed);
    }
    llg_proc_t* token = comb_runner(&comb_token_desc);
    llg_comb_token_frame_t* F = (llg_comb_token_frame_t*)LLG_CO_ROOT(&token->chain);
    F->first = first;
    F->count = count;
    comb->tokens[comb->n_tokens++] = token;
    enqueue_region(token, LLG_REGION_ACTIVE);
}

// A release through VPI re-establishes a member's driver (force.c,
// LLG_REDRIVE_MEMBER): `row` is its row of the model's table.
static LLG_COLD LLG_OUTLYING void comb_redrive(const void* row) {
    llg_comb_t* comb = &g.comb;
    // Integer offsets: the row may lie outside the registered table.
    uintptr_t at = (uintptr_t)row, first = (uintptr_t)comb->table;
    if (!comb->table || at < first) return;
    uintptr_t index = (at - first) / sizeof(*comb->table);
    if (index >= comb->count) return;
    comb_mark((uint32_t)index, comb->member_ranks[index]);
}

// Only cleanup frees runners. It discards the region queues without
// unlinking them, and a queued runner's neighbours may already be freed, so
// the runner is not removed from its queue.
static void comb_runner_free(llg_proc_t* p) {
    if (!p) return;
    value_scopes_unwind(p);
    free_proc_record(p);
}

// Before the wait source rows: unlinking a subscription may free its row.
static LLG_COLD LLG_OUTLYING void comb_release(void) {
    llg_comb_t* comb = &g.comb;
    for (uint32_t i = 0; i < comb->n_fanouts; i++) {
        llg_comb_fanout_t* fanout = &comb->fanouts[i];
        if (fanout->node.prev_link) wait_subscription_unlink(&fanout->node);
    }
    for (size_t i = 0; i < comb->n_tokens; i++) comb_runner_free(comb->tokens[i]);
    comb_runner_free(comb->carrier);
    if (comb->temps) {
        for (size_t i = 0; i < comb->n_temps; i++) sv4_destroy(&comb->temps[i]);
    }
    free(comb->temps);
    free(comb->tokens);
    if (comb->fanouts) {
        void* block;
        memcpy(&block, (uint8_t*)comb->fanouts - sizeof block, sizeof block);
        free(block);
    }
    free(comb->readers);
    free(comb->outputs);
    free(comb->members);
    free(comb->member_ranks);
    free(comb->states);
    free(comb->queues);
    free(comb->slots);
    free(comb->pending);
    free(comb->fused_into);
    free(comb_entries.items);
    comb_entries = (llg_comb_entries_t){0};
    *comb = (llg_comb_t){0};
    llg_comb_fused = 0;
}
