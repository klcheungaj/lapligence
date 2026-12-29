// The model joins its plain clocked processes (src/sim/execution/domains.rs) to
// their domains with llg_domain_join_*: an `always @(e) s` whose only suspension
// is that event control on signals with edges, whose blocking stores reach only
// storage no other process reads or writes, and which shows another process
// nothing before the end of its turn but prints and nonblocking assignments.
// Members waiting on the same storage with the same edges in the same order form
// one domain, which waits as a single process: its runtime-owned carrier keeps
// the one wait registered, runs each woken member's turn in spawn order (T0-D2)
// and re-arms the list afterwards. A member joins at its event control's first
// arm; from then on its coroutine is resumed there for each turn and suspends at
// the end of its statement without arming (LLG_CO_SUSPEND_AT). Member turns
// change nothing another process reads before the NBA region, so running them
// back to back is one valid Active-region order (4.7 leaves it open). Only
// designs with members reach this code, so every function here is out of line
// (a turn's functions in the warm placement class, the rest LLG_OUTLYING) and
// other processes keep their code and layout. A member the model may skip
// runs its turn only when it can change something ("Skipping idle turns").

// A member of a domain and its name, which never changes, so that a turn reads
// the name it records from one sequential array, not from the member's record.
typedef struct {
    llg_proc_t* proc;
    const char* name;
} llg_domain_member_t;

typedef struct llg_domain {
    // Every domain, newest first (domains_release).
    struct llg_domain* next;
    // The first signal of the list: the key of g.domains.index. At offset 8,
    // where every other address index keeps its key (state.c), so the index
    // functions keep the one specialization the compiler makes of them.
    const sv4_t* key;
    // The other domains whose list starts with `key`.
    struct llg_domain* same_key;
    llg_event_spec_t* specs;
    int32_t n;
    // The members in the order they joined. A turn runs the first `woken`
    // of them; `current` indexes the one running.
    uint32_t count;
    uint32_t capacity;
    uint32_t woken;
    uint32_t current;
    llg_domain_member_t* members;
    llg_proc_t* carrier;
    // The serial of the newest change record when the carrier armed.
    uint64_t armed_at;
    // Beside `members` once a member that may skip joined, else NULL: by
    // member, its skip id while it probes or is subscribed, else
    // LLG_DOMAIN_SKIP_NONE (`skip`), and its skip id for good (`ids`).
    // `skipping` members have an id in `skip`; `parked` members wait for
    // the `retry` turns of the domain left before they probe again.
    uint32_t* skip;
    uint32_t* ids;
    uint32_t skipping;
    uint32_t parked;
    uint32_t retry;
    // The turns of the domain since the first that could skip.
    uint64_t turns;
} llg_domain_t;

// The window of a member that may skip its idle turns ("Skipping idle
// turns"): the domain turn it began at, and the idle turns (probing) or the
// turns that ran (subscribed) since.
typedef struct llg_domain_skip {
    uint64_t start;
    uint32_t count;
} llg_domain_skip_t;

typedef struct {
    llg_co_frame_t co;
    llg_domain_t* domain;
} llg_domain_frame_t;
LLG_CO_ROOT_FRAME_OK(llg_domain_frame_t);

static LLG_NOINLINE llg_co_status_t domain_turn(llg_co_frame_t* co, llg_co_chain_t* ch);
static const llg_co_desc_t domain_desc = {
    domain_turn, "clock domain", sizeof(llg_domain_frame_t), NULL, 0, 0};

static void report_zero_delay_loop(void); // scheduler.c
static void domain_skip_grow(llg_domain_t* d, uint32_t capacity);
static void domain_skip_join(llg_domain_t* d, const llg_proc_t* self, uint32_t index);
static void domain_skip_subscribe(uint32_t id, uint32_t delta);

LLG_CO_INLINE llg_domain_t* domain_of(llg_proc_t* carrier) {
    return ((llg_domain_frame_t*)LLG_CO_ROOT(&carrier->chain))->domain;
}

static LLG_COLD LLG_OUTLYING void domain_misuse(const llg_proc_t* p, const char* what) {
    llg_msg(LLG_MSG_INTERNAL, NULL, "clock domain member `%s` %s",
            p && p->name ? p->name : "<unnamed>", what);
    abort();
}

// Whether a member arms the list of `d`: `specs`, or with `sigs` a list of
// any changes (llg_arm_any).
LLG_CO_INLINE int32_t domain_list_is(const llg_domain_t* d, const llg_event_spec_t* specs,
                                     sv4_t* const* sigs, int32_t n) {
    if (d->n != n) return 0;
    for (int32_t i = 0; i < n; i++) {
        const sv4_t* sig = specs ? specs[i].sig : sigs[i];
        int32_t kind = specs ? specs[i].kind : LLG_EV_ANY;
        if (d->specs[i].sig != sig || d->specs[i].kind != kind) return 0;
    }
    return 1;
}

LLG_CO_INLINE llg_domain_t* domain_find(const llg_event_spec_t* specs, sv4_t* const* sigs,
                                        int32_t n) {
    const sv4_t* key = specs ? specs[0].sig : sigs[0];
    llg_domain_t* d = (llg_domain_t*)address_index_find(&g.domains.index, key,
                                                       offsetof(llg_domain_t, key));
    while (d && !domain_list_is(d, specs, sigs, n)) d = d->same_key;
    return d;
}

LLG_CO_INLINE void domain_subscriptions_set(llg_domain_t* d, llg_wait_t* wait) {
    llg_wait_t* w = &d->carrier->wait;
    for (size_t i = 0; i < w->n_subscriptions; i++) w->subscriptions[i].wait = wait;
}

// The carrier's snapshots take the values its list has now, as an arm does.
LLG_CO_INLINE void domain_snapshot(llg_domain_t* d) {
    llg_wait_t* w = &d->carrier->wait;
    if (w->kind == W_EVENTS_INLINE) {
        wait_inline_copy(w, w->payload.single.specs[0].sig);
        return;
    }
    llg_wait_expression_payload_t* payload = &w->payload.expression;
    for (int32_t i = 0; i < payload->n; i++) sv4_copy(&payload->last[i], payload->specs[i].sig);
}

