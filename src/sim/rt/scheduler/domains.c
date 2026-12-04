// Clock domains (decision T1-D16).
//
// The model marks the plain clocked processes (src/sim/execution/domains.rs):
// an `always @(e) s` procedure whose only suspension is that event control,
// a list of signals with their edges, whose blocking stores reach only
// storage that no other process reads or writes, and which does nothing else
// another process could see before the end of its turn but its prints and
// nonblocking assignments. The members that arm one list, the same storage
// with the same edges in the same order, form a domain, whatever instance
// they belong to.
//
// A domain waits as one process. Its carrier is a runtime-owned record (like
// a delayed-call carrier: no registry slot, handle, program or random
// stream) that holds the one wait on the list, and that wait stays
// registered as a combinational member's does (combinational.c, "A member's
// wait stays registered"): the wake makes its subscriptions dormant, the
// re-arm takes the snapshots again and makes them live, and the serial rule
// keeps a check from waking it with a record that opened before it armed.
// Its subscriptions stand behind every subscriber that registers at the head
// and in front of the combinational members' (comb_subscriptions_gather).
//
// When the list fires, the carrier joins the Active queue once. Its turn
// runs the turn of every member it woke, in the order they joined, which is
// their spawn order (T0-D2): each turn as the scheduler runs a process turn
// (run_region_queue): the member is the current process and the last
// process name, it takes one pass of the zero-delay limit, a check ends it,
// and a member that ends is retired. A member's arm in that turn registers
// nothing: it suspends, and the carrier arms the list again once every member
// has run. Since a member's turn changes nothing another process reads before
// the NBA region, nothing could have run between two members' turns: running
// them back to back is one order of their evaluation events in the Active
// region, which 4.7 leaves open.
//
// A member starts before any process stores anything at time 0 (T0-D2), so
// its first arm joins a domain that has not woken yet; the first member of
// a list to arm creates the domain.

typedef struct llg_domain {
    // The first signal of the list: the key of g.domains.index.
    const sv4_t* key;
    // The other domains whose list starts with `key`.
    struct llg_domain* same_key;
    // Every domain, newest first (domains_release).
    struct llg_domain* next;
    llg_event_spec_t* specs;
    int32_t n;
    // The members in the order they joined. A turn runs the first `woken`
    // of them; `current` indexes the one running.
    uint32_t count;
    uint32_t capacity;
    uint32_t woken;
    uint32_t current;
    llg_proc_t** members;
    llg_proc_t* carrier;
    // The serial of the newest change record when the carrier armed.
    uint64_t armed_at;
} llg_domain_t;

typedef struct {
    llg_co_frame_t co;
    llg_domain_t* domain;
} llg_domain_frame_t;
LLG_CO_ROOT_FRAME_OK(llg_domain_frame_t);

static llg_co_status_t domain_turn(llg_co_frame_t* co, llg_co_chain_t* ch);
static const llg_co_desc_t domain_desc = {
    domain_turn, "clock domain", sizeof(llg_domain_frame_t), NULL, 0, 0};

static void report_zero_delay_loop(void); // scheduler.c

static llg_domain_t* domain_of(llg_proc_t* carrier) {
    return ((llg_domain_frame_t*)LLG_CO_ROOT(&carrier->chain))->domain;
}

static LLG_COLD LLG_OUTLYING void domain_misuse(const llg_proc_t* p, const char* what) {
    llg_msg(LLG_MSG_INTERNAL, NULL, "clock domain member `%s` %s",
            p && p->name ? p->name : "<unnamed>", what);
    abort();
}

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_domain_members_begin(const uint64_t* members,
                                                                 size_t count) {
    llg_domains_t* domains = &g.domains;
    if (domains->startup_members || !members) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "clock domain members registered twice or empty");
        abort();
    }
    domains->startup_members = members;
    domains->startup_count = count;
    domains->startup_next = 0;
}

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_domain_members_end(void) {
    llg_domains_t* domains = &g.domains;
    // A startup spawn the table does not describe would shift every entry
    // after it onto another process.
    if (domains->startup_members && domains->startup_next != domains->startup_count) {
        llg_msg(LLG_MSG_INTERNAL, NULL,
                "clock domain members describe %zu startup processes, %zu were spawned",
                domains->startup_count, domains->startup_next);
        abort();
    }
    domains->startup_members = NULL;
}

