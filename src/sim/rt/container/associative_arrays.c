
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

/* The order and borrowed probe keys of an llg_assoc_t (llg_assoc_tree_t). */
static uint8_t llg_assoc_order(const llg_assoc_t* array) {
    return llg_assoc_order_of(array->key_kind, array->key_class);
}

static llg_assoc_key_t llg_assoc_integral_probe(sv4_t key) {
    llg_assoc_key_t probe;
    probe.integral = key;
    return probe;
}

static llg_assoc_key_t llg_assoc_string_probe(const void* key, size_t length) {
    llg_assoc_key_t probe;
    probe.string = (uint8_t*)(uintptr_t)key;
    probe.length = length;
    return probe;
}

static llg_assoc_entry_t* llg_assoc_find(const llg_assoc_t* array,
                                         const llg_assoc_key_t* key) {
    return llg_assoc_tree_find(&array->entries, sizeof(llg_assoc_entry_t),
                               llg_assoc_order(array), key);
}

static llg_assoc_entry_t* llg_assoc_first_entry(const llg_assoc_t* array,
                                                llg_assoc_iter_t* iter) {
    return llg_assoc_tree_first(&array->entries, sizeof(llg_assoc_entry_t), iter);
}

static const llg_assoc_entry_t* llg_assoc_entry_at(const llg_assoc_t* array,
                                                   size_t position) {
    return llg_assoc_tree_at(&array->entries, sizeof(llg_assoc_entry_t), position);
}

/* Destroy every entry and free the tree. */
static void llg_assoc_entries_clear(llg_assoc_tree_t* entries, uint8_t order) {
    llg_assoc_iter_t iter;
    for (llg_assoc_entry_t* entry =
             llg_assoc_tree_first(entries, sizeof(*entry), &iter);
         entry; entry = llg_assoc_iter_next(&iter)) {
        llg_assoc_key_destroy(&entry->key, order);
        sv4_destroy(&entry->value);
    }
    llg_assoc_tree_clear(entries, order);
}

void llg_assoc_delete(llg_assoc_t* array) {
    llg_assoc_outdate_references(array, NULL);
    int32_t changed = array->entries.size != 0;
    llg_assoc_entries_clear(&array->entries, llg_assoc_order(array));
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
    sv4_destroy(&array->default_value);
    memset(array, 0, sizeof(*array));
}

size_t llg_assoc_count(const llg_assoc_t* array) { return array->entries.size; }

sv4_t llg_assoc_value_at(const llg_assoc_t* array, size_t index) {
    const llg_assoc_entry_t* entry =
        array ? llg_assoc_tree_at(&array->entries, sizeof(*entry), index) : NULL;
    if (!entry) return SV4_C(0, 1);
    return sv4_clone(&entry->value);
}

sv4_t llg_assoc_reduce(const llg_assoc_t* array, int32_t operation) {
    sv4_t result = llg_reduce_identity(array->element_width,
                                       array->element_signed, operation);
    llg_assoc_iter_t iter;
    for (const llg_assoc_entry_t* entry = llg_assoc_first_entry(array, &iter); entry;
         entry = llg_assoc_iter_next(&iter))
        sv4_replace(&result, llg_reduce_step(result, entry->value, operation));
    return result;
}

