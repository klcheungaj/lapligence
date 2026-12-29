
// Delayed NBAs due now have joined the queues when the step loop advanced
// time (step_advanced, scheduler.c).
static int32_t nba_due(llg_region_t region) {
#ifdef LLG_CO_DEBUG
    if (g.delayed_nba_buckets && g.delayed_nba_buckets->time <= g.now) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "delayed nonblocking update due outside the queues");
        abort();
    }
#endif
    return g.nba_queues[region].head != NULL ||
           (region == LLG_REGION_NBA && g.nba_shadow_head != NULL);
}

// SV 11.9 checks a member assignment against the tag current when it is
// performed. A member NBA is performed here, so a blocking or other-process
// retag after issue makes the queued member write a runtime error; the
// write is dropped rather than storing one member's payload under another
// member's tag (SV 7.3.2).
static int32_t nba_tag_commit_valid(const llg_ref_view_t* view, const sv4_t* target) {
    size_t failed = 0;
    if (llg_ref_view_valid(view, target, &failed)) return 1;
    const char* member = "<unknown>";
    if (failed < view->tag_check_count && view->tag_checks[failed].member_name)
        member = view->tag_checks[failed].member_name;
    llg_rt_mark_failed();
    llg_msg(LLG_MSG_RUNTIME_FAILURE, view->location, "nonblocking write to tagged-union member %s found an inactive tag at commit", member);
    fflush(stderr);
    llg_rt_note_error(0, "nonblocking write to an inactive tagged-union member", view->location);
    return 0;
}

static LLG_OUTLYING void nba_apply_process(const llg_nba_t* next) {
    llg_process_handle_t** target = next->native.process.target;
    llg_process_handle_t* previous = *target;
    if (previous == next->native.process.value) return;
    llg_process_assign(target, next->native.process.value);
    llg_handle_changed(next->native.process.dependency, (void* const*)target, previous);
}

static LLG_HOT void apply_packed_nba(llg_nba_t* next) {
    sv4_t* target = next->target;
    int32_t forced = 0;
    if (next->net_target) {
        if (next->net_slot < 0 || next->net_slot >= next->net_target->n_drivers)
            return;
        target = next->net_target->drivers[next->net_slot];
    } else if (llg_is_forced(target)) {
        forced = 1;
    }
    if (!target) return;
    if (next->tag_view && !nba_tag_commit_valid(next->tag_view, target)) return;
    sv4_t value = (next->has_mask || next->has_range)
                      ? sv4_clone(target)
                      : sv4_clone(&next->value);
    if (next->has_mask) {
        llg_sv4_masked_merge(&value, next->value, *next->mask);
    } else if (next->has_range) {
        nba_range_set(&value, next->range_offset, next->range_width, next->value);
    }
    // Bits a force leaves uncovered still take the update (10.6.2).
    if (next->net_target) llg_net_write(next->net_target, next->net_slot, value);
    else if (forced) force_write_unforced(target, value);
    else sig_write(target, value);
    sv4_destroy(&value);
}

