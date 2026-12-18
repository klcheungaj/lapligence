
// ── fork/join (coroutine children) ────────────────────────────────────────────

static void llg_kill_proc_tree(llg_proc_t* p); // mutual recursion below

// `hold`: the process finished with live descendants and keeps its handle
// linked, with the process-owned reference, until they end (see "Holding
// descendants" below).
static LLG_WARM LLG_NOINLINE void process_handle_terminal(llg_proc_t* proc, int32_t status,
                                                          int32_t hold) {
    llg_process_handle_t* handle = proc ? proc->handle : NULL;
    if (!handle) return;
    proc->status = status;
    handle->status = status;
    if (!hold) {
        proc->handle = NULL;
        handle->proc = NULL;
    }
    // Process-await registrations use the same address index as signal waits.
    // Head insertion retains the previous global-list wake order.
    llg_wait_source_t* source = wait_source_find(handle);
    llg_wait_subscription_t cursor = {0};
    if (source) {
        cursor.source = source;
        wait_subscription_insert(&cursor, &source->head);
        llg_wait_t* wait;
        while ((wait = wait_source_next(&cursor)) != NULL)
            wake_proc(wait->proc);
        wait_subscription_unlink(&cursor);
    }
    // Drop the process-owned reference after all awaiters have been woken;
    // each awaiter holds its own reference until wake/cancellation.
    if (!hold) llg_process_release(handle);
}

// The process a handle controls, or NULL once it has terminated. A finished
// process that still holds live descendants keeps its handle linked for
// kill() alone (see "Holding descendants" below); every other method sees it
// terminated.
static llg_proc_t* process_handle_live(const llg_process_handle_t* handle) {
    llg_proc_t* proc = handle->proc;
    return proc && !proc->completed ? proc : NULL;
}

// Holding descendants (SV 9.6.3, 9.7): a finished process whose fork groups
// or held groups still contain live descendants or bound updates
// (bound_updates.c) stays reachable, so kill, disable and disable fork of an
// ancestor, and kill() through its handle, reach them.
// Its handle stays linked (process_handle_terminal); as a fork child it
// counts in its group's `holding`, and a group that ends with a nonzero
// count moves to the parent's `held_groups` instead of the zombie list.

// End the handle link of a finished process; return whether it held.
static int32_t proc_tree_unlink_handle(llg_proc_t* proc) {
    llg_process_handle_t* handle = proc->handle;
    if (!proc->completed || !handle) return 0;
    proc->handle = NULL;
    handle->proc = NULL;
    llg_process_release(handle);
    return 1;
}

static void held_group_link(llg_fork_group_t* grp) {
    grp->next_g = grp->parent->held_groups;
    if (grp->next_g) grp->next_g->prev_g = grp;
    grp->parent->held_groups = grp;
    g.held_group_count++;
}

static void held_group_unlink(llg_fork_group_t* grp) {
    if (grp->prev_g) grp->prev_g->next_g = grp->next_g;
    else grp->parent->held_groups = grp->next_g;
    if (grp->next_g) grp->next_g->prev_g = grp->prev_g;
    grp->prev_g = NULL;
    g.held_group_count--;
}

static void process_handle_shutdown(llg_proc_t* proc) {
    llg_process_handle_t* handle = proc ? proc->handle : NULL;
    if (!handle) return;
    proc->handle = NULL;
    proc->status = handle->status == LLG_PROCESS_FINISHED
                       ? LLG_PROCESS_FINISHED
                       : LLG_PROCESS_KILLED;
    handle->proc = NULL;
    if (handle->status != LLG_PROCESS_FINISHED)
        handle->status = LLG_PROCESS_KILLED;
    llg_process_release(handle);
}

static void release_killed_proc_resources(llg_proc_t* proc) {
    thread_event(proc, LLG_RT_THREAD_END);
    if (process_end_hook) process_end_hook(proc, 1);
    value_scopes_unwind(proc);
    activation_unwind_proc(proc);
    llg_frame_release(proc->frame);
    proc->frame = NULL;
    process_local_release_all(proc);
}

