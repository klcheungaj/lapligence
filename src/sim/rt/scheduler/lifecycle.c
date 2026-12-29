
// ── Public scheduler API ──────────────────────────────────────────────────────

static void free_group_storage(llg_fork_group_t* grp) {
    while (grp) {
        llg_fork_group_t* next_g = grp->next_g;
        llg_fork_child_t* c = grp->children;
        while (c) {
            llg_fork_child_t* next_c = c->next;
            free(c);
            c = next_c;
        }
        activation_release(grp->owner_activation);
        grp->owner_activation = NULL;
        free(grp);
        grp = next_g;
    }
}

static void free_proc_storage(llg_proc_t* p) {
    remove_waiters_entry(&p->wait);
    event_unlink(&p->wait);
    event_triggered_unlink(&p->wait);
    semaphore_waiter_unlink(&p->wait);
    // Likewise a kill has handed back any mailbox delivery; one left here
    // belongs to a process torn down at model close.
    mailbox_message_free(p->mailbox_delivery);
    p->mailbox_delivery = NULL;
    if (p->wait.kind == W_MAILBOX_GET || p->wait.kind == W_MAILBOX_PUT)
        mailbox_unlink_wait(&p->wait);
    wait_payload_release(&p->wait);
    wait_retained_drop(p);
    if (process_end_hook) process_end_hook(p, 0);
    value_scopes_unwind(p);
    activation_unwind_proc(p);
    llg_frame_release(p->frame);
    p->frame = NULL;
    process_local_release_all(p);
    process_handle_shutdown(p);
    free_proc_record(p);
}

static void clocking_copy_observed(void* data);

static void free_region_callbacks(void) {
    while (g.callbacks) {
        llg_region_callback_t* next = g.callbacks->next;
        if (g.callbacks->callback == clocking_copy_observed)
            free(g.callbacks->data);
        free(g.callbacks);
        g.callbacks = next;
    }
}

// Defined in fixed_arrays.c with the rest of the marked storage.
static void fixed_marked_dense_clear(size_t arrays);

// Out of line, like the rest of the cell images (sampling.c).
static LLG_OUTLYING void free_sampled_cells(void) {
    fixed_marked_dense_clear(g.sampled_cell_index_count);
    free(g.sampled_cell_index);
    g.sampled_cell_index = NULL;
    g.sampled_cell_index_count = 0;
    while (g.sampled_cells) {
        llg_sampled_cells_t* next = g.sampled_cells->next;
        if (g.sampled_cells->image)
            sv4_destroy_array(g.sampled_cells->image, g.sampled_cells->count);
        free(g.sampled_cells->image);
        free(g.sampled_cells->real_image);
        free(g.sampled_cells->listed);
        free(g.sampled_cells->changed);
        free(g.sampled_cells);
        g.sampled_cells = next;
    }
}

