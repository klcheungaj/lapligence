
static uint64_t nba_next_sequence(void) {
    if (g.nba_sequence == UINT64_MAX) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "nonblocking assignment sequence overflow");
        abort();
    }
    return g.nba_sequence++;
}

static LLG_HOT llg_nba_t* new_nba_in_region(uint64_t ticks, llg_region_t region) {
    if (!region_can_mutate("nonblocking scheduling")) return NULL;
    // An update whose time would pass the last 64-bit time takes effect in
    // the current time slot's NBA region, as industry-standard simulators
    // do (decision S01-D2).
    if (ticks > UINT64_MAX - g.now) ticks = 0;
    // Zeroed: a packed update with no target yet, mask, range or checks;
    // the caller sets another kind before its payload.
    llg_nba_t* n = nba_take();
    n->locator = g.nba_locator;
    g.nba_locator = NULL;
    n->time = g.now + ticks;
    n->sequence = nba_next_sequence();
    n->region = (uint8_t)region;
    return n;
}

static llg_region_t nba_region(void) {
    return region_is_reactive(g.current_region) ? LLG_REGION_RE_NBA : LLG_REGION_NBA;
}

static llg_nba_t* new_nba(uint64_t ticks) {
    return new_nba_in_region(ticks, nba_region());
}

static llg_nba_t* new_clocking_nba(uint64_t ticks) {
    return new_nba_in_region(ticks, LLG_REGION_RE_NBA);
}

static void nba_queue_append(llg_nba_queue_t* queue, llg_nba_t* n) {
    n->queue_next = NULL;
    n->queue_prev = queue->tail;
    if (queue->tail) queue->tail->queue_next = n;
    else queue->head = n;
    queue->tail = n;
}

static void nba_queue_remove(llg_nba_queue_t* queue, llg_nba_t* n) {
    if (n->queue_prev) n->queue_prev->queue_next = n->queue_next;
    else queue->head = n->queue_next;
    if (n->queue_next) n->queue_next->queue_prev = n->queue_prev;
    else queue->tail = n->queue_prev;
    n->queue_next = NULL;
    n->queue_prev = NULL;
}

// The `next` of the last held shadow, so that a held shadow never has NULL.
static llg_nba_shadow_t nba_shadow_end;

// `shadow`, the head of the held list, leaves it; the commit writes it.
static void nba_shadow_take(llg_nba_shadow_t* shadow) {
    llg_nba_shadow_t* next = shadow->next == &nba_shadow_end ? NULL : shadow->next;
    g.nba_shadow_head = next;
    if (!next) g.nba_shadow_tail = NULL;
    shadow->next = NULL;
}

static llg_nba_bucket_t* delayed_nba_bucket(uint64_t time) {
    llg_nba_bucket_t** slot = &g.delayed_nba_buckets;
    while (*slot && (*slot)->time < time) slot = &(*slot)->next;
    if (*slot && (*slot)->time == time) return *slot;
    llg_nba_bucket_t* bucket = (llg_nba_bucket_t*)llg_checked_calloc(
        1, sizeof(*bucket), "delayed nonblocking assignment bucket");
    bucket->time = time;
    bucket->next = *slot;
    *slot = bucket;
    return bucket;
}

static void nba_hold_destroy(llg_nba_hold_t* hold) {
    if (hold->prev) hold->prev->next = hold->next;
    else g.nba_holds = hold->next;
    if (hold->next) hold->next->prev = hold->prev;
    free(hold);
}

void* llg_nba_hold_new(void) {
    llg_nba_hold_t* hold = llg_checked_calloc(1, sizeof(*hold), "nonblocking assignment");
    hold->issued = g.now;
    hold->next = g.nba_holds;
    if (g.nba_holds) g.nba_holds->prev = hold;
    g.nba_holds = hold;
    return hold;
}

void llg_nba_hold_open(void* held) {
    g.nba_hold_open = held;
}

void llg_nba_hold_close(void) {
    g.nba_hold_open = NULL;
}

static LLG_HOT void enqueue_nba(llg_nba_t* n) {
    if (!n) return;
    if (g.nba_hold_open) {
        llg_nba_hold_t* hold = g.nba_hold_open;
        n->queue_next = NULL;
        if (hold->tail) hold->tail->queue_next = n;
        else hold->head = n;
        hold->tail = n;
        return;
    }
    if (n->time == g.now) {
        nba_queue_append(&g.nba_queues[n->region], n);
    } else {
        llg_nba_bucket_t* bucket = delayed_nba_bucket(n->time);
        nba_queue_append(&bucket->queues[n->region], n);
    }
}

static sv4_t nba_range_slice(uint32_t target_width, sv4_t value,
                             const sv4_select_plan_t* plan, int32_t reverse,
                             uint32_t* offset, uint32_t* width) {
    if (plan->storage_width != target_width) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "selected NBA storage width mismatch");
        abort();
    }
    *offset = plan->storage_lsb;
    *width = plan->count;
    return sv4_select_plan_slice(value, plan, reverse);
}

static void nba_capture_range(llg_nba_t* n, uint32_t target_width,
                              sv4_t value, const sv4_select_plan_t* plan,
                              int32_t reverse) {
    n->value = nba_range_slice(target_width, value, plan, reverse,
                               &n->range_offset, &n->range_width);
    n->has_range = 1;
}

// Store a slice nba_range_slice captured into `value`, the target's whole
// value; an empty slice (no valid bit) stores nothing.
static void nba_range_set(sv4_t* value, uint32_t offset, uint32_t width, sv4_t slice) {
    if (!width) return;
    sv4_select_plan_t plan = {llg_sv4_width(*value), width, offset, 0, width};
    sv4_select_plan_set(value, &plan, slice);
}

