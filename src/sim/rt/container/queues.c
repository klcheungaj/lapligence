/* A front pop leaves its slot before the elements (`head`): the elements stay
 * where they are, so popping the front of a queue costs what popping its back
 * does. The slots of that gap are empty. When the queue next needs room at its
 * end, the elements move back to the start of the block; a gap at least as long
 * as the elements has paid for that move with its pops, and a shorter one would
 * soon be taken back again, so the block then also grows as without a gap
 * (unless it is at the queue's bound). Every slot behind the elements is empty
 * as well. */
static sv4_t* llg_queue_block(const llg_queue_t* queue) {
    return queue->head ? queue->data - queue->head : queue->data;
}

static uint64_t* llg_queue_id_block(const llg_queue_t* queue) {
    return queue->head ? queue->element_ids - queue->head : queue->element_ids;
}

static void llg_queue_compact(llg_queue_t* queue) {
    size_t head = queue->head;
    if (!head) return;
    sv4_t* block = llg_queue_block(queue);
    uint64_t* ids = llg_queue_id_block(queue);
    if (queue->size) {
        memmove(block, queue->data, queue->size * sizeof(*block));
        memmove(ids, queue->element_ids, queue->size * sizeof(*ids));
    }
    // The moved elements' old slots and the gap: their values moved on or
    // were destroyed.
    for (size_t i = queue->size; i < queue->size + head; ++i) block[i] = (sv4_t)SV4_EMPTY;
    queue->data = block;
    queue->element_ids = ids;
    queue->head = 0;
}

// Free both blocks; the caller installs new storage or clears the queue.
static void llg_queue_free_blocks(llg_queue_t* queue) {
    free(llg_queue_block(queue));
    free(llg_queue_id_block(queue));
    queue->head = 0;
}

static void llg_queue_reserve(llg_queue_t* queue, size_t needed) {
    if (needed <= queue->capacity - queue->head) return;
    size_t gap = queue->head;
    llg_queue_compact(queue);
    if (needed <= queue->capacity && (gap >= queue->size || queue->capacity >= queue->limit))
        return;
    size_t capacity = queue->capacity ? queue->capacity : 4;
    while (capacity < needed || capacity <= queue->capacity) {
        if (capacity > SIZE_MAX / 2) {
            capacity = needed;
            break;
        }
        capacity *= 2;
    }
    if (capacity > queue->limit) capacity = queue->limit;
    if (capacity < needed)
        llg_container_fatal("queue capacity exceeds declared bound");
    if (capacity <= queue->capacity) return;
    queue->data = llg_realloc_items(queue->data, capacity, sizeof(*queue->data));
    queue->element_ids = llg_realloc_items(
        queue->element_ids, capacity, sizeof(*queue->element_ids));
    for (size_t i = queue->capacity; i < capacity; ++i)
        queue->data[i] = (sv4_t)SV4_EMPTY;
    queue->capacity = capacity;
}

/* `dependency` is the queue's contents marker, which a `ref` wait on the
 * cell follows (llg_ref_wait_spec); writes to a removed element's cell
 * publish it too. Destroying the queue clears it. */
struct llg_queue_cell {
    llg_queue_t* owner;
    sv4_t* dependency;
    llg_container_notify_fn notify;
    struct llg_queue_cell* next;
    uint64_t identity;
    size_t refs;
    sv4_t value;
    uint8_t two_state;
};

/* Snapshot before storage is overwritten, and disconnect only the removed
 * identities. Surviving element references follow insertions and reorders. */
static void llg_queue_disconnect(llg_queue_t* queue, uint64_t identity) {
    struct llg_queue_cell** link = &queue->references;
    while (*link) {
        struct llg_queue_cell* cell = *link;
        if (identity && cell->identity != identity) {
            link = &cell->next;
            continue;
        }
        for (size_t i = 0; i < queue->size; ++i) {
            if (queue->element_ids[i] == cell->identity) {
                sv4_copy(&cell->value, &queue->data[i]);
                break;
            }
        }
        *link = cell->next;
        cell->next = NULL;
        cell->owner = NULL;
    }
}