static void free_sampled_values(void) {
    if (g.sampled_cells) free_sampled_cells();
    address_index_release(&g.sampled_index);
    address_index_release(&g.sampled_real_index);
    while (g.sampled_reals) {
        llg_sampled_real_t* next = g.sampled_reals->next;
        free(g.sampled_reals);
        g.sampled_reals = next;
    }
    while (g.sampled_values) {
        llg_sampled_value_t* next = g.sampled_values->next;
        sv4_destroy(&g.sampled_values->value);
        free(g.sampled_values);
        g.sampled_values = next;
    }
    // A watched record is on no list unless it keeps history.
    for (size_t index = 0; index < g.sampled_watch_count; index++) {
        llg_sampled_value_t* item = g.sampled_watches[index].record;
        if (item->historied) continue;
        sv4_destroy(&item->value);
        free(item);
    }
    free(g.sampled_watches);
    g.sampled_watches = NULL;
    free(g.sampled_watch_pairs);
    g.sampled_watch_pairs = NULL;
    g.sampled_watch_count = 0;
    free(g.assertion_input_readers);
    g.assertion_input_readers = NULL;
    free(g.sampled_domain_readers);
    g.sampled_domain_readers = NULL;
    while (g.sampled) {
        llg_sampled_value_t* next = g.sampled->next;
        while (g.sampled->history) {
            llg_sampled_history_t* history = g.sampled->history;
            g.sampled->history = history->next;
            sv4_destroy(&history->value);
            free(history);
        }
        sv4_destroy(&g.sampled->value);
        free(g.sampled);
        g.sampled = next;
    }
    for (size_t identity = 0; identity < g.sampled_domains_capacity; identity++) {
        llg_sampled_domain_t* domain = g.sampled_domains[identity];
        if (!domain) continue;
        for (size_t index = 0; index < domain->capacity; index++)
            sv4_destroy(&domain->samples[index]);
        free(domain->samples);
        free(domain->ticks);
        free(domain->times);
        sv4_destroy(&domain->initial);
        sv4_destroy(&domain->current);
        free(domain);
    }
    free(g.sampled_domains);
    g.sampled_domains = NULL;
    g.sampled_domains_capacity = 0;
    for (size_t identity = 0; identity < g.sampled_clocks_capacity; identity++) {
        llg_sampled_clock_t* clock = g.sampled_clocks[identity];
        if (!clock) continue;
        free(clock->domains);
        free(clock);
    }
    free(g.sampled_clocks);
    g.sampled_clocks = NULL;
    g.sampled_clocks_capacity = 0;
    g.sampled_edge_clocks = NULL;
    g.sampled_edge_gates = 0;
}

/* Assertion clock events are recycled: every sequence assertion edge queues
 * one event and one history entry, so a free list keeps the steady state
 * allocation-free. The pool is released by free_sequence_pools(). */
static llg_assertion_clock_event_t* assertion_clock_event_alloc(void) {
    llg_assertion_clock_event_t* event = g.assertion_clock_event_pool;
    if (!event)
        return llg_checked_calloc(1, sizeof(*event), "concurrent assertion clock event");
    g.assertion_clock_event_pool = event->next;
    memset(event, 0, sizeof(*event));
    return event;
}

static void assertion_clock_event_recycle(llg_assertion_clock_event_t* event) {
    if (!event) return;
    event->next = g.assertion_clock_event_pool;
    g.assertion_clock_event_pool = event;
}

static void free_assertion_clock_events(llg_concurrent_assertion_t* assertion) {
    while (assertion && assertion->clock_events) {
        llg_assertion_clock_event_t* next = assertion->clock_events->next;
        assertion_clock_event_recycle(assertion->clock_events);
        assertion->clock_events = next;
    }
    if (assertion) {
        assertion->clock_events_tail = NULL;
        while (assertion->clock_history) {
            llg_assertion_clock_event_t* next = assertion->clock_history->next;
            assertion_clock_event_recycle(assertion->clock_history);
            assertion->clock_history = next;
        }
        assertion->clock_history_tail = NULL;
    }
}

static void sequence_attempt_discard(llg_sequence_attempt_t* attempt);
static void free_sequence_pools(void);
static void free_property_pool(void);
static void free_property_attempts(llg_concurrent_assertion_t* assertion);
static void property_inst_free(llg_property_inst_t* inst);
static void future_assertion_free(llg_concurrent_assertion_t* assertion);

/* An attempt of a predicate assertion, from those that ended or a new one;
 * the caller sets every field. A `|=>` attempt lives one clock, so an
 * assertion that keeps starting them reuses the same few. */
static llg_assertion_attempt_t* assertion_attempt_new(void) {
    llg_assertion_attempt_t* attempt = g.assertion_attempt_free;
    if (LLG_CO_UNLIKELY(!attempt))
        return (llg_assertion_attempt_t*)llg_checked_malloc(1, sizeof(*attempt),
                                                            "concurrent assertion attempt");
    g.assertion_attempt_free = attempt->next;
    return attempt;
}

