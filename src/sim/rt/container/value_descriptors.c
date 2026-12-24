/* Kind-specific identity operations installed by the scheduler. The container
 * runtime is scheduler-independent: without hooks a new event element is null and
 * process references are not counted. */
static llg_value_handle_hooks_t llg_value_hooks;

void llg_value_set_handle_hooks(const llg_value_handle_hooks_t* hooks) {
    if (hooks) llg_value_hooks = *hooks;
    else memset(&llg_value_hooks, 0, sizeof(llg_value_hooks));
}

static void llg_value_handle_retain(const llg_value_desc_t* desc, void* handle) {
    if (handle && desc->kind == LLG_VALUE_PROCESS && llg_value_hooks.retain)
        llg_value_hooks.retain(handle);
}

static void llg_value_handle_release(const llg_value_desc_t* desc, void* handle) {
    if (handle && desc->kind == LLG_VALUE_PROCESS && llg_value_hooks.release)
        llg_value_hooks.release(handle);
}

/* Replace the identity held by handle value `target`, keeping process
 * reference counts balanced. Returns 0 when the identity is unchanged. */
static int32_t llg_value_store_handle(llg_value_t* target, void* handle) {
    if (target->value.handle == handle) return 0;
    llg_value_handle_retain(target->desc, handle);
    llg_value_handle_release(target->desc, target->value.handle);
    target->value.handle = handle;
    return 1;
}


static const llg_value_desc_t* llg_value_item_desc(
    const llg_value_desc_t* desc, size_t index) {
    if (desc->kind == LLG_VALUE_AGGREGATE)
        return index < desc->member_count ? desc->members[index].value : NULL;
    return desc->element;
}

/* A fixed array of values stored on use (LLG_VALUE_FIXED_CELLS), in
 * value_cells.c: a new store holding `desc`'s elements, whose events are
 * new ones when `initial` (Table 6-7) and null otherwise (Table 7-1); its
 * release; and a copy of `source` into one. */
static llg_dyn_value_array_t* llg_value_fixed_cells_new(const llg_value_desc_t* desc,
                                                       int32_t initial);
static void llg_value_fixed_cells_free(llg_dyn_value_array_t* array);
static void llg_value_fixed_cells_copy(llg_dyn_value_array_t* dst, const llg_value_t* source);
static int32_t llg_dyn_value_cells_equality(const llg_dyn_value_array_t* a,
                                            const llg_dyn_value_array_t* b,
                                            int32_t case_equality);

/* The type `count` indices select through a container whose elements have
 * type `element` (the first index selects an element), or NULL when the
 * path passes a non-container. */
static const llg_value_desc_t* llg_value_nested_desc(
    const llg_value_desc_t* element, size_t count) {
    if (!element || count == 0) return NULL;
    for (size_t i = 1; i < count; ++i) {
        if (element->kind != LLG_VALUE_CONTAINER) return NULL;
        element = element->element;
    }
    return element;
}

/* A packed read through `count` indices that select nothing returns the
 * default of the selected element type, with its width and sign (SV 7.4.6),
 * which the store of the result into a variable of that type keeps. */
static sv4_t llg_value_nested_packed_default(const llg_value_desc_t* element,
                                             size_t count) {
    const llg_value_desc_t* desc = llg_value_nested_desc(element, count);
    return desc && desc->kind == LLG_VALUE_PACKED
        ? llg_element_default(desc->packed_width, desc->packed_signed,
                              desc->packed_two_state)
        : sv4_from_u64(0, 1, 0);
}

/* An items array is storage generated code writes in place through the
 * scheduler, so its leaves leave the scheduler's address-keyed state before
 * the array is freed. Dropping a single leaf keeps its address (an in-place
 * replacement), so nothing is forgotten there. */
static void llg_value_item_forget(llg_value_t* item) {
    if (!item->desc || !llg_value_hooks.forget) return;
    if (item->desc->kind == LLG_VALUE_PACKED) llg_value_hooks.forget(&item->value.packed);
    else if (item->desc->kind == LLG_VALUE_REAL) llg_value_hooks.forget(&item->value.real);
}