sv4_t llg_assoc_reduce_with(const llg_assoc_t* array, int32_t operation,
                            uint32_t result_width, int8_t result_signed,
                            int32_t result_two_state, llg_container_eval_fn eval,
                            void* context) {
    llg_check_element_type(result_width);
    sv4_t result = llg_reduce_identity(result_width, result_signed, operation);
    llg_assoc_iter_t iter;
    for (const llg_assoc_entry_t* entry = llg_assoc_first_entry(array, &iter); entry;
         entry = llg_assoc_iter_next(&iter)) {
        sv4_t index = array->key_kind == LLG_ASSOC_INTEGRAL
            ? sv4_clone(&entry->key.integral)
            : sv4_from_u64(0, 32, 1);
        sv4_t value = llg_container_eval(eval, entry->value, index, context);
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

sv4_t llg_assoc_get_integral(const llg_assoc_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    const sv4_t* result = &array->default_value;
    if (!llg_assoc_normalize_key(array, key, &normalized)) {
        llg_assoc_read_miss(0, array->has_default_value);
    } else {
        llg_assoc_key_t probe = llg_assoc_integral_probe(normalized);
        const llg_assoc_entry_t* entry = llg_assoc_find(array, &probe);
        if (entry) result = &entry->value;
        else llg_assoc_read_miss(1, array->has_default_value);
    }
    sv4_destroy(&normalized);
    return sv4_clone(result);
}

/* Store `value` (assigned to the element type) at the entry of `key`, making
 * the entry when absent; returns the change to notify. */
static int32_t llg_assoc_store(llg_assoc_t* array, const llg_assoc_key_t* key,
                               sv4_t value) {
    sv4_t assigned = llg_element_assign(
        value, array->element_width, array->element_signed,
        array->element_two_state);
    int32_t inserted;
    llg_assoc_entry_t* entry = llg_assoc_tree_insert(
        &array->entries, sizeof(*entry), llg_assoc_order(array), key, &inserted);
    int32_t contents_changed = inserted || !sv4_same(entry->value, assigned);
    sv4_move(&entry->value, &assigned);
    return (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
           (inserted ? LLG_CONTAINER_CHANGED_SHAPE : 0);
}

int32_t llg_assoc_set_integral(llg_assoc_t* array, sv4_t key, sv4_t value) {
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_normalize_key(array, key, &normalized)) {
        llg_invalid_key_access("associative-array write", "invalid associative-array integral key write");
        return 0;
    }
    llg_assoc_key_t probe = llg_assoc_integral_probe(normalized);
    int32_t change = llg_assoc_store(array, &probe, value);
    sv4_destroy(&normalized);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return 1;
}

int32_t llg_assoc_exists_integral(const llg_assoc_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_normalize_key(array, key, &normalized)) return 0;
    llg_assoc_key_t probe = llg_assoc_integral_probe(normalized);
    int32_t found = llg_assoc_find(array, &probe) != NULL;
    sv4_destroy(&normalized);
    return found;
}

/* Remove the entry of `key` and notify; zero when there is none. */
static int32_t llg_assoc_remove(llg_assoc_t* array, const llg_assoc_key_t* key) {
    llg_assoc_entry_t* entry = llg_assoc_find(array, key);
    if (!entry) return 0;
    llg_assoc_outdate_references(array, entry);
    llg_assoc_entry_t removed;
    (void)llg_assoc_tree_remove(&array->entries, sizeof(removed),
                                llg_assoc_order(array), key, &removed);
    llg_assoc_key_destroy(&removed.key, llg_assoc_order(array));
    sv4_destroy(&removed.value);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
    return 1;
}

int32_t llg_assoc_delete_integral(llg_assoc_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_normalize_key(array, key, &normalized)) return 0;
    llg_assoc_key_t probe = llg_assoc_integral_probe(normalized);
    int32_t removed = llg_assoc_remove(array, &probe);
    sv4_destroy(&normalized);
    return removed;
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
    if (!array->entries.size) return 0;
    const llg_assoc_entry_t* entry;
    if (endpoint) {
        llg_assoc_iter_t iter;
        entry = direction > 0
            ? llg_assoc_tree_first(&array->entries, sizeof(*entry), &iter)
            : llg_assoc_tree_last(&array->entries, sizeof(*entry), &iter);
    } else {
        sv4_t normalized = SV4_EMPTY;
        if (!llg_assoc_normalize_key(array, *key, &normalized)) return 0;
        llg_assoc_key_t probe = llg_assoc_integral_probe(normalized);
        entry = llg_assoc_tree_neighbor(&array->entries, sizeof(*entry),
                                        llg_assoc_order(array), &probe, direction);
        sv4_destroy(&normalized);
    }
    if (!entry) return 0;
    sv4_copy(key, &entry->key.integral);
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

static void llg_check_string_key(const llg_assoc_t* array, const void* key,
                                 size_t key_length) {
    llg_assoc_check_kind(array, LLG_ASSOC_STRING);
    if (!key && key_length)
        llg_container_fatal("null associative-array string key");
}

sv4_t llg_assoc_get_string(const llg_assoc_t* array, const void* key,
                           size_t key_length) {
    llg_check_string_key(array, key, key_length);
    llg_assoc_key_t probe = llg_assoc_string_probe(key, key_length);
    const llg_assoc_entry_t* entry = llg_assoc_find(array, &probe);
    if (entry) return sv4_clone(&entry->value);
    llg_assoc_read_miss(1, array->has_default_value);
    return sv4_clone(&array->default_value);
}

int32_t llg_assoc_set_string(llg_assoc_t* array, const void* key, size_t key_length,
                         sv4_t value) {
    llg_check_string_key(array, key, key_length);
    llg_assoc_key_t probe = llg_assoc_string_probe(key, key_length);
    int32_t change = llg_assoc_store(array, &probe, value);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return 1;
}

int32_t llg_assoc_exists_string(const llg_assoc_t* array, const void* key,
                            size_t key_length) {
    llg_check_string_key(array, key, key_length);
    llg_assoc_key_t probe = llg_assoc_string_probe(key, key_length);
    return llg_assoc_find(array, &probe) != NULL;
}

int32_t llg_assoc_delete_string(llg_assoc_t* array, const void* key,
                            size_t key_length) {
    llg_check_string_key(array, key, key_length);
    llg_assoc_key_t probe = llg_assoc_string_probe(key, key_length);
    return llg_assoc_remove(array, &probe);
}

static int32_t llg_assoc_string_result(const llg_assoc_entry_t* entry,
                                       const uint8_t** key, size_t* key_length) {
    if (!entry) return 0;
    *key = entry->key.string;
    *key_length = entry->key.length;
    return 1;
}

int32_t llg_assoc_first_string(const llg_assoc_t* a, const uint8_t** key,
                           size_t* length) {
    llg_assoc_check_kind(a, LLG_ASSOC_STRING);
    llg_assoc_iter_t iter;
    return llg_assoc_string_result(llg_assoc_first_entry(a, &iter), key, length);
}
int32_t llg_assoc_last_string(const llg_assoc_t* a, const uint8_t** key,
                          size_t* length) {
    llg_assoc_check_kind(a, LLG_ASSOC_STRING);
    llg_assoc_iter_t iter;
    return llg_assoc_string_result(
        llg_assoc_tree_last(&a->entries, sizeof(llg_assoc_entry_t), &iter), key, length);
}

static int32_t llg_assoc_string_neighbor(const llg_assoc_t* array, const void* current,
                                         size_t current_length, int32_t direction,
                                         const uint8_t** key, size_t* key_length) {
    llg_check_string_key(array, current, current_length);
    llg_assoc_key_t probe = llg_assoc_string_probe(current, current_length);
    return llg_assoc_string_result(
        llg_assoc_tree_neighbor(&array->entries, sizeof(llg_assoc_entry_t),
                                llg_assoc_order(array), &probe, direction),
        key, key_length);
}

int32_t llg_assoc_next_string(const llg_assoc_t* array, const void* current,
                          size_t current_length, const uint8_t** key,
                          size_t* key_length) {
    return llg_assoc_string_neighbor(array, current, current_length, 1, key,
                                     key_length);
}

int32_t llg_assoc_prev_string(const llg_assoc_t* array, const void* current,
                          size_t current_length, const uint8_t** key,
                          size_t* key_length) {
    return llg_assoc_string_neighbor(array, current, current_length, -1, key,
                                     key_length);
}

/* Flag a difference in the keys (shape and contents) or the elements
 * (contents) of two trees of one index type. */
static void llg_assoc_entries_compare(const llg_assoc_tree_t* a, const llg_assoc_tree_t* b,
                                      uint8_t order, int32_t* shape_changed,
                                      int32_t* contents_changed) {
    if (a->size != b->size) {
        *shape_changed = *contents_changed = 1;
        return;
    }
    llg_assoc_iter_t ai, bi;
    const llg_assoc_entry_t* x = llg_assoc_tree_first(a, sizeof(*x), &ai);
    const llg_assoc_entry_t* y = llg_assoc_tree_first(b, sizeof(*y), &bi);
    for (; x && y; x = llg_assoc_iter_next(&ai), y = llg_assoc_iter_next(&bi)) {
        int32_t key_changed = order != LLG_ASSOC_ORDER_STRING
            ? !sv4_same(x->key.integral, y->key.integral)
            : x->key.length != y->key.length ||
                  (x->key.length && memcmp(x->key.string, y->key.string, x->key.length) != 0);
        if (key_changed) {
            *shape_changed = *contents_changed = 1;
            return;
        }
        if (!sv4_same(x->value, y->value)) {
            *contents_changed = 1;
            return;
        }
    }
}

void llg_assoc_copy(llg_assoc_t* dst, const llg_assoc_t* src) {
    if (dst == src) return;
    if (dst->key_kind != src->key_kind || dst->key_width != src->key_width ||
        dst->key_signed != src->key_signed ||
        dst->key_two_state != src->key_two_state)
        llg_container_fatal("incompatible associative-array index types");

    uint8_t order = llg_assoc_order(dst);
    llg_assoc_tree_t entries = {NULL, 0, 0};
    llg_assoc_iter_t iter;
    for (const llg_assoc_entry_t* entry = llg_assoc_first_entry(src, &iter); entry;
         entry = llg_assoc_iter_next(&iter)) {
        llg_assoc_entry_t* copy =
            llg_assoc_tree_append(&entries, sizeof(*copy), order, &entry->key);
        copy->value = llg_element_assign(entry->value, dst->element_width,
                                         dst->element_signed, dst->element_two_state);
    }
    sv4_t default_value = llg_element_assign(
        src->default_value, dst->element_width, dst->element_signed,
        dst->element_two_state);

    int32_t shape_changed = 0;
    int32_t contents_changed = 0;
    if (!sv4_same(dst->default_value, default_value) ||
        dst->has_default_value != src->has_default_value)
        contents_changed = 1;
    llg_assoc_entries_compare(&dst->entries, &entries, order, &shape_changed,
                              &contents_changed);
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents_dependency = dst->contents_dependency;
    sv4_t* shape_dependency = dst->shape_dependency;

    dst->notify = NULL;
    llg_assoc_delete(dst);
    dst->notify = notify;
    dst->entries = entries;
    sv4_move(&dst->default_value, &default_value);
    dst->has_default_value = src->has_default_value;
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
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
    uint8_t order = llg_assoc_order(dst);
    llg_assoc_iter_t ai, bi;
    const llg_assoc_entry_t* left = llg_assoc_first_entry(a, &ai);
    const llg_assoc_entry_t* right = llg_assoc_first_entry(b, &bi);
    while (left || right) {
        int32_t cmp = !left ? 1
            : !right ? -1
            : llg_assoc_key_compare(order, &left->key, &right->key);
        const llg_assoc_entry_t* key = cmp <= 0 ? left : right;
        llg_assoc_entry_t* entry =
            llg_assoc_tree_append(&merged.entries, sizeof(*entry), order, &key->key);
        entry->value = llg_element_merge(
            cmp == 0 ? &left->value : NULL, cmp == 0 ? &right->value : NULL,
            dst->element_width, dst->element_signed, dst->element_two_state);
        if (cmp <= 0) left = llg_assoc_iter_next(&ai);
        if (cmp >= 0) right = llg_assoc_iter_next(&bi);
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
