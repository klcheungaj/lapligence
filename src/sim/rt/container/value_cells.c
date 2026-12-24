/* ---- Lazy cells of large fixed arrays of values -------------------------
 *
 * A fixed array of strings, handles, records or containers above
 * LLG_VALUE_DENSE_CELLS elements stores its elements on use: a page of
 * LLG_VALUE_PAGE_CELLS cells exists once one of them is written or must keep
 * an identity (a reference, an event), and a read of any other position reads
 * the array's default. Pages never move, so a cell's address is stable until
 * the array is destroyed. A hash of page numbers finds them: its cost follows
 * the pages in use, not the declared size. */

/* Arrays with at most this many elements keep one dense allocation. */
#ifndef LLG_VALUE_DENSE_CELLS
#define LLG_VALUE_DENSE_CELLS 4096u
#endif
/* A page of 16 cells keeps scattered writes near one cell of memory each
 * while dense writes pay one table entry per 16 cells
 * (docs/sim_performance_tradeoffs.md). */
#ifndef LLG_VALUE_PAGE_SHIFT
#define LLG_VALUE_PAGE_SHIFT 4u
#endif
#define LLG_VALUE_PAGE_CELLS ((uint64_t)1 << LLG_VALUE_PAGE_SHIFT)
#define LLG_VALUE_CELLS_INITIAL_BUCKETS 16u

typedef struct llg_value_page {
    struct llg_value_page* next;
    uint64_t number;
    llg_value_t cells[];
} llg_value_page_t;

struct llg_value_cells {
    llg_value_page_t** buckets;
    size_t capacity; /* a power of two, or 0 before the first page */
    size_t pages;
    /* The Table 7-1 default every position without a page reads. */
    llg_value_t empty;
    /* The element's default holds an event: each new element refers to a new
     * one (Table 6-7), so a read creates its cell to keep that identity. */
    uint8_t identities;
};

static int32_t llg_value_desc_has_event(const llg_value_desc_t* desc, size_t depth) {
    if (!desc || depth > LLG_VALUE_DESC_MAX_DEPTH) return 0;
    switch (desc->kind) {
        case LLG_VALUE_EVENT:
            return 1;
        case LLG_VALUE_AGGREGATE:
            for (size_t i = 0; i < desc->member_count; ++i)
                if (llg_value_desc_has_event(desc->members[i].value, depth + 1)) return 1;
            return 0;
        case LLG_VALUE_FIXED_ARRAY:
        case LLG_VALUE_FIXED_CELLS:
            return desc->item_count && llg_value_desc_has_event(desc->element, depth + 1);
        default:
            return 0;
    }
}

static size_t llg_value_page_slot(uint64_t number, size_t capacity) {
    uint64_t hash = number * UINT64_C(0x9e3779b97f4a7c15);
    return (size_t)(hash ^ (hash >> 32)) & (capacity - 1);
}

/* Positions of page `number` that lie inside the array. */
static size_t llg_value_page_count(const llg_dyn_value_array_t* array, uint64_t number) {
    uint64_t first = number << LLG_VALUE_PAGE_SHIFT;
    uint64_t rest = (uint64_t)array->size - first;
    return (size_t)(rest < LLG_VALUE_PAGE_CELLS ? rest : LLG_VALUE_PAGE_CELLS);
}

static uint64_t llg_value_pages_total(const llg_dyn_value_array_t* array) {
    return ((uint64_t)array->size + LLG_VALUE_PAGE_CELLS - 1) >> LLG_VALUE_PAGE_SHIFT;
}

static llg_value_page_t* llg_value_page_find(const llg_value_cells_t* cells, uint64_t number) {
    if (!cells->capacity) return NULL;
    llg_value_page_t* page = cells->buckets[llg_value_page_slot(number, cells->capacity)];
    while (page && page->number != number) page = page->next;
    return page;
}

static void llg_value_cells_grow(llg_value_cells_t* cells) {
    size_t capacity = cells->capacity ? cells->capacity * 2 : LLG_VALUE_CELLS_INITIAL_BUCKETS;
    if (capacity < cells->capacity) llg_container_fatal("container allocation size overflow");
    llg_value_page_t** buckets = llg_alloc_items(capacity, sizeof(*buckets));
    memset(buckets, 0, capacity * sizeof(*buckets));
    for (size_t b = 0; b < cells->capacity; ++b) {
        for (llg_value_page_t* page = cells->buckets[b]; page;) {
            llg_value_page_t* next = page->next;
            size_t slot = llg_value_page_slot(page->number, capacity);
            page->next = buckets[slot];
            buckets[slot] = page;
            page = next;
        }
    }
    free(cells->buckets);
    cells->buckets = buckets;
    cells->capacity = capacity;
}