static void llg_value_drop(llg_value_t* value) {
    if (!value || !value->desc) return;
    const llg_value_desc_t* desc = value->desc;
    switch (desc->kind) {
        case LLG_VALUE_PACKED:
            sv4_destroy(&value->value.packed);
            break;
        case LLG_VALUE_STRING:
            llg_string_destroy(&value->value.string);
            break;
        case LLG_VALUE_AGGREGATE:
        case LLG_VALUE_FIXED_ARRAY:
            if (value->value.items) {
                for (size_t i = 0; i < desc->item_count; ++i) {
                    llg_value_item_forget(&value->value.items[i]);
                    llg_value_drop(&value->value.items[i]);
                }
                free(value->value.items);
            }
            break;
        case LLG_VALUE_FIXED_CELLS:
            if (value->value.cells) llg_value_fixed_cells_free(value->value.cells);
            break;
        case LLG_VALUE_CONTAINER:
            if (value->value.container)
                llg_nested_seq_release(value->value.container);
            break;
        case LLG_VALUE_ASSOC:
            if (value->value.assoc) llg_nested_assoc_release(value->value.assoc);
            break;
        case LLG_VALUE_PROCESS:
            llg_value_handle_release(desc, value->value.handle);
            break;
        default:
            break;
    }
    value->desc = NULL;
    memset(&value->value, 0, sizeof(value->value));
}

/* Descriptor item arrays use a checked, non-fatal allocation so that one
 * construction can be abandoned before it publishes anything. Probes may
 * define LLG_VALUE_ITEMS_MALLOC to inject an allocation failure. */
#ifndef LLG_VALUE_ITEMS_MALLOC
#define LLG_VALUE_ITEMS_MALLOC malloc
#endif

static void* llg_value_try_items(size_t count, size_t item_size) {
    if (count == 0 || count > SIZE_MAX / item_size) return NULL;
    void* items = LLG_VALUE_ITEMS_MALLOC(count * item_size);
    if (items) memset(items, 0, count * item_size);
    return items;
}

/* Construct the default value of `desc` into an empty `value`. On failure the
 * partially built value is released, `value` stays empty and 0 is returned.
 * `initial` selects the Table 6-7 initial value of a newly created element,
 * where an event refers to a new synchronization object; otherwise every
 * handle is null, the Table 7-1 value read from a missing element. */
static int32_t llg_value_try_default_mode(llg_value_t* value,
                                      const llg_value_desc_t* desc,
                                      int32_t initial) {
    memset(&value->value, 0, sizeof(value->value));
    value->desc = desc;
    switch (desc->kind) {
        case LLG_VALUE_PACKED:
            value->value.packed = desc->packed_two_state
                ? sv4_from_u64(0, desc->packed_width, desc->packed_signed)
                : sv4_x(desc->packed_width, desc->packed_signed);
            return 1;
        case LLG_VALUE_REAL:
            value->value.real = 0.0;
            return 1;
        case LLG_VALUE_STRING:
            value->value.string = (llg_string_t){0};
            return 1;
        case LLG_VALUE_AGGREGATE:
        case LLG_VALUE_FIXED_ARRAY:
            if (desc->item_count) {
                value->value.items = llg_value_try_items(
                    desc->item_count, sizeof(*value->value.items));
                if (!value->value.items) {
                    value->desc = NULL;
                    return 0;
                }
                for (size_t i = 0; i < desc->item_count; ++i) {
                    if (!llg_value_try_default_mode(&value->value.items[i],
                                                    llg_value_item_desc(desc, i),
                                                    initial)) {
                        llg_value_drop(value);
                        return 0;
                    }
                }
            }
            return 1;
        case LLG_VALUE_FIXED_CELLS:
            value->value.cells = llg_value_fixed_cells_new(desc, initial);
            return 1;
        case LLG_VALUE_CONTAINER:
            /* A nested queue or dynamic array is empty: the null default. */
            value->value.container = NULL;
            return 1;
        case LLG_VALUE_ASSOC:
            value->value.assoc = NULL;
            return 1;
        case LLG_VALUE_EVENT:
            value->value.handle = initial && llg_value_hooks.event_new
                ? llg_value_hooks.event_new()
                : NULL;
            return 1;
        case LLG_VALUE_CHANDLE:
        case LLG_VALUE_OPAQUE:
        case LLG_VALUE_PROCESS:
            value->value.handle = NULL;
            return 1;
        default:
            llg_container_fatal("invalid recursive container value kind");
    }
}

static int32_t llg_value_try_default(llg_value_t* value,
                                 const llg_value_desc_t* desc) {
    return llg_value_try_default_mode(value, desc, 0);
}

static void llg_value_default(llg_value_t* value,
                              const llg_value_desc_t* desc) {
    llg_value_drop(value);
    if (!llg_value_try_default(value, desc))
        llg_msg_abort_allocation("container", 0, 0);
}

