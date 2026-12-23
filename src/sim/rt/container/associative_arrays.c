
static void llg_assoc_check_kind(const llg_assoc_t* array, uint8_t kind) {
    if (array->key_kind != kind)
        llg_container_fatal("associative-array key kind mismatch");
}

void llg_assoc_init_integral(llg_assoc_t* array, uint32_t element_width,
                             int8_t element_signed, int32_t element_two_state,
                             uint32_t key_width, int8_t key_signed,
                             int32_t key_two_state) {
    llg_check_element_type(element_width);
    if (key_width > (LLG_SUPPORTED_WIDTH_LIMIT - 1u))
        llg_container_fatal("invalid associative-array key width");
    memset(array, 0, sizeof(*array));
    array->element_width = element_width;
    array->element_signed = !!element_signed;
    array->element_two_state = !!element_two_state;
    array->key_kind = LLG_ASSOC_INTEGRAL;
    array->key_width = key_width;
    array->key_signed = key_width ? !!key_signed : 0;
    array->key_two_state = key_width ? !!key_two_state : 0;
    array->default_value = llg_element_default(element_width,
                                                array->element_signed,
                                                array->element_two_state);
}

void llg_assoc_init_string(llg_assoc_t* array, uint32_t element_width,
                           int8_t element_signed, int32_t element_two_state) {
    llg_check_element_type(element_width);
    memset(array, 0, sizeof(*array));
    array->element_width = element_width;
    array->element_signed = !!element_signed;
    array->element_two_state = !!element_two_state;
    array->key_kind = LLG_ASSOC_STRING;
    array->default_value = llg_element_default(element_width,
                                                array->element_signed,
                                                array->element_two_state);
}

void llg_assoc_init_class(llg_assoc_t* array, uint32_t element_width,
                          int8_t element_signed, int32_t element_two_state) {
    llg_assoc_init_integral(array, element_width, element_signed,
                            element_two_state, 64, 0, 1);
    array->key_class = 1;
}

void llg_assoc_delete(llg_assoc_t* array) {
    llg_assoc_outdate_references(array, SIZE_MAX);
    int32_t changed = array->size != 0;
    for (size_t i = 0; i < array->size; ++i) {
        sv4_destroy(&array->entries[i].integral_key);
        sv4_destroy(&array->entries[i].value);
        free(array->entries[i].string_key);
        memset(&array->entries[i], 0, sizeof(*array->entries));
    }
    array->size = 0;
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS |
                            LLG_CONTAINER_CHANGED_SHAPE
                       : 0);
}

void llg_assoc_destroy(llg_assoc_t* array) {
    llg_element_cells_forget_dependency(array->references);
    llg_container_notify_fn notify = array->notify;
    array->notify = NULL;
    llg_assoc_delete(array);
    array->notify = notify;
    free(array->entries);
    sv4_destroy(&array->default_value);
    memset(array, 0, sizeof(*array));
}