static void assertion_attempt_recycle(llg_assertion_attempt_t* attempt) {
    attempt->next = g.assertion_attempt_free;
    g.assertion_attempt_free = attempt;
}

static void free_assertion_attempts(llg_concurrent_assertion_t* assertion) {
    free_assertion_clock_events(assertion);
    while (assertion->attempts) {
        llg_assertion_attempt_t* next = assertion->attempts->next;
        assertion_attempt_recycle(assertion->attempts);
        assertion->attempts = next;
    }
    assertion->attempts_tail = NULL;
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
            sequence_attempt_discard(attempt);
        }
        *tails[list_index] = NULL;
    }
    free_property_attempts(assertion);
}

/* Visit once each evaluation attempt of `assertion` that has reported no
 * result (40.5.3 "in progress"): simple attempts, property attempts,
 * sequence attempts without a shared evaluation (each its own attempt, as
 * every cover sequence attempt is), and once each undecided implication
 * evaluation, whose antecedent and consequent threads share one record and
 * its start time. With `only`, visit just the attempts that began at
 * `start`. Raises `event` for each visited attempt when `event` >= 0 and
 * returns how many were visited. */
static uint64_t assertion_attempts_visit(const llg_concurrent_assertion_t* assertion, int32_t only,
                                         uint64_t start, int32_t event) {
    uint64_t count = 0;
#define LLG_VISIT(begun)                                                                \
    do {                                                                                \
        if (only && (begun) != start) break;                                            \
        count++;                                                                        \
        if (event >= 0) llg_acov_notify(assertion->acov, event, (begun));               \
    } while (0)
    for (const llg_assertion_attempt_t* a = assertion->attempts; a; a = a->next)
        LLG_VISIT(a->start);
    for (const llg_property_inst_t* a = assertion->property_attempts; a; a = a->next)
        LLG_VISIT(a->launch.time);
    for (const llg_sequence_attempt_t* a = assertion->sequence_antecedents; a; a = a->next)
        if (!a->eval || (a->eval_owner && !a->eval->decided)) LLG_VISIT(a->start);
    for (const llg_sequence_attempt_t* a = assertion->sequence_consequents; a; a = a->next) {
        if (!a->eval) {
            LLG_VISIT(a->start);
            continue;
        }
        if (a->eval->decided || a->eval->antecedent_live) continue;
        // An evaluation whose antecedent has finished: count it at its
        // first consequent thread only.
        const llg_sequence_attempt_t* first = assertion->sequence_consequents;
        while (first->eval != a->eval) first = first->next;
        if (first == a) LLG_VISIT(a->start);
    }
#undef LLG_VISIT
    return count;
}

static uint64_t assertion_attempts_in_progress(const llg_concurrent_assertion_t* assertion) {
    return assertion_attempts_visit(assertion, 0, 0, -1);
}

/* Raise the end event of every attempt in progress of a watched assertion
 * that disable iff (`killed` 0) or a control (`killed` 1) ends. */
static void assertion_attempts_notify_end(const llg_concurrent_assertion_t* assertion, int32_t killed,
                                          int32_t only, uint64_t start) {
    (void)assertion_attempts_visit(assertion, only, start,
                                   killed ? LLG_ACOV_EVENT_KILLED : LLG_ACOV_EVENT_DISABLED);
}

/* vpiAssertionKill (39.5.2): discard the attempts of `assertion` that began
 * at `start`, counted as killed; the assertion stays enabled and keeps its
 * other attempts. */
