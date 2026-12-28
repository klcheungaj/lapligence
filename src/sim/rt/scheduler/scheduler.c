
static void report_zero_delay_loop(void) {
    const char* where = g.last_process_name ? g.last_process_name : "<scheduler>";
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "zero-delay loop detected at time %llu in process `%s` (scheduler pass limit %llu)", (unsigned long long)g.now, where, (unsigned long long)g.zero_loop_limit);
    llg_last_failure = 1;
    g.finish = 1;
}

// The step loop asks regions, one at a time or a run of them, whether they
// have work. Queued processes answer from one word (g.queued_regions, kept
// where queues change: wait_queues.c), pending combinational members belong
// to Active, and region callbacks are scanned only when the earliest one is
// due now (the list is sorted by time). Region callbacks, inertial updates
// and switch work are rare: one word (g.rare_work) says whether any may
// exist, so a step without them tests that word instead of each. Delayed
// NBAs join the queues when time advances to them (step_advanced).
#define REGION_BIT(region) ((uint32_t)1u << (region))
// Regions `low` through `high`, both included.
#define REGION_SPAN(low, high) ((((uint32_t)2u << (high)) - 1u) & ~(REGION_BIT(low) - 1u))

static LLG_NOINLINE int32_t callbacks_due_between(llg_region_t low, llg_region_t high) {
    for (llg_region_callback_t* entry = g.callbacks; entry; entry = entry->next) {
        if (entry->time > g.now) break;
        if (entry->time == g.now && entry->region >= low && entry->region <= high) return 1;
    }
    return 0;
}

static LLG_HOT inline int32_t regions_pending(llg_region_t low, llg_region_t high) {
    return (g.queued_regions & REGION_SPAN(low, high)) != 0 ||
           (low <= LLG_REGION_ACTIVE && LLG_REGION_ACTIVE <= high && g.comb.ready) ||
           (LLG_CO_UNLIKELY(g.rare_work != 0) && g.callbacks != NULL &&
            g.callbacks->time <= g.now && callbacks_due_between(low, high));
}

// Switch work held for the first region that may update nets.
static inline int32_t step_switches_pending(void) {
    return LLG_CO_UNLIKELY(g.rare_work != 0) && switches_pending();
}

static llg_region_callback_t* take_region_callback(llg_region_t region) {
    if (LLG_CO_LIKELY(!g.callbacks)) return NULL;
    llg_region_callback_t** slot = &g.callbacks;
    while (*slot && (*slot)->time <= g.now) {
        llg_region_callback_t* entry = *slot;
        if (entry->time == g.now && entry->region == region) {
            *slot = entry->next;
            entry->next = NULL;
            return entry;
        }
        slot = &entry->next;
    }
    return NULL;
}

static inline int32_t region_pending(llg_region_t region) {
    return regions_pending(region, region);
}

static LLG_HOT LLG_NOINLINE int32_t drain_region_queue(llg_region_t region) {
    g.current_region = region;
    while (!g.finish) {
        llg_region_callback_t* callback = take_region_callback(region);
        // Pending combinational members run before the queue (T1-D15): the
        // turn of their carrier evaluates them.
        llg_proc_t* process = callback ? NULL
            : region == LLG_REGION_ACTIVE && g.comb.ready ? g.comb.carrier
            : dequeue_region(region);
        if (!callback && !process) {
            // Deferred net updates may wake more work in this region; a flush
            // that found none leaves none for the exit below.
            if (llg_net_flush_deferred()) continue;
            return !g.finish && !g.suspended;
        }
        if (!consume_limit(&g.region_passes, g.zero_loop_limit)) {
            free(callback);
            report_zero_delay_loop();
            return 0;
        }
        if (callback) {
            llg_region_callback_fn fn = callback->callback;
            void* data = callback->data;
            free(callback);
            fn(data);
            if (LLG_CO_UNLIKELY(llg_gc_pending)) gc_safe_point();
        } else {
            g.last_process_name = process->name;
            if (LLG_CO_UNLIKELY(process->deferred_flush | process->vpi_enter)) {
                if (process->deferred_flush) deferred_resume_flush(process);
                if (process->vpi_enter) thread_event(process, LLG_RT_THREAD_ENTER);
            }
            process->region = region;
            g.current = process;
            g.process_turn_active = 1;
            net_defer_active = 1;
            change_defer_active = 1;
            llg_co_status_t status = llg_co_run(&process->chain);
            change_defer_active = 0;
            g.process_turn_active = 0;
            g.current = NULL;
            // The check ends the turn: net updates its consumers make (force
            // targets, switch controls) are deferred like those of the turn.
            change_check();
            net_defer_active = 0;
            if (status == LLG_CO_DONE ||
                (status == LLG_CO_EXIT &&
                 process->chain.exiting == LLG_EXIT_COMPLETE)) {
                proc_complete(process);
                proc_retire_completed(process);
            } else if (status == LLG_CO_CALLED) {
                llg_msg(LLG_MSG_INTERNAL, NULL, "coroutine anchor escaped llg_co_run");
                abort();
            }
            if (g.deferred_stop) {
                g.deferred_stop = 0;
                g.stop_proc = NULL;
                g.stop_region = region;
                g.suspended = 1;
            }
            reap_retired_procs();
            if (LLG_CO_UNLIKELY(llg_gc_pending)) gc_safe_point();
        }
        if (g.suspended) {
            if (g.stop_policy == LLG_STOP_POLICY_RESUME) {
                // The llg CLI is noninteractive. Its default policy resumes
                // the exact coroutine continuation in the same time slot,
                // while retaining all other queued work and state.
                if (!resume_stopped_process()) break;
            } else {
                break;
            }
        }
    }
    llg_net_flush_deferred();
    return !g.finish && !g.suspended;
}