/* The page holding `position`, created with the Table 6-7 initial value in
 * each of its cells. */
static llg_value_page_t* llg_value_page_make(const llg_dyn_value_array_t* array, uint64_t number) {
    llg_value_cells_t* cells = array->cells;
    llg_value_page_t* page = llg_value_page_find(cells, number);
    if (page) return page;
    if (cells->pages >= cells->capacity) llg_value_cells_grow(cells);
    size_t count = llg_value_page_count(array, number);
    page = llg_alloc_items(1, sizeof(*page) + count * sizeof(llg_value_t));
    memset(page, 0, sizeof(*page) + count * sizeof(llg_value_t));
    page->number = number;
    for (size_t i = 0; i < count; ++i)
        if (!llg_value_try_default_mode(&page->cells[i], array->element, 1))
            llg_msg_abort_allocation("container", 0, 0);
    size_t slot = llg_value_page_slot(number, cells->capacity);
    page->next = cells->buckets[slot];
    cells->buckets[slot] = page;
    ++cells->pages;
    return page;
}

static llg_value_t* llg_value_cell_find(const llg_dyn_value_array_t* array, uint64_t position) {
    llg_value_page_t* page = llg_value_page_find(array->cells, position >> LLG_VALUE_PAGE_SHIFT);
    return page ? &page->cells[position & (LLG_VALUE_PAGE_CELLS - 1)] : NULL;
}

llg_value_t* llg_dyn_value_cell(const llg_dyn_value_array_t* array, uint64_t position) {
    if (!array->cells || position >= array->size) return NULL;
    llg_value_page_t* page = llg_value_page_make(array, position >> LLG_VALUE_PAGE_SHIFT);
    return &page->cells[position & (LLG_VALUE_PAGE_CELLS - 1)];
}

llg_value_t* llg_dyn_value_cell_read(const llg_dyn_value_array_t* array, uint64_t position) {
    if (!array->cells || position >= array->size) return NULL;
    llg_value_t* cell = llg_value_cell_find(array, position);
    if (cell) return cell;
    return array->cells->identities ? llg_dyn_value_cell(array, position)
                                    : &array->cells->empty;
}

/* Read and write slots of any array: dense elements or lazy cells. */
static llg_value_t* llg_dyn_value_slot_read(const llg_dyn_value_array_t* array, size_t position) {
    return array->cells ? llg_dyn_value_cell_read(array, position) : &array->data[position];
}

static llg_value_t* llg_dyn_value_slot_write(const llg_dyn_value_array_t* array, size_t position) {
    return array->cells ? llg_dyn_value_cell(array, position) : &array->data[position];
}

static llg_value_cells_t* llg_value_cells_new(const llg_value_desc_t* element) {
    llg_value_cells_t* cells = llg_alloc_items(1, sizeof(*cells));
    memset(cells, 0, sizeof(*cells));
    if (!llg_value_try_default_mode(&cells->empty, element, 0))
        llg_msg_abort_allocation("container", 0, 0);
    cells->identities = (uint8_t)llg_value_desc_has_event(element, 0);
    return cells;
}

/* Drop every cell and the store of a lazy array, which keeps its size. */
static void llg_value_cells_release(llg_dyn_value_array_t* array) {
    llg_value_cells_t* cells = array->cells;
    if (!cells) return;
    for (size_t b = 0; b < cells->capacity; ++b) {
        for (llg_value_page_t* page = cells->buckets[b]; page;) {
            llg_value_page_t* next = page->next;
            size_t count = llg_value_page_count(array, page->number);
            for (size_t i = 0; i < count; ++i) llg_value_drop(&page->cells[i]);
            free(page);
            page = next;
        }
    }
    free(cells->buckets);
    llg_value_drop(&cells->empty);
    free(cells);
    array->cells = NULL;
}

/* Walk every page of a lazy array, in no particular order. */
typedef struct llg_value_pages_walk {
    const llg_value_cells_t* cells;
    size_t bucket;
    llg_value_page_t* page;
} llg_value_pages_walk_t;

static llg_value_page_t* llg_value_pages_next(llg_value_pages_walk_t* walk) {
    if (walk->page) walk->page = walk->page->next;
    while (!walk->page && walk->bucket < walk->cells->capacity)
        walk->page = walk->cells->buckets[walk->bucket++];
    return walk->page;
}