// Unlink a suspended or queued proc from every scheduler queue and retire its
// storage. Of the updates it has scheduled, those bound to it are gone
// (llg_kill_proc_groups) and the others commit (S09-D8). A named disable may
// cancel the executing coroutine; its destruction is deferred until the
// scheduler resumes.
static void llg_kill_proc(llg_proc_t* p, int32_t notify_parent) {
    if (!p || p->killed) return;
    p->killed = 1;
    // A finished process reached through an ancestor keeps FINISHED; its
    // descendants are already gone (llg_kill_proc_tree_internal).
    proc_tree_unlink_handle(p);
    release_program_process(p);
    p->suspended = 0;
    p->wake_pending = 0;
    mailbox_drop_delivery(p);

    llg_wait_t* w = &p->wait;
    if (w->kind != W_NONE) {
        if (w->kind == W_ASSERTION) {
            for (llg_concurrent_assertion_t* assertion = g.assertions; assertion;
                 assertion = assertion->next) {
                if (assertion->identity == w->payload.rare->assertion.identity &&
                    assertion->hot->kind == LLG_ASSERTION_EXPECT)
                    assertion->hot->expect_active = 0;
            }
        }
        remove_waiters_entry(w);
        if (w->kind == W_TIME) {
            remove_timed_entry(w);
            remove_inactive_entry(w);
        }
        if (w->kind == W_EVENT || w->kind == W_EVENT_ORDER ||
            w->kind == W_MIXED || w->kind == W_EXPR) {
            event_unlink(w);
        }
        if (w->kind == W_EVENT_TRIGGERED) event_triggered_unlink(w);
        if (w->kind == W_SEMAPHORE) semaphore_waiter_unlink(w);
        if (w->kind == W_MAILBOX_GET || w->kind == W_MAILBOX_PUT)
            mailbox_unlink_wait(w);
        wait_payload_release(w);
        g.wait_count -= p->deadlock_counted;
    }
    wait_retained_drop(p);
    remove_region_entry(p);

    llg_fork_group_t* parent_group = p->grp;
    if (parent_group) {
        p->fork_child->proc = NULL;
        p->fork_child = NULL;
        p->grp = NULL;
    }
    // A process may kill itself indirectly by killing an ancestor or its
    // program origin. Keep its live owners intact until generated code has
    // returned through the active C call chain; the scheduler reaps them at
    // the first safe boundary below.
    // A finished process released these at completion (proc_complete).
    if (p != llg_current() && !p->completed) release_killed_proc_resources(p);
    process_handle_terminal(p, LLG_PROCESS_KILLED, 0);
    if (notify_parent && parent_group && !parent_group->terminal)
        llg_fork_group_child_done(parent_group);
    unregister_proc(p);
    p->next_retired = g.retired_procs;
    g.retired_procs = p;
}

// The active coroutine's frames must survive until llg_co_run returns to the
// scheduler. Other cancelled or completed processes can be reclaimed after
// cancellation traversal, including within a long-running caller.
static LLG_HOT void reap_retired_procs(void) {
    llg_proc_t* current = llg_current();
    llg_proc_t** slot = &g.retired_procs;
    while (*slot) {
        llg_proc_t* proc = *slot;
        if (proc == current) {
            slot = &proc->next_retired;
            continue;
        }
        *slot = proc->next_retired;
        release_killed_proc_resources(proc);
        free_proc_record(proc);
    }
}

// Retire a completed top-level process (static, assertion action or detached
// spawn) once no runtime structure can reach its record or root frame, so
// repeatedly spawned processes do not accumulate until teardown. Fork children
// are reclaimed with their zombie groups, and the runner of the final
// procedures frees their records itself. Live join_none groups may still use
// the parent; fork_group_unlink retries when the last one detaches.
// Destruction waits for the next reap_retired_procs boundary, so callers may
// keep reading the record until then.
static LLG_HOT void proc_retire_completed(llg_proc_t* proc) {
    if (!proc || !proc->completed || proc->killed || proc->grp ||
        proc->fork_child || proc->queued || proc->wait.kind != W_NONE ||
        proc == g.stop_proc)
        return;
    // Unregistered records are final procedures, except delayed-call
    // carriers, which retire here like any completed top-level process.
    if (proc->registry_slot < 0 && !proc_is_delayed_call(proc)) return;
    if (proc->fork_groups || proc->held_groups) return;
    unregister_proc(proc);
    proc->next_retired = g.retired_procs;
    g.retired_procs = proc;
}

