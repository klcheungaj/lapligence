
/* Recursive queue storage ------------------------------------------------ */

static void llg_queue_value_invalidate_refs(llg_queue_value_array_t* queue) {
    if (queue->mutation_epoch == UINT64_MAX)
        llg_container_fatal("queue reference epoch overflow");
    ++queue->mutation_epoch;
}

/* A front pop leaves its slot before the elements (`head`), as in a packed
 * queue (container/queues.c): `data` is the first element of a block of
 * `capacity` slots that begins `head` slots earlier, so a FIFO pops in O(1).
 * The gap's slots are zeroed, like every slot a removal vacates. */
static llg_value_t* llg_queue_value_block(const llg_queue_value_array_t* queue) {
    return queue->head ? queue->data - queue->head : queue->data;
}

static void llg_queue_value_compact(llg_queue_value_array_t* queue) {
    size_t head = queue->head;
    if (!head) return;
    llg_value_t* block = llg_queue_value_block(queue);
    if (queue->size) memmove(block, queue->data, queue->size * sizeof(*block));
    // The moved elements' old slots and the gap: ownership moved on.
    memset(block + queue->size, 0, head * sizeof(*block));
    queue->data = block;
    queue->head = 0;
}

// Free the block; the caller installs new storage or clears the queue.
static void llg_queue_value_free_block(llg_queue_value_array_t* queue) {
    free(llg_queue_value_block(queue));
    queue->head = 0;
}

static void llg_queue_value_reserve(llg_queue_value_array_t* queue,
                                    size_t needed) {
    if (needed <= queue->capacity - queue->head) return;
    size_t gap = queue->head;
    llg_queue_value_compact(queue);
    if (llg_queue_gap_keeps_block(needed, queue->capacity, gap, queue->size, queue->limit))
        return;
    size_t capacity = llg_queue_grown_capacity(queue->capacity, needed, queue->limit);
    if (capacity <= queue->capacity) return;
    queue->data = llg_realloc_items(queue->data, capacity, sizeof(*queue->data));
    queue->capacity = capacity;
}

