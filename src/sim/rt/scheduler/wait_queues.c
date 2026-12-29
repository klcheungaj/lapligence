
_Static_assert(LLG_REGION_COUNT <= 32, "g.queued_regions has a bit per region");

// Keep bit `region` of g.queued_regions equal to whether its queue holds a
// process; every change of a queue's head goes through here or
// enqueue_region.
static inline void region_queue_note(llg_region_t region) {
    uint32_t bit = (uint32_t)1u << region;
    if (g.process_queues[region].head) g.queued_regions |= bit;
    else g.queued_regions &= ~bit;
}

static LLG_HOT void enqueue_region(llg_proc_t* p, llg_region_t region) {
    if (!region_valid(region)) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid execution region %" PRId32 " for process", (int32_t)region);
        llg_last_failure = 1;
        g.finish = 1;
        return;
    }
    if (p->queued) return;
    p->region = region;
    p->next_region = NULL;
    p->queued = LLG_QUEUED_REGION;
    llg_proc_queue_t* queue = &g.process_queues[region];
    if (queue->tail) {
        queue->tail->next_region = p;
        queue->tail = p;
    } else {
        queue->head = queue->tail = p;
        g.queued_regions |= (uint32_t)1u << region;
    }
}

// Rows are stable. The model's static storage finds its row through a direct
// link (below); the index holds the row of every other key, the storage the
// runtime allocates, with the key beside it, with linear probing, and a
// filter in front of it answers most lookups of storage without a row, the
// common write, without a probe. A small index is at most
// half full, for short probe sequences on hits; from LLG_WAIT_SOURCES_DENSE
// entries on, where its memory counts, it may be three quarters full, and the
// filter keeps the longer sequences to hits alone. Subscriber lists have
// back-links, so unlink never searches them. Empty rows are reclaimed
// immediately; address churn cannot accumulate historical sources.
#define LLG_WAIT_SOURCES_INITIAL 16u
#define LLG_WAIT_SOURCES_DENSE 4096u
// The filter is rebuilt once its set bits outnumber the rows by this share of
// the index entries: at least 1 of 8 entries' worth of bits is then stale. A
// row freed and created again for the same storage, as a waiter that re-arms
// after each wake does, sets no new bit and never rebuilds it.
#define LLG_WAIT_SOURCE_FILTER_STALE_DIVISOR 8u

static size_t wait_source_hash(const void* key) {
    return address_hash(key);
}

static void wait_sources_place(llg_wait_slot_t* table, size_t mask, const void* key,
                               llg_wait_source_t* row) {
    size_t slot = wait_source_hash(key) & mask;
    while (table[slot].key) slot = (slot + 1) & mask;
    table[slot].key = key;
    table[slot].row = row;
}

// Advances with every row created and with each runtime lifetime; never 0,
// which a zeroed cache holds. A key found without a row has none while the
// count holds (llg_nba_shadow_t.row). `wait_source_lifetime` is the count the
// current lifetime began at: rows kept from an earlier one are gone.
static uint64_t wait_source_inserts = 1;
static uint64_t wait_source_lifetime = 1;
// Advances whenever the filter gains a bit: a row created for a key whose bit
// was clear, every rebuild, and each lifetime. A key found without a row while
// its bit was clear has none while this holds, however often the rows of other
// keys come and go, as those of waiters that re-arm after each wake do.
static uint64_t wait_source_new_bits = 1;

// The filter of the live rows' keys.
static void wait_sources_refilter(void) {
    ++wait_source_new_bits;
    address_filter_reset(&g.wait_source_filter, g.wait_sources_capacity, "wait source filter");
    for (size_t i = 0; i < g.wait_sources_capacity; i++)
        if (g.wait_sources[i].key) address_filter_set(&g.wait_source_filter, g.wait_sources[i].key);
}

static void wait_sources_reserve(void) {
    size_t capacity = g.wait_sources_capacity;
    size_t limit = capacity < LLG_WAIT_SOURCES_DENSE ? capacity / 2 : capacity - capacity / 4;
    if (capacity && g.n_wait_sources < limit) return;
    if (capacity > SIZE_MAX / 2 / sizeof(llg_wait_slot_t)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "wait source index capacity overflow");
        abort();
    }
    capacity = capacity ? capacity * 2 : LLG_WAIT_SOURCES_INITIAL;
    llg_wait_slot_t* table = (llg_wait_slot_t*)llg_checked_calloc(
        capacity, sizeof(*table), "wait source index");
    for (size_t i = 0; i < g.wait_sources_capacity; i++) {
        if (g.wait_sources[i].key)
            wait_sources_place(table, capacity - 1, g.wait_sources[i].key, g.wait_sources[i].row);
    }
    free(g.wait_sources);
    g.wait_sources = table;
    g.wait_sources_capacity = capacity;
    wait_sources_refilter();
}

// The row of a key outside the linked span (wait_source_find), from the index.
static LLG_HOT llg_wait_source_t* wait_source_index_find(const void* key) {
    if (!key || !g.n_wait_sources || !address_filter_maybe(&g.wait_source_filter, key))
        return NULL;
    size_t mask = g.wait_sources_capacity - 1;
    for (size_t slot = wait_source_hash(key) & mask;; slot = (slot + 1) & mask) {
        const llg_wait_slot_t* entry = &g.wait_sources[slot];
        if (entry->key == key) return entry->row;
        if (!entry->key) return NULL;
    }
}

// Whether `key` lies in the linked span: its row, if any, is linked.
LLG_CO_INLINE int32_t row_link_covers(const void* key) {
    return (uintptr_t)key - g.row_links.low < g.row_links.span;
}

