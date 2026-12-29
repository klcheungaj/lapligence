
// ── Scheduler state ───────────────────────────────────────────────────────────

/* SV 9.7: resume() resensitizes a process suspended on an event expression,
 * so an occurrence while it is suspended is not delivered; wait conditions,
 * delays and other blocking calls keep a pending wake instead. */
typedef enum {
    LLG_WAIT_CONDITION = 0,
    LLG_WAIT_EVENT = 1,
    // An event control the process evaluates itself: its armed values must
    // be taken again on resume, so a withheld occurrence wakes it with
    // llg_wait_refreshed() set.
    LLG_WAIT_EVENT_REFRESH = 2,
} llg_wait_control_t;

typedef enum {
    W_NONE,
    W_TIME,
    W_EVENTS,
    W_EVENTS_INLINE, // one packed signal with an inline four-state snapshot
    W_EVENT, // waiting on one or more named events
    W_EVENT_TRIGGERED, // waiting on persistent same-time-slot event state
    W_EVENT_ORDER, // waiting for named events in a specified order
    W_MIXED, // atomic named-event + signal or-list (@(posedge a or ev))
    W_DEPS,  // typed packed/real dependency set
    W_EXPR,  // expressions and trigger-time qualifiers
    W_LEVEL,
    W_LEVEL_INLINE,
    W_FORK,    // llg_join: waiting for a fork group
    W_FORK_ALL, // llg_wait_fork: waiting for all of the current proc's groups
    W_PROCESS, // process::await: waiting for one stable process handle
    W_SEMAPHORE, // semaphore::get: waiting for one FIFO key request
    W_MAILBOX_GET,
    W_MAILBOX_PUT,
    W_ASSERTION, // procedural expect waiting for one assertion endpoint
    W_CHANGE_LOG, // dormant memberships of an ordered dependency wait (a sink)
    W_COMB, // the subscription of combinational members (combinational.c)
} llg_wait_kind_t;

static void value_scope_release(llg_value_scope_t* scope);
static llg_value_scope_t* value_scope_retain_target(const void* target);

// What few updates have. A nonblocking destination inside a native value: its
// item may move when the whole value is replaced before the NBA region, so it
// is located again at commit, from a descriptor array element fixed at issue
// or a value root. An update that ends with its issuer names its binding; it
// alone needs no location.
typedef struct llg_nba_locator {
    llg_dyn_value_array_t* array;
    llg_value_t* root;
    sv4_t* indices;
    size_t index_count;
    uint32_t* items;
    size_t item_count;
    // The contents marker of the record `root` belongs to, when a wait
    // observes that record; the commit toggles it.
    sv4_t* marker;
    struct llg_bound_update* bound;
} llg_nba_locator_t;

// What a queued update writes. It selects the member of the record's payload
// union in use; no other member may be read or released.
enum {
    LLG_NBA_KIND_PACKED = 0, // packed variable, net driver slot or packed item
    LLG_NBA_KIND_REAL,
    LLG_NBA_KIND_EVENT,
    LLG_NBA_KIND_FIXED,
    LLG_NBA_KIND_STRING,
    LLG_NBA_KIND_HANDLE,
    LLG_NBA_KIND_PROCESS,
    LLG_NBA_KIND_VALUES,
    LLG_NBA_KIND_CONTAINER,
};

// One queued nonblocking update: what every kind has, then the payload of
// its kind. 120 bytes with 64-bit pointers and the compact value backend (a
// 128-byte heap chunk); a variable with a static shadow takes none
// (llg_nba_shadow_t).
typedef struct llg_nba {
    struct llg_nba* queue_next;
    struct llg_nba* queue_prev;
    uint64_t time;
    uint64_t sequence;
    uint8_t region; // llg_region_t
    uint8_t kind;
    // Packed kind: `mask` holds the bits the update writes, or `value` is
    // the slice for range_offset/range_width (an empty range writes nothing).
    uint8_t has_mask;
    uint8_t has_range;
    // Packed kind: the driver slot of net_target (here, it fills the line).
    int32_t net_slot;
    // Destination inside a native value, resolved at commit (the target
    // fields are unused until then), or the binding to an issuer.
    struct llg_nba_locator* locator;
    // Pin of a packed or fixed-array destination's value scope, or NULL.
    llg_value_scope_t* target_scope;
    // Packed kind: the value or slice. Values kind: the storage position of
    // a range write.
    sv4_t value;
    union {
        struct { // LLG_NBA_KIND_PACKED
            sv4_t* target;
            // A driver slot of this net instead of `target`, or NULL.
            llg_net_t* net_target;
            uint32_t range_offset;
            uint32_t range_width;
            // Owned copy of a tagged-member write's commit-time checks, or NULL.
            llg_ref_view_t* tag_view;
            // Owned mask of a masked update (has_mask), or NULL: rare, so
            // held out of line.
            sv4_t* mask;
        };
        struct { // LLG_NBA_KIND_REAL
            double* real_target;
            double real_value;
        };
        llg_event_object_t* event_target; // LLG_NBA_KIND_EVENT
        struct { // LLG_NBA_KIND_FIXED: the owned image to apply
            llg_fixed_array_t* fixed_target;
            llg_fixed_array_t* fixed_value;
        };
        // Persistent native destination and its owned issue-time value.
        union {
            struct { // LLG_NBA_KIND_STRING
                llg_string_t* target;
                llg_string_t value;
            } string;
            struct { // LLG_NBA_KIND_HANDLE
                void** target;
                void* value;
                // Change marker of handle storage, or NULL.
                sv4_t* dependency;
            } chandle;
            // LLG_NBA_KIND_PROCESS: a process variable and a pinned handle.
            struct {
                llg_process_handle_t** target;
                llg_process_handle_t* value;
                sv4_t* dependency;
            } process;
            // LLG_NBA_KIND_VALUES: descriptor-backed array write, the whole
            // array (`whole`) or the payload's elements from the storage
            // position held in `value`.
            struct {
                llg_dyn_value_array_t* target;
                llg_dyn_value_array_t* payload;
                int32_t whole;
            } values;
            // LLG_NBA_KIND_CONTAINER: whole-container write, a deep copy of
            // the source, replacing `target`, or the located item when
            // `target` is NULL.
            struct {
                void* target;
                void* payload;
                int32_t kind;
            } container;
        } native;
    };
} llg_nba_t;
_Static_assert(LLG_REGION_COUNT <= UINT8_MAX + 1, "a queued update's region fits a byte");

typedef struct {
    llg_nba_t* head;
    llg_nba_t* tail;
} llg_nba_queue_t;

typedef struct llg_nba_bucket {
    struct llg_nba_bucket* next;
    uint64_t time;
    llg_nba_queue_t queues[LLG_REGION_COUNT];
} llg_nba_bucket_t;

static void nba_locator_destroy(llg_nba_locator_t* locator) {
    if (!locator) return;
    for (size_t index = 0; index < locator->index_count; ++index)
        sv4_destroy(&locator->indices[index]);
    free(locator->indices);
    free(locator->items);
    free(locator);
}