static void llg_assoc_reserve(llg_assoc_t* array, size_t needed) {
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

size_t llg_assoc_count(const llg_assoc_t* array) { return array->size; }

sv4_t llg_assoc_value_at(const llg_assoc_t* array, size_t index) {
    if (!array || index >= array->size) return SV4_C(0, 1);
    return sv4_clone(&array->entries[index].value);
}

sv4_t llg_assoc_reduce(const llg_assoc_t* array, int32_t operation) {
    sv4_t result = llg_reduce_identity(array->element_width,
                                       array->element_signed, operation);
    for (size_t i = 0; i < array->size; ++i)
        sv4_replace(&result, llg_reduce_step(result, array->entries[i].value, operation));
    return result;
}

sv4_t llg_assoc_reduce_with(const llg_assoc_t* array, int32_t operation,
                            uint32_t result_width, int8_t result_signed,
                            int32_t result_two_state, llg_container_eval_fn eval,
                            void* context) {
    llg_check_element_type(result_width);
    sv4_t result = llg_reduce_identity(result_width, result_signed, operation);
    for (size_t i = 0; i < array->size; ++i) {
        sv4_t index = array->key_kind == LLG_ASSOC_INTEGRAL
            ? sv4_clone(&array->entries[i].integral_key)
            : sv4_from_u64(0, 32, 1);
        sv4_t value = llg_container_eval(
            eval, array->entries[i].value, index, context);
        sv4_replace(&value, llg_element_assign(value, result_width, result_signed,
                                               (uint8_t)result_two_state));
        sv4_replace(&result, llg_reduce_step(result, value, operation));
        sv4_replace(&result, llg_element_assign(result, result_width,
                                               result_signed, (uint8_t)result_two_state));
        sv4_destroy(&value);
        sv4_destroy(&index);
    }
    return result;
}

static int32_t llg_key_negative(sv4_t value) {
    return llg_sv4_width(value) && llg_sv4_signed(value) &&
        ((llg_sv4_word(value, (llg_sv4_width(value) - 1u) / 64u, LLG_SV4_BITS) >>
          ((llg_sv4_width(value) - 1u) % 64u)) & 1u);
}

static int32_t llg_normalize_integral_key(sv4_t input, uint32_t width,
                                      int8_t is_signed, int32_t two_state,
                                      sv4_t* output) {
    // Validate before any narrowing/two-state conversion can erase X/Z.
    if (sv4_is_unknown(input)) return 0;
    if (width) {
        sv4_replace(output, sv4_cast(input, width, is_signed));
        if (two_state) sv4_replace(output, sv4_to_two_state(*output));
    } else {
        // Wildcard keys retain only the significant bits, not an artificial
        // model/support-limit width. Keep one sign bit for negative values.
        int32_t negative = llg_key_negative(input);
        uint32_t used = llg_sv4_width(input);
        while (used > 1u) {
            uint32_t bit = negative ? used - 2u : used - 1u;
            int32_t value = (int32_t)((llg_sv4_word(input, bit / 64u, LLG_SV4_BITS) >> (bit % 64u)) & 1u);
            if (value != negative) break;
            --used;
        }
        if (!used) used = 1;
        sv4_replace(output, sv4_resize(input, used, llg_sv4_signed(input)));
        llg_sv4_set_signed(output, (int8_t)negative);
    }
    return 1;
}

static int32_t llg_assoc_normalize_key(const llg_assoc_t* array, sv4_t input,
                                   sv4_t* output) {
    llg_assoc_check_kind(array, LLG_ASSOC_INTEGRAL);
    return llg_normalize_integral_key(input, array->key_width, array->key_signed,
                                      array->key_two_state, output);
}

static uint64_t llg_key_word(sv4_t value, size_t limb, int32_t negative) {
    size_t count = (llg_sv4_width(value) + 63u) / 64u;
    if (limb >= count) return negative ? UINT64_MAX : 0;
    uint64_t word = llg_sv4_word(value, limb, LLG_SV4_BITS);
    uint32_t tail = llg_sv4_width(value) % 64u;
    if (negative && limb + 1 == count && tail)
        word |= UINT64_MAX << tail;
    return word;
}

static int32_t llg_integral_compare(sv4_t a, sv4_t b) {
    int32_t an = llg_key_negative(a), bn = llg_key_negative(b);
    if (an != bn) return an ? -1 : 1;
    size_t count = ((llg_sv4_width(a) > llg_sv4_width(b) ? llg_sv4_width(a) : llg_sv4_width(b)) + 63u) / 64u;
    while (count--) {
        uint64_t av = llg_key_word(a, count, an);
        uint64_t bv = llg_key_word(b, count, bn);
        if (av != bv) return av < bv ? -1 : 1;
    }
    return 0;
}

/* Sort position of the object a class key names: its class's rank, then its
 * creation serial (S07-D9); null precedes them all. */
static uint64_t llg_class_key_order(sv4_t key) {
    const llg_gc_header_t* object =
        (const llg_gc_header_t*)(uintptr_t)sv4_to_u64(key);
    if (!object) return 0;
    return ((uint64_t)object->type->rank << LLG_GC_SERIAL_BITS) | llg_gc_serial(object);
}

/* Lookup of class key `key` in `size` entries of `stride` bytes in key
 * order. Both entry types start with their integral key. */
static size_t llg_class_key_position(const void* entries, size_t stride,
                                     size_t size, sv4_t key, int32_t* found) {
    uint64_t order = llg_class_key_order(key);
    size_t low = 0, high = size;
    while (low < high) {
        size_t mid = low + (high - low) / 2;
        if (llg_class_key_order(*(const sv4_t*)((const char*)entries +
                                                 mid * stride)) < order)
            low = mid + 1;
        else
            high = mid;
    }
    *found = low < size &&
             llg_class_key_order(*(const sv4_t*)((const char*)entries +
                                                  low * stride)) == order;
    return low;
}

static size_t llg_assoc_integral_position(const llg_assoc_t* array, sv4_t key,
                                          int32_t* found) {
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

sv4_t llg_assoc_get_integral(const llg_assoc_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    const sv4_t* result = &array->default_value;
    if (!llg_assoc_normalize_key(array, key, &normalized)) {
        llg_assoc_read_miss(0, array->has_default_value);
    } else {
        int32_t found;
        size_t position = llg_assoc_integral_position(array, normalized, &found);
        if (found) result = &array->entries[position].value;
        else llg_assoc_read_miss(1, array->has_default_value);
    }
    sv4_destroy(&normalized);
    return sv4_clone(result);
}

int32_t llg_assoc_set_integral(llg_assoc_t* array, sv4_t key, sv4_t value) {
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_normalize_key(array, key, &normalized)) {
        llg_invalid_key_access("associative-array write", "invalid associative-array integral key write");
        return 0;
    }
    int32_t found;
    size_t position = llg_assoc_integral_position(array, normalized, &found);
    sv4_t assigned = llg_element_assign(
        value, array->element_width, array->element_signed,
        array->element_two_state);
    int32_t shape_changed = !found;
    int32_t contents_changed = !found;
    if (found && !sv4_same(array->entries[position].value, assigned))
        contents_changed = 1;
    if (!found) {
        if (array->size == SIZE_MAX)
            llg_container_fatal("associative-array size overflow");
        llg_assoc_reserve(array, array->size + 1);
        if (position < array->size)
            memmove(array->entries + position + 1, array->entries + position,
                    (array->size - position) * sizeof(*array->entries));
        memset(array->entries + position, 0, sizeof(*array->entries));
        sv4_move(&array->entries[position].integral_key, &normalized);
        ++array->size;
    }
    sv4_move(&array->entries[position].value, &assigned);
    sv4_destroy(&normalized);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
    return 1;
}

int32_t llg_assoc_exists_integral(const llg_assoc_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_normalize_key(array, key, &normalized)) return 0;
    int32_t found;
    (void)llg_assoc_integral_position(array, normalized, &found);
    sv4_destroy(&normalized);
    return found;
}