// The carrier waits on its list again.
static LLG_WARM LLG_NOINLINE void domain_arm_carrier(llg_domain_t* d) {
    llg_proc_t* carrier = d->carrier;
#ifdef LLG_CO_DEBUG
    // No record that opened before the arm is left to be checked, so the
    // serial rule never keeps the carrier from a change it would see.
    if (g.change_count) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "clock domain armed with change records open");
        abort();
    }
#endif
    domain_snapshot(d);
    carrier->domain_state = LLG_DOMAIN_ARMED;
    d->armed_at = g.change_serial;
    domain_subscriptions_set(d, &carrier->wait);
    process_status_set(carrier, LLG_PROCESS_WAITING);
}

static LLG_COLD LLG_OUTLYING llg_domain_t* domain_create(const llg_event_spec_t* specs,
                                                         sv4_t* const* sigs, int32_t n) {
    llg_domain_t* d = (llg_domain_t*)llg_checked_calloc(1, sizeof(*d), "clock domain");
    d->specs = (llg_event_spec_t*)llg_checked_malloc((size_t)n, sizeof(*d->specs),
                                                     "clock domain event list");
    for (int32_t i = 0; i < n; i++)
        d->specs[i] = specs ? specs[i] : (llg_event_spec_t){sigs[i], LLG_EV_ANY};
    d->n = n;
    d->key = d->specs[0].sig;
    llg_domain_t* first = (llg_domain_t*)address_index_find(&g.domains.index, d->key,
                                                           offsetof(llg_domain_t, key));
    if (first) {
        d->same_key = first->same_key;
        first->same_key = d;
    } else {
        address_index_insert(&g.domains.index, d, offsetof(llg_domain_t, key));
    }
    d->next = g.domains.all;
    g.domains.all = d;

    llg_proc_t* carrier = (llg_proc_t*)llg_checked_calloc(
        1, sizeof(*carrier) + sizeof(llg_domain_frame_t), "clock domain carrier");
#ifdef LLG_CO_DEBUG
    memset(LLG_CO_ROOT(&carrier->chain), LLG_CO_POISON_BYTE, sizeof(llg_domain_frame_t));
#endif
    carrier->name = "clock domain";
    llg_co_start(&carrier->chain, &domain_desc, carrier);
    ((llg_domain_frame_t*)LLG_CO_ROOT(&carrier->chain))->domain = d;
    carrier->registry_slot = -1;
    carrier->budget_time = g.now;
    carrier->region = LLG_REGION_ACTIVE;
    d->carrier = carrier;

    // The wait an arm of the list registers (llg_arm_any_events).
    llg_wait_t* w = &carrier->wait;
    w->resume_region = LLG_REGION_ACTIVE;
    if (n == 1 && wait_inline_fits(d->specs[0].sig)) {
        w->kind = W_EVENTS_INLINE;
        w->payload.single.specs[0] = d->specs[0];
    } else {
        w->kind = W_EVENTS;
        llg_wait_expression_payload_t* payload = &w->payload.expression;
        payload->n = n;
        payload->specs = (llg_event_spec_t*)llg_checked_malloc(
            (size_t)n, sizeof(llg_event_spec_t), "edge wait specifications");
        payload->last = (sv4_t*)llg_checked_calloc((size_t)n, sizeof(sv4_t), "edge wait snapshots");
        memcpy(payload->specs, d->specs, (size_t)n * sizeof(*d->specs));
    }
    // Registered by the path every wait takes, in the carrier's name: a
    // second caller of the subscription code would take that code out of
    // line in register_wait. The one scan of g.waiters
    // (wake_assertion_waiter) looks only for assertion waits.
    llg_proc_t* member = g.current;
    g.current = carrier;
    register_wait();
    g.current = member;
    comb_subscriptions_gather(w->subscriptions, w->n_subscriptions);
    domain_arm_carrier(d);
    return d;
}

// Member `self` joins the domain of its list, once, at the first arm of its
// event control, outside every domain's turn.
static LLG_COLD LLG_OUTLYING llg_co_arm_t domain_join(llg_proc_t* self,
                                                      const llg_event_spec_t* specs,
                                                      sv4_t* const* sigs, int32_t n) {
    if (g.domains.running || self->domain_member)
        domain_misuse(self, "arms its event control in a domain's turn");
    if (n < 1 || self->has_wait_resume_region || self->deadlock_counted || self->suspended ||
        region_is_reactive(self->region))
        domain_misuse(self, "arms an event control no domain can hold");
    llg_domain_t* d = domain_find(specs, sigs, n);
    if (!d) d = domain_create(specs, sigs, n);
    else if (d->carrier->domain_state != LLG_DOMAIN_ARMED)
        domain_misuse(self, "joins its domain after the domain woke");
    if (d->count == d->capacity) {
        if (d->capacity > UINT32_MAX / 2u) llg_fatal_allocation("clock domain members", d->capacity, 2);
        uint32_t capacity = d->capacity ? d->capacity * 2u : 8u;
        llg_domain_member_t* members = (llg_domain_member_t*)llg_checked_malloc(
            capacity, sizeof(*members), "clock domain members");
        if (d->count) memcpy(members, d->members, d->count * sizeof(*members));
        free(d->members);
        d->members = members;
        if (d->skip) domain_skip_grow(d, capacity);
        d->capacity = capacity;
    }
    uint32_t index = d->count;
    d->members[d->count++] = (llg_domain_member_t){self, self->name};
    if (d->skip || g.domain_skips.reads_owner == self) domain_skip_join(d, self, index);
    self->domain_member = 1;
    process_status_set(self, LLG_PROCESS_WAITING);
    return LLG_CO_ARM_SUSPEND;
}

// The entry checks of the ordinary arms (llg_arm_any, llg_arm_any_events).
LLG_CO_INLINE int32_t domain_join_allowed(llg_proc_t* self, int32_t n, const char* what) {
    llg_runtime_service_enter(self, what);
    return self && n >= 0 && region_can_mutate("wait scheduling");
}

LLG_OUTLYING llg_co_arm_t llg_domain_join_edge(llg_proc_t* self, sv4_t* sig, int32_t posedge) {
    if (!domain_join_allowed(self, 1, "edge wait")) return LLG_CO_ARM_READY;
    llg_event_spec_t spec = {sig, posedge ? LLG_EV_POSEDGE : LLG_EV_NEGEDGE};
    return domain_join(self, &spec, NULL, 1);
}