void llg_queue_init(llg_queue_t* queue, uint32_t element_width,
                    int8_t element_signed, int32_t element_two_state,
                    uint64_t maximum_elements) {
    llg_check_element_type(element_width);
    memset(queue, 0, sizeof(*queue));
    queue->element_width = element_width;
    queue->element_signed = !!element_signed;
    queue->element_two_state = !!element_two_state;
    queue->next_element_id = 1;
    queue->limit = maximum_elements == UINT64_MAX
                       ? SIZE_MAX
                       : llg_checked_count(maximum_elements, sizeof(sv4_t));
}

void llg_queue_destroy(llg_queue_t* queue) {
    for (struct llg_queue_cell* cell = queue->references; cell; cell = cell->next) {
        cell->dependency = NULL;
        cell->notify = NULL;
    }
    llg_queue_disconnect(queue, 0);
    sv4_destroy_array(queue->data, queue->size);
    llg_queue_free_blocks(queue);
    memset(queue, 0, sizeof(*queue));
}

void llg_queue_delete(llg_queue_t* queue) {
    llg_queue_disconnect(queue, 0);
    int32_t changed = queue->size != 0;
    sv4_destroy_array(queue->data, queue->size);
    queue->size = 0;
    llg_queue_compact(queue);
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS |
                            LLG_CONTAINER_CHANGED_SHAPE
                       : 0);
}

void llg_queue_copy(llg_queue_t* dst, const llg_queue_t* src) {
    // assign_values snapshots all inputs before destroying old storage. This
    // also gives self-assignment the normal queue identity invalidation rule.
    llg_queue_assign_values(dst, src->data, src->size);
}

void llg_queue_merge(llg_queue_t* dst, const llg_queue_t* a,
                     const llg_queue_t* b) {
    size_t count = a->size > b->size ? a->size : b->size;
    sv4_t* values = llg_packed_merge_values(
        a->data, a->size, b->data, b->size, count, dst->element_width,
        dst->element_signed, dst->element_two_state);
    llg_queue_assign_values(dst, values, count);
    sv4_destroy_array(values, count);
    free(values);
}