// The next startup process was spawned (NULL when the spawn failed): it takes
// the next bit of the model's table.
static LLG_COLD LLG_OUTLYING void domain_startup_spawned(llg_proc_t* p) {
    llg_domains_t* domains = &g.domains;
    if (domains->startup_next >= domains->startup_count) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "more startup processes than clock domain entries");
        abort();
    }
    size_t index = domains->startup_next++;
    if (p && ((domains->startup_members[index / 64u] >> (index % 64u)) & 1u))
        p->domain_member = LLG_DOMAIN_QUALIFIED;
}

// Whether a member arms the list of `d`: `specs`, or with `sigs` a list of
// any changes (llg_arm_any).
static int32_t domain_list_is(const llg_domain_t* d, const llg_event_spec_t* specs,
                              sv4_t* const* sigs, int32_t n) {
    if (d->n != n) return 0;
    for (int32_t i = 0; i < n; i++) {
        const sv4_t* sig = specs ? specs[i].sig : sigs[i];
        int32_t kind = specs ? specs[i].kind : LLG_EV_ANY;
        if (d->specs[i].sig != sig || d->specs[i].kind != kind) return 0;
    }
    return 1;
}

static llg_domain_t* domain_find(const llg_event_spec_t* specs, sv4_t* const* sigs, int32_t n) {
    const sv4_t* key = specs ? specs[0].sig : sigs[0];
    llg_domain_t* d = (llg_domain_t*)address_index_find(&g.domains.index, key,
                                                       offsetof(llg_domain_t, key));
    while (d && !domain_list_is(d, specs, sigs, n)) d = d->same_key;
    return d;
}

static void domain_subscriptions_set(llg_domain_t* d, llg_wait_t* wait) {
    llg_wait_t* w = &d->carrier->wait;
    for (size_t i = 0; i < w->n_subscriptions; i++) w->subscriptions[i].wait = wait;
}

// The carrier's snapshots take the values its list has now, as an arm does.
static void domain_snapshot(llg_domain_t* d) {
    llg_wait_t* w = &d->carrier->wait;
    if (w->kind == W_EVENTS_INLINE) {
        wait_inline_copy(w, w->payload.single.specs[0].sig);
        return;
    }
    llg_wait_expression_payload_t* payload = &w->payload.expression;
    for (int32_t i = 0; i < payload->n; i++) sv4_copy(&payload->last[i], payload->specs[i].sig);
}

// The carrier waits on its list again.
static void domain_arm_carrier(llg_domain_t* d) {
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
    carrier->comb_state = LLG_DOMAIN_ARMED;
    d->armed_at = g.change_serial;
    domain_subscriptions_set(d, &carrier->wait);
    process_status_set(carrier, LLG_PROCESS_WAITING);
}

static LLG_COLD LLG_OUTLYING llg_domain_t* domain_create(const llg_event_spec_t* specs,
                                                         sv4_t* const* sigs, int32_t n) {
    // Once the combinational members' subscriptions stand at the end of each
    // list, a dormant one would no longer show where they begin.
    if (g.comb.ranks && !g.comb.hold) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "clock domain formed after the combinational start");
        abort();
    }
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
    carrier->comb_rank = LLG_DOMAIN_RANK;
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

// The first arm of member `self`: it joins the domain of its list.
static LLG_COLD LLG_OUTLYING llg_co_arm_t domain_join(llg_proc_t* self,
                                                      const llg_event_spec_t* specs,
                                                      sv4_t* const* sigs, int32_t n) {
    if (n < 1 || self->has_wait_resume_region || self->deadlock_counted || self->suspended ||
        region_is_reactive(self->region))
        domain_misuse(self, "arms an event control no domain can hold");
    llg_domain_t* d = domain_find(specs, sigs, n);
    if (!d) d = domain_create(specs, sigs, n);
    else if (d->carrier->comb_state != LLG_DOMAIN_ARMED)
        domain_misuse(self, "joins its domain after the domain woke");
    if (d->count == d->capacity) {
        if (d->capacity > UINT32_MAX / 2u) llg_fatal_allocation("clock domain members", d->capacity, 2);
        uint32_t capacity = d->capacity ? d->capacity * 2u : 8u;
        llg_proc_t** members = (llg_proc_t**)llg_checked_malloc(capacity, sizeof(*members),
                                                                "clock domain members");
        if (d->count) memcpy(members, d->members, d->count * sizeof(*members));
        free(d->members);
        d->members = members;
        d->capacity = capacity;
    }
    d->members[d->count++] = self;
    self->domain_member = LLG_DOMAIN_JOINED;
    process_status_set(self, LLG_PROCESS_WAITING);
    return LLG_CO_ARM_SUSPEND;
}

