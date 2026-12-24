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
// other processes keep their code and layout.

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
} llg_domain_t;

typedef struct {
    llg_co_frame_t co;
    llg_domain_t* domain;
} llg_domain_frame_t;
LLG_CO_ROOT_FRAME_OK(llg_domain_frame_t);

static LLG_NOINLINE llg_co_status_t domain_turn(llg_co_frame_t* co, llg_co_chain_t* ch);
static const llg_co_desc_t domain_desc = {
    domain_turn, "clock domain", sizeof(llg_domain_frame_t), NULL, 0, 0};

static void report_zero_delay_loop(void); // scheduler.c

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
        d->capacity = capacity;
    }
    d->members[d->count++] = (llg_domain_member_t){self, self->name};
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

// Member `index` ended: it leaves the domain.
LLG_CO_INLINE void domain_leave(llg_domain_t* d, uint32_t index) {
    llg_proc_t* p = d->members[index].proc;
    memmove(&d->members[index], &d->members[index + 1],
            (size_t)(d->count - index - 1u) * sizeof(*d->members));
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

// The turn of the carrier: the turn of each woken member, as
// run_region_queue runs one, which has taken the carrier's pass of the
// zero-delay limit, made the carrier current and opened the deferral of the
// turn. A member's turn leaves both as that loop leaves a turn's. A member
// stays in the Active region and its status stays waiting from its join on:
// only a process handle reads the status, and a member gives none away
// (process control keeps a process out of every domain).
LLG_CO_INLINE void domain_run(llg_domain_t* d) {
    g.domains.running = d;
    d->current = 0;
    for (uint32_t k = 1; k < LLG_DOMAIN_PREFETCH_DISTANCE && k < d->woken; k++)
        domain_prefetch(d->members[k].proc);
    while (d->current < d->woken && !g.finish) {
        llg_proc_t* p = d->members[d->current].proc;
        const char* name = d->members[d->current].name;
        if (d->current + LLG_DOMAIN_PREFETCH_DISTANCE < d->woken)
            domain_prefetch(d->members[d->current + LLG_DOMAIN_PREFETCH_DISTANCE].proc);
        // The carrier's pass of the zero-delay limit counts for the first.
        if (d->current && !consume_limit(&g.region_passes, g.zero_loop_limit)) {
            report_zero_delay_loop();
            break;
        }
        g.last_process_name = name;
#ifdef LLG_CO_DEBUG
        if (p->queued || p->deferred_flush || p->vpi_enter || p->suspended ||
            p->wait.kind != W_NONE || p->status != LLG_PROCESS_WAITING)
            domain_misuse(p, "is woken in a state its domain cannot run");
        const llg_proc_t* active_tail = g.process_queues[LLG_REGION_ACTIVE].tail;
        uint32_t comb_pending = g.comb.pending_count;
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
            d->current++;
            continue;
        }
        if (status == LLG_CO_CALLED) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "coroutine anchor escaped llg_co_run");
            abort();
        }
        // An ended member is retired as the scheduler retires a process.
        domain_leave(d, d->current);
        if (status == LLG_CO_DONE || p->chain.exiting == LLG_EXIT_COMPLETE) {
            proc_complete(p);
            proc_retire_completed(p);
        }
    }
    g.domains.running = NULL;
    // A domain left without members sleeps for good.
    if (d->count) domain_arm_carrier(d);
}

static LLG_WARM LLG_NOINLINE llg_co_status_t domain_turn(llg_co_frame_t* co, llg_co_chain_t* ch) {
    (void)ch;
    domain_run(((llg_domain_frame_t*)co)->domain);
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
        free(d->specs);
        free(d);
    }
    address_index_release(&g.domains.index);
    g.domains.running = NULL;
}
