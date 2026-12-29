
// ── $monitor / $strobe state ──────────────────────────────────────────────────

// One registered display list that re-prints when a value it reads changes.
// `$monitor` owns the single `primary` entry (a new call replaces it and the
// `$monitoron/$monitoroff` flag governs it); every `$fmonitor` is independent
// and lives until `$fclose` removes its last channel (SV 21.3.1, 21.3.2).
typedef struct llg_monitor_state {
    struct llg_monitor_state* next;
    int32_t primary;         // the `$monitor` display list
    int32_t dead;            // every channel closed; swept at the next safe point
    int32_t poll;            // re-evaluate every slot (handle-selected reads)
    int32_t dirty;           // a trigger signal changed since the last check
    int32_t force_report;    // registration or enable requires one report
    char* fmt;           // strdup'd format string
    int32_t n;               // number of displayed arguments
    llg_mon_eval_fn eval;
    sv4_t* last;         // last-printed argument values (n)
    sv4_t* work;         // scratch buffer the eval fn fills (n)
    sv4_t** reads;       // trigger signal pointers (not display-only values)
    int32_t n_reads;
    llg_display_eval_fn typed_eval;
    llg_fmt_arg_t* typed_last;
    llg_fmt_arg_t* typed_work;
    llg_display_read_t* typed_reads;  // fixed entries, then resolved ones
    int32_t n_typed_reads;
    llg_monitor_reads_fn resolve;     // refills the last n_resolved entries
    int32_t n_resolved;
    void* context;       // class-method receiver of `typed_eval`; a GC root
    uint8_t* time_args;  // per argument: only reads time; NULL when none
    char* scope;
    int32_t typed;
    uint32_t descriptor;
    llg_region_t region;
} llg_monitor_state_t;

// Defined with the monitors; the write paths and run teardown call them.
static void llg_monitor_target_changed(const void* target, int32_t kind);
static void llg_monitors_free_all(void);
static void llg_monitors_cancel_slot(uint32_t slot);

typedef struct llg_strobe {
    struct llg_strobe* next;
    char* fmt;           // strdup'd format string
    int32_t n;
    llg_mon_eval_fn eval;
    sv4_t* work;         // scratch buffer the eval fn fills (n)
    llg_display_eval_fn typed_eval;
    llg_fmt_arg_t* typed_work;
    void* context;       // class-method receiver of `typed_eval`; a GC root
    char* scope;
    int32_t typed;
    uint32_t descriptor;
    llg_region_t region;
} llg_strobe_t;

typedef struct {
    llg_proc_t* head;
    llg_proc_t* tail;
} llg_proc_queue_t;

// A combinational member (combinational.c): not started, idle, waiting in
// its rank's queue, or being evaluated.
enum { LLG_COMB_UNSTARTED = 0, LLG_COMB_IDLE, LLG_COMB_QUEUED, LLG_COMB_RUNNING };

typedef struct {
    llg_comb_fn_t fn;
    void* context;
    const char* label;
    uint32_t outputs;  // its first entry of llg_comb_t.outputs
    uint8_t flags;     // LLG_COMB_WAITS_FIRST
} llg_comb_slot_t;

// The queue of one rank: the members marked at that rank, in mark order, in
// a ring of `mask` + 1 entries of llg_comb_t.slots from `first`. The ring
// holds every member of the rank, as a member is queued at most once.
typedef struct {
    uint32_t first;
    uint32_t mask;
    uint32_t head;  // count of members taken
    uint32_t tail;  // count of members queued
} llg_comb_queue_t;

// A member that reads a storage, with its rank: bits [lsb, lsb + width), or
// every change when `width` is 0.
typedef struct {
    uint32_t member;
    uint32_t rank;
    uint32_t lsb;
    uint32_t width;
} llg_comb_reader_t;

// The members that read one storage, and the permanent subscription at the
// end of its row through which every other writer's publication marks them.
typedef struct {
    llg_wait_subscription_t node;  // first: comb_published finds the fanout from it
    uint32_t first;                // its readers in llg_comb_t.readers
    // Their count (LLG_COMB_READERS), with LLG_COMB_DOMAIN_READERS set while
    // a subscribed clock domain member reads the storage (domains.c,
    // "Skipping idle turns"): the fanout keeps its size.
    uint32_t count;
    // The storage's plain-store fact (plain_store_learn).
    uint64_t quiet;
    // A copy of the first of its readers, if any, in the line the stores
    // read for the plain-store rule.
    llg_comb_reader_t reader;
} llg_comb_fanout_t;

#define LLG_COMB_READERS 0x7fffffffu
#define LLG_COMB_DOMAIN_READERS 0x80000000u

// The combinational members and those waiting to run (combinational.c).
typedef struct {
    // By member, in the order of the model's table.
    llg_comb_slot_t* members;
    uint32_t* member_ranks;  // from 1
    uint8_t* states;
    const llg_comb_member_t* table;
    uint32_t count;
    // By rank - 1: its queue, and one queue that stays empty behind the last
    // rank; the rings of all of them.
    llg_comb_queue_t* queues;
    uint32_t* slots;
    uint64_t* pending;       // bit rank - 1: that queue is not empty
    uint64_t* summary;       // bit w: pending[w] is not zero (same block)
    uint32_t ranks;          // the highest rank the model gave
    uint32_t pending_count;  // members in the queues
    uint32_t low;            // no queue below this index has a member
    // Set while members are pending and the hold is over: the Active region
    // runs the carrier before its queue.
    uint32_t ready;
    // Set until the first Active queue of the run has emptied.
    uint32_t hold;
    // Set while a pass evaluates members.
    uint32_t passing;
    // One more than the member being evaluated, 0 between evaluations: a
    // record opened meanwhile does not mark that member at its check
    // (llg_change_t.comb_writer).
    uint32_t evaluating;
    // The first output of the member being evaluated.
    uint32_t output_base;
    uint32_t n_outputs;
    uint32_t n_fanouts;
    // On a line boundary, behind the address of their block
    // (comb_build_fanouts).
    llg_comb_fanout_t* fanouts;
    llg_comb_reader_t* readers;
    // By member output (`llg_comb_slot_t.outputs` + k): the fanout of the
    // signal it stores.
    llg_comb_fanout_t** outputs;
    // The temporaries every member evaluation uses.
    sv4_t* temps;
    size_t n_temps;
    // The runner of the settle passes, and the start tokens.
    llg_proc_t* carrier;
    llg_proc_t** tokens;
    size_t n_tokens;
    size_t token_capacity;
    // The waiter of every fanout's subscription (W_COMB).
    llg_wait_t sentinel;
    // By member, from llg_comb_fuse until the hold ends: one more than the
    // root of the group it is absorbed into, or 0. NULL without groups.
    uint32_t* fused_into;
} llg_comb_t;

typedef struct {
    llg_wait_t* head;
    llg_wait_t* tail;
} llg_wait_queue_t;

typedef struct llg_region_callback {
    struct llg_region_callback* next;
    llg_region_t region;
    uint64_t time;
    uint64_t sequence;
    llg_region_callback_fn callback;
    void* data;
} llg_region_callback_t;

// One pending or matured deferred immediate-assertion report (SV 16.4.1).
// Each execution of `assert #0` that has something to report appends one
// record to the process's deferred assertion report queue. All pending
// records of a time-step pass live in one issue-ordered array; `owner_prev`
// links the records of one process (index + 1, 0 = none) so a flush point
// (SV 16.4.2) clears that process's queue without scanning the others. The
// owner is a stable per-run process identity rather than a process pointer,
// because a completed process can be reclaimed before its reports execute.
typedef struct llg_deferred_assertion_report {
    uint64_t owner;
    uint64_t identity;
    const char* label;
    const char* location;
    const char* scope;
    llg_deferred_assertion_fn action;
    llg_frame_t* frame;
    // Outermost named activation of the issuing process at issue time, so a
    // `disable` of that scope can flush the report even after the process
    // has left the block (SV 16.4.4). Zero when it has none.
    uint32_t scope_declaration;
    uint32_t scope_instance;
    uint32_t owner_prev;
    uint8_t kind;
    uint8_t passed;
    uint8_t live; // cleared when flushed, cancelled or killed before maturing
    // Queued only to count assertion coverage: no report or action runs.
    uint8_t count_only;
    llg_acov_item_t* acov; // assertion coverage item, or NULL
    // A pending procedural concurrent assertion instance (SV 16.15.6, kind
    // LLG_DEFERRED_PROCEDURAL) shares this queue and its flush points; it
    // names the assertion it starts when it matures, NULL otherwise.
    struct llg_concurrent_assertion* procedural;
} llg_deferred_assertion_report_t;

// Growable report array; capacity is retained across time steps so a steady
// stream of reports allocates nothing.
typedef struct llg_deferred_report_queue {
    llg_deferred_assertion_report_t* items;
    uint32_t count;
    uint32_t capacity;
} llg_deferred_report_queue_t;

// Deferred assertions can be controlled before their first execution. Retain
// selector rules, not only entries for reports that happen to exist already.
typedef struct llg_assertion_rule {
    struct llg_assertion_rule* next;
    char* scope; // NULL means the whole design
    uint64_t assertion_type, directive_type;
    /* Which control the rule sets: checking (SV 20.11) or one action class
     * (SV 20.12); see LLG_ASSERTION_RULE_*. */
    int32_t field;
    int32_t enabled;
} llg_assertion_rule_t;
static llg_assertion_rule_t* llg_assertion_rules;
enum {
    LLG_ASSERTION_RULE_CHECK = 0,
    LLG_ASSERTION_RULE_PASS = 1,
    LLG_ASSERTION_RULE_VACUOUS = 2,
    LLG_ASSERTION_RULE_FAIL = 3,
};

