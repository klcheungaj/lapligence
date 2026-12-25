
// The record of a signal registered with or without history.
static llg_sampled_value_t* sampled_record(const sv4_t* signal) {
    return (llg_sampled_value_t*)address_index_find(&g.sampled_index, signal,
                                                    offsetof(llg_sampled_value_t, signal));
}

// The record of a signal registered with history, else NULL.
static llg_sampled_value_t* find_sampled_value(const sv4_t* signal) {
    llg_sampled_value_t* item = sampled_record(signal);
    return item && item->historied ? item : NULL;
}

static void report_unregistered_sampled_signal(void) {
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "sampled value requested for an unregistered signal");
    llg_last_failure = 1;
    g.finish = 1;
}

// Record `value` as the slot's newest sample. A skewed read selects the
// newest entry at or before `now - ticks`, so everything older than the newest
// entry at or before `now - history_ticks` can never be selected again.
static void sampled_history_record(llg_sampled_value_t* item, const sv4_t* value) {
    llg_sampled_history_t* last = item->history;
    if (last && last->time == g.now) {
        sv4_copy(&last->value, value);
        return;
    }
    llg_sampled_history_t* history = (llg_sampled_history_t*)llg_checked_malloc(
        1, sizeof(*history), "sampled history");
    history->time = g.now;
    history->value = sv4_clone(value);
    history->prev = NULL;
    history->next = last;
    if (last) last->prev = history;
    else item->history_tail = history;
    item->history = history;
    const uint64_t horizon =
        g.now < item->history_ticks ? 0 : g.now - item->history_ticks;
    while (item->history_tail->prev && item->history_tail->prev->time <= horizon) {
        llg_sampled_history_t* oldest = item->history_tail;
        item->history_tail = oldest->prev;
        item->history_tail->next = NULL;
        sv4_destroy(&oldest->value);
        free(oldest);
    }
}

static LLG_WARM void sampled_record_write(sv4_t* signal) {
    llg_sampled_value_t* item = find_sampled_value(signal);
    if (item) sampled_history_record(item, signal);
}

// The followed domains at `domains` evaluate their samples at their next
// ticks: one of their inputs changed.
static void sampled_domains_stale(struct llg_sampled_domain* const* domains, uint32_t count) {
    for (uint32_t index = 0; index < count; index++) domains[index]->stale = 1;
}

// A watched image changed: its readers see the new value.
static void sampled_watch_changed(const llg_sampled_watch_t* watch) {
    assertion_inputs_changed(watch->readers, watch->reader_count);
    sampled_domains_stale(watch->domains, watch->domain_count);
}

static void sampled_register(sv4_t* signal, uint64_t history_ticks) {
    if (!signal) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "cannot register a null sampled signal");
        llg_last_failure = 1;
        g.finish = 1;
        return;
    }
    llg_sampled_value_t* item = sampled_record(signal);
    if (item && item->historied) {
        if (item->history_ticks < history_ticks) item->history_ticks = history_ticks;
        return;
    }
    if (item) {
        // A value-only registration is promoted, so each signal is sampled
        // once; its record keeps its index entry and its watch, whose
        // readers see the image start again from the current value.
        if (item->watch) {
            sampled_watch_changed(&g.sampled_watches[item->watch - 1u]);
        } else {
            llg_sampled_value_t** link = &g.sampled_values;
            while (*link != item) link = &(*link)->next;
            *link = item->next;
        }
        sv4_destroy(&item->value);
    } else {
        item = (llg_sampled_value_t*)llg_checked_malloc(1, sizeof(*item),
                                                        "sampled value");
        item->signal = signal;
        item->watch = 0;
        address_index_insert(&g.sampled_index, item, offsetof(llg_sampled_value_t, signal));
    }
    item->signal = signal;
    item->value = sv4_clone(signal);
    item->history = NULL;
    item->history_tail = NULL;
    item->history_ticks = history_ticks;
    item->historied = 1;
    ++comb_observer_epoch;
    sampled_history_record(item, signal);
    item->next = g.sampled;
    g.sampled = item;
}

void llg_sampled_register(sv4_t* signal) {
    sampled_register(signal, 0);
}

void llg_sampled_register_history(sv4_t* signal, uint64_t ticks) {
    sampled_register(signal, ticks);
}

const sv4_t* llg_sampled_register_value(sv4_t* signal) {
    if (!signal) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "cannot register a null sampled signal");
        llg_last_failure = 1;
        g.finish = 1;
        return NULL;
    }
    // A history registration promotes the record in place, so the image
    // stays where it is.
    llg_sampled_value_t* found = sampled_record(signal);
    if (found) return &found->value;
    llg_sampled_value_t* item = (llg_sampled_value_t*)llg_checked_malloc(
        1, sizeof(*item), "sampled value");
    item->signal = signal;
    item->value = sv4_clone(signal);
    item->history = NULL;
    item->history_tail = NULL;
    item->history_ticks = 0;
    item->historied = 0;
    item->watch = 0;
    address_index_insert(&g.sampled_index, item, offsetof(llg_sampled_value_t, signal));
    item->next = g.sampled_values;
    g.sampled_values = item;
    return &item->value;
}

const sv4_t* llg_sampled_value(const sv4_t* signal) {
    llg_sampled_value_t* item = sampled_record(signal);
    if (item) return &item->value;
    report_unregistered_sampled_signal();
    return NULL;
}

int32_t llg_sampled_copy(const sv4_t* signal, sv4_t* out) {
    if (!out) return 0;
    const sv4_t* value = llg_sampled_value(signal);
    if (!value) return 0;
    sv4_copy(out, value);
    return 1;
}

const double* llg_sampled_register_real(double* signal) {
    if (!signal) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "cannot register a null sampled signal");
        llg_last_failure = 1;
        g.finish = 1;
        return NULL;
    }
    llg_sampled_real_t* found = (llg_sampled_real_t*)address_index_find(
        &g.sampled_real_index, signal, offsetof(llg_sampled_real_t, signal));
    if (found) return &found->value;
    llg_sampled_real_t* item = (llg_sampled_real_t*)llg_checked_malloc(
        1, sizeof(*item), "sampled real value");
    item->signal = signal;
    item->value = *signal;
    address_index_insert(&g.sampled_real_index, item, offsetof(llg_sampled_real_t, signal));
    item->next = g.sampled_reals;
    g.sampled_reals = item;
    return &item->value;
}

