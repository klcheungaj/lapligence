
/* The element `index` selects for a read (lazy cells: possibly the
 * read-only default) or a write (the cell, created). */
static llg_value_t* llg_dyn_value_at(const llg_dyn_value_array_t* array,
                                     sv4_t index) {
    size_t native;
    if (!llg_index(index, array->size, 0, &native)) return NULL;
    return llg_dyn_value_slot_read(array, native);
}

static llg_value_t* llg_dyn_value_write_at(const llg_dyn_value_array_t* array,
                                           sv4_t index) {
    size_t native;
    if (!llg_index(index, array->size, 0, &native)) return NULL;
    return llg_dyn_value_slot_write(array, native);
}

static llg_value_t* llg_dyn_value_nested_at(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count) {
    if (!indices || count == 0) return NULL;
    llg_value_t* value = llg_dyn_value_at(array, indices[0]);
    for (size_t i = 1; value && i < count; ++i)
        value = llg_nested_seq_value_at(value, indices[i]);
    return value;
}

/* The element a write through `count` indices stores into: below the
 * array's own level a nested queue at any level takes a position at its size
 * as an append of an element with its initial value (llg_nested_seq_write_at,
 * SV 7.10.1), so the write creates the levels it passes through. */
static llg_value_t* llg_dyn_value_write_path(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count,
    int32_t* change) {
    if (!indices || count == 0) return NULL;
    llg_value_t* value = llg_dyn_value_write_at(array, indices[0]);
    for (size_t i = 1; value && i < count; ++i)
        value = llg_nested_seq_write_at(value, indices[i], change);
    return value;
}

static llg_value_t* llg_dyn_value_nested_target(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count,
    int32_t* change) {
    return llg_dyn_value_write_path(array, indices, count, change);
}

/* The slot holding the packed sequence that the last of `count` indices
 * selects in, or NULL when the path ends elsewhere. */
static llg_value_t* llg_dyn_value_packed_owner(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count) {
    if (!indices || count < 2) return NULL;
    llg_value_t* owner = llg_dyn_value_nested_at(array, indices, count - 1);
    return llg_nested_seq_holds_packed(owner) ? owner : NULL;
}

/* As llg_dyn_value_packed_owner, for a write (llg_dyn_value_write_path). */
static llg_value_t* llg_dyn_value_write_owner(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count,
    int32_t* change) {
    if (!indices || count < 2) return NULL;
    llg_value_t* owner =
        llg_dyn_value_write_path(array, indices, count - 1, change);
    return llg_nested_seq_holds_packed(owner) ? owner : NULL;
}


/* Replace the elements of `array` with the `size` owners in `data`, which it
 * takes. Lazy cells of the same size take them in place, so the cells and
 * their references stay where they are. */
static void llg_dyn_value_commit(llg_dyn_value_array_t* array,
                                 llg_value_t* data, size_t size) {
    llg_container_notify_fn notify = array->notify;
    sv4_t* contents_dependency = array->contents_dependency;
    sv4_t* shape_dependency = array->shape_dependency;
    if (array->cells && size == array->size) {
        int32_t changed = 0;
        for (size_t i = 0; i < size; ++i)
            changed |= llg_value_cells_store(array, i, &data[i]);
        free(data);
        llg_notify(notify, contents_dependency, shape_dependency,
                   changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
        return;
    }
    int32_t shape_changed = array->size != size;
    int32_t contents_changed = shape_changed;
    if (!contents_changed) {
        for (size_t i = 0; i < size; ++i) {
            if (!llg_value_equal(&array->data[i], &data[i])) {
                contents_changed = 1;
                break;
            }
        }
    }
    if (array->references)
        llg_native_refs_rekey(&array->references, array, data, size);
    if (array->cells) {
        llg_value_cells_release(array);
    } else {
        for (size_t i = 0; i < array->size; ++i)
            llg_value_drop(&array->data[i]);
        free(array->data);
    }
    array->data = data;
    array->size = size;
    llg_notify(notify, contents_dependency, shape_dependency,
               (contents_changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0) |
                   (shape_changed ? LLG_CONTAINER_CHANGED_SHAPE : 0));
}

void llg_dyn_value_init(llg_dyn_value_array_t* array,
                        const llg_value_desc_t* element) {
    if (!element) llg_container_fatal("missing recursive container value descriptor");
    memset(array, 0, sizeof(*array));
    array->element = element;
}

static void llg_dyn_value_release(llg_dyn_value_array_t* array) {
    if (array->cells) {
        llg_value_cells_release(array);
    } else {
        for (size_t i = 0; i < array->size; ++i)
            llg_value_drop(&array->data[i]);
        free(array->data);
    }
    array->data = NULL;
    array->size = 0;
}

void llg_dyn_value_destroy(llg_dyn_value_array_t* array) {
    llg_native_refs_outdate_all(&array->references);
    llg_dyn_value_release(array);
    memset(array, 0, sizeof(*array));
}

void llg_dyn_value_delete(llg_dyn_value_array_t* array) {
    int32_t changed = array->size != 0;
    llg_native_refs_outdate_all(&array->references);
    llg_dyn_value_release(array);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS |
                            LLG_CONTAINER_CHANGED_SHAPE
                       : 0);
}

