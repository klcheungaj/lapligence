
static void llg_dyn_new_count(llg_dyn_array_t* dst, size_t size,
                              const llg_dyn_array_t* initializer) {
    sv4_t* data = llg_alloc_items(size, sizeof(*data));
    size_t copied = initializer && initializer->size < size
                        ? initializer->size
                        : size;
    if (!initializer) copied = 0;
    for (size_t i = 0; i < copied; ++i)
        data[i] = llg_element_assign(*llg_dyn_cell_read(initializer, i), dst->element_width,
                                     dst->element_signed,
                                     dst->element_two_state);
    sv4_t initial = llg_element_default(dst->element_width,
                                        dst->element_signed,
                                        dst->element_two_state);
    for (size_t i = copied; i < size; ++i) data[i] = sv4_clone(&initial);
    sv4_destroy(&initial);
    int32_t shape_changed = dst->size != size;
    int32_t contents_changed = shape_changed;
    if (!contents_changed) {
        for (size_t i = 0; i < size; ++i) {
            if (!sv4_same(*llg_dyn_cell_read(dst, i), data[i])) {
                contents_changed = 1;
                break;
            }
        }
    }
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents_dependency = dst->contents_dependency;
    sv4_t* shape_dependency = dst->shape_dependency;
    llg_dyn_outdate_references(dst);
    if (dst->data) sv4_destroy_array(dst->data, dst->size);
    free(dst->data);
    llg_dyn_cells_release(dst);
    dst->data = data;
    dst->size = size;
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

void llg_dyn_new(llg_dyn_array_t* dst, sv4_t requested_size,
                 const llg_dyn_array_t* initializer) {
    size_t size = llg_checked_count(llg_dynamic_size(requested_size), sizeof(sv4_t));
    llg_dyn_new_count(dst, size, initializer);
}

void llg_dyn_fixed(llg_dyn_array_t* dst, uint64_t count) {
    size_t size = llg_checked_count(count, sizeof(sv4_t));
    if (count <= LLG_VALUE_DENSE_CELLS) {
        llg_dyn_new_count(dst, size, NULL);
        return;
    }
    if (dst->size || dst->references) llg_container_fatal("fixed array storage started twice");
    llg_dyn_cells_start(dst, size);
    llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
}

sv4_t llg_dyn_stream(const llg_dyn_array_t* array, uint32_t slice,
                     int32_t right_to_left, int32_t selector_kind, sv4_t first,
                     sv4_t second) {
    int64_t left;
    int64_t right;
    size_t count;
    llg_stream_bounds(selector_kind, first, second, array->size, &left, &right,
                      &count);
    if (!count) {
        sv4_t empty;
        memset(&empty, 0, sizeof(empty));
        return empty;
    }
    if (count > (size_t)((LLG_SUPPORTED_WIDTH_LIMIT - 1u) / array->element_width))
        llg_container_fatal("streaming value reaches supported width limit");
    sv4_t* values = llg_alloc_items(count, sizeof(*values));
    for (size_t offset = 0; offset < count; ++offset) {
        int64_t index = llg_stream_index_at(left, right, offset);
        sv4_t packed_index = sv4_from_i64(index, 64);
        values[offset] = llg_dyn_get(array, packed_index);
        sv4_destroy(&packed_index);
    }
    sv4_t result = llg_pack_stream_values(values, count, array->element_width,
                                          slice, right_to_left);
    sv4_destroy_array(values, count);
    free(values);
    return result;
}

static size_t llg_stream_unpacked_values(sv4_t source, uint32_t element_width,
                                         int32_t selector_kind, sv4_t first,
                                         sv4_t second, int64_t* left,
                                         int64_t* right) {
    if (element_width == 0)
        llg_container_fatal("streaming destination has an empty element type");
    size_t count;
    llg_stream_bounds(selector_kind, first, second, 0, left, right, &count);
    if (!selector_kind) {
        // The whole unpacked stream fills the target: a last partial element
        // is zero-filled on the right (SV 11.4.14.4 "resized to accept all
        // the available data").
        count = llg_sv4_width(source) / element_width
                + (llg_sv4_width(source) % element_width != 0);
        *left = 0;
        *right = count ? (int64_t)(count - 1) : -1;
    } else if (count > 0
               && (count > (size_t)((LLG_SUPPORTED_WIDTH_LIMIT - 1u) / element_width)
                   || (uint64_t)count * element_width != llg_sv4_width(source))) {
        llg_container_fatal(
            "streaming selector width does not match source width");
    }
    if (count > (size_t)((LLG_SUPPORTED_WIDTH_LIMIT - 1u) / element_width))
        llg_container_fatal("streaming destination reaches supported width limit");
    return count;
}

/* Reorder an unpack source as the stream operator does (SV 11.4.14.3) and
 * zero-fill it on the right to `count` whole elements. Borrows `source`. */
static sv4_t llg_stream_unpacked_image(sv4_t source, uint32_t slice,
                                       int32_t right_to_left,
                                       uint32_t element_width, size_t count) {
    sv4_t unpacked = sv4_stream(source, slice, right_to_left);
    uint32_t width = llg_sv4_width(unpacked);
    uint64_t needed = (uint64_t)count * element_width;
    if (needed > width) {
        sv4_t fill = sv4_zero((uint32_t)(needed - width), 0);
        sv4_t padded = sv4_concat(unpacked, fill);
        sv4_destroy(&fill);
        sv4_replace(&unpacked, padded);
    }
    return unpacked;
}

static void llg_dyn_unstream_assign_impl(llg_dyn_array_t* dst, sv4_t source,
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
        llg_dyn_assign_values(dst, values, count);
        sv4_destroy_array(values, count);
        free(values);
        sv4_destroy(&unpacked);
        return;
    }
    if (left < 0 || right < 0) {
        if (count) llg_container_fatal(
            "dynamic-array streaming target selector must be a nonnegative range");
        sv4_destroy(&unpacked);
        return;
    }
    int64_t high = left > right ? left : right;
    if (high == INT64_MAX)
        llg_container_fatal("dynamic-array streaming target index overflows size");
    if ((uint64_t)high >= (uint64_t)dst->size) {
        sv4_t new_size = sv4_from_u64((uint64_t)high + 1, 64, 0);
        llg_dyn_resize(dst, new_size);
        sv4_destroy(&new_size);
    }
    uint32_t cursor = llg_sv4_width(unpacked);
    for (size_t offset = 0; offset < count; ++offset) {
        uint32_t right_bit = cursor - dst->element_width;
        sv4_t value = sv4_part_select(
            unpacked, (int64_t)cursor - 1, (int64_t)right_bit);
        sv4_t index = sv4_from_i64(llg_stream_index_at(left, right, offset), 64);
        llg_dyn_set(dst, index, value);
        sv4_destroy(&index);
        sv4_destroy(&value);
        cursor = right_bit;
    }
    sv4_destroy(&unpacked);
}