/* A filter in front of an address index: one bit for each key the index
 * holds, at LLG_ADDRESS_FILTER_BITS bits per index entry. A clear bit proves
 * the key absent, so a lookup that would miss, the common case on a write's
 * path, costs one multiply and one load instead of a probe. Bits are only set:
 * a key the index drops keeps its bit, a false positive, until the owner
 * rebuilds the filter from its live keys (address_filter_reset). `ones`
 * counts the set bits, so an owner whose keys come and go can tell stale
 * bits from a key that only came back to its own bit. */
typedef struct {
    uint64_t* words;
    size_t ones;
    uint32_t shift; /* a key's bit is the top 64 - shift bits of its product */
} llg_address_filter_t;

enum {
    /* Indexes are at most half or three quarters full, so the filter has at
     * least 5 bits per key: about 1 in 6 missing keys passes, and the filter
     * takes a 32nd of the memory of 16-byte index entries. */
    LLG_ADDRESS_FILTER_BITS = 4u,
};

/* The key's bit: the top bits of one multiply (Fibonacci hashing), cheaper
 * on a write's path than address_hash. Every other address of some
 * power-of-two strides lands on few bits and passes more often than the
 * density says; such a key costs the probe the filter would have saved.
 * Folding the product's halves avoids that at a cost on every lookup that
 * measured higher (docs/sim_performance_tradeoffs.md, writes without row
 * lookups). */
LLG_CO_INLINE size_t address_filter_bit(const llg_address_filter_t* filter, const void* key) {
    return (size_t)(((uint64_t)(uintptr_t)key * UINT64_C(0x9e3779b97f4a7c15)) >> filter->shift);
}

/* Whether the index may hold `key`. The filter must have been reset. */
LLG_CO_INLINE int32_t address_filter_maybe(const llg_address_filter_t* filter, const void* key) {
    size_t bit = address_filter_bit(filter, key);
    return (int32_t)(filter->words[bit / 64] >> (bit % 64) & 1u);
}

static void address_filter_set(llg_address_filter_t* filter, const void* key) {
    size_t bit = address_filter_bit(filter, key);
    uint64_t mask = UINT64_C(1) << (bit % 64);
    filter->ones += (filter->words[bit / 64] & mask) == 0;
    filter->words[bit / 64] |= mask;
}

/* An empty filter for an index of `entries` entries, a power of two; the
 * caller sets the bits of the keys it keeps. */
static void address_filter_reset(llg_address_filter_t* filter, size_t entries, const char* what) {
    if (entries > SIZE_MAX / LLG_ADDRESS_FILTER_BITS) llg_fatal_allocation(what, entries, 1);
    size_t bits = entries * LLG_ADDRESS_FILTER_BITS;
    if (bits < 64) bits = 64;
    uint32_t shift = 64u;
    for (size_t size = bits; size > 1; size /= 2) --shift;
    filter->ones = 0;
    if (filter->words && shift == filter->shift) {
        memset(filter->words, 0, bits / 8);
        return;
    }
    free(filter->words);
    filter->words = (uint64_t*)llg_checked_calloc(bits / 64, sizeof(uint64_t), what);
    filter->shift = shift;
}

static void address_filter_release(llg_address_filter_t* filter) {
    free(filter->words);
    *filter = (llg_address_filter_t){0};
}

/* Insert-only index from an address to the runtime record registered for it
 * (sampled values, clock signals). A slot holds the record alone: each record
 * type keeps its key, a pointer compared for identity, at a fixed offset that
 * the callers of one index pass. The records stay owned by their lists and
 * the index is dropped at cleanup. A lookup is one hash and a short probe,
 * where a list walk grows with the number of registered records, and the
 * filter turns most addresses without a record away before the hash. */
typedef struct {
    void** items;    // open addressing, linear probe; NULL is an empty slot
    size_t capacity; // zero or a power of two
    size_t count;
    llg_address_filter_t filter; // every key, rebuilt as the index grows
} llg_address_index_t;
#define LLG_ADDRESS_INDEX_INITIAL 16u

static size_t address_hash(const void* key) {
    uint64_t hash = (uint64_t)(uintptr_t)key;
    hash ^= hash >> 30;
    hash *= UINT64_C(0xbf58476d1ce4e5b9);
    hash ^= hash >> 27;
    hash *= UINT64_C(0x94d049bb133111eb);
    hash ^= hash >> 31;
    return (size_t)hash;
}

static const void* address_index_key(const void* item, size_t key_offset) {
    const void* key;
    memcpy(&key, (const uint8_t*)item + key_offset, sizeof(key));
    return key;
}

static LLG_HOT void* address_index_find(const llg_address_index_t* index, const void* key,
                                        size_t key_offset) {
    if (!index->count || !key || !address_filter_maybe(&index->filter, key)) return NULL;
    size_t mask = index->capacity - 1;
    for (size_t slot = address_hash(key) & mask; index->items[slot]; slot = (slot + 1) & mask)
        if (address_index_key(index->items[slot], key_offset) == key) return index->items[slot];
    return NULL;
}

// The key of `item` must be non-null and absent; the table stays at most
// three quarters full.
static void address_index_insert(llg_address_index_t* index, void* item, size_t key_offset) {
    if (index->count >= index->capacity - index->capacity / 4) {
        if (index->capacity > SIZE_MAX / 2)
            llg_fatal_allocation("address index", index->capacity, 2);
        size_t capacity = index->capacity ? index->capacity * 2 : LLG_ADDRESS_INDEX_INITIAL;
        void** items = (void**)llg_checked_calloc(capacity, sizeof(*items), "address index");
        for (size_t old = 0; old < index->capacity; old++) {
            if (!index->items[old]) continue;
            size_t slot =
                address_hash(address_index_key(index->items[old], key_offset)) & (capacity - 1);
            while (items[slot]) slot = (slot + 1) & (capacity - 1);
            items[slot] = index->items[old];
        }
        free(index->items);
        index->items = items;
        index->capacity = capacity;
        address_filter_reset(&index->filter, capacity, "address index filter");
        for (size_t at = 0; at < capacity; at++)
            if (items[at]) address_filter_set(&index->filter, address_index_key(items[at], key_offset));
    }
    size_t mask = index->capacity - 1;
    size_t slot = address_hash(address_index_key(item, key_offset)) & mask;
    while (index->items[slot]) slot = (slot + 1) & mask;
    index->items[slot] = item;
    index->count++;
    address_filter_set(&index->filter, address_index_key(item, key_offset));
}

static void address_index_release(llg_address_index_t* index) {
    free(index->items);
    address_filter_release(&index->filter);
    *index = (llg_address_index_t){0};
}

// The state byte of a clock domain member that may skip (domains.c).
enum { LLG_DOMAIN_SKIP_RUN = 1u, LLG_DOMAIN_SKIP_SUBSCRIBED = 2u };

// The clock domains (domains.c).
typedef struct {
    // The domain whose turn runs its members, else NULL.
    struct llg_domain* running;
    // Every domain, newest first.
    struct llg_domain* all;
    // By the first signal of the list: one domain of those whose list
    // starts with it (llg_domain_t.same_key links the others).
    llg_address_index_t index;
} llg_domains_t;

// Skipping idle turns of clock domain members (domains.c). It stands at the
// end of the runtime state (llg_rt_ctx_t.domain_skips), so that no field of
// the scheduler moves with it. The state of each member that may skip (by
// skip id: its window and its state byte), the member whose read set llg_domain_skip_reads took last (until
// it joins), the read sets until the first turn of any domain builds their
// readers, then the readers by fanout, the fanouts of storage no
// combinational member reads with that storage (`fanout_keys`), and by skip
// id the fanouts its member reads (`fanout_first`, one more entry than
// members). A fanout's index is its place among the combinational fanouts the
// build found (`n_comb_fanouts`), or that count plus its place in `fanouts`;
// by index, `reader_first` places its readers (one more entry than fanouts)
// and `fanout_active` counts their subscribed members. `member_fanouts` holds
// an index per read set entry, LLG_DOMAIN_SKIP_NONE for a storage its member
// named before.
typedef struct {
    struct llg_domain_skip* windows;
    // By skip id: LLG_DOMAIN_SKIP_RUN when the member's next turn runs (a
    // mark or a turn that was not idle set it), LLG_DOMAIN_SKIP_SUBSCRIBED
    // while it is subscribed.
    uint8_t* skip_state;
    uint32_t n_skips;
    uint32_t skip_capacity;
    const llg_proc_t* reads_owner;
    struct llg_domain_entry* entries;
    size_t n_entries;
    size_t entry_capacity;
    int32_t built;
    llg_comb_reader_t* readers;
    llg_comb_fanout_t* fanouts;
    const void** fanout_keys;
    uint32_t n_fanouts;
    uint32_t n_comb_fanouts;
    uint32_t* reader_first;
    uint32_t* fanout_active;
    uint32_t* member_fanouts;
    uint32_t* fanout_first;
#ifdef LLG_DOMAIN_SKIP_REPORT
    // Test builds: the turns of members that may skip, the skipped ones, and
    // the turns every member ran.
    uint64_t skip_turns;
    uint64_t skipped;
    uint64_t member_turns;
    uint64_t untracked_turns;
    uint64_t parked_turns;
#endif
} llg_domain_skips_t;