static int32_t nba_mask_contiguous(uint32_t target_width, sv4_t value, sv4_t mask,
                               uint32_t* offset, uint32_t* width) {
    uint32_t limit = target_width;
    if (llg_sv4_width(value) < limit) limit = llg_sv4_width(value);
    if (llg_sv4_width(mask) < limit) limit = llg_sv4_width(mask);
    uint32_t first = limit;
    uint32_t last = 0;
    uint32_t count = 0;
    for (uint32_t bit = 0; bit < limit; ++bit) {
        if (!((llg_sv4_word(mask, bit / 64u, LLG_SV4_BITS) >> (bit % 64u)) & 1u)) continue;
        if (first == limit) first = bit;
        last = bit;
        ++count;
    }
    if (!count) {
        *offset = *width = 0;
        return 1;
    }
    if (count != last - first + 1) return 0;
    *offset = first;
    *width = count;
    return 1;
}

static void nba_capture_masked(llg_nba_t* n, uint32_t target_width,
                               sv4_t value, sv4_t mask) {
    uint32_t offset;
    uint32_t width;
    if (nba_mask_contiguous(target_width, value, mask, &offset, &width)) {
        n->range_offset = offset;
        n->range_width = width;
        n->has_range = 1;
        sv4_select_plan_t plan = {
            target_width, llg_sv4_width(value), offset, offset, width,
        };
        n->value = sv4_select_plan_slice(value, &plan, 0);
        return;
    }
    sv4_copy(&n->value, &value);
    n->mask = (sv4_t*)llg_checked_malloc(1, sizeof(sv4_t), "nonblocking assignment mask");
    *n->mask = sv4_clone(&mask);
    n->has_mask = 1;
}

static LLG_HOT void promote_delayed_nbas(void) {
    // Predicted none due: every NBA region test of the step loop runs this.
    while (LLG_CO_UNLIKELY(g.delayed_nba_buckets != NULL) &&
           g.delayed_nba_buckets->time == g.now) {
        llg_nba_bucket_t* bucket = g.delayed_nba_buckets;
        g.delayed_nba_buckets = bucket->next;
        for (int32_t region = 0; region < LLG_REGION_COUNT; ++region) {
            llg_nba_queue_t* due = &bucket->queues[region];
            llg_nba_queue_t* current = &g.nba_queues[region];
            if (!due->head) continue;
            // Everything in a future bucket was issued before work could run
            // at that time, so it precedes any current-slot entry.
            if (current->head) {
                due->tail->queue_next = current->head;
                current->head->queue_prev = due->tail;
                current->head = due->head;
            } else {
                *current = *due;
            }
        }
        free(bucket);
    }
}

void llg_nba_hold_release(void* held, uint64_t ticks) {
    llg_nba_hold_t* hold = held;
    llg_region_t region =
        region_is_reactive(g.current_region) ? LLG_REGION_RE_NBA : LLG_REGION_NBA;
    while (hold->head) {
        llg_nba_t* n = hold->head;
        hold->head = n->queue_next;
        // As if issued now; the same bound as `new_nba_in_region`.
        uint64_t after = n->time - hold->issued;
        after = ticks > UINT64_MAX - after ? UINT64_MAX : after + ticks;
        n->time = after > UINT64_MAX - g.now ? g.now : g.now + after;
        n->sequence = nba_next_sequence();
        n->region = (uint8_t)region;
        enqueue_nba(n);
    }
    nba_hold_destroy(hold);
}

static void free_all_nbas(void) {
    // Held shadows commit nothing after the run; the model releases them.
    for (llg_nba_shadow_t* shadow; (shadow = g.nba_shadow_head) != NULL;)
        nba_shadow_take(shadow);
    for (int32_t region = 0; region < LLG_REGION_COUNT; ++region) {
        llg_nba_queue_t* queue = &g.nba_queues[region];
        while (queue->head) {
            llg_nba_t* n = queue->head;
            nba_queue_remove(queue, n);
            nba_destroy(n);
        }
    }
    while (g.delayed_nba_buckets) {
        llg_nba_bucket_t* bucket = g.delayed_nba_buckets;
        g.delayed_nba_buckets = bucket->next;
        for (int32_t region = 0; region < LLG_REGION_COUNT; ++region) {
            llg_nba_queue_t* queue = &bucket->queues[region];
            while (queue->head) {
                llg_nba_t* n = queue->head;
                nba_queue_remove(queue, n);
                nba_destroy(n);
            }
        }
        free(bucket);
    }
    while (g.nba_holds) {
        llg_nba_hold_t* hold = g.nba_holds;
        while (hold->head) {
            llg_nba_t* n = hold->head;
            hold->head = n->queue_next;
            nba_destroy(n);
        }
        nba_hold_destroy(hold);
    }
}

LLG_HOT void llg_nba_after(sv4_t* target, sv4_t value, uint64_t ticks) {
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->target = target;
    n->target_scope = value_scope_retain_target(target);
    sv4_copy(&n->value, &value);
    enqueue_nba(n);
}

void llg_nba_net_after(llg_net_t* net, int32_t slot, sv4_t value, uint64_t ticks) {
    if (!net || slot < 0 || slot >= net->n_drivers || !net->drivers[slot]) return;
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->net_target = net;
    n->net_slot = slot;
    sv4_copy(&n->value, &value);
    enqueue_nba(n);
}

void llg_nba_net_masked_after(llg_net_t* net, int32_t slot, sv4_t value,
                              sv4_t mask, uint64_t ticks) {
    if (!net || slot < 0 || slot >= net->n_drivers || !net->drivers[slot]) return;
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->net_target = net;
    n->net_slot = slot;
    nba_capture_masked(n, llg_sv4_width(*net->drivers[slot]), value, mask);
    enqueue_nba(n);
}