double llg_sampled_real(const double* signal) {
    llg_sampled_real_t* item =
        (llg_sampled_real_t*)address_index_find(&g.sampled_real_index, signal,
                                                offsetof(llg_sampled_real_t, signal));
    if (item) return item->value;
    report_unregistered_sampled_signal();
    return 0.0;
}

// Defined in fixed_arrays.c: publications test one word for every kind of
// marked storage, and the bounds of the image cells pass a write on to
// sampled_cells_written.
static void fixed_marked_dense_add(uintptr_t low, uintptr_t high);

// The image already registered for the cells at `base`, or NULL: a binary
// search of the index, which is ordered by base.
static llg_sampled_cells_t* sampled_cells_registered(uintptr_t base) {
    size_t low = 0, high = g.sampled_cell_index_count;
    while (low < high) {
        size_t middle = low + (high - low) / 2;
        llg_sampled_cells_t* item = g.sampled_cell_index[middle];
        if (item->base == base) return item;
        if (item->base < base) low = middle + 1;
        else high = middle;
    }
    return NULL;
}

// Registration precedes process startup, so the image starts from the
// declaration and default values, as the packed snapshots do. Cell images
// are out of line: designs without them keep the step loop's layout.
static LLG_OUTLYING llg_sampled_cells_t* sampled_cells_new(const void* cells, uint64_t count,
                                                           size_t cell_bytes) {
    if (!cells || count == 0 || count > SIZE_MAX / sizeof(sv4_t) ||
        count > SIZE_MAX / cell_bytes) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "cannot register invalid sampled array cells");
        llg_last_failure = 1;
        g.finish = 1;
        return NULL;
    }
    llg_sampled_cells_t* item = (llg_sampled_cells_t*)llg_checked_calloc(
        1, sizeof(*item), "sampled array cells");
    item->count = (size_t)count;
    item->base = (uintptr_t)cells;
    item->bytes = item->count * cell_bytes;
    item->listed = (uint8_t*)llg_checked_calloc(item->count, 1, "sampled array cells");
    item->changed = (size_t*)llg_checked_malloc(item->count, sizeof(size_t),
                                                "sampled array cells");
    // Writes before the first sample may be initializers that publish
    // nothing, so that sample copies every cell.
    item->whole = 1;
    item->next = g.sampled_cells;
    g.sampled_cells = item;
    size_t position = g.sampled_cell_index_count;
    // The capacity is the count rounded up to a power of two, so the index
    // grows by doubling; an image above every registered one moves nothing.
    if ((position & (position - 1u)) == 0) {
        llg_sampled_cells_t** grown = (llg_sampled_cells_t**)llg_checked_malloc(
            position ? position * 2u : 1u, sizeof(*grown), "sampled array cells");
        if (position) memcpy(grown, g.sampled_cell_index, position * sizeof(*grown));
        free(g.sampled_cell_index);
        g.sampled_cell_index = grown;
    }
    llg_sampled_cells_t** index = g.sampled_cell_index;
    while (position && index[position - 1]->base > item->base) {
        index[position] = index[position - 1];
        position--;
    }
    index[position] = item;
    g.sampled_cell_index_count++;
    fixed_marked_dense_add(item->base, item->base + item->bytes);
    return item;
}

// One image per array: a second registration of the same cells shares it.
LLG_OUTLYING const sv4_t* llg_sampled_cells(const sv4_t* cells, uint64_t count) {
    llg_sampled_cells_t* item = sampled_cells_registered((uintptr_t)cells);
    if (item && item->image && item->count == count) return item->image;
    if (item) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "conflicting sampled array cell registrations");
        llg_last_failure = 1;
        g.finish = 1;
        return NULL;
    }
    item = sampled_cells_new(cells, count, sizeof(sv4_t));
    if (!item) return NULL;
    item->cells = cells;
    item->image = (sv4_t*)llg_checked_malloc(item->count, sizeof(sv4_t),
                                             "sampled array cells");
    for (size_t index = 0; index < item->count; index++)
        item->image[index] = sv4_clone(&cells[index]);
    return item->image;
}

LLG_OUTLYING const double* llg_sampled_real_cells(const double* cells, uint64_t count) {
    llg_sampled_cells_t* item = sampled_cells_registered((uintptr_t)cells);
    if (item && item->real_image && item->count == count) return item->real_image;
    if (item) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "conflicting sampled array cell registrations");
        llg_last_failure = 1;
        g.finish = 1;
        return NULL;
    }
    item = sampled_cells_new(cells, count, sizeof(double));
    if (!item) return NULL;
    item->real_cells = cells;
    item->real_image = (double*)llg_checked_malloc(item->count, sizeof(double),
                                                   "sampled array cells");
    memcpy(item->real_image, cells, item->count * sizeof(double));
    return item->real_image;
}

// A write to `address`, which lies within the bounds of the image cells:
// lists the cell it hits for the next Preponed sample and returns 1, or
// returns 0 between images. Each cell is listed at most once per sample, so
// `changed` never exceeds `count`.
static LLG_OUTLYING int32_t sampled_cells_written(uintptr_t address) {
    size_t low = 0, high = g.sampled_cell_index_count;
    while (low < high) {
        size_t middle = low + (high - low) / 2;
        llg_sampled_cells_t* item = g.sampled_cell_index[middle];
        if (address < item->base) {
            high = middle;
        } else if (address - item->base >= item->bytes) {
            low = middle + 1;
        } else {
            size_t index = (address - item->base) /
                           (item->real_image ? sizeof(double) : sizeof(sv4_t));
            if (!item->listed[index]) {
                item->listed[index] = 1;
                item->changed[item->changed_count++] = index;
            }
            return 1;
        }
    }
    return 0;
}