void llg_dyn_unstream_assign(llg_dyn_array_t* dst, sv4_t source,
                                  uint32_t slice, int32_t right_to_left,
                                  int32_t selector_kind, sv4_t first, sv4_t second) {
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents = dst->contents_dependency;
    sv4_t* shape = dst->shape_dependency;
    sv4_t changes = SV4_EMPTY;
    dst->notify = llg_stream_collect_change;
    dst->contents_dependency = &changes;
    dst->shape_dependency = NULL;
    llg_dyn_unstream_assign_impl(dst, source, slice, right_to_left,
                                     selector_kind, first, second);
    dst->notify = notify;
    dst->contents_dependency = contents;
    dst->shape_dependency = shape;
    llg_notify(notify, contents, shape, changes.width);
}

void llg_dyn_resize(llg_dyn_array_t* array, sv4_t size) {
    llg_dyn_new(array, size, array);
}

void llg_dyn_copy(llg_dyn_array_t* dst, const llg_dyn_array_t* src) {
    if (dst == src) return;
    /* As llg_dyn_value_copy: the same size keeps the storage. */
    if (dst->size == src->size && !dst->references &&
        dst->element_width == src->element_width &&
        dst->element_signed == src->element_signed &&
        dst->element_two_state == src->element_two_state) {
        int32_t changed = 0;
        if (dst->cells && src->cells) {
            changed = llg_dyn_value_copy_cells(dst->cells, src->cells);
        } else if (dst->cells || src->cells) {
            for (size_t i = 0; i < dst->size; ++i) {
                sv4_t value = sv4_clone(llg_dyn_cell_read(src, i));
                changed |= llg_dyn_cell_store(dst, i, &value);
            }
        } else {
            for (size_t i = 0; i < dst->size; ++i) {
                if (sv4_same(dst->data[i], src->data[i])) continue;
                sv4_destroy(&dst->data[i]);
                dst->data[i] = sv4_clone(&src->data[i]);
                changed = 1;
            }
        }
        llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
                   changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
        return;
    }
    size_t size = llg_checked_count((uint64_t)src->size, sizeof(sv4_t));
    llg_dyn_new_count(dst, size, src);
}