static void llg_queue_value_commit(llg_queue_value_array_t* queue,
                                   llg_value_t* data, size_t size) {
    int32_t shape_changed = queue->size != size;
    int32_t contents_changed = shape_changed;
    if (!contents_changed) {
        for (size_t i = 0; i < size; ++i) {
            if (!llg_value_equal(&queue->data[i], &data[i])) {
                contents_changed = 1;
                break;
            }
        }
    }
    llg_container_notify_fn notify = queue->notify;
    sv4_t* contents_dependency = queue->contents_dependency;
    sv4_t* shape_dependency = queue->shape_dependency;
    llg_native_refs_outdate_all(&queue->references);
    for (size_t i = 0; i < queue->size; ++i)
        llg_value_drop(&queue->data[i]);
    llg_queue_value_free_block(queue);
    queue->data = data;
    queue->size = size;
    queue->capacity = size;
    llg_queue_value_invalidate_refs(queue);
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

static llg_value_t* llg_queue_value_at(const llg_queue_value_array_t* queue,
                                       sv4_t index) {
    size_t native;
    if (!queue || !llg_index(index, queue->size, 0, &native)) return NULL;
    return &queue->data[native];
}

static llg_value_t* llg_queue_value_nested_at(
    const llg_queue_value_array_t* queue, const sv4_t* indices, size_t count) {
    if (!indices || count == 0) return NULL;
    llg_value_t* value = llg_queue_value_at(queue, indices[0]);
    for (size_t i = 1; value && i < count; ++i)
        value = llg_nested_seq_value_at(value, indices[i]);
    return value;
}

static int32_t llg_queue_value_set_source(llg_queue_value_array_t* queue,
                                      sv4_t index,
                                      const llg_value_t* source, int32_t* change);

/* The element a whole write through `count` indices stores into: a queue,
 * this one or one nested below it (llg_nested_seq_write_at), takes a write
 * at its size as an append (SV 7.10.1). */
static llg_value_t* llg_queue_value_nested_target(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    int32_t* change) {
    if (!indices || count == 0) return NULL;
    /* At the queue's own size: a new element with its initial value. Every
     * level below takes its size the same way, so the write creates the
     * levels it passes through. */
    size_t native;
    if (llg_index(indices[0], queue->size, 1, &native) &&
        native == queue->size) {
        llg_value_t initial = {0};
        if (!llg_value_try_default_mode(&initial, queue->element, 1))
            llg_msg_abort_allocation("container", 0, 0);
        int32_t appended =
            llg_queue_value_set_source(queue, indices[0], &initial, change);
        llg_value_drop(&initial);
        if (!appended) return NULL;
    }
    llg_value_t* value = llg_queue_value_at(queue, indices[0]);
    for (size_t i = 1; value && i < count; ++i)
        value = llg_nested_seq_write_at(value, indices[i], change);
    return value;
}

/* The slot holding the packed sequence that the last of `count` indices
 * selects in for a write (llg_queue_value_nested_target), or NULL. */
static llg_value_t* llg_queue_value_write_owner(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    int32_t* change) {
    if (!indices || count < 2) return NULL;
    llg_value_t* owner =
        llg_queue_value_nested_target(queue, indices, count - 1, change);
    return llg_nested_seq_holds_packed(owner) ? owner : NULL;
}

/* The slot holding the packed sequence that the last of `count` indices
 * selects in, or NULL when the path ends elsewhere. */
static llg_value_t* llg_queue_value_packed_owner(
    const llg_queue_value_array_t* queue, const sv4_t* indices, size_t count) {
    if (!indices || count < 2) return NULL;
    llg_value_t* owner = llg_queue_value_nested_at(queue, indices, count - 1);
    return llg_nested_seq_holds_packed(owner) ? owner : NULL;
}

static llg_value_t llg_value_from_packed(const llg_value_desc_t* desc,
                                         sv4_t value) {
    if (desc->kind != LLG_VALUE_PACKED)
        llg_container_fatal("packed value used with a non-packed queue element");
    llg_value_t result = {0};
    result.desc = desc;
    result.value.packed = llg_element_assign(value, desc->packed_width,
                                            desc->packed_signed,
                                            desc->packed_two_state);
    return result;
}

static llg_value_t llg_value_from_real(const llg_value_desc_t* desc,
                                       double value) {
    llg_value_t result = {0};
    llg_value_default(&result, desc);
    if (desc->kind != LLG_VALUE_REAL)
        llg_container_fatal("real value used with an incompatible queue element");
    result.value.real = llg_value_real_convert(desc, value);
    return result;
}

static llg_value_t llg_value_from_string(const llg_value_desc_t* desc,
                                         llg_string_t value) {
    llg_value_t result = {0};
    llg_value_default(&result, desc);
    if (desc->kind != LLG_VALUE_STRING) {
        llg_string_destroy(&value);
        llg_container_fatal("string value used with an incompatible queue element");
    }
    result.value.string = value;
    return result;
}

static llg_value_t llg_value_from_chandle(const llg_value_desc_t* desc,
                                          void* value) {
    llg_value_t result = {0};
    llg_value_default(&result, desc);
    if (!llg_value_is_handle_kind(desc))
        llg_container_fatal("handle value used with an incompatible queue element");
    llg_value_store_handle(&result, value);
    return result;
}

static llg_value_t llg_value_from_container(
    const llg_value_desc_t* desc, const llg_dyn_value_array_t* source) {
    llg_value_t result = {0};
    llg_value_default(&result, desc);
    if (desc->kind != LLG_VALUE_CONTAINER || !source ||
        !llg_value_desc_compatible(desc->element, source->element))
        llg_container_fatal("container value used with an incompatible element");
    llg_value_t* scratch;
    result.value.container =
        llg_nested_seq_from_view(desc, llg_seq_view_of_dyn_value(source, &scratch));
    free(scratch);
    return result;
}

static llg_value_t llg_value_from_packed_container(
    const llg_value_desc_t* desc, const llg_dyn_array_t* source) {
    llg_value_t result = {0};
    llg_value_default(&result, desc);
    if (desc->kind != LLG_VALUE_CONTAINER || !source || !desc->element ||
        (desc->element->kind != LLG_VALUE_PACKED &&
         desc->element->kind != LLG_VALUE_REAL))
        llg_container_fatal("packed container used with an incompatible element");
    sv4_t* scratch;
    result.value.container =
        llg_nested_seq_from_view(desc, llg_seq_view_of_dyn(source, &scratch));
    free(scratch);
    return result;
}



void llg_queue_value_init(llg_queue_value_array_t* queue,
                          const llg_value_desc_t* element,
                          uint64_t maximum_elements) {
    if (!element) llg_container_fatal("missing recursive queue value descriptor");
    memset(queue, 0, sizeof(*queue));
    queue->element = element;
    queue->limit = maximum_elements == UINT64_MAX
        ? SIZE_MAX
        : llg_checked_count(maximum_elements, 1);
}

void llg_queue_value_destroy(llg_queue_value_array_t* queue) {
    llg_native_refs_outdate_all(&queue->references);
    for (size_t i = 0; i < queue->size; ++i)
        llg_value_drop(&queue->data[i]);
    llg_queue_value_free_block(queue);
    memset(queue, 0, sizeof(*queue));
}

void llg_queue_value_delete(llg_queue_value_array_t* queue) {
    int32_t changed = queue->size != 0;
    llg_native_refs_outdate_all(&queue->references);
    for (size_t i = 0; i < queue->size; ++i)
        llg_value_drop(&queue->data[i]);
    llg_queue_value_free_block(queue);
    queue->data = NULL;
    queue->size = 0;
    queue->capacity = 0;
    if (changed) llg_queue_value_invalidate_refs(queue);
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS |
                            LLG_CONTAINER_CHANGED_SHAPE
                       : 0);
}

