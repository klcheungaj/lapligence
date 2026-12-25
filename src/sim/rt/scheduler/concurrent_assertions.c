struct llg_property_inst;
static void run_property_assertion(llg_concurrent_assertion_t* assertion,
                                   const llg_assertion_clock_event_t* event, int32_t root_event);
static void property_attempt_begin(llg_concurrent_assertion_t* assertion,
                                   const llg_assertion_clock_event_t* event,
                                   llg_frame_t* values);
static LLG_OUTLYING void property_assertions_async(void);
static void future_assertion_observed(llg_concurrent_assertion_t* assertion);
static int32_t future_assertion_defer_end(llg_concurrent_assertion_t* assertion, int32_t killed);
static void future_assertion_add_start(llg_concurrent_assertion_t* assertion);
static void future_assertion_drop(llg_concurrent_assertion_t* assertion);
static void future_assertion_disabled_start(llg_concurrent_assertion_t* assertion);
/* An assertion row (llg_assertion_row_t) with its references and text
 * decoded; `extra` is still encoded. Fields its form does not use are
 * NULL. */
typedef struct {
    sv4_t* clock;
    sv4_t* disable;
    llg_concurrent_assertion_predicate_fn antecedent;
    llg_concurrent_assertion_predicate_fn consequent;
    llg_concurrent_assertion_predicate_fn abort_condition;
    const llg_sequence_graph_t* antecedent_sequence;
    const llg_sequence_graph_t* consequent_sequence;
    const llg_property_program_t* program;
    const llg_co_desc_t* pass_desc;
    const llg_co_desc_t* fail_desc;
    const void* pass_record;
    const void* fail_record;
    const char* label;
    const char* location;
    const char* scope;
    const llg_assertion_extra_t* extra;
    uint64_t identity;
    uint32_t batch;
    uint8_t form;
    uint8_t kind;
    uint8_t edge;
    uint8_t flags;
} assertion_entry_t;
static LLG_OUTLYING int32_t assertion_register_property(const assertion_entry_t* row);
static LLG_OUTLYING int32_t assertion_future(uint64_t identity, uint64_t global_clock,
                                             uint32_t slots, llg_assertion_capture_fn capture);

/* A refused registration ends the run before it starts. */
static LLG_OUTLYING int32_t assertion_registration_refused(const char* message) {
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "%s", message);
    llg_last_failure = 1;
    g.finish = 1;
    return 0;
}

static LLG_WARM void assertion_action(llg_concurrent_assertion_t* assertion,
                                      const llg_co_desc_t* desc, const void* record) {
    if (!desc || g.finish) return;
    const char* name = assertion->label && assertion->label[0]
                           ? assertion->label
                           : "concurrent assertion action";
    llg_proc_t* proc =
        record ? llg_spawn_instance_in_region(desc, name, LLG_REGION_REACTIVE, record,
                                              offsetof(llg_instance_root_t, instance))
               : llg_spawn_in_region(desc, name, LLG_REGION_REACTIVE);
    if (proc) {
        proc->is_assertion_action = 1;
        proc->action_assertion = assertion->identity;
        // The action reads the values its instance saved (16.15.6.1).
        if (LLG_CO_UNLIKELY(g.assertion_values != NULL)) {
            llg_frame_retain(g.assertion_values);
            proc->frame = g.assertion_values;
        }
    }
}

/* Saved values of procedural assertion instances (IEEE 1800-2009
 * 16.15.6.1). A queued instance carries a frame with them; when it matures
 * the frame waits on the assertion's queue until the instance begins its
 * attempt, which then owns it, and evaluators and the action process read
 * it through llg_assertion_instance_value. */
static LLG_OUTLYING void queued_values_push(llg_concurrent_assertion_t* assertion,
                                           llg_frame_t* frame) {
    if (assertion->queued_count == assertion->queued_capacity) {
        size_t capacity = assertion->queued_capacity ? assertion->queued_capacity * 2u : 4u;
        llg_frame_t** items =
            (llg_frame_t**)llg_checked_malloc(capacity, sizeof(*items), "queued assertion values");
        for (size_t index = 0; index < assertion->queued_count; index++)
            items[index] = assertion->queued_values[(assertion->queued_head + index) %
                                                    assertion->queued_capacity];
        free(assertion->queued_values);
        assertion->queued_values = items;
        assertion->queued_capacity = capacity;
        assertion->queued_head = 0;
    }
    assertion->queued_values[(assertion->queued_head + assertion->queued_count) %
                             assertion->queued_capacity] = frame;
    assertion->queued_count++;
}

/* The frame of the oldest matured instance, now owned by the caller, or
 * NULL for an assertion whose instances save nothing. */
static llg_frame_t* queued_values_take(llg_concurrent_assertion_t* assertion) {
    if (LLG_CO_LIKELY(!assertion->queued_count)) return NULL;
    llg_frame_t* frame = assertion->queued_values[assertion->queued_head];
    assertion->queued_head = (assertion->queued_head + 1u) % assertion->queued_capacity;
    assertion->queued_count--;
    return frame;
}

/* Matured instances that will not begin release their saved values. */
static LLG_OUTLYING void queued_values_clear(llg_concurrent_assertion_t* assertion) {
    while (assertion->queued_count) llg_frame_release(queued_values_take(assertion));
}

static LLG_OUTLYING const llg_frame_t* instance_values(uint32_t slot) {
    const llg_frame_t* frame = g.assertion_values;
    if (!frame) {
        llg_proc_t* current = llg_current();
        frame = current ? current->frame : NULL;
    }
    if (!frame || slot >= frame->nslots) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL,
                "saved value %" PRIu32 " of a procedural concurrent assertion read outside its "
                "attempt and action", (uint32_t)slot);
        llg_last_failure = 1;
        g.finish = 1;
        return NULL;
    }
    return frame;
}

LLG_INTERNAL LLG_OUTLYING sv4_t llg_assertion_instance_value(uint32_t slot) {
    const llg_frame_t* frame = instance_values(slot);
    return frame ? llg_frame_read_value(frame, slot) : sv4_x(1, 0);
}

LLG_INTERNAL LLG_OUTLYING void llg_assertion_instance_value_to(sv4_t* dst, uint32_t slot) {
    const llg_frame_t* frame = instance_values(slot);
    sv4_replace(dst, frame ? llg_frame_read_value(frame, slot) : sv4_x(1, 0));
}

static void assertion_vacuous(void) {
    if (llg_assertion_vacuous_total == UINT64_MAX) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "assertion vacuity counter overflow");
        abort();
    }
    llg_assertion_vacuous_total++;
}

static void assertion_default_failure_action(void* data) {
    // Assertion records outlive callbacks; cleanup discards callbacks first.
    llg_concurrent_assertion_t* assertion = data;
    assertion_report_failure(assertion->hot->kind, assertion->label,
                              assertion->location);
}

/* Report one attempt result. The result counters always change; action
 * controls (SV 20.12: "shall not affect the statistics counters") only
 * decide whether the pass, fail or default fail action executes. */
/* Whether a `.matched` slot holds a match visible at destination tick
 * `tick`. */
static int32_t matched_slot_visible(const llg_matched_slot_t* slot, uint64_t tick) {
    return slot->has_match &&
           (slot->visible_tick == tick || (slot->also_next && slot->visible_tick + 1u == tick));
}

/* A match of a sequence endpoint, in the Observed region: `.triggered` and
 * `@(seq)` see the event; each `.matched` slot becomes visible at the next
 * tick of its destination clock, so a destination tick already in this time
 * step does not see it (S39-D5). An earlier match that this step's
 * destination tick shows stays visible for the rest of the step. */
static void sequence_endpoint_matched(llg_concurrent_assertion_t* endpoint) {
    // Observed is not a mutating region for process code; the runtime
    // itself publishes the endpoint, as for clocking-block events.
    event_trigger_object_unchecked(endpoint->endpoint_event->object);
    for (uint32_t index = 0; index < endpoint->endpoint_slot_count; index++) {
        llg_matched_slot_t* slot = &endpoint->endpoint_slots[index];
        uint64_t ticks = assertion_clock_tick(slot->clock, slot->edge);
        if (matched_slot_visible(slot, ticks)) {
            slot->visible_tick = ticks;
            slot->also_next = 1;
        } else {
            slot->visible_tick = ticks + 1u;
            slot->also_next = 0;
        }
        slot->has_match = 1;
    }
}

int32_t llg_sequence_triggered(uint32_t endpoint) {
    if (endpoint >= g.sequence_endpoint_count || !g.sequence_endpoints[endpoint]) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid sequence endpoint %" PRIu32, (uint32_t)endpoint);
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    return llg_event_triggered(g.sequence_endpoints[endpoint]->endpoint_event);
}

int32_t llg_sequence_matched(uint32_t endpoint, uint32_t slot) {
    if (endpoint >= g.sequence_endpoint_count || !g.sequence_endpoints[endpoint] ||
        slot >= g.sequence_endpoints[endpoint]->endpoint_slot_count) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid sequence endpoint %" PRIu32 " slot %" PRIu32, (uint32_t)endpoint, (uint32_t)slot);
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    const llg_matched_slot_t* state = &g.sequence_endpoints[endpoint]->endpoint_slots[slot];
    return matched_slot_visible(state, assertion_clock_tick(state->clock, state->edge));
}

/* The endpoint role of the assertion just registered (llg_assertion_extra_t):
 * `clocks` are object references. */
static LLG_OUTLYING int32_t assertion_endpoint(uint64_t identity, uint32_t index,
                                               llg_event_t* event, uint32_t slot_count,
                                               const llg_reg_ref_t* clocks,
                                               const int32_t* edges) {
    llg_concurrent_assertion_t* assertion = g.assertion_tail;
    if (!g.initialized || g.running || g.config_error || !assertion || !event ||
        assertion->identity != identity || assertion->endpoint_event || assertion->hot->batched ||
        (slot_count && (!clocks || !edges)) ||
        (assertion->hot->kind != LLG_ASSERTION_COVER) || index != g.sequence_endpoint_count ||
        index == UINT32_MAX) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid sequence endpoint registration");
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    // Indices are dense, so a power-of-two capacity is the count rounded up.
    if ((index & (index - 1u)) == 0) {
        size_t capacity = index ? (size_t)index * 2u : 1u;
        llg_concurrent_assertion_t** endpoints = (llg_concurrent_assertion_t**)llg_checked_malloc(
            capacity, sizeof(*endpoints), "sequence endpoints");
        if (index) memcpy(endpoints, g.sequence_endpoints, (size_t)index * sizeof(*endpoints));
        free(g.sequence_endpoints);
        g.sequence_endpoints = endpoints;
    }
    g.sequence_endpoints[index] = assertion;
    g.sequence_endpoint_count = index + 1u;
    assertion->endpoint_event = event;
    // An end point is no assertion statement: it has no coverage item.
    assertion->acov = NULL;
    if (slot_count) {
        assertion->endpoint_slots = (llg_matched_slot_t*)llg_checked_calloc(
            slot_count, sizeof(*assertion->endpoint_slots), "sequence matched slots");
        assertion->endpoint_slot_count = slot_count;
        for (uint32_t slot = 0; slot < slot_count; slot++) {
            sv4_t* clock = (sv4_t*)clocks[slot].object;
            if (!clock || (edges[slot] != LLG_EV_POSEDGE && edges[slot] != LLG_EV_NEGEDGE)) {
                llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid sequence matched clock");
                llg_last_failure = 1;
                g.finish = 1;
                return 0;
            }
            assertion->endpoint_slots[slot].clock = clock;
            assertion->endpoint_slots[slot].edge = edges[slot];
            // Destination ticks are counted across time slots.
            clocking_edge_get(clock)->keep_ticks = 1;
        }
    }
    return 1;
}

/* `start` is the time the attempt began (39.4.2 attemptStartTime). */
static LLG_WARM void assertion_result(llg_concurrent_assertion_t* assertion, int32_t success,
                                      int32_t vacuous, uint64_t start) {
    int32_t suppressed;
    if (assertion->endpoint_event) {
        if (success && !vacuous) sequence_endpoint_matched(assertion);
        return;
    }
    if (vacuous) assertion_vacuous();
    llg_acov_result(assertion->acov, success, vacuous, start);
    if (success) {
        // Cover counts and pass actions represent a hit: every success
        // except a cover-vacuous one, whose implication had no antecedent
        // match or whose else-less if had a false condition (decision
        // S38-D10). Assert/assume pass actions still run for their vacuous
        // success, as required by assertion action semantics.
        if (assertion->hot->kind == LLG_ASSERTION_COVER && !vacuous)
            llg_assertion_cover(assertion->identity, assertion->label,
                                assertion->location);
        suppressed = vacuous ? assertion->vacuous_action_off : assertion->pass_action_off;
        if ((assertion->hot->kind != LLG_ASSERTION_COVER || !vacuous) && !suppressed)
            assertion_action(assertion, assertion->pass_desc, assertion->pass_record);
    } else {
        suppressed = assertion->fail_action_off;
        if (assertion->hot->kind == LLG_ASSERTION_COVER) {
            if (!suppressed)
                assertion_action(assertion, assertion->fail_desc, assertion->fail_record);
        } else {
            assertion_record_failure(assertion->hot->kind);
            if (suppressed) {
                // $assertfailoff also stops the default fail action.
            } else if (assertion->fail_desc) {
                // Even an explicit null else is a generated action function.
                assertion_action(assertion, assertion->fail_desc, assertion->fail_record);
            } else if (!(assertion->hot->kind == LLG_ASSERTION_EXPECT &&
                         assertion->expect_has_fail)) {
                // An expect's else arm runs inline in its resumed caller.
                (void)llg_schedule_region_callback(
                    LLG_REGION_REACTIVE, assertion_default_failure_action,
                    assertion);
            }
        }
    }
    if (assertion->hot->kind == LLG_ASSERTION_EXPECT && assertion->hot->expect_active) {
        assertion->hot->expect_active = 0;
        // 3: decided, but the caller's inline action arm is suppressed.
        assertion->expect_outcome = suppressed ? 3 : success ? 1 : 2;
        wake_assertion_waiter(assertion->identity);
    }
}