static void nba_container_destroy(int32_t kind, void* payload) {
    switch (kind) {
    case LLG_NBA_CONTAINER_DYN: llg_dyn_destroy(payload); break;
    case LLG_NBA_CONTAINER_QUEUE: llg_queue_destroy(payload); break;
    case LLG_NBA_CONTAINER_ASSOC: llg_assoc_destroy(payload); break;
    case LLG_NBA_CONTAINER_DYN_VALUE: llg_dyn_value_destroy(payload); break;
    case LLG_NBA_CONTAINER_QUEUE_VALUE: llg_queue_value_destroy(payload); break;
    default: llg_assoc_value_destroy(payload); break;
    }
    free(payload);
}

// Updates of an event-controlled write, built at issue and waiting for the
// control (`llg_nba_hold_new`), linked through `queue_next`.
typedef struct llg_nba_hold {
    llg_nba_t* head;
    llg_nba_t* tail;
    uint64_t issued;
    struct llg_nba_hold* prev;
    struct llg_nba_hold* next;
} llg_nba_hold_t;

// Time steps of one trim window of the record pool (nba_pool_trim).
#ifndef LLG_NBA_POOL_TRIM_STEPS
#define LLG_NBA_POOL_TRIM_STEPS 64u
#endif

// Finished update records, linked by queue_next, for the next updates
// (nba_take), without their values. `low` is the fewest the list held since
// the trim window began: so many stayed idle the whole window, and
// nba_pool_trim frees them when it ends. So the records, open and pooled,
// never outnumber the most open at once within the current and the previous
// window, and a burst's records go back to the allocator within two windows.
typedef struct {
    llg_nba_t* free;
    size_t count;
    size_t low;
    uint32_t steps;
} llg_nba_pool_t;
static llg_nba_pool_t nba_pool;

// A zeroed record, from the pool when it holds one. Out of line, as is
// nba_give: the update entry points that inline new_nba_in_region and
// nba_destroy call one function where they called the allocator, so the
// unit's other functions keep their inlining.
static LLG_HOT LLG_NOINLINE llg_nba_t* nba_take(void) {
    llg_nba_t* n = nba_pool.free;
    if (LLG_CO_UNLIKELY(n == NULL))
        return (llg_nba_t*)llg_checked_calloc(1, sizeof(llg_nba_t), "nonblocking assignment");
    nba_pool.free = n->queue_next;
    if (--nba_pool.count < nba_pool.low) nba_pool.low = nba_pool.count;
    memset(n, 0, sizeof(*n));
    return n;
}

static LLG_HOT LLG_NOINLINE void nba_give(llg_nba_t* n) {
    n->queue_next = nba_pool.free;
    nba_pool.free = n;
    ++nba_pool.count;
}

static LLG_COLD LLG_OUTLYING void nba_pool_trim(void) {
    for (size_t idle = nba_pool.low; idle; --idle) {
        llg_nba_t* n = nba_pool.free;
        nba_pool.free = n->queue_next;
        free(n);
    }
    nba_pool.count -= nba_pool.low;
    nba_pool.low = nba_pool.count;
    nba_pool.steps = 0;
}

// Time advances to another step (llg_rt_run).
static LLG_HOT inline void nba_pool_step(void) {
    if (LLG_CO_UNLIKELY(++nba_pool.steps >= LLG_NBA_POOL_TRIM_STEPS)) nba_pool_trim();
}

// Frees every pooled record (llg_rt_cleanup, after every update is gone).
static void nba_pool_release(void) {
    nba_pool.low = nba_pool.count;
    nba_pool_trim();
}

static LLG_HOT void nba_destroy(llg_nba_t* nba) {
    if (!nba) return;
    nba_locator_destroy(nba->locator);
    sv4_destroy(&nba->value);
    switch (nba->kind) {
    case LLG_NBA_KIND_PACKED:
        if (nba->mask) {
            sv4_destroy(nba->mask);
            free(nba->mask);
        }
        free(nba->tag_view);
        break;
    case LLG_NBA_KIND_FIXED:
        if (nba->fixed_value) {
            llg_fixed_array_destroy(nba->fixed_value);
            free(nba->fixed_value);
        }
        break;
    case LLG_NBA_KIND_STRING: llg_string_destroy(&nba->native.string.value); break;
    case LLG_NBA_KIND_VALUES:
        if (nba->native.values.payload) {
            llg_dyn_value_destroy(nba->native.values.payload);
            free(nba->native.values.payload);
        }
        break;
    case LLG_NBA_KIND_CONTAINER:
        nba_container_destroy(nba->native.container.kind, nba->native.container.payload);
        break;
    default: break;
    }
    value_scope_release(nba->target_scope);
    nba_give(nba);
}

// Further scheduled transitions of a module path destination bit after the
// record's own pending one, in time order (30.7): they exist only while a
// pulse passes or is filtered to x. `states` are 0, 1, 2 (x) or 3 (z).
typedef struct llg_path_queue {
    uint64_t* times;
    uint8_t* states;
    uint32_t count;
    uint32_t capacity;
} llg_path_queue_t;

struct llg_inertial {
    struct llg_inertial* next_all;
    struct llg_inertial* next_pending;
    struct llg_inertial* prev_pending;
    llg_inertial_t** handle;
    sv4_t* target;
    llg_net_t* net;
    llg_net_t* publication_net; // net-delay commit, not a driver contribution
    uint32_t publication_bit;   // the bit a per-bit net delay commits; an enable
                                // pair's strength1-only slot
    int8_t bit_publication;     // commits bits from publication_bit of publication_net
    int8_t path_stage;          // a module path destination bit, before the net delay
    int8_t lsb_rule;            // net delay: the new LSB value selects the delay
    int8_t part;                // drives bits [part_lsb, part_lsb + part_width) of net slot
                                // `slot`; LLG_INERTIAL_ENABLE_PAIR also of a second slot, with
                                // `current` and `value` holding {strength1, strength0} halves
    uint32_t part_lsb;
    uint32_t part_width;
    int32_t slot;
    int32_t pending;
    uint64_t time;
    llg_region_t region;
    uint32_t selected_lsb;      // a selected driver of a variable drives bits
                                // [selected_lsb, selected_lsb + selected_width)
                                // of it; both 0: the whole target; width 0 with
                                // UINT32_MAX: no bit. Both fill alignment padding.
    sv4_t current;
    sv4_t value;
    sv4_t mask;
    int32_t has_mask;
    uint32_t selected_width;
    uint64_t rise;
    uint64_t fall;
    uint64_t turn_off;
    llg_path_queue_t* queue;    // a path-stage bit's later transitions, or NULL
};

typedef struct llg_semaphore_wait llg_semaphore_wait_t;

typedef struct {
    llg_expr_event_spec_t* expressions;
    llg_event_spec_t* specs;
    llg_wait_dependency_t* dependencies;
    sv4_t* last;
    double* real_last;
    // Qualifier latched at the last matching write of each entry of a
    // gate-at-write wait (llg_wait_gate_at_write), else NULL.
    uint8_t* gate_open;
    int32_t n;
    int32_t n_evs;
    llg_event_object_t** evs;
    int32_t* event_slots; // positions in named-event waiter tables
} llg_wait_expression_payload_t;

typedef struct {
    llg_event_object_t** evs;
    int32_t* event_slots; // positions in named-event waiter tables
    int32_t n_evs;
    llg_event_object_t* triggered_ev;
    llg_event_object_t* inline_ev;
    int32_t inline_slot;
} llg_wait_event_payload_t;