static void assertion_kill_attempts_at(llg_concurrent_assertion_t* assertion, uint64_t start) {
    uint64_t count = assertion_attempts_visit(assertion, 1, start, -1);
    if (assertion->acov && LLG_CO_UNLIKELY(assertion->acov->watches))
        assertion_attempts_notify_end(assertion, 1, 1, start);
    llg_acov_end_attempts(assertion->acov, count, 1);
    llg_assertion_attempt_t** simple = &assertion->attempts;
    assertion->attempts_tail = NULL;
    while (*simple) {
        llg_assertion_attempt_t* attempt = *simple;
        if (attempt->start != start) {
            assertion->attempts_tail = attempt;
            simple = &attempt->next;
            continue;
        }
        *simple = attempt->next;
        assertion_attempt_recycle(attempt);
    }
    llg_sequence_attempt_t** lists[] = {&assertion->sequence_antecedents,
                                        &assertion->sequence_consequents};
    llg_sequence_attempt_t** tails[] = {&assertion->sequence_antecedents_tail,
                                        &assertion->sequence_consequents_tail};
    for (size_t list = 0; list < 2u; list++) {
        llg_sequence_attempt_t** link = lists[list];
        *tails[list] = NULL;
        while (*link) {
            llg_sequence_attempt_t* attempt = *link;
            if (attempt->start != start) {
                *tails[list] = attempt;
                link = &attempt->next;
                continue;
            }
            *link = attempt->next;
            sequence_attempt_discard(attempt);
        }
    }
    llg_property_inst_t** property = &assertion->property_attempts;
    assertion->property_attempts_tail = NULL;
    while (*property) {
        llg_property_inst_t* attempt = *property;
        if (attempt->launch.time != start) {
            assertion->property_attempts_tail = attempt;
            property = &attempt->next;
            continue;
        }
        *property = attempt->next;
        attempt->next = NULL;
        property_inst_free(attempt);
    }
}

static void free_assertions(void) {
    while (g.assertions) {
        llg_concurrent_assertion_t* next = g.assertions->next;
        free_assertion_attempts(g.assertions);
        future_assertion_free(g.assertions);
        free(g.assertions->antecedent_rank);
        free(g.assertions->consequent_rank);
        if (g.assertions->property_ranks) {
            for (uint32_t index = 0; index < g.assertions->property->sequence_count; index++)
                free(g.assertions->property_ranks[index]);
            free(g.assertions->property_ranks);
        }
        free(g.assertions->endpoint_slots);
        free(g.assertions->hot->extra_clocks);
        queued_values_clear(g.assertions);
        free(g.assertions->queued_values);
        llg_frame_release(g.assertions->expect_values);
        g.assertions = next;
    }
    g.assertion_tail = NULL;
    while (g.assertion_record_blocks) {
        void* next = *(void**)g.assertion_record_blocks;
        free(g.assertion_record_blocks);
        g.assertion_record_blocks = next;
    }
    g.assertion_record_next = NULL;
    g.assertion_record_left = 0;
    g.assertion_record_block_size = 0;
    while (g.assertion_attempt_free) {
        llg_assertion_attempt_t* next = g.assertion_attempt_free->next;
        free(g.assertion_attempt_free);
        g.assertion_attempt_free = next;
    }
    free(g.assertion_hot_block);
    g.assertion_hot_block = NULL;
    g.assertion_hot = NULL;
    free(g.assertion_marks);
    g.assertion_marks = NULL;
    free(g.assertion_mark_words);
    g.assertion_mark_words = NULL;
    free(g.assertion_state);
    g.assertion_state = NULL;
    for (uint32_t index = 0; index < g.assertion_batch_count; index++) {
        free(g.assertion_batches[index].positions);
        free(g.assertion_batches[index].chunks);
#ifdef LLG_CO_DEBUG
        free(g.assertion_batches[index].verify);
#endif
    }
    free(g.assertion_batches);
    g.assertion_batches = NULL;
    g.assertion_batch_count = 0;
    g.assertion_batches_pending = NULL;
    g.assertion_count = 0;
    g.assertion_hot_capacity = 0;
    g.async_aborts = NULL;
    g.async_aborts_tail = NULL;
    // The condition watches end with the other watches (free_value_watches).
    value_watch_disable = 0;
    for (size_t index = 0; index < g.assertion_disable_count; index++) {
        free(g.assertion_disables[index]->positions);
        free(g.assertion_disables[index]);
    }
    free(g.assertion_disables);
    g.assertion_disables = NULL;
    g.assertion_disable_count = 0;
    address_index_release(&g.assertion_disable_index);
    free(g.sequence_endpoints);
    g.sequence_endpoints = NULL;
    g.sequence_endpoint_count = 0;
    free(g.procedural_assertions);
    g.procedural_assertions = NULL;
    g.procedural_assertion_count = 0;
}