typedef struct llg_sampled_value {
    struct llg_sampled_value* next;
    sv4_t* signal;
    sv4_t value;
    struct llg_sampled_history* history; // newest first, one entry per slot
    struct llg_sampled_history* history_tail;
    uint64_t history_ticks; // deepest clocking skew read from this history
    uint8_t historied;      // on g.sampled (keeps history), else g.sampled_values
    // 1 + its index in g.sampled_watches for an input of settling batch
    // members or followed history domains, which is on no list unless
    // historied; else 0.
    uint32_t watch;
} llg_sampled_value_t;

struct llg_sampled_domain;

/* A signal image that settling batch members (llg_assertion_register_inputs)
 * or followed history domains (llg_sampled_register_domain_inputs) read:
 * each Preponed sample compares before it copies, and a change clears the
 * settled outcomes of the `reader_count` member positions at `readers` and
 * makes the `domain_count` domains at `domains` evaluate at their next
 * tick. The compare reads the watch's pair at the same index of
 * g.sampled_watch_pairs. */
typedef struct {
    llg_sampled_value_t* record;
    uint32_t* readers;
    uint32_t reader_count;
    uint32_t domain_count;
    struct llg_sampled_domain** domains;
} llg_sampled_watch_t;

/* What each Preponed sample compares for a watch, kept apart so the compare
 * loop reads one dense array: the image (the record's value) and its
 * signal. */
typedef struct {
    sv4_t* image;
    const sv4_t* signal;
} llg_sampled_watch_pair_t;

/* Preponed snapshot of one real variable; the value is numeric, never a
 * packed bit image. */
typedef struct llg_sampled_real {
    struct llg_sampled_real* next;
    double* signal;
    double value;
} llg_sampled_real_t;

// The Preponed image of the cells of one dense unpacked array that a sampled
// expression selects (sampling.c). Exactly one of `cells` and `real_cells`
// is set; the image is runtime-owned. A publication of a cell lists it in
// `changed`, and a Preponed sample copies only the listed cells, so a time
// slot costs what was written, not the array size.
typedef struct llg_sampled_cells {
    struct llg_sampled_cells* next;
    const sv4_t* cells;
    sv4_t* image;
    const double* real_cells;
    double* real_image;
    size_t count;
    uintptr_t base;        // address of the first live cell
    size_t bytes;          // bytes of live cells from `base`
    uint8_t* listed;       // 1 while the cell is in `changed`
    size_t* changed;       // cells written since the last sample, at most `count`
    size_t changed_count;
    int32_t whole;             // the next sample copies every cell
    // Settling batch members and followed domains that read the image
    // (llg_sampled_watch_t).
    uint32_t* readers;
    uint32_t reader_count;
    uint32_t domain_count;
    struct llg_sampled_domain** domains;
} llg_sampled_cells_t;

typedef struct llg_sampled_history {
    struct llg_sampled_history* next; // older
    struct llg_sampled_history* prev; // newer
    uint64_t time;
    sv4_t value;
} llg_sampled_history_t;

/* One sampled history domain (IEEE 1800-2009 16.9.3): an expression sampled
 * on one clock. `samples`/`ticks`/`times` form a ring of runs, newest at
 * `newest`: a run is one sample taken at consecutive ticks, numbered from 1
 * in `tick_count` order; `ticks` holds the number of each run's last tick
 * and `times` the time step of the newest run's last tick. Only a followed
 * domain (below) extends a run; every other tick starts one. The ring grows
 * up to `limit` runs (the deepest `$past` read plus the current step), which
 * hold at least that many ticks, and is then reused in place. */
typedef struct llg_sampled_domain {
    struct llg_sampled_clock* clock;
    llg_sampled_domain_eval_fn value;
    void* data;
    sv4_t initial;
    sv4_t* samples;
    uint64_t* ticks;
    uint64_t* times;
    uint64_t tick_count;
    size_t capacity;
    size_t limit;
    size_t count;
    size_t newest;
    // Preponed value of `current_time` for status calls in a step without a
    // tick; Preponed values cannot change within the step.
    sv4_t current;
    uint64_t current_time;
    int32_t current_valid;
    // Settling batch members that read the domain (llg_sampled_watch_t),
    // their deepest `window` of latest samples, and how many ticks in a row
    // sampled the value before them (saturating; the initial value counts
    // as every tick before the first).
    uint32_t* readers;
    uint32_t reader_count;
    uint32_t window;
    uint32_t quiet;
    // A followed domain's sample reads only watched inputs
    // (llg_sampled_register_domain_inputs); `stale` while one of them may
    // have changed since its last evaluation. Others stay stale.
    uint8_t followed;
    uint8_t stale;
} llg_sampled_domain_t;

/* Ticks shared by every domain sampled on one clocking event and gate. Edge
 * clocks are found by the signal write hook; event clocks tick from their
 * generated waiting process. */
typedef struct llg_sampled_clock {
    struct llg_sampled_clock* next_edge;
    // The next edge clock on the same signal, in next_edge order.
    struct llg_sampled_clock* next_signal;
    sv4_t* signal;
    int32_t edge;
    llg_sampled_gate_fn gate;
    void* data;
    llg_sampled_domain_t** domains;
    size_t n_domains;
    size_t domains_capacity;
    /* Time + 1 of the step in which the clock last ticked (0: never), read
     * by assertions with global clocking future sampled value functions. */
    uint64_t tick_time1;
    /* The gate at the last write of a deferred change (AA-D6). */
    uint8_t gate_open;
} llg_sampled_clock_t;

/* What one signal clocks: the sampled-value edge clocks on it, in the order of
 * g.sampled_edge_clocks, and the concurrent assertions with it as leading or
 * extra clock, by ascending position in g.assertion_hot (registration
 * order). Found through g.clock_signals, so a change of a signal that clocks
 * nothing costs one probe and an edge visits only what it clocks. Records
 * last until cleanup, like the registrations they index. */
typedef struct llg_clock_signal {
    struct llg_clock_signal* next; // every record
    const sv4_t* signal;
    llg_sampled_clock_t* sampled;
    size_t* assertions;
    size_t assertion_count;
    size_t assertion_capacity;
    // The batches of compiled predicate assertions the signal leads, whose
    // members are not in `assertions` (assertion_batch_edge).
    struct llg_assertion_batch** batches;
    uint32_t batch_count;
    // Bit `1 << kind` for each LLG_EV_* edge an assertion takes from the
    // signal: a change matching none of them reaches no assertion.
    uint8_t assertion_edges;
    // The event order of the latest change matching each LLG_EV_* kind
    // that reached the assertions (assertion_enable_pending_edge).
    uint64_t edge_order[3];
} llg_clock_signal_t;

/* A batch of compiled predicate assertions (llg_assertion_batch_row_t in
 * llg_rt.h): the positions of its members in g.assertion_hot, ascending,
 * and its chunk functions. Batches last until cleanup; a pending one waits
 * on g.assertion_batches_pending for the Observed pass. */
struct llg_assertion_batch {
    sv4_t* clock;
    /* The members' positions, ascending: owned, filled as they register. */
    uint32_t* positions;
    /* Owned, filled as the chunk rows register. */
    llg_assertion_batch_fn* chunks;
    struct llg_assertion_batch* pending_next;
    uint32_t members;
    uint32_t registered;
    uint32_t chunk_count;
    uint32_t chunk_members;
    uint32_t chunks_registered;
    uint8_t edge;
    uint8_t pending;
#ifdef LLG_CO_DEBUG
    /* The state bytes of a chunk's members before its call (chunk_members). */
    uint8_t* verify;
#endif
};

static llg_sampled_value_t* find_sampled_value(const sv4_t* signal);
static void sampled_record_write(sv4_t* signal);
static void sampled_domain_clock_signal_changed(const llg_clock_signal_t* users, sv4_t old,
                                                sv4_t value, int32_t deferred);
static void sampled_clock_gates_latch(sv4_t* signal, sv4_t old, sv4_t value);
static void assertion_inputs_changed(const uint32_t* positions, uint32_t count);

/* The assertions whose `disable iff` condition is `signal`, by ascending
 * position (registration order), found through g.assertion_disable_index:
 * a change of the condition visits only them. */
typedef struct {
    const sv4_t* signal;
    uint32_t* positions;
    uint32_t count;
    uint32_t capacity;
} llg_assertion_disable_t;

typedef struct llg_assertion_attempt {
    struct llg_assertion_attempt* next;
    /* 1 means the consequent is due on the next matching clock edge. */
    uint64_t due;
    uint64_t start; /* time the attempt began (39.4.2 attemptStartTime) */
} llg_assertion_attempt_t;

/* One sequence clock event identity (time slot, cumulative tick, clock). */
typedef struct {
    uint64_t time, tick;
    sv4_t* clock;
    int32_t edge;
} llg_sequence_mark_t;

/* Shared state of one forked join invocation. Each side is represented by
 * one frame on its threads' scope chains; `alive[side]` is cleared when the
 * last thread (or nested frame) of that side releases its frame. */
typedef struct llg_sequence_join_instance {
    struct llg_sequence_join_instance* next_free;
    const llg_sequence_join_t* plan;
    size_t refs;
    uint8_t alive[2];
    uint8_t matched[2];
    llg_sequence_mark_t last[2];
    /* Match multiplicity per side: every match so far (`and` pairs a new
     * match with all of them) and the matches at `last` (`intersect`). */
    uint64_t total[2];
    uint64_t at_last[2];
} llg_sequence_join_instance_t;

/* A dynamic frame on a thread's chain: a first_match invocation scope
 * (`join == NULL`) or one side of a join invocation. */
typedef struct llg_sequence_scope {
    struct llg_sequence_scope* parent;
    size_t refs;
    uint32_t identity;
    int32_t matched;
    uint64_t time, tick;
    sv4_t* clock;
    int32_t edge;
    llg_sequence_join_instance_t* join;
    uint8_t side;
} llg_sequence_scope_t;