// The slot of `key`, a key in the linked span, or NULL while its page has
// no slot yet (so no row).
LLG_CO_INLINE llg_wait_source_t** row_link_slot(const void* key) {
    uintptr_t offset = (uintptr_t)key - g.row_links.low;
    llg_wait_source_t** page = g.row_links.pages[offset >> LLG_ROW_LINK_PAGE_SHIFT];
    if (!page) return NULL;
    return &page[(offset & (((uintptr_t)1 << LLG_ROW_LINK_PAGE_SHIFT) - 1u)) >>
                 LLG_ROW_LINK_GRAIN_SHIFT];
}

// A storage's row: its link within the linked span, else the index's entry.
static LLG_HOT llg_wait_source_t* wait_source_find(const void* key) {
    if (LLG_CO_LIKELY(row_link_covers(key))) {
        llg_wait_source_t** slot = row_link_slot(key);
        return slot ? *slot : NULL;
    }
    return wait_source_index_find(key);
}

// Backward-shift deletion keeps every probe sequence unbroken.
static void wait_sources_remove(const void* key) {
    size_t mask = g.wait_sources_capacity - 1;
    size_t slot = wait_source_hash(key) & mask;
    while (g.wait_sources[slot].key != key) slot = (slot + 1) & mask;
    for (size_t next = slot;;) {
        next = (next + 1) & mask;
        const void* moved = g.wait_sources[next].key;
        if (!moved) break;
        size_t home = wait_source_hash(moved) & mask;
        // An entry whose home lies cyclically in (slot, next] stays.
        if (slot < next ? (home > slot && home <= next) : (home > slot || home <= next))
            continue;
        g.wait_sources[slot] = g.wait_sources[next];
        slot = next;
    }
    g.wait_sources[slot].key = NULL;
    g.wait_sources[slot].row = NULL;
}

// The address ranges of llg_cells_settle_late, sorted by start before the
// first lookup after a registration, and their envelope.
typedef struct {
    uintptr_t start, end;
} llg_late_range_t;
static llg_late_range_t* late_ranges;
static size_t late_range_count;
static int32_t late_ranges_sorted;
static uintptr_t late_low = UINTPTR_MAX, late_high;

static int32_t late_range_compare(const void* left, const void* right) {
    uintptr_t a = ((const llg_late_range_t*)left)->start;
    uintptr_t b = ((const llg_late_range_t*)right)->start;
    return (a > b) - (a < b);
}

void llg_cells_settle_late(const llg_late_cells_t* arrays, size_t n) {
    if (!n) return;
    if (n > SIZE_MAX / sizeof(*late_ranges) - late_range_count)
        llg_fatal_allocation("late cell ranges", n, sizeof(*late_ranges));
    llg_late_range_t* grown = (llg_late_range_t*)llg_checked_malloc(
        late_range_count + n, sizeof(*grown), "late cell ranges");
    if (late_range_count) memcpy(grown, late_ranges, late_range_count * sizeof(*grown));
    free(late_ranges);
    late_ranges = grown;
    for (size_t i = 0; i < n; i++) {
        if (!arrays[i].count || !arrays[i].bytes) continue;
        if (arrays[i].count > UINTPTR_MAX / arrays[i].bytes)
            llg_msg_abort(LLG_MSG_INTERNAL, "late cell range overflows the address space");
        uintptr_t start = (uintptr_t)arrays[i].cells;
        uintptr_t end = start + (uintptr_t)(arrays[i].count * arrays[i].bytes);
        late_ranges[late_range_count++] = (llg_late_range_t){start, end};
        if (start < late_low) late_low = start;
        if (end > late_high) late_high = end;
    }
    late_ranges_sorted = 0;
}

// Whether `key` lies in a range of llg_cells_settle_late: a binary search,
// once per new row, behind the envelope test.
static int32_t late_cell(const void* key) {
    uintptr_t address = (uintptr_t)key;
    if (LLG_CO_LIKELY(address < late_low || address >= late_high)) return 0;
    if (!late_ranges_sorted) {
        llg_sort(late_ranges, late_range_count, sizeof(*late_ranges), late_range_compare);
        late_ranges_sorted = 1;
    }
    size_t low = 0, high = late_range_count;
    while (low < high) {
        size_t middle = low + (high - low) / 2;
        if (late_ranges[middle].end <= address) low = middle + 1;
        else high = middle;
    }
    return low < late_range_count && late_ranges[low].start <= address;
}

// ── Direct row links ─────────────────────────────────────────────────────
//
// The model notes the extents of its static storage at start (generated
// storage defaults). Their envelope, in whole pages, is the linked span: a
// row of a key within it is linked in the key's slot, created with the row
// and cleared when it is freed, and found without a hash; the index keeps
// the rows of every other key (storage the runtime allocates, such as
// automatic, dynamic or class storage). A page of slots is made when its
// first row is linked, so the links take memory only where rows are.

void llg_storage_span(const void* first, size_t bytes) {
    if (!first || !bytes) return;
    uintptr_t low = (uintptr_t)first;
    if (bytes > UINTPTR_MAX - low) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "storage extent overflows the address space");
        abort();
    }
    llg_row_links_t* links = &g.row_links;
    if (links->noted_low == links->noted_high) {
        links->noted_low = low;
        links->noted_high = low + bytes;
        return;
    }
    if (low < links->noted_low) links->noted_low = low;
    if (low + bytes > links->noted_high) links->noted_high = low + bytes;
}

void llg_storage_span_pointers(const void* const* storage, size_t count, size_t bytes) {
    for (size_t i = 0; i < count; i++) llg_storage_span(storage[i], bytes);
}

// Whether extents were noted outside the linked span.
LLG_CO_INLINE int32_t row_links_stale(void) {
    const llg_row_links_t* links = &g.row_links;
    return links->noted_low != links->noted_high &&
           (links->noted_low < links->low || links->noted_high > links->low + links->span);
}