static llg_value_pages_walk_t llg_value_pages_begin(const llg_value_cells_t* cells) {
    llg_value_pages_walk_t walk = {cells, 0, NULL};
    return walk;
}

/* Whether every position of a lazy array lies in a page. */
static int32_t llg_value_cells_cover(const llg_dyn_value_array_t* array, uint64_t pages) {
    return pages >= llg_value_pages_total(array);
}

/* Store the owner `value` (consumed) at `position` of a lazy array. A default
 * value at a position without a cell creates none. Returns 1 on a change. */
static int32_t llg_value_cells_store(llg_dyn_value_array_t* array, uint64_t position,
                                     llg_value_t* value) {
    llg_value_t* cell = llg_value_cell_find(array, position);
    if (!cell && !array->cells->identities && llg_value_equal(value, &array->cells->empty)) {
        llg_value_drop(value);
        return 0;
    }
    if (!cell) cell = llg_dyn_value_cell(array, position);
    if (llg_value_equal(cell, value)) {
        llg_value_drop(value);
        return 0;
    }
    if (llg_native_refs_live || llg_nested_seq_pins_live) {
        llg_value_replace_in_place(cell, value);
    } else {
        llg_value_drop(cell);
        *cell = *value; // exclusive ownership transfer
    }
    memset(value, 0, sizeof(*value));
    return 1;
}

/* Copy `source` (borrowed) into `position` of a lazy array, as
 * llg_value_cells_store does with a fresh owner. */
static int32_t llg_value_cells_copy(llg_dyn_value_array_t* array, uint64_t position,
                                    const llg_value_t* source) {
    llg_value_t* cell = llg_value_cell_find(array, position);
    if (!cell) {
        if (!array->cells->identities && llg_value_equal(source, &array->cells->empty)) return 0;
        cell = llg_dyn_value_cell(array, position);
    }
    if (llg_value_equal(cell, source)) return 0;
    llg_value_copy(cell, array->element, source);
    return 1;
}

/* Give `array` an empty lazy store of `size` elements. */
static void llg_value_cells_start(llg_dyn_value_array_t* array, size_t size) {
    array->cells = llg_value_cells_new(array->element);
    array->size = size;
}

static int32_t llg_dyn_value_copy_cells(llg_dyn_value_array_t* dst,
                                        const llg_dyn_value_array_t* src);

static llg_dyn_value_array_t* llg_value_fixed_cells_new(const llg_value_desc_t* desc,
                                                       int32_t initial) {
    llg_dyn_value_array_t* array = llg_alloc_items(1, sizeof(*array));
    llg_dyn_value_init(array, desc->element);
    llg_value_cells_start(array, desc->item_count);
    if (!initial) array->cells->identities = 0;
    return array;
}

static void llg_value_fixed_cells_free(llg_dyn_value_array_t* array) {
    llg_value_pages_walk_t walk = llg_value_pages_begin(array->cells);
    for (llg_value_page_t* page; (page = llg_value_pages_next(&walk));) {
        size_t count = llg_value_page_count(array, page->number);
        for (size_t i = 0; i < count; ++i) llg_value_item_forget(&page->cells[i]);
    }
    llg_value_cells_release(array);
    free(array);
}

/* Copy the elements of `source`, a fixed array of the same element count,
 * into the cells of `dst`: only the elements that differ change. */
static void llg_value_fixed_cells_copy(llg_dyn_value_array_t* dst, const llg_value_t* source) {
    if (!source || !source->desc) return;
    const llg_value_desc_t* desc = source->desc;
    if (desc->kind == LLG_VALUE_FIXED_CELLS) {
        if (source->value.cells && source->value.cells->size == dst->size)
            (void)llg_dyn_value_copy_cells(dst, source->value.cells);
        return;
    }
    if (desc->kind != LLG_VALUE_FIXED_ARRAY || !source->value.items) return;
    size_t count = desc->item_count < dst->size ? desc->item_count : dst->size;
    for (size_t i = 0; i < count; ++i) (void)llg_value_cells_copy(dst, i, &source->value.items[i]);
}

/* Every element of a lazy array moved into one dense array of `size`
 * owners, positions without a cell holding their initial value; the cells
 * are left empty for llg_value_cells_put. */
