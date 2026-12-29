/* Associative arrays nested in values (see llg_nested_assoc_t). */

llg_nested_assoc_t* llg_nested_assoc_new(const llg_value_desc_t* desc) {
    llg_nested_assoc_t* nested = llg_value_try_items(1, sizeof(*nested));
    if (!nested) llg_msg_abort_allocation("container", 0, 0);
    nested->pins = 1;
    nested->desc = desc;
    const llg_value_desc_t* element = desc->element;
    int32_t string_key = desc->item_count == 1;
    int32_t class_key = desc->item_count == 2;
    if (element->kind == LLG_VALUE_PACKED) {
        if (class_key)
            llg_assoc_init_class(&nested->array.packed, element->packed_width,
                                 element->packed_signed,
                                 element->packed_two_state);
        else if (string_key)
            llg_assoc_init_string(&nested->array.packed, element->packed_width,
                                  element->packed_signed,
                                  element->packed_two_state);
        else
            llg_assoc_init_integral(&nested->array.packed,
                                    element->packed_width,
                                    element->packed_signed,
                                    element->packed_two_state,
                                    desc->packed_width, desc->packed_signed,
                                    desc->packed_two_state);
    } else if (class_key) {
        llg_assoc_value_init_class(&nested->array.values, element);
    } else if (string_key) {
        llg_assoc_value_init_string(&nested->array.values, element);
    } else {
        llg_assoc_value_init_integral(&nested->array.values, element,
                                      desc->packed_width, desc->packed_signed,
                                      desc->packed_two_state);
    }
    return nested;
}

llg_nested_assoc_t* llg_nested_assoc_clone(const llg_nested_assoc_t* source) {
    llg_nested_assoc_t* nested = llg_nested_assoc_new(source->desc);
    if (source->desc->element->kind == LLG_VALUE_PACKED)
        llg_assoc_copy(&nested->array.packed, &source->array.packed);
    else
        llg_assoc_value_copy(&nested->array.values, &source->array.values);
    return nested;
}

void llg_nested_assoc_release(llg_nested_assoc_t* nested) {
    if (--nested->pins != 0) return;
    if (nested->desc->element->kind == LLG_VALUE_PACKED)
        llg_assoc_destroy(&nested->array.packed);
    else
        llg_assoc_value_destroy(&nested->array.values);
    free(nested);
}

size_t llg_nested_assoc_size(const llg_nested_assoc_t* nested) {
    if (!nested) return 0;
    return nested->desc->element->kind == LLG_VALUE_PACKED
        ? nested->array.packed.entries.size
        : nested->array.values.entries.size;
}

static int32_t llg_nested_assoc_key_equal(const llg_assoc_key_t* left,
                                          const llg_assoc_key_t* right,
                                          int32_t string_key) {
    if (string_key)
        return left->length == right->length &&
               (left->length == 0 ||
                memcmp(left->string, right->string, left->length) == 0);
    return sv4_same(left->integral, right->integral);
}

/* Whether two arrays have the same `default:` value (SV 7.9.11), set or not;
 * null has none. */
static LLG_OUTLYING int32_t llg_nested_assoc_defaults_equal(
    const llg_nested_assoc_t* a, const llg_nested_assoc_t* b) {
    const llg_nested_assoc_t* any = a ? a : b;
    if (!any) return 1;
    if (any->desc->element->kind == LLG_VALUE_PACKED) {
        int32_t left = a && a->array.packed.has_default_value;
        int32_t right = b && b->array.packed.has_default_value;
        return left == right &&
               (!left || sv4_same(a->array.packed.default_value,
                                  b->array.packed.default_value));
    }
    int32_t left = a && a->array.values.has_default_value;
    int32_t right = b && b->array.values.has_default_value;
    return left == right &&
           (!left || llg_value_equal(&a->array.values.default_value,
                                     &b->array.values.default_value));
}