// Links `row` in the slot of `key`, a key in the linked span, making its page
// if it has none.
static void row_link_set(const void* key, llg_wait_source_t* row) {
    llg_row_links_t* links = &g.row_links;
    uintptr_t offset = (uintptr_t)key - links->low;
    llg_wait_source_t*** page = &links->pages[offset >> LLG_ROW_LINK_PAGE_SHIFT];
    if (!*page)
        *page = (llg_wait_source_t**)llg_checked_calloc(LLG_ROW_LINK_PAGE_SLOTS, sizeof(**page),
                                                        "row link page");
    llg_wait_source_t** slot = row_link_slot(key);
    // Distinct storages never share the bytes of one slot.
    if (*slot) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "two wait sources share a row link");
        abort();
    }
#ifdef LLG_CO_DEBUG
    if (wait_source_index_find(key)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "a linked wait source is also indexed");
        abort();
    }
#endif
    *slot = row;
}

// Lays the span out over the noted extents and the span already linked: the
// pages keep their slots, and the rows of the keys it now covers leave the
// index for their links. Cached row states (llg_nba_shadow_t.row) are voided.
static LLG_COLD LLG_NOINLINE void row_links_cover(void) {
    llg_row_links_t* links = &g.row_links;
    const uintptr_t page_mask = ((uintptr_t)1 << LLG_ROW_LINK_PAGE_SHIFT) - 1u;
    uintptr_t low = links->noted_low & ~page_mask;
    uintptr_t high = links->noted_high;
    if (links->span) {
        if (links->low < low) low = links->low;
        if (links->low + links->span > high) high = links->low + links->span;
    }
    if (high > UINTPTR_MAX - page_mask) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "storage span overflows the address space");
        abort();
    }
    high = (high + page_mask) & ~page_mask;
    size_t count = (size_t)((high - low) >> LLG_ROW_LINK_PAGE_SHIFT);
    llg_wait_source_t*** pages = (llg_wait_source_t***)llg_checked_calloc(
        count, sizeof(*pages), "row link pages");
    if (links->span) {
        size_t shift = (size_t)((links->low - low) >> LLG_ROW_LINK_PAGE_SHIFT);
        memcpy(pages + shift, links->pages,
               (size_t)(links->span >> LLG_ROW_LINK_PAGE_SHIFT) * sizeof(*pages));
    }
    free(links->pages);
    links->pages = pages;
    links->low = low;
    links->span = high - low;
    links->noted_low = links->noted_high = 0;
    // The indexed keys the span now covers move to their links; removal
    // shifts later entries into a slot, which is then looked at again.
    for (size_t slot = 0; slot < g.wait_sources_capacity;) {
        const void* key = g.wait_sources[slot].key;
        if (!key || !row_link_covers(key)) {
            slot++;
            continue;
        }
        llg_wait_source_t* row = g.wait_sources[slot].row;
        wait_sources_remove(key);
        g.n_wait_sources--;
        row_link_set(key, row);
    }
    ++wait_source_inserts;
    ++wait_source_new_bits;
}

// Frees the links and their pages (llg_rt_cleanup).
static void row_links_release(void) {
    llg_row_links_t* links = &g.row_links;
    for (size_t page = 0; page < (size_t)(links->span >> LLG_ROW_LINK_PAGE_SHIFT); page++)
        free(links->pages[page]);
    free(links->pages);
    *links = (llg_row_links_t){0};
}

// A new row for a key that has none. Freed rows are kept for reuse
// (g.wait_source_free, linked through `next`): a storage written in each
// turn, or waited on again after each wake, would otherwise allocate and
// free its row every time. The pool holds at most the peak number of rows.
static LLG_HOT llg_wait_source_t* wait_source_insert(const void* key) {
    if (LLG_CO_UNLIKELY(row_links_stale())) row_links_cover();
    llg_wait_source_t* source = g.wait_source_free;
    if (source) {
        g.wait_source_free = source->next;
        *source = (llg_wait_source_t){0};
    } else {
        source = (llg_wait_source_t*)llg_checked_calloc(
            1, sizeof(*source), "wait source");
    }
    source->key = key;
    source->late = (uint8_t)late_cell(key);
    if (row_link_covers(key)) {
        row_link_set(key, source);
    } else {
        wait_sources_reserve();
        wait_sources_place(g.wait_sources, g.wait_sources_capacity - 1, key, source);
        size_t ones = g.wait_source_filter.ones;
        address_filter_set(&g.wait_source_filter, key);
        wait_source_new_bits += g.wait_source_filter.ones != ones;
        g.n_wait_sources++;
    }
    ++wait_source_inserts;
    return source;
}

static llg_wait_source_t* wait_source_get(const void* key) {
    llg_wait_source_t* source = wait_source_find(key);
    return source ? source : wait_source_insert(key);
}

static LLG_HOT void wait_subscription_insert(llg_wait_subscription_t* node,
                                              llg_wait_subscription_t** slot) {
    node->next = *slot;
    node->prev_link = slot;
    if (node->next) node->next->prev_link = &node->next;
    *slot = node;
}

LLG_CO_INLINE void wait_subscription_unlink(llg_wait_subscription_t* node);
static uint32_t value_watch_checks(const llg_wait_source_t* source);
static void change_narrow_promote(llg_wait_source_t* row);

// Gives the row its keep-alive subscription (`keep`) unless it has one.
static LLG_OUTLYING void wait_source_keep(llg_wait_source_t* source) {
    if (source->keep) return;
    llg_wait_subscription_t* node = (llg_wait_subscription_t*)llg_checked_calloc(
        1, sizeof(*node), "wait source keep");
    node->source = source;
    wait_subscription_insert(node, &source->head);
    source->keep = node;
}

// Drops the keep-alive subscription once nothing it stands for is left (a
// value watch keeps the row alive itself). Unlinking the last subscriber
// frees the row itself, so the caller must not use `source` afterwards.
static LLG_OUTLYING void wait_source_unkeep(llg_wait_source_t* source) {
    llg_wait_subscription_t* node = source->keep;
    if (!node || source->timing || source->switches ||
        source->checks > value_watch_checks(source))
        return;
    source->keep = NULL;
    wait_subscription_unlink(node);
    free(node);
}

