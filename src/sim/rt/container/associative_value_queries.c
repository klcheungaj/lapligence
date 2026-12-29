
int32_t llg_assoc_value_exists_integral(const llg_assoc_value_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_value_normalize_key(array, key, &normalized)) return 0;
    int32_t found = llg_assoc_value_find_integral(array, normalized) != NULL;
    sv4_destroy(&normalized);
    return found;
}

/* Remove the entry of `key`; returns the change to notify. */
static int32_t llg_assoc_value_remove(llg_assoc_value_t* array,
                                      const llg_assoc_key_t* key) {
    llg_assoc_value_entry_t* entry = llg_assoc_value_find(array, key);
    if (!entry) return 0;
    llg_native_refs_assoc_removed(&array->references, entry);
    llg_assoc_value_entry_t removed;
    (void)llg_assoc_tree_remove(&array->entries, sizeof(removed),
                                llg_assoc_value_order(array), key, &removed);
    llg_assoc_key_destroy(&removed.key, llg_assoc_value_order(array));
    llg_value_drop(&removed.value);
    llg_assoc_value_invalidate_refs(array);
    return LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE;
}

int32_t llg_assoc_value_delete_integral(llg_assoc_value_t* array, sv4_t key) {
    sv4_t normalized = SV4_EMPTY;
    if (!llg_assoc_value_normalize_key(array, key, &normalized)) return 0;
    llg_assoc_key_t probe = llg_assoc_integral_probe(normalized);
    int32_t change = llg_assoc_value_remove(array, &probe);
    sv4_destroy(&normalized);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return change != 0;
}

static void llg_assoc_value_set_default_source(llg_assoc_value_t* array,
                                               const llg_value_t* source, int32_t* change) {
    int32_t changed = !array->has_default_value ||
                  !llg_value_equal(&array->default_value, source);
    if (changed)
        llg_value_copy(&array->default_value, array->element, source);
    array->has_default_value = 1;
    *change |= changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0;
}

llg_value_t* llg_assoc_value_default_slot(llg_assoc_value_t* array) {
    array->has_default_value = 1;
    return &array->default_value;
}