static llg_value_t* llg_value_cells_take(llg_dyn_value_array_t* array) {
    size_t size = array->size;
    llg_value_t* data = llg_alloc_items(size, sizeof(*data));
    memset(data, 0, size * sizeof(*data));
    llg_value_pages_walk_t walk = llg_value_pages_begin(array->cells);
    for (llg_value_page_t* page; (page = llg_value_pages_next(&walk));) {
        size_t first = (size_t)(page->number << LLG_VALUE_PAGE_SHIFT);
        size_t count = llg_value_page_count(array, page->number);
        memcpy(&data[first], page->cells, count * sizeof(llg_value_t));
        memset(page->cells, 0, count * sizeof(llg_value_t));
    }
    for (size_t i = 0; i < size; ++i)
        if (!data[i].desc && !llg_value_try_default_mode(&data[i], array->element, 1))
            llg_msg_abort_allocation("container", 0, 0);
    return data;
}

/* Move the elements llg_value_cells_take gave back into their cells and free
 * `data`; a default element needs no new cell. */
static void llg_value_cells_put(llg_dyn_value_array_t* array, llg_value_t* data) {
    for (size_t i = 0; i < array->size; ++i) {
        llg_value_t* cell = llg_value_cell_find(array, i);
        if (cell && !cell->desc) {
            *cell = data[i];
            continue;
        }
        (void)llg_value_cells_store(array, i, &data[i]);
    }
    free(data);
}

/* The elements of `array` as one contiguous run for a reader: the dense
 * storage itself, or shallow copies of the cells and the default that borrow
 * them. Free `*scratch` once read, before the array changes. */
static const llg_value_t* llg_dyn_value_contiguous(const llg_dyn_value_array_t* array,
                                                   llg_value_t** scratch) {
    *scratch = NULL;
    if (!array->cells) return array->data;
    llg_value_t* data = llg_alloc_items(array->size, sizeof(*data));
    for (size_t i = 0; i < array->size; ++i) data[i] = *llg_dyn_value_slot_read(array, i);
    *scratch = data;
    return data;
}

const llg_value_t* llg_dyn_value_borrow_all(const llg_dyn_value_array_t* array,
                                            llg_value_t** scratch) {
    return llg_dyn_value_contiguous(array, scratch);
}

llg_value_t* llg_dyn_value_take_all(llg_dyn_value_array_t* array) {
    return array->cells ? llg_value_cells_take(array) : array->data;
}

void llg_dyn_value_put_all(llg_dyn_value_array_t* array, llg_value_t* data) {
    if (array->cells) llg_value_cells_put(array, data);
}

void llg_dyn_value_visit(const llg_dyn_value_array_t* array, llg_dyn_value_visit_fn visit,
                         void* context) {
    if (!array) return;
    if (!array->cells) {
        for (size_t i = 0; i < array->size; ++i) visit(context, &array->data[i]);
        return;
    }
    llg_value_pages_walk_t walk = llg_value_pages_begin(array->cells);
    for (llg_value_page_t* page; (page = llg_value_pages_next(&walk));) {
        size_t count = llg_value_page_count(array, page->number);
        for (size_t i = 0; i < count; ++i) visit(context, &page->cells[i]);
    }
}

/* Lazy cells compare the positions either array stores, then the two
 * defaults once for the positions neither stores. */
static int32_t llg_dyn_value_cells_equality(const llg_dyn_value_array_t* a,
                                            const llg_dyn_value_array_t* b,
                                            int32_t case_equality) {
    if (a->size != b->size) return LLG_VALUE_UNEQUAL;
    int32_t result = LLG_VALUE_EQUAL;
    if (!a->cells || !b->cells) {
        for (size_t i = 0; i < a->size && result != LLG_VALUE_UNEQUAL; ++i)
            result = llg_value_equality_fold(
                result, llg_value_equality(llg_dyn_value_slot_read(a, i),
                                           llg_dyn_value_slot_read(b, i), case_equality));
        return result;
    }
    uint64_t covered = a->cells->pages;
    llg_value_pages_walk_t walk = llg_value_pages_begin(a->cells);
    for (llg_value_page_t* page; result != LLG_VALUE_UNEQUAL && (page = llg_value_pages_next(&walk));) {
        size_t first = (size_t)(page->number << LLG_VALUE_PAGE_SHIFT);
        size_t count = llg_value_page_count(a, page->number);
        for (size_t i = 0; i < count && result != LLG_VALUE_UNEQUAL; ++i)
            result = llg_value_equality_fold(
                result, llg_value_equality(&page->cells[i], llg_dyn_value_slot_read(b, first + i),
                                           case_equality));
    }
    walk = llg_value_pages_begin(b->cells);
    for (llg_value_page_t* page; result != LLG_VALUE_UNEQUAL && (page = llg_value_pages_next(&walk));) {
        if (llg_value_page_find(a->cells, page->number)) continue;
        ++covered;
        size_t first = (size_t)(page->number << LLG_VALUE_PAGE_SHIFT);
        size_t count = llg_value_page_count(b, page->number);
        for (size_t i = 0; i < count && result != LLG_VALUE_UNEQUAL; ++i)
            result = llg_value_equality_fold(
                result, llg_value_equality(llg_dyn_value_slot_read(a, first + i), &page->cells[i],
                                           case_equality));
    }
    /* Unstored event elements of two arrays are distinct new events. */
    if (result != LLG_VALUE_UNEQUAL && !llg_value_cells_cover(a, covered))
        result = a->cells->identities && a != b
                     ? LLG_VALUE_UNEQUAL
                     : llg_value_equality_fold(result, llg_value_equality(&a->cells->empty,
                                                                          &b->cells->empty,
                                                                          case_equality));
    return result;
}