#ifdef LLG_CO_DEBUG
// What a skipped region's drain would have found: no process, callback or
// member to run, and no deferred net or switch work to flush on the way out.
static void region_skip_check(llg_region_t region) {
    int32_t callback = 0;
    for (llg_region_callback_t* entry = g.callbacks; entry && entry->time <= g.now;
         entry = entry->next)
        callback |= entry->time == g.now && entry->region == region;
    if (g.process_queues[region].head || callback ||
        (region == LLG_REGION_ACTIVE && g.comb.ready) || net_deferred_count ||
        switches_pending()) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "region %s skipped with work queued", llg_region_name(region));
        abort();
    }
    if (!g.rare_work && (g.callbacks || g.inertial_pending || switches_pending())) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "rare-work summary clear with work queued");
        abort();
    }
    for (int32_t i = 0; i < LLG_REGION_COUNT; i++) {
        if ((((g.queued_regions >> i) & 1u) != 0) != (g.process_queues[i].head != NULL)) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "queued-region summary differs from the %s queue", llg_region_name((llg_region_t)i));
            abort();
        }
    }
}
#endif

// Run `region`'s queue, or, when it has nothing to run, only make it current
// as the drain would: the drain's net and switch flush has work outside a
// drain only while switch networks hold it for the first mutable region.
static LLG_HOT inline int32_t run_region_queue(llg_region_t region) {
    if (LLG_CO_LIKELY(!region_pending(region) && !step_switches_pending())) {
#ifdef LLG_CO_DEBUG
        region_skip_check(region);
#endif
        g.current_region = region;
        return !g.finish && !g.suspended;
    }
    return drain_region_queue(region);
}

// Commit every inertial update due now in `region` as one batch, each still
// one pass of the zero-delay limit. Nets defer (scheduler/nets.c, "Deferred
// net updates") and publish once when the batch ends, before any process the
// updates woke runs; 0 when the limit stops the run.
static int32_t commit_inertial_batch(llg_region_t region) {
    int32_t ok = 1;
    net_defer_active = 1;
    do {
        g.current_region = region;
        if (!consume_limit(&g.region_passes, g.zero_loop_limit)) {
            ok = 0;
            break;
        }
        commit_inertial(region);
    } while (!g.finish && inertial_ready(region));
    net_defer_active = 0;
    llg_net_flush_deferred();
    if (!ok) report_zero_delay_loop();
    return ok;
}

static void wake_zero_waits(llg_region_t region) {
    llg_wait_queue_t* queue = &g.zero_waits[region];
    llg_wait_t* wait = queue->head;
    queue->head = NULL;
    queue->tail = NULL;
    while (wait) {
        llg_wait_t* next = wait->payload.timer.region_next;
        wait->payload.timer.region_next = NULL;
        wake_proc(wait->proc);
        wait = next;
    }
}