// Frees a row its last subscriber left. A pooled row has no key: a row kept
// elsewhere is its key's row while it still names the key
// (llg_nba_shadow_t.row).
static LLG_HOT LLG_NOINLINE void wait_source_release(llg_wait_source_t* source) {
    const void* key = source->key;
    source->key = NULL;
    source->next = g.wait_source_free;
    g.wait_source_free = source;
    if (source->narrow) {
        source->narrow->cursor.next = (llg_wait_subscription_t*)(void*)g.change_narrow_free;
        g.change_narrow_free = source->narrow;
        source->narrow = NULL;
    }
    if (row_link_covers(key)) {
        *row_link_slot(key) = NULL;
        return;
    }
    wait_sources_remove(key);
    g.n_wait_sources--;
    if (g.wait_source_filter.ones >
        g.n_wait_sources + g.wait_sources_capacity / LLG_WAIT_SOURCE_FILTER_STALE_DIVISOR)
        wait_sources_refilter();
}

// Always in line: hot paths inline it anyway, and an out-of-line copy only
// cold callers reach would lie behind the model instead of with the marks.
LLG_CO_INLINE void wait_subscription_unlink(llg_wait_subscription_t* node) {
    *node->prev_link = node->next;
    if (node->next) node->next->prev_link = node->prev_link;
    node->prev_link = NULL;
    llg_wait_source_t* source = node->source;
    if (!source->head) wait_source_release(source);
}

// A stack-owned cursor is a subscriber with no waiter. Moving it past the
// current subscriber before callbacks makes arbitrary removal (including the
// next subscriber) safe, without snapshots or a scan of active iterators.
// Nested publications skip other cursors; rows stay alive until cursors leave.
static llg_wait_t* wait_source_next(llg_wait_subscription_t* cursor) {
    llg_wait_subscription_t* node = cursor->next;
    while (node && !node->wait) node = node->next;
    if (!node) return NULL;
    *cursor->prev_link = cursor->next;
    if (cursor->next) cursor->next->prev_link = cursor->prev_link;
    wait_subscription_insert(cursor, &node->next);
    return node->wait;
}

// Value-change watches. The hook is process-global so that it survives the
// `g` reset of llg_rt_cleanup; watches themselves end with the runtime
// lifetime (free_value_watches).
static llg_value_watch_fn value_watch_hook;

void llg_value_watch_hook(llg_value_watch_fn hook) { value_watch_hook = hook; }

// FSM coverage (coverage/fsm.c) watches its state signals through the same
// rows; the flag is set while a model has FSMs.
static int32_t value_watch_fsm;
static void llg_fcov_changed(const void* key);
// So does toggle coverage (coverage/code.c) with its started signals.
static int32_t value_watch_toggle;
static void llg_tcov_changed(const void* key);
// And concurrent assertions with the hidden signals that hold their
// `disable iff` conditions (concurrent_assertions.c).
static int32_t value_watch_disable;

// A watch's subscription, with how many of its watches see one change per
// check (VPI cbValueChange, llg_value_watch_add_at_check); `watchers` counts
// every watch. A row with such a watch counts once in `checks`.
typedef struct {
    llg_wait_subscription_t node;
    uint32_t at_check;
} llg_value_watch_node_t;

// A watched publication, at each write: the coverage monitors and disable
// conditions. A VPI value-change callback runs after them, at the check
// (value_watch_checked), so it already reads the coverage of the new value.
static void value_watch_notify(const void* key) {
    if (value_watch_disable) assertion_disable_signal_changed((sv4_t*)key);
    if (value_watch_fsm) llg_fcov_changed(key);
    if (value_watch_toggle) llg_tcov_changed(key);
}

// What the row's value watch counts in `checks`.
static uint32_t value_watch_checks(const llg_wait_source_t* source) {
    return source->watch && ((const llg_value_watch_node_t*)source->watch)->at_check;
}

// The check of a row with a watch at the check, or a write outside a turn.
static LLG_OUTLYING void value_watch_checked(const llg_wait_source_t* source, const void* key) {
    if (value_watch_hook && source && source->watch &&
        ((const llg_value_watch_node_t*)source->watch)->at_check)
        value_watch_hook(key);
}

static int32_t value_watch_insert(const void* key, int32_t at_check) {
    if (!key) return 0;
    llg_wait_source_t* source = wait_source_get(key);
    // A watched storage keeps full records (change_narrow_fits).
    if (LLG_CO_UNLIKELY(source->narrow_open)) change_narrow_promote(source);
    if (!source->watch) {
        llg_value_watch_node_t* node = (llg_value_watch_node_t*)llg_checked_calloc(
            1, sizeof(*node), "value watch");
        node->node.source = source;
        wait_subscription_insert(&node->node, &source->head);
        source->watch = &node->node;
    }
    llg_value_watch_node_t* node = (llg_value_watch_node_t*)source->watch;
    if (source->watchers == UINT32_MAX || (at_check && source->checks == UINT32_MAX)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "value watch count overflow");
        abort();
    }
    source->watchers++;
    if (at_check && node->at_check++ == 0) source->checks++;
    return 1;
}

int32_t llg_value_watch_add(const void* key) { return value_watch_insert(key, 0); }

int32_t llg_value_watch_add_at_check(const void* key) { return value_watch_insert(key, 1); }

static void value_watch_drop(llg_wait_source_t* source) {
    llg_value_watch_node_t* node = (llg_value_watch_node_t*)source->watch;
    if (node->at_check) source->checks--;
    source->watch = NULL;
    source->watchers = 0;
    // Unlinking the last subscriber frees the row itself.
    wait_subscription_unlink(&node->node);
    free(node);
}

