// Combinational members (decision T1-D15).
//
// The model ranks the processes that only compute stores from what they are
// sensitive to (zero-delay continuous assignments, port links, gates,
// always_comb and always @* procedures without another effect): a member's
// rank is its place in a topological order of the logic, so a member that
// feeds another has the lower rank. A member whose sensitivity fires is not
// appended to the Active queue. It becomes pending at its rank, and the
// Active region runs the pending member of lowest rank before it takes
// anything from its queue. So logic settles in one sweep, each member at
// most once per set of settled inputs, before any other process reads it.
//
// A member's turn is a process turn like any other (limits, the check that
// ends it, deferred net updates), and its wake is today's wake: only the
// place it waits to run differs. The order is therefore no correctness
// property of the ranks. A member that a lower rank did not reach first is
// simply evaluated again when its input changes, as a process in the queue
// would be.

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

LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_comb_ranks_begin(const uint32_t* ranks, size_t count, uint32_t members) {
    llg_comb_t* comb = &g.comb;
    if (comb->members || !ranks || !members) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "combinational ranks registered twice or empty");
        abort();
    }
    size_t words = ((size_t)members + 63u) / 64u;
    comb->members = (llg_proc_t**)llg_checked_calloc(members, sizeof(*comb->members),
                                                     "combinational members");
    comb->pending = (uint64_t*)llg_checked_calloc(words, sizeof(*comb->pending),
                                                  "combinational pending set");
    comb->summary = (uint64_t*)llg_checked_calloc((words + 63u) / 64u, sizeof(*comb->summary),
                                                  "combinational pending summary");
    comb->count = members;
    comb->low = members;
    comb->startup_ranks = ranks;
    comb->startup_count = count;
    comb->startup_next = 0;
}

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
    comb->startup_ranks = NULL;
}

// The next startup process was spawned (NULL when the spawn failed): it takes
// the next entry of the model's table. Its first turn is already queued in
// spawn order (T0-D2); only later wakes go through the pending set.
static LLG_COLD LLG_OUTLYING void comb_startup_spawned(llg_proc_t* p) {
    llg_comb_t* comb = &g.comb;
    if (comb->startup_next >= comb->startup_count) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "more startup processes than combinational ranks");
        abort();
    }
    uint32_t entry = comb->startup_ranks[comb->startup_next++];
    uint32_t rank = entry & ~LLG_COMB_DIRECT;
    if (!rank || !p) return;
    if (rank > comb->count || comb->members[rank - 1]) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid combinational rank %" PRIu32, rank);
        abort();
    }
    p->comb_rank = rank;
    p->comb_direct = (entry & LLG_COMB_DIRECT) != 0;
    comb->members[rank - 1] = p;
}

static void comb_enqueue(llg_proc_t* p) {
    llg_comb_t* comb = &g.comb;
    uint32_t index = p->comb_rank - 1;
    uint32_t word = index >> 6;
    comb->pending[word] |= UINT64_C(1) << (index & 63u);
    comb->summary[word >> 6] |= UINT64_C(1) << (word & 63u);
    comb->pending_count++;
    if (index < comb->low) comb->low = index;
    p->region = LLG_REGION_ACTIVE;
    p->next_region = NULL;
    p->queued = LLG_QUEUED_COMB;
}

static void comb_clear(llg_comb_t* comb, uint32_t index) {
    uint32_t word = index >> 6;
    comb->pending[word] &= ~(UINT64_C(1) << (index & 63u));
    if (!comb->pending[word]) comb->summary[word >> 6] &= ~(UINT64_C(1) << (word & 63u));
    comb->pending_count--;
}

// The pending member of lowest rank; the caller has seen pending_count.
// `low` bounds the search from below: it only moves down when a member
// below it becomes pending, so a sweep over a cluster reads each word once.
static llg_proc_t* comb_take(void) {
    llg_comb_t* comb = &g.comb;
    uint32_t word = comb->low >> 6;
    // The first word may hold bits below `low` only if they are clear.
    if (!comb->pending[word]) {
        uint32_t group = word >> 6;
        uint64_t rest = comb->summary[group] & (UINT64_MAX << (word & 63u));
        while (!rest) rest = comb->summary[++group];
        word = (group << 6) + comb_lowest_bit(rest);
    }
    uint32_t index = (word << 6) + comb_lowest_bit(comb->pending[word]);
    comb_clear(comb, index);
    // Nothing is pending: the next member marked sets the bound.
    comb->low = comb->pending_count ? index + 1u : comb->count;
    llg_proc_t* p = comb->members[index];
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
// member whose registration ended, passes between them.

static int32_t comb_subscription(const llg_wait_subscription_t* node) {
    return node->wait && node->wait->proc && node->wait->proc->comb_state;
}

// Move the subscriptions of a member that just registered behind the other
// subscribers: in front of the first member's subscription, else to the end.
static LLG_COLD LLG_OUTLYING void comb_subscriptions_gather(llg_wait_retained_t* retained) {
    for (size_t i = 0; i < retained->n_subscriptions; i++) {
        llg_wait_subscription_t* node = &retained->subscriptions[i];
        *node->prev_link = node->next;
        if (node->next) node->next->prev_link = node->prev_link;
        llg_wait_subscription_t** slot = &node->source->head;
        while (*slot && !comb_subscription(*slot)) slot = &(*slot)->next;
        wait_subscription_insert(node, slot);
    }
}

// The first arm of a member registered an ordinary retained wait; keep it.
static LLG_COLD LLG_OUTLYING void comb_keep_registered(llg_proc_t* self) {
    if (self->wait_control != LLG_WAIT_EVENT ||
        self->wait.resume_region != LLG_REGION_ACTIVE)
        return;
    llg_wait_retained_t* retained = self->retained_wait;
    self->comb_state = LLG_COMB_ARMED;
    retained->comb_armed_at = g.change_serial;
    retained->comb_selected = 0;
    for (int32_t i = 0; i < retained->n; i++)
        if (retained->dependencies[i].width) retained->comb_selected = 1;
    comb_subscriptions_gather(retained);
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
    if (p->comb_state != LLG_COMB_ARMED || retained->comb_armed_at >= serial) return;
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

// A pending member leaves the set without running (kill, cleanup).
static LLG_COLD LLG_OUTLYING void comb_remove(llg_proc_t* p) {
    comb_clear(&g.comb, p->comb_rank - 1);
    if (!g.comb.pending_count) g.comb.low = g.comb.count;
    p->queued = 0;
}

// The record of a member is going away.
static LLG_COLD LLG_OUTLYING void comb_forget(llg_proc_t* p) {
    llg_comb_t* comb = &g.comb;
    if (p->queued == LLG_QUEUED_COMB) comb_remove(p);
    if (comb->members && comb->members[p->comb_rank - 1] == p)
        comb->members[p->comb_rank - 1] = NULL;
    p->comb_rank = 0;
}

static LLG_COLD LLG_OUTLYING void comb_release(void) {
    llg_comb_t* comb = &g.comb;
    free(comb->members);
    free(comb->pending);
    free(comb->summary);
    *comb = (llg_comb_t){0};
}