typedef struct llg_sequence_endpoint {
    uint32_t local_count;
    struct llg_sequence_endpoint* next;
    sv4_t* locals;
    sv4_t* clock;
    int32_t edge;
    uint64_t time, order, tick;
    int32_t empty;
    /* Number of distinct matches this endpoint stands for (16.9.5-16.9.8). */
    uint64_t mult;
} llg_sequence_endpoint_t;

typedef struct llg_sequence_token {
    uint32_t local_count;
    struct llg_sequence_token* next;
    uint32_t state;
    uint32_t transition; /* UINT32_MAX expands this state; otherwise one pending edge. */
    llg_sequence_scope_t* scope;
    int32_t checked;
    uint64_t last_order;
    uint64_t entered_time;
    uint64_t entered_order;
    uint64_t entered_tick;
    sv4_t* entered_clock;
    int32_t entered_edge;
    /* Number of distinct paths (ways of matching) merged into this thread.
     * Paths that no match item or local variable distinguishes are counted,
     * not enumerated, so `(a or a)[*n]` stays one thread. */
    uint64_t mult;
    /* A sequence thread carries its own local assertion state.  Keeping this
     * on the token prevents `or`/repetition joins from merging distinct
     * match-item histories merely because their automaton state is equal. */
    sv4_t* locals;
} llg_sequence_token_t;

/* One evaluation attempt of an implication `R |-> P` / `R |=> P` (IEEE
 * 1800-2009 16.13.6). The antecedent attempt and every consequent started by
 * one of its matches share it, so the attempt reports exactly one result:
 * a failure as soon as one consequent fails, a success once the antecedent
 * can match no more and every started consequent has succeeded. */
typedef struct llg_assertion_eval {
    struct llg_assertion_eval* next_free;
    size_t pending; /* consequent attempts not yet resolved */
    uint8_t antecedent_live;
    uint8_t decided; /* the attempt's single result has been reported */
} llg_assertion_eval_t;

typedef struct llg_sequence_attempt {
    struct llg_sequence_attempt* next;
    /* Shared evaluation attempt of an implication, NULL otherwise. */
    llg_assertion_eval_t* eval;
    int32_t eval_owner; /* this is the antecedent attempt of `eval` */
    const llg_sequence_graph_t* graph;
    llg_sequence_token_t* tokens;
    /* Diagnostic creation ordinal; launch uses the endpoint's clock/time. */
    uint64_t due_cycle;
    int32_t matched;
    int32_t started;
    int32_t launch_pending;
    int32_t launch_strict;
    llg_sequence_endpoint_t launch;
    llg_sequence_endpoint_t* endpoints;
    uint8_t* inherited;
    sv4_t* locals;
    /* Zero-delay processing rank of `graph` when it is owned by a property
     * program rather than the assertion's antecedent/consequent slots. */
    const uint32_t* rank;
    /* Time its assertion attempt began (39.4.2 attemptStartTime); a
     * consequent inherits its antecedent's. */
    uint64_t start;
} llg_sequence_attempt_t;

/* Local-variable values flowing from an antecedent match into a property
 * consequent (16.10, 16.13.6), shared by the instances it starts. */
typedef struct llg_property_locals {
    size_t refs;
    const llg_sequence_graph_t* graph;
    sv4_t* values;
} llg_property_locals_t;

/* The point at which a property node starts (16.14.2, F.5.1): the clock
 * event of its parent that started it. A node first evaluates at the
 * nearest tick of its own clock at or after that point, or strictly after
 * it when `strict` (|=>, #=#): the same clock compares tick numbers, other
 * clocks compare simulation time. */
typedef struct llg_property_launch {
    sv4_t* clock;
    int32_t edge;
    uint64_t time;
    uint64_t tick;
    uint64_t order;
} llg_property_launch_t;

/* One live node of a property evaluation attempt. Children are kept in
 * creation order; a resolved child stays until its parent consumes it. */
typedef struct llg_property_inst {
    struct llg_property_inst* next; /* sibling, attempt list or free list */
    struct llg_property_inst* children;
    struct llg_property_inst* children_tail;
    const llg_property_node_t* node;
    /* Leaf sequence of SEQUENCE, antecedent of IMPLICATION/FOLLOWED_BY. */
    llg_sequence_attempt_t* sequence;
    llg_property_locals_t* locals;
    llg_property_launch_t launch;
    /* Own-clock ticks evaluated so far (the next is relative tick `ticks`);
     * for nodes without a clock of their own, 1 once started. */
    uint64_t ticks;
    uint8_t status;     /* 0 pending, 1 true, 2 false */
    uint8_t nonvacuous; /* valid once resolved (16.15.8) */
    uint8_t strict;     /* starts strictly after `launch` */
    uint8_t done;       /* no further children or antecedent matches */
    uint8_t matched;    /* the antecedent matched at least once */
    uint8_t accumulated; /* nonvacuity of consumed children */
    uint8_t begun;      /* its sequence started (SEQUENCE, IMPLICATION) */
    uint8_t phase;      /* IF: 0 condition pending, 1 then, 2 else */
    /* Nonvacuity of operands an operator was collapsed past, added when the
     * node resolves true or false (see property_collapse). */
    uint8_t carry_true;
    uint8_t carry_false;
    /* Valid once resolved: the result is the vacuous outcome of an
     * implication without an antecedent match or of an else-less if whose
     * condition is false, passed on unchanged. A cover counts every other
     * success as a hit (decision S38-D10). */
    uint8_t cover_vacuous;
    /* IMPLICATION: a consumed consequent's result was not cover-vacuous. */
    uint8_t consumed_hit;
    /* Collapsed past an operator whose result is never cover-vacuous. */
    uint8_t carry_hit;
    /* The values a procedural assertion instance saved when it was queued
     * (16.15.6.1), owned by the attempt's root node; NULL elsewhere. */
    llg_frame_t* values;
} llg_property_inst_t;

/* A sequence can advance on a clock other than its leading assertion clock.
 * Keep each observed edge until the Observed pass consumes it so separate
 * clocks toggling in one time slot cannot be collapsed into one root-clock
 * boolean. */
typedef struct llg_assertion_clock_event {
    struct llg_assertion_clock_event* next;
    sv4_t* signal;
    int32_t edge;
    uint64_t time;
    uint64_t order;
    uint64_t tick;
} llg_assertion_clock_event_t;

/* One entry of the deferred evaluation queue of an assertion with global
 * clocking future sampled value functions (IEEE 1800-2009 16.9.4,
 * future_assertions.c), in time order. A batch holds the clock events one
 * Observed pass took, the clock history of their time step, the operands
 * captured for them and the attempts their leading-clock event begins; a
 * marker discards the attempts running at its point of the queue (disable
 * iff or $assertkill); `disabled_starts` counts the attempts that began
 * while disable iff held, whose callbacks belong to the next global clock
 * tick like every other result of the assertion (A14-D1). */
typedef struct llg_assertion_lag {
    struct llg_assertion_lag* next;
    uint64_t time;
    llg_assertion_clock_event_t* events;
    llg_assertion_clock_event_t* history;
    sv4_t* slots;
    uint64_t starts;
    uint64_t disabled_starts;
    uint8_t marker;
    uint8_t killed;
    uint8_t has_root;
    /* A kill marker of vpiAssertionKill: only the attempts that began at
     * `kill_start` (39.5.2). */
    uint8_t kill_one;
    uint64_t kill_start;
    /* Action controls in force at the events (SV 20.12): their results
     * belong to this time step. */
    uint8_t pass_action_off;
    uint8_t vacuous_action_off;
    uint8_t fail_action_off;
} llg_assertion_lag_t;

/* One destination clock of a sequence endpoint's `.matched` status (SV
 * 16.14.6): a match is visible at destination tick `visible_tick`, the
 * first tick of `clock` after the match's time step (S39-D5); `also_next`
 * keeps a later match visible at the tick after it. */
typedef struct llg_matched_slot {
    sv4_t* clock;
    int32_t edge;
    uint8_t has_match;
    uint8_t also_next;
    uint64_t visible_tick;
} llg_matched_slot_t;

/* Assertion coverage hooks (coverage/assertions.c, IEEE 1800-2009 40.5.3).
 * Every hook accepts a NULL item: a model without assertion coverage
 * tables, an `expect` or a sequence end point. `start` is the time the
 * attempt began, reported to VPI assertion callbacks (39.4.2). */
static llg_acov_item_t* llg_acov_find(uint64_t identity);
static void llg_acov_attempt(llg_acov_item_t* item, uint64_t start);
static void llg_acov_result(llg_acov_item_t* item, int32_t success, int32_t vacuous, uint64_t start);
static void llg_acov_end_attempts(llg_acov_item_t* item, uint64_t count, int32_t killed);
static void llg_acov_disabled_attempt(llg_acov_item_t* item, uint64_t start);
// One attempt of a watched item ended (`event` LLG_ACOV_EVENT_DISABLED or
// _KILLED); the counters are updated separately, per batch.
static void llg_acov_notify(llg_acov_item_t* item, int32_t event, uint64_t start);
// The assertion engines bracket their work so that attempt events raised
// inside reach VPI callbacks only when the engine returns.
static void assertion_events_enter(void);
static void assertion_events_leave(void);
// assertion_events_leave for a clock tick's Observed pass: the queued events
// are delivered in tick order (decision A17-D1).
static void assertion_events_leave_tick(void);
static uint64_t assertion_event_time(void);
static void llg_acov_events_release(void);

/* An attempt event queued for the VPI assertion callbacks. */
typedef struct {
    const llg_acov_item_t* item;
    uint64_t cb_time;
    uint64_t start;
    int32_t event;
    uint32_t seq; /* queue position while a tick's events are ordered */
} llg_acov_event_t;