static void free_clocking_edges(void) {
    while (g.clocking_edges) {
        llg_clocking_edge_t* next = g.clocking_edges->next;
        free(g.clocking_edges);
        g.clocking_edges = next;
    }
    free(g.clocking_index);
    g.clocking_index = NULL;
    address_filter_release(&g.clocking_filter);
    g.clocking_capacity = 0;
    g.clocking_count = 0;
    g.clocking_used = 0;
    clocking_bounds_reset();
}

static void free_clocking_drives(void) {
    while (g.clocking_drives) {
        llg_clocking_drive_t* next = g.clocking_drives->next;
        free_clocking_drive(g.clocking_drives);
        g.clocking_drives = next;
    }
    g.clocking_drives_tail = NULL;
    free(g.clocking_drive_sources);
    g.clocking_drive_sources = NULL;
    g.clocking_drive_source_count = 0;
    g.clocking_drive_source_capacity = 0;
    g.clocking_drive_event_refs = 0;
}

static void free_q_queues(void) {
    while (g.q_queues) {
        llg_q_queue_t* queue = g.q_queues;
        g.q_queues = queue->next;
        while (queue->head) {
            llg_q_entry_t* entry = queue->head;
            queue->head = entry->next;
            free(entry);
        }
        free(queue);
    }
}

static void free_mailboxes(void) {
    while (g.mailboxes) {
        llg_mailbox_t* mailbox = g.mailboxes;
        g.mailboxes = mailbox->next;
        if (mailbox->dependency) {
            llg_clocking_forget_signal(mailbox->dependency);
            sv4_destroy(mailbox->dependency);
            free(mailbox->dependency);
            mailbox->dependency = NULL;
        }
        while (mailbox->head) {
            llg_mailbox_message_t* message = mailbox_message_pop(mailbox);
            mailbox_value_destroy(&message->value);
            free(message);
        }
        free(mailbox);
    }
}

static void module_paths_release(void); // scheduler/nets.c
static void timing_checks_release(void); // scheduler/timing_checks.c
static void sdf_release(void); // scheduler/sdf.c
static void sdf_port_stages_release(void); // scheduler/sdf.c
static void switches_release(void); // scheduler/switches.c
static void llg_fcov_release(void); // coverage/fsm.c
static void llg_tcov_finish(void);  // coverage/code.c