static void value_watch_erase(const void* key, int32_t at_check) {
    // A watch from an earlier runtime lifetime is already gone.
    llg_wait_source_t* source = wait_source_find(key);
    if (!source || !source->watchers) return;
    llg_value_watch_node_t* node = (llg_value_watch_node_t*)source->watch;
    if (at_check && node->at_check && --node->at_check == 0) source->checks--;
    if (--source->watchers == 0) value_watch_drop(source);
}

void llg_value_watch_remove(const void* key) { value_watch_erase(key, 0); }

void llg_value_watch_remove_at_check(const void* key) { value_watch_erase(key, 1); }

static void free_value_watches(void) {
    // Dropping a watch can free its row, whose removal shifts later entries
    // into this slot: it is looked at again.
    for (size_t slot = 0; slot < g.wait_sources_capacity;) {
        llg_wait_source_t* source = g.wait_sources[slot].row;
        if (g.wait_sources[slot].key && source->watch) value_watch_drop(source);
        else slot++;
    }
    const llg_row_links_t* links = &g.row_links;
    for (size_t page = 0; page < (size_t)(links->span >> LLG_ROW_LINK_PAGE_SHIFT); page++) {
        for (size_t slot = 0; links->pages[page] && slot < LLG_ROW_LINK_PAGE_SLOTS; slot++) {
            llg_wait_source_t* source = links->pages[page][slot];
            if (source && source->watch) value_watch_drop(source);
        }
    }
}

typedef struct {
    const void** keys;
    size_t count;
    size_t capacity;
} llg_wait_keys_t;

static LLG_WARM void wait_key_add(llg_wait_keys_t* keys, const void* key) {
    if (!key) return;
    if (keys->count == keys->capacity) {
        if (keys->capacity > SIZE_MAX / 2) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "wait dependency count overflow");
            abort();
        }
        size_t capacity = keys->capacity ? keys->capacity * 2 : 8;
        const void** grown = (const void**)llg_checked_malloc(
            capacity, sizeof(*grown), "wait dependency keys");
        if (keys->count) memcpy(grown, keys->keys, keys->count * sizeof(*grown));
        free(keys->keys);
        keys->keys = grown;
        keys->capacity = capacity;
    }
    keys->keys[keys->count++] = key;
}

static void wait_dependency_key_add(llg_wait_keys_t* keys,
                                    const llg_wait_dependency_t* dependency) {
    wait_key_add(keys, dependency->sig ? (const void*)dependency->sig
                                       : (const void*)dependency->real);
}

static int32_t wait_key_compare(const void* left, const void* right) {
    uintptr_t a = (uintptr_t)*(const void* const*)left;
    uintptr_t b = (uintptr_t)*(const void* const*)right;
    return (a > b) - (a < b);
}

static int32_t wait_inline_fits(const sv4_t* value) {
    return llg_sv4_width(*value) <= 64u * LLG_WAIT_INLINE_LIMBS;
}

static void wait_inline_copy(llg_wait_t* wait, const sv4_t* value) {
    llg_wait_inline_payload_t* single = &wait->payload.single;
    single->width = llg_sv4_width(*value);
    single->is_signed = (int8_t)(llg_sv4_signed(*value) != 0);
    llg_sv4_export_vpi_words(*value, 0, single->words, LLG_WAIT_INLINE_LIMBS);
}

static int32_t wait_inline_same(llg_wait_t* wait, sv4_t value) {
    return llg_sv4_same_vpi_words(value, wait->payload.single.words,
                                 LLG_WAIT_INLINE_LIMBS);
}

// The retained record whose dependency list this wait borrows, if any.
static llg_wait_retained_t* wait_retained_of(const llg_wait_t* wait) {
    if (wait->kind != W_DEPS || !wait->proc) return NULL;
    llg_wait_retained_t* retained = wait->proc->retained_wait;
    return retained && retained->dependencies == wait->payload.expression.dependencies
               ? retained
               : NULL;
}

// Re-arm retained memberships in their original registration order, each at
// the head of its source list as a fresh registration would place it.
static void wait_retained_relink(llg_wait_t* wait, llg_wait_retained_t* retained) {
    for (size_t i = 0; i < retained->n_subscriptions; i++) {
        llg_wait_subscription_t* node = &retained->subscriptions[i];
        if (node->source->head != node) {
            *node->prev_link = node->next;
            if (node->next) node->next->prev_link = node->prev_link;
            wait_subscription_insert(node, &node->source->head);
        }
        node->wait = wait;
    }
    wait->subscriptions = retained->subscriptions;
    wait->n_subscriptions = retained->n_subscriptions;
}

// Release a process's retained dependency wait. Its memberships are dormant:
// callers drop it only while the process is not waiting on it.
static LLG_HOT void wait_retained_drop(llg_proc_t* proc) {
    llg_wait_retained_t* retained = proc ? proc->retained_wait : NULL;
    if (!retained) return;
    proc->retained_wait = NULL;
    for (size_t i = 0; i < retained->n_subscriptions; i++) {
        llg_wait_subscription_t* node = &retained->subscriptions[i];
        if (retained->changes) node->source->write_walkers--;
        wait_subscription_unlink(node);
    }
    free(retained->subscriptions);
    if (retained->changes) free(retained->changes->changes);
    free(retained->changes);
    sv4_destroy_array(retained->last, (size_t)retained->n);
    free(retained->last);
    free(retained->dependencies);
    free(retained);
}

// Append a change to an ordered wait's log unless it is already there.
static void wait_change_note(llg_wait_change_log_t* log, const void* key,
                             uint32_t bit) {
    for (uint32_t i = 0; i < log->n; i++)
        if (log->changes[i].key == key && log->changes[i].bit == bit) return;
    if (log->n < log->cap)
        log->changes[log->n++] = (llg_wait_change_t){key, bit};
}