static int32_t llg_value_desc_compatible(const llg_value_desc_t* dst,
                                     const llg_value_desc_t* src) {
    if (!dst || !src || dst->kind != src->kind) return 0;
    switch (dst->kind) {
        case LLG_VALUE_PACKED:
        case LLG_VALUE_REAL:
        case LLG_VALUE_STRING:
        case LLG_VALUE_CHANDLE:
        case LLG_VALUE_EVENT:
        case LLG_VALUE_PROCESS:
            return 1;
        case LLG_VALUE_OPAQUE:
            /* An object handle is the object's identity whatever the class
             * of its variable: an array of derived-class handles copies into
             * an array of base-class handles (decision UVB-D1). The IR
             * validator admits only class handles there. */
            return dst->type_id != 0 && src->type_id != 0;
        case LLG_VALUE_AGGREGATE:
            return dst->type_id != 0 && dst->type_id == src->type_id;
        /* A nested container's identity is its element type's; unpacked
         * arrays are compatible by shape and element type (SV 7.6), so a
         * container whose element type is declared in two places (the
         * `int [int]` of two `int a[int][int][int]`) compares its elements. */
        case LLG_VALUE_CONTAINER:
            return dst->type_id != 0 && src->type_id != 0 &&
                   (dst->type_id == src->type_id ||
                    llg_value_desc_compatible(dst->element, src->element));
        case LLG_VALUE_ASSOC:
            return dst->type_id != 0 && src->type_id != 0 &&
                   dst->item_count == src->item_count &&
                   dst->packed_width == src->packed_width &&
                   dst->packed_signed == src->packed_signed &&
                   dst->packed_two_state == src->packed_two_state &&
                   (dst->type_id == src->type_id ||
                    llg_value_desc_compatible(dst->element, src->element));
        case LLG_VALUE_FIXED_ARRAY:
        case LLG_VALUE_FIXED_CELLS:
            return dst->item_count == src->item_count &&
                   llg_value_desc_compatible(dst->element, src->element);
        default:
            return 0;
    }
}

static double llg_value_real_convert(const llg_value_desc_t* target,
                                     double value) {
    return target->real_short ? (double)(float)value : value;
}

static int32_t llg_value_real_same(double left, double right) {
    uint64_t left_bits;
    uint64_t right_bits;
    memcpy(&left_bits, &left, sizeof(left_bits));
    memcpy(&right_bits, &right, sizeof(right_bits));
    return left_bits == right_bits;
}

/* Construct a converted deep copy of `source` into an empty `target`. Value
 * leaves are cloned, identity handles are shared and borrowed chandles are
 * copied without taking ownership. On failure nothing is published: the
 * partial copy is released, `target` stays empty and 0 is returned. */