typedef struct {
    llg_event_spec_t* specs;
    sv4_t* last;
    int32_t n;
    llg_event_object_t** evs;
    int32_t* event_slots; // positions in named-event waiter tables
    int32_t n_evs;
} llg_wait_mixed_payload_t;

typedef struct {
    llg_event_object_t** evs;
    int32_t* event_slots; // positions in named-event waiter tables
    int32_t n_evs;
    llg_event_object_t** sequence;
    int32_t n_order;
    int32_t next;
    int32_t* result;
} llg_wait_order_payload_t;

typedef struct {
    sv4_t* sig;
    sv4_t value;
} llg_wait_level_payload_t;

typedef struct { llg_fork_group_t* group; } llg_wait_fork_payload_t;
typedef struct { llg_proc_t* parent; } llg_wait_fork_all_payload_t;
typedef struct { llg_process_handle_t* target; } llg_wait_process_payload_t;

typedef struct {
    llg_semaphore_t* semaphore;
    llg_semaphore_wait_t* waiter;
    uint64_t keys;
} llg_wait_semaphore_payload_t;

typedef struct {
    struct llg_wait* next;
    llg_mailbox_t* mailbox;
    llg_mailbox_target_t target;
    int32_t peek;
} llg_wait_mailbox_get_payload_t;

typedef struct {
    struct llg_wait* next;
    llg_mailbox_t* mailbox;
    llg_mailbox_value_t value;
} llg_wait_mailbox_put_payload_t;

typedef struct { uint64_t identity; } llg_wait_assertion_payload_t;

typedef union {
    llg_wait_mixed_payload_t mixed;
    llg_wait_order_payload_t order;
    llg_wait_level_payload_t level;
    llg_wait_fork_payload_t fork;
    llg_wait_fork_all_payload_t fork_all;
    llg_wait_process_payload_t process;
    llg_wait_semaphore_payload_t semaphore;
    llg_wait_mailbox_get_payload_t mailbox_get;
    llg_wait_mailbox_put_payload_t mailbox_put;
    llg_wait_assertion_payload_t assertion;
} llg_wait_rare_t;

typedef struct llg_wait_source llg_wait_source_t;
enum { LLG_WAIT_GATE_NEXT = 1u, LLG_WAIT_GATE_ARMED = 2u };
// One timing check terminal on a watched storage address
// (scheduler/timing_checks.c).
typedef struct llg_timing_watch {
    llg_timing_check_set_t* set;
    uint32_t terminal;
    struct llg_timing_watch* next;
} llg_timing_watch_t;
static void timing_terminals_changed(llg_timing_watch_t* watch);
// The direct switch controls that read one watched storage address: the
// entries [first, first + count) of the sorted control table and the last
// seen words of the storage (scheduler/switches.c).
typedef struct llg_switch_watch {
    sv4_t* signal;
    uint32_t first;
    uint32_t count;
    uint32_t words;
    uint64_t* shadow;
} llg_switch_watch_t;
static void switch_controls_changed(llg_switch_watch_t* watch);
typedef struct llg_wait_subscription {
    struct llg_wait_subscription* next;
    struct llg_wait_subscription** prev_link;
    llg_wait_source_t* source;
    struct llg_wait* wait; // NULL for a publication cursor
} llg_wait_subscription_t;

// A change waiting for its check (T1-D11, scheduler/dependencies.c), at most
// one per row: the value before the first write, and a cursor at the head of
// the subscribers that keeps the row alive and leaves out waiters armed after
// that write. A marker's record toggles the marker at the check if a cell
// bound to it changed (`fire`) or the handle in `slot` is not `before_handle`.
// A packed storage with no row when its first write is routed has no waiter
// to walk at the check (a waiter armed later sees nothing), so it gets a
// rowless record instead: no row or cursor, found through its clocking
// history entry (`edge`) or through a marker record it opened (`owner`).
typedef enum {
    LLG_CHANGE_PACKED,
    LLG_CHANGE_REAL,
    LLG_CHANGE_MARKER,
    LLG_CHANGE_ROWLESS,
} llg_change_kind_t;

typedef struct llg_change {
    llg_wait_subscription_t cursor;
    const void* key; // The storage or marker.
    struct llg_clocking_edge* edge;
    sv4_t before;
    double before_real;
    void* const* slot;
    void* before_handle;
    size_t index;      // In g.changes.
    // Whether markers are bound to the storage, as of binding epoch
    // `bind_epoch` (dependencies.c, change_bound).
    uint64_t bind_epoch;
    // Contents marker of the array holding a packed storage, once
    // `contents_known` (set by the write that publishes it).
    sv4_t* contents;
    // The marker records a routed storage fires at its check, each with the
    // serial it had (a forgotten record is recycled with a new serial), when
    // `fires_exact`; otherwise the check looks the markers up.
    struct llg_change* fires[2];
    uint64_t fires_serial[2];
    // A marker record opened by a rowless record's first write: that record,
    // valid while it keeps `owner_serial`.
    struct llg_change* owner;
    uint64_t owner_serial;
    uint64_t serial;
    llg_change_kind_t kind;
    uint8_t fire;
    uint8_t bound;
    uint8_t contents_known;
    uint8_t fires_exact;
    // Every write the record covers was a combinational member's store, which
    // marked the members that read the storage (combinational.c).
    uint8_t comb_marked;
    // The first part of a late cell's record saw a change
    // (change_settle_late_first).
    uint8_t late_changed;
    // One more than the combinational member whose evaluation opened the
    // record, 0 for none (llg_comb_t.evaluating). Its check does not mark
    // that member: like a process that waits again after its writes, a
    // member does not see the changes its own evaluation made (a function
    // it calls may write what it reads).
    uint32_t comb_writer;
} llg_change_t;

// The record of a packed storage of at most 64 bits whose row needs nothing
// of a record but the value before, the cursor and the serial
// (dependencies.c, "Narrow records"): kept by its row from the first such
// write on, so that a write opens it with a few stores into one line and
// the check reads it there. Its row's `narrow_open` tells that it is open,
// `narrow_marked` is llg_change_t.comb_marked; `before_a`, `before_b` are
// the words of the value before (value/class.h).
typedef struct llg_change_narrow {
    llg_wait_subscription_t cursor;
    uint64_t serial;
    uint64_t before_a;
    uint64_t before_b;
    uint32_t index; // In g.changes.
    uint32_t comb_writer;
} llg_change_narrow_t;
#define LLG_CHANGE_NARROW_ALIGN 64u

// An entry of g.changes: an llg_change_t, or an llg_change_narrow_t with
// bit 0 set (dependencies.c, change_entry_narrow); 0 for a forgotten one.
typedef uintptr_t llg_change_entry_t;
#define LLG_CHANGE_ENTRY_NARROW ((uintptr_t)1u)

// An entry of the row index (wait_queues.c); a NULL key is a free entry.
typedef struct {
    const void* key;
    llg_wait_source_t* row;
} llg_wait_slot_t;