LLG_OUTLYING llg_co_arm_t llg_domain_join_any(llg_proc_t* self, sv4_t** sigs, int32_t n) {
    if (!domain_join_allowed(self, n, "signal wait")) return LLG_CO_ARM_READY;
    return domain_join(self, NULL, sigs, n);
}

LLG_OUTLYING llg_co_arm_t llg_domain_join_any_events(llg_proc_t* self,
                                                     const llg_event_spec_t* specs, int32_t n) {
    if (!domain_join_allowed(self, n, "edge wait")) return LLG_CO_ARM_READY;
    return domain_join(self, specs, NULL, n);
}

// A publication that changed what an armed domain waits on. `serial` is that
// of the change record being checked, UINT64_MAX outside a record
// (wake_proc_at).
static LLG_WARM LLG_NOINLINE void domain_wake(llg_proc_t* carrier, uint64_t serial) {
    llg_domain_t* d = domain_of(carrier);
    if (carrier->domain_state != LLG_DOMAIN_ARMED || d->armed_at >= serial) return;
    carrier->domain_state = LLG_DOMAIN_WOKEN;
    domain_subscriptions_set(d, NULL);
    d->woken = d->count;
    process_status_set(carrier, LLG_PROCESS_RUNNING);
    enqueue_region(carrier, LLG_REGION_ACTIVE);
}

// No skip id: the member runs every turn.
#define LLG_DOMAIN_SKIP_NONE UINT32_MAX

// Member `index` ended: it leaves the domain.
LLG_CO_INLINE void domain_leave(llg_domain_t* d, uint32_t index) {
    llg_proc_t* p = d->members[index].proc;
    size_t after = (size_t)(d->count - index - 1u);
    memmove(&d->members[index], &d->members[index + 1], after * sizeof(*d->members));
    if (d->skip) {
        uint32_t id = d->skip[index];
        if (id != LLG_DOMAIN_SKIP_NONE) {
            if (g.domain_skips.skip_state[id] & LLG_DOMAIN_SKIP_SUBSCRIBED)
                domain_skip_subscribe(id, UINT32_MAX);
            d->skipping--;
        } else if (d->ids[index] != LLG_DOMAIN_SKIP_NONE) {
            d->parked--;
        }
        memmove(&d->skip[index], &d->skip[index + 1], after * sizeof(*d->skip));
        memmove(&d->ids[index], &d->ids[index + 1], after * sizeof(*d->ids));
    }
    d->count--;
    if (index < d->woken) d->woken--;
    p->domain_member = 0;
}

// Members of a turn are a fixed list, so the line a member's turn reads first
// is known before it: the line its resume pointer shares with its root
// frame's header (llg_co.h). A member's turn requests the first
// LLG_DOMAIN_PREFETCH_FRAME_LINES lines of the root frame of the member
// LLG_DOMAIN_PREFETCH_DISTANCE places ahead. A hint changes nothing a turn
// does; a member that leaves or ends only makes a hint useless. A second frame
// line and hints at the body's code cost more than they saved where the lines
// stay cached (docs/sim_performance_tradeoffs.md, Clock domains).
enum {
    LLG_DOMAIN_PREFETCH_DISTANCE = 2u,
    LLG_DOMAIN_PREFETCH_FRAME_LINES = 1u,
    LLG_DOMAIN_PREFETCH_LINE_BYTES = 64u,
};

LLG_CO_INLINE void domain_prefetch(llg_proc_t* p) {
    // An address, not a pointer: a small frame ends before its second line.
    uintptr_t root = (uintptr_t)LLG_CO_ROOT(&p->chain);
    for (uint32_t i = 0; i < LLG_DOMAIN_PREFETCH_FRAME_LINES; i++)
        LLG_PREFETCH(root + (uintptr_t)i * LLG_DOMAIN_PREFETCH_LINE_BYTES);
}

// The turn of member `index`, as run_region_queue runs one, which has taken
// the carrier's pass of the zero-delay limit, made the carrier current and
// opened the deferral of the turn. A member's turn leaves both as that loop
// leaves a turn's. A member stays in the Active region and its status stays
// waiting from its join on: only a process handle reads the status, and a
// member gives none away (process control keeps a process out of every
// domain). Returns whether the member is still at `index`; one that ended
// has left the domain.
LLG_CO_INLINE int32_t domain_member_turn(llg_domain_t* d, uint32_t index) {
    llg_proc_t* p = d->members[index].proc;
#ifdef LLG_CO_DEBUG
    if (p->queued || p->deferred_flush || p->vpi_enter || p->suspended ||
        p->wait.kind != W_NONE || p->status != LLG_PROCESS_WAITING)
        domain_misuse(p, "is woken in a state its domain cannot run");
    const llg_proc_t* active_tail = g.process_queues[LLG_REGION_ACTIVE].tail;
    uint32_t comb_pending = g.comb.pending_count;
#endif
#ifdef LLG_DOMAIN_SKIP_REPORT
    g.domain_skips.member_turns++;
    if (!d->ids || d->ids[index] == LLG_DOMAIN_SKIP_NONE) g.domain_skips.untracked_turns++;
    else if (d->skip[index] == LLG_DOMAIN_SKIP_NONE) g.domain_skips.parked_turns++;
#endif
    g.current = p;
    g.process_turn_active = 1;
    change_defer_active = 1;
    llg_co_status_t status = llg_co_run(&p->chain);
    change_defer_active = 0;
    g.process_turn_active = 0;
    g.current = NULL;
    change_check();
#ifdef LLG_CO_DEBUG
    // Rule 5 of the qualification: nothing a member does wakes a process.
    if (g.process_queues[LLG_REGION_ACTIVE].tail != active_tail ||
        g.comb.pending_count != comb_pending)
        domain_misuse(p, "woke a process in its domain's turn");
#endif
    if (LLG_CO_UNLIKELY(g.deferred_stop || g.suspended))
        domain_misuse(p, "stopped the simulation in its domain's turn");
    if (LLG_CO_LIKELY(status == LLG_CO_PENDING)) {
#ifdef LLG_CO_DEBUG
        if (p->wait.kind != W_NONE || p->status != LLG_PROCESS_WAITING)
            domain_misuse(p, "suspended outside its event control");
#endif
        return 1;
    }
    if (status == LLG_CO_CALLED) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "coroutine anchor escaped llg_co_run");
        abort();
    }
    // An ended member is retired as the scheduler retires a process.
    domain_leave(d, index);
    if (status == LLG_CO_DONE || p->chain.exiting == LLG_EXIT_COMPLETE) {
        proc_complete(p);
        proc_retire_completed(p);
    }
    return 0;
}