void llg_nba_net_selected_after(llg_net_t* net, int32_t slot, sv4_t value,
                                const sv4_select_plan_t* plan, int32_t reverse,
                                uint64_t ticks) {
    if (!net || slot < 0 || slot >= net->n_drivers || !net->drivers[slot]) return;
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->net_target = net;
    n->net_slot = slot;
    nba_capture_range(n, llg_sv4_width(*net->drivers[slot]), value, plan, reverse);
    enqueue_nba(n);
}

// SV 14.16: a drive matures `##n` events of the target clocking event after
// an on-event issue. An off-event issue behaves as if issued at the next
// event, so it needs one more event unless `n` is zero (`##0` has no effect).
static void clocking_drive_schedule(const llg_clocking_drive_t* drive,
                                    uint64_t cycles,
                                    const llg_wait_src_t* specs, int32_t n_specs) {
    if (!specs || n_specs <= 0 || !region_can_mutate("clocking drive scheduling"))
        return;
    uint64_t events = cycles;
    if (!clocking_event_current(specs, n_specs) && events == 0) events = 1;
    if (events == 0) {
        clocking_drive_enqueue(drive);
        return;
    }
    llg_clocking_drive_t* pending = (llg_clocking_drive_t*)llg_checked_calloc(
        1, sizeof(*pending), "pending clocking drive");
    pending->specs = (llg_wait_src_t*)llg_checked_malloc(
        (size_t)n_specs, sizeof(*pending->specs), "clocking drive event sources");
    memcpy(pending->specs, specs, (size_t)n_specs * sizeof(*specs));
    pending->n_specs = n_specs;
    pending->target = drive->target;
    pending->target_scope = value_scope_retain_target(drive->target);
    pending->net_target = drive->net_target;
    pending->net_slot = drive->net_slot;
    pending->real_target = drive->real_target;
    sv4_copy(&pending->value, &drive->value);
    sv4_copy(&pending->mask, &drive->mask);
    pending->has_mask = drive->has_mask;
    pending->range_offset = drive->range_offset;
    pending->range_width = drive->range_width;
    pending->has_range = drive->has_range;
    pending->is_real = drive->is_real;
    pending->real_value = drive->real_value;
    pending->ticks = drive->ticks;
    pending->events = events;
    clocking_drive_sources_acquire(pending);
    if (g.clocking_drives_tail) g.clocking_drives_tail->next = pending;
    else g.clocking_drives = pending;
    g.clocking_drives_tail = pending;
}

void llg_clocking_nba_sync_after(sv4_t* target, sv4_t value, uint64_t ticks,
                                 uint64_t cycles,
                                 const llg_wait_src_t* specs, int32_t n_specs) {
    llg_clocking_drive_t drive = {0};
    drive.target = target;
    drive.value = value;
    drive.ticks = ticks;
    clocking_drive_schedule(&drive, cycles, specs, n_specs);
}

void llg_clocking_nba_net_sync_after(llg_net_t* net, int32_t slot, sv4_t value,
                                     uint64_t ticks, uint64_t cycles,
                                     const llg_wait_src_t* specs, int32_t n_specs) {
    llg_clocking_drive_t drive = {0};
    drive.net_target = net;
    drive.net_slot = slot;
    drive.value = value;
    drive.ticks = ticks;
    clocking_drive_schedule(&drive, cycles, specs, n_specs);
}

void llg_clocking_nba_sync_masked_after(
    sv4_t* target, sv4_t value, sv4_t mask, uint64_t ticks, uint64_t cycles,
    const llg_wait_src_t* specs, int32_t n_specs) {
    llg_clocking_drive_t drive = {0};
    drive.target = target;
    drive.value = value;
    drive.mask = mask;
    drive.has_mask = 1;
    drive.ticks = ticks;
    clocking_drive_schedule(&drive, cycles, specs, n_specs);
}

void llg_clocking_nba_net_sync_masked_after(
    llg_net_t* net, int32_t slot, sv4_t value, sv4_t mask, uint64_t ticks,
    uint64_t cycles, const llg_wait_src_t* specs, int32_t n_specs) {
    llg_clocking_drive_t drive = {0};
    drive.net_target = net;
    drive.net_slot = slot;
    drive.value = value;
    drive.mask = mask;
    drive.has_mask = 1;
    drive.ticks = ticks;
    clocking_drive_schedule(&drive, cycles, specs, n_specs);
}

void llg_clocking_nba_sync_selected_after(
    sv4_t* target, sv4_t value, const sv4_select_plan_t* plan, int32_t reverse,
    uint64_t ticks, uint64_t cycles, const llg_wait_src_t* specs, int32_t n_specs) {
    if (!target) return;
    llg_clocking_drive_t drive = {0};
    drive.target = target;
    drive.value = nba_range_slice(llg_sv4_width(*target), value, plan, reverse,
                                  &drive.range_offset, &drive.range_width);
    drive.has_range = 1;
    drive.ticks = ticks;
    clocking_drive_schedule(&drive, cycles, specs, n_specs);
    sv4_destroy(&drive.value);
}

void llg_clocking_nba_net_sync_selected_after(
    llg_net_t* net, int32_t slot, sv4_t value, const sv4_select_plan_t* plan, int32_t reverse,
    uint64_t ticks, uint64_t cycles, const llg_wait_src_t* specs, int32_t n_specs) {
    if (!net || slot < 0 || slot >= net->n_drivers || !net->drivers[slot]) return;
    llg_clocking_drive_t drive = {0};
    drive.net_target = net;
    drive.net_slot = slot;
    drive.value = nba_range_slice(llg_sv4_width(*net->drivers[slot]), value, plan,
                                  reverse, &drive.range_offset,
                                  &drive.range_width);
    drive.has_range = 1;
    drive.ticks = ticks;
    clocking_drive_schedule(&drive, cycles, specs, n_specs);
    sv4_destroy(&drive.value);
}