// The direct row links of the model's static storage (wait_queues.c): the
// row of a key within the span the model noted (llg_storage_span) sits in a
// slot of the key's address, one slot per 2^LLG_ROW_LINK_GRAIN_SHIFT bytes,
// in pages of 2^LLG_ROW_LINK_PAGE_SHIFT bytes of the span made when a row of
// theirs is first linked. Keys outside the span keep the row index.
#define LLG_ROW_LINK_GRAIN_SHIFT 3u
#define LLG_ROW_LINK_PAGE_SHIFT 9u
#define LLG_ROW_LINK_PAGE_SLOTS (1u << (LLG_ROW_LINK_PAGE_SHIFT - LLG_ROW_LINK_GRAIN_SHIFT))
typedef struct {
    uintptr_t low;               // first byte of the linked span, page aligned
    uintptr_t span;              // its bytes; 0 links no key
    llg_wait_source_t*** pages;  // span >> LLG_ROW_LINK_PAGE_SHIFT entries
    // The extents noted since the span was last laid out, [noted_low,
    // noted_high); the next row creation covers them (row_links_cover).
    uintptr_t noted_low, noted_high;
} llg_row_links_t;

struct llg_wait_source {
    const void* key;
    llg_wait_subscription_t* head;
    llg_wait_source_t* next;  // in the pool of freed rows
    llg_change_t* change;
    // Value-change watch (VPI cbValueChange): a waiter-less subscription that
    // keeps the row alive, and the number of watches sharing it. Publication
    // already looks this row up, so unwatched storage pays nothing extra.
    llg_wait_subscription_t* watch;
    uint32_t watchers;
    // Subscribers that see each write as well as the check: retained
    // memberships of ordered dependency waits, which log each write (S3-D5),
    // and expression waits whose qualifiers are read at the write (AA-D6).
    uint32_t write_walkers;
    // Timing check terminals on this address.
    llg_timing_watch_t* timing;
    // Direct switch controls on this address.
    llg_switch_watch_t* switches;
    // The waiter-less subscription that keeps the row alive while timing
    // check terminals, switch controls or check consumers observe it
    // (wait_source_keep, wait_source_unkeep).
    llg_wait_subscription_t* keep;
    // Live force expressions that read the storage.
    uint32_t force_reads;
    // How many consumers that see one change per check instead of each write
    // (T1-D11) observe the storage: its force reads and its switch control
    // watch. A deferred write of the storage opens a record (change_begin),
    // and its check runs them (check_consumers_changed).
    uint32_t checks;
    // A cell of llg_cells_settle_late: its record settles in two parts, the
    // second with the marker records (change_flush).
    uint8_t late;
    // The last subscriber is the subscription of combinational members that
    // read the storage (comb_build_fanouts), which stays for the run: its
    // record's check marks them (commit_nbas keeps that order).
    uint8_t comb;
    // `narrow` is open (its cursor is linked), and its comb_marked.
    uint8_t narrow_open;
    uint8_t narrow_marked;
    // The narrow record this row keeps once it opened one, until the row is
    // freed (dependencies.c, "Narrow records").
    llg_change_narrow_t* narrow;
};

// One limb covers scalar clocks and packed values through 64 bits. Larger
// capacities grow every process; keep the measured 128-byte wait budget.
#define LLG_WAIT_INLINE_LIMBS 1u
#define LLG_WAIT_INLINE_SPECS 1u

typedef struct {
    llg_wait_subscription_t subscription;
    llg_event_spec_t specs[LLG_WAIT_INLINE_SPECS];
    uint32_t width;
    int8_t is_signed;
    llg_sv4_vpi_word_t words[LLG_WAIT_INLINE_LIMBS];
    uint64_t reserved; // Preserve the process record layout across this bridge migration.
} llg_wait_inline_payload_t;

// A dependency wait's list, snapshots and source memberships, kept by its
// process after a wake. A process that re-arms the same dependency list (a
// continuous assignment, gate, UDP or `@*` loop) reuses them: each membership
// moves back to the head of its source list, which is exactly where a fresh
// registration would insert it, so wake order is unchanged. Between wakes the
// memberships stay linked with a NULL waiter, which publication skips like a
// cursor; a different list or the end of the process releases them.
// LLG_DEV_LEGACY_GATE_PATH (a development-only C define) keeps the earlier
// per-wake registration and net-write paths for differential tests.
#ifdef LLG_DEV_LEGACY_GATE_PATH
#define LLG_GATE_FAST_PATH 0
#else
#define LLG_GATE_FAST_PATH 1
#endif

typedef struct {
    llg_wait_dependency_t* dependencies;
    sv4_t* last;
    int32_t n;
    llg_wait_subscription_t* subscriptions;
    size_t n_subscriptions;
    // Change order of an ordered wait (llg_wait_changes), else NULL.
    struct llg_wait_change_log* changes;
} llg_wait_retained_t;

typedef struct llg_wait {
    struct llg_wait* next;         // all active waits (signal + timed + zero-delay)
    struct llg_wait** prev_link;  // O(1) global-list removal
    llg_wait_subscription_t* subscriptions;
    size_t n_subscriptions;
    llg_proc_t* proc;
    llg_wait_kind_t kind;
    llg_region_t resume_region;
    union {
        struct {
            uint64_t time;
            struct llg_wait* next; // sorted timed list
            struct llg_wait* region_next; // typed zero-delay region queue
        } timer;
        llg_wait_inline_payload_t single;
        llg_wait_event_payload_t event;
        llg_wait_expression_payload_t expression;
        llg_wait_rare_t* rare;
    } payload;
} llg_wait_t;

// The order in which the dependencies of an ordered wait changed since it
// was armed (llg_wait_changes): those whose change woke it, then each other
// one the first time it changed while the process was queued. Between wakes
// the retained memberships point at `sink` (kind W_CHANGE_LOG, never in the
// waiter list) instead of NULL, so publication logs without waking
// anything. A (storage, offset) pair holds one entry, so `cap`, the
// dependency count, bounds the log.
typedef struct llg_wait_change_log {
    llg_wait_t sink;
    llg_wait_change_t* changes;
    uint32_t n;
    uint32_t cap;
} llg_wait_change_log_t;

struct llg_semaphore_wait {
    llg_semaphore_wait_t* next;
    llg_semaphore_t* owner;
    llg_proc_t* proc;
    uint64_t keys;
};

struct llg_semaphore {
    uint64_t available;
    llg_semaphore_wait_t* wait_head;
    llg_semaphore_wait_t* wait_tail;
    llg_semaphore_t* next_all;
};

typedef struct llg_mailbox_message {
    struct {
        // Queue link while the message is queued.
        struct llg_mailbox_message* next;
    } link;
    llg_mailbox_value_t value;
} llg_mailbox_message_t;

struct llg_mailbox {
    uint64_t bound;              // zero is unbounded
    int32_t kind;                    // LLG_MAILBOX_* expected message kind
    uint32_t width;
    int8_t is_signed;
    int8_t two_state;
    int8_t shortreal;
    uint64_t type_id;            // LLG_MAILBOX_VALUE equivalence class
    uint64_t length;
    llg_mailbox_message_t* head;
    llg_mailbox_message_t* tail;
    llg_wait_t* get_head;
    llg_wait_t* get_tail;
    llg_wait_t* put_head;
    llg_wait_t* put_tail;
    /* Count change marker, allocated when a wait first observes num(). */
    sv4_t* dependency;
    struct llg_mailbox* next;
};