// The turn of the carrier: the turn of each woken member, in order.
LLG_CO_INLINE void domain_run(llg_domain_t* d) {
    g.domains.running = d;
    d->current = 0;
    for (uint32_t k = 1; k < LLG_DOMAIN_PREFETCH_DISTANCE && k < d->woken; k++)
        domain_prefetch(d->members[k].proc);
    while (d->current < d->woken && !g.finish) {
        const char* name = d->members[d->current].name;
        if (d->current + LLG_DOMAIN_PREFETCH_DISTANCE < d->woken)
            domain_prefetch(d->members[d->current + LLG_DOMAIN_PREFETCH_DISTANCE].proc);
        // The carrier's pass of the zero-delay limit counts for the first.
        if (d->current && !consume_limit(&g.region_passes, g.zero_loop_limit)) {
            report_zero_delay_loop();
            break;
        }
        g.last_process_name = name;
        if (domain_member_turn(d, d->current)) d->current++;
    }
    g.domains.running = NULL;
    // A domain left without members sleeps for good.
    if (d->count) domain_arm_carrier(d);
}

// ── Skipping idle turns ─────────────────────────────────────────────────────
//
// A member the model may skip (simulator.skip_idle, execution/domain_skip.rs)
// names what its turn reads and writes before it joins
// (llg_domain_skip_reads, in tables the model sized for all of them at start
// with llg_domain_skip_reserve): packed and real storage only, which every write
// of the runtime either publishes through the storage's row or stores under
// the plain-store rule of combinational.c, whose stores mark the readers of
// the storage's fanout. Every member joins before any write of the run
// (T0-D2), so the first turn of any domain gives each storage named a
// domain reader entry on its combinational fanout, or on a fanout of its own
// where no combinational member reads it (domain_skip_build). A change of
// the storage sets the reader's `run` flag while one reader of the fanout is
// subscribed (the fanout's LLG_COMB_DOMAIN_READERS), as it marks the
// combinational readers; the readers and the count of subscribed ones stand
// beside the fanout, which keeps its size. A fanout of its own has a
// subscription on the storage's row only while one of its readers is
// subscribed, standing at the tail of the row as theirs does
// (domain_fanout_link): a storage only unsubscribed members read keeps no
// row, and its stores stay the plain stores they are without members that
// may skip.
//
// A subscribed member whose flag is clear skips its turn: nothing it reads
// or writes changed since its last turn began, and that turn was idle (it
// held no nonblocking shadow and queued no update: g.nba_sequence stayed),
// so the turn would compute what the last one did and change nothing; its
// blocking stores reach only storage it reads, whose change sets the flag.
// The model leaves out every member with an input outside its storage (time,
// sampled values, random streams), an effect (prints, assertions, coverage),
// a target another process writes or storage with a writer that does not
// mark. A skipped turn changes nothing, so it changes no order; it still
// takes its pass of the zero-delay limit and its process name. A run with a
// process step limit (LLG_PROCESS_STEP_LIMIT) counts every turn, so then no
// turn is skipped. With LLG_CO_DEBUG a turn that would be skipped runs, and
// must change nothing (the oracle).
//
// A domain none of whose members probes or is subscribed takes the turn of a
// domain without such members (domain_run, from domain_turn), so that a
// domain of busy members keeps the code and layout of that turn.
//
// Subscription adapts to the member, so that a busy member costs no marks:
// one starts unsubscribed and counts its idle turns for LLG_DOMAIN_SKIP_PROBE
// turns of its domain; when at least one in LLG_DOMAIN_SKIP_MIN_PARTS was
// idle it subscribes (its next turn runs), else it parks. A subscribed member
// counts the turns it runs, and when one ends a window in which it skipped
// fewer than that share of the turns, it parks too; a skipped turn touches
// only the member's state byte (skip_state, which marks set), so a run of
// skipped members costs a load each (domain_skip_run). A parked member runs
// every turn like any member and costs no mark; the parked members of a
// domain probe again at most LLG_DOMAIN_SKIP_RETRY turns of the domain after
// it parked the first of them, so a member busy for a while skips again soon
// after it falls idle, and one busy for good keeps the probe's bookkeeping
// on about one turn in LLG_DOMAIN_SKIP_RETRY / LLG_DOMAIN_SKIP_PROBE (32 with
// the defaults). A test build may set the tunables (-D), for example a probe
// of four turns and a retry after eight, so that a short run subscribes,
// skips and parks, and with LLG_DOMAIN_SKIP_REPORT prints at the end how
// many turns it skipped and how many member turns ran.
#ifndef LLG_DOMAIN_SKIP_PROBE
#define LLG_DOMAIN_SKIP_PROBE 32u
#endif
#ifndef LLG_DOMAIN_SKIP_MIN_PARTS
#define LLG_DOMAIN_SKIP_MIN_PARTS 4u
#endif
#ifndef LLG_DOMAIN_SKIP_RETRY
#define LLG_DOMAIN_SKIP_RETRY 1024u
#endif

// A subscribed member's first turn runs, so a window needs a second.
_Static_assert(LLG_DOMAIN_SKIP_PROBE >= 2u && LLG_DOMAIN_SKIP_PROBE <= UINT16_MAX,
               "a window of 2 to 65535 turns");
_Static_assert(LLG_DOMAIN_SKIP_MIN_PARTS >= 1u && LLG_DOMAIN_SKIP_MIN_PARTS <= UINT16_MAX,
               "a share of a window");
_Static_assert(LLG_DOMAIN_SKIP_RETRY >= 1u && LLG_DOMAIN_SKIP_RETRY <= UINT32_MAX,
               "a retry interval");


