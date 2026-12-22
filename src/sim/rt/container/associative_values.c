
/* Recursive associative storage ----------------------------------------- */

static void llg_assoc_value_check_kind(const llg_assoc_value_t* array,
                                       uint8_t kind) {
    if (array->key_kind != kind)
        llg_container_fatal("recursive associative-array key kind mismatch");
}

static void llg_assoc_value_invalidate_refs(llg_assoc_value_t* array) {
    if (array->mutation_epoch == UINT64_MAX)
        llg_container_fatal("associative-array reference epoch overflow");
    ++array->mutation_epoch;
}

void llg_assoc_value_init_integral(llg_assoc_value_t* array,
                                   const llg_value_desc_t* element,
                                   uint32_t key_width, int8_t key_signed,
                                   int32_t key_two_state) {
    if (!element) llg_container_fatal("missing recursive associative value descriptor");
    if (key_width > (LLG_SUPPORTED_WIDTH_LIMIT - 1u))
        llg_container_fatal("invalid recursive associative key width");
    memset(array, 0, sizeof(*array));
    array->element = element;
    array->key_kind = LLG_ASSOC_INTEGRAL;
    array->key_width = key_width;
    array->key_signed = key_width ? !!key_signed : 0;
    array->key_two_state = key_width ? !!key_two_state : 0;
    llg_value_default(&array->default_value, element);
}

void llg_assoc_value_init_string(llg_assoc_value_t* array,
                                 const llg_value_desc_t* element) {
    if (!element) llg_container_fatal("missing recursive associative value descriptor");
    memset(array, 0, sizeof(*array));
    array->element = element;
    array->key_kind = LLG_ASSOC_STRING;
    llg_value_default(&array->default_value, element);
}

void llg_assoc_value_init_class(llg_assoc_value_t* array,
                                const llg_value_desc_t* element) {
    llg_assoc_value_init_integral(array, element, 64, 0, 1);
    array->key_class = 1;
}

void llg_assoc_value_delete(llg_assoc_value_t* array) {
    int32_t changed = array->size != 0;
    llg_native_refs_outdate_all(&array->references);
    for (size_t i = 0; i < array->size; ++i) {
        sv4_destroy(&array->entries[i].integral_key);
        free(array->entries[i].string_key);
        llg_value_drop(&array->entries[i].value);
    }
    array->size = 0;
    if (changed) llg_assoc_value_invalidate_refs(array);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS |
                            LLG_CONTAINER_CHANGED_SHAPE
                       : 0);
}

void llg_assoc_value_destroy(llg_assoc_value_t* array) {
    llg_container_notify_fn notify = array->notify;
    array->notify = NULL;
    llg_assoc_value_delete(array);
    array->notify = notify;
    llg_value_drop(&array->default_value);
    free(array->entries);
    memset(array, 0, sizeof(*array));
}

static void llg_assoc_value_reserve(llg_assoc_value_t* array, size_t needed) {
    if (needed <= array->capacity) return;
    size_t capacity = array->capacity ? array->capacity : 4;
    while (capacity < needed) {
        if (capacity > SIZE_MAX / 2) {
            capacity = needed;
            break;
        }
        capacity *= 2;
    }
    array->entries = llg_realloc_items(array->entries, capacity,
                                       sizeof(*array->entries));
    array->capacity = capacity;
}

size_t llg_assoc_value_count(const llg_assoc_value_t* array) {
    return array->size;
}

static int32_t llg_assoc_value_normalize_key(const llg_assoc_value_t* array,
                                         sv4_t input, sv4_t* output) {
    llg_assoc_value_check_kind(array, LLG_ASSOC_INTEGRAL);
    return llg_normalize_integral_key(input, array->key_width, array->key_signed,
                                      array->key_two_state, output);
}

static size_t llg_assoc_value_integral_position(
    const llg_assoc_value_t* array, sv4_t key, int32_t* found) {
    if (array->key_class)
        return llg_class_key_position(array->entries, sizeof(*array->entries),
                                      array->size, key, found);
    size_t low = 0, high = array->size;
    while (low < high) {
        size_t mid = low + (high - low) / 2;
        int32_t cmp = llg_integral_compare(array->entries[mid].integral_key, key);
        if (cmp < 0)
            low = mid + 1;
        else
            high = mid;
    }
    *found = low < array->size &&
             llg_integral_compare(array->entries[low].integral_key, key) == 0;
    return low;
}