void llg_clocking_nba_d_sync_after(double* target, double value, uint64_t ticks,
                                   uint64_t cycles,
                                   const llg_wait_src_t* specs, int32_t n_specs) {
    llg_clocking_drive_t drive = {0};
    drive.real_target = target;
    drive.real_value = value;
    drive.is_real = 1;
    drive.ticks = ticks;
    clocking_drive_schedule(&drive, cycles, specs, n_specs);
}

// A trigger of `target` in the NBA region `ticks` from now.
static llg_nba_t* nba_event_queue(llg_event_object_t* target, uint64_t ticks) {
    llg_nba_t* n = new_nba(ticks);
    if (!n) return NULL;
    n->kind = LLG_NBA_KIND_EVENT;
    n->event_target = target;
    enqueue_nba(n);
    return n;
}

void llg_nba_event_after(llg_event_t* ev, uint64_t ticks) {
    if (!ev || !ev->object) return;
    llg_nba_t* n = nba_event_queue(ev->object, ticks);
    if (n) nba_bind(n);
}

void llg_nba_event(llg_event_t* ev) {
    if (ev && ev->object) nba_event_queue(ev->object, 0);
}

LLG_HOT void llg_nba(sv4_t* target, sv4_t value) {
    llg_nba_after(target, value, 0);
}

LLG_HOT void llg_nba_masked(sv4_t* target, sv4_t value, sv4_t mask, uint64_t ticks) {
    if (!target) return;
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->target = target;
    n->target_scope = value_scope_retain_target(target);
    nba_capture_masked(n, llg_sv4_width(*target), value, mask);
    enqueue_nba(n);
}

LLG_HOT void llg_nba_selected_after(sv4_t* target, sv4_t value,
                                    const sv4_select_plan_t* plan, int32_t reverse,
                                    uint64_t ticks) {
    if (!target) return;
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->target = target;
    n->target_scope = value_scope_retain_target(target);
    nba_capture_range(n, llg_sv4_width(*target), value, plan, reverse);
    enqueue_nba(n);
}

// The sequence number the record of a shadow's update would take. Its sites
// are zero-delay updates of module procedures, which run in the Active
// region, so that record would have gone to the NBA region.
static uint64_t nba_shadow_sequence(void) {
    if (LLG_CO_UNLIKELY(nba_region() != LLG_REGION_NBA)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "nonblocking shadow update outside the design regions");
        abort();
    }
    return nba_next_sequence();
}

static int32_t nba_shadow_held(const llg_nba_shadow_t* shadow) {
    return shadow->next != NULL;
}

// Holds `shadow` at the position of the update that changes its target, the
// batch's first such update: an update that leaves the target as it is would
// commit no update event (IEEE 1800-2009 4.3) and holds nothing, as nothing
// but the shadow's commit writes the target. The positions of the held list
// rise with its order.
static LLG_HOT void nba_shadow_hold(llg_nba_shadow_t* shadow) {
    shadow->sequence = nba_shadow_sequence();
    shadow->next = &nba_shadow_end;
    if (g.nba_shadow_tail) g.nba_shadow_tail->next = shadow;
    else g.nba_shadow_head = shadow;
    g.nba_shadow_tail = shadow;
}

// An update by descriptor (a value wider than 64 bits or a narrow tree's
// exact result): compared here.
LLG_HOT void llg_nba_shadow(llg_nba_shadow_t* shadow, const sv4_t* value) {
    LLG_NV_KEEPS_SHAPE(shadow->target, value);
    if (!region_can_mutate("nonblocking scheduling")) return;
    if (!nba_shadow_held(shadow)) {
        uint32_t width = llg_sv4_width(*value);
        if (llg_sv4_width(*shadow->target) == width && sv4_same(*shadow->target, *value)) return;
        nba_shadow_hold(shadow);
    }
    sv4_copy(&shadow->value, value);
}

// llg_nba_shadow_v has returned for the narrow updates that leave the target
// of a shadow holding nothing as it is. Its sites are statements of module
// always procedures in their Active-region turns, which may mutate (only
// LLG_CO_DEBUG tests it). The value keeps the target's shape from its first
// update on, so a later one stores the two words and reads no shape.
LLG_HOT void llg_nba_shadow_update_v(llg_nba_shadow_t* shadow, uint64_t a, uint64_t b) {
#ifdef LLG_CO_DEBUG
    if (region_is_read_only_now(g.current_region)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "nonblocking shadow update in a read-only region");
        abort();
    }
#endif
    if (!nba_shadow_held(shadow)) nba_shadow_hold(shadow);
    sv4_t* value = &shadow->value;
    uint32_t width = llg_sv4_width(*value);
    if (LLG_CO_LIKELY(width != 0)) {
        LLG_NV_KEEPS_SHAPE(shadow->target, value);
        llg_nv_store_words(value, a, b, width, llg_sv4_signed(*value));
        return;
    }
    const sv4_t* target = shadow->target;
    llg_nv_put4(value, a, b, llg_sv4_width(*target), llg_sv4_signed(*target));
}

LLG_HOT void llg_nba_shadow_selected(llg_nba_shadow_t* shadow, sv4_t value,
                                     const sv4_select_plan_t* plan, int32_t reverse) {
    if (!region_can_mutate("nonblocking scheduling")) return;
    uint32_t offset;
    uint32_t width;
    sv4_t slice = nba_range_slice(llg_sv4_width(*shadow->target), value, plan, reverse,
                                  &offset, &width);
    if (!nba_shadow_held(shadow)) {
        if (!width || llg_sv4_range_same(*shadow->target, offset, slice)) {
            sv4_destroy(&slice);
            return;
        }
        // Nothing else writes the target, so it holds the value the first
        // record of the batch would have merged into at commit.
        nba_shadow_hold(shadow);
        sv4_copy(&shadow->value, shadow->target);
    }
    nba_range_set(&shadow->value, offset, width, slice);
    sv4_destroy(&slice);
}