static void llg_dyn_value_new_count(llg_dyn_value_array_t* dst, size_t size,
                              const llg_dyn_value_array_t* initializer) {
    if (initializer &&
        !llg_value_desc_compatible(dst->element, initializer->element))
        llg_container_fatal("incompatible recursive container element types");
    llg_value_t* data = llg_alloc_items(size, sizeof(*data));
    if (size) memset(data, 0, size * sizeof(*data));
    size_t copied = initializer && initializer->size < size
        ? initializer->size
        : size;
    if (!initializer) copied = 0;
    for (size_t i = 0; i < size; ++i) {
        const llg_value_t* source =
            initializer && i < copied ? llg_dyn_value_slot_read(initializer, i) : NULL;
        llg_value_copy(&data[i], dst->element, source);
    }
    llg_dyn_value_commit(dst, data, size);
}

void llg_dyn_value_new(llg_dyn_value_array_t* dst, sv4_t requested_size,
                 const llg_dyn_value_array_t* initializer) {
    size_t size = llg_checked_count(llg_dynamic_size(requested_size), sizeof(llg_value_t));
    llg_dyn_value_new_count(dst, size, initializer);
}

void llg_dyn_value_fixed(llg_dyn_value_array_t* array, uint64_t count) {
    size_t size = llg_checked_count(count, sizeof(llg_value_t));
    if (count <= LLG_VALUE_DENSE_CELLS) {
        llg_dyn_value_new_count(array, size, NULL);
        return;
    }
    if (array->size || array->references)
        llg_container_fatal("fixed array storage started twice");
    llg_value_cells_start(array, size);
    llg_notify(array->notify, array->contents_dependency, array->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
}

/* Pages of lazy `array` holding a position of [first, first + count), in no
 * particular order: by position when the range spans fewer pages than are
 * stored, else from all stored pages. The caller frees the list. */
static size_t llg_value_pages_in_range(const llg_dyn_value_array_t* array, uint64_t first,
                                       uint64_t count, llg_value_page_t*** list) {
    *list = NULL;
    if (!count || first >= array->size) return 0;
    if (count > (uint64_t)array->size - first) count = (uint64_t)array->size - first;
    uint64_t low = first >> LLG_VALUE_PAGE_SHIFT;
    uint64_t high = (first + count - 1) >> LLG_VALUE_PAGE_SHIFT;
    size_t stored = array->cells->pages;
    if (!stored) return 0;
    uint64_t span = high - low + 1;
    llg_value_page_t** pages = llg_alloc_items(span < stored ? (size_t)span : stored, sizeof(*pages));
    size_t found = 0;
    if (span <= stored) {
        for (uint64_t number = low; number <= high; ++number) {
            llg_value_page_t* page = llg_value_page_find(array->cells, number);
            if (page) pages[found++] = page;
        }
    } else {
        llg_value_pages_walk_t walk = llg_value_pages_begin(array->cells);
        for (llg_value_page_t* page; (page = llg_value_pages_next(&walk));)
            if (page->number >= low && page->number <= high) pages[found++] = page;
    }
    *list = pages;
    return found;
}

/* Same-size copy of `src` into `dst` where either keeps lazy cells and `dst`
 * keeps its storage: only cells that differ change. */
static int32_t llg_dyn_value_copy_cells(llg_dyn_value_array_t* dst,
                                        const llg_dyn_value_array_t* src) {
    int32_t changed = 0;
    if (!dst->cells) {
        for (size_t i = 0; i < dst->size; ++i) {
            const llg_value_t* from = llg_dyn_value_slot_read(src, i);
            if (llg_value_equal(&dst->data[i], from)) continue;
            llg_value_copy(&dst->data[i], dst->element, from);
            changed = 1;
        }
        return changed;
    }
    /* First the cells `dst` has, then the source elements at positions
     * where it has none; a position neither stores reads the default in
     * both. */
    llg_value_pages_walk_t walk = llg_value_pages_begin(dst->cells);
    for (llg_value_page_t* page; (page = llg_value_pages_next(&walk));) {
        size_t first = (size_t)(page->number << LLG_VALUE_PAGE_SHIFT);
        size_t count = llg_value_page_count(dst, page->number);
        for (size_t i = 0; i < count; ++i) {
            const llg_value_t* from = llg_dyn_value_slot_read(src, first + i);
            if (llg_value_equal(&page->cells[i], from)) continue;
            llg_value_copy(&page->cells[i], dst->element, from);
            changed = 1;
        }
    }
    if (src->cells) {
        llg_value_page_t** pages = NULL;
        size_t found = llg_value_pages_in_range(src, 0, src->size, &pages);
        for (size_t p = 0; p < found; ++p) {
            if (llg_value_page_find(dst->cells, pages[p]->number)) continue;
            size_t first = (size_t)(pages[p]->number << LLG_VALUE_PAGE_SHIFT);
            size_t count = llg_value_page_count(src, pages[p]->number);
            for (size_t i = 0; i < count; ++i)
                changed |= llg_value_cells_copy(dst, first + i, &pages[p]->cells[i]);
        }
        free(pages);
    } else {
        uint64_t total = llg_value_pages_total(dst);
        for (uint64_t number = 0; number < total; ++number) {
            if (llg_value_page_find(dst->cells, number)) continue;
            size_t first = (size_t)(number << LLG_VALUE_PAGE_SHIFT);
            size_t count = llg_value_page_count(dst, number);
            for (size_t i = 0; i < count; ++i)
                changed |= llg_value_cells_copy(dst, first + i, &src->data[first + i]);
        }
    }
    return changed;
}

/* `dst` becomes a lazy copy of `src`, whose size it takes: a resizing
 * assignment, so the references of `dst` are outdated (SV 13.5.2). */
static void llg_dyn_value_clone_cells(llg_dyn_value_array_t* dst,
                                      const llg_dyn_value_array_t* src) {
    llg_dyn_value_array_t fresh = {0};
    fresh.element = dst->element;
    llg_value_cells_start(&fresh, src->size);
    llg_value_pages_walk_t walk = llg_value_pages_begin(src->cells);
    for (llg_value_page_t* page; (page = llg_value_pages_next(&walk));) {
        size_t first = (size_t)(page->number << LLG_VALUE_PAGE_SHIFT);
        size_t count = llg_value_page_count(src, page->number);
        for (size_t i = 0; i < count; ++i)
            (void)llg_value_cells_copy(&fresh, first + i, &page->cells[i]);
    }
    llg_native_refs_outdate_all(&dst->references);
    llg_dyn_value_release(dst);
    dst->cells = fresh.cells;
    dst->size = fresh.size;
    llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
               LLG_CONTAINER_CHANGED_CONTENTS | LLG_CONTAINER_CHANGED_SHAPE);
}