static int32_t llg_value_try_construct_copy(llg_value_t* target,
                                        const llg_value_desc_t* target_desc,
                                        const llg_value_t* source) {
    memset(&target->value, 0, sizeof(target->value));
    target->desc = NULL;
    const llg_value_desc_t* source_desc = source ? source->desc : NULL;
    if (!source || !source_desc)
        return llg_value_try_default_mode(target, target_desc, 1);
    target->desc = target_desc;
    switch (target_desc->kind) {
        case LLG_VALUE_PACKED: {
            sv4_t value = source_desc->kind == LLG_VALUE_PACKED
                ? sv4_cast(source->value.packed, target_desc->packed_width,
                           target_desc->packed_signed)
                : sv4_zero(target_desc->packed_width, target_desc->packed_signed);
            if (target_desc->packed_two_state)
                sv4_replace(&value, sv4_to_two_state(value));
            sv4_move(&target->value.packed, &value);
            return 1;
        }
        case LLG_VALUE_REAL:
            target->value.real = llg_value_real_convert(
                target_desc, source_desc->kind == LLG_VALUE_REAL
                ? source->value.real
                : sv4_to_real(source->value.packed));
            return 1;
        case LLG_VALUE_STRING:
            target->value.string = source_desc->kind == LLG_VALUE_STRING
                ? llg_string_clone(&source->value.string)
                : (llg_string_t){0};
            return 1;
        case LLG_VALUE_CHANDLE:
        case LLG_VALUE_EVENT:
        case LLG_VALUE_OPAQUE:
        case LLG_VALUE_PROCESS:
            target->value.handle = source->value.handle;
            llg_value_handle_retain(target_desc, target->value.handle);
            return 1;
        case LLG_VALUE_AGGREGATE:
        case LLG_VALUE_FIXED_ARRAY:
            if (target_desc->item_count) {
                target->value.items = llg_value_try_items(
                    target_desc->item_count, sizeof(*target->value.items));
                if (!target->value.items) {
                    target->desc = NULL;
                    return 0;
                }
                for (size_t i = 0; i < target_desc->item_count; ++i) {
                    const llg_value_desc_t* item =
                        llg_value_item_desc(target_desc, i);
                    const llg_value_t* source_item =
                        source->value.items && i < source_desc->item_count &&
                                (source_desc->kind == LLG_VALUE_AGGREGATE ||
                                 source_desc->kind == LLG_VALUE_FIXED_ARRAY ||
                                 source_desc->kind == LLG_VALUE_FIXED_CELLS)
                            ? llg_value_item_read(source, i)
                            : NULL;
                    if (!llg_value_try_construct_copy(&target->value.items[i],
                                                      item, source_item)) {
                        llg_value_drop(target);
                        return 0;
                    }
                }
            }
            return 1;
        case LLG_VALUE_FIXED_CELLS:
            target->value.cells = llg_value_fixed_cells_new(target_desc, 1);
            llg_value_fixed_cells_copy(target->value.cells, source);
            return 1;
        case LLG_VALUE_CONTAINER:
            if (source_desc->kind == LLG_VALUE_CONTAINER)
                target->value.container = llg_nested_seq_clone(
                    target_desc, source->value.container);
            return 1;
        case LLG_VALUE_ASSOC:
            if (source_desc->kind == LLG_VALUE_ASSOC && source->value.assoc)
                target->value.assoc = llg_nested_assoc_clone(source->value.assoc);
            return 1;
        default:
            llg_container_fatal("invalid recursive container value kind");
    }
}

/* Move `replacement` into `target`, keeping every record's items where they
 * are: a live reference may hold their addresses (native_references.c). A
 * nested sequence that a statement's alias names keeps its storage too, so
 * the alias still names the element. */
static void llg_value_replace_in_place(llg_value_t* target,
                                       llg_value_t* replacement) {
    const llg_value_desc_t* desc = target->desc;
    if (desc->kind == LLG_VALUE_CONTAINER && desc == replacement->desc &&
        target->value.container && target->value.container->pins > 1) {
        llg_nested_seq_assign(target->value.container,
                              llg_nested_seq_view(replacement->value.container));
        if (replacement->value.container)
            llg_nested_seq_release(replacement->value.container);
        return;
    }
    if ((desc->kind == LLG_VALUE_AGGREGATE ||
         desc->kind == LLG_VALUE_FIXED_ARRAY) &&
        desc == replacement->desc && target->value.items &&
        replacement->value.items) {
        for (size_t i = 0; i < desc->item_count; ++i)
            llg_value_replace_in_place(&target->value.items[i],
                                       &replacement->value.items[i]);
        free(replacement->value.items);
        return;
    }
    /* Cells that differ take the replacement's elements in place. */
    if (desc->kind == LLG_VALUE_FIXED_CELLS && desc == replacement->desc &&
        target->value.cells && replacement->value.cells) {
        llg_value_fixed_cells_copy(target->value.cells, replacement);
        llg_value_drop(replacement);
        return;
    }
    if (desc->kind == LLG_VALUE_STRING && desc == replacement->desc) {
        llg_string_move(&target->value.string, replacement->value.string);
        return;
    }
    llg_value_drop(target);
    *target = *replacement;
}

/* Replace `target` with a converted deep copy of `source`. The replacement is
 * complete before the old value is dropped, so `source` may alias `target` or
 * one of its descendants and a failed construction leaves `target` intact. */
static int32_t llg_value_try_copy(llg_value_t* target,
                              const llg_value_desc_t* target_desc,
                              const llg_value_t* source) {
    llg_value_t replacement = {0};
    if (!llg_value_try_construct_copy(&replacement, target_desc, source))
        return 0;
    if ((llg_native_refs_live || llg_nested_seq_pins_live) && target->desc) {
        llg_value_replace_in_place(target, &replacement);
        return 1;
    }
    llg_value_drop(target);
    *target = replacement; // exclusive ownership transfer, not a copy
    return 1;
}

static void llg_value_copy(llg_value_t* target,
                           const llg_value_desc_t* target_desc,
                           const llg_value_t* source) {
    if (!llg_value_try_copy(target, target_desc, source))
        llg_msg_abort_allocation("container", 0, 0);
}