static int32_t llg_assoc_value_set_source(llg_assoc_value_t* array,
                                      sv4_t* integral_key,
                                      const void* string_key,
                                      size_t string_length,
                                      const llg_value_t* source, int32_t* change) {
    int32_t found;
    size_t position;
    if (array->key_kind == LLG_ASSOC_INTEGRAL) {
        position = llg_assoc_value_integral_position(array, *integral_key,
                                                      &found);
    } else {
        position = 0;
        while (position < array->size) {
            int32_t cmp = llg_assoc_string_compare(
                array->entries[position].string_key,
                array->entries[position].string_length,
                string_key, string_length);
            if (cmp >= 0) break;
            ++position;
        }
        found = position < array->size &&
                llg_assoc_string_compare(array->entries[position].string_key,
                                         array->entries[position].string_length,
                                         string_key, string_length) == 0;
    }
    int32_t shape_changed = !found;
    int32_t contents_changed = !found ||
                           !llg_value_equal(&array->entries[position].value,
                                            source);
    if (!found) {
        if (array->size == SIZE_MAX)
            llg_container_fatal("recursive associative-array size overflow");
        uint8_t* key_copy = NULL;
        if (array->key_kind == LLG_ASSOC_STRING && string_length) {
            key_copy = llg_alloc_items(string_length, 1);
            memcpy(key_copy, string_key, string_length);
        }
        llg_assoc_value_reserve(array, array->size + 1);
        if (position < array->size)
            memmove(array->entries + position + 1, array->entries + position,
                    (array->size - position) * sizeof(*array->entries));
        memset(&array->entries[position], 0, sizeof(*array->entries));
        array->entries[position].integral_key = integral_key
            ? sv4_clone(integral_key) : (sv4_t)SV4_EMPTY;
        array->entries[position].string_key = key_copy;
        array->entries[position].string_length = string_length;
        ++array->size;
        llg_value_copy(&array->entries[position].value, array->element, source);
    } else if (contents_changed) {
        llg_value_copy(&array->entries[position].value, array->element, source);
    }
    if (shape_changed) llg_assoc_value_invalidate_refs(array);
    *change |= (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0);
    return 1;
}

static llg_value_t llg_assoc_value_packed_source(
    const llg_assoc_value_t* array, sv4_t value) {
    return llg_value_from_packed(array->element, value);
}