/* Whether a leading-clock event starts a new evaluation attempt. An armed
 * expect starts "a single thread of evaluation" on its first clocking event
 * (16.18); every other assertion starts one per event. */
static int32_t assertion_attempt_starts(llg_concurrent_assertion_t* assertion) {
    if (!assertion->hot->enabled) return 0;
    if (assertion->single_attempt) {
        if (assertion->single_attempt_started) return 0;
        assertion->single_attempt_started = 1;
        llg_acov_attempt(assertion->acov, assertion_event_time());
        return 1;
    }
    if (assertion->hot->kind != LLG_ASSERTION_EXPECT) {
        llg_acov_attempt(assertion->acov, assertion_event_time());
        return 1;
    }
    if (!assertion->hot->expect_active || assertion->expect_started) return 0;
    assertion->expect_started = 1;
    return 1;
}

/* The number of evaluation attempts a leading-clock event begins: at most
 * one for a static assertion, and one per matured instance for a
 * procedural one (16.15.6). A matured instance was confirmed for execution,
 * so it begins even if $assertoff came after it was queued (20.11 "may
 * still mature"). */
static uint64_t assertion_root_starts(llg_concurrent_assertion_t* assertion) {
    if (assertion->lag_replaying) {
        // The starts were decided when the event was queued (16.9.4); they
        // count as attempts when the event is evaluated.
        uint64_t starts = assertion->lag_starts;
        assertion->lag_starts = 0;
        for (uint64_t index = 0; index < starts; index++)
            llg_acov_attempt(assertion->acov, assertion_event_time());
        return starts;
    }
    if (!assertion->procedural) return (uint64_t)assertion_attempt_starts(assertion);
    uint64_t starts = assertion->procedural_matured;
    assertion->procedural_matured = 0;
    for (uint64_t index = 0; index < starts; index++)
        llg_acov_attempt(assertion->acov, assertion_event_time());
    return starts;
}

/* Whether a clock event of `assertion` would begin a new attempt, for the
 * disabled-attempt count of an event that arrives while disable iff holds
 * (40.5.3 "an attempt starts when the disable iff is true"). A procedural
 * assertion counts its matured instances instead
 * (procedural_disabled_starts). */
static int32_t assertion_would_start(const llg_concurrent_assertion_t* assertion) {
    return assertion->acov && assertion->hot->enabled && !assertion->single_attempt &&
           !assertion->procedural && assertion->hot->kind != LLG_ASSERTION_EXPECT;
}

/* An attempt begins while disable iff holds and is disabled at once
 * (40.5.3). An assertion with global clocking future functions delivers
 * it at the next global clock tick, as its other results (A14-D1). */
static void assertion_disabled_start(llg_concurrent_assertion_t* assertion) {
    if (assertion->future_clock) future_assertion_disabled_start(assertion);
    else llg_acov_disabled_attempt(assertion->acov, g.now);
}

/* A leading clock event of a procedural assertion arrived while disable iff
 * holds: every matured instance begins an attempt that is disabled at once
 * (40.5.3), and so does one that matures later in this time step. */
static void procedural_disabled_starts(llg_concurrent_assertion_t* assertion) {
    if (!assertion->procedural) return;
    for (uint64_t index = 0; index < assertion->procedural_matured; index++)
        assertion_disabled_start(assertion);
    assertion->procedural_matured = 0;
    if (LLG_CO_UNLIKELY(assertion->queued_count)) queued_values_clear(assertion);
    assertion->procedural_disabled_tick = g.now + 1;
}

/* Whether the assertion takes part in clock processing: it is enabled, has
 * attempts running, or has matured procedural instances to begin. Only a
 * disabled assertion reads the rest of its record here. */
static int32_t assertion_clock_live(const llg_assertion_hot_t* hot) {
    return hot->enabled || assertion_has_attempts(hot->record) ||
           hot->record->procedural_matured;
}

/* Discard every running attempt of `assertion` because its disable iff
 * condition holds (`killed` 0) or a control task killed it, counting them
 * for assertion coverage. */
static void end_assertion_attempts(llg_concurrent_assertion_t* assertion, int32_t killed) {
    // An assertion with future global sampled functions discards the
    // attempts running at this point of its deferred queue (16.9.4).
    if (assertion->future_clock && future_assertion_defer_end(assertion, killed)) return;
    if (assertion->acov) {
        if (LLG_CO_UNLIKELY(assertion->acov->watches))
            assertion_attempts_notify_end(assertion, killed, 0, 0);
        llg_acov_end_attempts(assertion->acov, assertion_attempts_in_progress(assertion), killed);
    }
    free_assertion_attempts(assertion);
    assertion_batch_refresh(assertion);
}

/* A watched publication of a model with `disable iff` conditions. Each
 * condition is a hidden signal written only by its own process, which runs
 * after the check that saw a change of what the condition reads (codegen):
 * so its publication is one change per check, and a condition that holds
 * discards the attempts of the assertions it disables, in registration
 * order. Other watched signals (coverage) have no entry. */
static LLG_OUTLYING void assertion_disable_signal_changed(sv4_t* signal) {
    const llg_assertion_disable_t* entry = (const llg_assertion_disable_t*)address_index_find(
        &g.assertion_disable_index, signal, offsetof(llg_assertion_disable_t, signal));
    if (!entry) return;
    for (uint32_t index = 0; index < entry->count; index++) {
        const uint32_t position = entry->positions[index];
        // A batch member's next edge reads the condition again.
        if (g.assertion_hot[position].batched)
            g.assertion_state[position] =
                (uint8_t)(g.assertion_state[position] & ~LLG_ASSERTION_BATCH_SETTLED_BITS);
        if (sv4_to_bool(*signal)) {
            assertion_events_enter();
            end_assertion_attempts(g.assertion_hot[position].record, 0);
            assertion_events_leave();
        }
    }
}

/* The condition's row carries a value watch, so its publications reach
 * assertion_disable_signal_changed through value_watch_notify; the
 * assertion, the newest registered, joins its condition's entry. */
static LLG_OUTLYING void assertion_disable_watch(const llg_concurrent_assertion_t* assertion) {
    sv4_t* disable = assertion->hot->disable;
    if (!disable) return;
    value_watch_disable = 1;
    (void)llg_value_watch_add(disable);
    llg_assertion_disable_t* entry = (llg_assertion_disable_t*)address_index_find(
        &g.assertion_disable_index, disable, offsetof(llg_assertion_disable_t, signal));
    if (!entry) {
        size_t at = g.assertion_disable_count;
        if ((at & (at - 1u)) == 0) {
            llg_assertion_disable_t** grown = (llg_assertion_disable_t**)llg_checked_malloc(
                at ? at * 2u : 1u, sizeof(*grown), "assertion disable conditions");
            if (at) memcpy(grown, g.assertion_disables, at * sizeof(*grown));
            free(g.assertion_disables);
            g.assertion_disables = grown;
        }
        entry = (llg_assertion_disable_t*)llg_checked_calloc(1, sizeof(*entry),
                                                              "assertion disable condition");
        entry->signal = disable;
        g.assertion_disables[at] = entry;
        g.assertion_disable_count = at + 1u;
        address_index_insert(&g.assertion_disable_index, entry,
                             offsetof(llg_assertion_disable_t, signal));
    }
    if (entry->count == entry->capacity) {
        const uint32_t grown = entry->capacity > UINT32_MAX / 2u ? UINT32_MAX
                               : entry->capacity                ? entry->capacity * 2u
                                                                : 4u;
        uint32_t* positions =
            (uint32_t*)llg_checked_malloc(grown, sizeof(*positions), "assertion disable condition");
        if (entry->count) memcpy(positions, entry->positions, entry->count * sizeof(*positions));
        free(entry->positions);
        entry->positions = positions;
        entry->capacity = grown;
    }
    entry->positions[entry->count++] = (uint32_t)(assertion->hot - g.assertion_hot);
}

static void assertion_abort_attempts(llg_concurrent_assertion_t* assertion) {
    if (!assertion || !assertion->hot->abort_condition) return;
    free_assertion_clock_events(assertion);
    const int32_t success = assertion->abort_reject ? 0 : 1;
    // An accepted attempt succeeds vacuously (16.15.8 ab); a cover still
    // counts it as a hit (decision S38-D10).
    const int32_t vacuous = success && assertion->hot->kind != LLG_ASSERTION_COVER;
    while (assertion->attempts) {
        llg_assertion_attempt_t* attempt = assertion->attempts;
        assertion->attempts = attempt->next;
        if (!assertion->attempts) assertion->attempts_tail = NULL;
        uint64_t start = attempt->start;
        assertion_attempt_recycle(attempt);
        assertion_result(assertion, success, vacuous, start);
        if (g.finish) return;
    }
    llg_sequence_attempt_t** lists[] = {
        &assertion->sequence_antecedents,
        &assertion->sequence_consequents,
    };
    llg_sequence_attempt_t** tails[] = {
        &assertion->sequence_antecedents_tail,
        &assertion->sequence_consequents_tail,
    };
    for (size_t list_index = 0; list_index < sizeof(lists) / sizeof(lists[0]);
         list_index++) {
        while (*lists[list_index]) {
            llg_sequence_attempt_t* attempt = *lists[list_index];
            *lists[list_index] = attempt->next;
            // An implication attempt shares one result across its antecedent
            // and consequent threads; report it once.
            llg_assertion_eval_t* eval = attempt->eval;
            int32_t report = !eval || !eval->decided;
            if (eval) eval->decided = 1;
            uint64_t start = attempt->start;
            sequence_attempt_discard(attempt);
            if (report)
                assertion_result(assertion, success, vacuous, start);
            if (g.finish) return;
        }
        *tails[list_index] = NULL;
    }
}

// Out of line, and called only when a property program or an assertion
// with an asynchronous abort exists: every publication runs the call site.
// It walks only the assertions that a write can abort (g.async_aborts).
static LLG_OUTLYING void assertion_abort_condition_changed(void) {
    // Asynchronous aborts of property programs read current values in the
    // next Observed pass (property_assertions_async).
    if (g.property_async_count) g.property_async_pending = 1;
    for (llg_concurrent_assertion_t* assertion = g.async_aborts; assertion;
         assertion = assertion->async_abort_next) {
        const llg_assertion_hot_t* hot = assertion->hot;
        if ((hot->enabled || assertion_has_attempts(assertion)) &&
            (hot->kind != LLG_ASSERTION_EXPECT || hot->expect_active) &&
            hot->abort_condition(assertion->data)) {
            assertion_events_enter();
            assertion_abort_attempts(assertion);
            assertion_events_leave();
            if (g.finish) return;
        }
    }
}

/* Registration keeps the asynchronous-abort list in registration order, the
 * order in which the walk over every assertion reported aborts. */
static void assertion_async_abort_link(llg_concurrent_assertion_t* assertion) {
    if (!assertion->hot->abort_condition || assertion->hot->abort_sync) return;
    if (g.async_aborts_tail) g.async_aborts_tail->async_abort_next = assertion;
    else g.async_aborts = assertion;
    g.async_aborts_tail = assertion;
}

/* Record one more clock edge whose events the assertion consumes besides
 * its leading clock, and number that edge's ticks across time slots. */
static void assertion_add_extra_clock(llg_concurrent_assertion_t* assertion,
                                      sv4_t* signal, int32_t edge) {
    llg_assertion_hot_t* hot = assertion->hot;
    if (!signal || (signal == hot->clock && edge == hot->edge)) return;
    for (uint32_t index = 0; index < hot->extra_clock_count; index++)
        if (hot->extra_clocks[index].signal == signal && hot->extra_clocks[index].edge == edge)
            return;
    if ((hot->extra_clock_count & (hot->extra_clock_count - 1u)) == 0) {
        size_t capacity = hot->extra_clock_count ? (size_t)hot->extra_clock_count * 2u : 1u;
        llg_property_clock_t* clocks = (llg_property_clock_t*)llg_checked_malloc(
            capacity, sizeof(*clocks), "assertion clocks");
        if (hot->extra_clock_count)
            memcpy(clocks, hot->extra_clocks, (size_t)hot->extra_clock_count * sizeof(*clocks));
        free(hot->extra_clocks);
        hot->extra_clocks = clocks;
    }
    hot->extra_clocks[hot->extra_clock_count++] = (llg_property_clock_t){signal, edge};
    clock_signal_add_assertion(signal, (size_t)(hot - g.assertion_hot), edge);
    clocking_edge_get(signal)->keep_ticks = 1;
}