void llg_dyn_value_copy(llg_dyn_value_array_t* dst,
                        const llg_dyn_value_array_t* src) {
    if (dst == src) return;
    if (dst->cells || src->cells) {
        if (!llg_value_desc_compatible(dst->element, src->element)) goto replace;
        if (dst->size == src->size && (dst->cells || !dst->references)) {
            if (llg_dyn_value_copy_cells(dst, src))
                llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
                           LLG_CONTAINER_CHANGED_CONTENTS);
            return;
        }
        if (src->cells && dst->size != src->size) {
            llg_dyn_value_clone_cells(dst, src);
            return;
        }
    }
    /* An array of the same size with no element reference cannot observe its
     * storage being kept: only the elements that differ change, so a repeated
     * copy allocates nothing. */
    if (dst->size == src->size && !dst->references) {
        int32_t kind = dst->element->kind, changed = 0;
        int32_t handles = kind == LLG_VALUE_CHANDLE || kind == LLG_VALUE_OPAQUE ||
                      kind == LLG_VALUE_EVENT || kind == LLG_VALUE_PROCESS;
        if (handles && src->element->kind == kind) {
            llg_value_t* target = dst->data;
            const llg_value_t* source = src->data;
            size_t size = dst->size, i = 0;
            while (i < size) {
                /* A run of equal handles costs only its comparisons. */
                if (size - i >= 8) {
                    uintptr_t differ = 0;
                    for (size_t j = 0; j < 8; ++j)
                        differ |= (uintptr_t)target[i + j].value.handle ^
                                  (uintptr_t)source[i + j].value.handle;
                    if (!differ) {
                        i += 8;
                        continue;
                    }
                }
                if (target[i].value.handle != source[i].value.handle) {
                    llg_value_copy(&target[i], dst->element, &source[i]);
                    changed = 1;
                }
                ++i;
            }
        } else if (llg_value_desc_compatible(dst->element, src->element)) {
            for (size_t i = 0; i < dst->size; ++i) {
                if (llg_value_equal(&dst->data[i], &src->data[i])) continue;
                llg_value_copy(&dst->data[i], dst->element, &src->data[i]);
                changed = 1;
            }
        } else goto replace;
        if (changed)
            llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
                       LLG_CONTAINER_CHANGED_CONTENTS);
        return;
    }
replace:;
    size_t size = llg_checked_count((uint64_t)src->size, sizeof(llg_value_t));
    llg_dyn_value_new_count(dst, size, src);
}

/* llg_dyn_value_copy_range of a range above LLG_VALUE_DENSE_CELLS where an
 * array keeps lazy cells and the element holds no identity: the snapshot is
 * lazy too, so the copy costs the cells stored, not the range. */