void llg_nba_shadow_destroy(llg_nba_shadow_t* shadow) {
    if (!shadow) return;
    shadow->next = NULL;
    sv4_destroy(&shadow->value);
}

// The row of the shadow's target, looked up only when it may have changed.
// Rows stay allocated (pooled) for the lifetime, so a kept row is the target's
// while it still names the target; a register whose row is freed and created
// again on each wake gets the same pooled row back. A target found without a
// row has none until a row is created, or, when its filter bit was clear,
// until the filter gains a bit (wait_source_new_bits). `row_epoch` is the
// count the state was found at, shifted left, with the low bit set for the
// filter's count. `row` holds the row, or, with its low bit set, none and the
// target's plain-store fact (combinational.c), which holds whatever rows come
// and go and so is kept while the target has none.
#if LLG_SV4_USE_GMP && UINTPTR_MAX == UINT64_MAX
_Static_assert(sizeof(llg_nba_shadow_t) == 64, "a shadow is one cache line");
#endif
_Static_assert(_Alignof(llg_nba_shadow_t) == 64, "a shadow starts a cache line");
_Static_assert(_Alignof(llg_wait_source_t) > 1, "a row's address has its low bit clear");

static LLG_NOINLINE llg_wait_source_t* nba_shadow_find_row(llg_nba_shadow_t* shadow) {
    llg_wait_source_t* row = wait_source_find(shadow->target);
    uint64_t clear =
        !row && g.n_wait_sources && !address_filter_maybe(&g.wait_source_filter, shadow->target);
    if (row) shadow->row = (uint64_t)(uintptr_t)row;
    else if (!(shadow->row & 1u)) shadow->row = 1u;
    shadow->row_epoch = (clear ? wait_source_new_bits : wait_source_inserts) << 1 | clear;
    return row;
}

LLG_CO_INLINE llg_wait_source_t* nba_shadow_row(llg_nba_shadow_t* shadow) {
    uint64_t word = shadow->row;
    uint64_t seen = shadow->row_epoch;
    if (!(word & 1u)) {
        llg_wait_source_t* row = (llg_wait_source_t*)(uintptr_t)word;
        if (LLG_CO_LIKELY(row && seen >> 1 >= wait_source_lifetime && row->key == shadow->target))
            return row;
    } else if (seen >> 1 == (seen & 1u ? wait_source_new_bits : wait_source_inserts)) {
        return NULL;
    }
    return nba_shadow_find_row(shadow);
}

// Whether the commit of `shadow`, whose target nba_shadow_row found without a
// row, is a plain store: the plain-store rule with no reader, for a value of
// the target's width of at most 64 bits. Wider values publish, as does every
// commit into a target with a row.
LLG_CO_INLINE int32_t nba_shadow_plain(llg_nba_shadow_t* shadow) {
    uint32_t width = llg_sv4_width(*shadow->target);
    return plain_store_rule(1, width <= 64 && width == llg_sv4_width(shadow->value),
                            &shadow->row, shadow->target);
}

// The commit of `shadow` as a plain store: the compare, the copy and the
// consumers of every write.
LLG_CO_INLINE void nba_shadow_store(llg_nba_shadow_t* shadow) {
    sv4_t* target = shadow->target;
    LLG_NV_KEEPS_SHAPE(target, &shadow->value);
    if (llg_nv_same(target, &shadow->value)) return;
    sv4_copy(target, &shadow->value);
    plain_store_consumers(target);
}

// A cell's shadow is one of a table the model leaves zeroed: the update names
// its cell, which never changes for one entry.
void llg_nba_element_shadow_selected(llg_nba_shadow_t* shadow, sv4_t* cell, sv4_t value,
                                     const sv4_select_plan_t* plan, int32_t reverse) {
    shadow->target = cell;
    llg_nba_shadow_selected(shadow, value, plan, reverse);
}

// An entry no update reached has no target and owns nothing; skipping it
// leaves its page of the table untouched.
void llg_nba_shadows_destroy(llg_nba_shadow_t* shadows, size_t count) {
    for (size_t index = 0; index < count; ++index)
        if (shadows[index].target) llg_nba_shadow_destroy(&shadows[index]);
}

void llg_nba_tagged_selected_after(sv4_t* target, sv4_t value,
                                   const sv4_select_plan_t* plan, int32_t reverse,
                                   uint64_t ticks,
                                   const llg_ref_tag_check_t* checks,
                                   size_t check_count, const char* location) {
    if (!target) return;
    if (!check_count || !checks) {
        llg_nba_selected_after(target, value, plan, reverse, ticks);
        return;
    }
    if (check_count > (SIZE_MAX - sizeof(llg_ref_view_t)) / sizeof(*checks)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "tagged nonblocking assignment check count overflow");
        abort();
    }
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    // One allocation holds the view header and its check array; the checks
    // carry only plans, widths and static member-name literals.
    llg_ref_view_t* view = (llg_ref_view_t*)llg_checked_malloc(
        1, sizeof(llg_ref_view_t) + check_count * sizeof(*checks),
        "tagged nonblocking assignment checks");
    llg_ref_tag_check_t* copied = (llg_ref_tag_check_t*)(view + 1);
    memcpy(copied, checks, check_count * sizeof(*checks));
    *view = (llg_ref_view_t){
        .parent = NULL,
        .plan = *plan,
        .tag_check_count = check_count,
        .tag_checks = copied,
        .location = location,
    };
    n->tag_view = view;
    n->target = target;
    n->target_scope = value_scope_retain_target(target);
    nba_capture_range(n, llg_sv4_width(*target), value, plan, reverse);
    enqueue_nba(n);
}