static LLG_HOT void wait_subscriptions_register(llg_wait_t* wait) {
    llg_wait_retained_t* retained = wait_retained_of(wait);
    if (retained && retained->subscriptions) {
        wait_retained_relink(wait, retained);
        return;
    }
    if (wait->kind == W_EVENTS_INLINE || wait->kind == W_LEVEL_INLINE) {
        const void* key = wait->payload.single.specs[0].sig;
        if (!key) return;
        llg_wait_subscription_t* node = &wait->payload.single.subscription;
        wait->subscriptions = node;
        wait->n_subscriptions = 1;
        node->source = wait_source_get(key);
        node->wait = wait;
        wait_subscription_insert(node, &node->source->head);
        return;
    }
    llg_wait_keys_t keys = {0};
    if (wait->kind == W_EVENTS) {
        for (int32_t i = 0; i < wait->payload.expression.n; i++)
            wait_key_add(&keys, wait->payload.expression.specs[i].sig);
    } else if (wait->kind == W_DEPS) {
        for (int32_t i = 0; i < wait->payload.expression.n; i++)
            wait_dependency_key_add(&keys, &wait->payload.expression.dependencies[i]);
    } else if (wait->kind == W_MIXED) {
        for (int32_t i = 0; i < wait->payload.rare->mixed.n; i++)
            wait_key_add(&keys, wait->payload.rare->mixed.specs[i].sig);
    } else if (wait->kind == W_PROCESS) {
        wait_key_add(&keys, wait->payload.rare->process.target);
    } else if (wait->kind == W_LEVEL) {
        wait_key_add(&keys, wait->payload.rare->level.sig);
    } else if (wait->kind == W_EXPR) {
        for (int32_t i = 0; i < wait->payload.expression.n; i++) {
            const llg_expr_event_spec_t* spec = &wait->payload.expression.expressions[i];
            if (spec->event) continue;
            wait_key_add(&keys, spec->sig);
            wait_key_add(&keys, spec->real_sig);
            if (spec->n_dependencies > 0) {
                for (int32_t j = 0; j < spec->n_dependencies; j++)
                    wait_dependency_key_add(&keys, &spec->dependencies[j]);
            } else {
                for (int32_t j = 0; j < spec->n_reads; j++)
                    wait_key_add(&keys, spec->reads[j]);
            }
        }
    }
    if (!keys.count) return;
    llg_sort(keys.keys, keys.count, sizeof(*keys.keys), wait_key_compare);
    size_t unique = 0;
    for (size_t i = 0; i < keys.count; i++)
        if (!unique || keys.keys[i] != keys.keys[unique - 1])
            keys.keys[unique++] = keys.keys[i];
    wait->subscriptions = (llg_wait_subscription_t*)llg_checked_calloc(
        unique, sizeof(*wait->subscriptions), "wait subscriptions");
    wait->n_subscriptions = unique;
    int32_t write_walker = wait->kind == W_EXPR && wait->proc && (wait->proc->wait_gate & LLG_WAIT_GATE_ARMED);
    for (size_t i = 0; i < unique; i++) {
        llg_wait_subscription_t* node = &wait->subscriptions[i];
        node->source = wait_source_get(keys.keys[i]);
        node->wait = wait;
        // Head insertion matches the global list's reverse registration order.
        wait_subscription_insert(node, &node->source->head);
        if (write_walker) node->source->write_walkers++;
    }
    free(keys.keys);
    if (retained) {
        retained->subscriptions = wait->subscriptions;
        retained->n_subscriptions = wait->n_subscriptions;
        if (retained->changes)
            for (size_t i = 0; i < unique; i++) wait->subscriptions[i].source->write_walkers++;
    }
}

static void wait_inline_promote(llg_wait_t* wait, const sv4_t* value) {
    llg_event_spec_t spec = wait->payload.single.specs[0];
    llg_wait_subscription_t* old = &wait->payload.single.subscription;
    llg_wait_subscription_t* node = (llg_wait_subscription_t*)llg_checked_malloc(
        1, sizeof(*node), "wait subscriptions");
    *node = *old;
    *node->prev_link = node;
    if (node->next) node->next->prev_link = &node->next;
    wait->subscriptions = node;
    memset(&wait->payload, 0, sizeof(wait->payload));
    wait->kind = W_EVENTS;
    llg_wait_expression_payload_t* payload = &wait->payload.expression;
    payload->n = 1;
    payload->specs = (llg_event_spec_t*)llg_checked_malloc(
        1, sizeof(*payload->specs), "edge wait specifications");
    payload->last = (sv4_t*)llg_checked_calloc(
        1, sizeof(*payload->last), "edge wait snapshots");
    payload->specs[0] = spec;
    payload->last[0] = sv4_clone(value);
}

static LLG_HOT void remove_waiters_entry(llg_wait_t* w) {
    if (w->prev_link) {
        *w->prev_link = w->next;
        if (w->next) w->next->prev_link = w->prev_link;
        w->prev_link = NULL;
    }
    llg_wait_retained_t* retained = wait_retained_of(w);
    if (retained && w->subscriptions == retained->subscriptions) {
        // Dormant until the next re-arm or wait_retained_drop; an ordered
        // wait's memberships keep logging changes into its sink.
        llg_wait_t* dormant = w->proc->wait_ordered && retained->changes
                                  ? &retained->changes->sink
                                  : NULL;
        for (size_t i = 0; i < w->n_subscriptions; i++)
            w->subscriptions[i].wait = dormant;
        w->subscriptions = NULL;
        w->n_subscriptions = 0;
        return;
    }
    int32_t write_walker = w->kind == W_EXPR && w->proc && (w->proc->wait_gate & LLG_WAIT_GATE_ARMED);
    for (size_t i = 0; i < w->n_subscriptions; i++) {
        if (write_walker) w->subscriptions[i].source->write_walkers--;
        wait_subscription_unlink(&w->subscriptions[i]);
    }
    if (w->subscriptions != &w->payload.single.subscription)
        free(w->subscriptions);
    w->subscriptions = NULL;
    w->n_subscriptions = 0;
}