static int32_t llg_dyn_value_copy_range_cells(llg_dyn_value_array_t* dst, int64_t to,
                                              const llg_dyn_value_array_t* src,
                                              int32_t from_known, int64_t from, size_t n) {
    llg_dyn_value_array_t snapshot = {0};
    snapshot.element = dst->element;
    llg_value_cells_start(&snapshot, n);
    /* A negative start selects no element, as on the dense path below. */
    if (from_known && from >= 0 && from < (int64_t)src->size) {
        uint64_t first = (uint64_t)from;
        if (src->cells) {
            llg_value_page_t** pages = NULL;
            size_t found = llg_value_pages_in_range(src, first, n, &pages);
            for (size_t p = 0; p < found; ++p) {
                uint64_t base = pages[p]->number << LLG_VALUE_PAGE_SHIFT;
                size_t cells = llg_value_page_count(src, pages[p]->number);
                for (size_t i = 0; i < cells; ++i) {
                    uint64_t position = base + i;
                    if (position < first || position - first >= n) continue;
                    (void)llg_value_cells_copy(&snapshot, (size_t)(position - first),
                                               &pages[p]->cells[i]);
                }
            }
            free(pages);
        } else {
            for (uint64_t i = 0; i < n && first + i < src->size; ++i)
                (void)llg_value_cells_copy(&snapshot, (size_t)i, &src->data[first + i]);
        }
    }
    int32_t changed = 0;
    if (to >= 0 && to < (int64_t)dst->size) {
        uint64_t first = (uint64_t)to;
        if (dst->cells) {
            /* The stored snapshot elements, then every cell of the range
             * against the snapshot (the default where it stores none). */
            llg_value_pages_walk_t walk = llg_value_pages_begin(snapshot.cells);
            for (llg_value_page_t* page; (page = llg_value_pages_next(&walk));) {
                uint64_t base = page->number << LLG_VALUE_PAGE_SHIFT;
                size_t cells = llg_value_page_count(&snapshot, page->number);
                for (size_t i = 0; i < cells; ++i) {
                    if (base + i >= (uint64_t)dst->size - first) continue;
                    changed |= llg_value_cells_copy(dst, (size_t)(first + base + i), &page->cells[i]);
                }
            }
            llg_value_page_t** pages = NULL;
            size_t found = llg_value_pages_in_range(dst, first, n, &pages);
            for (size_t p = 0; p < found; ++p) {
                uint64_t base = pages[p]->number << LLG_VALUE_PAGE_SHIFT;
                size_t cells = llg_value_page_count(dst, pages[p]->number);
                for (size_t i = 0; i < cells; ++i) {
                    uint64_t position = base + i;
                    if (position < first || position - first >= n) continue;
                    const llg_value_t* from_value =
                        llg_dyn_value_slot_read(&snapshot, (size_t)(position - first));
                    if (llg_value_equal(&pages[p]->cells[i], from_value)) continue;
                    llg_value_copy(&pages[p]->cells[i], dst->element, from_value);
                    changed = 1;
                }
            }
            free(pages);
        } else {
            for (uint64_t i = 0; i < n && first + i < dst->size; ++i) {
                llg_value_t* target = &dst->data[first + i];
                const llg_value_t* from_value = llg_dyn_value_slot_read(&snapshot, (size_t)i);
                if (llg_value_equal(target, from_value)) continue;
                llg_value_copy(target, dst->element, from_value);
                changed = 1;
            }
        }
    }
    llg_value_cells_release(&snapshot);
    return changed;
}

void llg_dyn_value_copy_range(llg_dyn_value_array_t* dst, sv4_t dst_start,
                              const llg_dyn_value_array_t* src,
                              sv4_t src_start, uint64_t count) {
    if (!llg_value_desc_compatible(dst->element, src->element))
        llg_container_fatal("incompatible recursive container element types");
    int64_t to = 0;
    if (!sv4_to_index_i64(dst_start, &to)) return;
    int64_t from = 0;
    int32_t from_known = sv4_to_index_i64(src_start, &from);
    size_t n = llg_checked_count(count, sizeof(llg_value_t));
    if ((dst->cells || src->cells) && n > LLG_VALUE_DENSE_CELLS &&
        !llg_value_desc_has_event(dst->element, 0)) {
        int32_t changed = llg_dyn_value_copy_range_cells(dst, to, src, from_known, from, n);
        llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
                   changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
        return;
    }
    /* Snapshot every selected source element (the default outside the
     * source) before the first write, so overlapping ranges of one array
     * read their old elements (SV 7.6). */
    llg_value_t* items = llg_alloc_items(n, sizeof(*items));
    if (n) memset(items, 0, n * sizeof(*items));
    for (size_t i = 0; i < n; ++i) {
        const llg_value_t* source = NULL;
        if (from_known && from >= 0 && (uint64_t)from <= SIZE_MAX - i &&
            (size_t)from + i < src->size)
            source = llg_dyn_value_slot_read(src, (size_t)from + i);
        llg_value_copy(&items[i], dst->element, source);
    }
    int32_t changed = 0;
    for (size_t i = 0; i < n; ++i) {
        if (to < 0 || (uint64_t)to > SIZE_MAX - i || (size_t)to + i >= dst->size)
            continue;
        if (dst->cells) {
            changed |= llg_value_cells_store(dst, (size_t)to + i, &items[i]);
            continue;
        }
        llg_value_t* target = &dst->data[(size_t)to + i];
        if (llg_value_equal(target, &items[i])) continue;
        if (llg_native_refs_live) {
            llg_value_replace_in_place(target, &items[i]);
        } else {
            llg_value_drop(target);
            *target = items[i]; // exclusive ownership transfer
        }
        memset(&items[i], 0, sizeof(items[i]));
        changed = 1;
    }
    for (size_t i = 0; i < n; ++i) llg_value_drop(&items[i]);
    free(items);
    llg_notify(dst->notify, dst->contents_dependency, dst->shape_dependency,
               changed ? LLG_CONTAINER_CHANGED_CONTENTS : 0);
}