static inline int32_t design_pending(void) {
    return regions_pending(LLG_REGION_ACTIVE, LLG_REGION_POST_NBA_PLI) ||
           g.zero_waits[LLG_REGION_INACTIVE].head != NULL ||
           inertial_ready(LLG_REGION_ACTIVE) || nba_due(LLG_REGION_NBA);
}

static LLG_HOT inline int32_t reactive_pending(void) {
    return regions_pending(LLG_REGION_REACTIVE, LLG_REGION_POST_RE_NBA_PLI) ||
           g.zero_waits[LLG_REGION_RE_INACTIVE].head != NULL ||
           inertial_ready(LLG_REGION_REACTIVE) || nba_due(LLG_REGION_RE_NBA);
}

static LLG_HOT int32_t drain_design_set(void) {
    for (;;) {
        while (!g.finish &&
               (region_pending(LLG_REGION_ACTIVE) ||
                inertial_ready(LLG_REGION_ACTIVE))) {
            if (inertial_ready(LLG_REGION_ACTIVE)) {
                if (!commit_inertial_batch(LLG_REGION_ACTIVE)) return 0;
            } else if (!run_region_queue(LLG_REGION_ACTIVE)) {
                return 0;
            }
        }
        if (g.finish) return 0;
        if (g.zero_waits[LLG_REGION_INACTIVE].head ||
            region_pending(LLG_REGION_INACTIVE)) {
            if (g.zero_waits[LLG_REGION_INACTIVE].head)
                wake_zero_waits(LLG_REGION_INACTIVE);
            if (!run_region_queue(LLG_REGION_INACTIVE)) return 0;
            continue;
        }
        break;
    }
    return 1;
}

// Earlier-phase work enabled by a callback precedes the next phase. NBA
// batches themselves retain issue order before another Active iteration.
static inline int32_t design_pending_before(llg_region_t stop) {
    return regions_pending(LLG_REGION_ACTIVE, (llg_region_t)(stop - 1)) ||
           g.zero_waits[LLG_REGION_INACTIVE].head != NULL ||
           inertial_ready(LLG_REGION_ACTIVE) ||
           (stop > LLG_REGION_NBA && nba_due(LLG_REGION_NBA));
}

static LLG_HOT int32_t run_design_set(void) {
    for (;;) {
        if (!drain_design_set()) return 0;
        if (!run_region_queue(LLG_REGION_PRE_NBA_PLI)) return 0;
        if (design_pending_before(LLG_REGION_PRE_NBA_PLI)) continue;
        if (!run_region_queue(LLG_REGION_PRE_NBA)) return 0;
        if (design_pending_before(LLG_REGION_PRE_NBA)) continue;
        if (!run_region_queue(LLG_REGION_NBA)) return 0;
        if (nba_due(LLG_REGION_NBA)) {
            g.current_region = LLG_REGION_NBA;
            if (!consume_limit(&g.region_passes, g.zero_loop_limit)) {
                report_zero_delay_loop();
                return 0;
            }
            commit_nbas(LLG_REGION_NBA);
        }
        if (g.finish) return 0;
        if (design_pending_before(LLG_REGION_NBA)) continue;
        if (!run_region_queue(LLG_REGION_POST_NBA)) return 0;
        if (design_pending_before(LLG_REGION_POST_NBA)) continue;
        if (!run_region_queue(LLG_REGION_POST_NBA_PLI)) return 0;
        process_zombie_groups();
        if (!design_pending()) return 1;
    }
}

// Observed work enabled after the design set reached its fixed point: an
// assertion clock edge produced by the reactive set, or a queued Observed
// process/callback.
static inline int32_t observed_pending(void) {
    // A pending procedural concurrent assertion instance matures only in
    // Observed (SV 16.15.6), also when a reactive process queued it.
    // A write after the last Observed pass can raise an asynchronous abort
    // condition, which is checked there.
    return g.assertion_edges_pending || g.procedural_pending_live || g.property_async_pending ||
           regions_pending(LLG_REGION_PRE_OBSERVED_PLI, LLG_REGION_POST_OBSERVED_PLI);
}

// The sets after the design set are usually empty. A set whose regions hold
// no work and whose own steps (checker variables, assertions, deferred
// reports, zombie fork groups, monitors and strobes) have none would only
// make each of its regions current, so it does that at once; the tests read
// what those steps test first.
static inline int32_t sets_may_run(void) {
    return !g.finish && !g.suspended && !step_switches_pending();
}