static void assertion_add_graph_clocks(llg_concurrent_assertion_t* assertion,
                                       const llg_sequence_graph_t* graph) {
    if (!graph) return;
    for (uint32_t index = 0; index < graph->transition_count; index++)
        assertion_add_extra_clock(assertion, graph->transitions[index].clock,
                                  graph->transitions[index].edge);
}

/* Bit `i` of a word with only bit `i` set, at (word * LLG_DEBRUIJN64) >> 58:
 * portable, so the runtime needs no compiler's bit-scan builtin. */
#define LLG_DEBRUIJN64 0x03f79d71b4cb0a89ULL
static const uint8_t assertion_mark_bit[64] = {
    0,  1,  48, 2,  57, 49, 28, 3,  61, 58, 50, 42, 38, 29, 17, 4,
    62, 55, 59, 36, 53, 51, 43, 22, 45, 39, 33, 30, 24, 18, 12, 5,
    63, 47, 56, 27, 60, 41, 37, 16, 54, 35, 52, 21, 44, 32, 23, 11,
    46, 26, 40, 15, 34, 20, 31, 10, 25, 14, 19, 9,  13, 8,  7,  6,
};

static uint32_t assertion_mark_lowest(uint64_t bits) {
    return assertion_mark_bit[((bits & (0u - bits)) * LLG_DEBRUIJN64) >> 58];
}

static void assertion_mark(size_t position) {
    size_t word = position >> 6;
    g.assertion_marks[word] |= 1ULL << (position & 63u);
    g.assertion_mark_words[word >> 6] |= 1ULL << (word & 63u);
}

static void assertion_unmark(size_t position) {
    size_t word = position >> 6;
    uint64_t bits = g.assertion_marks[word] & ~(1ULL << (position & 63u));
    g.assertion_marks[word] = bits;
    if (!bits) g.assertion_mark_words[word >> 6] &= ~(1ULL << (word & 63u));
}

/* The first marked position at or after `from`, or SIZE_MAX. A walk asks
 * again after each visit, so a mark set ahead of it during the visit is
 * still reached in this walk, and one set behind waits for the next. */
static LLG_WARM size_t assertion_mark_next(size_t from) {
    size_t words = (g.assertion_count + 63u) >> 6;
    size_t word = from >> 6;
    if (word >= words) return SIZE_MAX;
    uint64_t bits = g.assertion_marks[word] & (~0ULL << (from & 63u));
    if (bits) return (word << 6) + assertion_mark_lowest(bits);
    size_t next = word + 1;
    size_t summary = next >> 6;
    size_t summaries = (words + 63u) >> 6;
    if (summary >= summaries) return SIZE_MAX;
    uint64_t nonzero = g.assertion_mark_words[summary] & (~0ULL << (next & 63u));
    while (!nonzero) {
        if (++summary >= summaries) return SIZE_MAX;
        nonzero = g.assertion_mark_words[summary];
    }
    word = (summary << 6) + assertion_mark_lowest(nonzero);
    return (word << 6) + assertion_mark_lowest(g.assertion_marks[word]);
}

/* The mark bitmaps for `capacity` positions, keeping the marks set so far. */
static void assertion_marks_reserve(size_t capacity) {
    size_t words = (capacity + 63u) >> 6;
    size_t summaries = (words + 63u) >> 6;
    size_t had = (g.assertion_count + 63u) >> 6;
    size_t had_summaries = (had + 63u) >> 6;
    uint64_t* marks = (uint64_t*)llg_checked_calloc(words, sizeof(*marks), "assertion marks");
    uint64_t* summary = (uint64_t*)llg_checked_calloc(summaries, sizeof(*summary),
                                                      "assertion marks");
    if (had) memcpy(marks, g.assertion_marks, had * sizeof(*marks));
    if (had_summaries)
        memcpy(summary, g.assertion_mark_words, had_summaries * sizeof(*summary));
    free(g.assertion_marks);
    free(g.assertion_mark_words);
    g.assertion_marks = marks;
    g.assertion_mark_words = summary;
}

/* The leading edges a pending batch holds for its members are dropped
 * (assertion_marks_preponed) or were evaluated (assertion_batches_run). */
static void assertion_batch_edges_clear(llg_assertion_batch_t* batch) {
    uint8_t* state = g.assertion_state;
    for (uint32_t member = 0; member < batch->members; member++) {
        const uint32_t position = batch->positions[member];
        state[position] = (uint8_t)(state[position] & ~LLG_ASSERTION_BATCH_EDGE);
    }
    batch->pending = 0;
}

/* Preponed: the events an Observed pass did not consume (only after a stop)
 * are dropped; only marked assertions and pending batches can hold any.
 * Assertions with future sampled functions stay marked: every pass visits
 * them. */
static LLG_WARM void assertion_marks_preponed(void) {
    for (size_t at = assertion_mark_next(0); at != SIZE_MAX; at = assertion_mark_next(at + 1)) {
        llg_concurrent_assertion_t* assertion = g.assertion_hot[at].record;
        assertion->hot->edge_pending = 0;
        free_assertion_clock_events(assertion);
        if (!assertion->future_clock) assertion_unmark(at);
    }
    while (g.assertion_batches_pending) {
        llg_assertion_batch_t* batch = g.assertion_batches_pending;
        g.assertion_batches_pending = batch->pending_next;
        assertion_batch_edges_clear(batch);
    }
}

/* A leading edge reaches the members of `batch` that take part in clock
 * processing, as assertion_clock_live decides for other assertions: those
 * enabled or with attempts in progress (a member has no procedural
 * instances). Their first evaluations wait for the next Observed pass; a
 * batch whose members are all off stays out of it. */
static void assertion_batch_edge(llg_assertion_batch_t* batch) {
    uint8_t* state = g.assertion_state;
    uint32_t reached = 0;
    for (uint32_t member = 0; member < batch->members; member++) {
        const uint32_t position = batch->positions[member];
        const uint8_t bits = state[position];
        if (!(bits & LLG_ASSERTION_BATCH_OFF) || (bits & LLG_ASSERTION_BATCH_ATTEMPTS)) {
            state[position] = (uint8_t)(bits | LLG_ASSERTION_BATCH_EDGE);
            reached = 1;
        }
    }
    if (!reached) return;
    if (!batch->pending) {
        batch->pending = 1;
        batch->pending_next = g.assertion_batches_pending;
        g.assertion_batches_pending = batch;
    }
    g.assertion_edges_pending = 1;
}

/* What the state byte of a batch member mirrors: its enable state and
 * whether it has attempts in progress. The edge bit is its own. */
static uint8_t assertion_batch_bits(const llg_concurrent_assertion_t* assertion) {
    return (uint8_t)((assertion->hot->enabled ? 0u : LLG_ASSERTION_BATCH_OFF) |
                     (assertion->attempts ? LLG_ASSERTION_BATCH_ATTEMPTS : 0u));
}

static void assertion_batch_refresh(const llg_concurrent_assertion_t* assertion) {
    if (LLG_CO_LIKELY(!assertion->hot->batched)) return;
    uint8_t* bits = &g.assertion_state[assertion->hot - g.assertion_hot];
    *bits = (uint8_t)((*bits & LLG_ASSERTION_BATCH_EDGE) | assertion_batch_bits(assertion));
}

/* The assertion's pending leading edge no longer starts an attempt ($assertkill):
 * a batch member's edge waits in its state byte until its batch runs. */
static void assertion_edge_drop(llg_concurrent_assertion_t* assertion) {
    assertion->hot->edge_pending = 0;
    if (assertion->hot->batched) {
        uint8_t* bits = &g.assertion_state[assertion->hot - g.assertion_hot];
        *bits = (uint8_t)(*bits & ~LLG_ASSERTION_BATCH_EDGE);
    }
}

/* An input of the settling batch members at `positions` changed: their
 * next edges evaluate them again. */
static void assertion_inputs_changed(const uint32_t* positions, uint32_t count) {
    uint8_t* state = g.assertion_state;
    for (uint32_t index = 0; index < count; index++)
        state[positions[index]] =
            (uint8_t)(state[positions[index]] & ~LLG_ASSERTION_BATCH_SETTLED_BITS);
}

#ifdef LLG_CO_DEBUG
/* Chunk `chunk` (members `first` to `last`) evaluates every member with an
 * edge, settled or not: a member that had settled must settle on the same
 * outcome again. A handover never settles, so the state byte shows any
 * other outcome. */
static uint64_t assertion_batch_chunk_verified(llg_assertion_batch_t* batch, uint32_t chunk,
                                               uint32_t first, uint32_t last) {
    uint8_t* state = g.assertion_state;
    for (uint32_t member = first; member < last; member++) {
        uint8_t* bits = &state[batch->positions[member]];
        batch->verify[member - first] = *bits;
        *bits = (uint8_t)(*bits & ~LLG_ASSERTION_BATCH_SETTLED_BITS);
    }
    const uint64_t vacuous = batch->chunks[chunk](state);
    for (uint32_t member = first; member < last; member++) {
        const uint32_t position = batch->positions[member];
        const uint8_t before = batch->verify[member - first];
        const uint8_t settled = LLG_ASSERTION_BATCH_EDGE | LLG_ASSERTION_BATCH_SETTLED;
        if ((before & settled) == settled && state[position] != before) {
            llg_msg(LLG_MSG_INTERNAL, NULL,
                    "settled batched assertion %" PRIu32 " changed its outcome", position);
            abort();
        }
    }
    return vacuous;
}
#endif

/* Observed: every pending batch's chunk functions evaluate the first
 * evaluations of its members in line. Members whose attempts go on were
 * marked for the visit that follows (llg_assertion_batch_values); quiet
 * passes leave nothing but their vacuous count, so the order of batches
 * shows nowhere. A chunk whose members with an edge have all settled, or
 * that has none, is not called: their outcomes repeat, and only the vacuous
 * successes among them count. */
static void assertion_batches_run(void) {
    while (g.assertion_batches_pending) {
        llg_assertion_batch_t* batch = g.assertion_batches_pending;
        g.assertion_batches_pending = batch->pending_next;
        uint64_t vacuous = 0;
        uint32_t first = 0;
        for (uint32_t chunk = 0; chunk < batch->chunk_count; chunk++) {
            const uint32_t last = batch->members - first > batch->chunk_members
                                      ? first + batch->chunk_members
                                      : batch->members;
            uint8_t* state = g.assertion_state;
            uint64_t settled = 0;
            uint32_t edges = 0;
            uint32_t member = first;
            for (; member < last; member++) {
                const uint8_t bits = state[batch->positions[member]];
                if (!(bits & LLG_ASSERTION_BATCH_EDGE)) continue;
                if (!(bits & LLG_ASSERTION_BATCH_SETTLED)) break;
                settled += (bits & LLG_ASSERTION_BATCH_SETTLED_VACUOUS) != 0;
                edges++;
            }
#ifdef LLG_CO_DEBUG
            if (member != last || edges)
                settled = assertion_batch_chunk_verified(batch, chunk, first, last);
            vacuous += settled;
#else
            (void)edges;
            vacuous += member == last ? settled : batch->chunks[chunk](state);
#endif
            first = last;
        }
        assertion_batch_edges_clear(batch);
        if (vacuous > UINT64_MAX - llg_assertion_vacuous_total) {
            llg_msg(LLG_MSG_INTERNAL, NULL, "assertion vacuity counter overflow");
            abort();
        }
        llg_assertion_vacuous_total += vacuous;
    }
}

/* A chunk function hands over the predicate values of the member at
 * `position` whose attempts the visit of the assertion goes on with, in
 * registration order in this Observed pass. */
void llg_assertion_batch_values(uint32_t position, uint32_t values) {
    llg_assertion_hot_t* hot = &g.assertion_hot[position];
    hot->batch_values = (uint8_t)values;
    hot->edge_pending = 1;
    assertion_mark(position);
}

/* The predicates of a batch member as its chunk function evaluated them in
 * this pass (`data` is the record). */
static int32_t assertion_batch_antecedent(void* data) {
    const llg_assertion_hot_t* hot = ((const llg_concurrent_assertion_t*)data)->hot;
#ifdef LLG_CO_DEBUG
    if (!(hot->batch_values & LLG_ASSERTION_BATCH_ANTECEDENT_READ)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "batched assertion antecedent read before evaluation");
        abort();
    }
#endif
    return hot->batch_values & LLG_ASSERTION_BATCH_ANTECEDENT;
}

static int32_t assertion_batch_consequent(void* data) {
    const llg_assertion_hot_t* hot = ((const llg_concurrent_assertion_t*)data)->hot;
#ifdef LLG_CO_DEBUG
    if (!(hot->batch_values & LLG_ASSERTION_BATCH_CONSEQUENT_READ)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "batched assertion consequent read before evaluation");
        abort();
    }