/* SV 11.4.11 combines aggregates element by element, recursively: record
 * members and fixed-array items merge item by item and a nested container
 * element by element, so only leaves (packed, real, string and handle
 * values) are compared. A leaf that is not known equal takes its default. */
static void llg_dyn_value_merge_cells(llg_dyn_value_array_t* dst,
                                      const llg_dyn_value_array_t* a,
                                      const llg_dyn_value_array_t* b, size_t size);

static void llg_value_merge(llg_value_t* target, const llg_value_desc_t* desc,
                            const llg_value_t* a, const llg_value_t* b) {
    switch (desc->kind) {
        case LLG_VALUE_AGGREGATE:
        case LLG_VALUE_FIXED_ARRAY:
            llg_value_copy(target, desc, NULL);
            if (!target->value.items || !a->value.items || !b->value.items)
                return;
            for (size_t i = 0; i < desc->item_count; ++i)
                llg_value_merge(&target->value.items[i],
                                llg_value_item_desc(desc, i),
                                &a->value.items[i], &b->value.items[i]);
            return;
        case LLG_VALUE_FIXED_CELLS:
            llg_value_copy(target, desc, NULL);
            if (target->value.cells && a->value.cells && b->value.cells)
                llg_dyn_value_merge_cells(target->value.cells, a->value.cells, b->value.cells,
                                          target->value.cells->size);
            return;
        case LLG_VALUE_CONTAINER:
            llg_value_copy(target, desc, NULL);
            target->value.container = llg_nested_seq_merge(
                desc, a->value.container, b->value.container);
            return;
        default:
            llg_value_copy(target, desc,
                           llg_value_equality(a, b, 0) == LLG_VALUE_EQUAL
                               ? a
                               : NULL);
            return;
    }
}

/* An element only one operand has merges with the element default, so a
 * nested container keeps its size with default leaves; every other leaf
 * kind takes its default either way. */
static void llg_value_merge_present(llg_value_t* target,
                                    const llg_value_desc_t* desc,
                                    const llg_value_t* present) {
    llg_value_t fallback = {0};
    llg_value_default(&fallback, desc);
    llg_value_merge(target, desc, &fallback, present);
    llg_value_drop(&fallback);
}

static void llg_dyn_value_merge_at(llg_dyn_value_array_t* out,
                                   const llg_dyn_value_array_t* a,
                                   const llg_dyn_value_array_t* b, size_t i) {
    llg_value_t merged = {0};
    if (i < a->size && i < b->size)
        llg_value_merge(&merged, out->element, llg_dyn_value_slot_read(a, i),
                        llg_dyn_value_slot_read(b, i));
    else
        llg_value_merge_present(&merged, out->element,
                                llg_dyn_value_slot_read(i < a->size ? a : b, i));
    (void)llg_value_cells_store(out, i, &merged);
}

/* Whether `array` stores position `i`: every dense position, or one in a
 * page of lazy cells. */
static int32_t llg_dyn_value_stores(const llg_dyn_value_array_t* array, size_t i) {
    if (!array->cells) return i < array->size;
    return llg_value_page_find(array->cells, i >> LLG_VALUE_PAGE_SHIFT) != NULL;
}

/* Merge the positions `x` stores, skipping those `seen` (when given) stores. */
static void llg_dyn_value_merge_from(llg_dyn_value_array_t* out,
                                     const llg_dyn_value_array_t* a,
                                     const llg_dyn_value_array_t* b,
                                     const llg_dyn_value_array_t* x,
                                     const llg_dyn_value_array_t* seen) {
    if (!x->cells) {
        for (size_t i = 0; i < x->size; ++i)
            if (!seen || !llg_dyn_value_stores(seen, i)) llg_dyn_value_merge_at(out, a, b, i);
        return;
    }
    llg_value_pages_walk_t walk = llg_value_pages_begin(x->cells);
    for (llg_value_page_t* page; (page = llg_value_pages_next(&walk));) {
        size_t first = (size_t)(page->number << LLG_VALUE_PAGE_SHIFT);
        size_t count = llg_value_page_count(x, page->number);
        for (size_t i = 0; i < count; ++i)
            if (!seen || !llg_dyn_value_stores(seen, first + i))
                llg_dyn_value_merge_at(out, a, b, first + i);
    }
}