// Make `high` current after skipping `low` through `high`.
static inline void skip_regions(llg_region_t low, llg_region_t high) {
#ifdef LLG_CO_DEBUG
    for (llg_region_t region = low; region <= high; region++) region_skip_check(region);
#else
    (void)low;
#endif
    g.current_region = high;
}

static LLG_HOT int32_t run_observed_set(void) {
    if (LLG_CO_LIKELY(sets_may_run() && !g.free_sets && !g.assertions &&
                      !g.assertion_events.count && deferred_flush_idle() &&
                      !regions_pending(LLG_REGION_PRE_OBSERVED_PLI,
                                       LLG_REGION_POST_OBSERVED_PLI))) {
        skip_regions(LLG_REGION_PRE_OBSERVED_PLI, LLG_REGION_POST_OBSERVED_PLI);
        return 1;
    }
    // Active free checker variables are solved "when an implementation is
    // about to begin the Observed region" (IEEE 1800-2009 17.7.2).
    if (g.free_sets) {
        solve_free_variables();
        if (g.finish) return 0;
    }
    if (!run_region_queue(LLG_REGION_PRE_OBSERVED_PLI)) return 0;
    if (!run_region_queue(LLG_REGION_PRE_OBSERVED)) return 0;
    if (!run_region_queue(LLG_REGION_OBSERVED)) return 0;
    // Without a registered concurrent assertion the pass has no work: its
    // procedural instances, property programs and clock edges all belong to
    // registered assertions, and its event queue flushes only when non-empty.
    if (LLG_CO_UNLIKELY(g.assertions != NULL || g.assertion_events.count)) {
        if (!run_concurrent_assertions()) return 0;
    } else if (g.finish) {
        return 0;
    }
    flush_deferred_assertions();
    if (g.finish) return 0;
    if (!run_region_queue(LLG_REGION_POST_OBSERVED)) return 0;
    return run_region_queue(LLG_REGION_POST_OBSERVED_PLI);
}

static inline int32_t deferred_reactive_flush_due(void) {
    return g.deferred_pending_live > g.procedural_pending_live ||
           (g.deferred_pending.count && !g.procedural_pending_live);
}

static LLG_HOT int32_t drain_reactive_set(void) {
    for (;;) {
        while (!g.finish &&
               (region_pending(LLG_REGION_REACTIVE) ||
                inertial_ready(LLG_REGION_REACTIVE))) {
            if (inertial_ready(LLG_REGION_REACTIVE)) {
                if (!commit_inertial_batch(LLG_REGION_REACTIVE)) return 0;
            } else if (!run_region_queue(LLG_REGION_REACTIVE)) {
                return 0;
            }
        }
        if (g.finish) return 0;
        // A deferred assertion can itself be evaluated by a Reactive
        // callback. Keep that newly coalesced report in the same Reactive
        // fixed-point pass, after the current queue has drained.
        if (deferred_reactive_flush_due()) {
            flush_deferred_assertions();
            if (g.finish) return 0;
            continue;
        }
        if (g.zero_waits[LLG_REGION_RE_INACTIVE].head ||
            region_pending(LLG_REGION_RE_INACTIVE)) {
            if (g.zero_waits[LLG_REGION_RE_INACTIVE].head)
                wake_zero_waits(LLG_REGION_RE_INACTIVE);
            if (!run_region_queue(LLG_REGION_RE_INACTIVE)) return 0;
            continue;
        }
        break;
    }
    return 1;
}

static inline int32_t reactive_pending_before(llg_region_t stop) {
    return regions_pending(LLG_REGION_REACTIVE, (llg_region_t)(stop - 1)) ||
           g.zero_waits[LLG_REGION_RE_INACTIVE].head != NULL ||
           inertial_ready(LLG_REGION_REACTIVE) ||
           (stop > LLG_REGION_RE_NBA && nba_due(LLG_REGION_RE_NBA));
}