// One storage of a member's read set until the build.
typedef struct llg_domain_entry {
    const void* key;
    uint32_t id;
    uint32_t lsb;
    uint32_t width;
    // Its place in the order the members named it.
    uint32_t at;
} llg_domain_entry_t;

// Room for `capacity` members that may skip.
static LLG_COLD LLG_OUTLYING void domain_skips_reserve(uint32_t capacity) {
    llg_domain_skips_t* skips = &g.domain_skips;
    llg_domain_skip_t* windows =
        (llg_domain_skip_t*)llg_checked_malloc(capacity, sizeof(*windows), "clock domain skips");
    uint8_t* state = (uint8_t*)llg_checked_malloc(capacity, sizeof(*state), "clock domain skips");
    if (skips->n_skips) {
        memcpy(windows, skips->windows, skips->n_skips * sizeof(*windows));
        memcpy(state, skips->skip_state, skips->n_skips * sizeof(*state));
    }
    free(skips->windows);
    free(skips->skip_state);
    skips->windows = windows;
    skips->skip_state = state;
    skips->skip_capacity = capacity;
}

// Room for `capacity` read set entries until the build.
static LLG_COLD LLG_OUTLYING void domain_entries_reserve(size_t capacity) {
    llg_domain_skips_t* skips = &g.domain_skips;
    llg_domain_entry_t* entries = (llg_domain_entry_t*)llg_checked_malloc(
        capacity, sizeof(*entries), "clock domain read sets");
    if (skips->n_entries)
        memcpy(entries, skips->entries, skips->n_entries * sizeof(*entries));
    free(skips->entries);
    skips->entries = entries;
    skips->entry_capacity = capacity;
}

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_domain_skip_reserve(uint32_t members,
                                                                uint32_t entries) {
    llg_domain_skips_t* skips = &g.domain_skips;
    if (skips->n_skips || skips->built) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "clock domain read sets reserved after the first");
        abort();
    }
    if (members > skips->skip_capacity) domain_skips_reserve(members);
    if (entries > skips->entry_capacity) domain_entries_reserve(entries);
}

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_domain_skip_reads(llg_proc_t* self,
                                                              const llg_wait_dependency_t* deps,
                                                              int32_t n) {
    llg_domain_skips_t* skips = &g.domain_skips;
    if (!self || n < 0 || (n && !deps)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid clock domain read set");
        abort();
    }
    // A member that joins after the readers were built runs every turn.
    if (skips->built) return;
    for (int32_t i = 0; i < n; i++) {
        const llg_wait_dependency_t* dependency = &deps[i];
        if ((dependency->sig == NULL) == (dependency->real == NULL) ||
            (dependency->value && dependency->value != dependency->sig)) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "clock domain read set names no plain storage");
            abort();
        }
    }
    // The model reserves room for every read set (llg_domain_skip_reserve);
    // more grows the tables.
    if (skips->n_skips == skips->skip_capacity) {
        if (skips->skip_capacity > UINT32_MAX / 4u)
            llg_fatal_allocation("clock domain skips", skips->skip_capacity, 2);
        domain_skips_reserve(skips->skip_capacity ? skips->skip_capacity * 2u : 64u);
    }
    uint32_t id = skips->n_skips++;
    // It probes from its first turn (domain_skip_join sets the window).
    skips->windows[id] = (llg_domain_skip_t){0u, 0u};
    skips->skip_state[id] = LLG_DOMAIN_SKIP_RUN;
    // Entries are numbered in 32 bits (llg_domain_entry_t.at).
    if ((size_t)n > UINT32_MAX - 1u - skips->n_entries)
        llg_fatal_allocation("clock domain read sets", skips->n_entries, (size_t)n);
    if (skips->n_entries + (size_t)n > skips->entry_capacity) {
        size_t capacity = skips->entry_capacity ? skips->entry_capacity : 1024u;
        while (capacity < skips->n_entries + (size_t)n) {
            if (capacity > SIZE_MAX / 2u / sizeof(llg_domain_entry_t))
                llg_fatal_allocation("clock domain read sets", capacity, 2);
            capacity *= 2u;
        }
        domain_entries_reserve(capacity);
    }
    for (int32_t i = 0; i < n; i++) {
        const llg_wait_dependency_t* dependency = &deps[i];
        const void* key = dependency->sig ? (const void*)dependency->sig
                                          : (const void*)dependency->real;
        uint32_t width = dependency->sig ? dependency->width : 0u;
        if (width && (dependency->lsb >= llg_sv4_width(*dependency->sig) ||
                      width > llg_sv4_width(*dependency->sig) - dependency->lsb)) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "invalid packed-prefix clock domain read");
            abort();
        }
        size_t at = skips->n_entries++;
        skips->entries[at] =
            (llg_domain_entry_t){key, id, width ? dependency->lsb : 0u, width, (uint32_t)at};
    }
    skips->reads_owner = self;
}

// The fanout of the combinational members that read `key` (comb_build_fanouts),
// whose subscription stands behind every other on its row, or NULL.
static llg_comb_fanout_t* domain_comb_fanout(const void* key) {
    llg_wait_source_t* row = wait_source_find(key);
    llg_comb_fanout_t* fanout = NULL;
    for (llg_wait_subscription_t* node = row ? row->head : NULL; node; node = node->next)
        if (node->wait == &g.comb.sentinel) fanout = (llg_comb_fanout_t*)(void*)node;
    return fanout;
}

// By storage, then by member and bits: no two distinct entries tie.
static int32_t domain_entry_compare(const void* left, const void* right) {
    const llg_domain_entry_t* first = (const llg_domain_entry_t*)left;
    const llg_domain_entry_t* second = (const llg_domain_entry_t*)right;
    uintptr_t first_key = (uintptr_t)first->key, second_key = (uintptr_t)second->key;
    if (first_key != second_key) return first_key < second_key ? -1 : 1;
    if (first->id != second->id) return first->id < second->id ? -1 : 1;
    if (first->lsb != second->lsb) return first->lsb < second->lsb ? -1 : 1;
    if (first->width != second->width) return first->width < second->width ? -1 : 1;
    return first->at < second->at ? -1 : first->at > second->at;
}