typedef struct llg_fork_child {
    struct llg_fork_child* next;
    llg_proc_t* proc;            // NULL once freed by disable_fork
} llg_fork_child_t;

// Held groups that are no fork: what else ends with the process that issued it
// (S09-D8). `wait fork` does not wait for them.
enum {
    LLG_JOIN_BOUND = 3,  // the process of a timed trigger's event control
    LLG_JOIN_UPDATE = 4, // a pending update; the group is an llg_bound_update_t
};

struct llg_fork_group {
    int32_t join_kind;                // LLG_JOIN* above and in llg_rt.h
    int32_t remaining;                // live children; decremented on done AND on kill
    int32_t resumed;                  // join_any: parent already woken
    int32_t terminal;                 // group was moved to the zombie list
    int32_t started;                  // join_none children became eligible to run
    int32_t holding;                  // finished children still holding live descendants
    llg_proc_t* parent;          // spawning proc
    llg_fork_child_t* children;  // for disable_fork
    llg_fork_child_t* children_tail; // source-order O(1) append
    struct llg_fork_group* next_g; // per-proc live-group list (or zombie list)
    struct llg_fork_group* prev_g; // live-list predecessor, NULL when detached
    uint32_t target_declaration;
    uint32_t target_instance;
    int32_t has_target;
    llg_region_t child_region;    // region inherited by children at the fork site
    llg_activation_t* owner_activation;
};

// A pending update that ends with its issuer: exactly one of `nba` and
// `trigger` is set.
typedef struct llg_bound_update {
    llg_fork_group_t group; // first: the group lists link and free it
    llg_nba_t* nba;
    struct llg_deferred_trigger* trigger;
} llg_bound_update_t;

typedef enum {
    LLG_FRAME_ALIAS_NONE = 0,
    LLG_FRAME_ALIAS_PACKED,
    LLG_FRAME_ALIAS_REAL,
    LLG_FRAME_ALIAS_SLOT,
} llg_frame_alias_kind_t;

typedef struct {
    llg_frame_slot_kind_t kind;
    llg_frame_alias_kind_t alias_kind;
    union {
        sv4_t packed;
        double real;
        void* opaque;
        /* An opaque handle slot that a wait observes keeps its change
         * marker beside the handle (`llg_frame_opaque_marker`). */
        struct {
            void* opaque;
            sv4_t* marker;
        } handle;
        llg_string_t string;
        struct {
            void* data;
            void (*destroy)(void*);
        } object;
    } value;
    union {
        sv4_t* packed;
        double* real;
        struct {
            llg_frame_t* frame;
            size_t slot;
        } slot;
    } alias;
} llg_frame_slot_t;

struct llg_frame {
    size_t refs;
    size_t nslots;
    llg_frame_slot_t* slots;
    // Every live frame, for collector roots (SIM-018). Not part of `g`: a
    // frame may be released after runtime cleanup by model storage.
    struct llg_frame* all_next;
    struct llg_frame** all_prev_link;
};
static llg_frame_t* all_frames;

struct llg_activation {
    uint32_t declaration;
    uint32_t instance;
    llg_proc_t* proc;
    struct llg_activation* parent;
    struct llg_activation* proc_next;
    struct llg_activation* all_next;
    struct llg_activation** all_prev_link;
    struct llg_activation** proc_prev_link;
    size_t refs;
    int32_t disabled;
    int32_t detached;
};

// Process handles intentionally outlive the coroutine they identify. The
// runtime owns one reference while `proc` is live; HDL variables and await
// registrations add their own references. `linked` is cleared during runtime
// teardown so a handle released by generated model cleanup never touches a
// zeroed scheduler context.
struct llg_process_handle {
    size_t refs;
    llg_proc_t* proc;
    // The process running static initialization (S13-D7): no coroutine,
    // the stream of its initialization scope while it runs. NULL otherwise.
    llg_rng_state_t* init_rng;
    int32_t status;
    int32_t linked;
    int32_t pinned; // one permanent reference for uncounted storage
    struct llg_process_handle* next;
    struct llg_process_handle** prev_link;
};

typedef struct llg_process_local_ref {
    llg_process_handle_t** slot;
    llg_process_handle_t* value;
    struct llg_process_local_ref* next;
} llg_process_local_ref_t;

typedef struct llg_program {
    uint64_t instance;
    size_t live_initials;
    int32_t had_initial;
    int32_t closed;
    struct llg_program* next;
} llg_program_t;

static llg_value_scope_t* root_value_scopes;
static llg_value_scope_t* all_value_scopes;

// Where a process waits for its turn (llg_proc_t.queued): the queue of its
// region.
enum { LLG_QUEUED_REGION = 1 };
// llg_proc_t.domain_state: the kept wait of a clock domain's carrier
// (domains.c).
enum { LLG_DOMAIN_ARMED = 1, LLG_DOMAIN_WOKEN = 2 };