int32_t llg_assoc_delete_integral(llg_assoc_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_normalize_key(array, key, &normalized)) return 0;
    int32_t found;
    size_t position = llg_assoc_integral_position(array, normalized, &found);
    sv4_destroy(&normalized);
    if (!found) return 0;
    llg_assoc_outdate_references(array, position);
    sv4_destroy(&array->entries[position].integral_key);
    sv4_destroy(&array->entries[position].value);
    if (position + 1 < array->size)
        memmove(array->entries + position, array->entries + position + 1,
                (array->size - position - 1) * sizeof(*array->entries));
    --array->size;
    memset(&array->entries[array->size], 0, sizeof(*array->entries));
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
    return 1;
}

void llg_assoc_set_default(llg_assoc_t* array, sv4_t value) {
    sv4_t assigned = llg_element_assign(
        value, array->element_width, array->element_signed,
        array->element_two_state);
    int32_t changed = !array->has_default_value ||
                  !sv4_same(array->default_value, assigned);
    sv4_move(&array->default_value, &assigned);
    array->has_default_value = 1;
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
}

void llg_assoc_copy_default(llg_assoc_t* dst, const llg_assoc_t* src) {
    if (dst == src) return;
    sv4_t assigned = llg_element_assign(
        src->default_value, dst->element_width, dst->element_signed,
        dst->element_two_state);
    int32_t changed = dst->has_default_value != src->has_default_value ||
                  !sv4_same(dst->default_value, assigned);
    sv4_move(&dst->default_value, &assigned);
    dst->has_default_value = src->has_default_value;
    llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
}