static LLG_HOT void remove_timed_entry(llg_wait_t* w) {
    llg_wait_t** pp = &g.timed_head;
    while (*pp) {
        if (*pp == w) {
            *pp = w->payload.timer.next;
            return;
        }
        pp = &(*pp)->payload.timer.next;
    }
}

static llg_wait_rare_t* wait_rare_allocate(llg_wait_t* wait,
                                           const char* description) {
    llg_wait_rare_t* payload = (llg_wait_rare_t*)llg_checked_calloc(
        1, sizeof(*payload), description);
    wait->payload.rare = payload;
    return payload;
}

static void insert_zero_wait(llg_wait_t* w, llg_region_t region) {
    if (!region_valid(region)) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid execution region %" PRId32 " for zero-delay wait", (int32_t)region);
        llg_last_failure = 1;
        g.finish = 1;
        return;
    }
    w->resume_region = region;
    w->payload.timer.region_next = NULL;
    llg_wait_queue_t* queue = &g.zero_waits[region];
    if (queue->tail) {
        queue->tail->payload.timer.region_next = w;
    } else {
        queue->head = w;
    }
    queue->tail = w;
}

// A zero-delay wait sits in the queue of its resume region (insert_zero_wait),
// so a timed wake, which runs every time step, searches one queue.
static void remove_zero_wait_entry(llg_wait_t* w) {
#ifdef LLG_CO_DEBUG
    for (int32_t i = 0; i < LLG_REGION_COUNT; i++) {
        if (i == (int32_t)w->resume_region) continue;
        for (llg_wait_t* q = g.zero_waits[i].head; q; q = q->payload.timer.region_next) {
            if (q == w) {
                llg_msg(LLG_MSG_INTERNAL, NULL, "zero-delay wait queued outside its resume region");
                abort();
            }
        }
    }
#endif
    if (!region_valid(w->resume_region)) return;
    llg_wait_queue_t* queue = &g.zero_waits[w->resume_region];
    llg_wait_t** pp = &queue->head;
    while (*pp) {
        if (*pp == w) {
            *pp = w->payload.timer.region_next;
            if (queue->tail == w) {
                queue->tail = NULL;
                for (llg_wait_t* q = queue->head; q; q = q->payload.timer.region_next)
                    queue->tail = q;
            }
            w->payload.timer.region_next = NULL;
            return;
        }
        pp = &(*pp)->payload.timer.region_next;
    }
}

static LLG_HOT llg_proc_t* dequeue_region(llg_region_t region) {
    llg_proc_queue_t* queue = &g.process_queues[region];
    llg_proc_t* p = queue->head;
    if (!p) return NULL;
    queue->head = p->next_region;
    if (!queue->head) {
        queue->tail = NULL;
        region_queue_note(region);
    }
    p->next_region = NULL;
    p->queued = 0;
    return p;
}

static LLG_HOT void remove_region_entry(llg_proc_t* p) {
    for (int32_t i = 0; i < LLG_REGION_COUNT; i++) {
        llg_proc_queue_t* queue = &g.process_queues[i];
        llg_proc_t** pp = &queue->head;
        while (*pp) {
            if (*pp == p) {
                *pp = p->next_region;
                if (queue->tail == p) {
                    queue->tail = NULL;
                    for (llg_proc_t* q = queue->head; q; q = q->next_region)
                        queue->tail = q;
                }
                p->next_region = NULL;
                p->queued = 0;
                region_queue_note((llg_region_t)i);
                return;
            }
            pp = &(*pp)->next_region;
        }
    }
}

static void remove_inactive_entry(llg_wait_t* w) {
    remove_zero_wait_entry(w);
}

static int32_t semaphore_key_count(sv4_t value, uint64_t* result) {
    int64_t signed_value = 0;
    if (!result || !sv4_to_index_i64(value, &signed_value) || signed_value < 0) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "semaphore key count must be a known nonnegative integral value");
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    *result = (uint64_t)signed_value;
    return 1;
}

// Remove a blocked get without changing the semaphore's available keys.  This
// is used by process cancellation and teardown before the process storage is
// reclaimed, so a killed waiter can never consume a later put. Removing a
// waiter never lets another one proceed: every request still queued after a
// service needs more keys than are available.
static LLG_WARM void semaphore_waiter_unlink(llg_wait_t* wait) {
    if (!wait || wait->kind != W_SEMAPHORE || !wait->payload.rare ||
        !wait->payload.rare->semaphore.waiter)
        return;
    llg_wait_semaphore_payload_t* payload = &wait->payload.rare->semaphore;
    llg_semaphore_wait_t* node = payload->waiter;
    llg_semaphore_t* semaphore = payload->semaphore ? payload->semaphore : node->owner;
    if (semaphore) {
        llg_semaphore_wait_t* previous = NULL;
        llg_semaphore_wait_t** slot = &semaphore->wait_head;
        while (*slot && *slot != node) {
            previous = *slot;
            slot = &(*slot)->next;
        }
        if (*slot == node) {
            *slot = node->next;
            if (semaphore->wait_tail == node) semaphore->wait_tail = previous;
        }
    }
    free(node);
    payload->semaphore = NULL;
    payload->waiter = NULL;
    payload->keys = 0;
}

/* Grant keys to every queued request that fits, in arrival order (SV 15.3.3:
 * the queue is FIFO and preserves arrival order). A request that needs more
 * keys than are available does not block a later, smaller one (decision
 * AB-N4). A suspended waiter stays a candidate (AB-N1): it takes its keys
 * while suspended and continues when resumed. Keys are taken at the grant,
 * so a waiter killed before it runs does not return them. */