static LLG_COLD LLG_OUTLYING void domain_skip_grow(llg_domain_t* d, uint32_t capacity) {
    uint32_t* skip = (uint32_t*)llg_checked_malloc(capacity, sizeof(*skip), "clock domain skips");
    uint32_t* ids = (uint32_t*)llg_checked_malloc(capacity, sizeof(*ids), "clock domain skips");
    for (uint32_t i = 0; i < capacity; i++) skip[i] = ids[i] = LLG_DOMAIN_SKIP_NONE;
    if (d->skip) {
        memcpy(skip, d->skip, d->count * sizeof(*skip));
        memcpy(ids, d->ids, d->count * sizeof(*ids));
    }
    free(d->skip);
    free(d->ids);
    d->skip = skip;
    d->ids = ids;
}

// Member `self` joined `d` at `index`: it probes from its first turn if it
// named its read set.
static LLG_COLD LLG_OUTLYING void domain_skip_join(llg_domain_t* d, const llg_proc_t* self,
                                                   uint32_t index) {
    llg_domain_skips_t* skips = &g.domain_skips;
    if (!d->skip) domain_skip_grow(d, d->capacity);
    if (skips->reads_owner != self) return;
    skips->reads_owner = NULL;
    uint32_t id = skips->n_skips - 1u;
    d->skip[index] = d->ids[index] = id;
    skips->windows[id].start = d->turns + 1u;
    d->skipping++;
}

// Whether entry `at` of the sorted `entries`, of the storage whose entries
// begin at `first`, is a reader: a member that names the same bits of one
// storage twice reads them once.
LLG_CO_INLINE int32_t domain_entry_reads(const llg_domain_entry_t* entries, size_t first,
                                         size_t at) {
    const llg_domain_entry_t* entry = &entries[at];
    const llg_domain_entry_t* last = &entries[at - (at > first)];
    return at == first || last->id != entry->id || last->lsb != entry->lsb ||
           last->width != entry->width;
}

// Give every storage a member read set names its domain readers, at the
// first turn of any domain: every member has joined.
static LLG_COLD LLG_OUTLYING void domain_skip_build(void) {
    llg_domain_skips_t* skips = &g.domain_skips;
    llg_comb_t* comb = &g.comb;
    skips->built = 1;
    size_t n = skips->n_entries;
    llg_domain_entry_t* entries = skips->entries;
    skips->member_fanouts = (uint32_t*)llg_checked_calloc(
        n ? n : 1u, sizeof(*skips->member_fanouts), "clock domain read sets");
    skips->fanout_first = (uint32_t*)llg_checked_calloc(
        (size_t)skips->n_skips + 1u, sizeof(*skips->fanout_first), "clock domain read sets");
    // Entries were named member by member, in id order.
    for (size_t i = 0; i < n; i++) skips->fanout_first[entries[i].id + 1u] = (uint32_t)i + 1u;
    for (uint32_t id = 1; id <= skips->n_skips; id++)
        if (skips->fanout_first[id] < skips->fanout_first[id - 1u])
            skips->fanout_first[id] = skips->fanout_first[id - 1u];
    llg_sort(entries, n, sizeof(*entries), domain_entry_compare);
    // Storage no combinational member reads gets a fanout of its own.
    size_t own = 0;
    for (size_t i = 0; i < n; i++) {
        if (i && entries[i].key == entries[i - 1u].key) continue;
        if (!domain_comb_fanout(entries[i].key)) own++;
    }
    if (own > UINT32_MAX - 1u - (size_t)comb->n_fanouts)
        llg_fatal_allocation("clock domain fanouts", own, 1);
    skips->fanouts = (llg_comb_fanout_t*)llg_checked_calloc(
        own ? own : 1u, sizeof(*skips->fanouts), "clock domain fanouts");
    skips->fanout_keys = (const void**)llg_checked_calloc(
        own ? own : 1u, sizeof(*skips->fanout_keys), "clock domain fanouts");
    skips->n_comb_fanouts = comb->n_fanouts;
    size_t n_all = (size_t)comb->n_fanouts + own;
    skips->reader_first = (uint32_t*)llg_checked_calloc(
        n_all + 1u, sizeof(*skips->reader_first), "clock domain fanouts");
    skips->fanout_active = (uint32_t*)llg_checked_calloc(
        n_all ? n_all : 1u, sizeof(*skips->fanout_active), "clock domain fanouts");
    comb->sentinel.kind = W_COMB;
    // Each storage's fanout and the count of its readers, then their places.
    for (size_t first = 0, end; first < n; first = end) {
        const void* key = entries[first].key;
        llg_comb_fanout_t* fanout = domain_comb_fanout(key);
        uint32_t at;
        if (fanout) {
            at = (uint32_t)(fanout - comb->fanouts);
        } else {
            // Linked once a reader subscribes (domain_skip_subscribe).
            skips->fanout_keys[skips->n_fanouts] = key;
            skips->fanouts[skips->n_fanouts].node.wait = &comb->sentinel;
            at = skips->n_comb_fanouts + skips->n_fanouts++;
        }
        uint32_t count = 0;
        for (end = first; end < n && entries[end].key == key; end++) {
            const llg_domain_entry_t* entry = &entries[end];
            // A member that names one storage twice subscribes to it once.
            int32_t again = end > first && entries[end - 1u].id == entry->id;
            skips->member_fanouts[entry->at] = again ? LLG_DOMAIN_SKIP_NONE : at;
            count += domain_entry_reads(entries, first, end);
        }
        skips->reader_first[at + 1u] = count;
    }
    for (size_t i = 0; i < n_all; i++) skips->reader_first[i + 1u] += skips->reader_first[i];
    skips->readers = (llg_comb_reader_t*)llg_checked_calloc(
        n_all && skips->reader_first[n_all] ? skips->reader_first[n_all] : 1u,
        sizeof(*skips->readers), "clock domain readers");
    for (size_t first = 0, end; first < n; first = end) {
        // The first entry of a storage names its fanout.
        uint32_t k = skips->reader_first[skips->member_fanouts[entries[first].at]];
        for (end = first; end < n && entries[end].key == entries[first].key; end++) {
            const llg_domain_entry_t* entry = &entries[end];
            if (domain_entry_reads(entries, first, end))
                // A clock domain member is marked to run, never queued: no rank.
                skips->readers[k++] = (llg_comb_reader_t){entry->id, 0u, entry->lsb, entry->width};
        }
    }
#ifdef LLG_DOMAIN_SKIP_REPORT
    fprintf(stderr, "clock domain read sets: %zu entries, %u members, %u fanouts of their own\n",
            n, skips->n_skips, skips->n_fanouts);
#endif
    free(skips->entries);
    skips->entries = NULL;
    skips->n_entries = skips->entry_capacity = 0;
}