typedef struct {
    llg_acov_event_t* items;
    size_t head;
    size_t count;
    size_t capacity;
} llg_acov_event_queue_t;

/* The part of a concurrent assertion that the walk over the assertions a
 * changed signal clocks reads before it acts (assertion_clock_signal_changed),
 * as does the walk over the asynchronous accept_on/reject_on controls
 * (assertion_abort_condition_changed): one 64-byte line. The hot parts of
 * all assertions are one array in registration order (g.assertion_hot), so
 * the clock walk reads and writes one line per assertion where the whole
 * record took 6-8. `record`
 * is the rest of the assertion, whose `hot` points back here. Narrow fields
 * hold the registration's validated values (kind, edge) and 0/1 flags. */
typedef struct llg_assertion_hot {
    sv4_t* clock;
    sv4_t* disable;
    /* `iff` condition of the leading clocking event, or NULL. A gated clock
     * counts its own ticks: an edge with the condition false is no tick, so
     * `##n` delays count only gated edges. */
    llg_sampled_gate_fn clock_gate;
    llg_concurrent_assertion_predicate_fn abort_condition;
    /* Clock edges other than the leading one that advance the assertion's
     * sequences or property nodes, collected at registration. */
    llg_property_clock_t* extra_clocks;
    struct llg_concurrent_assertion* record;
    uint32_t extra_clock_count;
    uint8_t edge;
    uint8_t kind;
    uint8_t enabled;
    uint8_t expect_active;
    uint8_t abort_sync;
    /* The engine takes each clock edge as an event (a sequence, property or
     * future-clock assertion); a predicate assertion notes its leading edge
     * in `edge_pending` instead, for the Observed pass. */
    uint8_t events;
    uint8_t edge_pending;
    /* A member of a batch of compiled predicate assertions: its state byte
     * is g.assertion_state at its position, and its predicates are the
     * values its batch's chunk function handed over in this Observed pass
     * (llg_assertion_batch_values), LLG_ASSERTION_BATCH_* bits. */
    uint8_t batched;
    uint8_t batch_values;
} llg_assertion_hot_t;

// The cache-line size the hot parts are laid out for (assertion_record_new).
#define LLG_ASSERTION_HOT_ALIGN 64u
// Records per block of concurrent assertion records: the first block holds
// the minimum, each later one twice the one before, up to the maximum
// (assertion_record_alloc).
#define LLG_ASSERTION_RECORD_BLOCK_MIN 8u
#define LLG_ASSERTION_RECORD_BLOCK_MAX 1024u
#if UINTPTR_MAX == UINT64_MAX
_Static_assert(sizeof(llg_assertion_hot_t) == LLG_ASSERTION_HOT_ALIGN,
               "the hot part of a concurrent assertion fills one 64-byte line");
#endif

typedef struct llg_concurrent_assertion {
    /* What the Observed visit of a predicate assertion reads comes first: with
     * the record on a line boundary (assertion_record_alloc) it touches two
     * lines. */
    llg_assertion_hot_t* hot;
    llg_concurrent_assertion_predicate_fn antecedent;
    llg_concurrent_assertion_predicate_fn consequent;
    void* data;
    const llg_co_desc_t* pass_desc;
    const llg_co_desc_t* fail_desc;
    llg_assertion_attempt_t* attempts;
    /* Assertion coverage item bound at registration, or NULL. */
    llg_acov_item_t* acov;
    /* Set for a sequence endpoint (`endpoint_slot_count` below). */
    llg_event_t* endpoint_event;
    /* Global clock of an assertion with future sampled value functions
     * (`future_capture` below), else NULL. */
    struct llg_sampled_clock* future_clock;
    /* Program of a property-engine assertion (`property_ranks` below). */
    const llg_property_program_t* property;
    const llg_sequence_graph_t* consequent_sequence;
    llg_assertion_attempt_t* attempts_tail;
    llg_assertion_clock_event_t* clock_events;
    int32_t overlapped;
    /* A procedural concurrent assertion (16.15.6): a leading clock event
     * begins one attempt per matured instance, never one on its own. */
    int32_t procedural;
    /* An initial-procedure assertion starts one attempt (16.15.6). */
    int32_t single_attempt;
    uint8_t lag_replaying;
    /* Action controls (SV 20.12). Zero, the registration default, executes
     * the action; they gate actions only, never the result counters. */
    uint8_t pass_action_off;
    uint8_t vacuous_action_off;
    uint8_t fail_action_off;
    struct llg_concurrent_assertion* next;
    uint64_t gated_ticks;
    /* `cover sequence`: report every match, never a failure. */
    int32_t cover_sequence;
    int32_t abort_reject;
    /* An armed expect starts exactly one attempt (IEEE 1800-2009 16.18). */
    int32_t expect_started;
    int32_t single_attempt_started;
    /* Matured instances that begin at the next leading clock event. */
    uint64_t procedural_matured;
    /* g.now + 1 of the time step whose leading clock event the assertion
     * last processed (0: none), with that event and its sequence cycle, so
     * an instance maturing later in the same step begins at that event;
     * and of the step whose leading clock event arrived while disable iff
     * held, so an instance maturing then begins disabled. */
    uint64_t procedural_tick;
    llg_assertion_clock_event_t procedural_event;
    uint64_t procedural_cycle;
    uint64_t procedural_disabled_tick;
    /* Result of the last expect evaluation for its caller's inline action
     * block: 0 none, 1 success, 2 failure. */
    uint8_t expect_outcome;
    /* The caller's expect has an else arm, so no default failure report. */
    uint8_t expect_has_fail;
    /* A sequence endpoint (SV 16.9.11, 16.14.5-16.14.6, 9.4.2.4) is a hidden
     * cover of every match of a sequence instance. It is no assertion: it
     * has no counters or actions and assertion controls skip it. Each match
     * triggers `endpoint_event` in Observed (`.triggered`, `@(seq)`) and
     * latches the `.matched` slots. */
    uint32_t endpoint_slot_count;
    llg_matched_slot_t* endpoint_slots;
    uint64_t identity;
    const char* label;
    /* Instance records of the actions whose body is shared
     * (llg_assertion_action_class_t), else NULL; read only to spawn one. */
    const void* pass_record;
    const void* fail_record;
    const char* location;
    const char* scope;
    const llg_sequence_graph_t* antecedent_sequence;
    /* Per-state processing rank of each graph (zero-delay topological
     * order), so every path into a state is merged before it expands. */
    uint32_t* antecedent_rank;
    uint32_t* consequent_rank;
    llg_sequence_attempt_t* sequence_antecedents;
    llg_sequence_attempt_t* sequence_antecedents_tail;
    llg_sequence_attempt_t* sequence_consequents;
    llg_sequence_attempt_t* sequence_consequents_tail;
    llg_assertion_clock_event_t* clock_events_tail;
    /* Retain this slot's edges, even when delivered before the source edge. */
    llg_assertion_clock_event_t* clock_history;
    llg_assertion_clock_event_t* clock_history_tail;
    uint64_t sequence_cycle;
    /* Property-engine assertion: besides its `property` program, the
     * per-sequence ranks and the live attempts in start order. */
    uint32_t** property_ranks;
    llg_property_inst_t* property_attempts;
    llg_property_inst_t* property_attempts_tail;
    /* The program has an asynchronous accept_on/reject_on. */
    int32_t property_async;
    /* Global clocking future sampled value functions (16.9.4): besides the
     * global clock (`future_clock`), the slot count and capture callback, the
     * deferred evaluation queue with its recycled entries, and the replay
     * state (the entry's attempt starts while its events are evaluated). */
    uint32_t future_slots;
    llg_assertion_capture_fn future_capture;
    uint64_t lag_starts;
    llg_assertion_lag_t* lag_head;
    llg_assertion_lag_t* lag_tail;
    llg_assertion_lag_t* lag_free;
    /* Frames of the values that matured procedural instances saved when
     * they were queued (16.15.6.1), oldest first, one per instance counted
     * in `procedural_matured`; an armed `expect` keeps its one frame here.
     * `expect_values` holds the frame of an `expect` until it is armed. A
     * property-engine assertion only; empty for assertions saving nothing. */
    llg_frame_t** queued_values;
    size_t queued_head;
    size_t queued_count;
    size_t queued_capacity;
    llg_frame_t* expect_values;
    /* Next assertion with an asynchronous abort condition (g.async_aborts). */
    struct llg_concurrent_assertion* async_abort_next;
} llg_concurrent_assertion_t;

/* Discard the running attempts of an assertion whose disable iff holds or
 * that a control task kills, counting them for assertion coverage
 * (concurrent_assertions.c). */
static void end_assertion_attempts(llg_concurrent_assertion_t* assertion, int32_t killed);
/* The state byte of a batch member after its enable state or attempts
 * changed, and the drop of its pending leading edge (concurrent_assertions.c). */
static void assertion_batch_refresh(const llg_concurrent_assertion_t* assertion);
static void assertion_edge_drop(llg_concurrent_assertion_t* assertion);
/* The leading edge of this step an assertion turned on now still takes
 * (concurrent_assertions.c). */
static void assertion_enable_pending_edge(llg_concurrent_assertion_t* assertion);
/* Saved values of matured procedural instances (concurrent_assertions.c). */
static void queued_values_push(llg_concurrent_assertion_t* assertion, llg_frame_t* frame);
static void queued_values_clear(llg_concurrent_assertion_t* assertion);

typedef struct {
    uint64_t unit_fs;
    int32_t precision;
    int32_t minimum_field_width;
    llg_string_t suffix;
} llg_timeformat_state_t;