void llg_nba_d_after(double* target, double value, uint64_t ticks) {
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->kind = LLG_NBA_KIND_REAL;
    n->real_target = target;
    n->real_value = value;
    enqueue_nba(n);
}

void llg_string_nba_after(llg_string_t* target, llg_string_t value,
                          uint64_t ticks) {
    llg_nba_t* n = new_nba(ticks);
    if (!n) {
        llg_string_destroy(&value);
        return;
    }
    n->kind = LLG_NBA_KIND_STRING;
    n->native.string.target = target;
    n->native.string.value = value;
    enqueue_nba(n);
}

void llg_chandle_nba_after(void** target, void* value, uint64_t ticks,
                           sv4_t* dependency) {
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->kind = LLG_NBA_KIND_HANDLE;
    n->native.chandle.target = target;
    n->native.chandle.value = value;
    n->native.chandle.dependency = dependency;
    enqueue_nba(n);
}

LLG_OUTLYING void llg_process_nba_after(llg_process_handle_t** target,
                                        llg_process_handle_t* value,
                                        uint64_t ticks, sv4_t* dependency) {
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->kind = LLG_NBA_KIND_PROCESS;
    n->native.process.target = target;
    n->native.process.value = value;
    n->native.process.dependency = dependency;
    enqueue_nba(n);
}

static void nba_locator_set(llg_dyn_value_array_t* array, llg_value_t* root,
                            const sv4_t* indices, size_t index_count,
                            const uint32_t* items, size_t item_count) {
    llg_nba_locator_t* locator = (llg_nba_locator_t*)llg_checked_calloc(
        1, sizeof(*locator), "nonblocking item destination");
    locator->array = array;
    locator->root = root;
    if (index_count) {
        locator->indices = (sv4_t*)llg_checked_calloc(
            index_count, sizeof(sv4_t), "nonblocking item destination");
        for (size_t index = 0; index < index_count; ++index)
            locator->indices[index] = sv4_clone(&indices[index]);
        locator->index_count = index_count;
    }
    if (item_count) {
        locator->items = (uint32_t*)llg_checked_calloc(
            item_count, sizeof(uint32_t), "nonblocking item destination");
        memcpy(locator->items, items, item_count * sizeof(uint32_t));
        locator->item_count = item_count;
    }
    nba_locator_destroy(g.nba_locator);
    g.nba_locator = locator;
}

void llg_nba_locate_element(llg_dyn_value_array_t* array, const sv4_t* indices,
                            size_t index_count, const uint32_t* items,
                            size_t item_count) {
    nba_locator_set(array, NULL, indices, index_count, items, item_count);
}

void llg_nba_locate_value(llg_value_t* root, const uint32_t* items,
                          size_t item_count) {
    nba_locator_set(NULL, root, NULL, 0, items, item_count);
}

LLG_OUTLYING void llg_nba_locate_marker(sv4_t* marker) {
    if (g.nba_locator) g.nba_locator->marker = marker;
}

void llg_nba_locate_end(void) {
    nba_locator_destroy(g.nba_locator);
    g.nba_locator = NULL;
}

// An independent container of `src`'s type holding a copy of its elements.
// A queue bound is applied by the commit, which assigns to the target.
static void* nba_container_clone(int32_t kind, const void* src) {
    switch (kind) {
    case LLG_NBA_CONTAINER_DYN: {
        const llg_dyn_array_t* from = src;
        llg_dyn_array_t* copy = llg_checked_calloc(1, sizeof(*copy), "nonblocking container");
        llg_dyn_init(copy, from->element_width, from->element_signed, from->element_two_state);
        llg_dyn_copy(copy, from);
        return copy;
    }
    case LLG_NBA_CONTAINER_QUEUE: {
        const llg_queue_t* from = src;
        llg_queue_t* copy = llg_checked_calloc(1, sizeof(*copy), "nonblocking container");
        llg_queue_init(copy, from->element_width, from->element_signed,
                       from->element_two_state, UINT64_MAX);
        llg_queue_copy(copy, from);
        return copy;
    }
    case LLG_NBA_CONTAINER_ASSOC: {
        const llg_assoc_t* from = src;
        llg_assoc_t* copy = llg_checked_calloc(1, sizeof(*copy), "nonblocking container");
        if (from->key_kind == LLG_ASSOC_INTEGRAL)
            llg_assoc_init_integral(copy, from->element_width, from->element_signed,
                                    from->element_two_state, from->key_width,
                                    from->key_signed, from->key_two_state);
        else
            llg_assoc_init_string(copy, from->element_width, from->element_signed,
                                  from->element_two_state);
        copy->key_class = from->key_class;
        llg_assoc_copy(copy, from);
        return copy;
    }
    case LLG_NBA_CONTAINER_DYN_VALUE: {
        const llg_dyn_value_array_t* from = src;
        llg_dyn_value_array_t* copy = llg_checked_calloc(1, sizeof(*copy), "nonblocking container");
        llg_dyn_value_init(copy, from->element);
        llg_dyn_value_copy(copy, from);
        return copy;
    }
    case LLG_NBA_CONTAINER_QUEUE_VALUE: {
        const llg_queue_value_array_t* from = src;
        llg_queue_value_array_t* copy = llg_checked_calloc(1, sizeof(*copy), "nonblocking container");
        llg_queue_value_init(copy, from->element, UINT64_MAX);
        llg_queue_value_copy(copy, from);
        return copy;
    }
    default: {
        const llg_assoc_value_t* from = src;
        llg_assoc_value_t* copy = llg_checked_calloc(1, sizeof(*copy), "nonblocking container");
        if (from->key_kind == LLG_ASSOC_INTEGRAL)
            llg_assoc_value_init_integral(copy, from->element, from->key_width,
                                          from->key_signed, from->key_two_state);
        else
            llg_assoc_value_init_string(copy, from->element);
        copy->key_class = from->key_class;
        llg_assoc_value_copy(copy, from);
        return copy;
    }
    }
}