void llg_assoc_reset_default(llg_assoc_t* array) {
    sv4_t default_value = llg_element_default(
        array->element_width, array->element_signed, array->element_two_state);
    int32_t changed = array->has_default_value ||
                  !sv4_same(array->default_value, default_value);
    sv4_move(&array->default_value, &default_value);
    array->has_default_value = 0;
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
}

static int32_t llg_assoc_integral_traversal(const llg_assoc_t* array, sv4_t* key,
                                        int32_t direction, int32_t endpoint) {
    llg_assoc_check_kind(array, LLG_ASSOC_INTEGRAL);
    if (!array->key_width)
        llg_container_fatal("wildcard associative-array traversal is illegal");
    if (!array->size) return 0;
    if (endpoint) {
        sv4_copy(key, &array->entries[direction > 0 ? 0 : array->size - 1].integral_key);
        return 1;
    }
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_normalize_key(array, *key, &normalized)) return 0;
    int32_t found;
    size_t position = llg_assoc_integral_position(array, normalized, &found);
    sv4_destroy(&normalized);
    if (direction > 0) {
        if (found) ++position;
        if (position >= array->size) return 0;
    } else {
        if (position == 0) return 0;
        --position;
    }
    sv4_copy(key, &array->entries[position].integral_key);
    return 1;
}

int32_t llg_assoc_first_integral(const llg_assoc_t* a, sv4_t* key) {
    return llg_assoc_integral_traversal(a, key, 1, 1);
}
int32_t llg_assoc_last_integral(const llg_assoc_t* a, sv4_t* key) {
    return llg_assoc_integral_traversal(a, key, -1, 1);
}
int32_t llg_assoc_next_integral(const llg_assoc_t* a, sv4_t* key) {
    return llg_assoc_integral_traversal(a, key, 1, 0);
}
int32_t llg_assoc_prev_integral(const llg_assoc_t* a, sv4_t* key) {
    return llg_assoc_integral_traversal(a, key, -1, 0);
}

static int32_t llg_assoc_string_compare(const void* a, size_t a_len, const void* b,
                                    size_t b_len) {
    size_t shared = a_len < b_len ? a_len : b_len;
    int32_t cmp = shared ? memcmp(a, b, shared) : 0;
    if (cmp) return cmp < 0 ? -1 : 1;
    return a_len < b_len ? -1 : a_len > b_len;
}

static size_t llg_assoc_string_position(const llg_assoc_t* array,
                                        const void* key, size_t key_length,
                                        int32_t* found) {
    size_t low = 0, high = array->size;
    while (low < high) {
        size_t mid = low + (high - low) / 2;
        int32_t cmp = llg_assoc_string_compare(array->entries[mid].string_key,
                                     array->entries[mid].string_length,
                                     key, key_length);
        if (cmp < 0)
            low = mid + 1;
        else
            high = mid;
    }
    *found = low < array->size &&
             llg_assoc_string_compare(array->entries[low].string_key,
                                array->entries[low].string_length, key,
                                key_length) == 0;
    return low;
}