// Exact descriptor identities, not limb-buffer addresses. Slot-local flags
// answer late clocking queries; sequence clocks also retain cumulative ticks.
// See dependencies.c for lifetime, reuse and late-registration constraints.
typedef struct llg_clocking_edge {
    struct llg_clocking_edge* next;
    struct llg_clocking_edge* prev;
    sv4_t* signal;
    uint64_t time;
    uint64_t posedge_count;
    uint64_t negedge_count;
    uint32_t occurred;
    int32_t keep_ticks;
    // A pending rowless record of this signal (LLG_CHANGE_ROWLESS), else NULL.
    struct llg_change* change;
} llg_clocking_edge_t;

// A synchronous drive issued away from its clocking event retains its
// issue-time value and waits for the next matching event. The target storage,
// resolved net slot, and optional packed mask are all stable model objects;
// only the source descriptor array is copied here because it may be a
// generated process-local array.
typedef struct llg_clocking_drive {
    struct llg_clocking_drive* next;
    llg_wait_src_t* specs;
    int32_t n_specs;
    sv4_t* target;
    llg_value_scope_t* target_scope;
    llg_net_t* net_target;
    int32_t net_slot;
    double* real_target;
    sv4_t value;
    sv4_t mask;
    int32_t has_mask;
    uint32_t range_offset;
    uint32_t range_width;
    int32_t has_range;
    int32_t is_real;
    double real_value;
    uint64_t ticks;
    // Matching clocking events still to occur before the drive matures.
    uint64_t events;
} llg_clocking_drive_t;

typedef struct {
    sv4_t* sig;
    size_t refs;
} llg_clocking_drive_source_t;

static void clocking_drive_signal_match(sv4_t* signal, sv4_t old, sv4_t value);
static void clocking_drive_event_match(llg_event_object_t* event);

// An event-controlled `->>` is not a suspended process.  Its source
// descriptors and snapshots live here until one source matches, then the
// target is submitted to the ordinary NBA queue.
typedef struct llg_deferred_trigger {
    struct llg_deferred_trigger* next;
    struct llg_deferred_trigger* prev;
    // Binding to the issuer (S09-D8), or NULL.
    llg_bound_update_t* bound;
    llg_event_object_t* target;
    llg_event_assignment_fn action;
    llg_frame_t* action_frame;
    llg_expr_event_spec_t* specs;
    sv4_t* last;
    double* real_last;
    int32_t n;
    uint64_t remaining;
    // A named event of an assignment's control was triggered, and the callback
    // that takes it runs in `region` after this turn.
    int32_t occurred;
    llg_region_t region;
    llg_region_callback_id_t occurrence;
} llg_deferred_trigger_t;

// Stochastic analysis queues are a scheduler-owned registry, not container
// values. Entries retain the HDL job/information IDs and the simulation tick
// at which they were accepted so wait statistics never depend on host time.
typedef struct llg_q_entry {
    struct llg_q_entry* next;
    int64_t job_id;
    int64_t inform_id;
    uint64_t arrival;
} llg_q_entry_t;

typedef struct llg_q_queue {
    struct llg_q_queue* next;
    int64_t id;
    int32_t type;                 // 1 = FIFO, 2 = LIFO
    uint64_t capacity;
    uint64_t length;
    llg_q_entry_t* head;
    llg_q_entry_t* tail;
    uint64_t arrivals;
    uint64_t last_arrival;
    uint64_t interarrival_sum;
    uint64_t maximum_length;
    uint64_t shortest_wait;
    int32_t has_arrival;
    int32_t has_shortest_wait;
} llg_q_queue_t;