#ifdef LLG_CO_DEBUG
// Every cell no write listed still equals its image: a store that bypasses
// the publications would otherwise leave a stale sampled value unnoticed.
static void sampled_cells_check(const llg_sampled_cells_t* item) {
    for (size_t index = 0; index < item->count; index++) {
        if (item->listed[index]) continue;
        int32_t same = item->real_image
                       ? memcmp(&item->real_image[index], &item->real_cells[index],
                                sizeof(double)) == 0
                       : llg_sv4_width(item->image[index]) ==
                                 llg_sv4_width(item->cells[index]) &&
                             sv4_same(item->image[index], item->cells[index]);
        if (!same) {
            llg_msg(LLG_MSG_RUNTIME_ERROR, NULL,
                    "sampled array cell %llu changed without a publication",
                    (unsigned long long)index);
            llg_last_failure = 1;
            g.finish = 1;
            return;
        }
    }
}
#endif

// Copies the cells written since the last sample: every other cell already
// equals its image.
static LLG_OUTLYING void sample_preponed_cells(void) {
    for (llg_sampled_cells_t* item = g.sampled_cells; item; item = item->next) {
#ifdef LLG_CO_DEBUG
        if (!item->whole) sampled_cells_check(item);
#endif
        for (size_t listed = 0; listed < item->changed_count; listed++) {
            size_t index = item->changed[listed];
            item->listed[index] = 0;
            if (item->whole) continue;
            if (item->real_image) item->real_image[index] = item->real_cells[index];
            else sv4_copy(&item->image[index], &item->cells[index]);
        }
        if (item->changed_count || item->whole) {
            assertion_inputs_changed(item->readers, item->reader_count);
            sampled_domains_stale(item->domains, item->domain_count);
        }
        item->changed_count = 0;
        if (!item->whole) continue;
        item->whole = 0;
        if (item->real_image) {
            memcpy(item->real_image, item->real_cells, item->count * sizeof(double));
            continue;
        }
        for (size_t index = 0; index < item->count; index++)
            sv4_copy(&item->image[index], &item->cells[index]);
    }
}

static void report_sampled_failure(const char* message, uint64_t identity) {
    llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "%s %llu", message, (unsigned long long)identity);
    llg_last_failure = 1;
    g.finish = 1;
}

static llg_sampled_clock_t* find_sampled_clock(uint64_t identity) {
    return identity < g.sampled_clocks_capacity ? g.sampled_clocks[identity] : NULL;
}

static llg_sampled_domain_t* find_sampled_domain(uint64_t identity) {
    return identity < g.sampled_domains_capacity ? g.sampled_domains[identity]
                                                 : NULL;
}

// Capacity of a dense identity table that `identity` indexes; doubling keeps
// registration linear in the number of identities.
static size_t sampled_table_capacity(size_t capacity, uint64_t identity,
                                     const char* what) {
    if (identity >= SIZE_MAX / 2 / sizeof(void*)) llg_fatal_allocation(what, SIZE_MAX, 1);
    size_t grown = capacity ? capacity : 8;
    while (grown <= identity) grown *= 2;
    return grown;
}

static void sampled_clocks_reserve(uint64_t identity) {
    if (identity < g.sampled_clocks_capacity) return;
    size_t grown = sampled_table_capacity(g.sampled_clocks_capacity, identity,
                                          "sampled-value clocks");
    llg_sampled_clock_t** table = (llg_sampled_clock_t**)llg_checked_calloc(
        grown, sizeof(*table), "sampled-value clocks");
    for (size_t index = 0; index < g.sampled_clocks_capacity; index++)
        table[index] = g.sampled_clocks[index];
    free(g.sampled_clocks);
    g.sampled_clocks = table;
    g.sampled_clocks_capacity = grown;
}

static void sampled_domains_reserve(uint64_t identity) {
    if (identity < g.sampled_domains_capacity) return;
    size_t grown = sampled_table_capacity(g.sampled_domains_capacity, identity,
                                          "sampled-value domains");
    llg_sampled_domain_t** table = (llg_sampled_domain_t**)llg_checked_calloc(
        grown, sizeof(*table), "sampled-value domains");
    for (size_t index = 0; index < g.sampled_domains_capacity; index++)
        table[index] = g.sampled_domains[index];
    free(g.sampled_domains);
    g.sampled_domains = table;
    g.sampled_domains_capacity = grown;
}

static llg_sampled_clock_t* sampled_clock_new(uint64_t identity) {
    if (find_sampled_clock(identity)) {
        report_sampled_failure("duplicate sampled-value clock", identity);
        return NULL;
    }
    sampled_clocks_reserve(identity);
    llg_sampled_clock_t* clock = (llg_sampled_clock_t*)llg_checked_calloc(
        1, sizeof(*clock), "sampled-value clock");
    g.sampled_clocks[identity] = clock;
    return clock;
}

int32_t llg_sampled_clock_register_edge(uint64_t identity, sv4_t* signal, int32_t edge,
                                    llg_sampled_gate_fn gate, void* data) {
    if (!signal || (edge != LLG_EV_POSEDGE && edge != LLG_EV_NEGEDGE)) {
        report_sampled_failure("invalid sampled-value clock", identity);
        return 0;
    }
    llg_sampled_clock_t* clock = sampled_clock_new(identity);
    if (!clock) return 0;
    clock->signal = signal;
    clock->edge = edge;
    clock->gate = gate;
    clock->data = data;
    clock->next_edge = g.sampled_edge_clocks;
    g.sampled_edge_clocks = clock;
    if (gate) ++g.sampled_edge_gates;
    llg_clock_signal_t* users = clock_signal_get(signal);
    clock->next_signal = users->sampled;
    users->sampled = clock;
    // The entry marks the signal for changes in a turn (dependencies.c).
    clocking_edge_get(signal)->keep_ticks = 1;
    return 1;
}

int32_t llg_sampled_clock_register_event(uint64_t identity, llg_sampled_gate_fn gate,
                                     void* data) {
    llg_sampled_clock_t* clock = sampled_clock_new(identity);
    if (!clock) return 0;
    clock->gate = gate;
    clock->data = data;
    return 1;
}