void llg_queue_value_copy(llg_queue_value_array_t* dst,
                          const llg_queue_value_array_t* src) {
    if (dst == src) return;
    if (!src || !llg_value_desc_compatible(dst->element, src->element))
        llg_container_fatal("incompatible recursive queue element types");
    size_t count = src->size < dst->limit ? src->size : dst->limit;
    llg_value_t* data = llg_alloc_items(count, sizeof(*data));
    if (count) memset(data, 0, count * sizeof(*data));
    for (size_t i = 0; i < count; ++i)
        llg_value_copy(&data[i], dst->element, &src->data[i]);
    llg_queue_value_commit(dst, data, count);
    if (count != src->size)
        llg_container_warning("bounded queue assignment discarded tail elements");
}

void llg_queue_value_merge(llg_queue_value_array_t* dst,
                           const llg_queue_value_array_t* a,
                           const llg_queue_value_array_t* b) {
    if (!llg_value_desc_compatible(dst->element, a->element) ||
        !llg_value_desc_compatible(dst->element, b->element))
        llg_container_fatal("incompatible recursive queue element types");
    size_t size = a->size > b->size ? a->size : b->size;
    size_t count = size < dst->limit ? size : dst->limit;
    llg_value_t* data = llg_alloc_items(count, sizeof(*data));
    if (count) memset(data, 0, count * sizeof(*data));
    for (size_t i = 0; i < count; ++i) {
        if (i < a->size && i < b->size)
            llg_value_merge(&data[i], dst->element, &a->data[i], &b->data[i]);
        else
            llg_value_merge_present(&data[i], dst->element,
                                    i < a->size ? &a->data[i] : &b->data[i]);
    }
    llg_queue_value_commit(dst, data, count);
    if (count != size)
        llg_container_warning("bounded queue assignment discarded tail elements");
}

void llg_queue_value_assign_reals(llg_queue_value_array_t* dst,
                                  const double* values, size_t count) {
    size_t retained = count < dst->limit ? count : dst->limit;
    llg_value_t* data = llg_alloc_items(retained, sizeof(*data));
    if (retained) memset(data, 0, retained * sizeof(*data));
    for (size_t i = 0; i < retained; ++i)
        data[i] = llg_value_from_real(dst->element, values[i]);
    llg_queue_value_commit(dst, data, retained);
    if (retained != count)
        llg_container_warning("bounded queue assignment discarded tail elements");
}

void llg_queue_value_assign_strings(llg_queue_value_array_t* dst,
                                    llg_string_t* values, size_t count) {
    size_t retained = count < dst->limit ? count : dst->limit;
    llg_value_t* data = llg_alloc_items(retained, sizeof(*data));
    if (retained) memset(data, 0, retained * sizeof(*data));
    for (size_t i = 0; i < retained; ++i) {
        data[i] = llg_value_from_string(dst->element, values[i]);
        values[i] = (llg_string_t){0};
    }
    for (size_t i = retained; i < count; ++i)
        llg_string_destroy(&values[i]);
    llg_queue_value_commit(dst, data, retained);
    if (retained != count)
        llg_container_warning("bounded queue assignment discarded tail elements");
}