static LLG_HOT void apply_nba_target(llg_nba_t* next) {
    switch (next->kind) {
    case LLG_NBA_KIND_PACKED: apply_packed_nba(next); break;
    case LLG_NBA_KIND_FIXED: fixed_array_apply(next->fixed_target, next->fixed_value); break;
    case LLG_NBA_KIND_EVENT: event_trigger_object(next->event_target); break;
    case LLG_NBA_KIND_STRING:
        if (next->native.string.target) {
            llg_string_move(next->native.string.target, next->native.string.value);
            next->native.string.value = (llg_string_t){0};
        }
        break;
    case LLG_NBA_KIND_VALUES: {
        llg_dyn_value_array_t* payload = next->native.values.payload;
        if (next->native.values.whole) {
            llg_dyn_value_copy(next->native.values.target, payload);
        } else {
            sv4_t zero = sv4_from_u64(0, 64, 1);
            llg_dyn_value_copy_range(next->native.values.target, next->value,
                                     payload, zero, payload->size);
            sv4_destroy(&zero);
        }
        break;
    }
    case LLG_NBA_KIND_CONTAINER: {
        void* target = next->native.container.target;
        void* payload = next->native.container.payload;
        switch (next->native.container.kind) {
        case LLG_NBA_CONTAINER_DYN: llg_dyn_copy(target, payload); break;
        case LLG_NBA_CONTAINER_QUEUE: llg_queue_copy(target, payload); break;
        case LLG_NBA_CONTAINER_ASSOC: llg_assoc_copy(target, payload); break;
        case LLG_NBA_CONTAINER_DYN_VALUE: llg_dyn_value_copy(target, payload); break;
        case LLG_NBA_CONTAINER_QUEUE_VALUE: llg_queue_value_copy(target, payload); break;
        default: llg_assoc_value_copy(target, payload); break;
        }
        break;
    }
    case LLG_NBA_KIND_PROCESS: nba_apply_process(next); break;
    case LLG_NBA_KIND_HANDLE: {
        // Handle storage publishes its change marker on a changed value,
        // matching a blocking handle write.
        void** target = next->native.chandle.target;
        if (target && *target != next->native.chandle.value) {
            void* previous = *target;
            *target = next->native.chandle.value;
            llg_handle_changed(next->native.chandle.dependency, (void* const*)target, previous);
        }
        break;
    }
    case LLG_NBA_KIND_REAL:
        if (!llg_is_real_forced(next->real_target))
            real_write(next->real_target, next->real_value);
        break;
    default: break;
    }
}

// What follows the commit of a located NBA: the readers of the array it
// wrote into and the contents marker of an observed record.
static LLG_OUTLYING void nba_located_committed(const llg_nba_locator_t* locator) {
    if (locator->array) llg_dyn_value_touch(locator->array);
    if (locator->marker) llg_record_changed(locator->marker);
}

// A write to an item of a native value finds the item now: a whole write
// since issue may have replaced the value tree. The element position was
// fixed at issue; one out of range writes nothing (SV 7.4.6).
static void apply_located_nba(llg_nba_t* next) {
    const llg_nba_locator_t* locator = next->locator;
    if (locator->bound) {
        bound_update_end(locator->bound);
        if (!locator->root && !locator->array) {
            apply_nba_target(next);
            return;
        }
    }
    llg_value_t* item = locator->root;
    if (locator->array)
        item = llg_dyn_value_element_cell(locator->array, locator->indices,
                                          locator->index_count);
    if (!item) return;
    for (size_t step = 0; step < locator->item_count; ++step) {
        if (locator->items[step] == LLG_NATIVE_ITEM_INVALID) return;
        item = llg_value_item_at(item, locator->items[step]);
    }
    if (next->kind == LLG_NBA_KIND_CONTAINER) {
        const void* payload = next->native.container.payload;
        switch (next->native.container.kind) {
        case LLG_NBA_CONTAINER_DYN: llg_value_item_from_dyn(item, payload); break;
        case LLG_NBA_CONTAINER_QUEUE: llg_value_item_from_queue(item, payload); break;
        case LLG_NBA_CONTAINER_DYN_VALUE: llg_value_item_from_dyn_value(item, payload); break;
        case LLG_NBA_CONTAINER_QUEUE_VALUE: llg_value_item_from_queue_value(item, payload); break;
        case LLG_NBA_CONTAINER_ASSOC: llg_value_item_from_assoc(item, payload); break;
        case LLG_NBA_CONTAINER_ASSOC_VALUE: llg_value_item_from_assoc_value(item, payload); break;
        default: break;
        }
        nba_located_committed(locator);
        return;
    }
    switch (next->kind) {
    case LLG_NBA_KIND_STRING: next->native.string.target = &item->value.string; break;
    case LLG_NBA_KIND_HANDLE:
    case LLG_NBA_KIND_PROCESS: next->native.chandle.target = &item->value.handle; break;
    case LLG_NBA_KIND_REAL: next->real_target = &item->value.real; break;
    case LLG_NBA_KIND_PACKED: next->target = &item->value.packed; break;
    default: break;
    }
    apply_nba_target(next);
    nba_located_committed(locator);
}

static LLG_HOT void apply_nba(llg_nba_t* next) {
    if (next->locator) apply_located_nba(next);
    else apply_nba_target(next);
}