int32_t llg_sampled_domain_register(uint64_t identity, uint64_t clock_identity,
                                llg_sampled_domain_eval_fn value, void* data,
                                uint64_t history_ticks) {
    llg_sampled_clock_t* clock = find_sampled_clock(clock_identity);
    if (!clock || !value || history_ticks == 0) {
        report_sampled_failure("invalid sampled-value domain", identity);
        return 0;
    }
    if (find_sampled_domain(identity)) {
        report_sampled_failure("duplicate sampled-value domain", identity);
        return 0;
    }
    sampled_domains_reserve(identity);
    llg_sampled_domain_t* domain = (llg_sampled_domain_t*)llg_checked_calloc(
        1, sizeof(*domain), "sampled-value domain");
    domain->clock = clock;
    domain->value = value;
    domain->data = data;
    // Registration precedes process startup, so the Preponed snapshots still
    // hold every variable's declaration or default value: the initial value
    // that $past and the value change functions use before enough ticks.
    const sv4_t empty = SV4_EMPTY;
    domain->initial = empty;
    value(data, &domain->initial);
    domain->current = empty;
    domain->quiet = UINT32_MAX;
    domain->stale = 1;
    // `$past(e, n)` may skip the current time step and then n - 1 earlier
    // ones; a ring larger than memory can hold is never reached in practice
    // because it grows only as ticks occur.
    domain->limit = history_ticks >= SIZE_MAX ? SIZE_MAX : (size_t)history_ticks + 1;
    if (clock->n_domains == clock->domains_capacity) {
        size_t grown = clock->domains_capacity ? clock->domains_capacity * 2 : 4;
        llg_sampled_domain_t** domains = (llg_sampled_domain_t**)llg_checked_malloc(
            grown, sizeof(*domains), "sampled-value clock domains");
        for (size_t index = 0; index < clock->n_domains; index++)
            domains[index] = clock->domains[index];
        free(clock->domains);
        clock->domains = domains;
        clock->domains_capacity = grown;
    }
    clock->domains[clock->n_domains++] = domain;
    g.sampled_domains[identity] = domain;
    return 1;
}

// Registration tables (llg_rt.h): each row goes through the registration it
// stands for.

// A malformed table is refused at the first row that cannot be registered.
static LLG_OUTLYING int32_t sampled_table_refused(uint32_t row) {
    report_sampled_failure("invalid sampled-value registration row", row);
    return 0;
}

static LLG_OUTLYING int32_t sampled_signal_row(llg_reg_reader_t* reader, const void* data,
                                               uint32_t index, void* context) {
    const llg_sampled_signal_row_t* row = (const llg_sampled_signal_row_t*)data;
    (void)context;
    sv4_t* value = (sv4_t*)reg_object(reader, row->value);
    const sv4_t** value_image = (const sv4_t**)reg_object(reader, row->value_image);
    double* real = (double*)reg_object(reader, row->real);
    const double** real_image = (const double**)reg_object(reader, row->real_image);
    if (reader->bad ||
        (value ? !value_image || real || real_image : !real || !real_image || value_image))
        return sampled_table_refused(index);
    if (value) {
        *value_image = llg_sampled_register_value(value);
        return *value_image != NULL;
    }
    *real_image = llg_sampled_register_real(real);
    return *real_image != NULL;
}

LLG_OUTLYING int32_t llg_sampled_register_signals(const llg_reg_table_t* tables, uint32_t count) {
    return reg_tables_register(tables, count, sizeof(llg_sampled_signal_row_t),
                               sampled_signal_row, NULL, sampled_table_refused);
}

static LLG_OUTLYING int32_t sampled_cells_row(llg_reg_reader_t* reader, const void* data,
                                              uint32_t index, void* context) {
    const llg_sampled_cells_row_t* row = (const llg_sampled_cells_row_t*)data;
    (void)context;
    const sv4_t* cells = (const sv4_t*)reg_object(reader, row->cells);
    const sv4_t** image = (const sv4_t**)reg_object(reader, row->image);
    const double* real_cells = (const double*)reg_object(reader, row->real_cells);
    const double** real_image = (const double**)reg_object(reader, row->real_image);
    if (reader->bad ||
        (cells ? !image || real_cells || real_image : !real_cells || !real_image || image))
        return sampled_table_refused(index);
    if (cells) {
        *image = llg_sampled_cells(cells, row->count);
        return *image != NULL;
    }
    *real_image = llg_sampled_real_cells(real_cells, row->count);
    return *real_image != NULL;
}

LLG_OUTLYING int32_t llg_sampled_register_cell_images(const llg_reg_table_t* tables,
                                                      uint32_t count) {
    return reg_tables_register(tables, count, sizeof(llg_sampled_cells_row_t),
                               sampled_cells_row, NULL, sampled_table_refused);
}

static LLG_OUTLYING int32_t sampled_clock_row(llg_reg_reader_t* reader, const void* data,
                                              uint32_t index, void* context) {
    const llg_sampled_clock_row_t* row = (const llg_sampled_clock_row_t*)data;
    (void)context;
    sv4_t* signal = (sv4_t*)reg_object(reader, row->signal);
    llg_sampled_gate_fn gate = (llg_sampled_gate_fn)reg_function(reader, row->gate);
    if (reader->bad || (!signal && row->edge)) return sampled_table_refused(index);
    return signal ? llg_sampled_clock_register_edge(row->clock, signal, row->edge, gate, NULL)
                  : llg_sampled_clock_register_event(row->clock, gate, NULL);
}

LLG_OUTLYING int32_t llg_sampled_register_clocks(const llg_reg_table_t* tables, uint32_t count) {
    return reg_tables_register(tables, count, sizeof(llg_sampled_clock_row_t), sampled_clock_row,
                               NULL, sampled_table_refused);
}

static LLG_OUTLYING int32_t sampled_domain_row(llg_reg_reader_t* reader, const void* data,
                                               uint32_t index, void* context) {
    const llg_sampled_domain_row_t* row = (const llg_sampled_domain_row_t*)data;
    (void)context;
    llg_sampled_domain_eval_fn value =
        (llg_sampled_domain_eval_fn)reg_function(reader, row->value);
    if (reader->bad) return sampled_table_refused(index);
    return llg_sampled_domain_register(row->identity, row->clock, value, NULL,
                                       row->history_ticks);
}

LLG_OUTLYING int32_t llg_sampled_register_domains(const llg_reg_table_t* tables, uint32_t count) {
    return reg_tables_register(tables, count, sizeof(llg_sampled_domain_row_t),
                               sampled_domain_row, NULL, sampled_table_refused);
}

/* The watch of a registered image, given one when `create`: NULL for an
 * unwatched image that is not to be watched, or past the watch limit. */
