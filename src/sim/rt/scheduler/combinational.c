// Combinational members (decision T1-D15).
//
// The model ranks the processes that only compute stores from what they are
// sensitive to (zero-delay continuous assignments, port links, gates,
// always_comb and always @* procedures without another effect): a member's
// rank is its level in the logic, so a member that feeds another has the
// lower rank and members with no path between them can share one. A member
// whose sensitivity fires is not appended to the Active queue. It joins the
// queue of its rank, and the Active region runs a member from the lowest
// rank that has one, the first woken first, before it takes anything from
// its queue. So logic settles in one sweep, each member at most once per set
// of settled inputs, before any other process reads it, and members of one
// rank keep the order of the writes that woke them.
//
// A member's turn is a process turn like any other (limits, the check that
// ends it, deferred net updates), and its wake is today's wake: only the
// place it waits to run differs. The order is therefore no correctness
// property of the ranks. A member that a lower rank did not reach first is
// simply evaluated again when its input changes, as a process in the queue
// would be.
//
// Until the first Active queue of the run has emptied, a member is an
// ordinary process: every process starts in spawn order (T0-D2), and what a
// start wakes runs behind the starts still queued, so an initial procedure
// that sets the run up (delay annotation) precedes every re-evaluation. The
// hold ends in a callback of the Inactive region of the first time step,
// the first thing that runs once that Active queue is empty, so no later
// turn or region pass tests for it.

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

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_comb_ranks_begin(const uint32_t* ranks, size_t count, uint32_t highest) {
    llg_comb_t* comb = &g.comb;
    if (comb->ranks || !ranks || !highest) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational ranks registered twice or empty");
        abort();
    }
    // One queue and one bit more than the ranks: `low` may point behind the
    // last rank.
    size_t words = ((size_t)highest + 64u) / 64u;
    comb->ranks = (llg_proc_queue_t*)llg_checked_calloc((size_t)highest + 1u, sizeof(*comb->ranks),
                                                        "combinational rank queues");
    comb->pending = (uint64_t*)llg_checked_calloc(words + (words + 63u) / 64u,
                                                  sizeof(*comb->pending),
                                                  "combinational pending set");
    comb->summary = comb->pending + words;
    comb->count = highest;
    comb->low = highest;
    comb->hold = 1;
    comb->startup_ranks = ranks;
    comb->startup_count = count;
    comb->startup_next = 0;
}

static LLG_COLD LLG_OUTLYING void comb_start(void* unused);

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_comb_ranks_end(void) {
    llg_comb_t* comb = &g.comb;
    // A startup spawn the table does not describe would shift every rank
    // after it onto another process.
    if (comb->startup_ranks && comb->startup_next != comb->startup_count) {
        llg_msg(LLG_MSG_INTERNAL, NULL,
                "combinational ranks describe %zu startup processes, %zu were spawned",
                comb->startup_count, comb->startup_next);
        abort();
    }
    if (comb->startup_ranks &&
        !llg_schedule_region_callback(LLG_REGION_INACTIVE, comb_start, NULL)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational members cannot schedule their start");
        abort();
    }
    comb->startup_ranks = NULL;
}

// The next startup process was spawned (NULL when the spawn failed): it takes
// the next entry of the model's table.
static LLG_COLD LLG_OUTLYING void comb_startup_spawned(llg_proc_t* p) {
    llg_comb_t* comb = &g.comb;
    if (comb->startup_next >= comb->startup_count) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "more startup processes than combinational ranks");
        abort();
    }
    uint32_t entry = comb->startup_ranks[comb->startup_next++];
    uint32_t rank = entry & ~LLG_COMB_DIRECT;
    if (!rank) return;
    if (rank > comb->count) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational rank %" PRIu32, rank);
        abort();
    }
    if (!p) return;
    p->comb_rank = rank;
    p->comb_direct = (entry & LLG_COMB_DIRECT) != 0;
}