sv4_t llg_assoc_value_get_integral(const llg_assoc_value_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    sv4_t result_value;

    int32_t found = 0;
    int32_t valid = llg_assoc_value_normalize_key(array, key, &normalized);
    if (valid) {
        size_t position = llg_assoc_value_integral_position(array, normalized,
                                                             &found);
        if (found && array->entries[position].value.desc->kind == LLG_VALUE_PACKED)
            do { result_value = sv4_clone(&array->entries[position].value.value.packed); goto cleanup_key; } while (0);
    }
    llg_assoc_read_miss(valid, array->has_default_value);
    do { result_value = array->default_value.desc &&
                   array->default_value.desc->kind == LLG_VALUE_PACKED
        ? sv4_clone(&array->default_value.value.packed)
        : sv4_from_u64(0, 1, 0); goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    return result_value;
}

double llg_assoc_value_get_integral_real(const llg_assoc_value_t* array,
                                         sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    double result_value;

    int32_t found = 0;
    int32_t valid = llg_assoc_value_normalize_key(array, key, &normalized);
    if (valid) {
        size_t position = llg_assoc_value_integral_position(array, normalized,
                                                             &found);
        if (found && array->entries[position].value.desc->kind == LLG_VALUE_REAL)
            do { result_value = array->entries[position].value.value.real; goto cleanup_key; } while (0);
    }
    llg_assoc_read_miss(valid, array->has_default_value);
    do { result_value = array->default_value.desc &&
                   array->default_value.desc->kind == LLG_VALUE_REAL
        ? array->default_value.value.real
        : 0.0; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    return result_value;
}

llg_string_t llg_assoc_value_get_integral_string(
    const llg_assoc_value_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    llg_string_t result_value;

    int32_t found = 0;
    int32_t valid = llg_assoc_value_normalize_key(array, key, &normalized);
    if (valid) {
        size_t position = llg_assoc_value_integral_position(array, normalized,
                                                             &found);
        if (found && array->entries[position].value.desc->kind == LLG_VALUE_STRING)
            do { result_value = llg_string_clone(&array->entries[position].value.value.string); goto cleanup_key; } while (0);
    }
    llg_assoc_read_miss(valid, array->has_default_value);
    do { result_value = array->default_value.desc &&
                   array->default_value.desc->kind == LLG_VALUE_STRING
        ? llg_string_clone(&array->default_value.value.string)
        : (llg_string_t){0}; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    return result_value;
}

void* llg_assoc_value_get_integral_chandle(
    const llg_assoc_value_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    void* result_value;

    int32_t found = 0;
    int32_t valid = llg_assoc_value_normalize_key(array, key, &normalized);
    if (valid) {
        size_t position = llg_assoc_value_integral_position(array, normalized,
                                                             &found);
        if (found && llg_value_is_handle_kind(array->entries[position].value.desc))
            do { result_value = array->entries[position].value.value.handle; goto cleanup_key; } while (0);
    }
    llg_assoc_read_miss(valid, array->has_default_value);
    do { result_value = array->default_value.desc &&
                   llg_value_is_handle_kind(array->default_value.desc)
        ? array->default_value.value.handle
        : NULL; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    return result_value;
}

/* The element a write through `count` >= 1 indices stores into: the entry
 * at the key, then through the sequences nested below it. A key with no
 * entry gets one made from the array's default (its `default:` value, or the
 * element type's), as a one-level write makes its entry, whether or not the
 * rest of the path then selects an element (SV 7.8, 7.9.11). */
static llg_value_t* llg_assoc_value_write_path_integral(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    int32_t* change) {
    sv4_t normalized = SV4_EMPTY;
    llg_value_t* result_value;

    if (!indices || count == 0 || array->key_kind != LLG_ASSOC_INTEGRAL)
        do { result_value = NULL; goto cleanup_key; } while (0);
    int32_t found = 0;
    if (!llg_assoc_value_normalize_key(array, indices[0], &normalized))
        do { result_value = NULL; goto cleanup_key; } while (0);
    size_t position = llg_assoc_value_integral_position(array, normalized,
                                                         &found);
    if (!found) {
        /* As llg_assoc_value_create_entry: the `default:` value, else the
         * element's initial value. */
        llg_value_t initial = {0};
        if (!array->has_default_value &&
            !llg_value_try_default_mode(&initial, array->element, 1))
            llg_msg_abort_allocation("container", 0, 0);
        llg_assoc_value_set_source(
            array, &normalized, NULL, 0,
            array->has_default_value ? &array->default_value : &initial, change);
        llg_value_drop(&initial);
        position = llg_assoc_value_integral_position(array, normalized, &found);
        if (!found) do { result_value = NULL; goto cleanup_key; } while (0);
    }
    /* A nested queue level takes a position at its size as an append. */
    llg_value_t* value = &array->entries[position].value;
    for (size_t index = 1; value && index < count; ++index)
        value = llg_nested_seq_write_at(value, indices[index], change);
    do { result_value = value; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    return result_value;
}

static llg_value_t* llg_assoc_value_nested_at_integral(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    int32_t* change) {
    return count < 2 ? NULL
                     : llg_assoc_value_write_path_integral(array, indices, count,
                                                           change);
}

/* The element a read through `count` >= 1 indices selects. A key with no
 * entry reads the array's default, as a one-level read does: the value of
 * its `default:` key, or else the element type's default, with the warning
 * of a read of a nonexistent entry (SV 7.8.6, 7.9.11). */
static const llg_value_t* llg_assoc_value_read_path_integral(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count) {
    if (!indices || count == 0 || array->key_kind != LLG_ASSOC_INTEGRAL)
        return NULL;
    sv4_t normalized = SV4_EMPTY;
    const llg_value_t* value = NULL;
    int32_t found = 0;
    int32_t valid = llg_assoc_value_normalize_key(array, indices[0], &normalized);
    if (valid) {
        size_t position = llg_assoc_value_integral_position(array, normalized,
                                                             &found);
        if (found) value = &array->entries[position].value;
    }
    sv4_destroy(&normalized);
    if (!found) {
        llg_assoc_read_miss(valid, array->has_default_value);
        value = &array->default_value;
    }
    for (size_t index = 1; value && index < count; ++index)
        value = llg_nested_seq_value_at(value, indices[index]);
    return value;
}

llg_value_t* llg_assoc_value_read_integral(llg_assoc_value_t* array,
                                           const sv4_t* indices, size_t count) {
    return array ? (llg_value_t*)llg_assoc_value_read_path_integral(array, indices, count) : NULL;
}

static const llg_value_t* llg_assoc_value_nested_read_integral(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count) {
    return count < 2 ? NULL
                     : llg_assoc_value_read_path_integral(array, indices, count);
}

/* The element a whole write through `count` >= 2 indices stores into: a
 * nested queue takes a write at its size as an append
 * (llg_nested_seq_write_at). */
static llg_value_t* llg_assoc_value_nested_target_integral(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    int32_t* change) {
    if (count < 2) return NULL;
    return llg_nested_seq_write_at(
        llg_assoc_value_write_path_integral(array, indices, count - 1, change),
        indices[count - 1], change);
}

/* The slot holding the packed sequence that the last of `count` indices
 * selects in for a write, or NULL when the path ends elsewhere. */
static llg_value_t* llg_assoc_value_packed_owner_integral(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    int32_t* change) {
    if (count < 2) return NULL;
    llg_value_t* owner =
        llg_assoc_value_write_path_integral(array, indices, count - 1, change);
    return llg_nested_seq_holds_packed(owner) ? owner : NULL;
}

sv4_t llg_assoc_value_get_nested_integral(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count) {
    const llg_value_t* owner = count < 2 ? NULL
        : llg_assoc_value_read_path_integral(array, indices, count - 1);
    if (llg_nested_seq_holds_packed(owner))
        return llg_nested_seq_get_packed(owner, indices[count - 1]);
    const llg_value_t* value =
        owner ? llg_nested_seq_value_at(owner, indices[count - 1]) : NULL;
    return value && value->desc->kind == LLG_VALUE_PACKED
        ? sv4_clone(&value->value.packed)
        : llg_value_nested_packed_default(array->element, count);
}

double llg_assoc_value_get_nested_integral_real(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count) {
    const llg_value_t* value =
        llg_assoc_value_nested_read_integral(array, indices, count);
    return value && value->desc->kind == LLG_VALUE_REAL ? value->value.real : 0.0;
}

llg_string_t llg_assoc_value_get_nested_integral_string(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count) {
    const llg_value_t* value =
        llg_assoc_value_nested_read_integral(array, indices, count);
    return value && value->desc->kind == LLG_VALUE_STRING
        ? llg_string_clone(&value->value.string)
        : (llg_string_t){0};
}

void* llg_assoc_value_get_nested_integral_chandle(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count) {
    const llg_value_t* value =
        llg_assoc_value_nested_read_integral(array, indices, count);
    return value && llg_value_is_handle_kind(value->desc)
        ? value->value.handle
        : NULL;
}

int32_t llg_assoc_value_set_integral(llg_assoc_value_t* array, sv4_t key,
                                 sv4_t value) {
    int32_t change = 0;
    sv4_t normalized = SV4_EMPTY;
    int32_t result_value;

    if (!llg_assoc_value_normalize_key(array, key, &normalized)) do { llg_invalid_key_access("associative-array write", "invalid associative-array key write"); result_value = 0; goto cleanup_key; } while (0);
    llg_value_t source = llg_assoc_value_packed_source(array, value);
    int32_t result = llg_assoc_value_set_source(array, &normalized, NULL, 0, &source, &change);
    llg_value_drop(&source);
    do { result_value = result; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result_value;
}

int32_t llg_assoc_value_set_integral_real(llg_assoc_value_t* array, sv4_t key,
                                      double value) {
    int32_t change = 0;
    sv4_t normalized = SV4_EMPTY;
    int32_t result_value;

    if (!llg_assoc_value_normalize_key(array, key, &normalized)) do { llg_invalid_key_access("associative-array write", "invalid associative-array key write"); result_value = 0; goto cleanup_key; } while (0);
    llg_value_t source = llg_value_from_real(array->element, value);
    int32_t result = llg_assoc_value_set_source(array, &normalized, NULL, 0, &source, &change);
    llg_value_drop(&source);
    do { result_value = result; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result_value;
}

int32_t llg_assoc_value_set_integral_string(llg_assoc_value_t* array, sv4_t key,
                                        llg_string_t value) {
    int32_t change = 0;
    sv4_t normalized = SV4_EMPTY;
    int32_t result_value;

    if (!llg_assoc_value_normalize_key(array, key, &normalized)) {
        llg_invalid_key_access("associative-array write", "invalid associative-array key write");
        llg_string_destroy(&value);
        do { result_value = 0; goto cleanup_key; } while (0);
    }
    llg_value_t source = llg_value_from_string(array->element, value);
    int32_t result = llg_assoc_value_set_source(array, &normalized, NULL, 0, &source, &change);
    llg_value_drop(&source);
    do { result_value = result; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result_value;
}

int32_t llg_assoc_value_set_integral_chandle(llg_assoc_value_t* array, sv4_t key,
                                         void* value) {
    int32_t change = 0;
    sv4_t normalized = SV4_EMPTY;
    int32_t result_value;

    if (!llg_assoc_value_normalize_key(array, key, &normalized)) do { llg_invalid_key_access("associative-array write", "invalid associative-array key write"); result_value = 0; goto cleanup_key; } while (0);
    llg_value_t source = llg_value_from_chandle(array->element, value);
    /* The entry copies the handle; a counted (process) source owns one more
     * reference that must not outlive the call. */
    result_value = llg_assoc_value_set_source(array, &normalized, NULL, 0, &source, &change);
    llg_value_drop(&source);
cleanup_key:
    sv4_destroy(&normalized);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result_value;
}

int32_t llg_assoc_value_set_nested_integral_container(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    const llg_dyn_value_array_t* source) {
    int32_t change = 0;
    sv4_t normalized = SV4_EMPTY;
    int32_t result_value;

    if (!indices || count == 0) do { result_value = 0; goto cleanup_key; } while (0);
    if (!llg_assoc_value_normalize_key(array, indices[0], &normalized))
        do { llg_invalid_key_access("associative-array write", "invalid associative-array key write"); result_value = 0; goto cleanup_key; } while (0);
    llg_value_t* target = count == 1
        ? NULL
        : llg_assoc_value_nested_target_integral(array, indices, count,
                                                 &change);
    const llg_value_desc_t* target_desc = count == 1
        ? array->element
        : target && target->desc->kind == LLG_VALUE_CONTAINER
            ? target->desc
            : NULL;
    if (!target_desc || target_desc->kind != LLG_VALUE_CONTAINER || !source ||
        !llg_value_desc_compatible(target_desc->element, source->element))
        do { result_value = 0; goto cleanup_key; } while (0);
    llg_value_t value = llg_value_from_container(target_desc, source);
    int32_t result;
    if (count == 1) {
        result = llg_assoc_value_set_source(array, &normalized, NULL, 0, &value, &change);
    } else {
        result = 0;
        if (target && target->desc->kind == LLG_VALUE_CONTAINER) {
            result = 1;
            if (!llg_value_equal(target, &value)) {
                llg_value_copy(target, target->desc, &value);
                change |= LLG_CONTAINER_CHANGED_CONTENTS;
            }
        }
    }
    llg_value_drop(&value);
    do { result_value = result; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result_value;
}

int32_t llg_assoc_value_set_nested_integral_container_from_packed(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    const llg_dyn_array_t* source) {
    int32_t change = 0;
    sv4_t normalized = SV4_EMPTY;
    int32_t result_value;

    if (!indices || count == 0 || !source) do { result_value = 0; goto cleanup_key; } while (0);
    if (!llg_assoc_value_normalize_key(array, indices[0], &normalized)) do { llg_invalid_key_access("associative-array write", "invalid associative-array key write"); result_value = 0; goto cleanup_key; } while (0);

    const llg_value_desc_t* target_desc = NULL;
    if (count == 1) {
        target_desc = array->element;
    } else {
        llg_value_t* target = llg_assoc_value_nested_target_integral(
            array, indices, count, &change);
        if (!target || target->desc->kind != LLG_VALUE_CONTAINER)
            do { result_value = 0; goto cleanup_key; } while (0);
        target_desc = target->desc;
    }
    if (!target_desc || target_desc->kind != LLG_VALUE_CONTAINER ||
        !target_desc->element ||
        (target_desc->element->kind != LLG_VALUE_PACKED &&
         target_desc->element->kind != LLG_VALUE_REAL))
        do { result_value = 0; goto cleanup_key; } while (0);

    llg_value_t value = llg_value_from_packed_container(target_desc, source);
    int32_t result;
    if (count == 1) {
        result = llg_assoc_value_set_source(array, &normalized, NULL, 0, &value, &change);
    } else {
        result = 0;
        llg_value_t* target = llg_assoc_value_nested_target_integral(
            array, indices, count, &change);
        if (target && target->desc->kind == LLG_VALUE_CONTAINER) {
            result = 1;
            if (!llg_value_equal(target, &value)) {
                llg_value_copy(target, target->desc, &value);
                change |= LLG_CONTAINER_CHANGED_CONTENTS;
            }
        }
    }
    llg_value_drop(&value);
    do { result_value = result; goto cleanup_key; } while (0);
cleanup_key:
    sv4_destroy(&normalized);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result_value;
}

int32_t llg_assoc_value_set_nested_integral(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    sv4_t value) {
    int32_t change = 0;
    int32_t result = 0;
    llg_value_t* owner =
        llg_assoc_value_packed_owner_integral(array, indices, count, &change);
    if (owner) {
        result = llg_nested_seq_set_packed(owner, indices[count - 1], value,
                                           &change);
    } else {
        llg_value_t* target =
            llg_assoc_value_nested_at_integral(array, indices, count, &change);
        if (target && target->desc->kind == LLG_VALUE_PACKED) {
            sv4_t assigned = sv4_cast(value, target->desc->packed_width,
                                      target->desc->packed_signed);
            if (target->desc->packed_two_state)
                sv4_replace(&assigned, sv4_to_two_state(assigned));
            if (!sv4_same(target->value.packed, assigned)) {
                sv4_move(&target->value.packed, &assigned);
                change |= LLG_CONTAINER_CHANGED_CONTENTS;
            }
            sv4_destroy(&assigned);
            result = 1;
        }
    }
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result;
}

int32_t llg_assoc_value_set_nested_integral_real(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    double value) {
    int32_t change = 0;
    llg_value_t* target =
        llg_assoc_value_nested_target_integral(array, indices, count, &change);
    if (!target || target->desc->kind != LLG_VALUE_REAL) return 0;
    value = llg_value_real_convert(target->desc, value);
    if (!llg_value_real_same(target->value.real, value)) {
        target->value.real = value;
        change |= LLG_CONTAINER_CHANGED_CONTENTS;
    }
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return 1;
}

int32_t llg_assoc_value_set_nested_integral_string(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    llg_string_t value) {
    int32_t change = 0;
    llg_value_t* target =
        llg_assoc_value_nested_target_integral(array, indices, count, &change);
    if (!target || target->desc->kind != LLG_VALUE_STRING) {
        llg_string_destroy(&value);
        return 0;
    }
    int32_t changed = target->value.string.len != value.len ||
                  (value.len && memcmp(target->value.string.data, value.data,
                                       value.len) != 0);
    if (changed) {
        llg_string_destroy(&target->value.string);
        target->value.string = value;
        change |= LLG_CONTAINER_CHANGED_CONTENTS;
    } else {
        llg_string_destroy(&value);
    }
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return 1;
}

int32_t llg_assoc_value_set_nested_integral_chandle(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    void* value) {
    int32_t change = 0;
    llg_value_t* target =
        llg_assoc_value_nested_target_integral(array, indices, count, &change);
    if (!target || !llg_value_is_handle_kind(target->desc))
        return 0;
    if (llg_value_store_handle(target, value))
        change |= LLG_CONTAINER_CHANGED_CONTENTS;
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return 1;
}