static LLG_OUTLYING llg_sampled_watch_t* sampled_watch_of(llg_sampled_value_t* item,
                                                          int32_t create) {
    if (item->watch) return &g.sampled_watches[item->watch - 1u];
    if (!create) return NULL;
    size_t at = g.sampled_watch_count;
    if (at >= UINT32_MAX) return NULL;
    if ((at & (at - 1u)) == 0) {
        const size_t capacity = at ? at * 2u : 1u;
        llg_sampled_watch_t* grown = (llg_sampled_watch_t*)llg_checked_malloc(
            capacity, sizeof(*grown), "sampled image watches");
        llg_sampled_watch_pair_t* pairs = (llg_sampled_watch_pair_t*)llg_checked_malloc(
            capacity, sizeof(*pairs), "sampled image watches");
        if (at) {
            memcpy(grown, g.sampled_watches, at * sizeof(*grown));
            memcpy(pairs, g.sampled_watch_pairs, at * sizeof(*pairs));
        }
        free(g.sampled_watches);
        free(g.sampled_watch_pairs);
        g.sampled_watches = grown;
        g.sampled_watch_pairs = pairs;
    }
    g.sampled_watches[at] = (llg_sampled_watch_t){.record = item};
    g.sampled_watch_pairs[at] = (llg_sampled_watch_pair_t){.image = &item->value,
                                                           .signal = item->signal};
    g.sampled_watch_count = at + 1u;
    item->watch = (uint32_t)(at + 1u);
    return &g.sampled_watches[at];
}

// Watched images leave the copy list: their own loop compares and copies.
static LLG_OUTLYING void sampled_watches_unlink(void) {
    for (llg_sampled_value_t** link = &g.sampled_values; *link;) {
        if ((*link)->watch) *link = (*link)->next;
        else link = &(*link)->next;
    }
}

/* The domain-count field and list of the image that a domain input row
 * names, or NULL for a malformed row. Counting (`store` 0) watches each
 * signal image. */
static LLG_OUTLYING llg_sampled_domain_t*** sampled_domain_input_target(
    llg_reg_reader_t* reader, const llg_sampled_domain_input_row_t* row, int32_t store,
    uint32_t** count) {
    const sv4_t* signal = (const sv4_t*)reg_object(reader, row->signal);
    const void* cells = reg_object(reader, row->cells);
    if (reader->bad || !find_sampled_domain(row->domain) || (signal != NULL) == (cells != NULL))
        return NULL;
    if (signal) {
        llg_sampled_value_t* item = sampled_record(signal);
        llg_sampled_watch_t* watch = item ? sampled_watch_of(item, !store) : NULL;
        if (!watch) return NULL;
        *count = &watch->domain_count;
        return &watch->domains;
    }
    llg_sampled_cells_t* item = sampled_cells_registered((uintptr_t)cells);
    if (!item) return NULL;
    *count = &item->domain_count;
    return &item->domains;
}

static LLG_OUTLYING int32_t sampled_domain_input_row(llg_reg_reader_t* reader, const void* data,
                                                     uint32_t index, void* context) {
    const llg_sampled_domain_input_row_t* row = (const llg_sampled_domain_input_row_t*)data;
    const int32_t store = *(const int32_t*)context;
    uint32_t* count = NULL;
    llg_sampled_domain_t*** domains = sampled_domain_input_target(reader, row, store, &count);
    if (!domains || (!store && *count == UINT32_MAX)) return sampled_table_refused(index);
    if (store) {
        llg_sampled_domain_t* domain = find_sampled_domain(row->domain);
        domain->followed = 1;
        (*domains)[(*count)++] = domain;
    } else {
        ++*count;
    }
    return 1;
}

// The next `count` entries of the domain lists, from `at`.
static llg_sampled_domain_t** sampled_domain_input_span(llg_sampled_domain_t*** at,
                                                        uint32_t* count) {
    llg_sampled_domain_t** span = *count ? *at : NULL;
    *at += *count;
    *count = 0;
    return span;
}

/* Two passes over the rows, as llg_assertion_register_inputs: the first
 * counts each image's domains, the second fills one owned list and marks
 * the domains followed. */
LLG_OUTLYING int32_t llg_sampled_register_domain_inputs(const llg_reg_table_t* tables,
                                                        uint32_t count) {
    if (!g.initialized || g.running || g.config_error || g.sampled_domain_readers)
        return sampled_table_refused(0);
    uint64_t rows = 0;
    for (uint32_t table = 0; table < count; table++) rows += tables[table].count;
    if (!rows || rows > UINT32_MAX) return sampled_table_refused(0);
    int32_t store = 0;
    if (!reg_tables_register(tables, count, sizeof(llg_sampled_domain_input_row_t),
                             sampled_domain_input_row, &store, sampled_table_refused))
        return 0;
    sampled_watches_unlink();
    g.sampled_domain_readers = (llg_sampled_domain_t**)llg_checked_malloc(
        (size_t)rows, sizeof(llg_sampled_domain_t*), "sampled-value domain inputs");
    llg_sampled_domain_t** at = g.sampled_domain_readers;
    for (size_t index = 0; index < g.sampled_watch_count; index++)
        g.sampled_watches[index].domains =
            sampled_domain_input_span(&at, &g.sampled_watches[index].domain_count);
    for (llg_sampled_cells_t* item = g.sampled_cells; item; item = item->next)
        item->domains = sampled_domain_input_span(&at, &item->domain_count);
    store = 1;
    return reg_tables_register(tables, count, sizeof(llg_sampled_domain_input_row_t),
                               sampled_domain_input_row, &store, sampled_table_refused);
}