/* llg_dyn_value_merge where an operand keeps lazy cells: a position neither
 * operand stores merges two defaults into the default, so only the stored
 * positions are visited, into a lazy result. */
static void llg_dyn_value_merge_cells(llg_dyn_value_array_t* dst,
                                      const llg_dyn_value_array_t* a,
                                      const llg_dyn_value_array_t* b, size_t size) {
    llg_dyn_value_array_t merged = {0};
    merged.element = dst->element;
    llg_value_cells_start(&merged, size);
    llg_dyn_value_merge_from(&merged, a, b, a, NULL);
    llg_dyn_value_merge_from(&merged, a, b, b, a);
    llg_dyn_value_copy(dst, &merged);
    llg_value_cells_release(&merged);
}

void llg_dyn_value_merge(llg_dyn_value_array_t* dst,
                         const llg_dyn_value_array_t* a,
                         const llg_dyn_value_array_t* b) {
    if (!llg_value_desc_compatible(dst->element, a->element) ||
        !llg_value_desc_compatible(dst->element, b->element))
        llg_container_fatal("incompatible recursive container element types");
    size_t size = a->size > b->size ? a->size : b->size;
    if (a->cells || b->cells) {
        llg_dyn_value_merge_cells(dst, a, b, size);
        return;
    }
    llg_value_t* data = llg_alloc_items(size, sizeof(*data));
    if (size) memset(data, 0, size * sizeof(*data));
    for (size_t i = 0; i < size; ++i) {
        if (i < a->size && i < b->size)
            llg_value_merge(&data[i], dst->element, &a->data[i], &b->data[i]);
        else
            llg_value_merge_present(&data[i], dst->element,
                                    i < a->size ? &a->data[i] : &b->data[i]);
    }
    llg_dyn_value_commit(dst, data, size);
}

void llg_dyn_value_assign_reals(llg_dyn_value_array_t* dst,
                                const double* values, size_t count) {
    if (!dst->element || dst->element->kind != LLG_VALUE_REAL)
        llg_container_fatal("real assignment used with a non-real container");
    llg_value_t* data = llg_alloc_items(count, sizeof(*data));
    if (count) memset(data, 0, count * sizeof(*data));
    for (size_t i = 0; i < count; ++i) {
        llg_value_default(&data[i], dst->element);
        data[i].value.real = llg_value_real_convert(dst->element, values[i]);
    }
    llg_dyn_value_commit(dst, data, count);
}

void llg_dyn_value_assign_strings(llg_dyn_value_array_t* dst,
                                  llg_string_t* values, size_t count) {
    if (!dst->element || dst->element->kind != LLG_VALUE_STRING)
        llg_container_fatal("string assignment used with a non-string container");
    llg_value_t* data = llg_alloc_items(count, sizeof(*data));
    if (count) memset(data, 0, count * sizeof(*data));
    for (size_t i = 0; i < count; ++i) {
        llg_value_default(&data[i], dst->element);
        data[i].value.string = values[i];
        values[i] = (llg_string_t){0};
    }
    llg_dyn_value_commit(dst, data, count);
}

void llg_dyn_value_assign_chandles(llg_dyn_value_array_t* dst,
                                   void* const* values, size_t count) {
    if (!dst->element ||
        !llg_value_is_handle_kind(dst->element))
        llg_container_fatal("handle assignment used with an incompatible container");
    llg_value_t* data = llg_alloc_items(count, sizeof(*data));
    if (count) memset(data, 0, count * sizeof(*data));
    for (size_t i = 0; i < count; ++i) {
        llg_value_default(&data[i], dst->element);
        llg_value_store_handle(&data[i], values[i]);
    }
    llg_dyn_value_commit(dst, data, count);
}

size_t llg_dyn_value_size(const llg_dyn_value_array_t* array) {
    return array->size;
}

double llg_dyn_value_get_real(const llg_dyn_value_array_t* array, sv4_t index) {
    llg_value_t* value = llg_dyn_value_at(array, index);
    return value && value->desc->kind == LLG_VALUE_REAL
        ? value->value.real
        : 0.0;
}

static llg_string_t dyn_value_read_string(const llg_value_t* value) {
    return value && value->desc->kind == LLG_VALUE_STRING
        ? llg_string_clone(&value->value.string)
        : (llg_string_t){0};
}

static void* dyn_value_read_chandle(const llg_value_t* value) {
    return value && llg_value_is_handle_kind(value->desc)
        ? value->value.handle
        : NULL;
}

llg_string_t llg_dyn_value_get_string(const llg_dyn_value_array_t* array,
                                      sv4_t index) {
    return dyn_value_read_string(llg_dyn_value_at(array, index));
}

void* llg_dyn_value_get_chandle(const llg_dyn_value_array_t* array,
                                sv4_t index) {
    return dyn_value_read_chandle(llg_dyn_value_at(array, index));
}