#endif
    return (hot->batch_values & LLG_ASSERTION_BATCH_CONSEQUENT) != 0;
}

static LLG_WARM void assertion_clock_event_append(llg_concurrent_assertion_t* assertion,
                                                  sv4_t* signal, int32_t edge,
                                                  uint64_t order) {
    llg_assertion_clock_event_t* event = assertion_clock_event_alloc();
    event->signal = signal;
    event->edge = edge;
    event->time = g.now;
    event->order = order;
    event->tick = assertion->hot->clock_gate && signal == assertion->hot->clock &&
                          edge == assertion->hot->edge
                      ? ++assertion->gated_ticks
                      : assertion_clock_tick(signal, edge);
    if (assertion->clock_events_tail)
        assertion->clock_events_tail->next = event;
    else
        assertion->clock_events = event;
    assertion->clock_events_tail = event;
    if (assertion->clock_history && assertion->clock_history->time != g.now) {
        while (assertion->clock_history) {
            llg_assertion_clock_event_t* next = assertion->clock_history->next;
            assertion_clock_event_recycle(assertion->clock_history);
            assertion->clock_history = next;
        }
        assertion->clock_history_tail = NULL;
    }
    llg_assertion_clock_event_t* saved = assertion_clock_event_alloc();
    *saved = *event;
    saved->next = NULL;
    if (assertion->clock_history_tail) assertion->clock_history_tail->next = saved;
    else assertion->clock_history = saved;
    assertion->clock_history_tail = saved;
}

/* $asserton (or a VPI enable) of an assertion that was off: the
 * leading-clock edge of this time step that no Observed pass has seen yet
 * reaches it as it would have had the assertion been on at the edge, since an
 * attempt begins in the Observed region (4.4.2.5, 20.12). An edge skips an
 * assertion that is off before its clock gate is evaluated, so a gated clock
 * (`@(posedge clk iff en)`) evaluates the gate now, with the values of this
 * moment. Procedural instances and `expect` take no such edge. */
static void assertion_enable_pending_edge(llg_concurrent_assertion_t* assertion) {
    llg_assertion_hot_t* hot = assertion->hot;
    if (assertion->procedural || hot->kind == LLG_ASSERTION_EXPECT || !hot->clock ||
        hot->edge > LLG_EV_NEGEDGE)
        return;
    const llg_clocking_edge_t* edge = find_clocking_edge(hot->clock);
    llg_clock_signal_t* users = clock_signal_find(hot->clock);
    if (!edge || !users || edge->time != g.now || !(edge->occurred & (1u << hot->edge)))
        return;
    const uint64_t order = users->edge_order[hot->edge];
    if (order < llg_assertion_observed_order) return;
    if (hot->clock_gate && !hot->clock_gate(NULL)) return;
    const size_t position = (size_t)(hot - g.assertion_hot);
    if (hot->batched) {
        for (uint32_t index = 0; index < users->batch_count; index++) {
            llg_assertion_batch_t* batch = users->batches[index];
            if (batch->edge != hot->edge) continue;
            for (uint32_t member = 0; member < batch->members; member++) {
                if (batch->positions[member] != position) continue;
                g.assertion_state[position] |= LLG_ASSERTION_BATCH_EDGE;
                if (!batch->pending) {
                    batch->pending = 1;
                    batch->pending_next = g.assertion_batches_pending;
                    g.assertion_batches_pending = batch;
                }
                g.assertion_edges_pending = 1;
                return;
            }
        }
        return;
    }
    if (hot->events) {
        for (const llg_assertion_clock_event_t* event = assertion->clock_events; event;
             event = event->next)
            if (event->order == order && event->signal == hot->clock && event->edge == hot->edge)
                return;
        assertion_clock_event_append(assertion, hot->clock, hot->edge, order);
    } else {
        hot->edge_pending = 1;
    }
    assertion_mark(position);
    g.assertion_edges_pending = 1;
}

// `users` is the record of what `signal` clocks, or NULL when it clocks
// nothing.
static LLG_WARM void assertion_clock_signal_changed(llg_clock_signal_t* users, sv4_t* signal,
                                                    sv4_t old, sv4_t value) {
    if (!signal) return;
    if (llg_assertion_event_order == UINT64_MAX) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "concurrent assertion event-order overflow");
        llg_last_failure = 1;
        g.finish = 1;
        return;
    }
    uint64_t order = llg_assertion_event_order++;
    // Most publications are of a signal that clocks no assertion, and nothing
    // below acts then; nor for a change that is no edge any assertion takes
    // from the signal. An edge reaches the batches it leads through their
    // members' state bytes, then visits the other assertions it clocks in
    // registration order; each one's tests read its hot part only, and the
    // rest of the record is read when it acts. Each one it reaches is marked
    // for the Observed pass.
    if (!users) return;
    const uint8_t edges = users->assertion_edges;
    const int32_t posedge = ev_matches(old, value, LLG_EV_POSEDGE);
    const int32_t negedge = ev_matches(old, value, LLG_EV_NEGEDGE);
    if (!(edges & (1u << LLG_EV_ANY)) && !((edges & (1u << LLG_EV_POSEDGE)) && posedge) &&
        !((edges & (1u << LLG_EV_NEGEDGE)) && negedge))
        return;
    // Kept for an assertion that a control task turns on later in this step.
    users->edge_order[LLG_EV_ANY] = order;
    if (posedge) users->edge_order[LLG_EV_POSEDGE] = order;
    if (negedge) users->edge_order[LLG_EV_NEGEDGE] = order;
    for (uint32_t index = 0; index < users->batch_count; index++) {
        llg_assertion_batch_t* batch = users->batches[index];
        if (ev_matches_changed(old, value, batch->edge)) assertion_batch_edge(batch);
    }
    for (size_t at = 0; at < users->assertion_count; at++) {
        const size_t position = users->assertions[at];
        llg_assertion_hot_t* hot = &g.assertion_hot[position];
        if (!assertion_clock_live(hot) ||
            (hot->kind == LLG_ASSERTION_EXPECT && !hot->expect_active))
            continue;
        // The edge is kept while disable iff holds: the condition is tested
        // with its current value when the Observed region evaluates the
        // attempt (16.13, 16.5), so a nonblocking assignment of this time
        // step that releases it lets the attempt run (decision SB-D1).
        if (hot->clock == signal && ev_matches_changed(old, value, hot->edge)) {
            // A gated-off edge is no clock tick at all, for new attempts and
            // pending threads alike: transitions on this edge are the
            // leading clocking event (lowering rejects other forms).
            if (hot->clock_gate && !hot->clock_gate(NULL)) continue;
            if (hot->events)
                assertion_clock_event_append(hot->record, signal, hot->edge, order);
            else
                hot->edge_pending = 1;
            assertion_mark(position);
            g.assertion_edges_pending = 1;
            continue;
        }
        for (uint32_t extra_index = 0; extra_index < hot->extra_clock_count; extra_index++) {
            const llg_property_clock_t* extra = &hot->extra_clocks[extra_index];
            if (extra->signal != signal || !ev_matches(old, value, extra->edge)) continue;
            assertion_clock_event_append(hot->record, signal, extra->edge, order);
            assertion_mark(position);
            g.assertion_edges_pending = 1;
        }
    }
}

static void sequence_attempt_unlink(llg_sequence_attempt_t** link,
                                    llg_sequence_attempt_t** tail,
                                    llg_sequence_attempt_t* attempt) {
    *link = attempt->next;
    if (*tail == attempt) *tail = NULL;
}

static void sequence_list_fix_tail(llg_sequence_attempt_t* head,
                                   llg_sequence_attempt_t** tail) {
    if (*tail) return;
    for (llg_sequence_attempt_t* item = head; item; item = item->next) *tail = item;
}

/* The antecedent of an implication attempt can match no more. With no match
 * the attempt succeeds vacuously; otherwise it succeeds now only if every
 * consequent it started has already succeeded (16.13.6). */
static void sequence_antecedent_finished(llg_concurrent_assertion_t* assertion,
                                         llg_sequence_attempt_t* attempt) {
    llg_assertion_eval_t* eval = attempt->eval;
    int32_t vacuous = !attempt->matched && (!eval || !eval->decided);
    int32_t pass = attempt->matched && eval && !eval->decided && eval->pending == 0;
    if (eval && (vacuous || pass)) eval->decided = 1;
    uint64_t start = attempt->start;
    sequence_attempt_discard(attempt);
    if (vacuous) assertion_result(assertion, 1, 1, start);
    else if (pass) assertion_result(assertion, 1, 0, start);
}

static LLG_WARM int32_t run_sequence_concurrent_assertion(llg_concurrent_assertion_t* assertion,
                                                      uint64_t cycle,
                                                      sv4_t* event_clock,
                                                      int32_t event_edge, uint64_t event_time,
                                                      uint64_t event_order,
                                                      uint64_t event_tick, int32_t root_event) {
    g.sequence_current = assertion;
    llg_sequence_attempt_t** antecedent_link = &assertion->sequence_antecedents;
    while (*antecedent_link) {
        llg_sequence_attempt_t* attempt = *antecedent_link;
        if (attempt->eval && attempt->eval->decided) {
            // The attempt already failed: its further matches change nothing.
            sequence_attempt_unlink(antecedent_link, &assertion->sequence_antecedents_tail,
                                    attempt);
            sequence_attempt_discard(attempt);
            continue;
        }
        int32_t accepted = 0;
        int32_t alive = sequence_attempt_step(
            attempt, assertion, cycle, event_clock, event_edge, event_time, event_order,
            event_tick, &accepted);
        if (accepted && !sequence_spawn_consequents(assertion, attempt, cycle)) return 0;
        if (!alive) {
            sequence_attempt_unlink(antecedent_link, &assertion->sequence_antecedents_tail,
                                    attempt);
            sequence_antecedent_finished(assertion, attempt);
            if (assertion->hot->kind == LLG_ASSERTION_EXPECT && !assertion->hot->expect_active)
                return 1;
        } else {
            antecedent_link = &attempt->next;
        }
        if (g.finish) return 0;
    }
    sequence_list_fix_tail(assertion->sequence_antecedents,
                           &assertion->sequence_antecedents_tail);

    for (uint64_t starts = root_event ? assertion_root_starts(assertion) : 0; starts;
         starts--) {
        if (!assertion->antecedent_sequence) {
            llg_sequence_attempt_t* attempt = sequence_attempt_new(
                assertion->consequent_sequence, cycle, NULL, NULL);
            attempt->start = event_time;
            sequence_attempt_append(&assertion->sequence_consequents,
                                    &assertion->sequence_consequents_tail, attempt);
            continue;
        }
        llg_sequence_attempt_t* attempt = sequence_attempt_new(
            assertion->antecedent_sequence, cycle, NULL, NULL);
        attempt->start = event_time;
        attempt->eval = assertion_eval_new();
        attempt->eval_owner = 1;
        int32_t accepted = 0;
        int32_t alive = sequence_attempt_step(
            attempt, assertion, cycle, event_clock, event_edge, event_time, event_order,
            event_tick, &accepted);
        if (accepted && !sequence_spawn_consequents(assertion, attempt, cycle)) {
            sequence_attempt_discard(attempt);
            return 0;
        }
        if (alive) {
            sequence_attempt_append(&assertion->sequence_antecedents,
                                    &assertion->sequence_antecedents_tail, attempt);
        } else {
            sequence_antecedent_finished(assertion, attempt);
            if (assertion->hot->kind == LLG_ASSERTION_EXPECT && !assertion->hot->expect_active)
                return 1;
        }
        if (g.finish) return 0;
    }

    llg_sequence_attempt_t** consequent_link = &assertion->sequence_consequents;
    while (*consequent_link) {
        llg_sequence_attempt_t* attempt = *consequent_link;
        llg_assertion_eval_t* eval = attempt->eval;
        if (eval && eval->decided) {
            sequence_attempt_unlink(consequent_link, &assertion->sequence_consequents_tail,
                                    attempt);
            sequence_attempt_discard(attempt);
            continue;
        }
        int32_t accepted = 0;
        int32_t alive = sequence_attempt_step(
            attempt, assertion, cycle, event_clock, event_edge, event_time, event_order,
            event_tick, &accepted);
        if (assertion->cover_sequence) {
            // Sequence coverage reports every nonempty match of the attempt,
            // with multiplicity, as it completes and keeps the attempt until
            // no thread remains.
            for (const llg_sequence_endpoint_t* endpoint = attempt->endpoints;
                 accepted && endpoint && !g.finish; endpoint = endpoint->next) {
                if (endpoint->empty || !sequence_mult_enumerable(endpoint->mult)) continue;
                for (uint64_t match = 0; match < endpoint->mult && !g.finish; match++)
                    assertion_result(assertion, 1, 0, attempt->start);
            }
            if (alive) {
                consequent_link = &attempt->next;
            } else {
                sequence_attempt_unlink(consequent_link,
                                        &assertion->sequence_consequents_tail, attempt);
                sequence_attempt_discard(attempt);
            }
            if (g.finish) return 0;
            continue;
        }
        if (accepted || !alive) {
            sequence_attempt_unlink(consequent_link, &assertion->sequence_consequents_tail,
                                    attempt);
            // One result per evaluation attempt: a failing consequent decides
            // it at once; the last success decides it once the antecedent is
            // exhausted (16.13.6, 16.15.3 "maximum of one per attempt").
            int32_t report = 1;
            if (eval) {
                report = !eval->decided &&
                         (!accepted || (eval->pending == 1 && !eval->antecedent_live));
                if (report) eval->decided = 1;
            }
            uint64_t start = attempt->start;
            sequence_attempt_discard(attempt);
            if (report) assertion_result(assertion, accepted, 0, start);
            if (assertion->hot->kind == LLG_ASSERTION_EXPECT && !assertion->hot->expect_active)
                return 1;
            if (g.finish) return 0;
        } else {
            consequent_link = &attempt->next;
        }
    }
    sequence_list_fix_tail(assertion->sequence_consequents,
                           &assertion->sequence_consequents_tail);
    return 1;
}