void llg_container_nba_after(int32_t kind, void* target, const void* src, uint64_t ticks) {
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    n->kind = LLG_NBA_KIND_CONTAINER;
    n->native.container.kind = kind;
    n->native.container.target = target;
    n->native.container.payload = nba_container_clone(kind, src);
    enqueue_nba(n);
}

void llg_dyn_value_nba(llg_dyn_value_array_t* target, sv4_t dst_start,
                       const llg_dyn_value_array_t* src, sv4_t src_start,
                       uint64_t count, int32_t whole) {
    llg_dyn_value_nba_after(target, dst_start, src, src_start, count, whole, 0);
}

void llg_dyn_value_nba_after(llg_dyn_value_array_t* target, sv4_t dst_start,
                             const llg_dyn_value_array_t* src,
                             sv4_t src_start, uint64_t count, int32_t whole,
                             uint64_t ticks) {
    llg_nba_t* n = new_nba(ticks);
    if (!n) return;
    llg_dyn_value_array_t* payload = (llg_dyn_value_array_t*)llg_checked_calloc(
        1, sizeof(*payload), "nonblocking array value");
    llg_dyn_value_init(payload, target->element);
    if (whole) {
        llg_dyn_value_copy(payload, src);
    } else {
        sv4_t zero = sv4_from_u64(0, 64, 1);
        llg_dyn_value_fixed(payload, count);
        llg_dyn_value_copy_range(payload, zero, src, src_start, count);
        sv4_destroy(&zero);
        n->value = sv4_clone(&dst_start);
    }
    n->kind = LLG_NBA_KIND_VALUES;
    n->native.values.target = target;
    n->native.values.payload = payload;
    n->native.values.whole = whole;
    enqueue_nba(n);
}

LLG_HOT void llg_ba(sv4_t* target, sv4_t value) {
    // Procedural writes cannot override either a force or a procedural
    // continuous assignment (LRM 10.6.1/10.6.2); bits a force leaves
    // uncovered still take the write.
    if (llg_is_forced(target)) {
        force_write_unforced(target, value);
        return;
    }
    sig_write(target, value);
}

LLG_HOT void llg_ba_from(sv4_t* target, const sv4_t* value) {
    llg_ba(target, *value);
}

// The bits of `value` a selected store of `plan` writes, in `*slice`: the
// value itself when they are all of it in order (the common store of a part
// with the value's width), else a slice the returned scope owns.
static llg_value_scope_t* selected_slice(const sv4_t* target, const sv4_t* value,
                                         const sv4_select_plan_t* plan, int32_t reverse,
                                         sv4_t* slice) {
    if (plan->storage_width != llg_sv4_width(*target)) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "invalid selected store");
        abort();
    }
    *slice = *value;
    if (!reverse && plan->value_lsb == 0 && plan->count == llg_sv4_width(*value)) return NULL;
    llg_value_scope_t* scope = value_scope_begin_private(1);
    sv4_t* owned = llg_value_scope_values(scope);
    sv4_replace(owned, sv4_select_plan_slice(*value, plan, reverse));
    *slice = *owned;
    return scope;
}

LLG_HOT void llg_ba_selected(sv4_t* target, const sv4_t* value,
                             const sv4_select_plan_t* plan, int32_t reverse) {
    sv4_t slice;
    llg_value_scope_t* scope = selected_slice(target, value, plan, reverse, &slice);
#if LLG_SV4_USE_GMP
    if (plan->count && llg_sv4_width(*target) > 64 &&
        !(g.forces_active && llg_is_forced(target)) &&
        (!region_is_read_only_now(g.current_region) || clocking_sample_publication)) {
        sig_write_selected(target, plan->storage_lsb, slice, change_defer_active);
        if (scope) llg_value_scope_end(scope);
        return;
    }
#endif
    llg_value_scope_t* whole = value_scope_begin_private(1);
    sv4_t* updated = llg_value_scope_values(whole);
    sv4_copy(updated, target);
    if (plan->count) llg_sv4_range_copy(updated, plan->storage_lsb, slice);
    llg_ba(target, *updated);
    llg_value_scope_end(whole);
    if (scope) llg_value_scope_end(scope);
}

LLG_HOT void llg_ba_local(sv4_t* target, const sv4_t* value) {
    LLG_NV_KEEPS_SHAPE(target, value);
    // The region rules of sig_write_as: a store in a read-only region is
    // reported, or applied in a Postponed private evaluation.
    if (LLG_CO_UNLIKELY(region_is_read_only_now(g.current_region)) &&
        !clocking_sample_publication) {
        if (region_private_store("signal write")) sv4_copy(target, value);
        return;
    }
    // A narrow tree's exact result and a selected store of a narrow local
    // (the whole updated value) come here too.
    if (llg_sv4_width(*target) <= 64 && llg_sv4_width(*value) <= 64) {
        if (llg_nv_same(target, value)) return;
        llg_nv_copy(target, value);
    } else {
        if (llg_sv4_width(*target) == llg_sv4_width(*value) && sv4_same(*target, *value)) return;
        sv4_copy(target, value);
    }
    // Every changing write re-evaluates the asynchronous accept_on/reject_on
    // controls (sig_publish); nothing else observes this cell.
    if (LLG_CO_UNLIKELY(g.property_async_count || g.async_aborts))
        assertion_abort_condition_changed();
}