void llg_queue_value_assign_chandles(llg_queue_value_array_t* dst,
                                     void* const* values, size_t count) {
    size_t retained = count < dst->limit ? count : dst->limit;
    llg_value_t* data = llg_alloc_items(retained, sizeof(*data));
    if (retained) memset(data, 0, retained * sizeof(*data));
    for (size_t i = 0; i < retained; ++i)
        data[i] = llg_value_from_chandle(dst->element, values[i]);
    llg_queue_value_commit(dst, data, retained);
    if (retained != count)
        llg_container_warning("bounded queue assignment discarded tail elements");
}

static int32_t llg_queue_value_source_range(const llg_queue_source_t* source,
                                        const llg_queue_value_array_t** queue,
                                        size_t* first, size_t* count) {
    *queue = source->value_queue;
    if (!*queue || !first || !count)
        llg_container_fatal("malformed recursive queue assignment source");
    llg_queue_slice_range(source, (*queue)->size, first, count);
    return 1;
}

void llg_queue_value_assign_sources(llg_queue_value_array_t* dst,
                                    const llg_queue_source_t* sources,
                                    size_t source_count) {
    if (!dst || (!sources && source_count))
        llg_container_fatal("malformed recursive queue assignment");
    size_t total = 0;
    for (size_t i = 0; i < source_count; ++i) {
        const llg_queue_value_array_t* source;
        size_t first, count;
        if (!sources[i].value_kind) {
            llg_container_fatal("packed source used with recursive queue assignment");
        }
        llg_queue_value_source_range(&sources[i], &source, &first, &count);
        if (!llg_value_desc_compatible(dst->element, source->element))
            llg_container_fatal("incompatible recursive queue assignment source");
        if (count > SIZE_MAX - total)
            llg_container_fatal("queue assignment source size overflow");
        total += count;
    }
    size_t retained = total < dst->limit ? total : dst->limit;
    llg_value_t* data = llg_alloc_items(retained, sizeof(*data));
    if (retained) memset(data, 0, retained * sizeof(*data));
    size_t copied = 0;
    for (size_t i = 0; i < source_count && copied < retained; ++i) {
        const llg_queue_value_array_t* source;
        size_t first, count;
        llg_queue_value_source_range(&sources[i], &source, &first, &count);
        if (count > retained - copied) count = retained - copied;
        for (size_t j = 0; j < count; ++j)
            llg_value_copy(&data[copied++], dst->element,
                           &source->data[first + j]);
    }
    llg_queue_value_commit(dst, data, retained);
    if (retained != total)
        llg_container_warning("bounded queue assignment discarded tail elements");
}

size_t llg_queue_value_size(const llg_queue_value_array_t* queue) {
    return queue->size;
}

static sv4_t llg_queue_value_default_packed(
    const llg_queue_value_array_t* queue) {
    llg_value_t value = {0};
    llg_value_default(&value, queue->element);
    sv4_t result = value.desc->kind == LLG_VALUE_PACKED
        ? sv4_clone(&value.value.packed)
        : sv4_from_u64(0, 1, 0);
    llg_value_drop(&value);
    return result;
}

sv4_t llg_queue_value_get(const llg_queue_value_array_t* queue, sv4_t index) {
    llg_value_t* value = llg_queue_value_at(queue, index);
    return value && value->desc->kind == LLG_VALUE_PACKED
        ? sv4_clone(&value->value.packed)
        : llg_queue_value_default_packed(queue);
}

double llg_queue_value_get_real(const llg_queue_value_array_t* queue,
                                sv4_t index) {
    llg_value_t* value = llg_queue_value_at(queue, index);
    return value && value->desc->kind == LLG_VALUE_REAL ? value->value.real : 0.0;
}

llg_string_t llg_queue_value_get_string(const llg_queue_value_array_t* queue,
                                        sv4_t index) {
    llg_value_t* value = llg_queue_value_at(queue, index);
    return value && value->desc->kind == LLG_VALUE_STRING
        ? llg_string_clone(&value->value.string)
        : (llg_string_t){0};
}

void* llg_queue_value_get_chandle(const llg_queue_value_array_t* queue,
                                  sv4_t index) {
    llg_value_t* value = llg_queue_value_at(queue, index);
    return value && llg_value_is_handle_kind(value->desc)
        ? value->value.handle
        : NULL;
}