// Make room for one more run, oldest first in the new storage. Growth
// doubles up to the domain's limit, so steady-state ticks reuse slots.
static void sampled_domain_grow(llg_sampled_domain_t* domain) {
    size_t grown = domain->capacity == 0              ? 4
                   : domain->capacity > domain->limit / 2 ? domain->limit
                                                          : domain->capacity * 2;
    if (grown > domain->limit) grown = domain->limit;
    sv4_t* samples = (sv4_t*)llg_checked_malloc(grown, sizeof(*samples),
                                                "sampled-value history");
    uint64_t* ticks = (uint64_t*)llg_checked_malloc(grown, sizeof(*ticks),
                                                    "sampled-value history");
    uint64_t* times = (uint64_t*)llg_checked_malloc(grown, sizeof(*times),
                                                    "sampled-value history");
    size_t oldest = domain->count
                        ? (domain->newest + domain->capacity + 1 - domain->count) %
                              domain->capacity
                        : 0;
    for (size_t index = 0; index < domain->count; index++) {
        size_t from = (oldest + index) % domain->capacity;
        samples[index] = domain->samples[from];
        ticks[index] = domain->ticks[from];
        times[index] = domain->times[from];
    }
    const sv4_t empty = SV4_EMPTY;
    for (size_t index = domain->count; index < grown; index++) samples[index] = empty;
    free(domain->samples);
    free(domain->ticks);
    free(domain->times);
    domain->samples = samples;
    domain->ticks = ticks;
    domain->times = times;
    domain->capacity = grown;
    domain->newest = domain->count ? domain->count - 1 : 0;
}

// Whether `image` already holds `value`: its width, sign and bits.
static int32_t sampled_same(const sv4_t* image, const sv4_t* value) {
    if (llg_sv4_signed(*image) != llg_sv4_signed(*value)) return 0;
    if (llg_nv_same(image, value)) return 1;
    const uint32_t width = llg_sv4_width(*image);
    return width == llg_sv4_width(*value) && width > 64 && sv4_same(*image, *value);
}

/* The readers of a domain whose tick took the newest sample: `repeated` when
 * it is a new time step's sample equal to the one before (else it overwrote
 * this step's sample, or differs). A read of the latest `window` samples
 * ($past(e, window - 1), or a value change function's two) can differ from
 * the last one only while fewer than `window` ticks in a row sampled what
 * the tick before them did. */
static LLG_OUTLYING void sampled_domain_ticked(llg_sampled_domain_t* domain, int32_t repeated) {
    if (repeated) {
        if (domain->quiet != UINT32_MAX) domain->quiet++;
    } else {
        domain->quiet = 0;
    }
    if (domain->quiet < domain->window)
        assertion_inputs_changed(domain->readers, domain->reader_count);
}

// The sample of the run before the newest one: the initial value before
// the second run.
static const sv4_t* sampled_domain_previous(const llg_sampled_domain_t* domain) {
    return domain->count > 1
               ? &domain->samples[(domain->newest + domain->capacity - 1u) % domain->capacity]
               : &domain->initial;
}

#ifdef LLG_CO_DEBUG
// A followed domain that did not evaluate holds what an evaluation gives.
static void sampled_domain_check(llg_sampled_domain_t* domain) {
    sv4_t value = SV4_EMPTY;
    domain->value(domain->data, &value);
    const int32_t same = sampled_same(&domain->samples[domain->newest], &value);
    sv4_destroy(&value);
    if (!same) {
        llg_msg(LLG_MSG_INTERNAL, NULL, "followed sampled-value domain changed without an input");
        abort();
    }
}
#endif

// A new run for the tick numbered `tick` of this time step.
static void sampled_domain_run(llg_sampled_domain_t* domain, uint64_t tick) {
    if (domain->count == domain->capacity && domain->capacity < domain->limit)
        sampled_domain_grow(domain);
    domain->newest = domain->count ? (domain->newest + 1) % domain->capacity : 0;
    if (domain->count < domain->capacity) domain->count++;
    domain->ticks[domain->newest] = tick;
    domain->times[domain->newest] = g.now;
}

/* Record the clock's tick in every domain on it. A tick repeated within a
 * time step overwrites that step's sample, so each step counts once. A
 * followed domain none of whose inputs changed since its last evaluation
 * samples what that evaluation did: a new step extends the newest run and a
 * repeated tick leaves it. */
static LLG_WARM void sampled_clock_record(llg_sampled_clock_t* clock) {
    clock->tick_time1 = g.now + 1;
    for (size_t index = 0; index < clock->n_domains; index++) {
        llg_sampled_domain_t* domain = clock->domains[index];
        const int32_t fresh = domain->count == 0 || domain->times[domain->newest] != g.now;
        if (!domain->stale) {
            if (fresh) {
                domain->ticks[domain->newest] = ++domain->tick_count;
                domain->times[domain->newest] = g.now;
            }
#ifdef LLG_CO_DEBUG
            sampled_domain_check(domain);
#endif
            if (LLG_CO_UNLIKELY(fresh && domain->reader_count != 0))
                sampled_domain_ticked(domain, 1);
            continue;
        }
        if (fresh) {
            sampled_domain_run(domain, ++domain->tick_count);
        } else if (domain->ticks[domain->newest] -
                       (domain->count > 1 ? domain->ticks[(domain->newest + domain->capacity - 1u) %
                                                          domain->capacity]
                                          : 0) >
                   1) {
            // The step's tick leaves the run it extended for one of its own.
            domain->ticks[domain->newest]--;
            sampled_domain_run(domain, domain->tick_count);
        }
        domain->value(domain->data, &domain->samples[domain->newest]);
        domain->stale = (uint8_t)!domain->followed;
        if (LLG_CO_UNLIKELY(domain->reader_count != 0))
            sampled_domain_ticked(domain, fresh && sampled_same(sampled_domain_previous(domain),
                                                                &domain->samples[domain->newest]));
    }
}

void llg_sampled_clock_tick(uint64_t identity) {
    llg_sampled_clock_t* clock = find_sampled_clock(identity);
    if (!clock || clock->signal) {
        report_sampled_failure("sampled-value clock is not an event clock", identity);
        return;
    }
    if (clock->gate && !clock->gate(clock->data)) return;
    sampled_clock_record(clock);
}

// `users` is the record of the changed signal, which has edge clocks.
static void sampled_domain_clock_signal_changed(const llg_clock_signal_t* users, sv4_t old,
                                                sv4_t value, int32_t deferred) {
    for (llg_sampled_clock_t* clock = users->sampled; clock; clock = clock->next_signal) {
        if (!ev_matches_changed(old, value, clock->edge)) continue;
        if (clock->gate && !(deferred ? clock->gate_open : clock->gate(clock->data)))
            continue;
        sampled_clock_record(clock);
    }
}

/* An event clock's gate is read at the event (AA-D6), which a deferred change
 * reaches only at its check. A change that ends on the clock's edge ended on a
 * write matching it, so the last matching write is the one that counts. Only
 * models with a gated edge clock call this, at every deferred write. */