static void semaphore_wake_available(llg_semaphore_t* semaphore) {
    if (!semaphore) return;
    llg_semaphore_wait_t* previous = NULL;
    llg_semaphore_wait_t* node = semaphore->wait_head;
    while (node && semaphore->available > 0) {
        llg_semaphore_wait_t* next = node->next;
        llg_proc_t* proc = node->proc;
        llg_wait_t* wait = proc ? &proc->wait : NULL;
        int32_t stale = !proc || !wait || wait->kind != W_SEMAPHORE ||
                    !wait->payload.rare || wait->payload.rare->semaphore.waiter != node;
        if (!stale && node->keys > semaphore->available) {
            previous = node;
            node = next;
            continue;
        }
        if (previous)
            previous->next = next;
        else
            semaphore->wait_head = next;
        if (semaphore->wait_tail == node) semaphore->wait_tail = previous;
        if (!stale) {
            semaphore->available -= node->keys;
            wait->payload.rare->semaphore.semaphore = NULL;
            wait->payload.rare->semaphore.waiter = NULL;
            wait->payload.rare->semaphore.keys = 0;
        }
        free(node);
        if (!stale) wake_proc(proc);
        node = next;
    }
}

// Remove a W_EVENT/W_MIXED waiter from every named-event list it registered
// on; defined below with the other named-event helpers.
static void event_unlink(llg_wait_t* w);

static LLG_HOT void insert_timed(llg_wait_t* w) {
    llg_wait_t** pp = &g.timed_head;
    while (*pp && (*pp)->payload.timer.time <= w->payload.timer.time)
        pp = &(*pp)->payload.timer.next;
    w->payload.timer.next = *pp;
    *pp = w;
}

static void free_expression_wait(llg_wait_t* w) {
    llg_wait_expression_payload_t* payload = &w->payload.expression;
    if (!payload->expressions) return;
    for (int32_t i = 0; i < payload->n; i++) {
        llg_frame_release((llg_frame_t*)payload->expressions[i].eval_context);
        llg_frame_release((llg_frame_t*)payload->expressions[i].condition_context);
        free(payload->expressions[i].reads);
        free(payload->expressions[i].dependencies);
    }
    free(payload->expressions);
    payload->expressions = NULL;
}

static LLG_HOT void wait_payload_release(llg_wait_t* wait) {
    if (!wait) return;
    llg_process_handle_t* process_target = NULL;
    switch (wait->kind) {
        case W_EVENTS_INLINE:
        case W_LEVEL_INLINE:
            break;
        case W_EVENTS:
            free(wait->payload.expression.specs);
            goto snapshots;
        case W_DEPS:
            if (wait_retained_of(wait)) break;
            free(wait->payload.expression.dependencies);
            goto snapshots;
        case W_EXPR:
            free_expression_wait(wait);
            free(wait->payload.expression.real_last);
            free(wait->payload.expression.gate_open);
            free(wait->payload.expression.evs);
        snapshots:
            sv4_destroy_array(wait->payload.expression.last,
                              wait->payload.expression.last
                                  ? (size_t)wait->payload.expression.n
                                  : 0);
            free(wait->payload.expression.last);
            break;
        case W_EVENT:
            if (wait->payload.event.evs != &wait->payload.event.inline_ev)
                free(wait->payload.event.evs);
            break;
        case W_MIXED:
            if (wait->payload.rare) {
                llg_wait_mixed_payload_t* mixed = &wait->payload.rare->mixed;
                free(mixed->specs);
                sv4_destroy_array(mixed->last,
                                  mixed->last ? (size_t)mixed->n : 0);
                free(mixed->last);
                free(mixed->evs);
            }
            break;
        case W_EVENT_ORDER:
            if (wait->payload.rare) {
                free(wait->payload.rare->order.evs);
                free(wait->payload.rare->order.sequence);
            }
            break;
        case W_LEVEL:
            if (wait->payload.rare)
                sv4_destroy(&wait->payload.rare->level.value);
            break;
        case W_PROCESS:
            if (wait->payload.rare)
                process_target = wait->payload.rare->process.target;
            break;
        case W_MAILBOX_PUT:
            if (wait->payload.rare)
                mailbox_value_destroy(&wait->payload.rare->mailbox_put.value);
            break;
        default:
            break;
    }
    if (wait->kind != W_TIME && wait->kind != W_EVENTS &&
        wait->kind != W_DEPS && wait->kind != W_EXPR &&
        wait->kind != W_EVENT && wait->kind != W_EVENT_TRIGGERED &&
        wait->kind != W_EVENTS_INLINE && wait->kind != W_LEVEL_INLINE &&
        wait->kind != W_NONE)
        free(wait->payload.rare);
    memset(&wait->payload, 0, sizeof(wait->payload));
    wait->kind = W_NONE;
    if (process_target) llg_process_release(process_target);
}

static void release_expression_contexts(const llg_expr_event_spec_t* specs, int32_t n) {
    if (!specs) return;
    for (int32_t i = 0; i < n; i++) {
        llg_frame_release((llg_frame_t*)specs[i].eval_context);
        llg_frame_release((llg_frame_t*)specs[i].condition_context);
    }
}

static void free_deferred_trigger(llg_deferred_trigger_t* trigger) {
    if (!trigger) return;
    if (trigger->occurred) llg_cancel_region_callback(trigger->occurrence);
    for (int32_t i = 0; i < trigger->n; i++) {
        llg_frame_release((llg_frame_t*)trigger->specs[i].eval_context);
        llg_frame_release((llg_frame_t*)trigger->specs[i].condition_context);
        free(trigger->specs[i].reads);
        free(trigger->specs[i].dependencies);
    }
    free(trigger->specs);
    sv4_destroy_array(trigger->last, trigger->last ? (size_t)trigger->n : 0);
    free(trigger->last);
    free(trigger->real_last);
    if (trigger->action_frame) llg_frame_release(trigger->action_frame);
    free(trigger);
}

static void free_deferred_triggers(void) {
    while (g.deferred_triggers) {
        llg_deferred_trigger_t* next = g.deferred_triggers->next;
        free_deferred_trigger(g.deferred_triggers);
        g.deferred_triggers = next;
    }
    g.deferred_trigger_tail = NULL;
}