// A member arms its event control: in its domain's turn it suspends, since
// the carrier arms the list again for every member; its first arm joins.
static LLG_NOINLINE llg_co_arm_t domain_arm(llg_proc_t* self, const llg_event_spec_t* specs,
                                            sv4_t* const* sigs, int32_t n) {
    llg_domain_t* d = g.domains.running;
    if (LLG_CO_LIKELY(d && d->members[d->current] == self && domain_list_is(d, specs, sigs, n))) {
        process_status_set(self, LLG_PROCESS_WAITING);
        return LLG_CO_ARM_SUSPEND;
    }
    if (!d && self->domain_member == LLG_DOMAIN_QUALIFIED) return domain_join(self, specs, sigs, n);
    domain_misuse(self, "arms another event control than its domain's");
    return LLG_CO_ARM_READY;
}

// The arm of a list of one signal (llg_arm_any_events with n == 1, which
// llg_arm_edge inlines): the specification by value, so that the ordinary
// arm keeps it in registers instead of storing it for its address.
static LLG_NOINLINE llg_co_arm_t domain_arm_one(llg_proc_t* self, sv4_t* sig, int32_t kind) {
    llg_event_spec_t spec = {sig, kind};
    return domain_arm(self, &spec, NULL, 1);
}

// A publication that changed what an armed domain waits on. `serial` is that
// of the change record being checked, UINT64_MAX outside a record. Out of
// line, so that wake_proc_at keeps the code of an ordinary wake.
static LLG_NOINLINE void domain_wake(llg_proc_t* carrier, uint64_t serial) {
    llg_domain_t* d = domain_of(carrier);
    if (carrier->comb_state != LLG_DOMAIN_ARMED || d->armed_at >= serial) return;
    carrier->comb_state = LLG_DOMAIN_WOKEN;
    domain_subscriptions_set(d, NULL);
    d->woken = d->count;
    process_status_set(carrier, LLG_PROCESS_RUNNING);
    enqueue_region(carrier, LLG_REGION_ACTIVE);
}

// Member `index` ended: it leaves the domain.
static void domain_leave(llg_domain_t* d, uint32_t index) {
    llg_proc_t* p = d->members[index];
    memmove(&d->members[index], &d->members[index + 1],
            (size_t)(d->count - index - 1u) * sizeof(*d->members));
    d->count--;
    if (index < d->woken) d->woken--;
    p->domain_member = 0;
}

// The turn of the carrier: the turn of each woken member, as
// run_region_queue runs one, which has taken the carrier's pass of the
// zero-delay limit, made the carrier current and opened the deferral of the
// turn. A member's turn leaves both as that loop leaves a turn's.
static void domain_run(llg_domain_t* d) {
    g.domains.running = d;
    d->current = 0;
    while (d->current < d->woken && !g.finish) {
        llg_proc_t* p = d->members[d->current];
        // The carrier's pass of the zero-delay limit counts for the first.
        if (d->current && !consume_limit(&g.region_passes, g.zero_loop_limit)) {
            report_zero_delay_loop();
            break;
        }
        g.last_process_name = p->name;
#ifdef LLG_CO_DEBUG
        if (p->queued || p->deferred_flush || p->vpi_enter || p->suspended ||
            p->wait.kind != W_NONE || p->status != LLG_PROCESS_WAITING)
            domain_misuse(p, "is woken in a state its domain cannot run");
        const llg_proc_t* active_tail = g.process_queues[LLG_REGION_ACTIVE].tail;
        uint32_t comb_pending = g.comb.pending_count;
#endif
        p->region = LLG_REGION_ACTIVE;
        process_status_set(p, LLG_PROCESS_RUNNING);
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
            if (LLG_CO_UNLIKELY(p->status != LLG_PROCESS_WAITING))
                domain_misuse(p, "suspended outside its event control");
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

static llg_co_status_t domain_turn(llg_co_frame_t* co, llg_co_chain_t* ch) {
    (void)ch;
    domain_run(((llg_domain_frame_t*)co)->domain);
    return LLG_CO_PENDING;
}

// Runtime cleanup: before the process records and the subscription rows.
static LLG_COLD LLG_OUTLYING void domains_release(void) {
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