// A woken member joins the queue of its rank. The caller has seen that the
// hold is over.
static void comb_enqueue(llg_proc_t* p) {
    llg_comb_t* comb = &g.comb;
    uint32_t index = p->comb_rank - 1;
    llg_proc_queue_t* queue = &comb->ranks[index];
    p->region = LLG_REGION_ACTIVE;
    p->next_region = NULL;
    p->queued = LLG_QUEUED_COMB;
    comb->pending_count++;
    if (queue->head) {
        queue->tail->next_region = p;
        queue->tail = p;
        return;
    }
    queue->head = queue->tail = p;
    uint32_t word = index >> 6;
    comb->pending[word] |= UINT64_C(1) << (index & 63u);
    comb->summary[word >> 6] |= UINT64_C(1) << (word & 63u);
    if (index < comb->low) comb->low = index;
}

// The queue of rank `index + 1` has emptied.
static void comb_clear(llg_comb_t* comb, uint32_t index) {
    uint32_t word = index >> 6;
    comb->pending[word] &= ~(UINT64_C(1) << (index & 63u));
    if (!comb->pending[word]) comb->summary[word >> 6] &= ~(UINT64_C(1) << (word & 63u));
}

// The first woken member of the lowest pending rank; the caller has seen
// pending_count. `low` is that rank or a bound below it: it moves down when
// a rank below it becomes pending and up when its queue empties, so a sweep
// that finds the next rank pending touches no bitmap word to find it. Out of
// line: inlined, its code changed the turn of every other process.
static LLG_NOINLINE llg_proc_t* comb_take(void) {
    llg_comb_t* comb = &g.comb;
    uint32_t index = comb->low;
    llg_proc_t* p = comb->ranks[index].head;
    if (!p) {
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
        p = comb->ranks[index].head;
    }
    llg_proc_t* next = p->next_region;
    comb->ranks[index].head = next;
    comb->pending_count--;
    if (!next) {
        comb_clear(comb, index);
        comb->low = index + 1u;
    }
    p->next_region = NULL;
    p->queued = 0;
    comb->direct = p->comb_direct;
    return p;
}

// ── A member's wait stays registered ─────────────────────────────────────────
//
// An ordinary dependency wait is unlinked when it wakes and linked again when
// the process arms, at the head of each source's list: behind the cursor of a
// change record that opened earlier, so a process never wakes on what it wrote
// in the turn that ends with the arm. A member arms the same list after every
// evaluation, so its wait is registered once and stays: the wake clears a
// flag and the arm sets it. The rule of the cursor is kept by serials. Change
// records are numbered as they open; a member notes the newest serial when it
// arms, and the check of a record that is not newer does not wake it. A
// selected dependency keeps a snapshot, which must follow every publication,
// also while the member waits to run, so the subscriptions of a wait with one
// stay live then. Those of any other wait are dormant from the wake to the
// arm, like a retained wait's: a write of storage that only such members
// read, all of them already woken, has nobody to open a change record for.

// The subscriptions of the members stand together at the end of each
// source's list: every other subscriber registers at the head, so a write
// finds another observer of a row before it meets a member's subscription
// (change_observed). Only a publication cursor, and the subscription of a
// member whose registration ended, passes between them. A publication walks
// the list from its head, so the members it wakes join their queues in the
// order they stand in: spawn order for the members that registered when the
// hold ended (comb_start), which is the order of their declarations; a
// member that registers later stands in front of them. The kept wait of a
// clock domain (domains.c) stands in front of the members' subscriptions,
// behind every subscriber that registers at the head.

// Whether `p` is a combinational member whose wait stays registered.
static inline int32_t comb_kept(const llg_proc_t* p) {
    return (p->comb_state & (LLG_COMB_ARMED | LLG_COMB_WOKEN)) != 0;
}

static int32_t comb_subscription(const llg_wait_subscription_t* node) {
    return node->wait && node->wait->proc && comb_kept(node->wait->proc);
}

// Move the `n` subscriptions of a kept wait that registered at the head
// (a member's after the hold, a clock domain's) behind the other
// subscribers: in front of the first member's subscription, else to the end.
static LLG_COLD LLG_OUTLYING void comb_subscriptions_gather(llg_wait_subscription_t* nodes,
                                                            size_t n) {
    for (size_t i = 0; i < n; i++) {
        llg_wait_subscription_t* node = &nodes[i];
        *node->prev_link = node->next;
        if (node->next) node->next->prev_link = node->prev_link;
        llg_wait_subscription_t** slot = &node->source->head;
        while (*slot && !comb_subscription(*slot)) slot = &(*slot)->next;
        wait_subscription_insert(node, slot);
    }
}