// The subscription of the fanout of its own at `own` in `fanouts`, which a
// reader takes, on the row of its storage: behind every other subscriber, as
// a combinational member's (comb_build_fanouts); the row's `comb` flag
// orders the marks of members, which readers of a domain do not need. A
// write of the storage looks its row up, or (a nonblocking shadow) sees a
// row created since it found none (nba_shadow_row), so every later change
// marks.
static void domain_fanout_link(uint32_t own) {
    llg_comb_fanout_t* fanout = &g.domain_skips.fanouts[own];
    llg_wait_source_t* row = wait_source_get(g.domain_skips.fanout_keys[own]);
    llg_wait_subscription_t** tail = &row->head;
    while (*tail) tail = &(*tail)->next;
    fanout->node.source = row;
    wait_subscription_insert(&fanout->node, tail);
}

// Member `id` takes (`delta` 1) or leaves (`delta` UINT32_MAX) the fanouts
// of what it reads. A fanout of its own is linked when its first reader
// subscribes and unlinked when its last one leaves, which frees a row
// nothing else holds.
static void domain_skip_subscribe(uint32_t id, uint32_t delta) {
    llg_domain_skips_t* skips = &g.domain_skips;
    for (uint32_t k = skips->fanout_first[id]; k < skips->fanout_first[id + 1u]; k++) {
        uint32_t at = skips->member_fanouts[k];
        if (at == LLG_DOMAIN_SKIP_NONE) continue;
        uint32_t active = skips->fanout_active[at] += delta;
        if (active != (delta == 1u ? 1u : 0u)) continue;
        uint32_t comb = skips->n_comb_fanouts;
        llg_comb_fanout_t* fanout =
            at < comb ? &g.comb.fanouts[at] : &skips->fanouts[at - comb];
        if (delta == 1u) {
            fanout->count |= LLG_COMB_DOMAIN_READERS;
            if (at >= comb) domain_fanout_link(at - comb);
        } else {
            fanout->count &= LLG_COMB_READERS;
            if (at >= comb) wait_subscription_unlink(&fanout->node);
        }
    }
    if (delta == 1u) skips->skip_state[id] |= LLG_DOMAIN_SKIP_SUBSCRIBED;
    else skips->skip_state[id] = (uint8_t)(skips->skip_state[id] & ~LLG_DOMAIN_SKIP_SUBSCRIBED);
}

// The member at `index` of `d` runs every turn until its domain's retry.
static void domain_skip_park(llg_domain_t* d, uint32_t index) {
    d->skip[index] = LLG_DOMAIN_SKIP_NONE;
    d->skipping--;
    if (!d->parked++) d->retry = LLG_DOMAIN_SKIP_RETRY;
}

// Member `id`, at `index` of `d`, ran the last turn of a window: it
// subscribes, stays subscribed or parks.
static LLG_WARM LLG_NOINLINE void domain_skip_window(llg_domain_t* d, uint32_t index,
                                                     uint32_t id) {
    llg_domain_skip_t* w = &g.domain_skips.windows[id];
    uint64_t span = d->turns - w->start + 1u;
    int32_t subscribed = (g.domain_skips.skip_state[id] & LLG_DOMAIN_SKIP_SUBSCRIBED) != 0;
    // A probing member counts its idle turns, a subscribed one those that ran.
    uint64_t hits = subscribed ? span - w->count : w->count;
    int32_t enough = hits * LLG_DOMAIN_SKIP_MIN_PARTS >= span;
    w->start = d->turns + 1u;
    w->count = 0;
    if (subscribed) {
        if (enough) return;
        domain_skip_subscribe(id, UINT32_MAX);
        domain_skip_park(d, index);
    } else if (enough) {
        // What it reads may have changed while it was unsubscribed.
        g.domain_skips.skip_state[id] |= LLG_DOMAIN_SKIP_RUN;
        domain_skip_subscribe(id, 1u);
    } else {
        domain_skip_park(d, index);
    }
}

// The parked members of `d` probe again.
static LLG_COLD LLG_OUTLYING void domain_skip_retry(llg_domain_t* d) {
    for (uint32_t i = 0; i < d->count; i++) {
        uint32_t id = d->ids[i];
        if (id == LLG_DOMAIN_SKIP_NONE || d->skip[i] != LLG_DOMAIN_SKIP_NONE) continue;
        d->skip[i] = id;
        g.domain_skips.skip_state[id] = LLG_DOMAIN_SKIP_RUN;
        g.domain_skips.windows[id] = (llg_domain_skip_t){d->turns + 1u, 0u};
        d->skipping++;
    }
    d->parked = 0;
}

#ifdef LLG_CO_DEBUG
// The oracle: the turn member `index` skips runs, and must change nothing.
static void domain_skip_oracle(llg_domain_t* d, uint32_t index, uint32_t id) {
    llg_proc_t* p = d->members[index].proc;
    uint64_t sequence = g.nba_sequence;
    if (!domain_member_turn(d, index) || g.nba_sequence != sequence ||
        (g.domain_skips.skip_state[id] & LLG_DOMAIN_SKIP_RUN))
        domain_misuse(p, "skipped a turn that changes something");
}
#endif