/* SV 11.4.11 ambiguous-condition result of one packed element pair: a pair
 * that is known equal keeps its value; a differing pair, one with X or Z, or
 * a position only one operand has takes the element's default-uninitialized
 * value. `a` and `b` are borrowed and may be NULL. */
static sv4_t llg_element_merge(const sv4_t* a, const sv4_t* b, uint32_t width,
                               int8_t is_signed, uint8_t two_state) {
    if (a && b && llg_packed_equality(*a, *b, 0) == LLG_VALUE_EQUAL)
        return llg_element_assign(*a, width, is_signed, two_state);
    return llg_element_default(width, is_signed, two_state);
}

/* Element-wise merge of packed arrays `a` and `b` into `count` new values. */
static sv4_t* llg_packed_merge_values(const sv4_t* a, size_t a_size,
                                      const sv4_t* b, size_t b_size,
                                      size_t count, uint32_t width,
                                      int8_t is_signed, uint8_t two_state) {
    sv4_t* values = llg_alloc_items(count, sizeof(*values));
    for (size_t i = 0; i < count; ++i)
        values[i] = llg_element_merge(i < a_size ? &a[i] : NULL,
                                      i < b_size ? &b[i] : NULL, width,
                                      is_signed, two_state);
    return values;
}

void llg_dyn_merge(llg_dyn_array_t* dst, const llg_dyn_array_t* a,
                   const llg_dyn_array_t* b) {
    size_t count = a->size > b->size ? a->size : b->size;
    sv4_t* a_scratch;
    sv4_t* b_scratch;
    const sv4_t* a_data = llg_dyn_borrow_all(a, &a_scratch);
    const sv4_t* b_data = llg_dyn_borrow_all(b, &b_scratch);
    sv4_t* values = llg_packed_merge_values(
        a_data, a->size, b_data, b->size, count, dst->element_width,
        dst->element_signed, dst->element_two_state);
    free(a_scratch);
    free(b_scratch);
    llg_dyn_assign_values(dst, values, count);
    sv4_destroy_array(values, count);
    free(values);
}