static LLG_WARM void sampled_clock_gates_latch(sv4_t* signal, sv4_t old, sv4_t value) {
    const llg_clock_signal_t* users = clock_signal_find(signal);
    if (!users) return;
    for (llg_sampled_clock_t* clock = users->sampled; clock; clock = clock->next_signal) {
        if (clock->gate && ev_matches_changed(old, value, clock->edge))
            clock->gate_open = (uint8_t)(clock->gate(clock->data) != 0);
    }
}

// The k-th time step strictly before the current one in which the clock
// ticked (IEEE 1800-2009 16.9.3), or NULL when fewer ticks exist. A tick in
// the current step is not one of them, but the latest tick before it is, as
// when procedural code evaluates between clock edges. The ring keeps the
// latest `limit` ticks; the run holding the wanted tick is the oldest whose
// last tick is not before it (a binary search by age).
static const sv4_t* sampled_domain_prior(const llg_sampled_domain_t* domain,
                                         uint64_t ticks) {
    const uint64_t skip = domain->count && domain->times[domain->newest] == g.now ? 1 : 0;
    const uint64_t kept =
        domain->tick_count < domain->limit ? domain->tick_count : (uint64_t)domain->limit;
    if (ticks == 0 || ticks > kept - skip) return NULL;
    const uint64_t wanted = domain->tick_count - skip - (ticks - 1u);
    size_t low = 0, high = domain->count - 1u;
    while (low < high) {
        const size_t middle = low + (high - low + 1u) / 2u;
        const size_t run = (domain->newest + domain->capacity - middle) % domain->capacity;
        if (domain->ticks[run] >= wanted) low = middle;
        else high = middle - 1u;
    }
    return &domain->samples[(domain->newest + domain->capacity - low) % domain->capacity];
}

sv4_t llg_sampled_domain_past(uint64_t identity, uint64_t ticks) {
    llg_sampled_domain_t* domain = find_sampled_domain(identity);
    if (!domain) {
        report_sampled_failure("sampled-value domain is not registered", identity);
        return sv4_x(1, 0);
    }
    if (ticks == 0) return sv4_clone(&domain->initial);
    const sv4_t* prior = sampled_domain_prior(domain, ticks);
    return sv4_clone(prior ? prior : &domain->initial);
}

LLG_WARM void llg_sampled_domain_past_to(sv4_t* dst, uint64_t identity, uint64_t ticks) {
    llg_sampled_domain_t* domain = find_sampled_domain(identity);
    if (!domain) {
        report_sampled_failure("sampled-value domain is not registered", identity);
        sv4_replace(dst, sv4_x(1, 0));
        return;
    }
    const sv4_t* prior = ticks ? sampled_domain_prior(domain, ticks) : NULL;
    sv4_copy(dst, prior ? prior : &domain->initial);
}

static int32_t sampled_domain_lsb_one(sv4_t value) {
    if (llg_sv4_width(value) == 0 || llg_sv4_word(value, 0, LLG_SV4_X) & 1ULL || llg_sv4_word(value, 0, LLG_SV4_Z) & 1ULL) return 0;
    return (llg_sv4_word(value, 0, LLG_SV4_BITS) & 1ULL) != 0;
}

static int32_t sampled_domain_lsb_zero(sv4_t value) {
    if (llg_sv4_width(value) == 0 || llg_sv4_word(value, 0, LLG_SV4_X) & 1ULL || llg_sv4_word(value, 0, LLG_SV4_Z) & 1ULL) return 0;
    return (llg_sv4_word(value, 0, LLG_SV4_BITS) & 1ULL) == 0;
}

// The Preponed value of the calling time step: the tick sample when the clock
// ticked in this step, otherwise one evaluation cached for the step.
static const sv4_t* sampled_domain_current(llg_sampled_domain_t* domain) {
    if (domain->count && domain->times[domain->newest] == g.now)
        return &domain->samples[domain->newest];
    if (!domain->current_valid || domain->current_time != g.now) {
        domain->value(domain->data, &domain->current);
        domain->current_time = g.now;
        domain->current_valid = 1;
    }
    return &domain->current;
}

LLG_WARM int32_t llg_sampled_domain_status(uint64_t identity, int32_t kind) {
    llg_sampled_domain_t* domain = find_sampled_domain(identity);
    if (!domain) {
        report_sampled_failure("sampled-value domain is not registered", identity);
        return 0;
    }
    // Value change functions compare the current step's Preponed value with
    // the most recent strictly prior tick, or with the initial value at or
    // before the first tick (16.9.3).
    sv4_t current = *sampled_domain_current(domain);
    const sv4_t* prior = sampled_domain_prior(domain, 1);
    sv4_t previous = prior ? *prior : domain->initial;
    switch (kind) {
        case 0: return sampled_domain_lsb_one(current) && !sampled_domain_lsb_one(previous);
        case 1: return sampled_domain_lsb_zero(current) && !sampled_domain_lsb_zero(previous);
        case 2: return sv4_same(current, previous);
        case 3: return !sv4_same(current, previous);
        default:
            llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "invalid sampled-value status kind %" PRId32, kind);
            llg_last_failure = 1;
            g.finish = 1;
            return 0;
    }
}

// Whether a narrow image already holds `value`: 0 for a wide one.
static inline int32_t sampled_narrow_same(const sv4_t* image, const sv4_t* value) {
    return llg_nv_same(image, value) && llg_sv4_signed(*image) == llg_sv4_signed(*value);
}

// The watched image at `index` that the narrow compare did not find equal.
static LLG_OUTLYING void sample_watched_image(size_t index) {
    const llg_sampled_watch_pair_t* pair = &g.sampled_watch_pairs[index];
    if (sampled_same(pair->image, pair->signal)) return;
    sv4_copy(pair->image, pair->signal);
    sampled_watch_changed(&g.sampled_watches[index]);
}

/* The images settling batch members and followed domains read: one that
 * changes notifies them. A historied one copies again with its history
 * below. */
static LLG_OUTLYING void sample_preponed_watched(void) {
    const llg_sampled_watch_pair_t* pairs = g.sampled_watch_pairs;
    const size_t count = g.sampled_watch_count;
    for (size_t index = 0; index < count; index++) {
        if (LLG_CO_LIKELY(sampled_narrow_same(pairs[index].image, pairs[index].signal))) continue;
        sample_watched_image(index);
    }
}