// Skip the run of members from `index` on that skip their turns now, as
// domain_run_skipping would one by one: each takes its pass of the zero-delay
// limit (the carrier's counts for member 0) and leaves its name. A skipped
// turn writes nothing of the member's. Returns the first member that does
// not skip; sets `*tripped` when the limit stops the run there. With
// LLG_CO_DEBUG the run is empty: every turn goes through the oracle.
LLG_CO_INLINE uint32_t domain_skip_run(llg_domain_t* d, uint32_t index, int32_t* tripped) {
    *tripped = 0;
#ifdef LLG_CO_DEBUG
    (void)d;
    return index;
#else
    const uint8_t* state = g.domain_skips.skip_state;
    uint64_t passes = g.region_passes;
    const uint64_t limit = g.zero_loop_limit;
    uint32_t k = index;
    for (; k < d->woken; k++) {
        uint32_t id = d->skip[k];
        if (id == LLG_DOMAIN_SKIP_NONE || state[id] != LLG_DOMAIN_SKIP_SUBSCRIBED) break;
        if (k) {
            if (passes >= limit) {
                *tripped = 1;
                break;
            }
            passes++;
        }
    }
#ifdef LLG_DOMAIN_SKIP_REPORT
    g.domain_skips.skip_turns += k - index;
    g.domain_skips.skipped += k - index;
#endif
    g.region_passes = passes;
    if (k > index) g.last_process_name = d->members[k - 1u].name;
    return k;
#endif
}

// The turn of a domain with members that may skip: whether it ran it. A
// domain none of whose members probes or is subscribed leaves its turn to
// domain_run, which its caller inlines as for a domain without such members.
static LLG_WARM LLG_NOINLINE int32_t domain_run_skipping(llg_domain_t* d) {
    llg_domain_skips_t* skips = &g.domain_skips;
    if (LLG_CO_UNLIKELY(!skips->built)) domain_skip_build();
    d->turns++;
    if (d->parked && !--d->retry) domain_skip_retry(d);
    if (!d->skipping || llg_process_steps_limited) return 0;
    g.domains.running = d;
    d->current = 0;
    while (d->current < d->woken && !g.finish) {
        int32_t tripped;
        uint32_t index = domain_skip_run(d, d->current, &tripped);
        d->current = index;
        if (tripped) {
            report_zero_delay_loop();
            break;
        }
        if (index == d->woken) break;
        // The member at `index` runs (or, with LLG_CO_DEBUG, may skip); the
        // root frame of the next one is requested if it will run too.
        uint32_t ahead = index + 1u;
        if (ahead < d->woken) {
            uint32_t later = d->skip[ahead];
            if (later == LLG_DOMAIN_SKIP_NONE ||
                skips->skip_state[later] != LLG_DOMAIN_SKIP_SUBSCRIBED)
                domain_prefetch(d->members[ahead].proc);
        }
        if (index && !consume_limit(&g.region_passes, g.zero_loop_limit)) {
            report_zero_delay_loop();
            break;
        }
        g.last_process_name = d->members[index].name;
        uint32_t id = d->skip[index];
        if (id == LLG_DOMAIN_SKIP_NONE) {
            if (domain_member_turn(d, index)) d->current++;
            continue;
        }
        uint8_t* state = &skips->skip_state[id];
#ifdef LLG_DOMAIN_SKIP_REPORT
        skips->skip_turns++;
#endif
        if (*state == LLG_DOMAIN_SKIP_SUBSCRIBED) {
#ifdef LLG_CO_DEBUG
            domain_skip_oracle(d, index, id);
#endif
#ifdef LLG_DOMAIN_SKIP_REPORT
            skips->skipped++;
#endif
            d->current++;
            continue;
        }
        *state = (uint8_t)(*state & ~LLG_DOMAIN_SKIP_RUN);
        uint64_t sequence = g.nba_sequence;
        if (!domain_member_turn(d, index)) continue;
        int32_t idle = g.nba_sequence == sequence;
        if (!idle) skips->skip_state[id] |= LLG_DOMAIN_SKIP_RUN;
        llg_domain_skip_t* w = &skips->windows[id];
        w->count += (skips->skip_state[id] & LLG_DOMAIN_SKIP_SUBSCRIBED) ? 1u : (uint32_t)idle;
        if (d->turns - w->start + 1u >= LLG_DOMAIN_SKIP_PROBE) domain_skip_window(d, index, id);
        d->current++;
    }
    g.domains.running = NULL;
    // A domain left without members sleeps for good.
    if (d->count) domain_arm_carrier(d);
    return 1;
}

static LLG_WARM LLG_NOINLINE llg_co_status_t domain_turn(llg_co_frame_t* co, llg_co_chain_t* ch) {
    (void)ch;
    llg_domain_t* d = ((llg_domain_frame_t*)co)->domain;
    if (!LLG_CO_UNLIKELY(d->skip != NULL) || !domain_run_skipping(d)) domain_run(d);
    return LLG_CO_PENDING;
}

// Runtime cleanup: before the process records and the subscription rows.
// Not LLG_COLD: llg_rt_cleanup calls it unconditionally, and a call of a cold
// function would move the rest of that function into its cold part.
static LLG_OUTLYING void domains_release(void) {
    while (g.domains.all) {
        llg_domain_t* d = g.domains.all;
        g.domains.all = d->next;
        llg_proc_t* carrier = d->carrier;
        if (carrier->queued) remove_region_entry(carrier);
        remove_waiters_entry(&carrier->wait);
        wait_payload_release(&carrier->wait);
        free_proc_record(carrier);
        free(d->members);
        free(d->skip);
        free(d->ids);
        free(d->specs);
        free(d);
    }
    address_index_release(&g.domains.index);
    llg_domain_skips_t* skips = &g.domain_skips;
#ifdef LLG_DOMAIN_SKIP_REPORT
    if (skips->n_skips) {
        fprintf(stderr, "clock domain skips: %" PRIu64 " of %" PRIu64 " turns\n",
                skips->skipped, skips->skip_turns);
        fprintf(stderr,
                "clock domain member turns run: %" PRIu64 " (%" PRIu64 " without a read set, %" PRIu64
                " parked)\n",
                skips->member_turns, skips->untracked_turns, skips->parked_turns);
    }
#endif
    for (uint32_t i = 0; i < skips->n_fanouts; i++) {
        llg_comb_fanout_t* fanout = &skips->fanouts[i];
        if (fanout->node.prev_link) wait_subscription_unlink(&fanout->node);
    }
    free(skips->windows);
    free(skips->skip_state);
    free(skips->entries);
    free(skips->readers);
    free(skips->fanouts);
    free(skips->fanout_keys);
    free(skips->reader_first);
    free(skips->fanout_active);
    free(skips->member_fanouts);
    free(skips->fanout_first);
    *skips = (llg_domain_skips_t){0};
    g.domains.running = NULL;
}