// A fork group of `p` ended or left its held list. Once a finished `p`
// holds no live descendant, unlink its handle and retire it or, as a fork
// child, release its hold on its group; a group that ended while held then
// leaves the parent's held list, which can end the parent's hold in turn.
// Natural completion paths only: kill paths detach whole subtrees instead.
static void proc_tree_released(llg_proc_t* p) {
    while (p && p->completed && !p->killed && !p->fork_groups && !p->held_groups) {
        int32_t held = proc_tree_unlink_handle(p);
        llg_fork_group_t* grp = p->grp;
        if (!grp) {
            proc_retire_completed(p);
            return;
        }
        if (!held || --grp->holding > 0 || !grp->terminal) return;
        p = grp->parent;
        held_group_unlink(grp);
        grp->next_g = g.zombie_groups;
        g.zombie_groups = grp;
    }
}

// Kill every child of the groups in list `grp` (and its descendants) and drop
// the updates bound to the process; the group structs go onto the zombie list.
static void llg_kill_group_list(llg_fork_group_t* grp) {
    while (grp) {
        llg_fork_group_t* next_g = grp->next_g;
        if (grp->join_kind == LLG_JOIN_UPDATE) {
            bound_update_drop(grp);
            grp = next_g;
            continue;
        }
        llg_fork_child_t* c = grp->children;
        while (c) {
            llg_fork_child_t* next_c = c->next;
            if (c->proc) {
                llg_kill_proc_tree_internal(c->proc, 0);
                c->proc = NULL; // freed inline; teardown skips it
            }
            c = next_c;
        }
        grp->remaining = 0;
        grp->terminal = 1;
        grp->prev_g = NULL;
        grp->next_g = g.zombie_groups;
        g.zombie_groups = grp;
        grp = next_g;
    }
}

// Kill every descendant of `p` (SV 9.6.3, 9.7): the children of its live
// groups and of the ended groups it holds for finished children with live
// descendants, and its bound updates. `p` itself is untouched — used by
// disable_fork, which kills only descendants. A killed `p` has none left, and
// its held-list slot may already link the retired list.
static void llg_kill_proc_groups(llg_proc_t* p) {
    if (p->killed) return;
    for (const llg_fork_group_t* grp = p->held_groups; grp; grp = grp->next_g)
        g.held_group_count--;
    llg_kill_group_list(p->fork_groups);
    llg_kill_group_list(p->held_groups);
    p->fork_groups = NULL;
    p->fork_groups_tail = NULL;
    p->pending_fork_groups = NULL;
    p->held_groups = NULL;
}

// Kill `p` and all of its descendants.
static void llg_kill_proc_tree(llg_proc_t* p) {
    llg_kill_proc_tree_internal(p, 1);
}

static void llg_kill_proc_tree_internal(llg_proc_t* p, int32_t notify_parent) {
    llg_kill_proc_groups(p);
    llg_kill_proc(p, notify_parent);
}

// End `p`, or the subprocesses a finished `p` left running: it stays FINISHED
// (SV 9.7).
static void process_end_tree(llg_proc_t* p) {
    if (p->completed) {
        llg_kill_proc_groups(p);
        proc_tree_released(p);
    } else {
        llg_kill_proc_tree(p);
    }
}

// Calling a process method through a null handle is a null object access
// (SV 8.4); like a null class handle access it ends the simulation.
static void process_handle_null(const char* method) {
    if (llg_rt_exiting()) return;
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "null process handle access: process::%s", method);
    llg_rt_mark_failed();
    llg_rt_fatal_typed(0, "null process handle access", NULL, 0, "", method);
}

llg_process_handle_t* llg_process_self(llg_proc_t* self) {
    llg_runtime_service_enter(self, "process::self");
    if (!self && g.static_init_phase) return llg_init_process_self();
    return self ? self->handle : NULL;
}

// Process control of the running static initialization (S13-D7) has no
// coroutine to act on: the call reports a run-time error and does nothing.
static int32_t init_process_control(const llg_process_handle_t* handle, const char* method) {
    if (!handle || !handle->init_rng) return 0;
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL,
            "process::%s of the process running static initialization is not supported (llg limitation)",
            method);
    llg_rt_mark_failed();
    return 1;
}