typedef struct {
    int32_t initialized;
    int32_t process_turn_active;
    int32_t deferred_stop;
    // A `$stop` executed by a static initializer, held until llg_rt_run
    // starts (SV 20.2 gives no rule for a stop before any process runs).
    int32_t held_stop;
    // Set from init until llg_rt_run starts: the static schedule, where no
    // process exists, so a fork there has no parent (SV 13.4.4).
    int32_t static_init_phase;
    // A $finish or $fatal a static initializer executed.
    int32_t init_finish_called;
    int32_t static_spawn_reported;
    // simulator.index_checks (LLG_INDEX_CHECKS), on unless set to `off`.
    int32_t index_checks;
    llg_proc_t* current;
    llg_proc_queue_t process_queues[LLG_REGION_COUNT];
    // Bit r is set exactly when process_queues[r] holds a process
    // (region_queue_note); the step loop reads it instead of the queues.
    uint32_t queued_regions;
    // Nonzero while a region callback, a pending inertial update or switch
    // work may exist: set where each is queued, recomputed at each time
    // advance (scheduler.c), so the step loop tests one word before those.
    uint32_t rare_work;
    llg_nba_queue_t nba_queues[LLG_REGION_COUNT];
    // Shadows holding updates for this slot's NBA region, in sequence order;
    // the last one's `next` is `&nba_shadow_end`.
    llg_nba_shadow_t* nba_shadow_head;
    llg_nba_shadow_t* nba_shadow_tail;
    // The sequence number the next nonblocking update takes (nonblocking.c).
    uint64_t nba_sequence;
    llg_nba_bucket_t* delayed_nba_buckets;
    llg_nba_hold_t* nba_holds;     // every hold, for the GC and for cleanup
    llg_nba_hold_t* nba_hold_open; // takes new updates instead of the queues
    llg_inertial_t* inertial_drivers;
    llg_inertial_t* inertial_pending;      // sorted by time, FIFO per time
    llg_inertial_t* inertial_pending_tail;
    llg_module_path_set_t* module_path_sets; // bound sets, owned path state
    llg_timing_check_set_t* timing_check_sets; // started sets, owned state
    // Destination of the next NBA, set by llg_nba_locate_*.
    struct llg_nba_locator* nba_locator;
    uint64_t nba_bind_mark; // updates from this sequence on are bound (llg_nba_bind_end)
    llg_wait_t* timed_head;   // sorted ascending by time
    llg_wait_queue_t zero_waits[LLG_REGION_COUNT];
    llg_wait_t* waiters;      // all active waits
    int32_t wait_count;           // armed waits of processes that can still finish
    llg_wait_slot_t* wait_sources;
    size_t wait_sources_capacity;
    size_t n_wait_sources;
    llg_wait_source_t* wait_source_free; // Rows kept for reuse (wait_queues.c).
    llg_address_filter_t wait_source_filter; // The keys of the indexed rows.
    llg_row_links_t row_links; // Rows of the model's static storage.
    uint64_t now;
    uint64_t design_precision_fs;
    llg_timeformat_state_t time_format;
    llg_region_t current_region;
    uint64_t callback_sequence;
    llg_region_callback_t* callbacks; // sorted by time, region, issue order
    llg_sampled_value_t* sampled;
    llg_sampled_value_t* sampled_values; // Preponed value only, no history
    llg_sampled_real_t* sampled_reals;
    // Every record of the three lists above and of g.sampled_watches by its
    // signal's address.
    llg_address_index_t sampled_index;
    llg_address_index_t sampled_real_index;
    // Dense identity tables owned by the runtime; entries are owners.
    llg_sampled_clock_t** sampled_clocks;
    size_t sampled_clocks_capacity;
    llg_sampled_clock_t* sampled_edge_clocks;
    // How many of them have a gate: only those latch it at deferred writes.
    size_t sampled_edge_gates;
    // Signals with a sampled-value edge clock or an assertion clock on them.
    llg_address_index_t clock_signals;
    llg_clock_signal_t* clock_signal_records;
    llg_sampled_domain_t** sampled_domains;
    size_t sampled_domains_capacity;
    llg_clocking_edge_t* clocking_edges;
    llg_clocking_edge_t** clocking_index;
    size_t clocking_capacity;
    size_t clocking_count;
    size_t clocking_used;
    // The signals of the entries; a forgotten entry keeps its bit until the
    // index is rebuilt.
    llg_address_filter_t clocking_filter;
    llg_clocking_drive_t* clocking_drives;
    llg_clocking_drive_t* clocking_drives_tail;
    // Distinct clock signals named by pending drives, with reference counts,
    // and the number of named-event sources: writes and triggers that cannot
    // mature a pending drive skip the scan of `clocking_drives`.
    llg_clocking_drive_source_t* clocking_drive_sources;
    size_t clocking_drive_source_count;
    size_t clocking_drive_source_capacity;
    size_t clocking_drive_event_refs;
    uint64_t sampled_time;
    int32_t sampled_time_valid;
    // Value changes of this process turn or NBA region, in first-write order
    // (T1-D11, dependencies.c); a forgotten one leaves 0.
    llg_change_entry_t* changes;
    size_t change_count;
    size_t change_capacity;
    size_t change_rows; // Open records on wait-source rows.
    // Open rowless records found only through their marker records (no
    // clocking history entry).
    size_t change_unrowed;
    uint64_t change_serial; // Last serial given to a change record.
    llg_change_t* change_free; // Recycled records, linked by cursor.next.
    // The first NBA sequence number of this time slot: an older one matured
    // from an earlier slot, and those commit as their own batch.
    uint64_t nba_slot_sequence;
    llg_concurrent_assertion_t* assertions;
    // The hot parts of `assertions`, in the same order, on line boundaries
    // inside `assertion_hot_block` (assertion_record_new). Registration
    // precedes execution, so the array never moves while a walk runs.
    llg_assertion_hot_t* assertion_hot;
    void* assertion_hot_block;
    size_t assertion_count;
    size_t assertion_hot_capacity;
    // The records of `assertions`, in registration order and on line
    // boundaries, from blocks that only cleanup frees (assertion_record_alloc):
    // the newest block, its unused records and the next block's size.
    void* assertion_record_blocks;
    uint8_t* assertion_record_next;
    size_t assertion_record_left;
    size_t assertion_record_block_size;
    // Ended attempts of predicate assertions, for reuse (linked by `next`).
    llg_assertion_attempt_t* assertion_attempt_free;
    // The assertions the next Observed pass visits: one bit per position in
    // g.assertion_hot, and one bit per nonzero word of those
    // (assertion_mark). A clock edge marks the assertions it reaches, so a
    // pass costs in proportion to them, not to every assertion.
    uint64_t* assertion_marks;
    uint64_t* assertion_mark_words;
    // One state byte per position in g.assertion_hot, read by the chunk
    // functions of batches: LLG_ASSERTION_BATCH_* bits of each batch member
    // (assertion_batch_refresh), zero for other assertions. Batches by
    // index, and the pending ones that the next Observed pass evaluates.
    uint8_t* assertion_state;
    struct llg_assertion_batch* assertion_batches;
    uint32_t assertion_batch_count;
    struct llg_assertion_batch* assertion_batches_pending;
    // Assertions with an asynchronous abort condition (`abort_condition`
    // without `abort_sync`), in registration order: the only ones a write
    // can abort (assertion_abort_condition_changed).
    llg_concurrent_assertion_t* async_aborts;
    llg_concurrent_assertion_t* async_aborts_tail;
    // Set when a clock edge reaches a concurrent assertion and cleared when
    // the Observed region evaluates them. An edge enabled by the reactive
    // set sends the time slot back around through Observed (SV 24.3.1).
    int32_t assertion_edges_pending;
    llg_concurrent_assertion_t* assertion_tail;
    // Sequence endpoints by their model index, for `.matched` queries.
    llg_concurrent_assertion_t** sequence_endpoints;
    uint32_t sequence_endpoint_count;
    // Sequence thread budget (LLG_SEQUENCE_THREAD_LIMIT) and the live count
    // of pending tokens plus attempts it bounds.
    uint64_t sequence_thread_limit;
    uint64_t sequence_threads;
    // Assertion whose sequences are being stepped, for budget diagnostics.
    const llg_concurrent_assertion_t* sequence_current;
    // Recycled sequence runtime nodes: steady-state stepping reuses them
    // instead of allocating. Released by llg_rt_cleanup.
    llg_sequence_token_t* sequence_token_pool;
    llg_sequence_scope_t* sequence_scope_pool;
    llg_sequence_join_instance_t* sequence_join_pool;
    llg_sequence_endpoint_t* sequence_endpoint_pool;
    llg_sequence_attempt_t* sequence_attempt_pool;
    llg_assertion_eval_t* assertion_eval_pool;
    llg_assertion_clock_event_t* assertion_clock_event_pool;
    llg_property_inst_t* property_inst_pool;
    // Operands captured for the deferred-queue entry being replayed by an
    // assertion with global clocking future sampled value functions
    // (future_assertions.c); NULL outside a replay.
    const sv4_t* assertion_lag_slots;
    uint32_t assertion_lag_slot_count;
    // Time + 1 of the queue entry being replayed by such an assertion, the
    // time its attempt events belong to (39.4.2.1); 0 outside a replay.
    uint64_t assertion_replay_time1;
    // VPI assertion callbacks (coverage/assertions.c): engine nesting depth
    // and the attempt events raised inside it, delivered when it returns.
    uint32_t assertion_event_depth;
    llg_acov_event_queue_t assertion_events;
    // vpiAssertionSysEnd ran: no control enables an assertion again.
    int32_t assertions_ended;
    // Registered property assertions with an asynchronous abort condition,
    // and with any, a signal written since their last check (S38-D13: they
    // are checked in Observed, after the clock ticks, with current values).
    // The pair fills the 8 bytes the count alone used to.
    uint32_t property_async_count;
    uint32_t property_async_pending;
    // Active force entries (force.c): the plain-store rule tests it beside
    // `deferred_triggers`, and it reopens once every force is released. It
    // fills the hole before the pointer, so no field of the state moves.
    int32_t forces_active;
    llg_deferred_trigger_t* deferred_triggers;
    llg_deferred_trigger_t* deferred_trigger_tail;
    // Pending deferred assertion reports of the current pass and the
    // matured reports awaiting their Reactive execution (SV 16.4.1).
    llg_deferred_report_queue_t deferred_pending;
    llg_deferred_report_queue_t deferred_matured;
    uint32_t deferred_pending_live;
    // Live pending procedural concurrent assertion instances among
    // `deferred_pending_live`, and the procedural assertions by their
    // model index (llg_assertion_procedural, llg_assertion_queue).
    uint32_t procedural_pending_live;
    uint32_t procedural_assertion_count;
    llg_concurrent_assertion_t** procedural_assertions;
    uint32_t deferred_matured_next;
    int32_t deferred_matured_scheduled;
    uint64_t next_process_identity;
    int32_t in_deferred_action;
    // Set while Postponed display evaluators run. Lowering admits only
    // helpers whose stores target their own static storage (SV 4.4.2.9
    // forbids visible writes there); those stores apply without publication.
    int32_t private_evaluation;
    int32_t running;
    int32_t finish;
    int32_t suspended;
    int32_t stop_policy;
    llg_proc_t* stop_proc;
    llg_region_t stop_region;
    int32_t config_error;
    uint64_t zero_loop_limit;
    uint64_t process_step_limit;
    uint64_t region_passes;    // zero-delay guard units in the current time step (region passes + coroutine resumes)
    const char* last_process_name; // survives completed-process reclamation
    llg_proc_t** all_procs;   // checked-growable slot table; NULL holes are free
    uint64_t held_group_count; // groups in all held_groups lists
    int32_t n_procs;
    int32_t all_procs_capacity;
    // Six radix-64 levels cover the entire int-indexed registry.
    uint64_t* proc_free_bits[6];
    int32_t proc_free_levels;
    size_t program_processes;       // live program initial procedures only
    llg_program_t* programs;        // stable origins, owned until runtime cleanup
    int32_t program_completion_pending; // service after the full cancellation batch
    llg_proc_t* retired_procs; // cancelled coroutines awaiting a safe destroy point
    llg_proc_t* delayed_calls; // pending carriers of llg_schedule_delayed_call
    llg_process_handle_t* process_handles; // stable identities for live/exited procs
    llg_semaphore_t* semaphores; // all semaphore objects owned by this run
    llg_mailbox_t* mailboxes;       // runtime-owned mailbox objects
    struct llg_dynamic_event_t* dynamic_events; // container event objects, owned until cleanup
    llg_fork_group_t* zombie_groups; // completed/killed groups awaiting teardown
    llg_activation_t* activations; // active named block/task invocations
    llg_monitor_state_t* monitors;      // registration order; `$monitor` is one entry
    llg_monitor_state_t* monitors_tail;
    int32_t monitor_off;                    // `$monitoroff` flag (default on, SV 21.2.3)
    int32_t monitors_sweeping;              // a check is walking the list
    llg_strobe_t* strobes;     // pending $strobe lines, last issued first
    // Active procedural forces. Entries own copied target/source descriptors;
    // no pre-force value is retained because release is object-specific.
    llg_force_entry_t* force_table;   // checked-growable live-entry table
    int32_t force_count;              // slots in use, a high-water mark
    int32_t force_capacity;
    llg_rng_state_t rng_root;
    // Runtime-owned processes spawned so far: the ordinal that derives each
    // one's random stream from the root without drawing from it.
    uint64_t owned_spawns;
    // Per-instance initialization streams of static processes (18.14.1),
    // an open-addressing table keyed by instance name.
    int32_t rng_instance_streams;  // seed static processes per instance
    struct llg_rng_scope_entry* rng_scopes;
    // Instance stream of the static initializer being run outside any
    // process, or NULL (the root stream).
    llg_rng_state_t* rng_initializer;
    // The label of that initializer's scope, or NULL, and the process
    // running initialization outside every labelled scope (S13-D7).
    const char* rng_initializer_label;
    llg_process_handle_t* init_process_root;
    int32_t init_processes;  // some initialization process handle exists
    size_t rng_scope_capacity;
    size_t rng_scope_count;
    // Free checker variable sets (free_variables.c), in registration order;
    // the set being solved and its stream, which randomize draws from.
    struct llg_free_set* free_sets;
    struct llg_free_set* free_solving;
    llg_rng_state_t* free_rng;
    int32_t free_sets_resolved;
    int32_t argc;
    char** argv;
    llg_q_queue_t* q_queues;
    // The saved values (16.15.6.1) of the procedural assertion attempt being
    // evaluated or reported, or NULL.
    llg_frame_t* assertion_values;
    // The time + 1 of the step whose asynchronous aborts were last checked.
    uint64_t property_async_step;
    // Dense array cell images; last so that no hot field moves.
    llg_sampled_cells_t* sampled_cells;
    // The same images ordered by `base`, for the address lookup of a write.
    llg_sampled_cells_t** sampled_cell_index;
    size_t sampled_cell_index_count;
    llg_comb_t comb;
    llg_domains_t domains;
    // Pools of wide values, last so that no hot field moves (a field inserted
    // before them shifted the change records' and the scheduler's fields and
    // cost a narrow design 5 to 8 percent).
    // Recycled records whose `before` holds the limbs of a wide value of the
    // index's word count, and a bit per nonempty list of 2..64 words
    // (dependencies.c, change_take).
    llg_change_t* change_free_wide[LLG_CLASS_WIDE_MAX_BITS / 64u + 1u];
    uint64_t change_free_wide_used;
    // Word buffers of wide snapshots by size class, and every buffer for
    // llg_rt_cleanup (dependencies.c, words_take).
    struct llg_words_buffer* words_free[64];
    struct llg_words_buffer* words_all;
    // Signal images settling batch members read, and the member positions
    // of every input (owned; llg_assertion_register_inputs).
    llg_sampled_watch_t* sampled_watches;
    llg_sampled_watch_pair_t* sampled_watch_pairs;
    size_t sampled_watch_count;
    uint32_t* assertion_input_readers;
    // The followed domains of every watched image and cell image (owned;
    // llg_sampled_register_domain_inputs).
    struct llg_sampled_domain** sampled_domain_readers;
    // Every disable iff condition's assertions (owned records), by signal.
    llg_assertion_disable_t** assertion_disables;
    size_t assertion_disable_count;
    llg_address_index_t assertion_disable_index;
    // The time step after an antecedent's tick that a nonoverlapped
    // asynchronous abort has scheduled to exist (properties.c), or 0.
    uint64_t property_abort_window;
    // Last, so that no other field moves (llg_domain_skips_t).
    llg_domain_skips_t domain_skips;
    // Narrow records (dependencies.c, "Narrow records"): those no row keeps,
    // linked by cursor.next, the blocks they were cut from, and how many
    // are open.
    llg_change_narrow_t* change_narrow_free;
    void* change_narrow_blocks;
    size_t change_narrows;
} llg_rt_ctx_t;