static LLG_HOT int32_t run_reactive_set(void) {
    if (LLG_CO_LIKELY(sets_may_run() && !reactive_pending() &&
                      !deferred_reactive_flush_due() && !g.zombie_groups)) {
        skip_regions(LLG_REGION_REACTIVE, LLG_REGION_POST_RE_NBA_PLI);
        return 1;
    }
    // Exhaust the reactive set before returning to newly enabled design work
    // (IEEE 1800-2009 4.5).
    for (;;) {
        if (!drain_reactive_set()) return 0;
        if (!run_region_queue(LLG_REGION_PRE_RE_NBA_PLI)) return 0;
        if (reactive_pending_before(LLG_REGION_PRE_RE_NBA_PLI)) continue;
        if (!run_region_queue(LLG_REGION_PRE_RE_NBA)) return 0;
        if (reactive_pending_before(LLG_REGION_PRE_RE_NBA)) continue;
        if (!run_region_queue(LLG_REGION_RE_NBA)) return 0;
        if (nba_due(LLG_REGION_RE_NBA)) {
            g.current_region = LLG_REGION_RE_NBA;
            if (!consume_limit(&g.region_passes, g.zero_loop_limit)) {
                report_zero_delay_loop();
                return 0;
            }
            commit_nbas(LLG_REGION_RE_NBA);
        }
        if (g.finish) return 0;
        if (reactive_pending_before(LLG_REGION_RE_NBA)) continue;
        if (!run_region_queue(LLG_REGION_POST_RE_NBA)) return 0;
        if (reactive_pending_before(LLG_REGION_POST_RE_NBA)) continue;
        if (!run_region_queue(LLG_REGION_POST_RE_NBA_PLI)) return 0;
        process_zombie_groups();
        if (!reactive_pending()) return 1;
    }
}

static LLG_HOT int32_t run_pre_postponed_set(void) {
    if (LLG_CO_LIKELY(sets_may_run() &&
                      !regions_pending(LLG_REGION_PRE_POSTPONED_PLI, LLG_REGION_PRE_POSTPONED))) {
        skip_regions(LLG_REGION_PRE_POSTPONED_PLI, LLG_REGION_PRE_POSTPONED);
        return 1;
    }
    if (!run_region_queue(LLG_REGION_PRE_POSTPONED_PLI)) return 0;
    return run_region_queue(LLG_REGION_PRE_POSTPONED);
}

static LLG_HOT int32_t run_postponed_set(void) {
    if (LLG_CO_LIKELY(sets_may_run() && postponed_reports_idle() &&
                      !regions_pending(LLG_REGION_POSTPONED, LLG_REGION_POSTPONED_PLI))) {
        skip_regions(LLG_REGION_POSTPONED, LLG_REGION_POSTPONED_PLI);
        return 1;
    }
    if (!run_region_queue(LLG_REGION_POSTPONED)) return 0;
    g.current_region = LLG_REGION_POSTPONED;
    g.private_evaluation = 1;
    // Monitors report before strobes (decision S25-D6).
    check_monitors();
    if (!g.finish) flush_strobes();
    g.private_evaluation = 0;
    if (g.finish) return 0;
    return run_region_queue(LLG_REGION_POSTPONED_PLI);
}

// ── final blocks (see llg_rt.h) ─────────────────────────────────────────────

void llg_spawn_final(void (*fn)(void), const char* name) {
    if (llg_n_finals == INT_MAX) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "final block registry size overflow");
        abort();
    }
    finals_reserve(llg_n_finals + 1);
    llg_finals[llg_n_finals].fn = fn;
    llg_finals[llg_n_finals].name = name;
    llg_n_finals++;
}

// Whether final procedures follow the run that is ending.
static int32_t finals_follow_run(void) {
    return llg_n_finals != 0 && !llg_last_config_error && !llg_skip_final_procedures;
}

// The processes of an ended run never run again: nothing a final procedure
// writes or triggers is compared with, or evaluated for, their conditions.
// Only a mailbox or semaphore waiter stays queued, since the message or the
// keys it takes are gone from the object whether or not it resumes (CS-D6).
static void end_process_waits(void) {
    for (int32_t i = 0; i < g.n_procs; i++) {
        llg_wait_t* wait = g.all_procs[i] ? &g.all_procs[i]->wait : NULL;
        if (!wait || wait->kind == W_SEMAPHORE || wait->kind == W_MAILBOX_GET ||
            wait->kind == W_MAILBOX_PUT)
            continue;
        remove_waiters_entry(wait);
        event_unlink(wait);
        event_triggered_unlink(wait);
    }
}