/* Begin the new attempts of a leading-clock event whose accept_on or
 * reject_on condition holds; the control decides each at once. A static
 * assertion reports one such attempt only when no older attempt was
 * pending, matching its per-clock evaluation contract. */
static void abort_new_attempts(llg_concurrent_assertion_t* assertion, int32_t had_pending) {
    uint64_t starts;
    if (assertion->procedural) {
        starts = assertion_root_starts(assertion);
    } else if (assertion->lag_replaying) {
        starts = !had_pending && assertion->lag_starts;
        assertion->lag_starts = 0;
        if (starts) llg_acov_attempt(assertion->acov, assertion_event_time());
    } else {
        starts = !had_pending && assertion->hot->enabled;
        if (starts) llg_acov_attempt(assertion->acov, assertion_event_time());
    }
    for (; starts && !g.finish; starts--)
        assertion_result(assertion, assertion->abort_reject ? 0 : 1,
                         assertion->abort_reject ? 0 : 1, assertion_event_time());
}

/* Begin one attempt of a predicate assertion (no sequence or property
 * program) at the current leading-clock event. */
static void simple_attempt_begin(llg_concurrent_assertion_t* assertion) {
    int32_t antecedent = assertion->antecedent == NULL ||
                     assertion->antecedent(assertion->data) != 0;
    if (!antecedent) {
        assertion_result(assertion, 1, 1, assertion_event_time());
    } else if (assertion->overlapped) {
        assertion_result(assertion, assertion->consequent(assertion->data) != 0,
                         0, assertion_event_time());
    } else {
        assertion_attempt_enqueue(assertion);
    }
}

/* Remember the leading-clock event a procedural assertion processes in this
 * time step, so an instance maturing after it begins at it. */
static void procedural_note_tick(llg_concurrent_assertion_t* assertion,
                                 const llg_assertion_clock_event_t* event,
                                 uint64_t cycle) {
    if (!assertion->procedural) return;
    assertion->procedural_tick = g.now + 1;
    if (event) {
        assertion->procedural_event = *event;
        assertion->procedural_event.next = NULL;
    }
    assertion->procedural_cycle = cycle;
}

/* One clock event of a sequence assertion after its cycle was taken: a
 * synchronous accept/reject control at a leading-clock event, otherwise a
 * step of every thread. */
static void sequence_assertion_event(llg_concurrent_assertion_t* assertion,
                                     const llg_assertion_clock_event_t* event,
                                     int32_t root_event, uint64_t cycle) {
    if (root_event && assertion->hot->abort_condition &&
        assertion->hot->abort_condition(assertion->data)) {
        int32_t had_pending = assertion->attempts != NULL ||
                          assertion->sequence_antecedents != NULL ||
                          assertion->sequence_consequents != NULL;
        assertion_abort_attempts(assertion);
        // A synchronous accept/reject control also controls the new
        // attempt begun at this sampled leading-clock edge.
        if (!g.finish) abort_new_attempts(assertion, had_pending);
        return;
    }
    (void)run_sequence_concurrent_assertion(assertion, cycle, event->signal, event->edge,
                                            event->time, event->order, event->tick,
                                            root_event);
}

/* One leading-clock edge of a predicate assertion. */
static void simple_assertion_edge(llg_concurrent_assertion_t* assertion) {
    if (assertion->hot->abort_condition && assertion->hot->abort_condition(assertion->data)) {
        int32_t had_pending = assertion->attempts != NULL ||
                          assertion->sequence_antecedents != NULL ||
                          assertion->sequence_consequents != NULL;
        assertion_abort_attempts(assertion);
        // A synchronous accept/reject control also controls the new attempt
        // begun at this sampled edge. Emit one result even when no older
        // attempt was pending, matching the per-clock evaluation contract.
        if (!g.finish) abort_new_attempts(assertion, had_pending);
        return;
    }

    while (assertion->attempts) {
        llg_assertion_attempt_t* attempt = assertion->attempts;
        assertion->attempts = attempt->next;
        if (!assertion->attempts) assertion->attempts_tail = NULL;
        int32_t success = assertion->consequent(assertion->data) != 0;
        uint64_t start = attempt->start;
        assertion_attempt_recycle(attempt);
        assertion_result(assertion, success, 0, start);
        if (g.finish) return;
    }

    for (uint64_t starts = assertion_root_starts(assertion); starts && !g.finish; starts--)
        simple_attempt_begin(assertion);
}

static void run_concurrent_assertion(llg_concurrent_assertion_t* assertion) {
    if (assertion->future_clock) {
        future_assertion_observed(assertion);
        return;
    }
    // A clock transition is observed after Active/NBA writes, while every
    // predicate reads the immutable Preponed snapshot from this time slot.
    if (!assertion_clock_live(assertion->hot) ||
        (assertion->hot->kind == LLG_ASSERTION_EXPECT && !assertion->hot->expect_active)) {
        assertion->hot->edge_pending = 0;
        free_assertion_clock_events(assertion);
        return;
    }
    if (assertion->hot->disable && sv4_to_bool(*assertion->hot->disable)) {
        // A leading-clock event recorded before disable iff became true
        // starts an attempt that is disabled at once (40.5.3).
        int32_t root_event = assertion->hot->edge_pending;
        for (const llg_assertion_clock_event_t* event = assertion->clock_events;
             event && !root_event; event = event->next)
            root_event = event->signal == assertion->hot->clock &&
                         event->edge == assertion->hot->edge;
        assertion->hot->edge_pending = 0;
        end_assertion_attempts(assertion, 0);
        if (root_event && assertion_would_start(assertion))
            llg_acov_disabled_attempt(assertion->acov, g.now);
        if (root_event) procedural_disabled_starts(assertion);
        return;
    }
    if (assertion->property) {
        while (assertion->clock_events) {
            llg_assertion_clock_event_t* event = assertion->clock_events;
            assertion->clock_events = event->next;
            if (!assertion->clock_events) assertion->clock_events_tail = NULL;
            int32_t root_event = event->signal == assertion->hot->clock &&
                             event->edge == assertion->hot->edge;
            if (root_event) procedural_note_tick(assertion, event, 0);
            run_property_assertion(assertion, event, root_event);
            assertion_clock_event_recycle(event);
            if (g.finish) return;
        }
        return;
    }
    if (assertion->consequent_sequence) {
        while (assertion->clock_events) {
            llg_assertion_clock_event_t* event = assertion->clock_events;
            assertion->clock_events = event->next;
            if (!assertion->clock_events) assertion->clock_events_tail = NULL;
            int32_t root_event = event->signal == assertion->hot->clock &&
                             event->edge == assertion->hot->edge;
            uint64_t cycle = 0;
            if (!sequence_cycle_next(assertion, &cycle)) {
                assertion_clock_event_recycle(event);
                return;
            }
            if (root_event) procedural_note_tick(assertion, event, cycle);
            sequence_assertion_event(assertion, event, root_event, cycle);
            assertion_clock_event_recycle(event);
            if (g.finish) return;
        }
        return;
    }

    int32_t edge = assertion->hot->edge_pending;
    assertion->hot->edge_pending = 0;
    if (!edge) return;
    procedural_note_tick(assertion, NULL, 0);
    simple_assertion_edge(assertion);
}

/* Whether a leading-clock event of `assertion` waits for this Observed
 * pass (the event list or the predicate engine's pending edge). */
static int32_t assertion_root_event_pending(const llg_concurrent_assertion_t* assertion) {
    if (assertion->hot->edge_pending) return 1;
    for (const llg_assertion_clock_event_t* event = assertion->clock_events; event;
         event = event->next)
        if (event->signal == assertion->hot->clock && event->edge == assertion->hot->edge)
            return 1;
    return 0;
}

/* Begin one attempt of a procedural assertion at the leading-clock event it
 * already processed in this time step (16.15.6: an instance maturing in a
 * time step of its leading clocking event begins in this Observed region).
 * Older attempts were advanced by that event already, so only the new
 * attempt takes it. */
static void procedural_begin_at_tick(llg_concurrent_assertion_t* assertion,
                                     llg_frame_t* values) {
    if (assertion->hot->abort_condition && assertion->hot->abort_condition(assertion->data)) {
        assertion->procedural_matured = 1;
        abort_new_attempts(assertion, 0);
        return;
    }
    if (assertion->property) {
        llg_acov_attempt(assertion->acov, assertion_event_time());
        property_attempt_begin(assertion, &assertion->procedural_event, values);
        return;
    }
    if (assertion->consequent_sequence) {
        llg_sequence_attempt_t* antecedents = assertion->sequence_antecedents;
        llg_sequence_attempt_t* consequents = assertion->sequence_consequents;
        llg_sequence_attempt_t* antecedents_tail = NULL;
        llg_sequence_attempt_t* consequents_tail = NULL;
        sequence_list_fix_tail(antecedents, &antecedents_tail);
        sequence_list_fix_tail(consequents, &consequents_tail);
        assertion->sequence_antecedents = assertion->sequence_antecedents_tail = NULL;
        assertion->sequence_consequents = assertion->sequence_consequents_tail = NULL;
        assertion->procedural_matured = 1;
        const llg_assertion_clock_event_t* event = &assertion->procedural_event;
        (void)run_sequence_concurrent_assertion(
            assertion, assertion->procedural_cycle, event->signal, event->edge,
            event->time, event->order, event->tick, 1);
        // Older threads keep their place ahead of the new attempt's.
        if (antecedents) {
            sequence_list_fix_tail(assertion->sequence_antecedents,
                                   &assertion->sequence_antecedents_tail);
            antecedents_tail->next = assertion->sequence_antecedents;
            if (!assertion->sequence_antecedents)
                assertion->sequence_antecedents_tail = antecedents_tail;
            assertion->sequence_antecedents = antecedents;
        }
        if (consequents) {
            sequence_list_fix_tail(assertion->sequence_consequents,
                                   &assertion->sequence_consequents_tail);
            consequents_tail->next = assertion->sequence_consequents;
            if (!assertion->sequence_consequents)
                assertion->sequence_consequents_tail = consequents_tail;
            assertion->sequence_consequents = consequents;
        }
        return;
    }
    llg_acov_attempt(assertion->acov, assertion_event_time());
    simple_attempt_begin(assertion);
}

/* One pending instance of procedural assertion `assertion` matures in the
 * Observed region (16.15.6). In a time step of its leading clocking event
 * it begins an attempt now; otherwise it waits on the matured queue for the
 * next leading clocking event. */
static void procedural_instance_mature(llg_concurrent_assertion_t* assertion,
                                       llg_frame_t* values) {
    // This pass visits the assertion as it visited every assertion before
    // passes visited only marked ones: an attempt begun here meets its
    // disable iff condition in the same pass.
    assertion_mark((size_t)(assertion->hot - g.assertion_hot));
    if (assertion_root_event_pending(assertion)) {
        assertion->procedural_matured++;
    } else if (assertion->procedural_disabled_tick == g.now + 1) {
        assertion_disabled_start(assertion);
        llg_frame_release(values);
        return;
    } else if (assertion->procedural_tick == g.now + 1) {
        // A deferred assertion has not evaluated that event yet.
        if (assertion->future_clock) future_assertion_add_start(assertion);
        else procedural_begin_at_tick(assertion, values);
        return;
    } else {
        assertion->procedural_matured++;
    }
    if (LLG_CO_UNLIKELY(values != NULL)) queued_values_push(assertion, values);
}

/* Observed region: every pending procedural instance that no flush point
 * cleared matures, before the clock events of this pass are evaluated. */
static void procedural_assertions_mature(void) {
    for (uint32_t i = 0; g.procedural_pending_live && i < g.deferred_pending.count &&
                         !g.finish;
         i++) {
        llg_deferred_assertion_report_t* report = &g.deferred_pending.items[i];
        if (!report->live || report->kind != LLG_DEFERRED_PROCEDURAL) continue;
        llg_concurrent_assertion_t* assertion = report->procedural;
        // The saved values pass from the pending instance to the matured one.
        llg_frame_t* values = report->frame;
        report->frame = NULL;
        deferred_report_drop(report);
        procedural_instance_mature(assertion, values);
    }
}

#ifdef LLG_CO_DEBUG
/* A visit of an unmarked assertion would do nothing: it holds no clock event,
 * and a disable iff condition that holds has no attempt left to discard (its
 * watch discarded them when it became true). */