static int32_t llg_value_equal(const llg_value_t* a, const llg_value_t* b) {
    if (!a || !b || !a->desc || !b->desc ||
        !llg_value_desc_compatible(a->desc, b->desc))
        return 0;
    switch (a->desc->kind) {
        case LLG_VALUE_PACKED:
            return sv4_same(a->value.packed, b->value.packed);
        case LLG_VALUE_REAL:
            return llg_value_real_same(a->value.real, b->value.real);
        case LLG_VALUE_STRING:
            return a->value.string.len == b->value.string.len &&
                   (!a->value.string.len ||
                    memcmp(a->value.string.data, b->value.string.data,
                           a->value.string.len) == 0);
        case LLG_VALUE_CHANDLE:
        case LLG_VALUE_EVENT:
        case LLG_VALUE_OPAQUE:
        case LLG_VALUE_PROCESS:
            return a->value.handle == b->value.handle;
        case LLG_VALUE_AGGREGATE:
        case LLG_VALUE_FIXED_ARRAY:
            for (size_t i = 0; i < a->desc->item_count; ++i) {
                if (!a->value.items || !b->value.items ||
                    !llg_value_equal(&a->value.items[i],
                                     &b->value.items[i]))
                    return 0;
            }
            return 1;
        case LLG_VALUE_FIXED_CELLS:
            return a->value.cells && b->value.cells &&
                   llg_dyn_value_cells_equality(a->value.cells, b->value.cells, 1) ==
                       LLG_VALUE_EQUAL;
        case LLG_VALUE_CONTAINER:
            return llg_nested_seq_equal(a->value.container,
                                        b->value.container);
        case LLG_VALUE_ASSOC:
            return llg_nested_assoc_equal(a->value.assoc, b->value.assoc);
        default:
            return 0;
    }
}

/* ---- SystemVerilog equality of recursive values (SIM-007) -------------- */

/* Fold one item result into an aggregate result: a known mismatch dominates,
 * then an unknown item (SV 7.2.2, 7.6, 11.4.5). */
static int32_t llg_value_equality_fold(int32_t result, int32_t item) {
    if (result == LLG_VALUE_UNEQUAL || item == LLG_VALUE_UNEQUAL)
        return LLG_VALUE_UNEQUAL;
    return item == LLG_VALUE_EQUALITY_UNKNOWN ? item : result;
}

static int32_t llg_packed_equality(sv4_t a, sv4_t b, int32_t case_equality) {
    if (case_equality)
        return sv4_same(a, b) ? LLG_VALUE_EQUAL : LLG_VALUE_UNEQUAL;
    sv4_t equal = sv4_eq(a, b);
    int32_t result = sv4_is_unknown(equal)
        ? LLG_VALUE_EQUALITY_UNKNOWN
        : (sv4_to_bool(equal) ? LLG_VALUE_EQUAL : LLG_VALUE_UNEQUAL);
    sv4_destroy(&equal);
    return result;
}

static int32_t llg_value_items_equality(const llg_value_t* a, size_t a_count,
                                    const llg_value_t* b, size_t b_count,
                                    int32_t case_equality) {
    if (a_count != b_count) return LLG_VALUE_UNEQUAL;
    int32_t result = LLG_VALUE_EQUAL;
    for (size_t i = 0; i < a_count && result != LLG_VALUE_UNEQUAL; ++i)
        result = llg_value_equality_fold(
            result, llg_value_equality(&a[i], &b[i], case_equality));
    return result;
}