struct llg_proc {
    llg_region_t wait_resume_region;
    uint8_t has_wait_resume_region;
    // 0, or the state of a clock domain's carrier, whose wait stays
    // registered: LLG_DOMAIN_ARMED while it waits, LLG_DOMAIN_WOKEN from its
    // wake until it arms again (domains.c). Shares the word of the flag
    // above, so the record keeps its size.
    uint8_t domain_state;
    // Flags are bytes so the suspension state below fits the same padding.
    uint8_t completed;
    uint8_t killed;
    uint8_t suspended;
    uint8_t wake_pending;
    // How suspension treats the registered wait (llg_wait_control_t) and
    // whether it withheld an occurrence while suspended; the classification
    // requested for the next wait (llg_arm_event_dependencies,
    // llg_wait_refresh_on_resume); whether the last wait ended with a
    // resume-time refresh (llg_wait_refreshed).
    uint8_t wait_control;
    uint8_t wait_missed;
    uint8_t next_wait_event;
    uint8_t next_wait_refresh;
    uint8_t wait_refreshed;
    // The next (LLG_WAIT_GATE_NEXT) and the registered (LLG_WAIT_GATE_ARMED)
    // expression wait read their qualifiers at the write that produced the
    // event (llg_wait_gate_at_write).
    uint8_t wait_gate;
    // A disable ended the named block that is this fork branch's whole body
    // (llg_activation_exit_terminal): the process ends KILLED (SV 9.7).
    uint8_t disabled_whole;
    // Woken from an event control or wait statement while it had pending
    // deferred assertion reports: flush them when it resumes (SV 16.4.2).
    uint8_t deferred_flush;
    // Its waits count toward the end-of-simulation deadlock report
    // (LLG_DESC_BLOCKABLE); fits the flag padding above.
    uint8_t deadlock_counted;
    // A VPI cbEnterThread record watches this process (llg_rt_thread_watch_enter).
    uint8_t vpi_enter;
    // The next dependency wait records its change order (llg_wait_changes);
    // the registered one does.
    uint8_t next_wait_ordered;
    uint8_t wait_ordered;
    // 1 while the process belongs to a clock domain: from its
    // llg_domain_join_* until it ends (domains.c). The last byte of the flag
    // padding.
    uint8_t domain_member;
    llg_process_handle_t* handle;
    llg_process_local_ref_t* process_locals;
    union {
        // Retired-list link: set only once the record is unregistered and
        // has no fork or held groups left (proc_retire_completed,
        // llg_kill_proc), so it never overlaps a held list.
        llg_proc_t* next_retired;
        // Ended groups kept while a finished child still holds live
        // descendants ("Holding descendants", process_control.c), so kill
        // and disable fork of this process or an ancestor reach them (SV
        // 9.6.3, 9.7). Linked through next_g/prev_g.
        llg_fork_group_t* held_groups;
    };
    llg_fork_group_t* fork_groups; // live groups spawned by this proc
    llg_fork_group_t* fork_groups_tail; // source-order O(1) append
    llg_fork_group_t* pending_fork_groups; // first join_none group not yet started
    llg_fork_group_t* grp;         // group this proc belongs to (NULL top-level)
    llg_fork_child_t* fork_child;   // owning group node for O(1) cancellation
    llg_frame_t* frame;            // retained activation storage, when captured
    llg_ref_scope_t* reference_top; // retained call-argument cells
    llg_rng_state_t rng;           // process-local random stream
    llg_program_t* program;         // runtime-owned originating program instance
    int32_t registry_slot;             // stable all_procs position
    int32_t program_live;              // counted initial, never a fork descendant
    uint64_t assertion_owner;      // stable per-run identity for deferred reports
    uint64_t action_assertion;     // assertion whose Reactive action spawned us
    int32_t is_assertion_action;
    // Index + 1 of this process's newest pending deferred assertion report
    // (validated against the report owner; fits the existing padding).
    uint32_t deferred_last;
    // A mailbox message delivered to this blocked getter that it has not
    // resumed to take yet (SIM-017); handed back if the process dies first.
    struct llg_mailbox_message* mailbox_delivery;
    // Dependency wait retained across re-arms (llg_wait_retained_t).
    llg_wait_retained_t* retained_wait;
    // Resume-hot fields are packed next to the chain and appended root frame.
    llg_value_scope_t* value_scopes;
    llg_activation_t* activation_top;
    const char* name;
    llg_proc_t* next_region;
    llg_region_t region;
    int32_t queued; // 0 or LLG_QUEUED_REGION
    int32_t status;
    uint64_t budget_steps;
    uint64_t budget_time;
    llg_wait_t wait;
    llg_co_chain_t chain; // last: LLG_CO_ROOT(&chain) follows the record
};

/* Set only once a model starts a foreign call context (ADV-018). */
static void (*process_end_hook)(llg_proc_t* proc, int32_t unwind) = NULL;

void llg_rt_set_process_end_hook(void (*hook)(llg_proc_t* proc, int32_t unwind)) {
    process_end_hook = hook;
}

/* Set only while a VPI application needs thread events (llg_rt.h). */
static void (*thread_hook)(int32_t slot, uint64_t identity, int32_t event) = NULL;

void llg_rt_set_thread_hook(void (*hook)(int32_t slot, uint64_t identity, int32_t event)) {
    thread_hook = hook;
}

static void thread_event(const llg_proc_t* proc, int32_t event) {
    if (thread_hook && proc->registry_slot >= 0)
        thread_hook(proc->registry_slot, proc->assertion_owner, event);
}

static void free_proc_record(llg_proc_t* proc) {
    if (!proc) return;
    llg_co_arena_release(&proc->chain.arena);
    free(proc);
}

#if UINTPTR_MAX == UINT64_MAX
_Static_assert(sizeof(llg_wait_t) == 128,
               "64-bit wait record size changed; update the measured layout contract");
_Static_assert(offsetof(llg_proc_t, chain) + sizeof(llg_co_chain_t) -
                       offsetof(llg_proc_t, value_scopes) ==
                   240,
               "64-bit resume-hot process block size changed");
_Static_assert(offsetof(llg_proc_t, chain) + sizeof(llg_co_chain_t) ==
                   sizeof(llg_proc_t),
               "coroutine chain must remain the process record's last member");
_Static_assert(sizeof(llg_proc_t) == 424,
               "64-bit process record size changed; update the layout contract");
#endif

static void llg_runtime_service_enter(const llg_proc_t* self,
                                      const char* service) {
#ifdef LLG_CO_DEBUG
    if (self && self->chain.exiting) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "runtime service %s called on an exiting process", service ? service : "<unknown>");
        abort();
    }
#else
    (void)self;
    (void)service;
#endif
}

static int32_t region_can_mutate(const char* action);
static llg_nba_t* new_nba(uint64_t ticks);
static llg_nba_t* new_clocking_nba(uint64_t ticks);
static void enqueue_nba(llg_nba_t* n);
static void free_all_nbas(void);
static llg_nba_t* nba_event_queue(llg_event_object_t* target, uint64_t ticks);
static LLG_OUTLYING void nba_bind(llg_nba_t* n);
static LLG_OUTLYING void deferred_trigger_bind(struct llg_deferred_trigger* trigger);
static LLG_OUTLYING void bound_update_queued(llg_bound_update_t* bound, llg_nba_t* n);
static LLG_OUTLYING void bound_update_end(llg_bound_update_t* bound);
static LLG_OUTLYING void bound_update_drop(llg_fork_group_t* grp);
static void promote_delayed_nbas(void);
static void deferred_trigger_source_change(sv4_t* sig, double* real);
static void deferred_trigger_event(llg_event_object_t* ev);
static inline int32_t changes_watched(void);
static void add_region_callback(llg_region_t region,
                                llg_region_callback_fn callback, void* data,
                                uint64_t ticks, llg_region_callback_id_t* id);
static void process_local_release_all(llg_proc_t* proc);
static void start_pending_fork_children(llg_proc_t* parent);
static void proc_complete(llg_proc_t* self);
static void wait_retained_drop(llg_proc_t* proc);
static void wait_change_note(llg_wait_change_log_t* log, const void* key,
                             uint32_t bit);
static void event_triggered_unlink(llg_wait_t* w);
static void mailbox_unlink_wait(llg_wait_t* w);
static void mailbox_value_destroy(llg_mailbox_value_t* value);
static LLG_OUTLYING void assertion_disable_signal_changed(sv4_t* signal);
static LLG_OUTLYING void assertion_abort_condition_changed(void);
struct llg_clock_signal;
static void assertion_clock_signal_changed(struct llg_clock_signal* users, sv4_t* signal,
                                           sv4_t old, sv4_t value);
struct llg_concurrent_assertion;
static void free_assertion_clock_events(struct llg_concurrent_assertion* assertion);
static void assertion_marks_preponed(void);
static int32_t proc_is_delayed_call(const llg_proc_t* proc);
static void free_delayed_calls(void);
static void wake_proc(llg_proc_t* p);
static void wake_proc_at(llg_proc_t* p, uint64_t serial);
// Combinational members (combinational.c).
static void comb_published(const llg_wait_subscription_t* cursor, const sv4_t* target,
                           const sv4_t* old, uint64_t serial);