int32_t llg_process_status(const llg_process_handle_t* handle) {
    if (!handle) {
        process_handle_null("status");
        return LLG_PROCESS_KILLED;
    }
    // SV 9.7: RUNNING is "currently running (not in a blocking statement)". A
    // process that was woken still waits in its statement until its turn.
    if (handle->status == LLG_PROCESS_RUNNING) {
        const llg_proc_t* proc = process_handle_live(handle);
        if (proc && proc != g.current) return LLG_PROCESS_WAITING;
    }
    return handle->status;
}

void llg_process_retain(llg_process_handle_t* handle) {
    if (!handle) return;
    if (handle->refs == SIZE_MAX) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "process handle reference count overflow");
        abort();
    }
    handle->refs++;
}

LLG_WARM LLG_NOINLINE void llg_process_release(llg_process_handle_t* handle) {
    if (!handle) return;
    if (handle->refs == 0) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "process handle reference count underflow");
        abort();
    }
    handle->refs--;
    if (handle->refs != 0) return;
    process_handle_unlink(handle);
    free(handle);
}

llg_process_handle_t* llg_process_pin(llg_process_handle_t* handle) {
    if (!handle || handle->pinned) return handle;
    llg_process_retain(handle);
    handle->pinned = 1;
    return handle;
}

static llg_process_local_ref_t* process_local_find(llg_proc_t* proc,
                                                    llg_process_handle_t** slot) {
    for (llg_process_local_ref_t* local = proc ? proc->process_locals : NULL;
         local; local = local->next) {
        if (local->slot == slot) return local;
    }
    return NULL;
}

void llg_process_local_register(llg_process_handle_t** slot) {
    llg_proc_t* proc = llg_current();
    if (!proc || !slot || !region_can_mutate("process local registration")) return;
    llg_process_local_ref_t* local = process_local_find(proc, slot);
    if (local) {
        // A repeated declaration is a fresh automatic lifetime (for example,
        // an always-loop iteration). Drop the previous reference and clear
        // the caller's slot before a declaration initializer assigns again.
        llg_process_release(local->value);
        local->value = NULL;
        *slot = NULL;
        return;
    }
    local = (llg_process_local_ref_t*)llg_checked_calloc(
        1, sizeof(*local), "process local reference");
    local->slot = slot;
    local->next = proc->process_locals;
    proc->process_locals = local;
}

static void process_local_release_all(llg_proc_t* proc) {
    while (proc && proc->process_locals) {
        llg_process_local_ref_t* local = proc->process_locals;
        proc->process_locals = local->next;
        llg_process_release(local->value);
        free(local);
    }
}

static void process_assign_slot(llg_process_handle_t** target,
                                llg_process_handle_t* source) {
    if (source) llg_process_retain(source);
    if (*target) llg_process_release(*target);
    *target = source;
    llg_proc_t* proc = llg_current();
    llg_process_local_ref_t* local = process_local_find(proc, target);
    if (local) local->value = source;
}

void llg_process_assign(llg_process_handle_t** target,
                        llg_process_handle_t* source) {
    if (!target || !region_can_mutate("process handle write")) return;
    process_assign_slot(target, source);
}

// Hold a handle in an evaluation temporary. Unlike a store to a design
// variable this is legal in the read-only Postponed region (SV 4.4.2.9).
void llg_process_assign_temp(llg_process_handle_t** target,
                             llg_process_handle_t* source) {
    if (target) process_assign_slot(target, source);
}

void llg_process_kill(llg_proc_t* self, llg_process_handle_t* handle) {
    llg_runtime_service_enter(self, "process::kill");
    if (!handle) {
        process_handle_null("kill");
        return;
    }
    if (init_process_control(handle, "kill")) return;
    // A RUNNING process without a live record ended the run (proc_complete).
    if (handle->status == LLG_PROCESS_RUNNING && !process_handle_live(handle))
        handle->status = LLG_PROCESS_KILLED;
    if (!handle->proc || !region_can_mutate("process control")) return;
    process_end_tree(handle->proc);
    service_program_completions();
    reap_retired_procs();
    if (self && self->killed)
        self->chain.exiting = LLG_EXIT_ABANDON;
    else if (g.finish && self)
        self->chain.exiting = LLG_EXIT_COMPLETE;
}