void llg_rt_run_finals(void) {
    // `$stop` is a resumable scheduler suspension, not a simulation exit.
    // Do not run final procedures while an embedding has intentionally
    // returned control to its caller under the EXIT policy.
    if (llg_n_finals == 0 || g.suspended) return;
    if (!finals_follow_run()) {
        finals_release();
        llg_n_finals = 0;
        return;
    }
    // The $finish that ended the run must not read as a $finish inside a
    // final procedure.
    g.finish = 0;
    g.current_region = LLG_REGION_POSTPONED;
    llg_in_finals = 1;
    end_process_waits();
    for (int32_t i = 0; i < llg_n_finals; i++) {
        llg_proc_t* process = llg_checked_calloc(1, sizeof(*process), "final procedure");
        process->name = llg_finals[i].name;
        process->handle = process_handle_new(process);
        process->status = LLG_PROCESS_RUNNING;
        process->budget_time = g.now;
        process->region = LLG_REGION_POSTPONED;
        process->chain.owner = process;
        register_proc(process);
        g.current = process;
        llg_finals[i].fn();
        // A final procedure is never suspended and no Observed region
        // follows it; its deferred reports execute when it returns (llg
        // policy S36-D4).
        run_deferred_assertions_now();
        g.current = NULL;
        if (process->wait.kind != W_NONE) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "final block `%s` suspended on a wait (timing controls are rejected by codegen)", process->name ? process->name : "final");
            abort();
        }
        if (process->killed) {
            // It ended its own process (9.7); the kill retired the record.
            reap_retired_procs();
        } else {
            proc_complete(process);
            unregister_proc(process);
            free_proc_record(process);
        }
        // Finals permit function statements only. Codegen rejects NBAs,
        // deferred output tasks, waits, and forks, so no scheduler region is
        // run between these sequential zero-time calls.
        if (g.finish) break;
    }
    llg_in_finals = 0;
    llg_rt_cleanup();
    finals_release();
    llg_n_finals = 0;
}

/* Settle property attempts still pending at the end of simulation and run
 * the failure actions this reports in a Reactive pass without advancing time
 * (llg decision S38-D1). Reactive work already queued when the run stopped
 * stays abandoned, as after any $finish; an action that suspends does not
 * resume. Runs only after a normal end, not after a runtime error. */
static void run_end_of_simulation_assertions(void) {
    if (llg_last_failure) return;
    int32_t saved_finish = g.finish;
    llg_proc_queue_t abandoned = g.process_queues[LLG_REGION_REACTIVE];
    g.process_queues[LLG_REGION_REACTIVE].head = NULL;
    g.process_queues[LLG_REGION_REACTIVE].tail = NULL;
    region_queue_note(LLG_REGION_REACTIVE);
    g.finish = 0;
    assertion_events_enter();
    int32_t reported = settle_property_attempts_at_end();
    assertion_events_leave();
    if (reported && !g.finish) (void)run_region_queue(LLG_REGION_REACTIVE);
    llg_proc_queue_t* queue = &g.process_queues[LLG_REGION_REACTIVE];
    if (abandoned.head) {
        if (queue->tail) queue->tail->next_region = abandoned.head;
        else queue->head = abandoned.head;
        queue->tail = abandoned.tail;
        region_queue_note(LLG_REGION_REACTIVE);
    }
    g.finish = saved_finish || g.finish;
}

// Time has advanced to g.now: the delayed NBAs due now join the queues, the
// only place they can (a delayed NBA is always due later than its issue), and
// the rare-work word drops what has drained.
static LLG_HOT void step_advanced(void) {
    promote_delayed_nbas();
    g.rare_work = g.callbacks != NULL || g.inertial_pending != NULL || switches_pending();
}

static void (*time_slot_hook)(void);

void llg_time_slot_hook(void (*hook)(void)) { time_slot_hook = hook; }

int32_t llg_rt_running(void) { return g.running; }