static LLG_COLD LLG_OUTLYING void comb_redrive(const void* row);
static LLG_COLD LLG_OUTLYING void comb_release(void);
// Bumped by every registration of a consumer that observes a packed storage
// at each write without a row (clocking history, bound markers, sampled
// history, clock signals, marked array cells), and never reset: a member's
// store and a shadow's commit cache their absence for one epoch
// (plain_store_learn).
static uint64_t comb_observer_epoch = 1;
// The plain-store rule (combinational.c), which nonblocking commits share.
static inline int32_t plain_store_rule(int32_t alone, int32_t fits, uint64_t* fact,
                                       sv4_t* target);
static inline void plain_store_consumers(sv4_t* target);
static LLG_NOINLINE int32_t comb_commit_store(llg_wait_source_t* row, sv4_t* target,
                                              const sv4_t* value);
static LLG_NOINLINE void domain_wake(llg_proc_t* carrier, uint64_t serial);
static LLG_COLD LLG_OUTLYING void domain_misuse(const llg_proc_t* p, const char* what);
static LLG_OUTLYING void domains_release(void);
static LLG_COLD LLG_OUTLYING void comb_subscriptions_gather(llg_wait_subscription_t* nodes,
                                                            size_t n);
static int32_t wait_held_by_suspension(llg_wait_t* w);
static void wake_assertion_waiter(uint64_t identity);
static void semaphore_waiter_unlink(llg_wait_t* wait);
static void mailbox_drop_delivery(llg_proc_t* proc);
static void semaphore_wake_available(llg_semaphore_t* semaphore);
static void llg_kill_proc_tree(llg_proc_t* p);
static void llg_kill_proc_tree_internal(llg_proc_t* p, int32_t notify_parent);
static void llg_fork_group_child_done(llg_fork_group_t* grp);
static void flush_deferred_assertions(void);
static void run_deferred_assertions_now(void);
static void deferred_resume_flush(llg_proc_t* proc);
llg_proc_t* llg_current(void);

static llg_frame_slot_t* frame_slot(llg_frame_t* frame, size_t slot) {
    if (!frame || slot >= frame->nslots) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "activation frame slot out of bounds");
        abort();
    }
    return &frame->slots[slot];
}

static const llg_frame_slot_t* frame_slot_const(const llg_frame_t* frame,
                                                size_t slot) {
    if (!frame || slot >= frame->nslots) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "activation frame slot out of bounds");
        abort();
    }
    return &frame->slots[slot];
}

static void frame_clear_alias(llg_frame_slot_t* entry) {
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        llg_frame_release(entry->alias.slot.frame);
    }
    if (entry->alias_kind == LLG_FRAME_ALIAS_NONE && entry->kind == LLG_FRAME_PACKED)
        sv4_destroy(&entry->value.packed);
    if (entry->alias_kind == LLG_FRAME_ALIAS_NONE && entry->kind == LLG_FRAME_STRING)
        llg_string_destroy(&entry->value.string);
    if (entry->alias_kind == LLG_FRAME_ALIAS_NONE && entry->kind == LLG_FRAME_OPAQUE &&
        entry->value.handle.marker) {
        llg_dependency_marker_destroy(entry->value.handle.marker);
        free(entry->value.handle.marker);
    }
    if (entry->alias_kind == LLG_FRAME_ALIAS_NONE && entry->kind == LLG_FRAME_OBJECT) {
        if (entry->value.object.destroy) entry->value.object.destroy(entry->value.object.data);
        free(entry->value.object.data);
    }
    memset(&entry->value, 0, sizeof(entry->value));
    entry->alias_kind = LLG_FRAME_ALIAS_NONE;
    entry->alias.packed = NULL;
}

static void frame_kind_error(llg_frame_slot_kind_t expected,
                             llg_frame_slot_kind_t actual) {
    llg_msg(LLG_MSG_INTERNAL, NULL, "activation frame slot type mismatch (expected %" PRId32 ", got %" PRId32 ")", (int32_t)expected, (int32_t)actual);
    abort();
}

llg_frame_t* llg_frame_new(size_t slots) {
    llg_frame_t* frame = (llg_frame_t*)llg_checked_calloc(
        1, sizeof(*frame), "activation frame");
    frame->refs = 1;
    frame->nslots = slots;
    frame->all_next = all_frames;
    if (all_frames) all_frames->all_prev_link = &frame->all_next;
    frame->all_prev_link = &all_frames;
    all_frames = frame;
    frame->slots = (llg_frame_slot_t*)llg_checked_calloc(
        slots, sizeof(*frame->slots), "activation frame slots");
    for (size_t i = 0; i < slots; i++) {
        frame->slots[i].kind = LLG_FRAME_PACKED;
        frame->slots[i].alias_kind = LLG_FRAME_ALIAS_NONE;
        frame->slots[i].value.packed = sv4_x(1, 0);
    }
    return frame;
}

void llg_frame_retain(llg_frame_t* frame) {
    if (!frame) return;
    if (frame->refs == SIZE_MAX) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "activation frame reference count overflow");
        abort();
    }
    frame->refs++;
}

void llg_frame_release(llg_frame_t* frame) {
    if (!frame) return;
    if (frame->refs == 0) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "activation frame reference count underflow");
        abort();
    }
    frame->refs--;
    if (frame->refs != 0) return;
    *frame->all_prev_link = frame->all_next;
    if (frame->all_next) frame->all_next->all_prev_link = frame->all_prev_link;
    // A write of this turn may still wait for its check.
    int32_t watched = changes_watched();
    for (size_t i = 0; i < frame->nslots; i++) {
        llg_frame_slot_t* slot = &frame->slots[i];
        if (watched && slot->alias_kind == LLG_FRAME_ALIAS_NONE) {
            if (slot->kind == LLG_FRAME_PACKED)
                llg_clocking_forget_signal(&slot->value.packed);
            else if (slot->kind == LLG_FRAME_REAL)
                llg_clocking_forget_signal((sv4_t*)&slot->value.real);
        }
        frame_clear_alias(slot);
    }
    free(frame->slots);
    free(frame);
}

void llg_frame_capture_value(llg_frame_t* frame, size_t slot, sv4_t value) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    sv4_t copy = sv4_clone(&value);
    frame_clear_alias(entry);
    entry->kind = LLG_FRAME_PACKED;
    sv4_move(&entry->value.packed, &copy);
}

void llg_frame_capture_real(llg_frame_t* frame, size_t slot, double value) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    frame_clear_alias(entry);
    entry->kind = LLG_FRAME_REAL;
    entry->value.real = value;
}

void llg_frame_capture_opaque(llg_frame_t* frame, size_t slot, void* value) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    frame_clear_alias(entry);
    entry->kind = LLG_FRAME_OPAQUE;
    entry->value.opaque = value;
}

void llg_frame_alias_value(llg_frame_t* frame, size_t slot, sv4_t* target) {
    if (!target) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "activation frame alias target is null");
        abort();
    }
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    frame_clear_alias(entry);
    entry->kind = LLG_FRAME_PACKED;
    entry->alias_kind = LLG_FRAME_ALIAS_PACKED;
    entry->alias.packed = target;
}

void llg_frame_alias_real(llg_frame_t* frame, size_t slot, double* target) {
    if (!target) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "activation real alias target is null");
        abort();
    }
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    frame_clear_alias(entry);
    entry->kind = LLG_FRAME_REAL;
    entry->alias_kind = LLG_FRAME_ALIAS_REAL;
    entry->alias.real = target;
}