/* ---- Packed elements of large fixed arrays (llg_dyn_fixed) --------------
 *
 * A fixed array of packed elements above LLG_VALUE_DENSE_CELLS keeps them in
 * the same lazy store as values: cells of an element descriptor the store
 * owns. Every access goes through these helpers, so dense arrays keep their
 * `data` path. */

typedef struct llg_packed_cells {
    llg_dyn_value_array_t array; /* first: the store is freed through it */
    llg_value_desc_t element;
} llg_packed_cells_t;

static void llg_dyn_cells_start(llg_dyn_array_t* array, size_t size) {
    llg_packed_cells_t* cells = llg_alloc_items(1, sizeof(*cells));
    memset(cells, 0, sizeof(*cells));
    cells->element.kind = LLG_VALUE_PACKED;
    cells->element.packed_width = array->element_width;
    cells->element.packed_signed = array->element_signed;
    cells->element.packed_two_state = array->element_two_state;
    llg_dyn_value_init(&cells->array, &cells->element);
    llg_value_cells_start(&cells->array, size);
    array->cells = &cells->array;
    array->size = size;
}

static void llg_dyn_cells_release(llg_dyn_array_t* array) {
    if (!array->cells) return;
    llg_value_cells_release(array->cells);
    free(array->cells);
    array->cells = NULL;
}

/* Element `i` (below the size) for a read, which may be the default of an
 * element never stored, and for a write. */
static const sv4_t* llg_dyn_cell_read(const llg_dyn_array_t* array, size_t i) {
    return array->cells ? &llg_dyn_value_cell_read(array->cells, i)->value.packed
                        : &array->data[i];
}

static sv4_t* llg_dyn_cell_write(const llg_dyn_array_t* array, size_t i) {
    return array->cells ? &llg_dyn_value_cell(array->cells, i)->value.packed : &array->data[i];
}

/* Store the owner `value` (consumed) at `i`; returns 1 on a change. A
 * default value stores no cell. */
static int32_t llg_dyn_cell_store(llg_dyn_array_t* array, size_t i, sv4_t* value) {
    if (!array->cells) {
        if (sv4_same(array->data[i], *value)) {
            sv4_destroy(value);
            return 0;
        }
        sv4_move(&array->data[i], value);
        return 1;
    }
    llg_value_t cell = {array->cells->element, {.packed = *value}};
    memset(value, 0, sizeof(*value));
    return llg_value_cells_store(array->cells, i, &cell);
}

const sv4_t* llg_dyn_borrow_all(const llg_dyn_array_t* array, sv4_t** scratch) {
    *scratch = NULL;
    if (!array->cells) return array->data;
    sv4_t* data = llg_alloc_items(array->size, sizeof(*data));
    for (size_t i = 0; i < array->size; ++i) data[i] = *llg_dyn_cell_read(array, i);
    *scratch = data;
    return data;
}

sv4_t* llg_dyn_take_all(llg_dyn_array_t* array) {
    if (!array->cells) return array->data;
    sv4_t* data = llg_alloc_items(array->size, sizeof(*data));
    for (size_t i = 0; i < array->size; ++i) data[i] = sv4_clone(llg_dyn_cell_read(array, i));
    return data;
}

void llg_dyn_put_all(llg_dyn_array_t* array, sv4_t* data) {
    if (!array->cells) return;
    for (size_t i = 0; i < array->size; ++i) (void)llg_dyn_cell_store(array, i, &data[i]);
    free(data);
}