void llg_rt_cleanup(void) {
    changes_release();
    gc_release_registrations();
    llg_cr_session_release_all();
    llg_cov_end_of_run();
    llg_cov_release_all();
    llg_rt_report_summary();
    value_scopes_unwind(NULL);
    while (root_reference_top) llg_ref_scope_end(root_reference_top);
    for (int32_t i = 0; i < g.force_count; i++) force_free_entry(&g.force_table[i]);
    module_paths_release();
    switches_release();
    timing_checks_release();
    sdf_release();
    while (g.inertial_drivers) {
        llg_inertial_t* driver = g.inertial_drivers;
        g.inertial_drivers = driver->next_all;
        *driver->handle = NULL;
        if (driver->queue) {
            free(driver->queue->times);
            free(driver->queue->states);
            free(driver->queue);
        }
        sv4_destroy(&driver->current);
        sv4_destroy(&driver->value);
        sv4_destroy(&driver->mask);
        free(driver);
    }
    sdf_port_stages_release();
    free_all_nbas();
    free_deferred_triggers();
    free_deferred_assertions();
    free_assertion_rules();
    free_sets_release();
    // Groups own only child-list nodes; process objects are owned once by
    // all_procs and are released separately below.
    for (int32_t i = 0; i < g.n_procs; i++) {
        llg_proc_t* p = g.all_procs[i];
        if (p && p->fork_groups) {
            free_group_storage(p->fork_groups);
            p->fork_groups = NULL;
            p->fork_groups_tail = NULL;
            p->pending_fork_groups = NULL;
        }
        if (p && p->held_groups) {
            free_group_storage(p->held_groups);
            p->held_groups = NULL;
        }
    }
    free_group_storage(g.zombie_groups);
    g.zombie_groups = NULL;

    while (g.strobes) {
        llg_strobe_t* next = g.strobes->next;
        free(g.strobes->fmt);
        if (g.strobes->typed) {
            llg_fmt_args_destroy(g.strobes->typed_work, g.strobes->n);
            free(g.strobes->typed_work);
            free(g.strobes->scope);
        } else {
            sv4_destroy_array(g.strobes->work, (size_t)g.strobes->n);
            free(g.strobes->work);
        }
        free(g.strobes);
        g.strobes = next;
    }
    llg_monitors_free_all();
    free_region_callbacks();
    free_sampled_values();
    free_assertions();
    free_clock_signals();
    llg_acov_events_release();
    llg_fcov_release();
    llg_tcov_finish();
    g.assertions_ended = 0;
    free_sequence_pools();
    free_clocking_edges();
    free_clocking_drives();
    free_q_queues();
    llg_string_destroy(&g.time_format.suffix);

    free_delayed_calls();
    domains_release();
    for (int32_t i = 0; i < g.n_procs; i++) {
        if (g.all_procs[i]) free_proc_storage(g.all_procs[i]);
    }
    for (int32_t level = 0; level < g.proc_free_levels; level++)
        free(g.proc_free_bits[level]);
    free_value_watches();
    // Its subscriptions leave their rows while the row index still exists.
    comb_release();
    free(g.wait_sources);
    address_filter_release(&g.wait_source_filter);
    row_links_release();
    wait_source_lifetime = ++wait_source_inserts;
    ++wait_source_new_bits;
    free(g.all_procs);
    g.all_procs = NULL;
    g.all_procs_capacity = 0;
    free(g.force_table);
    g.force_table = NULL;
    g.force_capacity = 0;
    free_mailboxes();
    // Containers owned by the model may still name these objects; they
    // only drop handles at model close and never dereference them. The
    // handle hooks stay installed so that model teardown after this
    // cleanup still releases counted handles held by containers.
    free_dynamic_events();
    reap_retired_procs();
    rng_scopes_free();
    llg_container_set_rng_source(NULL);
    llg_container_set_index_stop(NULL);
    while (g.programs) {
        llg_program_t* next = g.programs->next;
        free(g.programs);
        g.programs = next;
    }
    while (g.semaphores) {
        llg_semaphore_t* semaphore = g.semaphores;
        g.semaphores = semaphore->next_all;
        while (semaphore->wait_head) {
            llg_semaphore_wait_t* next = semaphore->wait_head->next;
            free(semaphore->wait_head);
            semaphore->wait_head = next;
        }
        semaphore->wait_tail = NULL;
        free(semaphore);
    }
    // External HDL references may keep terminal process identities alive, but
    // no handle may retain a pointer into the context being reset below.
    // A pinned handle's permanent reference ends here; counted holders that
    // outlive the context release (and then free) theirs later.
    llg_process_handle_t* handle = g.process_handles;
    while (handle) {
        llg_process_handle_t* next = handle->next;
        handle->linked = 0;
        handle->prev_link = NULL;
        handle->next = NULL;
        if (handle->pinned) {
            handle->pinned = 0;
            llg_process_release(handle);
        }
        handle = next;
    }
    g.process_handles = NULL;
    llg_file_cleanup();
    if (llg_event_generation == UINT64_MAX) {
        // A process cannot execute enough complete runtime lifetimes to wrap
        // this counter in practice. Keep the fallback deterministic if a
        // hostile embedding nevertheless reaches the boundary.
        llg_event_generation = 1;
    } else {
        llg_event_generation++;
    }
    // Rows freed by any release above wait in the pool until here.
    while (g.wait_source_free) {
        llg_wait_source_t* next = g.wait_source_free->next;
        free(g.wait_source_free);
        g.wait_source_free = next;
    }
    change_narrow_blocks_release();
    words_release();
    nba_pool_release();
    memset(&g, 0, sizeof(g));
    while (llg_dependency_bindings) {
        llg_dependency_binding_t* next = llg_dependency_bindings->next;
        free(llg_dependency_bindings);
        llg_dependency_bindings = next;
    }
    free(llg_dependency_index);
    llg_dependency_index = NULL;
    address_filter_release(&llg_dependency_filter);
    free(late_ranges);
    late_ranges = NULL;
    late_range_count = 0;
    late_ranges_sorted = 0;
    late_low = UINTPTR_MAX;
    late_high = 0;
    sv4_destroy(&marker_values[0]);
    sv4_destroy(&marker_values[1]);
    llg_dependency_index_capacity = 0;
    llg_dependency_binding_count = 0;
    // Scopes released by anything above wait in the cache until here.
    value_scope_cache_release();
    llg_rt_co_cache_release();
}