void llg_assoc_value_set_default(llg_assoc_value_t* array, sv4_t value) {
    int32_t change = 0;
    llg_value_t source = llg_assoc_value_packed_source(array, value);
    llg_assoc_value_set_default_source(array, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
}

void llg_assoc_value_set_default_real(llg_assoc_value_t* array, double value) {
    int32_t change = 0;
    llg_value_t source = llg_value_from_real(array->element, value);
    llg_assoc_value_set_default_source(array, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
}

void llg_assoc_value_set_default_string(llg_assoc_value_t* array,
                                        llg_string_t value) {
    int32_t change = 0;
    llg_value_t source = llg_value_from_string(array->element, value);
    llg_assoc_value_set_default_source(array, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
}

void llg_assoc_value_set_default_chandle(llg_assoc_value_t* array, void* value) {
    int32_t change = 0;
    llg_value_t source = llg_value_from_chandle(array->element, value);
    llg_assoc_value_set_default_source(array, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
}

void llg_assoc_value_reset_default(llg_assoc_value_t* array) {
    llg_value_t source = {0};
    llg_value_default(&source, array->element);
    int32_t changed = array->has_default_value ||
                  !llg_value_equal(&array->default_value, &source);
    if (changed) llg_value_copy(&array->default_value, array->element, &source);
    array->has_default_value = 0;
    llg_value_drop(&source);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
}

static int32_t llg_assoc_value_integral_traversal(
    const llg_assoc_value_t* array, sv4_t* key, int32_t direction, int32_t endpoint) {
    llg_assoc_value_check_kind(array, LLG_ASSOC_INTEGRAL);
    if (!array->key_width)
        llg_container_fatal("wildcard associative-array traversal is illegal");
    if (!array->entries.size) return 0;
    const llg_assoc_value_entry_t* entry;
    if (endpoint) {
        llg_assoc_iter_t iter;
        entry = direction > 0
            ? llg_assoc_tree_first(&array->entries, sizeof(*entry), &iter)
            : llg_assoc_tree_last(&array->entries, sizeof(*entry), &iter);
    } else {
        sv4_t normalized = SV4_EMPTY;
        if (!llg_assoc_value_normalize_key(array, *key, &normalized)) return 0;
        llg_assoc_key_t probe = llg_assoc_integral_probe(normalized);
        entry = llg_assoc_tree_neighbor(&array->entries, sizeof(*entry),
                                        llg_assoc_value_order(array), &probe,
                                        direction);
        sv4_destroy(&normalized);
    }
    if (!entry) return 0;
    sv4_copy(key, &entry->key.integral);
    return 1;
}

int32_t llg_assoc_value_first_integral(const llg_assoc_value_t* a, sv4_t* key) {
    return llg_assoc_value_integral_traversal(a, key, 1, 1);
}
int32_t llg_assoc_value_last_integral(const llg_assoc_value_t* a, sv4_t* key) {
    return llg_assoc_value_integral_traversal(a, key, -1, 1);
}
int32_t llg_assoc_value_next_integral(const llg_assoc_value_t* a, sv4_t* key) {
    return llg_assoc_value_integral_traversal(a, key, 1, 0);
}
int32_t llg_assoc_value_prev_integral(const llg_assoc_value_t* a, sv4_t* key) {
    return llg_assoc_value_integral_traversal(a, key, -1, 0);
}

llg_value_t* llg_assoc_value_read_string(llg_assoc_value_t* array,
                                         const void* key, size_t length) {
    if (!array || array->key_kind != LLG_ASSOC_STRING) return NULL;
    llg_assoc_value_entry_t* entry = llg_assoc_value_find_string(array, key, length);
    if (entry) return &entry->value;
    llg_assoc_read_miss(1, array->has_default_value);
    return &array->default_value;
}

static void llg_assoc_value_check_string_key(const llg_assoc_value_t* array,
                                             const void* key,
                                             size_t key_length) {
    llg_assoc_value_check_kind(array, LLG_ASSOC_STRING);
    if (!key && key_length)
        llg_container_fatal("null recursive associative-array string key");
}

llg_string_t llg_assoc_value_get_string(const llg_assoc_value_t* array,
                                        const void* key, size_t key_length) {
    llg_assoc_value_check_string_key(array, key, key_length);
    const llg_assoc_value_entry_t* entry =
        llg_assoc_value_find_string(array, key, key_length);
    if (entry && entry->value.desc->kind == LLG_VALUE_STRING)
        return llg_string_clone(&entry->value.value.string);
    llg_assoc_read_miss(1, array->has_default_value);
    return array->default_value.desc &&
                   array->default_value.desc->kind == LLG_VALUE_STRING
        ? llg_string_clone(&array->default_value.value.string)
        : (llg_string_t){0};
}

double llg_assoc_value_get_string_real(const llg_assoc_value_t* array,
                                       const void* key, size_t key_length) {
    llg_assoc_value_check_string_key(array, key, key_length);
    const llg_assoc_value_entry_t* entry =
        llg_assoc_value_find_string(array, key, key_length);
    if (entry && entry->value.desc->kind == LLG_VALUE_REAL)
        return entry->value.value.real;
    llg_assoc_read_miss(1, array->has_default_value);
    return array->default_value.desc &&
                   array->default_value.desc->kind == LLG_VALUE_REAL
        ? array->default_value.value.real
        : 0.0;
}

llg_string_t llg_assoc_value_get_string_string(const llg_assoc_value_t* array,
                                               const void* key,
                                               size_t key_length) {
    return llg_assoc_value_get_string(array, key, key_length);
}

void* llg_assoc_value_get_string_chandle(const llg_assoc_value_t* array,
                                         const void* key, size_t key_length) {
    llg_assoc_value_check_string_key(array, key, key_length);
    const llg_assoc_value_entry_t* entry =
        llg_assoc_value_find_string(array, key, key_length);
    if (entry && llg_value_is_handle_kind(entry->value.desc))
        return entry->value.value.handle;
    llg_assoc_read_miss(1, array->has_default_value);
    return array->default_value.desc &&
                   llg_value_is_handle_kind(array->default_value.desc)
        ? array->default_value.value.handle
        : NULL;
}

int32_t llg_assoc_value_set_string(llg_assoc_value_t* array, const void* key,
                               size_t key_length, sv4_t value) {
    int32_t change = 0;
    llg_assoc_value_check_string_key(array, key, key_length);
    llg_value_t source = llg_assoc_value_packed_source(array, value);
    int32_t result = llg_assoc_value_set_string_source(array, key, key_length, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result;
}

int32_t llg_assoc_value_set_string_real(llg_assoc_value_t* array, const void* key,
                                    size_t key_length, double value) {
    int32_t change = 0;
    llg_assoc_value_check_string_key(array, key, key_length);
    llg_value_t source = llg_value_from_real(array->element, value);
    int32_t result = llg_assoc_value_set_string_source(array, key, key_length, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result;
}

int32_t llg_assoc_value_set_string_string(llg_assoc_value_t* array, const void* key,
                                      size_t key_length, llg_string_t value) {
    int32_t change = 0;
    llg_assoc_value_check_string_key(array, key, key_length);
    llg_value_t source = llg_value_from_string(array->element, value);
    int32_t result = llg_assoc_value_set_string_source(array, key, key_length, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result;
}

int32_t llg_assoc_value_set_string_chandle(llg_assoc_value_t* array, const void* key,
                                       size_t key_length, void* value) {
    int32_t change = 0;
    llg_assoc_value_check_string_key(array, key, key_length);
    llg_value_t source = llg_value_from_chandle(array->element, value);
    int32_t result = llg_assoc_value_set_string_source(array, key, key_length, &source, &change);
    llg_value_drop(&source);
    /* No temporary owner may remain live across the callback. */
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result;
}

int32_t llg_assoc_value_exists_string(const llg_assoc_value_t* array,
                                  const void* key, size_t key_length) {
    llg_assoc_value_check_string_key(array, key, key_length);
    return llg_assoc_value_find_string(array, key, key_length) != NULL;
}

int32_t llg_assoc_value_delete_string(llg_assoc_value_t* array, const void* key,
                                  size_t key_length) {
    llg_assoc_value_check_string_key(array, key, key_length);
    llg_assoc_key_t probe = llg_assoc_string_probe(key, key_length);
    int32_t change = llg_assoc_value_remove(array, &probe);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return change != 0;
}

static int32_t llg_assoc_value_string_result(const llg_assoc_value_entry_t* entry,
                                             const uint8_t** key,
                                             size_t* key_length) {
    if (!entry) return 0;
    *key = entry->key.string;
    *key_length = entry->key.length;
    return 1;
}

int32_t llg_assoc_value_first_string(const llg_assoc_value_t* array,
                                 const uint8_t** key, size_t* key_length) {
    llg_assoc_value_check_kind(array, LLG_ASSOC_STRING);
    llg_assoc_iter_t iter;
    return llg_assoc_value_string_result(llg_assoc_value_first_entry(array, &iter),
                                         key, key_length);
}
int32_t llg_assoc_value_last_string(const llg_assoc_value_t* array,
                                const uint8_t** key, size_t* key_length) {
    llg_assoc_value_check_kind(array, LLG_ASSOC_STRING);
    llg_assoc_iter_t iter;
    return llg_assoc_value_string_result(
        llg_assoc_tree_last(&array->entries, sizeof(llg_assoc_value_entry_t), &iter),
        key, key_length);
}

static int32_t llg_assoc_value_string_neighbor(const llg_assoc_value_t* array,
                                               const void* current,
                                               size_t current_length,
                                               int32_t direction,
                                               const uint8_t** key,
                                               size_t* key_length) {
    llg_assoc_value_check_string_key(array, current, current_length);
    llg_assoc_key_t probe = llg_assoc_string_probe(current, current_length);
    return llg_assoc_value_string_result(
        llg_assoc_tree_neighbor(&array->entries, sizeof(llg_assoc_value_entry_t),
                                llg_assoc_value_order(array), &probe, direction),
        key, key_length);
}

int32_t llg_assoc_value_next_string(const llg_assoc_value_t* array,
                                const void* current, size_t current_length,
                                const uint8_t** key, size_t* key_length) {
    return llg_assoc_value_string_neighbor(array, current, current_length, 1, key,
                                           key_length);
}
int32_t llg_assoc_value_prev_string(const llg_assoc_value_t* array,
                                const void* current, size_t current_length,
                                const uint8_t** key, size_t* key_length) {
    return llg_assoc_value_string_neighbor(array, current, current_length, -1, key,
                                           key_length);
}

void llg_assoc_value_copy_default(llg_assoc_value_t* dst,
                                  const llg_assoc_value_t* src) {
    if (dst == src) return;
    if (!src || !llg_value_desc_compatible(dst->element, src->element))
        llg_container_fatal("incompatible associative-array default types");
    int32_t changed = dst->has_default_value != src->has_default_value ||
        !llg_value_equal_after_conversion(&dst->default_value, dst->element,
                                          &src->default_value);
    if (changed)
        llg_value_copy(&dst->default_value, dst->element, &src->default_value);
    dst->has_default_value = src->has_default_value;
    llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
}

void llg_assoc_value_copy(llg_assoc_value_t* dst,
                          const llg_assoc_value_t* src) {
    if (dst == src) return;
    if (!src || !llg_value_desc_compatible(dst->element, src->element) ||
        dst->key_kind != src->key_kind || dst->key_width != src->key_width ||
        dst->key_signed != src->key_signed ||
        dst->key_two_state != src->key_two_state)
        llg_container_fatal("incompatible recursive associative-array types");
    int32_t shape_changed = dst->entries.size != src->entries.size;
    int32_t contents_changed = shape_changed ||
        dst->has_default_value != src->has_default_value ||
        !llg_value_equal_after_conversion(&dst->default_value, dst->element,
                                          &src->default_value);
    llg_assoc_iter_t di, si;
    const llg_assoc_value_entry_t* old = llg_assoc_value_first_entry(dst, &di);
    const llg_assoc_value_entry_t* from = llg_assoc_value_first_entry(src, &si);
    for (; !contents_changed && old && from;
         old = llg_assoc_iter_next(&di), from = llg_assoc_iter_next(&si)) {
        int32_t key_changed;
        if (src->key_kind == LLG_ASSOC_INTEGRAL) {
            key_changed = !sv4_same(old->key.integral, from->key.integral);
        } else {
            key_changed = old->key.length != from->key.length ||
                (from->key.length &&
                 memcmp(old->key.string, from->key.string, from->key.length) != 0);
        }
        if (key_changed ||
            !llg_value_equal_after_conversion(&old->value, dst->element,
                                              &from->value)) {
            contents_changed = 1;
            if (key_changed) shape_changed = 1;
        }
    }
    uint8_t order = llg_assoc_value_order(dst);
    llg_assoc_tree_t entries = {NULL, 0, 0};
    for (from = llg_assoc_value_first_entry(src, &si); from;
         from = llg_assoc_iter_next(&si)) {
        llg_assoc_value_entry_t* entry =
            llg_assoc_tree_append(&entries, sizeof(*entry), order, &from->key);
        llg_value_copy(&entry->value, dst->element, &from->value);
    }
    llg_value_t default_value = {0};
    llg_value_copy(&default_value, dst->element, &src->default_value);
    llg_container_notify_fn notify = dst->notify;
    sv4_t* contents_dependency = dst->contents_dependency;
    sv4_t* shape_dependency = dst->shape_dependency;
    dst->notify = NULL;
    llg_assoc_value_delete(dst);
    dst->notify = notify;
    llg_value_drop(&dst->default_value);
    dst->entries = entries;
    dst->default_value = default_value;
    dst->has_default_value = src->has_default_value;
    llg_assoc_value_invalidate_refs(dst);
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

static int32_t llg_assoc_value_same_index_type(const llg_assoc_value_t* a,
                                           const llg_assoc_value_t* b) {
    return llg_value_desc_compatible(a->element, b->element) &&
           a->key_kind == b->key_kind && a->key_width == b->key_width &&
           a->key_signed == b->key_signed &&
           a->key_two_state == b->key_two_state;
}

/* `llg_assoc_merge` for recursive elements: a key in both arrays merges its
 * values leaf by leaf (`llg_value_merge`). */
void llg_assoc_value_merge(llg_assoc_value_t* dst, const llg_assoc_value_t* a,
                           const llg_assoc_value_t* b) {
    if (!llg_assoc_value_same_index_type(dst, a) ||
        !llg_assoc_value_same_index_type(dst, b))
        llg_container_fatal("incompatible recursive associative-array types");
    llg_assoc_value_t merged;
    if (dst->key_kind == LLG_ASSOC_INTEGRAL)
        llg_assoc_value_init_integral(&merged, dst->element, dst->key_width,
                                      dst->key_signed, dst->key_two_state);
    else
        llg_assoc_value_init_string(&merged, dst->element);
    merged.key_class = dst->key_class;
    uint8_t order = llg_assoc_value_order(dst);
    llg_assoc_iter_t ai, bi;
    const llg_assoc_value_entry_t* left = llg_assoc_value_first_entry(a, &ai);
    const llg_assoc_value_entry_t* right = llg_assoc_value_first_entry(b, &bi);
    while (left || right) {
        int32_t cmp = !left ? 1
            : !right ? -1
            : llg_assoc_key_compare(order, &left->key, &right->key);
        const llg_assoc_value_entry_t* key = cmp <= 0 ? left : right;
        llg_assoc_value_entry_t* entry =
            llg_assoc_tree_append(&merged.entries, sizeof(*entry), order, &key->key);
        if (cmp == 0)
            llg_value_merge(&entry->value, dst->element, &left->value,
                            &right->value);
        else
            llg_value_merge_present(&entry->value, dst->element, &key->value);
        if (cmp <= 0) left = llg_assoc_iter_next(&ai);
        if (cmp >= 0) right = llg_assoc_iter_next(&bi);
    }
    if (a->has_default_value && b->has_default_value) {
        llg_value_drop(&merged.default_value);
        llg_value_merge(&merged.default_value, dst->element, &a->default_value,
                        &b->default_value);
        merged.has_default_value = 1;
    }
    llg_assoc_value_copy(dst, &merged);
    llg_assoc_value_destroy(&merged);
}