llg_co_arm_t llg_arm_process_suspend(llg_proc_t* self,
                                     llg_process_handle_t* handle) {
    llg_runtime_service_enter(self, "process::suspend");
    if (!handle) {
        process_handle_null("suspend");
        return self && self->chain.exiting ? LLG_CO_ARM_EXIT : LLG_CO_ARM_READY;
    }
    if (init_process_control(handle, "suspend")) return LLG_CO_ARM_READY;
    llg_proc_t* target = process_handle_live(handle);
    if (!target || !region_can_mutate("process suspension"))
        return LLG_CO_ARM_READY;
    if (target->suspended || target->killed || target->completed)
        return LLG_CO_ARM_READY;
    target->suspended = 1;
    target->wake_pending = 0;
    remove_region_entry(target);
    process_status_set(target, LLG_PROCESS_SUSPENDED);
    // A suspended semaphore or mailbox waiter keeps its place in the queue
    // and stays a candidate (AB-N1): a grant or message reaching it while
    // suspended leaves a pending wake that resume() schedules.
    if (target == self) {
        // Suspending is a blocking control for join_none eligibility, but the
        // wait itself is represented by the stable handle state rather than a
        // second scheduler waiter.
        start_pending_fork_children(target);
        return LLG_CO_ARM_SUSPEND;
    }
    return LLG_CO_ARM_READY;
}

void llg_process_resume(llg_proc_t* self, llg_process_handle_t* handle) {
    llg_runtime_service_enter(self, "process::resume");
    if (!handle) {
        process_handle_null("resume");
        return;
    }
    if (init_process_control(handle, "resume")) return;
    llg_proc_t* target = process_handle_live(handle);
    if (!target || !region_can_mutate("process resumption")) return;
    if (!target->suspended || target->killed || target->completed) return;
    target->suspended = 0;
    if (target->wait.kind != W_NONE) {
        // SV 9.7: the process is resensitized to its event expression or
        // keeps waiting for its condition; the registration is still live.
        // A process that evaluates its event expression itself must take
        // its armed values again when it withheld an occurrence.
        if (target->wait_control == LLG_WAIT_EVENT_REFRESH && target->wait_missed) {
            target->wait_refreshed = 1;
            wake_proc(target);
            return;
        }
        process_status_set(target, LLG_PROCESS_WAITING);
        return;
    }
    if (target->wake_pending) target->wake_pending = 0;
    process_status_set(target, LLG_PROCESS_RUNNING);
    enqueue_region(target, target->region);
}

llg_co_arm_t llg_arm_process_await(llg_proc_t* self,
                                   llg_process_handle_t* handle) {
    llg_runtime_service_enter(self, "process::await");
    if (!handle) {
        process_handle_null("await");
        return self && self->chain.exiting ? LLG_CO_ARM_EXIT : LLG_CO_ARM_READY;
    }
    if (!self || !region_can_mutate("process await scheduling"))
        return LLG_CO_ARM_READY;
    if (handle->proc == self) {
        // SV 9.7: a process cannot wait for its own completion.
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "process::await called on the current process");
        llg_rt_mark_failed();
        llg_rt_fatal_typed(0, "process::await called on the current process",
                           NULL, 0, "", "process::await");
        return self->chain.exiting ? LLG_CO_ARM_EXIT : LLG_CO_ARM_READY;
    }
    if (!process_handle_live(handle)) return LLG_CO_ARM_READY;
    llg_wait_t* wait = &self->wait;
    wait->kind = W_PROCESS;
    wait->resume_region = region_is_reactive(self->region)
                              ? LLG_REGION_REACTIVE
                              : LLG_REGION_ACTIVE;
    wait_rare_allocate(wait, "process await payload")->process.target = handle;
    llg_process_retain(handle);
    register_wait();
    start_pending_fork_children(self);
    return LLG_CO_ARM_SUSPEND;
}

// Random-stream methods of an arbitrary process handle (SV 18.14). A
// terminated process no longer owns a stream; the call reports an error and
// leaves every other stream untouched.
static llg_rng_state_t* process_handle_rng(const llg_process_handle_t* handle,
                                           const char* method) {
    if (!handle) {
        process_handle_null(method);
        return NULL;
    }
    if (handle->init_rng) return handle->init_rng;
    llg_proc_t* proc = process_handle_live(handle);
    if (!proc) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "random runtime: process::%s on a terminated process", method);
        llg_last_failure = 1;
        return NULL;
    }
    return &proc->rng;
}