int32_t llg_value_equality(const llg_value_t* a, const llg_value_t* b,
                       int32_t case_equality) {
    if (!a || !b || !a->desc || !b->desc ||
        !llg_value_desc_compatible(a->desc, b->desc))
        return LLG_VALUE_UNEQUAL;
    switch (a->desc->kind) {
        case LLG_VALUE_PACKED:
            return llg_packed_equality(a->value.packed, b->value.packed,
                                       case_equality);
        case LLG_VALUE_REAL:
            /* `==` compares numerically: 0.0 equals -0.0 and NaN equals
             * nothing. `===` compares bit for bit (SV 11.4.5), so a real
             * leaf compares its IEEE 754 pattern (decision R05-D3). */
            if (case_equality)
                return memcmp(&a->value.real, &b->value.real,
                              sizeof(a->value.real)) == 0
                           ? LLG_VALUE_EQUAL
                           : LLG_VALUE_UNEQUAL;
            return a->value.real == b->value.real ? LLG_VALUE_EQUAL
                                                  : LLG_VALUE_UNEQUAL;
        case LLG_VALUE_STRING:
            return a->value.string.len == b->value.string.len &&
                           (!a->value.string.len ||
                            memcmp(a->value.string.data, b->value.string.data,
                                   a->value.string.len) == 0)
                       ? LLG_VALUE_EQUAL
                       : LLG_VALUE_UNEQUAL;
        case LLG_VALUE_CHANDLE:
        case LLG_VALUE_EVENT:
        case LLG_VALUE_OPAQUE:
        case LLG_VALUE_PROCESS:
            return a->value.handle == b->value.handle ? LLG_VALUE_EQUAL
                                                      : LLG_VALUE_UNEQUAL;
        case LLG_VALUE_AGGREGATE:
        case LLG_VALUE_FIXED_ARRAY:
            if (!a->value.items || !b->value.items)
                return a->value.items == b->value.items ? LLG_VALUE_EQUAL
                                                        : LLG_VALUE_UNEQUAL;
            return llg_value_items_equality(a->value.items, a->desc->item_count,
                                            b->value.items, b->desc->item_count,
                                            case_equality);
        case LLG_VALUE_FIXED_CELLS:
            if (!a->value.cells || !b->value.cells)
                return a->value.cells == b->value.cells ? LLG_VALUE_EQUAL : LLG_VALUE_UNEQUAL;
            return llg_dyn_value_cells_equality(a->value.cells, b->value.cells, case_equality);
        case LLG_VALUE_CONTAINER:
            return llg_nested_seq_equality(a->value.container,
                                           b->value.container, case_equality);
        case LLG_VALUE_ASSOC:
            return llg_nested_assoc_equality(a->value.assoc, b->value.assoc,
                                             case_equality);
        default:
            return LLG_VALUE_UNEQUAL;
    }
}

static sv4_t llg_equality_result(int32_t equality, int32_t negate) {
    if (equality == LLG_VALUE_EQUALITY_UNKNOWN) return sv4_x(1, 0);
    return sv4_from_u64((equality == LLG_VALUE_EQUAL) != (negate != 0), 1, 0);
}

sv4_t llg_dyn_value_equal(const llg_dyn_value_array_t* a,
                          const llg_dyn_value_array_t* b, int32_t case_equality,
                          int32_t negate) {
    if (a->cells || b->cells)
        return llg_equality_result(llg_dyn_value_cells_equality(a, b, case_equality), negate);
    return llg_equality_result(
        llg_value_items_equality(a->data, a->size, b->data, b->size,
                                 case_equality),
        negate);
}

sv4_t llg_queue_value_equal(const llg_queue_value_array_t* a,
                            const llg_queue_value_array_t* b,
                            int32_t case_equality, int32_t negate) {
    return llg_equality_result(
        llg_value_items_equality(a->data, a->size, b->data, b->size,
                                 case_equality),
        negate);
}

static int32_t llg_packed_items_equality(const sv4_t* a, size_t a_count,
                                     const sv4_t* b, size_t b_count,
                                     int32_t case_equality) {
    if (a_count != b_count) return LLG_VALUE_UNEQUAL;
    int32_t result = LLG_VALUE_EQUAL;
    for (size_t i = 0; i < a_count && result != LLG_VALUE_UNEQUAL; ++i)
        result = llg_value_equality_fold(
            result, llg_packed_equality(a[i], b[i], case_equality));
    return result;
}

sv4_t llg_dyn_equal(const llg_dyn_array_t* a, const llg_dyn_array_t* b,
                    int32_t case_equality, int32_t negate) {
    if (a->cells && b->cells)
        return llg_equality_result(llg_dyn_value_cells_equality(a->cells, b->cells, case_equality),
                                   negate);
    sv4_t* a_scratch;
    sv4_t* b_scratch;
    const sv4_t* a_data = llg_dyn_borrow_all(a, &a_scratch);
    const sv4_t* b_data = llg_dyn_borrow_all(b, &b_scratch);
    int32_t equality =
        llg_packed_items_equality(a_data, a->size, b_data, b->size, case_equality);
    free(a_scratch);
    free(b_scratch);
    return llg_equality_result(equality, negate);
}

sv4_t llg_queue_equal(const llg_queue_t* a, const llg_queue_t* b,
                      int32_t case_equality, int32_t negate) {
    return llg_equality_result(
        llg_packed_items_equality(a->data, a->size, b->data, b->size,
                                  case_equality),
        negate);
}