static int32_t llg_queue_value_changed(llg_value_t* target,
                                   const llg_value_t* source) {
    if (llg_value_equal(target, source)) return 1;
    return 0;
}

static int32_t llg_queue_value_set_source(llg_queue_value_array_t* queue,
                                      sv4_t index,
                                      const llg_value_t* source, int32_t* change) {
    size_t native;
    if (!llg_index(index, queue->size, 1, &native)) return 0;
    if (native == queue->size) {
        if (queue->size == queue->limit) {
            llg_container_warning("bounded queue write discarded new element");
            return 0;
        }
        if (queue->size == SIZE_MAX) llg_container_fatal("queue size overflow");
        llg_queue_value_reserve(queue, queue->size + 1);
        memset(&queue->data[queue->size], 0, sizeof(*queue->data));
        llg_value_copy(&queue->data[queue->size], queue->element, source);
        ++queue->size;
        llg_queue_value_invalidate_refs(queue);
        *change |= LLG_CONTAINER_CHANGED_CONTENTS |
                       LLG_CONTAINER_CHANGED_SHAPE;
        return 1;
    }
    if (!llg_queue_value_changed(&queue->data[native], source)) {
        llg_value_copy(&queue->data[native], queue->element, source);
        *change |= LLG_CONTAINER_CHANGED_CONTENTS;
    }
    return 1;
}