static void llg_check_string_key(const llg_assoc_t* array, const void* key,
                                 size_t key_length) {
    llg_assoc_check_kind(array, LLG_ASSOC_STRING);
    if (!key && key_length)
        llg_container_fatal("null associative-array string key");
}

sv4_t llg_assoc_get_string(const llg_assoc_t* array, const void* key,
                           size_t key_length) {
    llg_check_string_key(array, key, key_length);
    int32_t found;
    size_t position = llg_assoc_string_position(array, key, key_length, &found);
    if (found) return sv4_clone(&array->entries[position].value);
    llg_assoc_read_miss(1, array->has_default_value);
    return sv4_clone(&array->default_value);
}

int32_t llg_assoc_set_string(llg_assoc_t* array, const void* key, size_t key_length,
                         sv4_t value) {
    llg_check_string_key(array, key, key_length);
    int32_t found;
    size_t position = llg_assoc_string_position(array, key, key_length, &found);
    sv4_t assigned = llg_element_assign(
        value, array->element_width, array->element_signed,
        array->element_two_state);
    int32_t shape_changed = !found;
    int32_t contents_changed = !found;
    if (found && !sv4_same(array->entries[position].value, assigned))
        contents_changed = 1;
    if (!found) {
        if (array->size == SIZE_MAX)
            llg_container_fatal("associative-array size overflow");
        uint8_t* copy = llg_alloc_items(key_length, 1);
        if (key_length) memcpy(copy, key, key_length);
        llg_assoc_reserve(array, array->size + 1);
        if (position < array->size)
            memmove(array->entries + position + 1, array->entries + position,
                    (array->size - position) * sizeof(*array->entries));
        memset(array->entries + position, 0, sizeof(*array->entries));
        array->entries[position].string_key = copy;
        array->entries[position].string_length = key_length;
        ++array->size;
    }
    sv4_move(&array->entries[position].value, &assigned);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
    return 1;
}

int32_t llg_assoc_exists_string(const llg_assoc_t* array, const void* key,
                            size_t key_length) {
    llg_check_string_key(array, key, key_length);
    int32_t found;
    (void)llg_assoc_string_position(array, key, key_length, &found);
    return found;
}

int32_t llg_assoc_delete_string(llg_assoc_t* array, const void* key,
                            size_t key_length) {
    llg_check_string_key(array, key, key_length);
    int32_t found;
    size_t position = llg_assoc_string_position(array, key, key_length, &found);
    if (!found) return 0;
    llg_assoc_outdate_references(array, position);
    sv4_destroy(&array->entries[position].value);
    free(array->entries[position].string_key);
    if (position + 1 < array->size)
        memmove(array->entries + position, array->entries + position + 1,
                (array->size - position - 1) * sizeof(*array->entries));
    --array->size;
    memset(&array->entries[array->size], 0, sizeof(*array->entries));
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
    return 1;
}

static int32_t llg_assoc_string_endpoint(const llg_assoc_t* array, int32_t last,
                                     const uint8_t** key,
                                     size_t* key_length) {
    llg_assoc_check_kind(array, LLG_ASSOC_STRING);
    if (!array->size) return 0;
    size_t position = last ? array->size - 1 : 0;
    *key = array->entries[position].string_key;
    *key_length = array->entries[position].string_length;
    return 1;
}

int32_t llg_assoc_first_string(const llg_assoc_t* a, const uint8_t** key,
                           size_t* length) {
    return llg_assoc_string_endpoint(a, 0, key, length);
}
int32_t llg_assoc_last_string(const llg_assoc_t* a, const uint8_t** key,
                          size_t* length) {
    return llg_assoc_string_endpoint(a, 1, key, length);
}