// Whether the check marks members for `change`, in the order of the records:
// a packed or real record (both have rows) settles in the first pass, and
// its walk reaches the members' subscription of a `comb` row unless a store
// or commit marked them already (comb_marked). A late cell's record marks
// them in the second pass, after every commit of the batch.
static inline int32_t nba_change_marks_members(llg_change_entry_t entry) {
    const llg_change_narrow_t* narrow = change_entry_narrow(entry);
    if (narrow) return !narrow->cursor.source->narrow_marked && narrow->cursor.source->comb;
    const llg_change_t* change = change_entry_full(entry);
    return change && (change->kind == LLG_CHANGE_PACKED || change->kind == LLG_CHANGE_REAL) &&
           !change->comb_marked && change->cursor.source->comb && !change->cursor.source->late;
}

// Whether a record from g.changes[*seen] on, which `*seen` passes, marks
// members at the check (nba_change_marks_members). Called after the commits
// that open records, out of line like comb_commit_store.
static LLG_WARM LLG_NOINLINE int32_t nba_comb_marks_pending(size_t* seen) {
    for (; *seen < g.change_count; ++*seen)
        if (nba_change_marks_members(g.changes[*seen])) return 1;
    return 0;
}

// Queued updates and held shadows commit in issue order: a shadow at the
// sequence of the batch's first update that changes its target, with the
// value of the last update. So every storage is first written where the
// first record of the batch to change it would have been, and the change
// records open, and the check settles them, in the same order. A shadow
// whose target nothing observes but the consumers of every write opens no
// record: its commit is a plain store (nba_shadow_plain). One whose target
// only members read is a member's store, which marks them
// (comb_commit_store). The members one level of the logic queues run in the
// order of their marks (T1-D15, T1-D17), which the check gives in the order
// of the records: so a commit marks readers itself only until the batch
// opens a record whose check marks members (`pending`), and the members are
// marked in the order of the first writes either way.
static LLG_HOT void commit_nbas(llg_region_t region) {
    // Also for a commit outside the step loop, which advances no time.
    promote_delayed_nbas();
    llg_nba_queue_t* queue = &g.nba_queues[region];
    int32_t shadows = region == LLG_REGION_NBA;
    // Updates that matured from an earlier slot lead the queue and are a batch
    // of their own: a later update of this slot undoing one is still a change.
    // Shadows hold updates of this slot only.
    int32_t matured = queue->head && queue->head->sequence < g.nba_slot_sequence;
    change_defer_active = 1;
    size_t seen = 0;
    int32_t pending = nba_comb_marks_pending(&seen);
#ifdef LLG_CO_DEBUG
    // The records open at the last commit that marked members.
    size_t marked_ahead = 0;
#endif
    for (;;) {
        llg_nba_t* next = queue->head;
        llg_nba_shadow_t* shadow = shadows ? g.nba_shadow_head : NULL;
        if (shadow && (!next || shadow->sequence < next->sequence)) {
            if (matured) {
                matured = 0;
                change_check();
                seen = 0;
                pending = 0;
            }
            nba_shadow_take(shadow);
            llg_wait_source_t* row = nba_shadow_row(shadow);
            if (!row) {
                if (nba_shadow_plain(shadow)) {
                    nba_shadow_store(shadow);
                    continue;
                }
            } else if (!pending && comb_commit_store(row, shadow->target, &shadow->value)) {
#ifdef LLG_CO_DEBUG
                marked_ahead = g.change_count;
#endif
                continue;
            }
            sig_write_at(shadow->target, shadow->value, change_defer_active, row);
            pending = pending || nba_comb_marks_pending(&seen);
            continue;
        }
        if (!next) break;
        if (matured && next->sequence >= g.nba_slot_sequence) {
            matured = 0;
            change_check();
            seen = 0;
            pending = 0;
        }
        nba_queue_remove(queue, next);
        apply_nba(next);
        nba_destroy(next);
        pending = pending || nba_comb_marks_pending(&seen);
    }
#ifdef LLG_CO_DEBUG
    // No record opened before a commit that marked members may mark them at
    // the check, which would come first.
    for (size_t i = 0; i < marked_ahead; i++) {
        if (nba_change_marks_members(g.changes[i])) {
            llg_msg(LLG_MSG_INTERNAL, NULL,
                    "nonblocking commit marked members ahead of a record's check");
            abort();
        }
    }
#endif
    change_defer_active = 0;
    change_check();
}