int32_t llg_queue_value_set(llg_queue_value_array_t* queue, sv4_t index,
                        sv4_t value) {
    int32_t change = 0;
    if (queue->element->kind != LLG_VALUE_PACKED)
        return 0;
    llg_value_t source = llg_value_from_packed(queue->element, value);
    int32_t result = llg_queue_value_set_source(queue, index, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return result;
}

int32_t llg_queue_value_set_real(llg_queue_value_array_t* queue, sv4_t index,
                             double value) {
    int32_t change = 0;
    llg_value_t source = llg_value_from_real(queue->element, value);
    int32_t result = llg_queue_value_set_source(queue, index, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return result;
}

int32_t llg_queue_value_set_string(llg_queue_value_array_t* queue, sv4_t index,
                               llg_string_t value) {
    int32_t change = 0;
    llg_value_t source = llg_value_from_string(queue->element, value);
    int32_t result = llg_queue_value_set_source(queue, index, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return result;
}

int32_t llg_queue_value_set_chandle(llg_queue_value_array_t* queue, sv4_t index,
                                void* value) {
    int32_t change = 0;
    llg_value_t source = llg_value_from_chandle(queue->element, value);
    int32_t result = llg_queue_value_set_source(queue, index, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return result;
}

sv4_t llg_queue_value_get_nested(const llg_queue_value_array_t* queue,
                                 const sv4_t* indices, size_t count) {
    llg_value_t* owner = llg_queue_value_packed_owner(queue, indices, count);
    if (owner) return llg_nested_seq_get_packed(owner, indices[count - 1]);
    llg_value_t* value = llg_queue_value_nested_at(queue, indices, count);
    return value && value->desc->kind == LLG_VALUE_PACKED
        ? sv4_clone(&value->value.packed)
        : llg_value_nested_packed_default(queue->element, count);
}

double llg_queue_value_get_nested_real(const llg_queue_value_array_t* queue,
                                       const sv4_t* indices, size_t count) {
    llg_value_t* value = llg_queue_value_nested_at(queue, indices, count);
    return value && value->desc->kind == LLG_VALUE_REAL ? value->value.real : 0.0;
}

llg_string_t llg_queue_value_get_nested_string(
    const llg_queue_value_array_t* queue, const sv4_t* indices, size_t count) {
    llg_value_t* value = llg_queue_value_nested_at(queue, indices, count);
    return value && value->desc->kind == LLG_VALUE_STRING
        ? llg_string_clone(&value->value.string)
        : (llg_string_t){0};
}

void* llg_queue_value_get_nested_chandle(
    const llg_queue_value_array_t* queue, const sv4_t* indices, size_t count) {
    llg_value_t* value = llg_queue_value_nested_at(queue, indices, count);
    return value && llg_value_is_handle_kind(value->desc)
        ? value->value.handle
        : NULL;
}

static int32_t llg_queue_value_set_nested_source(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    const llg_value_t* source, int32_t* change) {
    llg_value_t* target =
        llg_queue_value_nested_target(queue, indices, count, change);
    if (!target || !source || !llg_value_desc_compatible(target->desc,
                                                         source->desc))
        return 0;
    if (llg_value_equal(target, source)) return 1;
    llg_value_copy(target, target->desc, source);
    *change |= LLG_CONTAINER_CHANGED_CONTENTS;
    return 1;
}

int32_t llg_queue_value_set_nested(llg_queue_value_array_t* queue,
                               const sv4_t* indices, size_t count, sv4_t value) {
    int32_t change = 0;
    llg_value_t* owner = llg_queue_value_write_owner(queue, indices, count, &change);
    if (owner) {
        int32_t result = llg_nested_seq_set_packed(owner, indices[count - 1],
                                               value, &change);
        llg_notify(queue->notify, queue->contents_dependency,
                   queue->shape_dependency, change);
        return result;
    }
    llg_value_t* target = llg_queue_value_nested_at(queue, indices, count);
    if (!target || target->desc->kind != LLG_VALUE_PACKED) {
        llg_notify(queue->notify, queue->contents_dependency,
                   queue->shape_dependency, change);
        return 0;
    }
    llg_value_t source = llg_value_from_packed(target->desc, value);
    int32_t result = llg_queue_value_set_nested_source(queue, indices, count, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return result;
}

int32_t llg_queue_value_set_nested_real(llg_queue_value_array_t* queue,
                                    const sv4_t* indices, size_t count,
                                    double value) {
    int32_t change = 0;
    const llg_value_desc_t* desc = llg_value_element_desc(queue->element, count);
    if (!desc || desc->kind != LLG_VALUE_REAL) return 0;
    llg_value_t source = llg_value_from_real(desc, value);
    int32_t result = llg_queue_value_set_nested_source(queue, indices, count, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return result;
}

int32_t llg_queue_value_set_nested_string(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    llg_string_t value) {
    int32_t change = 0;
    const llg_value_desc_t* desc = llg_value_element_desc(queue->element, count);
    if (!desc || desc->kind != LLG_VALUE_STRING) {
        llg_string_destroy(&value);
        return 0;
    }
    llg_value_t source = llg_value_from_string(desc, value);
    int32_t result = llg_queue_value_set_nested_source(queue, indices, count, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return result;
}

int32_t llg_queue_value_set_nested_chandle(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    void* value) {
    int32_t change = 0;
    const llg_value_desc_t* desc = llg_value_element_desc(queue->element, count);
    if (!desc || !llg_value_is_handle_kind(desc)) return 0;
    llg_value_t source = llg_value_from_chandle(desc, value);
    int32_t result = llg_queue_value_set_nested_source(queue, indices, count, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return result;
}

int32_t llg_queue_value_set_nested_container(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    const llg_dyn_value_array_t* source) {
    int32_t change = 0;
    const llg_value_desc_t* desc = llg_value_element_desc(queue->element, count);
    if (!desc || desc->kind != LLG_VALUE_CONTAINER || !source ||
        !llg_value_desc_compatible(desc->element, source->element))
        return 0;
    llg_value_t* target =
        llg_queue_value_nested_target(queue, indices, count, &change);
    llg_value_t* scratch = NULL;
    if (target && llg_nested_seq_store(target, llg_seq_view_of_dyn_value(source, &scratch)))
        change |= LLG_CONTAINER_CHANGED_CONTENTS;
    free(scratch);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return target != NULL;
}

int32_t llg_queue_value_set_nested_container_from_packed(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    const llg_dyn_array_t* source) {
    int32_t change = 0;
    const llg_value_desc_t* desc = llg_value_element_desc(queue->element, count);
    if (!desc || desc->kind != LLG_VALUE_CONTAINER || !source ||
        !desc->element ||
        (desc->element->kind != LLG_VALUE_PACKED &&
         desc->element->kind != LLG_VALUE_REAL))
        return 0;
    llg_value_t* target =
        llg_queue_value_nested_target(queue, indices, count, &change);
    sv4_t* scratch = NULL;
    if (target && llg_nested_seq_store(target, llg_seq_view_of_dyn(source, &scratch)))
        change |= LLG_CONTAINER_CHANGED_CONTENTS;
    free(scratch);
    /* No temporary owner may remain live across the callback. */
    llg_notify(queue->notify, queue->contents_dependency,
               queue->shape_dependency, change);
    return target != NULL;
}