int32_t llg_nested_assoc_equal(const llg_nested_assoc_t* a,
                           const llg_nested_assoc_t* b) {
    if (a == b) return 1;
    size_t size = llg_nested_assoc_size(a);
    if (size != llg_nested_assoc_size(b) ||
        !llg_nested_assoc_defaults_equal(a, b))
        return 0;
    if (size == 0) return 1;
    llg_assoc_iter_t ai, bi;
    if (a->desc->element->kind == LLG_VALUE_PACKED) {
        const llg_assoc_entry_t* left =
            llg_assoc_tree_first(&a->array.packed.entries, sizeof(*left), &ai);
        const llg_assoc_entry_t* right =
            llg_assoc_tree_first(&b->array.packed.entries, sizeof(*right), &bi);
        for (; left; left = llg_assoc_iter_next(&ai), right = llg_assoc_iter_next(&bi)) {
            if (!llg_nested_assoc_key_equal(&left->key, &right->key,
                                            a->array.packed.key_kind == LLG_ASSOC_STRING) ||
                !sv4_same(left->value, right->value))
                return 0;
        }
        return 1;
    }
    const llg_assoc_value_entry_t* left =
        llg_assoc_tree_first(&a->array.values.entries, sizeof(*left), &ai);
    const llg_assoc_value_entry_t* right =
        llg_assoc_tree_first(&b->array.values.entries, sizeof(*right), &bi);
    for (; left; left = llg_assoc_iter_next(&ai), right = llg_assoc_iter_next(&bi)) {
        if (!llg_nested_assoc_key_equal(&left->key, &right->key,
                                        a->array.values.key_kind == LLG_ASSOC_STRING) ||
            !llg_value_equal(&left->value, &right->value))
            return 0;
    }
    return 1;
}

/* SystemVerilog equality of associative arrays (7.6, 11.4.5): the same keys
 * with equal elements. The entries are in key order. */
static int32_t llg_assoc_equality(const llg_assoc_t* a, const llg_assoc_t* b,
                                  int32_t case_equality) {
    if (a->entries.size != b->entries.size) return LLG_VALUE_UNEQUAL;
    llg_assoc_iter_t ai, bi;
    const llg_assoc_entry_t* left = llg_assoc_tree_first(&a->entries, sizeof(*left), &ai);
    const llg_assoc_entry_t* right = llg_assoc_tree_first(&b->entries, sizeof(*right), &bi);
    for (; left; left = llg_assoc_iter_next(&ai), right = llg_assoc_iter_next(&bi)) {
        if (!llg_nested_assoc_key_equal(&left->key, &right->key,
                                        a->key_kind == LLG_ASSOC_STRING))
            return LLG_VALUE_UNEQUAL;
    }
    int32_t result = LLG_VALUE_EQUAL;
    left = llg_assoc_tree_first(&a->entries, sizeof(*left), &ai);
    right = llg_assoc_tree_first(&b->entries, sizeof(*right), &bi);
    for (; left && result != LLG_VALUE_UNEQUAL;
         left = llg_assoc_iter_next(&ai), right = llg_assoc_iter_next(&bi))
        result = llg_value_equality_fold(
            result, llg_packed_equality(left->value, right->value, case_equality));
    return result;
}

static int32_t llg_assoc_value_equality(const llg_assoc_value_t* a,
                                        const llg_assoc_value_t* b,
                                        int32_t case_equality) {
    if (a->entries.size != b->entries.size) return LLG_VALUE_UNEQUAL;
    llg_assoc_iter_t ai, bi;
    const llg_assoc_value_entry_t* left =
        llg_assoc_tree_first(&a->entries, sizeof(*left), &ai);
    const llg_assoc_value_entry_t* right =
        llg_assoc_tree_first(&b->entries, sizeof(*right), &bi);
    for (; left; left = llg_assoc_iter_next(&ai), right = llg_assoc_iter_next(&bi)) {
        if (!llg_nested_assoc_key_equal(&left->key, &right->key,
                                        a->key_kind == LLG_ASSOC_STRING))
            return LLG_VALUE_UNEQUAL;
    }
    int32_t result = LLG_VALUE_EQUAL;
    left = llg_assoc_tree_first(&a->entries, sizeof(*left), &ai);
    right = llg_assoc_tree_first(&b->entries, sizeof(*right), &bi);
    for (; left && result != LLG_VALUE_UNEQUAL;
         left = llg_assoc_iter_next(&ai), right = llg_assoc_iter_next(&bi))
        result = llg_value_equality_fold(
            result, llg_value_equality(&left->value, &right->value, case_equality));
    return result;
}

sv4_t llg_assoc_equal(const llg_assoc_t* a, const llg_assoc_t* b,
                      int32_t case_equality, int32_t negate) {
    return llg_equality_result(llg_assoc_equality(a, b, case_equality), negate);
}

sv4_t llg_assoc_value_equal(const llg_assoc_value_t* a,
                            const llg_assoc_value_t* b, int32_t case_equality,
                            int32_t negate) {
    return llg_equality_result(llg_assoc_value_equality(a, b, case_equality),
                               negate);
}

int32_t llg_nested_assoc_equality(const llg_nested_assoc_t* a,
                                  const llg_nested_assoc_t* b,
                                  int32_t case_equality) {
    if (llg_nested_assoc_size(a) != llg_nested_assoc_size(b))
        return LLG_VALUE_UNEQUAL;
    if (llg_nested_assoc_size(a) == 0) return LLG_VALUE_EQUAL;
    if (a->desc->element->kind == LLG_VALUE_PACKED)
        return llg_assoc_equality(&a->array.packed, &b->array.packed,
                                  case_equality);
    return llg_assoc_value_equality(&a->array.values, &b->array.values,
                                    case_equality);
}