static void assertion_marks_check(void) {
    for (size_t at = 0; at < g.assertion_count; at++) {
        if (g.assertion_marks[at >> 6] & (1ULL << (at & 63u))) continue;
        const llg_concurrent_assertion_t* assertion = g.assertion_hot[at].record;
        const sv4_t* disable = g.assertion_hot[at].disable;
        if (assertion->hot->edge_pending || assertion->clock_events ||
            (disable && sv4_to_bool(*disable) && assertion_has_attempts(assertion))) {
            llg_msg(LLG_MSG_RUNTIME_ERROR, NULL,
                    "concurrent assertion %" PRIu64 " has Observed work but no mark",
                    (uint64_t)at);
            llg_last_failure = 1;
            g.finish = 1;
            return;
        }
    }
}

/* Every batch has all its members, and each member's state byte mirrors its
 * enable state and attempts, with an edge only while its batch is pending. */
static void assertion_batches_check(void) {
    for (uint32_t index = 0; index < g.assertion_batch_count; index++) {
        const llg_assertion_batch_t* batch = &g.assertion_batches[index];
        int32_t valid = batch->registered == batch->members;
        for (uint32_t member = 0; valid && member < batch->members; member++) {
            const uint32_t position = batch->positions[member];
            const uint8_t bits = g.assertion_state[position];
            valid = g.assertion_hot[position].batched &&
                    (uint8_t)(bits & ~(LLG_ASSERTION_BATCH_EDGE |
                                       LLG_ASSERTION_BATCH_SETTLED_BITS)) ==
                        assertion_batch_bits(g.assertion_hot[position].record) &&
                    (batch->pending || !(bits & LLG_ASSERTION_BATCH_EDGE));
        }
        if (!valid) {
            llg_msg(LLG_MSG_RUNTIME_ERROR, NULL,
                    "concurrent assertion batch %" PRIu32 " state is out of step", index);
            llg_last_failure = 1;
            g.finish = 1;
            return;
        }
    }
}
#endif

/* Visits the marked assertions in registration order, the order in which a
 * visit of every assertion acted. An assertion that keeps an event after its
 * visit (a stop cut it short) stays marked for the next pass. The pending
 * batches run first: they mark the members whose attempts go on. */
static int32_t run_concurrent_assertions_pass(void) {
    procedural_assertions_mature();
    if (g.finish) return 0;
    g.assertion_edges_pending = 0;
    llg_assertion_observed_order = llg_assertion_event_order;
#ifdef LLG_CO_DEBUG
    assertion_batches_check();
    if (g.finish) return 0;
#endif
    assertion_batches_run();
#ifdef LLG_CO_DEBUG
    assertion_marks_check();
    if (g.finish) return 0;
#endif
    for (size_t at = assertion_mark_next(0); at != SIZE_MAX; at = assertion_mark_next(at + 1)) {
        llg_concurrent_assertion_t* assertion = g.assertion_hot[at].record;
        if (!assertion->future_clock) assertion_unmark(at);
        run_concurrent_assertion(assertion);
        assertion_batch_refresh(assertion);
#ifdef LLG_CO_DEBUG
        // Handed-over values serve this visit only.
        assertion->hot->batch_values = 0;
#endif
        if (assertion->hot->edge_pending || assertion->clock_events) assertion_mark(at);
        if (g.finish) return 0;
    }
    return 1;
}

static LLG_WARM int32_t run_concurrent_assertions(void) {
    assertion_events_enter();
    int32_t ok = run_concurrent_assertions_pass();
    assertion_events_leave_tick();
    if (LLG_CO_UNLIKELY(g.property_async_count) && ok && !g.finish)
        property_assertions_async();
    return ok && !g.finish;
}

static void flush_assertion_attempts(void) {
    for (llg_concurrent_assertion_t* assertion = g.assertions; assertion;
         assertion = assertion->next) {
        // Queued events after the last global clock tick are never
        // evaluated (16.9.4, F.6.3).
        if (assertion->future_clock) future_assertion_drop(assertion);
        free_assertion_attempts(assertion);
        assertion_batch_refresh(assertion);
    }
}

/* A zeroed record from the current block, on a line boundary. Blocks hold
 * the records in registration order, so an Observed pass reads them in
 * address order; the first pointer of a block links it to the one before,
 * and the records start at the first line boundary after it, within one
 * record's slack (aligned_alloc is not in the MSVC C library). */
static LLG_OUTLYING llg_concurrent_assertion_t* assertion_record_alloc(const char* what) {
    const size_t stride = (sizeof(llg_concurrent_assertion_t) + LLG_ASSERTION_HOT_ALIGN - 1u) &
                          ~(size_t)(LLG_ASSERTION_HOT_ALIGN - 1u);
    if (!g.assertion_record_left) {
        size_t count = g.assertion_record_block_size ? g.assertion_record_block_size
                                                     : LLG_ASSERTION_RECORD_BLOCK_MIN;
        uint8_t* block = (uint8_t*)llg_checked_calloc(count + 1u, stride, what);
        *(void**)block = g.assertion_record_blocks;
        g.assertion_record_blocks = block;
        uintptr_t first = ((uintptr_t)block + sizeof(void*) + LLG_ASSERTION_HOT_ALIGN - 1u) &
                          ~(uintptr_t)(LLG_ASSERTION_HOT_ALIGN - 1u);
        g.assertion_record_next = block + (first - (uintptr_t)block);
        g.assertion_record_left = count;
        g.assertion_record_block_size =
            count < LLG_ASSERTION_RECORD_BLOCK_MAX / 2u ? count * 2u : LLG_ASSERTION_RECORD_BLOCK_MAX;
    }
    llg_concurrent_assertion_t* assertion = (llg_concurrent_assertion_t*)g.assertion_record_next;
    g.assertion_record_next += stride;
    g.assertion_record_left--;
    return assertion;
}

/* A new enabled assertion of `kind` on the leading clock edge, its record
 * appended to g.assertions and its hot part to g.assertion_hot. The array
 * grows by doubling, during registration only, and each record's `hot`
 * follows a move. It starts on a cache line so that every hot part fills one
 * line: one line of slack, since aligned_alloc is not in the MSVC C library.
 * The caller validated `edge` and `kind`. A batch member (`batched`) is not
 * among the assertions its clock signal lists: its batch is. */
static LLG_OUTLYING llg_concurrent_assertion_t* assertion_record_new(sv4_t* clock, int32_t edge,
                                                                    sv4_t* disable, int32_t kind,
                                                                    int32_t batched,
                                                                    const char* what) {
    if (g.assertion_count == g.assertion_hot_capacity) {
        size_t capacity = g.assertion_hot_capacity ? g.assertion_hot_capacity * 2u : 8u;
        size_t slack = (LLG_ASSERTION_HOT_ALIGN + sizeof(llg_assertion_hot_t) - 1u) /
                       sizeof(llg_assertion_hot_t);
        uint8_t* block = (uint8_t*)llg_checked_malloc(
            capacity + slack, sizeof(llg_assertion_hot_t), "assertion hot parts");
        size_t misalign = (size_t)((uintptr_t)block % LLG_ASSERTION_HOT_ALIGN);
        llg_assertion_hot_t* hots = (llg_assertion_hot_t*)(
            block + (misalign ? LLG_ASSERTION_HOT_ALIGN - misalign : 0u));
        if (g.assertion_count) memcpy(hots, g.assertion_hot, g.assertion_count * sizeof(*hots));
        for (size_t index = 0; index < g.assertion_count; index++)
            hots[index].record->hot = &hots[index];
        free(g.assertion_hot_block);
        g.assertion_hot_block = block;
        g.assertion_hot = hots;
        g.assertion_hot_capacity = capacity;
        assertion_marks_reserve(capacity);
        uint8_t* state = (uint8_t*)llg_checked_calloc(capacity, 1u, "assertion states");
        if (g.assertion_count) memcpy(state, g.assertion_state, g.assertion_count);
        free(g.assertion_state);
        g.assertion_state = state;
    }
    llg_concurrent_assertion_t* assertion = assertion_record_alloc(what);
    llg_assertion_hot_t* hot = &g.assertion_hot[g.assertion_count++];
    memset(hot, 0, sizeof(*hot));
    hot->record = assertion;
    hot->clock = clock;
    if (clock && !batched) clock_signal_add_assertion(clock, (size_t)(hot - g.assertion_hot), edge);
    hot->batched = (uint8_t)batched;
    hot->edge = (uint8_t)edge;
    hot->disable = disable;
    hot->kind = (uint8_t)kind;
    hot->enabled = 1;
    assertion->hot = hot;
    if (g.assertion_tail)
        g.assertion_tail->next = assertion;
    else
        g.assertions = assertion;
    g.assertion_tail = assertion;
    return assertion;
}

/* The flags of a predicate or sequence row: `|->`, and the kind and domain of
 * an accept_on/reject_on. */
#define ASSERTION_ROW_CONTROL_FLAGS \
    (LLG_ASSERTION_ROW_OVERLAPPED | LLG_ASSERTION_ROW_ABORT_REJECT | LLG_ASSERTION_ROW_ABORT_SYNC)

/* A row of LLG_ASSERTION_FORM_PREDICATE. */
static LLG_OUTLYING int32_t assertion_register_predicate(const assertion_entry_t* row) {
    sv4_t* clock = row->clock;
    const int32_t edge = row->edge;
    const int32_t kind = row->kind;
    const int32_t abort_reject = (row->flags & LLG_ASSERTION_ROW_ABORT_REJECT) != 0;
    const int32_t abort_sync = (row->flags & LLG_ASSERTION_ROW_ABORT_SYNC) != 0;
    if (!clock || !row->consequent || (edge != LLG_EV_POSEDGE && edge != LLG_EV_NEGEDGE) ||
        kind > LLG_ASSERTION_EXPECT || (row->flags & ~ASSERTION_ROW_CONTROL_FLAGS) ||
        ((abort_reject || abort_sync) && !row->abort_condition) || row->antecedent_sequence ||
        row->consequent_sequence || row->program || row->batch ||
        (row->pass_desc && !row->pass_desc->fn) || (row->fail_desc && !row->fail_desc->fn))
        return assertion_registration_refused("invalid concurrent assertion registration");
    llg_concurrent_assertion_t* assertion =
        assertion_record_new(clock, edge, row->disable, kind, 0, "concurrent assertion");
    assertion_disable_watch(assertion);
    assertion->antecedent = row->antecedent;
    assertion->consequent = row->consequent;
    // The entry marks the clock for changes in a turn (dependencies.c).
    clocking_edge_get(clock)->keep_ticks = 1;
    assertion->hot->abort_condition = row->abort_condition;
    assertion->pass_desc = row->pass_desc;
    assertion->fail_desc = row->fail_desc;
    assertion->pass_record = row->pass_record;
    assertion->fail_record = row->fail_record;
    assertion->overlapped = (row->flags & LLG_ASSERTION_ROW_OVERLAPPED) != 0;
    assertion->abort_reject = abort_reject;
    assertion->hot->abort_sync = (uint8_t)abort_sync;
    assertion->identity = row->identity;
    assertion->acov = kind == LLG_ASSERTION_EXPECT ? NULL : llg_acov_find(row->identity);
    assertion->label = row->label;
    assertion->location = row->location;
    assertion->scope = row->scope;
    assertion_async_abort_link(assertion);
    return 1;
}

static int32_t assertion_batch_failure(const char* what) {
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid concurrent assertion batch: %s", what);
    llg_last_failure = 1;
    g.finish = 1;
    return 0;
}

static LLG_OUTLYING int32_t assertion_batch_refused(uint32_t index) {
    (void)index;
    return assertion_batch_failure("malformed batch");
}

/* Batch `index`, its chunks still to come. */
static LLG_OUTLYING int32_t assertion_batch_row(llg_reg_reader_t* reader, const void* data,
                                                uint32_t index, void* context) {
    const llg_assertion_batch_row_t* row = (const llg_assertion_batch_row_t*)data;
    (void)context;
    sv4_t* clock = (sv4_t*)reg_object(reader, row->clock);
    if (reader->bad || !clock || !row->members || !row->chunk_members ||
        row->chunk_count != (row->members - 1u) / row->chunk_members + 1u ||
        (row->edge != LLG_EV_POSEDGE && row->edge != LLG_EV_NEGEDGE))
        return assertion_batch_failure("malformed batch");
    g.assertion_batches[index] = (llg_assertion_batch_t){
        .clock = clock,
        .positions = (uint32_t*)llg_checked_malloc(row->members, sizeof(uint32_t),
                                                   "concurrent assertion batch members"),
        .chunks = (llg_assertion_batch_fn*)llg_checked_malloc(
            row->chunk_count, sizeof(llg_assertion_batch_fn), "concurrent assertion batch chunks"),
        .members = row->members,
        .chunk_count = row->chunk_count,
        .chunk_members = row->chunk_members,
#ifdef LLG_CO_DEBUG
        .verify = (uint8_t*)llg_checked_malloc(row->chunk_members, 1,
                                               "concurrent assertion batch check"),
#endif
        .edge = (uint8_t)row->edge};
    g.assertion_batch_count = index + 1u;
    return 1;
}