// A member armed an ordinary retained wait; keep it registered once the hold
// is over (comb_start registers the waits armed until then). `selected`
// tells that the list has a selected dependency.
static LLG_COLD LLG_OUTLYING void comb_keep_registered(llg_proc_t* self, int32_t selected) {
    llg_wait_retained_t* retained = self->retained_wait;
    retained->comb_selected = selected;
    if (g.comb.hold || self->wait_control != LLG_WAIT_EVENT ||
        self->wait.resume_region != LLG_REGION_ACTIVE)
        return;
    self->comb_state = LLG_COMB_ARMED;
    retained->comb_armed_at = g.change_serial;
    comb_subscriptions_gather(retained->subscriptions, retained->n_subscriptions);
}

// Whether member `p` waits on an ordinary retained dependency wait that can
// stay registered.
static int32_t comb_registers(const llg_proc_t* p) {
    const llg_wait_retained_t* retained = p->retained_wait;
    return p->wait.kind == W_DEPS && !p->wait_ordered && !p->suspended && retained &&
           p->wait.payload.expression.dependencies == retained->dependencies &&
           p->wait_control == LLG_WAIT_EVENT && p->wait.resume_region == LLG_REGION_ACTIVE;
}

// One subscription of a member that registers when the hold ends; `order` is
// its place among them: the members in spawn order (the registry gives a
// startup process the slots in that order), each one's subscriptions as it
// holds them.
typedef struct {
    llg_wait_subscription_t* node;
    size_t order;
} llg_comb_start_t;

// By source, then by place: no two entries tie.
static int32_t comb_start_compare(const void* left, const void* right) {
    const llg_comb_start_t* a = (const llg_comb_start_t*)left;
    const llg_comb_start_t* b = (const llg_comb_start_t*)right;
    uintptr_t a_source = (uintptr_t)a->node->source;
    uintptr_t b_source = (uintptr_t)b->node->source;
    if (a_source != b_source) return a_source < b_source ? -1 : 1;
    return a->order < b->order ? -1 : a->order > b->order;
}

// The region callback llg_comb_ranks_end scheduled: the first Active queue
// of the run has emptied, every Active process has started and waits. From
// here a woken member runs before that queue, and the wait each member is
// armed on stays registered. Their subscriptions move
// to the end of each source's list, in spawn order. One sort by source does
// that with one walk per list: a member that registers alone walks past the
// other subscribers of each of its sources (comb_subscriptions_gather), which
// for a signal that many members and many other processes read would be
// their product.
static LLG_COLD LLG_OUTLYING void comb_start(void* unused) {
    (void)unused;
    llg_comb_t* comb = &g.comb;
    comb->hold = 0;
    size_t total = 0;
    for (int32_t slot = 0; slot < g.n_procs; slot++) {
        const llg_proc_t* p = g.all_procs[slot];
        if (p && p->comb_rank && comb_registers(p)) total += p->retained_wait->n_subscriptions;
    }
    if (!total) return;
    llg_comb_start_t* entries = (llg_comb_start_t*)llg_checked_calloc(
        total, sizeof(*entries), "combinational registrations");
    size_t n = 0;
    for (int32_t slot = 0; slot < g.n_procs; slot++) {
        llg_proc_t* p = g.all_procs[slot];
        if (!p || !p->comb_rank || !comb_registers(p)) continue;
        llg_wait_retained_t* retained = p->retained_wait;
        p->comb_state = LLG_COMB_ARMED;
        retained->comb_armed_at = g.change_serial;
        for (size_t k = 0; k < retained->n_subscriptions; k++, n++)
            entries[n] = (llg_comb_start_t){&retained->subscriptions[k], n};
    }
    llg_sort(entries, n, sizeof(*entries), comb_start_compare);
    for (size_t first = 0, end; first < n; first = end) {
        llg_wait_source_t* source = entries[first].node->source;
        for (end = first; end < n && entries[end].node->source == source; end++) {
            llg_wait_subscription_t* node = entries[end].node;
            *node->prev_link = node->next;
            if (node->next) node->next->prev_link = node->prev_link;
        }
        llg_wait_subscription_t** slot = &source->head;
        while (*slot) slot = &(*slot)->next;
        for (size_t k = first; k < end; k++) {
            wait_subscription_insert(entries[k].node, slot);
            slot = &entries[k].node->next;
        }
    }
    free(entries);
}