void llg_rt_init_with_args_and_precision(int32_t argc, char** argv,
                                         uint64_t precision_fs) {
    llg_rt_cleanup();
    llg_warn_host_stack_limit();
    llg_last_failure = 0;
    llg_last_config_error = 0;
    llg_fatal_severity_ran = 0;
    llg_skip_final_procedures = 0;
    memset(llg_severity_counts, 0, sizeof(llg_severity_counts));
    memset(llg_assertion_failure_counts, 0, sizeof(llg_assertion_failure_counts));
    llg_assertion_cover_count = 0;
    llg_assertion_vacuous_total = 0;
    llg_assertion_event_order = 0;
    llg_assertion_observed_order = 0;
    finals_release(); // a fresh run never inherits final registrations
    llg_n_finals = 0;
    if (precision_fs == 0) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "runtime precision must be non-zero");
        llg_last_failure = 1;
        llg_last_config_error = 1;
        g.config_error = 1;
        return;
    }
    llg_timeformat_defaults(precision_fs);
    if (!configure_limits() || !configure_stop_policy() ||
        !configure_index_checks() || !configure_output_files() ||
        !gc_runtime_init()) {
        llg_last_failure = 1;
        llg_last_config_error = 1;
        g.config_error = 1;
        return;
    }
    llg_configured_stop_policy = g.stop_policy;
    g.initialized = 1;
    g.static_init_phase = 1;
    install_value_handle_hooks();
    g.current_region = LLG_REGION_PREPONED;
    llg_rng_state_seed(&g.rng_root, LLG_RNG_DEFAULT_SEED);
    llg_container_set_rng_source(llg_container_thread_rng);
    llg_container_set_index_stop(g.index_checks ? llg_rt_index_stop : NULL);
    g.argc = argc > 0 ? argc : 0;
    g.argv = g.argc > 0 ? argv : NULL;
}

void llg_rt_init_with_args(int32_t argc, char** argv) {
    llg_rt_init_with_args_and_precision(argc, argv, 1);
}

void llg_rt_init_with_precision(uint64_t precision_fs) {
    llg_rt_init_with_args_and_precision(0, NULL, precision_fs);
}

void llg_rt_init(void) {
    llg_rt_init_with_args_and_precision(0, NULL, 1);
}