int32_t llg_assoc_next_string(const llg_assoc_t* array, const void* current,
                          size_t current_length, const uint8_t** key,
                          size_t* key_length) {
    llg_check_string_key(array, current, current_length);
    int32_t found;
    size_t position = llg_assoc_string_position(array, current, current_length,
                                                &found);
    if (found) ++position;
    if (position >= array->size) return 0;
    *key = array->entries[position].string_key;
    *key_length = array->entries[position].string_length;
    return 1;
}

int32_t llg_assoc_prev_string(const llg_assoc_t* array, const void* current,
                          size_t current_length, const uint8_t** key,
                          size_t* key_length) {
    llg_check_string_key(array, current, current_length);
    int32_t found;
    size_t position = llg_assoc_string_position(array, current, current_length,
                                                &found);
    if (position == 0) return 0;
    --position;
    *key = array->entries[position].string_key;
    *key_length = array->entries[position].string_length;
    return 1;
}

void llg_assoc_copy(llg_assoc_t* dst, const llg_assoc_t* src) {
    if (dst == src) return;
    if (dst->key_kind != src->key_kind || dst->key_width != src->key_width ||
        dst->key_signed != src->key_signed ||
        dst->key_two_state != src->key_two_state)
        llg_container_fatal("incompatible associative-array index types");

    llg_assoc_entry_t* entries = llg_alloc_items(src->size, sizeof(*entries));
    if (src->size) memset(entries, 0, src->size * sizeof(*entries));
    for (size_t i = 0; i < src->size; ++i) {
        entries[i].integral_key = sv4_clone(&src->entries[i].integral_key);
        entries[i].value = llg_element_assign(
            src->entries[i].value, dst->element_width, dst->element_signed,
            dst->element_two_state);
        entries[i].string_length = src->entries[i].string_length;
        if (src->entries[i].string_length) {
            entries[i].string_key = llg_alloc_items(
                src->entries[i].string_length, 1);
            memcpy(entries[i].string_key, src->entries[i].string_key,
                   src->entries[i].string_length);
        }
    }
    sv4_t default_value = llg_element_assign(
        src->default_value, dst->element_width, dst->element_signed,
        dst->element_two_state);

    int32_t shape_changed = dst->size != src->size;
    int32_t contents_changed = shape_changed;
    if (!sv4_same(dst->default_value, default_value) ||
        dst->has_default_value != src->has_default_value)
        contents_changed = 1;
    if (!contents_changed) {
        for (size_t i = 0; i < src->size; ++i) {
            int32_t key_changed;
            if (src->key_kind == LLG_ASSOC_INTEGRAL) {
                key_changed = !sv4_same(dst->entries[i].integral_key,
                                        src->entries[i].integral_key);
            } else {
                key_changed = dst->entries[i].string_length !=
                                  src->entries[i].string_length ||
                              (src->entries[i].string_length &&
                               memcmp(dst->entries[i].string_key,
                                      src->entries[i].string_key,
                                      src->entries[i].string_length) != 0);
            }
            if (key_changed) {
                shape_changed = 1;
                contents_changed = 1;
                break;
            }
            if (!sv4_same(dst->entries[i].value, entries[i].value)) {
                contents_changed = 1;
                break;
            }
        }
    }
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents_dependency = dst->contents_dependency;
    sv4_t* shape_dependency = dst->shape_dependency;

    dst->notify = NULL;
    llg_assoc_delete(dst);
    dst->notify = notify;
    free(dst->entries);
    dst->entries = entries;
    dst->size = src->size;
    dst->capacity = src->size;
    sv4_move(&dst->default_value, &default_value);
    dst->has_default_value = src->has_default_value;
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

/* Key order of two entries of associative arrays of one index type. */
static int32_t llg_assoc_entry_compare(uint8_t key_kind, uint8_t key_class,
                                   sv4_t a_integral,
                                   const uint8_t* a_string,
                                   size_t a_length, sv4_t b_integral,
                                   const uint8_t* b_string,
                                   size_t b_length) {
    if (key_class) {
        uint64_t a = llg_class_key_order(a_integral);
        uint64_t b = llg_class_key_order(b_integral);
        return a < b ? -1 : a > b;
    }
    return key_kind == LLG_ASSOC_INTEGRAL
        ? llg_integral_compare(a_integral, b_integral)
        : llg_assoc_string_compare(a_string, a_length, b_string, b_length);
}

static void llg_assoc_key_clone(sv4_t* integral, uint8_t** string,
                                size_t* length, sv4_t src_integral,
                                const uint8_t* src_string,
                                size_t src_length) {
    *integral = sv4_clone(&src_integral);
    *length = src_length;
    *string = NULL;
    if (src_length) {
        *string = llg_alloc_items(src_length, 1);
        memcpy(*string, src_string, src_length);
    }
}

static int32_t llg_assoc_same_index_type(const llg_assoc_t* a,
                                     const llg_assoc_t* b) {
    return a->key_kind == b->key_kind && a->key_width == b->key_width &&
           a->key_signed == b->key_signed &&
           a->key_two_state == b->key_two_state;
}

/* SV 11.4.11 merge of associative arrays: the result has the union of the
 * keys (both arrays are sorted by key, so one linear pass); a key in both
 * keeps a known-equal value, every other key takes the element default. An
 * explicit default survives only when both arrays have one. */
void llg_assoc_merge(llg_assoc_t* dst, const llg_assoc_t* a,
                     const llg_assoc_t* b) {
    if (!llg_assoc_same_index_type(dst, a) || !llg_assoc_same_index_type(dst, b))
        llg_container_fatal("incompatible associative-array index types");
    llg_assoc_t merged;
    if (dst->key_kind == LLG_ASSOC_INTEGRAL)
        llg_assoc_init_integral(&merged, dst->element_width,
                                dst->element_signed, dst->element_two_state,
                                dst->key_width, dst->key_signed,
                                dst->key_two_state);
    else
        llg_assoc_init_string(&merged, dst->element_width, dst->element_signed,
                              dst->element_two_state);
    merged.key_class = dst->key_class;
    if (a->size > SIZE_MAX - b->size)
        llg_container_fatal("associative-array size overflow");
    llg_assoc_reserve(&merged, a->size + b->size);
    size_t i = 0, j = 0;
    while (i < a->size || j < b->size) {
        const llg_assoc_entry_t* left = i < a->size ? &a->entries[i] : NULL;
        const llg_assoc_entry_t* right = j < b->size ? &b->entries[j] : NULL;
        int32_t cmp = !left ? 1
            : !right ? -1
            : llg_assoc_entry_compare(dst->key_kind, dst->key_class, left->integral_key,
                                      left->string_key, left->string_length,
                                      right->integral_key, right->string_key,
                                      right->string_length);
        const llg_assoc_entry_t* key = cmp <= 0 ? left : right;
        llg_assoc_entry_t* entry = &merged.entries[merged.size++];
        memset(entry, 0, sizeof(*entry));
        llg_assoc_key_clone(&entry->integral_key, &entry->string_key,
                            &entry->string_length, key->integral_key,
                            key->string_key, key->string_length);
        entry->value = llg_element_merge(
            cmp == 0 ? &left->value : NULL, cmp == 0 ? &right->value : NULL,
            dst->element_width, dst->element_signed, dst->element_two_state);
        if (cmp <= 0) ++i;
        if (cmp >= 0) ++j;
    }
    if (a->has_default_value && b->has_default_value) {
        sv4_t value = llg_element_merge(
            &a->default_value, &b->default_value, dst->element_width,
            dst->element_signed, dst->element_two_state);
        sv4_move(&merged.default_value, &value);
        merged.has_default_value = 1;
    }
    llg_assoc_copy(dst, &merged);
    llg_assoc_destroy(&merged);
}