static int32_t llg_value_equal_after_conversion(
    const llg_value_t* target, const llg_value_desc_t* target_desc,
    const llg_value_t* source) {
    llg_value_t converted = {0};
    llg_value_copy(&converted, target_desc, source);
    int32_t equal = llg_value_equal(target, &converted);
    llg_value_drop(&converted);
    return equal;
}

/* ---- Descriptor contract (SIM-003) ------------------------------------- */

int32_t llg_value_desc_copy_policy(const llg_value_desc_t* desc) {
    switch (desc ? desc->kind : 0xffu) {
        case LLG_VALUE_PACKED:
        case LLG_VALUE_REAL:
        case LLG_VALUE_STRING:
        case LLG_VALUE_AGGREGATE:
        case LLG_VALUE_FIXED_ARRAY:
        case LLG_VALUE_FIXED_CELLS:
        case LLG_VALUE_CONTAINER:
        case LLG_VALUE_ASSOC:
            return LLG_VALUE_COPY_DEEP;
        case LLG_VALUE_EVENT:
        case LLG_VALUE_OPAQUE:
        case LLG_VALUE_PROCESS:
            return LLG_VALUE_COPY_IDENTITY;
        case LLG_VALUE_CHANDLE:
            return LLG_VALUE_COPY_BORROWED;
        default:
            return -1;
    }
}

/* `path` holds the descriptors on the current descent; a descriptor that
 * reappears there is a cycle. Recursion is bounded by the same depth. */
static int32_t llg_value_desc_valid_at(const llg_value_desc_t* desc,
                                   const llg_value_desc_t** path,
                                   size_t depth) {
    if (!desc || depth >= LLG_VALUE_DESC_MAX_DEPTH) return 0;
    for (size_t i = 0; i < depth; ++i)
        if (path[i] == desc) return 0;
    path[depth] = desc;
    switch (desc->kind) {
        case LLG_VALUE_PACKED:
            return desc->packed_width != 0 &&
                   desc->packed_width < LLG_SUPPORTED_WIDTH_LIMIT &&
                   desc->item_count == 0 && !desc->element &&
                   !desc->members && desc->member_count == 0;
        case LLG_VALUE_REAL:
        case LLG_VALUE_STRING:
        case LLG_VALUE_CHANDLE:
        case LLG_VALUE_EVENT:
        case LLG_VALUE_OPAQUE:
        case LLG_VALUE_PROCESS:
            return desc->item_count == 0 && !desc->element &&
                   !desc->members && desc->member_count == 0;
        case LLG_VALUE_AGGREGATE:
            if (desc->type_id == 0 || desc->member_count == 0 ||
                !desc->members || desc->element ||
                desc->item_count != desc->member_count ||
                desc->item_count > SIZE_MAX / sizeof(llg_value_t))
                return 0;
            for (size_t i = 0; i < desc->member_count; ++i)
                if (!llg_value_desc_valid_at(desc->members[i].value, path,
                                             depth + 1))
                    return 0;
            return 1;
        case LLG_VALUE_FIXED_ARRAY:
        case LLG_VALUE_FIXED_CELLS:
            return desc->item_count != 0 &&
                   desc->item_count <= SIZE_MAX / sizeof(llg_value_t) &&
                   !desc->members && desc->member_count == 0 &&
                   llg_value_desc_valid_at(desc->element, path, depth + 1);
        case LLG_VALUE_CONTAINER:
            return (desc->item_count <= LLG_VALUE_CONTAINER_QUEUE ||
                    desc->item_count - LLG_VALUE_CONTAINER_QUEUE <=
                        SIZE_MAX / sizeof(llg_value_t)) &&
                   !desc->members && desc->member_count == 0 &&
                   llg_value_desc_valid_at(desc->element, path, depth + 1);
        case LLG_VALUE_ASSOC:
            return desc->item_count <= 2 && !desc->members &&
                   desc->member_count == 0 &&
                   llg_value_desc_valid_at(desc->element, path, depth + 1);
        default:
            return 0;
    }
}

int32_t llg_value_desc_valid(const llg_value_desc_t* desc) {
    const llg_value_desc_t* path[LLG_VALUE_DESC_MAX_DEPTH];
    return llg_value_desc_valid_at(desc, path, 0);
}

void llg_value_desc_check(const llg_value_desc_t* desc, const char* label) {
    if (llg_value_desc_valid(desc)) return;
    llg_msg(LLG_MSG_INTERNAL, NULL, "container: invalid value descriptor for %s", label ? label : "<unnamed>");
    abort();
}