// Runs once per time step; each list is predicted empty so that a model
// without assertions or sampled values runs a few straight lines here.
static void sample_preponed_values(void) {
    g.assertion_edges_pending = 0;
    if (LLG_CO_UNLIKELY(g.assertions != NULL)) assertion_marks_preponed();
    // The scheduler revisits PREPONED for zero-delay deltas in the same time
    // slot. #1step samples are fixed at the slot boundary and must not observe
    // values written by later active/NBA iterations.
    if (g.sampled_time_valid && g.sampled_time == g.now) return;
    g.sampled_time = g.now;
    g.sampled_time_valid = 1;
    if (LLG_CO_LIKELY(!g.sampled_reals && !g.sampled_values && !g.sampled &&
                      !g.sampled_cells && !g.sampled_watch_count))
        return;
    if (LLG_CO_UNLIKELY(g.sampled_cells != NULL)) sample_preponed_cells();
    if (LLG_CO_UNLIKELY(g.sampled_watch_count != 0)) sample_preponed_watched();
    for (llg_sampled_real_t* item = g.sampled_reals; item; item = item->next)
        item->value = *item->signal;
    for (llg_sampled_value_t* item = g.sampled_values; item; item = item->next)
        sv4_copy(&item->value, item->signal);
    for (llg_sampled_value_t* item = g.sampled; item; item = item->next) {
        sv4_copy(&item->value, item->signal);
        sampled_history_record(item, &item->value);
    }
}

// Clockvar samples publish like signal writes, so `@(cb.x)` and edges of a
// clockvar wake on a changed sampled value (IEEE 1800-2009 14.15).
static void clocking_publish(sv4_t* sample, const sv4_t* value) {
    clocking_sample_publication = 1;
    sig_write(sample, *value);
    clocking_sample_publication = 0;
}

static void clocking_publish_real(double* sample, double value) {
    clocking_sample_publication = 1;
    real_write(sample, value);
    clocking_sample_publication = 0;
}

int32_t llg_clocking_sample(const sv4_t* source, sv4_t* sample) {
    if (!sample) return 0;
    const sv4_t* value = llg_sampled_value(source);
    if (!value) return 0;
    clocking_publish(sample, value);
    return 1;
}

typedef struct {
    sv4_t* source;
    sv4_t* sample;
} llg_clocking_observed_t;

static void clocking_copy_observed(void* data) {
    llg_clocking_observed_t* copy = (llg_clocking_observed_t*)data;
    clocking_publish(copy->sample, copy->source);
    free(copy);
}

int32_t llg_clocking_sample_observed(sv4_t* source, sv4_t* sample) {
    if (!source || !sample) return 0;
    if (!find_sampled_value(source)) {
        report_unregistered_sampled_signal();
        return 0;
    }
    llg_clocking_observed_t* copy = (llg_clocking_observed_t*)llg_checked_malloc(
        1, sizeof(*copy), "clocking observed sample");
    copy->source = source;
    copy->sample = sample;
    if (!llg_schedule_region_callback(LLG_REGION_OBSERVED,
                                      clocking_copy_observed, copy)) {
        free(copy);
        return 0;
    }
    return 1;
}

// The newest retained value at or before `ticks` in the past.
static const sv4_t* clocking_history_value(const sv4_t* source, uint64_t ticks) {
    llg_sampled_value_t* item = find_sampled_value(source);
    if (!item) {
        report_unregistered_sampled_signal();
        return NULL;
    }
    uint64_t target = g.now < ticks ? 0 : g.now - ticks;
    llg_sampled_history_t* selected = NULL;
    for (llg_sampled_history_t* history = item->history; history;
         history = history->next) {
        if (history->time > target) continue;
        if (!selected || selected->time < history->time) selected = history;
    }
    return selected ? &selected->value : &item->value;
}

int32_t llg_clocking_sample_history(sv4_t* source, sv4_t* sample, uint64_t ticks) {
    if (!source || !sample) return 0;
    const sv4_t* value = clocking_history_value(source, ticks);
    if (!value) return 0;
    clocking_publish(sample, value);
    return 1;
}

// Real clockvars are sampled from the 64-bit IEEE image their expression
// keeps in packed storage, so they share the packed Preponed, Observed and
// history entries; only the final store decodes the image.
static int32_t clocking_store_real(const sv4_t* image, double* sample) {
    if (!image || llg_sv4_width(*image) != 64) {
        llg_msg(LLG_MSG_RUNTIME_ERROR, NULL, "real clocking sample needs a 64-bit image");
        llg_last_failure = 1;
        g.finish = 1;
        return 0;
    }
    clocking_publish_real(sample, sv4_bitstoreal(*image));
    return 1;
}

int32_t llg_clocking_sample_real(const sv4_t* source, double* sample) {
    if (!source || !sample) return 0;
    return clocking_store_real(llg_sampled_value(source), sample);
}

typedef struct {
    sv4_t* source;
    double* sample;
} llg_clocking_observed_real_t;

static void clocking_copy_observed_real(void* data) {
    llg_clocking_observed_real_t* copy = (llg_clocking_observed_real_t*)data;
    (void)clocking_store_real(copy->source, copy->sample);
    free(copy);
}

int32_t llg_clocking_sample_observed_real(sv4_t* source, double* sample) {
    if (!source || !sample) return 0;
    if (!find_sampled_value(source)) {
        report_unregistered_sampled_signal();
        return 0;
    }
    llg_clocking_observed_real_t* copy =
        (llg_clocking_observed_real_t*)llg_checked_malloc(
            1, sizeof(*copy), "clocking observed sample");
    copy->source = source;
    copy->sample = sample;
    if (!llg_schedule_region_callback(LLG_REGION_OBSERVED,
                                      clocking_copy_observed_real, copy)) {
        free(copy);
        return 0;
    }
    return 1;
}

int32_t llg_clocking_sample_history_real(sv4_t* source, double* sample,
                                     uint64_t ticks) {
    if (!source || !sample) return 0;
    const sv4_t* value = clocking_history_value(source, ticks);
    return value ? clocking_store_real(value, sample) : 0;
}