void llg_nested_assoc_trace(const llg_nested_assoc_t* nested,
                            llg_value_visit_fn visit, void* context) {
    llg_assoc_iter_t iter;
    if (nested->desc->element->kind == LLG_VALUE_PACKED) {
        if (nested->desc->item_count != 2) return;
        for (const llg_assoc_entry_t* entry = llg_assoc_tree_first(
                 &nested->array.packed.entries, sizeof(*entry), &iter);
             entry; entry = llg_assoc_iter_next(&iter)) {
            void* key = (void*)(uintptr_t)sv4_to_u64(entry->key.integral);
            if (key) visit((void* const*)&key, NULL, context);
        }
        return;
    }
    for (const llg_assoc_value_entry_t* entry = llg_assoc_tree_first(
             &nested->array.values.entries, sizeof(*entry), &iter);
         entry; entry = llg_assoc_iter_next(&iter)) {
        if (nested->desc->item_count == 2) {
            void* key = (void*)(uintptr_t)sv4_to_u64(entry->key.integral);
            if (key) visit((void* const*)&key, NULL, context);
        }
        llg_value_trace_at(&entry->value, visit, context);
    }
}

void* llg_nested_assoc_bind(llg_value_t* value, llg_nested_assoc_t** pin) {
    if (!value->value.assoc)
        value->value.assoc = llg_nested_assoc_new(value->desc);
    llg_nested_assoc_t* nested = value->value.assoc;
    if (nested->pins == UINT32_MAX)
        llg_container_fatal("nested associative array pin overflow");
    ++nested->pins;
    *pin = nested;
    return nested->desc->element->kind == LLG_VALUE_PACKED
        ? (void*)&nested->array.packed
        : (void*)&nested->array.values;
}

/* Point the change notification of `nested`'s storage at `contents` through
 * `notify` (NULL, NULL: none, the default of a nested array). */
static void llg_nested_assoc_link(llg_nested_assoc_t* nested, sv4_t* contents,
                                  llg_container_notify_fn notify) {
    if (nested->desc->element->kind == LLG_VALUE_PACKED) {
        nested->array.packed.contents_dependency = contents;
        nested->array.packed.shape_dependency = contents;
        nested->array.packed.notify = notify;
    } else {
        nested->array.values.contents_dependency = contents;
        nested->array.values.shape_dependency = contents;
        nested->array.values.notify = notify;
    }
}

void* llg_nested_assoc_bind_live(llg_value_t* value, llg_nested_assoc_t** pin,
                                 sv4_t* contents, llg_container_notify_fn notify) {
    void* storage = llg_nested_assoc_bind(value, pin);
    llg_nested_assoc_t* nested = *pin;
    if (nested->publishers == UINT32_MAX)
        llg_container_fatal("nested associative array alias overflow");
    if (nested->publishers++ == 0) llg_nested_assoc_link(nested, contents, notify);
    return storage;
}

void llg_nested_assoc_unpin_live(void* pin) {
    llg_nested_assoc_t** owner = pin;
    if (!*owner) return;
    if (--(*owner)->publishers == 0) llg_nested_assoc_link(*owner, NULL, NULL);
    llg_nested_assoc_unpin(pin);
}

void llg_nested_assoc_unpin(void* pin) {
    llg_nested_assoc_t** owner = pin;
    if (*owner) llg_nested_assoc_release(*owner);
    *owner = NULL;
}

static void llg_nested_assoc_value(llg_value_t* value,
                                   const llg_value_desc_t* desc,
                                   const void* source) {
    value->desc = desc;
    value->value.assoc = llg_nested_assoc_new(desc);
    if (desc->element->kind == LLG_VALUE_PACKED)
        llg_assoc_copy(&value->value.assoc->array.packed, source);
    else
        llg_assoc_value_copy(&value->value.assoc->array.values, source);
}

void llg_queue_value_push_assoc(llg_queue_value_array_t* queue, int32_t back,
                                const void* source) {
    llg_value_t value;
    llg_nested_assoc_value(&value, queue->element, source);
    llg_queue_value_push_value(queue, back, &value);
    llg_value_drop(&value);
}

int32_t llg_queue_value_insert_assoc(llg_queue_value_array_t* queue, sv4_t index,
                                 const void* source) {
    llg_value_t value;
    llg_nested_assoc_value(&value, queue->element, source);
    int32_t inserted = llg_queue_value_insert_value(queue, index, &value);
    llg_value_drop(&value);
    return inserted;
}