sv4_t llg_dyn_value_get_nested(const llg_dyn_value_array_t* array,
                               const sv4_t* indices, size_t count) {
    llg_value_t* owner = llg_dyn_value_packed_owner(array, indices, count);
    if (owner) return llg_nested_seq_get_packed(owner, indices[count - 1]);
    llg_value_t* value = llg_dyn_value_nested_at(array, indices, count);
    if (value && value->desc->kind == LLG_VALUE_PACKED)
        return sv4_clone(&value->value.packed);
    return llg_value_nested_packed_default(array->element, count);
}

double llg_dyn_value_get_nested_real(const llg_dyn_value_array_t* array,
                                     const sv4_t* indices, size_t count) {
    llg_value_t* value = llg_dyn_value_nested_at(array, indices, count);
    return value && value->desc->kind == LLG_VALUE_REAL
        ? value->value.real
        : 0.0;
}

llg_string_t llg_dyn_value_get_nested_string(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count) {
    llg_value_t* value = llg_dyn_value_nested_at(array, indices, count);
    return value && value->desc->kind == LLG_VALUE_STRING
        ? llg_string_clone(&value->value.string)
        : (llg_string_t){0};
}

void* llg_dyn_value_get_nested_chandle(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count) {
    llg_value_t* value = llg_dyn_value_nested_at(array, indices, count);
    return value && llg_value_is_handle_kind(value->desc)
        ? value->value.handle
        : NULL;
}

int32_t llg_dyn_value_set_real(llg_dyn_value_array_t* array, sv4_t index,
                           double value) {
    llg_value_t* target = llg_dyn_value_write_at(array, index);
    if (!target || target->desc->kind != LLG_VALUE_REAL) return 0;
    value = llg_value_real_convert(target->desc, value);
    if (llg_value_real_same(target->value.real, value)) return 1;
    target->value.real = value;
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, LLG_CONTAINER_CHANGED_CONTENTS);
    return 1;
}

static int32_t dyn_value_store_string(llg_dyn_value_array_t* array, llg_value_t* target,
                                  llg_string_t value) {
    if (!target || target->desc->kind != LLG_VALUE_STRING) {
        llg_string_destroy(&value);
        return 0;
    }
    int32_t changed = target->value.string.len != value.len ||
                  (value.len &&
                   memcmp(target->value.string.data, value.data, value.len) != 0);
    if (changed) {
        llg_string_destroy(&target->value.string);
        target->value.string = value;
        llg_notify(array->notify, array->contents_dependency,
                   array->shape_dependency, LLG_CONTAINER_CHANGED_CONTENTS);
    } else {
        llg_string_destroy(&value);
    }
    return 1;
}

static int32_t dyn_value_store_chandle(llg_dyn_value_array_t* array, llg_value_t* target,
                                   void* value) {
    if (!target || !llg_value_is_handle_kind(target->desc))
        return 0;
    if (!llg_value_store_handle(target, value)) return 1;
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, LLG_CONTAINER_CHANGED_CONTENTS);
    return 1;
}

static int32_t dyn_value_string_is(const llg_value_t* current, const llg_string_t* value) {
    return current && current->desc && current->desc->kind == LLG_VALUE_STRING &&
           current->value.string.len == value->len &&
           (!value->len || memcmp(current->value.string.data, value->data, value->len) == 0);
}

/* A store of what a lazy array already reads creates no cell. */
int32_t llg_dyn_value_set_string(llg_dyn_value_array_t* array, sv4_t index,
                             llg_string_t value) {
    if (array->cells && dyn_value_string_is(llg_dyn_value_at(array, index), &value)) {
        llg_string_destroy(&value);
        return 1;
    }
    return dyn_value_store_string(array, llg_dyn_value_write_at(array, index), value);
}

int32_t llg_dyn_value_move_string_at(llg_dyn_value_array_t* array, uint64_t position,
                                 llg_string_t* value) {
    llg_value_t* target = llg_dyn_value_read_at(array, position);
    if (!target) {
        llg_string_destroy(value);
        return 0;
    }
    if (dyn_value_string_is(target, value)) {
        llg_string_destroy(value);
        return 1;
    }
    if (array->cells) target = llg_dyn_value_cell(array, position);
    llg_string_t* stored = &target->value.string;
    llg_string_destroy(stored);
    *stored = *value;
    *value = (llg_string_t){0};
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, LLG_CONTAINER_CHANGED_CONTENTS);
    return 1;
}

int32_t llg_dyn_value_set_chandle(llg_dyn_value_array_t* array, sv4_t index,
                              void* value) {
    if (array->cells) {
        const llg_value_t* current = llg_dyn_value_at(array, index);
        if (current && llg_value_is_handle_kind(current->desc) && current->value.handle == value)
            return 1;
    }
    return dyn_value_store_chandle(array, llg_dyn_value_write_at(array, index), value);
}

int32_t llg_dyn_value_store_chandle_at(llg_dyn_value_array_t* array, llg_value_t* target,
                                   void* value) {
    return dyn_value_store_chandle(array, target, value);
}