static llg_rt_ctx_t g;

// The scratch and the view of wide trees in generated code (value/class.h).
uint64_t llg_class_words[LLG_CLASS_TREE_WORDS];
sv4_t llg_class_view;

// A check (T1-D11): changes since the last one reach their consumers.
static void change_flush(void);
static inline void change_check(void) {
    if (LLG_CO_UNLIKELY(g.change_count)) change_flush();
}

// Whether there is anything for llg_clocking_forget_signal to forget.
static inline int32_t changes_watched(void) {
    return (g.change_rows | g.change_unrowed | g.clocking_count) != 0;
}

// A check before an output task. Nonzero when the calling process has ended
// the run, as a callback the changes run may: the task then does nothing.
static inline int32_t change_check_ends_run(void) {
    change_check();
    return LLG_CO_UNLIKELY(g.finish) && llg_rt_run_ended();
}

// Defined in free_variables.c, after the assertion engine it reads.
static void free_sets_release(void);

static void process_status_set(llg_proc_t* proc, int32_t status) {
    if (!proc) return;
    proc->status = status;
    if (proc->handle) proc->handle->status = status;
}

static void process_handle_unlink(llg_process_handle_t* handle) {
    if (!handle || !handle->linked) return;
    *handle->prev_link = handle->next;
    if (handle->next) handle->next->prev_link = handle->prev_link;
    handle->linked = 0;
    handle->next = NULL;
    handle->prev_link = NULL;
}

static llg_process_handle_t* process_handle_new(llg_proc_t* proc) {
    llg_process_handle_t* handle = (llg_process_handle_t*)llg_checked_calloc(
        1, sizeof(*handle), "process handle");
    handle->refs = 1; // process ownership
    handle->proc = proc;
    handle->status = LLG_PROCESS_RUNNING;
    handle->linked = 1;
    handle->next = g.process_handles;
    handle->prev_link = &g.process_handles;
    if (handle->next) handle->next->prev_link = &handle->next;
    g.process_handles = handle;
    return handle;
}

// File descriptors live outside the scheduler so final procedures can use them.
// FD values have bit 31 set; MCD values are independent channel masks. Keep
// distinct banks so a bit mask can never select an ordinary FD by accident.
#define LLG_FILE_SLOTS 64u
#define LLG_FILE_STDIN 0u
#define LLG_FILE_STDOUT 1u
#define LLG_FILE_STDERR 2u
#define LLG_FILE_MCD_FIRST 3u
#define LLG_FILE_MCD_END 33u
#define LLG_FILE_FD_FIRST 33u
#define LLG_FILE_FD_TAG UINT32_C(0x80000000)
#define LLG_FILE_PUSHBACK 256u

typedef struct {
    FILE* stream;
    // The path the file was opened with (owned), served by vpi_mcd_name();
    // NULL for the preopened host streams.
    char* name;
    int32_t open;
    int32_t owned;
    int32_t error;
    int32_t eof;
    char message[160];
    uint8_t pushback[LLG_FILE_PUSHBACK];
    size_t pushback_len;
} llg_file_slot_t;

static llg_file_slot_t llg_file_slots[LLG_FILE_SLOTS];
static int32_t llg_files_initialized;
static int32_t llg_file_global_error;
static char llg_file_global_message[160];
static void llg_file_cleanup(void);

// `$timeformat` units are decimal powers of seconds.  The runtime stores all
// quantities as femtoseconds, so keep the finite standard range in one table
// instead of relying on floating-point conversions.
// Time units span 1fs (10^-15 s) to 100s (10^2 s), SV 3.14.2.1. `$timeformat`
// separately restricts its display unit to 1fs..1s.
static uint64_t llg_time_unit_from_exponent(int64_t exponent) {
    static const uint64_t units[] = {
        1ULL, 10ULL, 100ULL, 1000ULL, 10000ULL, 100000ULL,
        1000000ULL, 10000000ULL, 100000000ULL, 1000000000ULL,
        10000000000ULL, 100000000000ULL, 1000000000000ULL,
        10000000000000ULL, 100000000000000ULL, 1000000000000000ULL,
        10000000000000000ULL, 100000000000000000ULL,
    };
    if (exponent < -15 || exponent > 2) return 0;
    return units[(size_t)(exponent + 15)];
}

static int32_t llg_time_unit_exponent(uint64_t unit_fs) {
    for (int32_t exponent = -15; exponent <= 2; ++exponent) {
        if (llg_time_unit_from_exponent(exponent) == unit_fs) return exponent;
    }
    return INT_MIN;
}

static void llg_timeformat_defaults(uint64_t precision_fs) {
    g.design_precision_fs = precision_fs;
    g.time_format.unit_fs = precision_fs;
    g.time_format.precision = 0;
    g.time_format.minimum_field_width = 20;
    g.time_format.suffix = llg_string_bytes("", 0);
}

typedef struct llg_dependency_binding {
    struct llg_dependency_binding* next;
    /* The next binding of the same storage (dependency_key_head). */
    struct llg_dependency_binding* key_next;
    /* The bound storage: a packed value or a real cell (`kind`). */
    const void* key;
    sv4_t* dependency;
    uint8_t kind;
} llg_dependency_binding_t;

enum {
    LLG_DEPENDENCY_BINDING_PACKED = 0,
    LLG_DEPENDENCY_BINDING_REAL = 1,
};

/* An entry of the binding index: a bound storage and its bindings; a NULL
 * key is a free entry. */
typedef struct {
    const void* key;
    llg_dependency_binding_t* first;
} llg_dependency_slot_t;

/* The list owns every binding; the index borrows them. Each write consults
 * only the written target's entry, so dense arrays with one binding per cell
 * keep both startup binding and per-write publication independent of the
 * cell count. */
static llg_dependency_binding_t* llg_dependency_bindings;
static llg_dependency_slot_t* llg_dependency_index;
/* The bound storages (dependency_key_head), sized with the index. */
static llg_address_filter_t llg_dependency_filter;
static size_t llg_dependency_index_capacity;
static size_t llg_dependency_binding_count;

// Kept outside `g`: every completed run cleans the context, but callers need
// to inspect whether that run stopped with a controlled runtime failure.
static int32_t llg_last_failure;
static int32_t llg_last_config_error;
// A `$fatal` ran (20.9: the run ends "with an error code"). Separate from
// llg_last_failure, which also suppresses the end-of-simulation assertion
// settling that a `$fatal` finish still performs.
static int32_t llg_fatal_severity_ran;
// A run-ending simulator error that skips the final procedures
// (llg_rt_skip_finals); read by llg_rt_run_finals after the scheduler exit.
static int32_t llg_skip_final_procedures;
static uint64_t llg_severity_counts[4];
static uint64_t llg_assertion_failure_counts[4];
static uint64_t llg_assertion_cover_count;
static uint64_t llg_assertion_vacuous_total;
static uint64_t llg_assertion_event_order;
// The event order the latest Observed pass of the assertions began at: the
// clock events before it were seen by an Observed pass.
static uint64_t llg_assertion_observed_order;
// Event objects are generated as file-scope storage and therefore survive
// `llg_rt_cleanup`. Bump this generation at each teardown so their persistent
// same-slot state cannot leak into a later runtime initialization without
// dereferencing an object whose owner may be outside the scheduler.
static uint64_t llg_event_generation;
static int32_t llg_configured_stop_policy = LLG_STOP_POLICY_RESUME;
static int32_t llg_stop_policy_override;

static const char* const llg_region_names[LLG_REGION_COUNT] = {
    "Preponed",
    "Preponed PLI",
    "Pre-Active PLI",
    "Active",
    "Inactive",
    "Pre-NBA PLI",
    "Pre-NBA",
    "NBA",
    "Post-NBA",
    "Post-NBA PLI",
    "Pre-Observed PLI",
    "Pre-Observed",
    "Observed",
    "Post-Observed",
    "Post-Observed PLI",
    "Reactive",
    "Re-Inactive",
    "Pre-Re-NBA PLI",
    "Pre-Re-NBA",
    "Re-NBA",
    "Post-Re-NBA",
    "Post-Re-NBA PLI",
    "Pre-Postponed PLI",
    "Pre-Postponed",
    "Postponed",
    "Postponed PLI",
};