LLG_HOT void llg_ba_local_selected(sv4_t* target, const sv4_t* value,
                                   const sv4_select_plan_t* plan, int32_t reverse) {
    sv4_t slice;
    llg_value_scope_t* scope = selected_slice(target, value, plan, reverse, &slice);
    // The region rules and effects of llg_ba_local of the updated value.
    if (LLG_CO_UNLIKELY(region_is_read_only_now(g.current_region)) &&
        !clocking_sample_publication) {
        if (region_private_store("signal write") && plan->count)
            llg_sv4_range_copy(target, plan->storage_lsb, slice);
    } else if (plan->count && !llg_sv4_range_same(*target, plan->storage_lsb, slice)) {
        llg_sv4_range_copy(target, plan->storage_lsb, slice);
        if (LLG_CO_UNLIKELY(g.property_async_count || g.async_aborts))
            assertion_abort_condition_changed();
    }
    if (scope) llg_value_scope_end(scope);
}

// Out of line for its only callers in this unit, the part stores: the unit
// sits at GCC's inlining budget, and a copy in each would make the scheduler
// call helpers it inlines today (enqueue_region in wake_proc_at).
LLG_HOT LLG_NOINLINE void llg_ba_local_v(sv4_t* target, uint64_t a, uint64_t b) {
    uint32_t width = llg_sv4_width(*target);
    int8_t is_signed = llg_sv4_signed(*target);
    if (LLG_CO_UNLIKELY(region_is_read_only_now(g.current_region)) &&
        !clocking_sample_publication) {
        if (region_private_store("signal write")) llg_nv_store_words(target, a, b, width, is_signed);
        return;
    }
    if (LLG_NV_A(target, width, is_signed) == a && LLG_NV_B(target, width, is_signed) == b) return;
    llg_nv_store_words(target, a, b, width, is_signed);
    if (LLG_CO_UNLIKELY(g.property_async_count || g.async_aborts))
        assertion_abort_condition_changed();
}

// The words of `target`, a value of at most 64 bits, with the bits (`a`,
// `b`) of a store of `count` bits from bit `low` (llg_nv_window) in place.
static inline void bits_merged(const sv4_t* target, int64_t low, uint32_t count, uint64_t* a,
                               uint64_t* b) {
    uint32_t width = llg_sv4_width(*target);
    // The sign only feeds LLG_CO_DEBUG's shape check of the reads.
    uint64_t old_a = LLG_NV_A(target, width, llg_sv4_signed(*target));
    uint64_t old_b = LLG_NV_B(target, width, llg_sv4_signed(*target));
    uint32_t lsb;
    if (llg_nv_window(width, low, &count, a, b, &lsb)) {
        uint64_t keep = ~(LLG_CW_MASK(count) << lsb);
        old_a = (old_a & keep) | (*a << lsb);
        old_b = (old_b & keep) | (*b << lsb);
    }
    *a = old_a;
    *b = old_b;
}

// Whether the bits [lsb, lsb + count) of `target` are (`a`, `b`).
static inline int32_t bits_same(const sv4_t* target, uint32_t lsb, uint32_t count, uint64_t a,
                                uint64_t b) {
    return llg_nv_range_a(target, lsb, count) == a && llg_nv_range_b(target, lsb, count) == b;
}

// Store (`a`, `b`) into the bits [lsb, lsb + count) of `target`.
static inline void bits_put(sv4_t* target, uint32_t lsb, uint32_t count, uint64_t a, uint64_t b) {
    if (llg_nv_range_put(target, lsb, count, a, b)) return;
    sv4_t slice = llg_nv_descriptor(a, b, count, 0);
    llg_sv4_range_copy(target, lsb, slice);
    llg_nv_descriptor_end(&slice);
}

LLG_WARM void llg_ba_bits_v(sv4_t* target, int64_t low, uint32_t count, uint64_t a, uint64_t b) {
    uint32_t width = llg_sv4_width(*target);
    if (width <= 64u) {
        int8_t is_signed = llg_sv4_signed(*target);
        bits_merged(target, low, count, &a, &b);
        sv4_t value = llg_nv_descriptor(a, b, width, is_signed);
        llg_ba(target, value);
        llg_nv_descriptor_end(&value);
        return;
    }
    uint32_t lsb = 0;
    int32_t inside = llg_nv_window(width, low, &count, &a, &b, &lsb);
#if LLG_SV4_USE_GMP
    // As llg_ba_selected: the bits in place, the publication from pooled
    // snapshots; a narrow slice owns nothing.
    if (inside && !(g.forces_active && llg_is_forced(target)) &&
        (!region_is_read_only_now(g.current_region) || clocking_sample_publication)) {
        if (bits_same(target, lsb, count, a, b)) return;
        sig_write_selected(target, lsb, llg_nv_descriptor(a, b, count, 0), change_defer_active);
        return;
    }
#endif
    llg_value_scope_t* whole = value_scope_begin_private(1);
    sv4_t* updated = llg_value_scope_values(whole);
    sv4_copy(updated, target);
    if (inside) bits_put(updated, lsb, count, a, b);
    llg_ba(target, *updated);
    llg_value_scope_end(whole);
}

LLG_WARM void llg_ba_local_bits_v(sv4_t* target, int64_t low, uint32_t count, uint64_t a,
                                  uint64_t b) {
    uint32_t width = llg_sv4_width(*target);
    if (width <= 64u) {
        bits_merged(target, low, count, &a, &b);
        llg_ba_local_v(target, a, b);
        return;
    }
    uint32_t lsb = 0;
    int32_t inside = llg_nv_window(width, low, &count, &a, &b, &lsb);
    // The region rules and effects of llg_ba_local of the updated value.
    if (LLG_CO_UNLIKELY(region_is_read_only_now(g.current_region)) &&
        !clocking_sample_publication) {
        if (region_private_store("signal write") && inside) bits_put(target, lsb, count, a, b);
        return;
    }
    if (!inside || bits_same(target, lsb, count, a, b)) return;
    bits_put(target, lsb, count, a, b);
    if (LLG_CO_UNLIKELY(g.property_async_count || g.async_aborts))
        assertion_abort_condition_changed();
}