void llg_process_handle_srandom(llg_process_handle_t* handle, sv4_t seed) {
    llg_rng_state_t* rng = process_handle_rng(handle, "srandom");
    if (!rng) return;
    llg_rng_state_seed(rng, llg_rng_argument(seed));
}

llg_string_t llg_process_handle_get_randstate(llg_process_handle_t* handle) {
    llg_rng_state_t* rng = process_handle_rng(handle, "get_randstate");
    return rng ? llg_rng_state_get(rng) : llg_string_bytes("", 0);
}

int32_t llg_process_handle_set_randstate(llg_process_handle_t* handle,
                                     llg_string_t state) {
    llg_rng_state_t* rng = process_handle_rng(handle, "set_randstate");
    int32_t ok = rng && llg_rng_state_set(rng, &state);
    if (rng && !ok) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "random runtime: invalid randstate string");
        llg_last_failure = 1;
    }
    llg_string_destroy(&state);
    return ok;
}

llg_semaphore_t* llg_semaphore_new(sv4_t key_count) {
    uint64_t keys = 0;
    if (!semaphore_key_count(key_count, &keys)) return NULL;
    llg_semaphore_t* semaphore = (llg_semaphore_t*)llg_checked_calloc(
        1, sizeof(*semaphore), "semaphore");
    semaphore->available = keys;
    semaphore->next_all = g.semaphores;
    g.semaphores = semaphore;
    return semaphore;
}

void llg_semaphore_put(llg_semaphore_t* semaphore, sv4_t key_count) {
    receiver_given(semaphore);
    if (!region_can_mutate("semaphore put")) return;
    uint64_t keys = 0;
    if (!semaphore_key_count(key_count, &keys) || keys == 0) return;
    if (keys > UINT64_MAX - semaphore->available) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "semaphore key count overflow in put");
        llg_last_failure = 1;
        g.finish = 1;
        return;
    }
    semaphore->available += keys;
    semaphore_wake_available(semaphore);
}

llg_co_arm_t llg_arm_semaphore_get(llg_proc_t* self,
                                   llg_semaphore_t* semaphore,
                                   sv4_t key_count) {
    llg_runtime_service_enter(self, "semaphore::get");
    if (!region_can_mutate("semaphore get")) return LLG_CO_ARM_READY;
    if (!semaphore) return LLG_CO_ARM_EXIT;
    if (!self) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "semaphore get requested outside a simulation process");
        llg_last_failure = 1;
        g.finish = 1;
        return LLG_CO_ARM_READY;
    }
    uint64_t keys = 0;
    if (!semaphore_key_count(key_count, &keys) || keys == 0)
        return LLG_CO_ARM_READY;
    // Every queued request needs more keys than are available, so a request
    // that fits is served at once, behind none of them (AB-N4).
    if (semaphore->available >= keys) {
        semaphore->available -= keys;
        return LLG_CO_ARM_READY;
    }

    llg_wait_t* wait = &self->wait;
    llg_semaphore_wait_t* node = (llg_semaphore_wait_t*)llg_checked_calloc(
        1, sizeof(*node), "semaphore waiter");
    node->owner = semaphore;
    node->proc = self;
    node->keys = keys;
    if (semaphore->wait_tail) {
        semaphore->wait_tail->next = node;
    } else {
        semaphore->wait_head = node;
    }
    semaphore->wait_tail = node;
    wait->kind = W_SEMAPHORE;
    wait->resume_region = region_is_reactive(self->region)
                              ? LLG_REGION_REACTIVE
                              : LLG_REGION_ACTIVE;
    llg_wait_semaphore_payload_t* payload =
        &wait_rare_allocate(wait, "semaphore wait payload")->semaphore;
    payload->semaphore = semaphore;
    payload->waiter = node;
    payload->keys = keys;
    process_status_set(self, LLG_PROCESS_WAITING);
    register_wait();
    start_pending_fork_children(self);
    return LLG_CO_ARM_SUSPEND;
}

int32_t llg_semaphore_try_get(llg_semaphore_t* semaphore, sv4_t key_count) {
    receiver_given(semaphore);
    if (!region_can_mutate("semaphore try_get")) return 0;
    uint64_t keys = 0;
    if (!semaphore_key_count(key_count, &keys)) return 0;
    if (keys == 0) return 1;
    // As in get: no queued request fits the available keys (AB-N4).
    if (semaphore->available < keys) return 0;
    semaphore->available -= keys;
    return 1;
}