/* The chunk functions of the batches in batch order: `context` is the
 * number of chunks registered before. */
static LLG_OUTLYING int32_t assertion_chunk_row(llg_reg_reader_t* reader, const void* data,
                                                uint32_t index, void* context) {
    const llg_assertion_chunk_row_t* row = (const llg_assertion_chunk_row_t*)data;
    uint32_t* batch = (uint32_t*)context;
    (void)index;
    while (*batch < g.assertion_batch_count &&
           g.assertion_batches[*batch].chunks_registered == g.assertion_batches[*batch].chunk_count)
        ++*batch;
    llg_assertion_batch_fn chunk = (llg_assertion_batch_fn)reg_function(reader, row->chunk);
    if (*batch == g.assertion_batch_count || reader->bad || !chunk)
        return assertion_batch_failure("missing chunk function");
    llg_assertion_batch_t* owner = &g.assertion_batches[*batch];
    owner->chunks[owner->chunks_registered++] = chunk;
    return 1;
}

/* Every batch is registered in one call, before any member names one, so
 * the records never move. Each member's position is the one its row takes
 * in llg_assertion_register_table. */
LLG_OUTLYING int32_t llg_assertion_register_batches(const llg_reg_table_t* tables, uint32_t count,
                                                    const llg_reg_table_t* chunks,
                                                    uint32_t chunk_tables) {
    if (!g.initialized || g.running || g.config_error)
        return assertion_batch_failure("registration outside model setup");
    if (g.assertion_batches || g.assertions || !count || !tables || !chunk_tables || !chunks)
        return assertion_batch_failure("malformed batch");
    uint64_t batches = 0;
    for (uint32_t table = 0; table < count; table++) batches += tables[table].count;
    if (!batches || batches > UINT32_MAX) return assertion_batch_failure("malformed batch");
    g.assertion_batches = (llg_assertion_batch_t*)llg_checked_calloc(
        (size_t)batches, sizeof(*g.assertion_batches), "concurrent assertion batches");
    uint32_t batch = 0;
    if (!reg_tables_register(tables, count, sizeof(llg_assertion_batch_row_t),
                             assertion_batch_row, NULL, assertion_batch_refused) ||
        !reg_tables_register(chunks, chunk_tables, sizeof(llg_assertion_chunk_row_t),
                             assertion_chunk_row, &batch, assertion_batch_refused))
        return 0;
    for (uint32_t index = 0; index < g.assertion_batch_count; index++)
        if (g.assertion_batches[index].chunks_registered != g.assertion_batches[index].chunk_count)
            return assertion_batch_failure("missing chunk function");
    return 1;
}

/* The clock signal record lists its batches once every batch is registered,
 * so the pointers it keeps never move. */
static void assertion_batch_attach(llg_assertion_batch_t* batch) {
    llg_clock_signal_t* users = clock_signal_get(batch->clock);
    users->assertion_edges |= (uint8_t)(1u << batch->edge);
    if ((users->batch_count & (users->batch_count - 1u)) == 0) {
        size_t capacity = users->batch_count ? (size_t)users->batch_count * 2u : 1u;
        llg_assertion_batch_t** batches = (llg_assertion_batch_t**)llg_checked_malloc(
            capacity, sizeof(*batches), "clock signal batches");
        if (users->batch_count)
            memcpy(batches, users->batches, (size_t)users->batch_count * sizeof(*batches));
        free(users->batches);
        users->batches = batches;
    }
    users->batches[users->batch_count++] = batch;
    // The entry marks the clock for changes in a turn (dependencies.c).
    clocking_edge_get(batch->clock)->keep_ticks = 1;
}

/* A row of LLG_ASSERTION_FORM_BATCHED: the next member of its batch. */
static LLG_OUTLYING int32_t assertion_register_batched(const assertion_entry_t* row) {
    if (row->batch >= g.assertion_batch_count)
        return assertion_batch_failure("member of an unknown batch");
    llg_assertion_batch_t* batch = &g.assertion_batches[row->batch];
    if (batch->registered >= batch->members || g.assertion_count >= UINT32_MAX ||
        (row->kind != LLG_ASSERTION_ASSERT && row->kind != LLG_ASSERTION_ASSUME) ||
        (row->flags & ~(LLG_ASSERTION_ROW_OVERLAPPED | LLG_ASSERTION_ROW_ANTECEDENT)) ||
        row->clock || row->edge || row->antecedent || row->consequent || row->abort_condition ||
        row->antecedent_sequence || row->consequent_sequence || row->program || row->pass_desc ||
        row->extra || (row->fail_desc && !row->fail_desc->fn) || llg_acov_find(row->identity))
        return assertion_batch_failure("malformed member");
    if (!batch->registered) assertion_batch_attach(batch);
    batch->positions[batch->registered] = (uint32_t)g.assertion_count;
    llg_concurrent_assertion_t* assertion = assertion_record_new(
        batch->clock, batch->edge, row->disable, row->kind, 1, "concurrent assertion");
    batch->registered++;
    assertion_disable_watch(assertion);
    // The record evaluates nothing itself: its visits read the values the
    // batch handed over.
    assertion->antecedent =
        (row->flags & LLG_ASSERTION_ROW_ANTECEDENT) ? assertion_batch_antecedent : NULL;
    assertion->consequent = assertion_batch_consequent;
    assertion->data = assertion;
    assertion->fail_desc = row->fail_desc;
    assertion->fail_record = row->fail_record;
    assertion->overlapped = (row->flags & LLG_ASSERTION_ROW_OVERLAPPED) != 0;
    assertion->identity = row->identity;
    assertion->label = row->label;
    assertion->location = row->location;
    assertion->scope = row->scope;
    return 1;
}

static int32_t valid_sequence_graph(const llg_sequence_graph_t* graph,
                                sv4_t* root_clock, int32_t root_edge) {
    if (!graph || graph->states == 0 || graph->start >= graph->states ||
        graph->accept >= graph->states ||
        (graph->transition_count != 0 && !graph->transitions) ||
        graph->first_match_state_count != 0 ||
        (graph->local_count != 0 && !graph->locals) ||
        (graph->join_count != 0 && !graph->joins))
        return 0;
    for (uint32_t index = 0; index < graph->join_count; index++) {
        const llg_sequence_join_t* join = &graph->joins[index];
        if ((join->kind != LLG_SEQUENCE_JOIN_AND && join->kind != LLG_SEQUENCE_JOIN_INTERSECT) ||
            join->left_start >= graph->states || join->right_start >= graph->states)
            return 0;
    }
    for (uint32_t index = 0; index < graph->local_count; index++) {
        const llg_sequence_local_t* local = &graph->locals[index];
        if (local->width == 0 || local->width >= LLG_SUPPORTED_WIDTH_LIMIT ||
            (local->two_state != 0 && local->two_state != 1))
            return 0;
    }
    for (uint32_t index = 0; index < graph->first_match_state_count; index++)
        if (graph->first_match_states[index] >= graph->states) return 0;
    for (uint32_t index = 0; index < graph->transition_count; index++) {
        const llg_sequence_transition_t* transition = &graph->transitions[index];
        if (transition->from >= graph->states || transition->to >= graph->states ||
            transition->max_delay < transition->min_delay ||
            (transition->atom != LLG_SEQUENCE_EPSILON && !graph->atom) ||
            transition->enter_join > graph->join_count ||
            transition->exit_join > graph->join_count)
            return 0;
        if ((transition->clock && transition->edge != LLG_EV_POSEDGE &&
             transition->edge != LLG_EV_NEGEDGE) ||
            (!transition->clock && transition->edge != 0))
            return 0;
        sv4_t* destination = transition->clock ? transition->clock : root_clock;
        int32_t destination_edge = transition->clock ? transition->edge : root_edge;
        int32_t exact_boundary = (transition->min_delay == 0 && transition->max_delay == 0) ||
                             (transition->min_delay == 1 && transition->max_delay == 1);
        if (!exact_boundary) {
            sv4_t* initial = graph->leading_clock ? graph->leading_clock : root_clock;
            int32_t initial_edge = graph->leading_clock ? graph->leading_edge : root_edge;
            if (transition->from == graph->start &&
                (destination != initial || destination_edge != initial_edge)) return 0;
            for (uint32_t j = 0; j < graph->transition_count; j++) {
                const llg_sequence_transition_t* previous = &graph->transitions[j];
                if (previous->to != transition->from) continue;
                sv4_t* source = previous->clock ? previous->clock : root_clock;
                int32_t source_edge = previous->clock ? previous->edge : root_edge;
                if (source != destination || source_edge != destination_edge) return 0;
            }
        }
        if (transition->match_count > graph->match_item_count ||
            transition->match_start > graph->match_item_count -
                transition->match_count ||
            (transition->match_count != 0 && !graph->match))
            return 0;
    }
    return 1;
}

/* A row of LLG_ASSERTION_FORM_SEQUENCE. */
static LLG_OUTLYING int32_t assertion_register_sequence(const assertion_entry_t* row) {
    sv4_t* clock = row->clock;
    const int32_t edge = row->edge;
    int32_t kind = row->kind;
    const llg_sequence_graph_t* antecedent = row->antecedent_sequence;
    const llg_sequence_graph_t* consequent = row->consequent_sequence;
    const int32_t abort_reject = (row->flags & LLG_ASSERTION_ROW_ABORT_REJECT) != 0;
    const int32_t abort_sync = (row->flags & LLG_ASSERTION_ROW_ABORT_SYNC) != 0;
    int32_t cover_sequence = kind == LLG_ASSERTION_COVER_SEQUENCE;
    if (cover_sequence) kind = LLG_ASSERTION_COVER;
    if (!clock || !valid_sequence_graph(consequent, clock, edge) ||
        (antecedent && !valid_sequence_graph(antecedent, clock, edge)) ||
        (cover_sequence && antecedent) || (edge != LLG_EV_POSEDGE && edge != LLG_EV_NEGEDGE) ||
        kind > LLG_ASSERTION_EXPECT || (row->flags & ~ASSERTION_ROW_CONTROL_FLAGS) ||
        ((abort_reject || abort_sync) && !row->abort_condition) || row->antecedent ||
        row->consequent || row->program || row->batch ||
        (row->pass_desc && !row->pass_desc->fn) || (row->fail_desc && !row->fail_desc->fn))
        return assertion_registration_refused(
            "invalid concurrent sequence assertion registration");
    llg_concurrent_assertion_t* assertion =
        assertion_record_new(clock, edge, row->disable, kind, 0, "concurrent sequence assertion");
    assertion_disable_watch(assertion);
    assertion->pass_desc = row->pass_desc;
    assertion->fail_desc = row->fail_desc;
    assertion->pass_record = row->pass_record;
    assertion->fail_record = row->fail_record;
    assertion->hot->abort_condition = row->abort_condition;
    assertion->cover_sequence = cover_sequence;
    assertion->overlapped = (row->flags & LLG_ASSERTION_ROW_OVERLAPPED) != 0;
    assertion->abort_reject = abort_reject;
    assertion->hot->abort_sync = (uint8_t)abort_sync;
    assertion->identity = row->identity;
    assertion->acov = kind == LLG_ASSERTION_EXPECT ? NULL : llg_acov_find(row->identity);
    assertion->label = row->label;
    assertion->location = row->location;
    assertion->scope = row->scope;
    assertion->antecedent_sequence = antecedent;
    assertion->consequent_sequence = consequent;
    assertion->hot->events = 1;
    assertion->antecedent_rank = antecedent ? sequence_graph_rank(antecedent) : NULL;
    assertion->consequent_rank = sequence_graph_rank(consequent);
    /* Registration precedes execution. Only sequence consumers need ticks
     * across slots, including explicit clocks in either transition graph. */
    clocking_edge_get(clock)->keep_ticks = 1;
    assertion_add_graph_clocks(assertion, antecedent);
    assertion_add_graph_clocks(assertion, consequent);
    assertion_async_abort_link(assertion);
    return 1;
}

/* The single-attempt role of the assertion just registered. */
static LLG_OUTLYING int32_t assertion_single_attempt(uint64_t identity) {
    llg_concurrent_assertion_t* assertion = g.assertion_tail;
    if (!g.initialized || g.running || g.config_error || !assertion ||
        assertion->identity != identity || assertion->hot->kind == LLG_ASSERTION_EXPECT ||
        assertion->hot->batched) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid single-attempt concurrent assertion");
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    assertion->single_attempt = 1;
    return 1;
}