int32_t llg_dyn_value_set_nested(llg_dyn_value_array_t* array,
                             const sv4_t* indices, size_t count, sv4_t value) {
    int32_t change = 0;
    int32_t result = 0;
    llg_value_t* owner = llg_dyn_value_write_owner(array, indices, count, &change);
    if (owner) {
        result = llg_nested_seq_set_packed(owner, indices[count - 1], value,
                                           &change);
    } else {
        llg_value_t* target =
            llg_dyn_value_write_path(array, indices, count, &change);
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
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return result;
}

int32_t llg_dyn_value_set_nested_real(llg_dyn_value_array_t* array,
                                  const sv4_t* indices, size_t count,
                                  double value) {
    int32_t change = 0;
    llg_value_t* target =
        llg_dyn_value_nested_target(array, indices, count, &change);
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

int32_t llg_dyn_value_set_nested_string(llg_dyn_value_array_t* array,
                                    const sv4_t* indices, size_t count,
                                    llg_string_t value) {
    int32_t change = 0;
    llg_value_t* target =
        llg_dyn_value_nested_target(array, indices, count, &change);
    if (!target || target->desc->kind != LLG_VALUE_STRING) {
        llg_string_destroy(&value);
        return 0;
    }
    int32_t changed = target->value.string.len != value.len ||
                  (value.len &&
                   memcmp(target->value.string.data, value.data, value.len) != 0);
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

int32_t llg_dyn_value_set_nested_chandle(llg_dyn_value_array_t* array,
                                     const sv4_t* indices, size_t count,
                                     void* value) {
    int32_t change = 0;
    llg_value_t* target =
        llg_dyn_value_nested_target(array, indices, count, &change);
    if (!target || !llg_value_is_handle_kind(target->desc))
        return 0;
    if (llg_value_store_handle(target, value))
        change |= LLG_CONTAINER_CHANGED_CONTENTS;
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return 1;
}

static void llg_dyn_value_replace_from_packed(
    llg_dyn_value_array_t* dst, const llg_dyn_array_t* source) {
    if (!dst->element || !source ||
        (dst->element->kind != LLG_VALUE_PACKED &&
         dst->element->kind != LLG_VALUE_REAL))
        llg_container_fatal("packed source is incompatible with recursive container element");
    llg_value_t* data = llg_alloc_items(source->size, sizeof(*data));
    if (source->size) memset(data, 0, source->size * sizeof(*data));
    for (size_t i = 0; i < source->size; ++i) {
        llg_value_default(&data[i], dst->element);
        if (dst->element->kind == LLG_VALUE_PACKED) {
            sv4_t value = sv4_cast(*llg_dyn_cell_read(source, i), dst->element->packed_width,
                                   dst->element->packed_signed);
            if (dst->element->packed_two_state)
                sv4_replace(&value, sv4_to_two_state(value));
            sv4_move(&data[i].value.packed, &value);
        } else {
            data[i].value.real = llg_value_real_convert(
                dst->element, sv4_to_real(*llg_dyn_cell_read(source, i)));
        }
    }
    llg_dyn_value_commit(dst, data, source->size);
}

int32_t llg_dyn_value_set_nested_container(
    llg_dyn_value_array_t* array, const sv4_t* indices, size_t count,
    const llg_dyn_value_array_t* source) {
    const llg_value_desc_t* desc = llg_value_nested_desc(array->element, count);
    if (!desc || desc->kind != LLG_VALUE_CONTAINER || !source ||
        !llg_value_desc_compatible(desc->element, source->element))
        return 0;
    int32_t change = 0;
    llg_value_t* target =
        llg_dyn_value_nested_target(array, indices, count, &change);
    llg_value_t* scratch = NULL;
    if (target && llg_nested_seq_store(target, llg_seq_view_of_dyn_value(source, &scratch)))
        change |= LLG_CONTAINER_CHANGED_CONTENTS;
    free(scratch);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return target != NULL;
}

int32_t llg_dyn_value_set_nested_container_from_packed(
    llg_dyn_value_array_t* array, const sv4_t* indices, size_t count,
    const llg_dyn_array_t* source) {
    const llg_value_desc_t* desc = llg_value_nested_desc(array->element, count);
    if (!desc || desc->kind != LLG_VALUE_CONTAINER || !source ||
        !desc->element ||
        (desc->element->kind != LLG_VALUE_PACKED &&
         desc->element->kind != LLG_VALUE_REAL))
        return 0;
    int32_t change = 0;
    llg_value_t* target =
        llg_dyn_value_nested_target(array, indices, count, &change);
    sv4_t* scratch = NULL;
    if (target && llg_nested_seq_store(target, llg_seq_view_of_dyn(source, &scratch)))
        change |= LLG_CONTAINER_CHANGED_CONTENTS;
    free(scratch);
    llg_notify(array->notify, array->contents_dependency,
               array->shape_dependency, change);
    return target != NULL;
}