void llg_queue_assign_values(llg_queue_t* dst, const sv4_t* values,
                             size_t count) {
    size_t retained = count < dst->limit ? count : dst->limit;
    sv4_t* data = llg_alloc_items(retained, sizeof(*data));
    for (size_t i = 0; i < retained; ++i)
        data[i] = llg_element_assign(values[i], dst->element_width,
                                     dst->element_signed,
                                     dst->element_two_state);
    int32_t shape_changed = dst->size != retained;
    int32_t contents_changed = shape_changed;
    if (!contents_changed) {
        for (size_t i = 0; i < retained; ++i) {
            if (!sv4_same(dst->data[i], data[i])) {
                contents_changed = 1;
                break;
            }
        }
    }
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents_dependency = dst->contents_dependency;
    sv4_t* shape_dependency = dst->shape_dependency;
    llg_queue_disconnect(dst, 0);
    sv4_destroy_array(dst->data, dst->size);
    llg_queue_free_blocks(dst);
    dst->data = data;
    dst->element_ids = llg_alloc_items(retained, sizeof(*dst->element_ids));
    dst->size = retained;
    dst->capacity = retained;
    llg_queue_reset_element_ids(dst);
    if (retained != count)
        llg_container_warning(
            "bounded queue assignment pattern discarded tail elements");
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

sv4_t llg_queue_stream(const llg_queue_t* queue, uint32_t slice,
                       int32_t right_to_left, int32_t selector_kind, sv4_t first,
                       sv4_t second) {
    int64_t left;
    int64_t right;
    size_t count;
    llg_stream_bounds(selector_kind, first, second, queue->size, &left, &right,
                      &count);
    if (!count) {
        sv4_t empty;
        memset(&empty, 0, sizeof(empty));
        return empty;
    }
    if (count > (size_t)((LLG_SUPPORTED_WIDTH_LIMIT - 1u) / queue->element_width))
        llg_container_fatal("streaming value reaches supported width limit");
    sv4_t* values = llg_alloc_items(count, sizeof(*values));
    for (size_t offset = 0; offset < count; ++offset) {
        int64_t index = llg_stream_index_at(left, right, offset);
        sv4_t packed_index = sv4_from_i64(index, 64);
        values[offset] = llg_queue_get(queue, packed_index);
        sv4_destroy(&packed_index);
    }
    sv4_t result = llg_pack_stream_values(values, count, queue->element_width,
                                          slice, right_to_left);
    sv4_destroy_array(values, count);
    free(values);
    return result;
}

static void llg_queue_resize_default(llg_queue_t* queue, size_t size) {
    if (size > queue->limit)
        llg_container_fatal("streaming target exceeds bounded queue capacity");
    if (size <= queue->size) return;
    llg_queue_reserve(queue, size);
    sv4_t initial = llg_element_default(queue->element_width,
                                        queue->element_signed,
                                        queue->element_two_state);
    for (size_t index = queue->size; index < size; ++index) {
        sv4_copy(&queue->data[index], &initial);
        queue->element_ids[index] = llg_queue_new_element_id(queue);
    }
    sv4_destroy(&initial);
    queue->size = size;
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
}

static void llg_queue_unstream_assign_impl(llg_queue_t* dst, sv4_t source,
                               uint32_t slice, int32_t right_to_left,
                               int32_t selector_kind, sv4_t first, sv4_t second) {
    int64_t left;
    int64_t right;
    size_t count = llg_stream_unpacked_values(
        source, dst->element_width, selector_kind, first, second, &left, &right);
    sv4_t unpacked = llg_stream_unpacked_image(source, slice, right_to_left,
                                               dst->element_width, count);
    if (!selector_kind) {
        sv4_t* values = llg_alloc_items(count, sizeof(*values));
        uint32_t cursor = llg_sv4_width(unpacked);
        for (size_t offset = 0; offset < count; ++offset) {
            uint32_t right_bit = cursor - dst->element_width;
            values[offset] = sv4_part_select(
                unpacked, (int64_t)cursor - 1, (int64_t)right_bit);
            cursor = right_bit;
        }
        llg_queue_assign_values(dst, values, count);
        sv4_destroy_array(values, count);
        free(values);
        sv4_destroy(&unpacked);
        return;
    }
    if (left < 0 || right < 0) {
        if (count) llg_container_fatal(
            "queue streaming target selector must be a nonnegative range");
        sv4_destroy(&unpacked);
        return;
    }
    int64_t high = left > right ? left : right;
    if (high == INT64_MAX)
        llg_container_fatal("queue streaming target index overflows size");
    if ((uint64_t)high >= (uint64_t)dst->size)
        llg_queue_resize_default(dst, (size_t)high + 1);
    uint32_t cursor = llg_sv4_width(unpacked);
    for (size_t offset = 0; offset < count; ++offset) {
        uint32_t right_bit = cursor - dst->element_width;
        sv4_t value = sv4_part_select(
            unpacked, (int64_t)cursor - 1, (int64_t)right_bit);
        sv4_t index = sv4_from_i64(llg_stream_index_at(left, right, offset), 64);
        llg_queue_set(dst, index, value);
        sv4_destroy(&index);
        sv4_destroy(&value);
        cursor = right_bit;
    }
    sv4_destroy(&unpacked);
}

void llg_queue_unstream_assign(llg_queue_t* dst, sv4_t source,
                                  uint32_t slice, int32_t right_to_left,
                                  int32_t selector_kind, sv4_t first, sv4_t second) {
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents = dst->contents_dependency;
    sv4_t* shape = dst->shape_dependency;
    sv4_t changes = SV4_EMPTY;
    dst->notify = llg_stream_collect_change;
    dst->contents_dependency = &changes;
    dst->shape_dependency = NULL;
    llg_queue_unstream_assign_impl(dst, source, slice, right_to_left,
                                     selector_kind, first, second);
    dst->notify = notify;
    dst->contents_dependency = contents;
    dst->shape_dependency = shape;
    llg_notify(notify, contents, shape, changes.width);
}

static int32_t llg_queue_source_range(const llg_queue_source_t* source,
                                  size_t* first, size_t* count) {
    const llg_queue_t* queue = source->queue;
    if (!queue || !first || !count)
        llg_container_fatal("malformed queue assignment source");
    llg_queue_slice_range(source, queue->size, first, count);
    return 1;
}

void llg_queue_assign_sources(llg_queue_t* dst,
                              const llg_queue_source_t* sources,
                              size_t source_count) {
    if (!dst || (!sources && source_count))
        llg_container_fatal("malformed queue assignment");
    size_t total = 0;
    for (size_t source_index = 0; source_index < source_count; ++source_index) {
        const llg_queue_source_t* source = &sources[source_index];
        size_t first;
        size_t count;
        llg_queue_source_range(source, &first, &count);
        if (count > SIZE_MAX - total)
            llg_container_fatal("queue assignment source size overflow");
        total += count;
    }
    size_t retained = total < dst->limit ? total : dst->limit;
    sv4_t* data = llg_alloc_items(retained, sizeof(*data));
    size_t copied = 0;
    for (size_t source_index = 0; source_index < source_count && copied < retained;
         ++source_index) {
        const llg_queue_source_t* source = &sources[source_index];
        size_t first;
        size_t count;
        llg_queue_source_range(source, &first, &count);
        if (count > retained - copied) count = retained - copied;
        for (size_t source_offset = 0; source_offset < count; ++source_offset)
            data[copied++] = llg_element_assign(
                source->queue->data[first + source_offset], dst->element_width,
                dst->element_signed, dst->element_two_state);
    }
    int32_t shape_changed = dst->size != retained;
    int32_t contents_changed = shape_changed;
    if (!contents_changed) {
        for (size_t i = 0; i < retained; ++i) {
            if (!sv4_same(dst->data[i], data[i])) {
                contents_changed = 1;
                break;
            }
        }
    }
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents_dependency = dst->contents_dependency;
    sv4_t* shape_dependency = dst->shape_dependency;
    llg_queue_disconnect(dst, 0);
    sv4_destroy_array(dst->data, dst->size);
    llg_queue_free_blocks(dst);
    dst->data = data;
    dst->element_ids = llg_alloc_items(retained, sizeof(*dst->element_ids));
    dst->size = retained;
    dst->capacity = retained;
    llg_queue_reset_element_ids(dst);
    if (retained != total)
        llg_container_warning("bounded queue assignment discarded tail elements");
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

size_t llg_queue_size(const llg_queue_t* queue) { return queue->size; }

sv4_t llg_queue_get(const llg_queue_t* queue, sv4_t index) {
    size_t native;
    if (!llg_index(index, queue->size, 0, &native))
        return llg_element_default(queue->element_width, queue->element_signed,
                                   queue->element_two_state);
    return sv4_clone(&queue->data[native]);
}

void llg_queue_push_back(llg_queue_t* queue, sv4_t value) {
    if (queue->size == queue->limit) {
        llg_container_warning("bounded queue push_back discarded new element");
        return;
    }
    if (queue->size == SIZE_MAX) llg_container_fatal("queue size overflow");
    llg_queue_reserve(queue, queue->size + 1);
    queue->data[queue->size] = llg_element_assign(
        value, queue->element_width, queue->element_signed,
        queue->element_two_state);
    queue->element_ids[queue->size] = llg_queue_new_element_id(queue);
    ++queue->size;
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
}

void llg_queue_push_front(llg_queue_t* queue, sv4_t value) {
    if (queue->limit == 0) {
        llg_container_warning("bounded queue push_front discarded new element");
        return;
    }
    sv4_t assigned = llg_element_assign(value, queue->element_width,
                                        queue->element_signed,
                                        queue->element_two_state);
    int32_t shape_changed = queue->size < queue->limit;
    int32_t contents_changed = shape_changed;
    if (!shape_changed) {
        for (size_t i = 0; i < queue->size; ++i) {
            sv4_t expected = i == 0 ? assigned : queue->data[i - 1];
            if (!sv4_same(queue->data[i], expected)) {
                contents_changed = 1;
                break;
            }
        }
    }
    if (queue->size < queue->limit) {
        if (queue->size == SIZE_MAX) llg_container_fatal("queue size overflow");
        llg_queue_reserve(queue, queue->size + 1);
        ++queue->size;
    } else {
        llg_queue_disconnect(queue, queue->element_ids[queue->size - 1]);
        sv4_destroy(&queue->data[queue->size - 1]);
        llg_container_warning("bounded queue push_front discarded tail element");
    }
    if (queue->size > 1) {
        for (size_t i = queue->size - 1; i > 0; --i)
            sv4_move(&queue->data[i], &queue->data[i - 1]);
        memmove(queue->element_ids + 1, queue->element_ids,
                (queue->size - 1) * sizeof(*queue->element_ids));
    }
    sv4_move(&queue->data[0], &assigned);
    queue->element_ids[0] = llg_queue_new_element_id(queue);
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

int32_t llg_queue_set(llg_queue_t* queue, sv4_t index, sv4_t value) {
    size_t native;
    if (!llg_index(index, queue->size, 1, &native)) {
        llg_container_warning("invalid queue write index");
        return 0;
    }
    if (native == queue->size) {
        size_t before = queue->size;
        llg_queue_push_back(queue, value);
        return queue->size != before;
    }
    sv4_t assigned = llg_element_assign(
        value, queue->element_width, queue->element_signed,
        queue->element_two_state);
    if (sv4_same(queue->data[native], assigned)) {
        sv4_destroy(&assigned);
        return 1;
    }
    sv4_move(&queue->data[native], &assigned);
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, LLG_CONTAINER_CHANGED_CONTENTS);
    return 1;
}

int32_t llg_queue_insert(llg_queue_t* queue, sv4_t index, sv4_t value) {
    size_t native;
    if (!llg_index(index, queue->size, 1, &native)) {
        llg_invalid_queue_index("queue insert", "invalid queue insert index", index, queue->size, 1);
        return 0;
    }
    if (queue->limit == 0 ||
        (queue->size == queue->limit && native == queue->size)) {
        llg_container_warning("bounded queue insert discarded new element");
        return 0;
    }
    sv4_t assigned = llg_element_assign(value, queue->element_width,
                                        queue->element_signed,
                                        queue->element_two_state);
    int32_t shape_changed = queue->size < queue->limit;
    int32_t contents_changed = shape_changed;
    if (!shape_changed) {
        for (size_t i = 0; i < queue->size; ++i) {
            sv4_t expected = i == native
                                  ? assigned
                                  : queue->data[i < native ? i : i - 1];
            if (!sv4_same(queue->data[i], expected)) {
                contents_changed = 1;
                break;
            }
        }
    }
    if (queue->size < queue->limit) {
        if (queue->size == SIZE_MAX) llg_container_fatal("queue size overflow");
        llg_queue_reserve(queue, queue->size + 1);
        ++queue->size;
    } else {
        llg_queue_disconnect(queue, queue->element_ids[queue->size - 1]);
        sv4_destroy(&queue->data[queue->size - 1]);
        llg_container_warning("bounded queue insert discarded tail element");
    }
    if (native + 1 < queue->size) {
        for (size_t i = queue->size - 1; i > native; --i)
            sv4_move(&queue->data[i], &queue->data[i - 1]);
        memmove(queue->element_ids + native + 1,
                queue->element_ids + native,
                (queue->size - native - 1) * sizeof(*queue->element_ids));
    }
    sv4_move(&queue->data[native], &assigned);
    queue->element_ids[native] = llg_queue_new_element_id(queue);
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
    return 1;
}

int32_t llg_queue_delete_index(llg_queue_t* queue, sv4_t index) {
    size_t native;
    if (!llg_index(index, queue->size, 0, &native)) {
        llg_invalid_queue_index("queue delete", NULL, index, queue->size, 0);
        return 0;
    }
    llg_queue_disconnect(queue, queue->element_ids[native]);
    sv4_destroy(&queue->data[native]);
    if (native + 1 < queue->size) {
        for (size_t i = native; i + 1 < queue->size; ++i)
            sv4_move(&queue->data[i], &queue->data[i + 1]);
        memmove(queue->element_ids + native,
                queue->element_ids + native + 1,
                (queue->size - native - 1) * sizeof(*queue->element_ids));
    }
    --queue->size;
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
    return 1;
}

void llg_queue_pop_front_into(llg_queue_t* queue, sv4_t* out) {
    /* Publish ownership before notifying. Generated callers provide a
     * registered destination, so callback termination cannot strand it. */
    if (!out) llg_container_fatal("queue pop requires output storage");
    sv4_replace(out, llg_queue_front(queue));
    if (queue->size) {
        llg_queue_disconnect(queue, queue->element_ids[0]);
        sv4_destroy(&queue->data[0]);
        // Its slot joins the gap before the elements (llg_queue_reserve).
        if (queue->size > 1) {
            ++queue->data;
            ++queue->element_ids;
            ++queue->head;
        }
        --queue->size;
        llg_notify(queue->notify, queue->contents_dependency,
                   queue->shape_dependency,
                   LLG_CONTAINER_CHANGED_CONTENTS |
                       LLG_CONTAINER_CHANGED_SHAPE);
    }

}

sv4_t llg_queue_pop_front(llg_queue_t* queue) {
    sv4_t result = SV4_EMPTY;
    llg_queue_pop_front_into(queue, &result);
    return result;
}

void llg_queue_pop_back_into(llg_queue_t* queue, sv4_t* out) {
    /* Publish ownership before notifying. Generated callers provide a
     * registered destination, so callback termination cannot strand it. */
    if (!out) llg_container_fatal("queue pop requires output storage");
    sv4_replace(out, llg_queue_back(queue));
    if (queue->size) {
        llg_queue_disconnect(queue, queue->element_ids[queue->size - 1]);
        sv4_destroy(&queue->data[queue->size - 1]);
        --queue->size;
        llg_notify(queue->notify, queue->contents_dependency,
                   queue->shape_dependency,
                   LLG_CONTAINER_CHANGED_CONTENTS |
                       LLG_CONTAINER_CHANGED_SHAPE);
    }

}

sv4_t llg_queue_pop_back(llg_queue_t* queue) {
    sv4_t result = SV4_EMPTY;
    llg_queue_pop_back_into(queue, &result);
    return result;
}

sv4_t llg_queue_front(const llg_queue_t* queue) {
    if (!queue->size)
        return llg_element_default(queue->element_width, queue->element_signed,
                                   queue->element_two_state);
    return sv4_clone(&queue->data[0]);
}

sv4_t llg_queue_back(const llg_queue_t* queue) {
    if (!queue->size)
        return llg_element_default(queue->element_width, queue->element_signed,
                                   queue->element_two_state);
    return sv4_clone(&queue->data[queue->size - 1]);
}

sv4_t llg_queue_reduce(const llg_queue_t* queue, int32_t operation) {
    return llg_reduce_values(queue->data, queue->size, queue->element_width,
                             queue->element_signed, operation);
}

sv4_t llg_queue_reduce_with(const llg_queue_t* queue, int32_t operation,
                            uint32_t result_width, int8_t result_signed,
                            int32_t result_two_state, llg_container_eval_fn eval,
                            void* context) {
    llg_check_element_type(result_width);
    return llg_reduce_values_with(
        queue->data, queue->size, operation, result_width, result_signed,
        result_two_state, eval, context);
}