void llg_dyn_assign_values(llg_dyn_array_t* dst, const sv4_t* values,
                           size_t count) {
    /* A fixed array stored on use keeps its storage for the same size. */
    if (dst->cells && count == dst->size) {
        int32_t changed = 0;
        for (size_t i = 0; i < count; ++i) {
            sv4_t value = llg_element_assign(values[i], dst->element_width, dst->element_signed,
                                             dst->element_two_state);
            changed |= llg_dyn_cell_store(dst, i, &value);
        }
        llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
                   changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
        return;
    }
    sv4_t* data = llg_alloc_items(count, sizeof(*data));
    for (size_t i = 0; i < count; ++i)
        data[i] = llg_element_assign(values[i], dst->element_width,
                                     dst->element_signed,
                                     dst->element_two_state);
    int32_t shape_changed = dst->size != count;
    int32_t contents_changed = shape_changed;
    if (!contents_changed) {
        for (size_t i = 0; i < count; ++i) {
            if (!sv4_same(*llg_dyn_cell_read(dst, i), data[i])) {
                contents_changed = 1;
                break;
            }
        }
    }
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents_dependency = dst->contents_dependency;
    sv4_t* shape_dependency = dst->shape_dependency;
    llg_dyn_outdate_references(dst);
    if (dst->data) sv4_destroy_array(dst->data, dst->size);
    free(dst->data);
    llg_dyn_cells_release(dst);
    dst->data = data;
    dst->size = count;
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

size_t llg_dyn_size(const llg_dyn_array_t* array) { return array->size; }

sv4_t llg_dyn_get(const llg_dyn_array_t* array, sv4_t index) {
    size_t native;
    if (!llg_index(index, array->size, 0, &native))
        return llg_element_default(array->element_width, array->element_signed,
                                   array->element_two_state);
    return sv4_clone(llg_dyn_cell_read(array, native));
}

/* Out of line (LLG_OUTLYING) so the container functions other models run
 * keep their placement, and cold (LLG_COLD) so the unit's inliner budget, and
 * with it what is inlined into those functions, stays as it was. Only models
 * call it, so it stays out of their dynamic symbol table (LLG_INTERNAL). */
LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_dyn_copy_range(
    llg_dyn_array_t* dst, sv4_t dst_start, const llg_dyn_array_t* src,
    sv4_t src_start, uint64_t count) {
    int64_t to = 0;
    if (!sv4_to_index_i64(dst_start, &to)) return;
    int64_t from = 0;
    int32_t from_known = sv4_to_index_i64(src_start, &from);
    size_t n = llg_checked_count(count, sizeof(sv4_t));
    /* Every selected source cell (the default outside the source) is taken
     * before the first write, so overlapping ranges of one array read their
     * old cells (SV 7.6). */
    sv4_t* cells = llg_alloc_items(n, sizeof(*cells));
    for (size_t i = 0; i < n; ++i) {
        if (from_known && from >= 0 && (uint64_t)from <= SIZE_MAX - i &&
            (size_t)from + i < src->size)
            cells[i] = llg_element_assign(*llg_dyn_cell_read(src, (size_t)from + i),
                                          dst->element_width,
                                          dst->element_signed,
                                          dst->element_two_state);
        else
            cells[i] = llg_element_default(dst->element_width,
                                           dst->element_signed,
                                           dst->element_two_state);
    }
    int32_t changed = 0;
    for (size_t i = 0; i < n; ++i) {
        if (to < 0 || (uint64_t)to > SIZE_MAX - i || (size_t)to + i >= dst->size)
            continue;
        changed |= llg_dyn_cell_store(dst, (size_t)to + i, &cells[i]);
    }
    for (size_t i = 0; i < n; ++i) sv4_destroy(&cells[i]);
    free(cells);
    llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
}

/* Out of line and cold like `llg_dyn_copy_range`. The values are
 * borrowed and already evaluated, so writing them in order is the snapshot
 * semantics of one assignment. */
LLG_INTERNAL LLG_COLD LLG_OUTLYING void llg_dyn_set_range(
    llg_dyn_array_t* dst, sv4_t start, const sv4_t* values, size_t count) {
    int64_t to = 0;
    if (!sv4_to_index_i64(start, &to) || to < 0) return;
    int32_t changed = 0;
    for (size_t i = 0; i < count; ++i) {
        if ((uint64_t)to > SIZE_MAX - i || (size_t)to + i >= dst->size) break;
        sv4_t cell = llg_element_assign(values[i], dst->element_width,
                                        dst->element_signed,
                                        dst->element_two_state);
        changed |= llg_dyn_cell_store(dst, (size_t)to + i, &cell);
    }
    if (changed)
        llg_notify(dst->notify, dst->contents_dependency,
                   dst->shape_dependency, LLG_CONTAINER_CHANGED_CONTENTS);
}

int32_t llg_dyn_set(llg_dyn_array_t* array, sv4_t index, sv4_t value) {
    size_t native;
    if (!llg_index(index, array->size, 0, &native)) return 0;
    sv4_t assigned = llg_element_assign(
        value, array->element_width, array->element_signed,
        array->element_two_state);
    if (!llg_dyn_cell_store(array, native, &assigned)) return 1;
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, LLG_CONTAINER_CHANGED_CONTENTS);
    return 1;
}

sv4_t llg_dyn_reduce(const llg_dyn_array_t* array, int32_t operation) {
    if (array->cells) {
        sv4_t result = llg_reduce_identity(array->element_width, array->element_signed, operation);
        for (size_t i = 0; i < array->size; ++i)
            sv4_replace(&result, llg_reduce_step(result, *llg_dyn_cell_read(array, i), operation));
        return result;
    }
    return llg_reduce_values(array->data, array->size, array->element_width,
                             array->element_signed, operation);
}

sv4_t llg_dyn_reduce_with(const llg_dyn_array_t* array, int32_t operation,
                          uint32_t result_width, int8_t result_signed,
                          int32_t result_two_state, llg_container_eval_fn eval,
                          void* context) {
    llg_check_element_type(result_width);
    if (!array->cells)
        return llg_reduce_values_with(array->data, array->size, operation, result_width,
                                      result_signed, result_two_state, eval, context);
    /* llg_reduce_values_with over the cells, read in place. */
    sv4_t result = llg_reduce_identity(result_width, result_signed, operation);
    for (size_t i = 0; i < array->size; ++i) {
        sv4_t index = sv4_from_u64((uint64_t)i, 32, 1);
        sv4_t value = llg_container_eval(eval, *llg_dyn_cell_read(array, i), index, context);
        sv4_replace(&value,
                    llg_element_assign(value, result_width, result_signed, (uint8_t)result_two_state));
        sv4_replace(&result, llg_reduce_step(result, value, operation));
        sv4_replace(&result,
                    llg_element_assign(result, result_width, result_signed, (uint8_t)result_two_state));
        sv4_destroy(&value);
        sv4_destroy(&index);
    }
    return result;
}