/* The procedural role of the assertion just registered. */
static LLG_OUTLYING int32_t assertion_procedural(uint64_t identity, uint32_t index) {
    llg_concurrent_assertion_t* assertion = g.assertion_tail;
    if (!g.initialized || g.running || g.config_error || !assertion ||
        assertion->identity != identity || assertion->hot->kind == LLG_ASSERTION_EXPECT ||
        assertion->endpoint_event || assertion->single_attempt || assertion->procedural ||
        assertion->hot->batched || index != g.procedural_assertion_count ||
        index == UINT32_MAX) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid procedural concurrent assertion");
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    // Registration indices are dense, so a power-of-two capacity is the
    // count rounded up.
    if ((index & (index - 1u)) == 0) {
        size_t capacity = index ? (size_t)index * 2u : 1u;
        llg_concurrent_assertion_t** table = (llg_concurrent_assertion_t**)llg_checked_malloc(
            capacity, sizeof(*table), "procedural assertions");
        if (index) memcpy(table, g.procedural_assertions, (size_t)index * sizeof(*table));
        free(g.procedural_assertions);
        g.procedural_assertions = table;
    }
    g.procedural_assertions[index] = assertion;
    g.procedural_assertion_count = index + 1u;
    assertion->procedural = 1;
    return 1;
}

/* The clock gate of the assertion just registered. */
static LLG_OUTLYING int32_t assertion_gate_clock(uint64_t identity, llg_sampled_gate_fn gate) {
    llg_concurrent_assertion_t* assertion = g.assertion_tail;
    if (!g.initialized || g.running || g.config_error || !gate || !assertion ||
        assertion->identity != identity || assertion->hot->clock_gate || assertion->hot->batched) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid concurrent assertion clock gate");
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    assertion->hot->clock_gate = gate;
    return 1;
}

/* The rarer roles of the assertion `row` just registered, in the order the
 * roles depend on: the clock gate, future sampled values, the endpoint, a
 * single attempt, a procedural assertion. Fields of an absent role are zero. */
static LLG_OUTLYING int32_t assertion_register_extra(llg_reg_reader_t* reader,
                                                     const assertion_entry_t* row) {
    const llg_assertion_extra_t* extra = row->extra;
    const uint32_t known = LLG_ASSERTION_EXTRA_FUTURE | LLG_ASSERTION_EXTRA_SINGLE_ATTEMPT |
                           LLG_ASSERTION_EXTRA_PROCEDURAL;
    llg_sampled_gate_fn clock_gate = (llg_sampled_gate_fn)reg_function(reader, extra->clock_gate);
    llg_assertion_capture_fn future_capture =
        (llg_assertion_capture_fn)reg_function(reader, extra->future_capture);
    llg_event_t* endpoint_event = (llg_event_t*)reg_object(reader, extra->endpoint_event);
    const llg_reg_ref_t* endpoint_clocks =
        reg_objects(reader, extra->endpoint_clocks, extra->endpoint_slots);
    const int32_t* endpoint_edges = (const int32_t*)reg_object(reader, extra->endpoint_edges);
    if (reader->bad || (extra->flags & ~known) ||
        (!(extra->flags & LLG_ASSERTION_EXTRA_FUTURE) &&
         (future_capture || extra->future_clock || extra->future_slots)) ||
        (!endpoint_event && (endpoint_clocks || endpoint_edges || extra->endpoint_slots ||
                             extra->endpoint_index)) ||
        (!(extra->flags & LLG_ASSERTION_EXTRA_PROCEDURAL) && extra->procedural_index))
        return assertion_registration_refused("invalid concurrent assertion registration");
    return (!clock_gate || assertion_gate_clock(row->identity, clock_gate)) &&
           (!(extra->flags & LLG_ASSERTION_EXTRA_FUTURE) ||
            assertion_future(row->identity, extra->future_clock, extra->future_slots,
                             future_capture)) &&
           (!endpoint_event ||
            assertion_endpoint(row->identity, extra->endpoint_index, endpoint_event,
                               extra->endpoint_slots, endpoint_clocks, endpoint_edges)) &&
           (!(extra->flags & LLG_ASSERTION_EXTRA_SINGLE_ATTEMPT) ||
            assertion_single_attempt(row->identity)) &&
           (!(extra->flags & LLG_ASSERTION_EXTRA_PROCEDURAL) ||
            assertion_procedural(row->identity, extra->procedural_index));
}

static LLG_OUTLYING int32_t assertion_table_refused(uint32_t index) {
    (void)index;
    return assertion_registration_refused("invalid concurrent assertion registration");
}

/* The descriptor of an action field and, for a member of a shared action
 * body, its instance record. */
static LLG_OUTLYING const llg_co_desc_t* assertion_action_field(llg_reg_reader_t* reader,
                                                                uint32_t field, int32_t shared,
                                                                uint32_t member,
                                                                const void** record) {
    *record = NULL;
    if (!shared) {
        if (member) reader->bad = 1;
        return (const llg_co_desc_t*)reg_object(reader, field);
    }
    const llg_assertion_action_class_t* actions =
        (const llg_assertion_action_class_t*)reg_object(reader, field);
    if (!actions || !actions->desc || !actions->records || !actions->stride ||
        member >= actions->count || actions->desc->frame_size < sizeof(llg_instance_root_t)) {
        reader->bad = 1;
        return NULL;
    }
    *record = (const uint8_t*)actions->records + (size_t)member * actions->stride;
    return actions->desc;
}

/* Row `index` in registration order, through the registration of its form. */
static LLG_OUTLYING int32_t assertion_table_row(llg_reg_reader_t* reader, const void* data,
                                                uint32_t index, void* context) {
    const llg_assertion_row_t* row = (const llg_assertion_row_t*)data;
    (void)context;
    const uint8_t shared = LLG_ASSERTION_ROW_PASS_SHARED | LLG_ASSERTION_ROW_FAIL_SHARED;
    assertion_entry_t entry = {
        .clock = (sv4_t*)reg_object(reader, row->clock),
        .disable = (sv4_t*)reg_object(reader, row->disable),
        .abort_condition =
            (llg_concurrent_assertion_predicate_fn)reg_function(reader, row->abort_condition),
        .label = reg_text(reader, row->label),
        .location = reg_text(reader, row->location),
        .scope = reg_text(reader, row->scope),
        .extra = (const llg_assertion_extra_t*)reg_object(reader, row->extra),
        .identity = row->identity,
        .batch = row->batch,
        .form = row->form,
        .kind = row->kind,
        .edge = row->edge,
        .flags = (uint8_t)(row->flags & ~shared)};
    entry.pass_desc = assertion_action_field(
        reader, row->pass_desc, (row->flags & LLG_ASSERTION_ROW_PASS_SHARED) != 0,
        row->pass_member, &entry.pass_record);
    entry.fail_desc = assertion_action_field(
        reader, row->fail_desc, (row->flags & LLG_ASSERTION_ROW_FAIL_SHARED) != 0,
        row->fail_member, &entry.fail_record);
    if (row->form == LLG_ASSERTION_FORM_SEQUENCE) {
        entry.antecedent_sequence = (const llg_sequence_graph_t*)reg_object(reader, row->antecedent);
        entry.consequent_sequence = (const llg_sequence_graph_t*)reg_object(reader, row->consequent);
    } else if (row->form == LLG_ASSERTION_FORM_PROPERTY) {
        // A property has no antecedent: the property check refuses one.
        entry.antecedent_sequence = (const llg_sequence_graph_t*)reg_object(reader, row->antecedent);
        entry.program = (const llg_property_program_t*)reg_object(reader, row->consequent);
    } else {
        entry.antecedent =
            (llg_concurrent_assertion_predicate_fn)reg_function(reader, row->antecedent);
        entry.consequent =
            (llg_concurrent_assertion_predicate_fn)reg_function(reader, row->consequent);
    }
    if (reader->bad) return assertion_table_refused(index);
    int32_t registered;
    switch (entry.form) {
    case LLG_ASSERTION_FORM_PREDICATE: registered = assertion_register_predicate(&entry); break;
    case LLG_ASSERTION_FORM_SEQUENCE: registered = assertion_register_sequence(&entry); break;
    case LLG_ASSERTION_FORM_PROPERTY: registered = assertion_register_property(&entry); break;
    case LLG_ASSERTION_FORM_BATCHED: registered = assertion_register_batched(&entry); break;
    default: return assertion_table_refused(index);
    }
    return registered && (!entry.extra || assertion_register_extra(reader, &entry));
}

/* The rows in registration order; every batch has all its members after
 * them. */
LLG_OUTLYING int32_t llg_assertion_register_table(const llg_reg_table_t* tables, uint32_t count) {
    if (!g.initialized || g.running || g.config_error)
        return assertion_table_refused(0);
    if (!reg_tables_register(tables, count, sizeof(llg_assertion_row_t), assertion_table_row,
                             NULL, assertion_table_refused))
        return 0;
    for (uint32_t index = 0; index < g.assertion_batch_count; index++)
        if (g.assertion_batches[index].registered != g.assertion_batches[index].members)
            return assertion_batch_failure("members missing");
    return 1;
}

static LLG_OUTLYING int32_t assertion_input_refused(uint32_t index) {
    (void)index;
    return assertion_batch_failure("malformed member input");
}

/* The reader count and list of the input that a row names, or NULL for a
 * malformed row. Counting (`store` 0) gives each signal image its watch. */
static LLG_OUTLYING uint32_t** assertion_input_target(llg_reg_reader_t* reader,
                                                      const llg_assertion_input_row_t* row,
                                                      int32_t store, uint32_t** count) {
    const sv4_t* signal = (const sv4_t*)reg_object(reader, row->signal);
    const void* cells = reg_object(reader, row->cells);
    if (reader->bad || row->position >= g.assertion_count ||
        !g.assertion_hot[row->position].batched ||
        (signal != NULL) + (cells != NULL) + (row->domain != 0) != 1)
        return NULL;
    if (signal) {
        llg_sampled_value_t* item = sampled_record(signal);
        llg_sampled_watch_t* watch = item ? sampled_watch_of(item, !store) : NULL;
        if (!watch) return NULL;
        *count = &watch->reader_count;
        return &watch->readers;
    }
    if (cells) {
        llg_sampled_cells_t* item = sampled_cells_registered((uintptr_t)cells);
        if (!item) return NULL;
        *count = &item->reader_count;
        return &item->readers;
    }
    llg_sampled_domain_t* domain = find_sampled_domain(row->domain - 1u);
    if (!domain || !row->window) return NULL;
    if (domain->window < row->window) domain->window = row->window;
    *count = &domain->reader_count;
    return &domain->readers;
}

static LLG_OUTLYING int32_t assertion_input_row(llg_reg_reader_t* reader, const void* data,
                                                uint32_t index, void* context) {
    const llg_assertion_input_row_t* row = (const llg_assertion_input_row_t*)data;
    const int32_t store = *(const int32_t*)context;
    uint32_t* count = NULL;
    uint32_t** readers = assertion_input_target(reader, row, store, &count);
    if (!readers || (!store && *count == UINT32_MAX)) return assertion_input_refused(index);
    if (store) (*readers)[(*count)++] = row->position;
    else ++*count;
    return 1;
}

// The next `count` entries of the reader lists, from `at`.
static uint32_t* assertion_input_span(uint32_t** at, uint32_t* count) {
    uint32_t* span = *count ? *at : NULL;
    *at += *count;
    *count = 0;
    return span;
}

/* Two passes over the rows: the first counts each input's readers, the
 * second fills one owned list. Between them, the watched signal images
 * leave the copy list for g.sampled_watches. */
LLG_OUTLYING int32_t llg_assertion_register_inputs(const llg_reg_table_t* tables, uint32_t count) {
    if (!g.initialized || g.running || g.config_error || g.assertion_input_readers)
        return assertion_input_refused(0);
    uint64_t rows = 0;
    for (uint32_t table = 0; table < count; table++) rows += tables[table].count;
    if (!rows || rows > UINT32_MAX) return assertion_input_refused(0);
    int32_t store = 0;
    if (!reg_tables_register(tables, count, sizeof(llg_assertion_input_row_t),
                             assertion_input_row, &store, assertion_input_refused))
        return 0;
    sampled_watches_unlink();
    g.assertion_input_readers =
        (uint32_t*)llg_checked_malloc((size_t)rows, sizeof(uint32_t), "assertion inputs");
    uint32_t* at = g.assertion_input_readers;
    for (size_t index = 0; index < g.sampled_watch_count; index++)
        g.sampled_watches[index].readers =
            assertion_input_span(&at, &g.sampled_watches[index].reader_count);
    for (llg_sampled_cells_t* item = g.sampled_cells; item; item = item->next)
        item->readers = assertion_input_span(&at, &item->reader_count);
    for (size_t identity = 0; identity < g.sampled_domains_capacity; identity++)
        if (g.sampled_domains[identity])
            g.sampled_domains[identity]->readers =
                assertion_input_span(&at, &g.sampled_domains[identity]->reader_count);
    store = 1;
    return reg_tables_register(tables, count, sizeof(llg_assertion_input_row_t),
                               assertion_input_row, &store, assertion_input_refused);
}

void llg_assertion_clock_pulse(sv4_t* signal) {
    if (!signal) return;
    llg_clocking_edge_t* edge = find_clocking_edge(signal);
    if (edge && edge->time == g.now && (edge->occurred & CLOCKING_POSEDGE)) return;
    sv4_t one = sv4_from_u64(1, 1, 0);
    sv4_t zero = sv4_from_u64(0, 1, 0);
    // The pulse itself is the clock: both writes publish.
    sig_write_now(signal, one);
    sig_write_now(signal, zero);
    sv4_destroy(&one);
    sv4_destroy(&zero);
}