// The subscriptions of a member's wait without a selected dependency sleep
// (`wait` NULL) while the member is woken.
static inline void comb_subscriptions_set(llg_wait_retained_t* retained, llg_wait_t* wait) {
    for (size_t i = 0; i < retained->n_subscriptions; i++)
        retained->subscriptions[i].wait = wait;
}

// A member arms again. Returns 0 after ending the registration when the wait
// is another one (a list resolved through a handle that was rebound, an
// ordered or refreshing wait): the caller then registers it afresh.
static int32_t comb_rearm(llg_proc_t* self, const llg_wait_dependency_t* deps, int32_t n) {
    llg_wait_retained_t* retained = self->retained_wait;
    if (LLG_CO_LIKELY(self->comb_state == LLG_COMB_WOKEN && self->next_wait_event &&
                      !self->next_wait_refresh && !self->next_wait_ordered &&
                      retained->n == n &&
                      (!self->has_wait_resume_region ||
                       self->wait_resume_region == LLG_REGION_ACTIVE) &&
                      memcmp(retained->dependencies, deps, (size_t)n * sizeof(*deps)) == 0)) {
        self->has_wait_resume_region = 0;
        self->comb_state = LLG_COMB_ARMED;
        retained->comb_armed_at = g.change_serial;
        if (!retained->comb_selected) comb_subscriptions_set(retained, &self->wait);
        g.wait_count += self->deadlock_counted;
        process_status_set(self, LLG_PROCESS_WAITING);
        return 1;
    }
    comb_end_wait(self);
    return 0;
}

// A publication that changed what an armed member is sensitive to. `serial`
// is that of the change record being checked, UINT64_MAX outside a record.
static void comb_wake(llg_proc_t* p, uint64_t serial) {
    llg_wait_retained_t* retained = p->retained_wait;
    if (p->comb_state != LLG_COMB_ARMED || retained->comb_armed_at >= serial) {
        // A clock domain's carrier (domains.c) keeps its wait as a member
        // does and has a rank, so its wake arrives here; the test stands on
        // the branch a member's wake rarely takes.
        if (LLG_CO_UNLIKELY(p->comb_state == LLG_DOMAIN_ARMED)) domain_wake(p, serial);
        return;
    }
    p->comb_state = LLG_COMB_WOKEN;
    if (!retained->comb_selected) comb_subscriptions_set(retained, NULL);
    g.wait_count -= p->deadlock_counted;
    process_status_set(p, LLG_PROCESS_RUNNING);
    comb_enqueue(p);
}

// End the registration of a member's wait: the process arms another wait,
// ends or is killed. Leaves an ordinary process without a wait.
static LLG_COLD LLG_OUTLYING void comb_end_wait(llg_proc_t* p) {
    if (!p->comb_state) return;
    if (p->comb_state == LLG_COMB_ARMED) g.wait_count -= p->deadlock_counted;
    p->comb_state = 0;
    remove_waiters_entry(&p->wait);
    wait_payload_release(&p->wait);
}

// A woken member leaves the queue of its rank without running (kill,
// cleanup).
static LLG_COLD LLG_OUTLYING void comb_remove(llg_proc_t* p) {
    llg_comb_t* comb = &g.comb;
    uint32_t index = p->comb_rank - 1;
    llg_proc_queue_t* queue = &comb->ranks[index];
    llg_proc_t* before = NULL;
    llg_proc_t* at = queue->head;
    while (at && at != p) {
        before = at;
        at = at->next_region;
    }
    if (!at) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational member missing from its rank's queue");
        abort();
    }
    if (before) before->next_region = p->next_region;
    else queue->head = p->next_region;
    if (queue->tail == p) queue->tail = before;
    if (!queue->head) comb_clear(comb, index);
    comb->pending_count--;
    p->next_region = NULL;
    p->queued = 0;
}

// The record of a member is going away.
static LLG_COLD LLG_OUTLYING void comb_forget(llg_proc_t* p) {
    if (p->queued == LLG_QUEUED_COMB) comb_remove(p);
    p->comb_rank = 0;
}

static LLG_COLD LLG_OUTLYING void comb_release(void) {
    llg_comb_t* comb = &g.comb;
    free(comb->ranks);
    free(comb->pending);
    *comb = (llg_comb_t){0};
}