static void llg_value_trace_at(const llg_value_t* value,
                               llg_value_visit_fn visit, void* context);

struct llg_value_trace_cells {
    llg_value_visit_fn visit;
    void* context;
};

static void llg_value_trace_cell(void* context, const llg_value_t* value) {
    const struct llg_value_trace_cells* trace = context;
    llg_value_trace_at(value, trace->visit, trace->context);
}

static void llg_value_trace_at(const llg_value_t* value,
                               llg_value_visit_fn visit, void* context) {
    if (!value || !value->desc) return;
    const llg_value_desc_t* desc = value->desc;
    switch (desc->kind) {
        case LLG_VALUE_EVENT:
        case LLG_VALUE_OPAQUE:
        case LLG_VALUE_PROCESS:
            if (value->value.handle)
                visit((void* const*)&value->value.handle, desc, context);
            break;
        case LLG_VALUE_AGGREGATE:
        case LLG_VALUE_FIXED_ARRAY:
            if (value->value.items)
                for (size_t i = 0; i < desc->item_count; ++i)
                    llg_value_trace_at(&value->value.items[i], visit, context);
            break;
        case LLG_VALUE_FIXED_CELLS:
            if (value->value.cells) {
                struct llg_value_trace_cells trace = {visit, context};
                llg_dyn_value_visit(value->value.cells, llg_value_trace_cell, &trace);
            }
            break;
        case LLG_VALUE_CONTAINER:
            if (value->value.container)
                llg_nested_seq_trace(value->value.container, visit, context);
            break;
        case LLG_VALUE_ASSOC:
            if (value->value.assoc)
                llg_nested_assoc_trace(value->value.assoc, visit, context);
            break;
        default:
            break;
    }
}

void llg_value_trace(const llg_value_t* value, llg_value_visit_fn visit,
                     void* context) {
    if (visit) llg_value_trace_at(value, visit, context);
}

void llg_native_value_init(llg_value_t* value, const llg_value_desc_t* desc) {
    if (!value || !desc)
        llg_container_fatal("missing native value descriptor");
    if (!llg_value_try_default(value, desc))
        llg_msg_abort_allocation("container", 0, 0);
}

void llg_native_value_destroy(void* value) {
    llg_value_drop((llg_value_t*)value);
}

int32_t llg_native_value_try_copy(llg_value_t* dst, const llg_value_t* src) {
    if (!dst || !dst->desc || !src || !src->desc ||
        !llg_value_desc_compatible(dst->desc, src->desc))
        llg_container_fatal("incompatible native value copy");
    return llg_value_try_copy(dst, dst->desc, src);
}

void llg_native_value_copy(llg_value_t* dst, const llg_value_t* src) {
    if (!llg_native_value_try_copy(dst, src))
        llg_msg_abort_allocation("container", 0, 0);
}

void llg_native_value_clone(llg_value_t* dst, const llg_value_t* src) {
    if (!dst || !src || !src->desc)
        llg_container_fatal("missing native value descriptor");
    if (!llg_value_try_construct_copy(dst, src->desc, src))
        llg_msg_abort_allocation("container", 0, 0);
}

static llg_native_root_t* llg_native_roots_head;
static size_t llg_native_roots_live;

void llg_native_root_init(llg_native_root_t* root, const llg_value_desc_t* desc) {
    if (!root) llg_container_fatal("missing native root");
    memset(root, 0, sizeof(*root));
    llg_native_value_init(&root->value, desc);
    root->next = llg_native_roots_head;
    if (llg_native_roots_head) llg_native_roots_head->prev = root;
    llg_native_roots_head = root;
    ++llg_native_roots_live;
}

void llg_native_root_destroy(void* opaque) {
    llg_native_root_t* root = (llg_native_root_t*)opaque;
    if (!root) return;
    llg_value_drop(&root->value);
    if (root->prev || root->next || llg_native_roots_head == root) {
        if (root->prev) root->prev->next = root->next;
        else llg_native_roots_head = root->next;
        if (root->next) root->next->prev = root->prev;
        root->prev = root->next = NULL;
        --llg_native_roots_live;
    }
}

size_t llg_native_roots_count(void) { return llg_native_roots_live; }

void llg_native_roots_trace(llg_value_visit_fn visit, void* context) {
    for (llg_native_root_t* root = llg_native_roots_head; root; root = root->next)
        llg_value_trace(&root->value, visit, context);
}