void llg_frame_alias_slot(llg_frame_t* frame, size_t slot,
                          llg_frame_t* target, size_t target_slot) {
    if (!target || frame == target) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid activation frame alias source");
        abort();
    }
    (void)frame_slot_const(target, target_slot);
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    llg_frame_retain(target);
    frame_clear_alias(entry);
    entry->kind = llg_frame_slot_kind(target, target_slot);
    entry->alias_kind = LLG_FRAME_ALIAS_SLOT;
    entry->alias.slot.frame = target;
    entry->alias.slot.slot = target_slot;
}

llg_frame_slot_kind_t llg_frame_slot_kind(const llg_frame_t* frame,
                                          size_t slot) {
    const llg_frame_slot_t* entry = frame_slot_const(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_slot_kind(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    return entry->kind;
}

sv4_t* llg_frame_value_address(llg_frame_t* frame, size_t slot) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_value_address(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    if (entry->kind != LLG_FRAME_PACKED) {
        frame_kind_error(LLG_FRAME_PACKED, entry->kind);
    }
    return entry->alias_kind == LLG_FRAME_ALIAS_PACKED
               ? entry->alias.packed
               : &entry->value.packed;
}

void llg_frame_capture_string(llg_frame_t* frame, size_t slot,
                              const llg_string_t* value) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    llg_string_t copy = llg_string_clone(value);
    frame_clear_alias(entry);
    entry->kind = LLG_FRAME_STRING;
    entry->value.string = copy;
}

llg_string_t* llg_frame_string_address(llg_frame_t* frame, size_t slot) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_string_address(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    if (entry->kind != LLG_FRAME_STRING) {
        frame_kind_error(LLG_FRAME_STRING, entry->kind);
    }
    return &entry->value.string;
}

void* llg_frame_capture_object(llg_frame_t* frame, size_t slot, size_t size,
                               void (*destroy)(void*)) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    void* data = llg_checked_calloc(1, size ? size : 1, "activation frame object");
    frame_clear_alias(entry);
    entry->kind = LLG_FRAME_OBJECT;
    entry->value.object.data = data;
    entry->value.object.destroy = destroy;
    return data;
}

void* llg_frame_object_address(llg_frame_t* frame, size_t slot) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_object_address(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    if (entry->kind != LLG_FRAME_OBJECT) {
        frame_kind_error(LLG_FRAME_OBJECT, entry->kind);
    }
    return entry->value.object.data;
}

void** llg_frame_opaque_address(llg_frame_t* frame, size_t slot) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_opaque_address(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    if (entry->kind != LLG_FRAME_OPAQUE) {
        frame_kind_error(LLG_FRAME_OPAQUE, entry->kind);
    }
    return &entry->value.opaque;
}

sv4_t* llg_frame_opaque_marker(llg_frame_t* frame, size_t slot, int32_t allocate) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_opaque_marker(entry->alias.slot.frame, entry->alias.slot.slot,
                                       allocate);
    }
    if (entry->kind != LLG_FRAME_OPAQUE) {
        frame_kind_error(LLG_FRAME_OPAQUE, entry->kind);
    }
    if (!entry->value.handle.marker && allocate) {
        sv4_t empty = SV4_EMPTY;
        entry->value.handle.marker = (sv4_t*)llg_checked_malloc(
            1, sizeof(*entry->value.handle.marker), "handle change marker");
        *entry->value.handle.marker = empty;
    }
    return entry->value.handle.marker;
}

llg_frame_t* llg_frame_slot_frame(llg_frame_t* frame, size_t slot) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_slot_frame(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    return frame;
}

double* llg_frame_real_address(llg_frame_t* frame, size_t slot) {
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_real_address(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    if (entry->kind != LLG_FRAME_REAL) {
        frame_kind_error(LLG_FRAME_REAL, entry->kind);
    }
    return entry->alias_kind == LLG_FRAME_ALIAS_REAL
               ? entry->alias.real
               : &entry->value.real;
}

sv4_t llg_frame_read_value(const llg_frame_t* frame, size_t slot) {
    const llg_frame_slot_t* entry = frame_slot_const(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_read_value(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    if (llg_frame_slot_kind(frame, slot) != LLG_FRAME_PACKED) {
        frame_kind_error(LLG_FRAME_PACKED, llg_frame_slot_kind(frame, slot));
    }
    return entry->alias_kind == LLG_FRAME_ALIAS_PACKED
               ? sv4_clone(entry->alias.packed)
               : sv4_clone(&entry->value.packed);
}

void llg_frame_write_value(llg_frame_t* frame, size_t slot, sv4_t value) {
    if (!region_can_mutate("activation frame write")) return;
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        llg_frame_write_value(entry->alias.slot.frame, entry->alias.slot.slot, value);
    } else if (entry->alias_kind == LLG_FRAME_ALIAS_PACKED) {
        llg_ba(entry->alias.packed, value);
    } else {
        if (entry->kind != LLG_FRAME_PACKED) {
            frame_kind_error(LLG_FRAME_PACKED, entry->kind);
        }
        sv4_copy(&entry->value.packed, &value);
    }
}

double llg_frame_read_real(const llg_frame_t* frame, size_t slot) {
    const llg_frame_slot_t* entry = frame_slot_const(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_read_real(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    if (llg_frame_slot_kind(frame, slot) != LLG_FRAME_REAL) {
        frame_kind_error(LLG_FRAME_REAL, llg_frame_slot_kind(frame, slot));
    }
    return entry->alias_kind == LLG_FRAME_ALIAS_REAL
               ? *entry->alias.real
               : entry->value.real;
}

void* llg_frame_read_opaque(const llg_frame_t* frame, size_t slot) {
    const llg_frame_slot_t* entry = frame_slot_const(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        return llg_frame_read_opaque(entry->alias.slot.frame, entry->alias.slot.slot);
    }
    if (llg_frame_slot_kind(frame, slot) != LLG_FRAME_OPAQUE) {
        frame_kind_error(LLG_FRAME_OPAQUE, llg_frame_slot_kind(frame, slot));
    }
    return entry->value.opaque;
}

void llg_frame_write_real(llg_frame_t* frame, size_t slot, double value) {
    if (!region_can_mutate("activation real frame write")) return;
    llg_frame_slot_t* entry = frame_slot(frame, slot);
    if (entry->alias_kind == LLG_FRAME_ALIAS_SLOT) {
        llg_frame_write_real(entry->alias.slot.frame, entry->alias.slot.slot, value);
    } else if (entry->alias_kind == LLG_FRAME_ALIAS_REAL) {
        *entry->alias.real = value;
    } else {
        if (entry->kind != LLG_FRAME_REAL) {
            frame_kind_error(LLG_FRAME_REAL, entry->kind);
        }
        entry->value.real = value;
    }
}

typedef struct {
    int32_t active;
    int32_t is_real;
    llg_force_part_t* parts;
    sv4_t* masks; // live coverage in target coordinates
    int32_t n_parts;
    uint32_t stream_slice;
    int32_t stream_right_to_left;
    double* real_target;
    llg_force_eval_fn eval;
    llg_force_real_eval_fn real_eval;
    llg_force_read_t* reads;
    int32_t n_reads;
    sv4_t value;
    double real_value;
    int32_t evaluating;
} llg_force_entry_t;