LLG_HOT void llg_rt_run(void) {
    if (g.config_error) {
        llg_rt_cleanup();
        return;
    }
    // A caller must explicitly acknowledge an EXIT-policy stop before the
    // scheduler can advance. This keeps future queues and the suspended
    // coroutine untouched when an embedding probes the runtime again.
    if (g.suspended) return;
    g.static_init_phase = 0;
    // Final procedures follow a $finish (SV 9.2.3), $fatal's included (20.9);
    // a run-time error that ended static initialization calls none (SD10-D4).
    if (g.finish && llg_last_failure && !g.init_finish_called) llg_rt_skip_finals();
    llg_init_processes_finish();
    if (g.held_stop) {
        // A static initializer's `$stop`, already reported. The RESUME policy
        // continues at once; EXIT returns before any process runs, as a stop
        // from cbStartOfSimulation does.
        g.held_stop = 0;
        if (g.stop_policy == LLG_STOP_POLICY_EXIT) {
            g.stop_proc = NULL;
            g.stop_region = LLG_REGION_PREPONED;
            g.suspended = 1;
            return;
        }
    }
    g.running = 1;
    g.current_region = LLG_REGION_PREPONED;
    for (;;) {
        if (g.finish) break;
        sample_preponed_values();
        if (!run_region_queue(LLG_REGION_PREPONED)) break;
        if (!run_region_queue(LLG_REGION_PREPONED_PLI)) break;
        if (time_slot_hook) {
            g.current_region = LLG_REGION_PRE_ACTIVE_PLI;
            time_slot_hook();
        }
        if (!run_region_queue(LLG_REGION_PRE_ACTIVE_PLI)) break;
        for (;;) {
            if (!run_design_set()) break;
            if (!run_observed_set()) break;
            // The inner loop of SV 4.5 iterates Active through Post-Observed:
            // design processes woken in Observed (a clocking block event, SV
            // 14.13) run before the reactive set, so their synchronous drives
            // share the Re-NBA region of the same pass.
            if (design_pending()) continue;
            if (!run_reactive_set()) break;
            // Iterate the outer loop of SV 4.5 until Active through
            // Post-Re-NBA, including Observed, are all empty.
            if (design_pending() || observed_pending() || reactive_pending())
                continue;
            if (!run_pre_postponed_set()) break;
            if (design_pending() || observed_pending() || reactive_pending())
                continue;
            break;
        }
        if (g.finish) break;
        if (!run_postponed_set()) break;
        if (g.finish) break;
        int32_t have_future_event = g.timed_head || g.delayed_nba_buckets ||
                                g.inertial_pending || g.callbacks;
        uint64_t t = g.timed_head ? g.timed_head->payload.timer.time : UINT64_MAX;
        if (g.delayed_nba_buckets && g.delayed_nba_buckets->time < t)
            t = g.delayed_nba_buckets->time;
        if (g.inertial_pending && g.inertial_pending->time < t) t = g.inertial_pending->time;
        if (g.callbacks && g.callbacks->time < t) t = g.callbacks->time;
        if (!have_future_event) {
            // Only waits of processes that can still finish are counted
            // (LLG_DESC_BLOCKABLE); parked always/continuous processes are
            // the normal state at the end of a run, not a deadlock.
            if (g.wait_count == 0) {
                llg_msg(LLG_MSG_QUIESCENT, NULL, "simulation ended without $finish (no processes remain) at time %llu", (unsigned long long)g.now);
            } else {
                llg_msg(LLG_MSG_STALL, NULL, "simulation deadlock at time %llu (waiters never woken, no future events)", (unsigned long long)g.now);
            }
            break;
        }
        if (t <= g.now) {
            if (!consume_limit(&g.region_passes, g.zero_loop_limit)) {
                report_zero_delay_loop();
                break;
            }
        } else {
            clocking_advance_time();
#ifdef LLG_WAVEFORM
            // The time step is complete: record its final values.
            llg_wave_slot_end(g.now);
#endif
            g.now = t;
            g.nba_slot_sequence = g.nba_sequence;
            g.region_passes = 0;
            nba_pool_step();
            step_advanced();
        }
        llg_wait_t* wait = g.timed_head;
        while (wait && wait->payload.timer.time == g.now) {
            llg_wait_t* next = wait->payload.timer.next;
            wake_proc(wait->proc);
            wait = next;
        }
        g.current_region = LLG_REGION_PREPONED;
    }
    if (g.suspended) {
        // EXIT-policy suspension is deliberately resumable. Keep all
        // scheduler queues, coroutine frames, activations and output state in
        // place; an embedding can call llg_rt_resume() and llg_rt_run().
        g.running = 0;
        return;
    }
    deferred_assertions_finish();
    run_end_of_simulation_assertions();
    flush_assertion_attempts();
    // Finals ($time inside them) report when the scheduler loop ended.
    llg_final_time = g.now;
    // No pending update or deferred evaluator executes between $finish and
    // final procedures, regardless of whether its issuing process completed.
    g.running = 0;
    // Final procedures run in the state the run ended in; the cleanup
    // follows them (llg_rt_run_finals).
    if (!finals_follow_run()) llg_rt_cleanup();
}
