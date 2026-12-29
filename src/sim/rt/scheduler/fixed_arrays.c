/* Lazy fixed cells never move: queued writes and selected dependencies retain
 * descriptor identity. Unvisited cells share only a read-only default.
 *
 * Cells live in blocks, so a cell has no allocation or links of its own. An
 * array of at most LLG_FIXED_PAGED_CELLS cells is paged: a block is one page of
 * positions, a page table finds it (one level up to LLG_FIXED_DIRECTORY_CELLS
 * cells, else a top table of lazily allocated directories), and an empty value
 * (width 0, which no cell of an array has) marks a position nobody touched. A
 * larger array is sparse: hashed cells fill blocks in order. */
struct llg_fixed_cell {
    uint64_t index;
    sv4_t value;
    struct llg_fixed_cell* bucket_next;
};

struct llg_fixed_block {
    struct llg_fixed_block *next, *address_next;
    llg_fixed_array_t* array;
    uint64_t first;         /* Paged: index of the first position. */
    uint16_t cells, used;   /* Paged: `used` is every position. */
    uint32_t registered;    /* In the address table. */
};

/* Pending ranges are disjoint and kept in a treap ordered by start, so a
 * read finds the range holding its cell in O(log n) and a row write replaces
 * the ranges of its interval in O(log n) plus the ranges it removes. A
 * uniform range holds its value in the array's cell type, so a read borrows
 * it in place; an image range computes each cell from `image`. */
struct llg_fixed_range {
    uint64_t start, count, source;
    int32_t two_state; /* Image ranges: X and Z read as 0. */
    sv4_t value;
    llg_fixed_image_t* image;
    llg_fixed_range_t *left, *right;
    uint64_t priority;
};

static _Noreturn void fixed_bad_state(const char* reason) {
    llg_msg(LLG_MSG_INTERNAL, NULL, "%s", reason);
    abort();
}

#define LLG_FIXED_INDEX_INITIAL_CAPACITY 16u
/* A paged array reaches a cell by position, with no hash, and a page's table
 * entry costs far less than a link in every cell. */
#define LLG_FIXED_PAGE_SHIFT 6u
#define LLG_FIXED_PAGE_CELLS (1u << LLG_FIXED_PAGE_SHIFT)
/* A directory holds the page pointers of LLG_FIXED_DIRECTORY_CELLS cells
 * (4 KiB). An array no larger has a single table of that size at most: its
 * cells are two loads away. A larger one finds a directory first. */
#define LLG_FIXED_DIRECTORY_SHIFT 9u
#define LLG_FIXED_DIRECTORY_PAGES (1u << LLG_FIXED_DIRECTORY_SHIFT)
#define LLG_FIXED_DIRECTORY_CELLS ((uint64_t)LLG_FIXED_DIRECTORY_PAGES << LLG_FIXED_PAGE_SHIFT)
/* The top table is allocated whole at an array's first cell, so it is what an
 * array that writes one cell pays besides that cell's page and directory.
 * Bounded at 32 KiB, it pages arrays up to 2^27 cells (2 GiB of cells if all
 * were written). Past that the hash costs only per written cell: a further
 * table level would allocate a page and a directory for each scattered cell
 * (measured in docs/sim_performance_tradeoffs.md). */
#define LLG_FIXED_TOP_DIRECTORIES 4096u
#define LLG_FIXED_PAGED_CELLS ((uint64_t)LLG_FIXED_TOP_DIRECTORIES * LLG_FIXED_DIRECTORY_CELLS)
#define LLG_FIXED_SPARSE_BLOCK_CELLS 32u
/* The address table files a block under the 4 KiB granule of its start. No
 * block is larger, so a cell's block starts in its granule or the one before. */
#define LLG_FIXED_ADDRESS_SHIFT 12u
/* A sampled save table halves after this many consecutive saving slots each
 * filled below 1/LLG_FIXED_SAMPLED_SHRINK_FILL of it. Halving leaves such a
 * slot below a quarter, under the growth limit of a half: no thrashing. */
#define LLG_FIXED_SAMPLED_SHRINK_SLOTS 64u
#define LLG_FIXED_SAMPLED_SHRINK_FILL 8u
_Static_assert(sizeof(struct llg_fixed_block) + LLG_FIXED_PAGE_CELLS * sizeof(sv4_t) <= 1u << LLG_FIXED_ADDRESS_SHIFT,
               "a page fits an address granule");
_Static_assert(sizeof(struct llg_fixed_block) + LLG_FIXED_SPARSE_BLOCK_CELLS * sizeof(struct llg_fixed_cell)
                   <= 1u << LLG_FIXED_ADDRESS_SHIFT,
               "a sparse block fits an address granule");
/* Only blocks of marked arrays are filed: nothing else asks. */
static struct llg_fixed_block** fixed_addresses;
static size_t fixed_address_capacity, fixed_address_count;
/* Bounds of the filed blocks: most writes are to signals outside them. */
static uintptr_t fixed_address_low = UINTPTR_MAX, fixed_address_high;
/* Arrays with a contents marker or sampled cells, and dense arrays with a
 * sampled cell image (sampling.c): with none, a write has no array to tell. */
static size_t fixed_marked_arrays;
/* Bounds of the cells of the dense arrays with an image; high is 0 without
 * images. */
static uintptr_t fixed_dense_low = UINTPTR_MAX, fixed_dense_high;
/* One bit per granule of 1 << fixed_dense_shift bytes from fixed_dense_map_low
 * up to fixed_dense_map_high, a range around those bounds: set where an
 * image's cells lie. The bounds span the static storage between the images
 * too, and a write there is told apart by this bit instead of a search of the
 * images. */
static uint64_t* fixed_dense_map;
static uint32_t fixed_dense_shift;
static uintptr_t fixed_dense_map_low, fixed_dense_map_high;
/* The map's size bound in bits; a wider span takes larger granules. */
#define LLG_SAMPLED_CELL_MAP_MAX_BITS (1u << 20)
/* The smallest granule, a cache line. */
#define LLG_SAMPLED_CELL_MAP_MIN_SHIFT 6u

/* Cells driven through an inertial delay, by address. Few cells ever are. */
struct llg_fixed_inertial {
    const sv4_t* target;
    const void* site;
    llg_inertial_t* handle;
    struct llg_fixed_inertial* next;
};
static struct llg_fixed_inertial** fixed_inertials;
static size_t fixed_inertial_capacity, fixed_inertial_count;

static size_t fixed_hash(uint64_t key) {
    key ^= key >> 30;
    key *= UINT64_C(0xbf58476d1ce4e5b9);
    key ^= key >> 27;
    key *= UINT64_C(0x94d049bb133111eb);
    return (size_t)(key ^ (key >> 31));
}

/* The bucket of cell `index` of a hashed array. A page of positions maps to
 * consecutive buckets from a hashed start, so neighbouring cells share cache
 * lines while strided ones still spread. */
static size_t fixed_cell_slot(uint64_t index, size_t capacity) {
    return (fixed_hash(index >> LLG_FIXED_PAGE_SHIFT) + (size_t)(index & (LLG_FIXED_PAGE_CELLS - 1))) &
           (capacity - 1);
}

static size_t fixed_grow(size_t capacity) {
    if (capacity > SIZE_MAX / 2) llg_fatal_allocation("fixed array index overflow", capacity, 2);
    return capacity ? capacity * 2 : LLG_FIXED_INDEX_INITIAL_CAPACITY;
}

static int32_t fixed_paged(const llg_fixed_array_t* array) {
    return array->total <= LLG_FIXED_PAGED_CELLS;
}

/* Page `page` of a paged array with a table, or NULL before its first cell. */
static inline sv4_t* fixed_page_of(const llg_fixed_array_t* array, uint64_t page) {
    if (array->total <= LLG_FIXED_DIRECTORY_CELLS) return array->pages[page];
    sv4_t** directory = array->directories[page >> LLG_FIXED_DIRECTORY_SHIFT];
    return directory ? directory[page & (LLG_FIXED_DIRECTORY_PAGES - 1)] : NULL;
}

static sv4_t* fixed_block_page(struct llg_fixed_block* block) {
    return (sv4_t*)(block + 1);
}

static llg_fixed_cell_t* fixed_block_sparse(struct llg_fixed_block* block) {
    return (llg_fixed_cell_t*)(block + 1);
}

/* The cells of one array in no particular order; adds during a walk are safe
 * only into another array. */
struct fixed_cursor {
    struct llg_fixed_block* block;
    uint32_t slot;
    int32_t paged;
    uint64_t index;
    sv4_t* value;
    const struct llg_fixed_block* peer_block;
    const sv4_t* peer;
};

static inline int32_t fixed_next(struct fixed_cursor* cursor) {
    for (; cursor->block; cursor->block = cursor->block->next, cursor->slot = 0) {
        struct llg_fixed_block* block = cursor->block;
        while (cursor->slot < block->used) {
            uint32_t slot = cursor->slot++;
            if (!cursor->paged) {
                cursor->index = fixed_block_sparse(block)[slot].index;
                cursor->value = &fixed_block_sparse(block)[slot].value;
                return 1;
            }
            if (llg_sv4_width(fixed_block_page(block)[slot])) {
                cursor->index = block->first + slot;
                cursor->value = &fixed_block_page(block)[slot];
                return 1;
            }
        }
    }
    return 0;
}

#define FIXED_EACH(cursor, array) \
    for (struct fixed_cursor cursor = {.block = (array)->blocks, .paged = fixed_paged(array)}; fixed_next(&cursor);)

static void fixed_address_reserve(void) {
    if (fixed_address_count < fixed_address_capacity / 2) return;
    size_t capacity = fixed_grow(fixed_address_capacity);
    struct llg_fixed_block** buckets = llg_checked_calloc(capacity, sizeof(*buckets), "fixed cell address index");
    for (size_t i = 0; i < fixed_address_capacity; ++i) {
        struct llg_fixed_block* block = fixed_addresses[i];
        while (block) {
            struct llg_fixed_block* next = block->address_next;
            size_t slot = fixed_hash((uint64_t)((uintptr_t)block >> LLG_FIXED_ADDRESS_SHIFT)) & (capacity - 1);
            block->address_next = buckets[slot];
            buckets[slot] = block;
            block = next;
        }
    }
    free(fixed_addresses);
    fixed_addresses = buckets;
    fixed_address_capacity = capacity;
}

static size_t fixed_block_bytes(const struct llg_fixed_block* block) {
    return sizeof(*block) + block->cells * (fixed_paged(block->array) ? sizeof(sv4_t) : sizeof(llg_fixed_cell_t));
}

static void fixed_dense_map_set(uintptr_t low, uintptr_t high) {
    size_t first = (size_t)((low - fixed_dense_map_low) >> fixed_dense_shift);
    size_t last = (size_t)((high - 1u - fixed_dense_map_low) >> fixed_dense_shift);
    for (size_t granule = first; granule <= last; granule++)
        fixed_dense_map[granule / 64u] |= 1ULL << (granule % 64u);
}

/* Registration time. An image inside the mapped range sets its granules; one
 * outside it rebuilds the map over a range three times the images' span, so
 * images registered in address order rebuild it a logarithmic number of
 * times. */
static void fixed_marked_dense_add(uintptr_t low, uintptr_t high) {
    ++fixed_marked_arrays;
    ++comb_observer_epoch;
    // A marked cell's record fires the contents marker (change_narrow_fits).
    if (LLG_CO_UNLIKELY(g.change_narrows)) change_narrow_promote_all();
    if (low < fixed_dense_low) fixed_dense_low = low;
    if (high > fixed_dense_high) fixed_dense_high = high;
    if (fixed_dense_map && low >= fixed_dense_map_low && high <= fixed_dense_map_high) {
        fixed_dense_map_set(low, high);
        return;
    }
    uintptr_t span = fixed_dense_high - fixed_dense_low;
    fixed_dense_map_low = fixed_dense_low > span ? fixed_dense_low - span : 0;
    fixed_dense_map_high =
        UINTPTR_MAX - fixed_dense_high > span ? fixed_dense_high + span : UINTPTR_MAX;
    uintptr_t mapped = fixed_dense_map_high - fixed_dense_map_low;
    uint32_t shift = LLG_SAMPLED_CELL_MAP_MIN_SHIFT;
    while ((mapped >> shift) >= LLG_SAMPLED_CELL_MAP_MAX_BITS) shift++;
    size_t granules = (size_t)(mapped >> shift) + 1u;
    free(fixed_dense_map);
    fixed_dense_map = (uint64_t*)llg_checked_calloc((granules + 63u) / 64u,
                                                    sizeof(*fixed_dense_map),
                                                    "sampled array cell map");
    fixed_dense_shift = shift;
    for (size_t i = 0; i < g.sampled_cell_index_count; i++) {
        const llg_sampled_cells_t* item = g.sampled_cell_index[i];
        fixed_dense_map_set(item->base, item->base + item->bytes);
    }
}

static void fixed_marked_dense_clear(size_t arrays) {
    fixed_marked_arrays -= arrays;
    fixed_dense_low = UINTPTR_MAX;
    fixed_dense_high = 0;
    free(fixed_dense_map);
    fixed_dense_map = NULL;
}

/* Whether `address` may lie within an image's cells. */
static int32_t fixed_dense_maybe(uintptr_t address) {
    if (address < fixed_dense_low || address >= fixed_dense_high) return 0;
    size_t granule = (size_t)((address - fixed_dense_map_low) >> fixed_dense_shift);
    return (int32_t)((fixed_dense_map[granule / 64u] >> (granule % 64u)) & 1u);
}

static void fixed_block_file(struct llg_fixed_block* block) {
    if (block->registered) return;
    fixed_address_reserve();
    size_t slot = fixed_hash((uint64_t)((uintptr_t)block >> LLG_FIXED_ADDRESS_SHIFT)) & (fixed_address_capacity - 1);
    block->address_next = fixed_addresses[slot];
    fixed_addresses[slot] = block;
    block->registered = 1;
    ++fixed_address_count;
    uintptr_t start = (uintptr_t)block;
    if (start < fixed_address_low) fixed_address_low = start;
    if (start + fixed_block_bytes(block) > fixed_address_high) fixed_address_high = start + fixed_block_bytes(block);
}

static void fixed_block_unfile(struct llg_fixed_block* block) {
    if (!block->registered) return;
    size_t slot = fixed_hash((uint64_t)((uintptr_t)block >> LLG_FIXED_ADDRESS_SHIFT)) & (fixed_address_capacity - 1);
    struct llg_fixed_block** link = &fixed_addresses[slot];
    while (*link != block) link = &(*link)->address_next;
    *link = block->address_next;
    if (!--fixed_address_count) {
        free(fixed_addresses);
        fixed_addresses = NULL;
        fixed_address_capacity = 0;
        fixed_address_low = UINTPTR_MAX;
        fixed_address_high = 0;
    }
}

static struct llg_fixed_block* fixed_block_of(const sv4_t* target) {
    uintptr_t address = (uintptr_t)target, granule = address >> LLG_FIXED_ADDRESS_SHIFT;
    if (address < fixed_address_low || address >= fixed_address_high) return NULL;
    for (int32_t before = 0; before < 2; ++before, --granule) {
        size_t slot = fixed_hash((uint64_t)granule) & (fixed_address_capacity - 1);
        for (struct llg_fixed_block* block = fixed_addresses[slot]; block; block = block->address_next) {
            uintptr_t start = (uintptr_t)block;
            if (address >= start && address - start < fixed_block_bytes(block)) return block;
        }
    }
    return NULL;
}

// Whether `cell` is a cell of `array` (a release looks its array up, cold).
static LLG_OUTLYING int32_t fixed_array_owns(const llg_fixed_array_t* array, const void* cell) {
    uintptr_t address = (uintptr_t)cell;
    for (const struct llg_fixed_block* block = array->blocks; block; block = block->next) {
        uintptr_t start = (uintptr_t)block;
        if (address >= start && address - start < fixed_block_bytes(block)) return 1;
    }
    return 0;
}

static struct llg_fixed_block* fixed_block_new(llg_fixed_array_t* array, uint64_t first, uint32_t cells, size_t cell_bytes) {
    struct llg_fixed_block* block = llg_checked_calloc(1, sizeof(*block) + cells * cell_bytes, "fixed array cells");
    block->array = array;
    block->first = first;
    block->cells = (uint16_t)cells;
    block->next = array->blocks;
    array->blocks = block;
    if (array->contents || array->sampled) fixed_block_file(block);
    return block;
}

// Out of line: only arrays read by sampled-value functions keep cell history,
// and the publication of every other cell should not carry its code.
static LLG_OUTLYING void fixed_sampled_record(llg_fixed_array_t* array, uint64_t index,
                                              sv4_t old);

// The block holding `target` when it is a cell of a marked fixed array, else
// NULL. A publication looks it up once for its sampled history and its
// contents marker.
static struct llg_fixed_block* fixed_array_block(const sv4_t* target) {
    // Predicted unmarked: a publication's hot path keeps only this test.
    if (LLG_CO_LIKELY(!fixed_marked_arrays || !fixed_address_capacity)) return NULL;
    return fixed_block_of(target);
}

/* Stands for the cells of the dense arrays with an image in a publication:
 * no contents marker and no saved cells, so only the end of the publication
 * (fixed_block_sampled_changed) tells it apart and lists the cell. */
static llg_fixed_array_t fixed_dense_array;
static struct llg_fixed_block fixed_dense_block = {.array = &fixed_dense_array};

/* A packed publication calls this once while `fixed_marked_arrays` is set.
 * It returns the block holding `target` when that is a cell of a marked
 * descriptor array, `fixed_dense_block` when it lies within the cells of the
 * dense arrays with an image, else NULL.
 * Nothing here calls out, and without images it is the block lookup alone:
 * the publication then keeps its values in the same registers (a call or a
 * different branch shape made GCC spill one on every publication). */
static struct llg_fixed_block* fixed_marked_written(const sv4_t* target) {
    if (LLG_CO_LIKELY(!fixed_dense_high))
        return fixed_address_capacity ? fixed_block_of(target) : NULL;
    if (fixed_address_capacity) {
        struct llg_fixed_block* block = fixed_block_of(target);
        if (block) return block;
    }
    return fixed_dense_maybe((uintptr_t)target) ? &fixed_dense_block : NULL;
}

// A real publication, or a store that publishes nothing (a private store, a
// quiet VPI put): only dense images can hold it.
static void fixed_dense_written(const void* target) {
    if (LLG_CO_LIKELY(!fixed_marked_arrays)) return;
    uintptr_t address = (uintptr_t)target;
    if (fixed_dense_maybe(address)) (void)sampled_cells_written(address);
}

static sv4_t* fixed_block_contents(const struct llg_fixed_block* block) {
    return block ? block->array->contents : NULL;
}

static LLG_WARM void fixed_block_sampled_changed(struct llg_fixed_block* block,
                                                 sv4_t* target, sv4_t old) {
    if (!block) return;
    if (LLG_CO_UNLIKELY(block == &fixed_dense_block)) {
        (void)sampled_cells_written((uintptr_t)target);
        return;
    }
    llg_fixed_array_t* array = block->array;
    if (LLG_CO_UNLIKELY(array->sampled != NULL)) {
        uint64_t index;
        if (fixed_paged(array)) index = block->first + (uint64_t)(target - fixed_block_page(block));
        else {
            size_t offset = (size_t)((const char*)target - (const char*)fixed_block_sparse(block));
            index = fixed_block_sparse(block)[offset / sizeof(llg_fixed_cell_t)].index;
        }
        fixed_sampled_record(array, index, old);
    }
}

// The contents marker of the array holding `target`, or NULL.
static sv4_t* fixed_array_contents_marker(const sv4_t* target) {
    return fixed_block_contents(fixed_array_block(target));
}

static int32_t fixed_array_contents_waited(const sv4_t* target) {
    if (!fixed_marked_arrays || !fixed_address_capacity) return 0;
    struct llg_fixed_block* block = fixed_block_of(target);
    return block && block->array->contents &&
           wait_source_armed(wait_source_find(block->array->contents));
}

static size_t fixed_inertial_slot(const sv4_t* target) {
    return fixed_hash((uint64_t)(uintptr_t)target) & (fixed_inertial_capacity - 1);
}

llg_inertial_t** llg_fixed_array_inertial(sv4_t* target, const void* site) {
    if (fixed_inertial_capacity)
        for (struct llg_fixed_inertial* entry = fixed_inertials[fixed_inertial_slot(target)]; entry; entry = entry->next)
            if (entry->target == target && entry->site == site) return &entry->handle;
    if (fixed_inertial_count >= fixed_inertial_capacity / 2) {
        struct llg_fixed_inertial** previous = fixed_inertials;
        size_t capacity = fixed_inertial_capacity;
        fixed_inertial_capacity = fixed_grow(capacity);
        fixed_inertials = llg_checked_calloc(fixed_inertial_capacity, sizeof(*fixed_inertials), "fixed inertial sites");
        for (size_t i = 0; i < capacity; ++i) {
            for (struct llg_fixed_inertial* entry = previous[i], *next; entry; entry = next) {
                next = entry->next;
                size_t slot = fixed_inertial_slot(entry->target);
                entry->next = fixed_inertials[slot];
                fixed_inertials[slot] = entry;
            }
        }
        free(previous);
    }
    struct llg_fixed_inertial* entry = llg_checked_calloc(1, sizeof(*entry), "fixed inertial site");
    size_t slot = fixed_inertial_slot(target);
    entry->target = target;
    entry->site = site;
    entry->next = fixed_inertials[slot];
    fixed_inertials[slot] = entry;
    ++fixed_inertial_count;
    return &entry->handle;
}

static void fixed_inertial_forget(const sv4_t* target) {
    if (!fixed_inertial_count) return;
    for (struct llg_fixed_inertial** link = &fixed_inertials[fixed_inertial_slot(target)]; *link;) {
        struct llg_fixed_inertial* entry = *link;
        if (entry->target != target) {
            link = &entry->next;
            continue;
        }
        *link = entry->next;
        free(entry);
        --fixed_inertial_count;
    }
    if (!fixed_inertial_count) {
        free(fixed_inertials);
        fixed_inertials = NULL;
        fixed_inertial_capacity = 0;
    }
}

static sv4_t fixed_read(const llg_fixed_array_t*, uint64_t);
static void fixed_ranges_destroy(llg_fixed_range_t*);
static const llg_fixed_range_t* fixed_range_at(const llg_fixed_range_t*, uint64_t);
static llg_fixed_range_t* fixed_ranges_window(const llg_fixed_range_t*, uint64_t, uint64_t, uint64_t, int32_t,
                                              const sv4_t*, const sv4_t*, const sv4_t*);
static void fixed_array_snapshot(llg_fixed_array_t*, const llg_fixed_array_t*, int32_t);
static void fixed_array_apply(llg_fixed_array_t*, const llg_fixed_array_t*);

static sv4_t* fixed_find(const llg_fixed_array_t* array, uint64_t index) {
    if (!array->capacity) return NULL;
    if (fixed_paged(array)) {
        if (index >= array->total) return NULL;
        sv4_t* page = fixed_page_of(array, index >> LLG_FIXED_PAGE_SHIFT);
        sv4_t* cell = page ? &page[index & (LLG_FIXED_PAGE_CELLS - 1)] : NULL;
        return cell && llg_sv4_width(*cell) ? cell : NULL;
    }
    size_t slot = fixed_cell_slot(index, array->capacity);
    for (llg_fixed_cell_t* cell = array->buckets[slot]; cell; cell = cell->bucket_next)
        if (cell->index == index) return &cell->value;
    return NULL;
}

/* The cell of `array` at the position of `cursor` in an array of its total:
 * two paged arrays pair up page by page, with no lookup per cell. */
static inline const sv4_t* fixed_peer(const llg_fixed_array_t* array, struct fixed_cursor* cursor) {
    if (!cursor->paged) return fixed_find(array, cursor->index);
    if (cursor->peer_block != cursor->block) {
        cursor->peer_block = cursor->block;
        cursor->peer = array->capacity ? fixed_page_of(array, cursor->block->first >> LLG_FIXED_PAGE_SHIFT) : NULL;
    }
    if (!cursor->peer) return NULL;
    const sv4_t* cell = &cursor->peer[cursor->slot - 1];
    return llg_sv4_width(*cell) ? cell : NULL;
}

void llg_fixed_array_init(llg_fixed_array_t* array, uint64_t total,
                          sv4_t initial, sv4_t* contents) {
    if (!array || !total || array->total || !llg_sv4_width(initial))
        fixed_bad_state("invalid fixed array initialization");
    array->total = total;
    array->initial = initial; /* Consumes the fresh default owner. */
    array->contents = contents;
    fixed_marked_arrays += contents != NULL;
    comb_observer_epoch += contents != NULL;
}

void llg_fixed_array_unobserved(llg_fixed_array_t* array) {
    fixed_marked_arrays -= array->contents != NULL;
    array->contents = NULL;
}

/* Preponed values of an array that a sampled expression selects into. A
 * registered signal is copied in every time slot; an array saves a cell's old
 * value on its first change of the slot instead, so unwritten cells stay
 * unmaterialized and a slot costs only what it writes. Entries are keyed by
 * index, not by cell address. A change that replaces the default also moves
 * unmaterialized cells, so the slot's first one keeps a whole image. */
struct llg_fixed_sampled_entry { uint64_t index; sv4_t old; };
struct llg_fixed_sampled {
    uint64_t time;
    size_t count, capacity;
    struct llg_fixed_sampled_entry* entries;
    /* Positions of the `count` filled entries. The table keeps the capacity a
     * burst of writes grew it to, so the reset at the next slot, and growth,
     * walk these instead of the whole table: a slot costs what it saved. */
    size_t* used;
    llg_fixed_array_t whole;
    int32_t has_whole;
    /* Consecutive saving slots below the shrink fill, while the table is
     * above its initial capacity. Last, so that no earlier field moves. */
    size_t sparse_slots;
};
#define LLG_FIXED_SAMPLED_FREE UINT64_MAX

void llg_fixed_array_sampled(llg_fixed_array_t* array) {
    if (!array || array->sampled) return;
    array->sampled = llg_checked_calloc(1, sizeof(*array->sampled), "fixed sampled values");
    ++fixed_marked_arrays;
    ++comb_observer_epoch;
    if (LLG_CO_UNLIKELY(g.change_narrows)) change_narrow_promote_all();
    for (struct llg_fixed_block* block = array->blocks; block; block = block->next) fixed_block_file(block);
}

static void fixed_sampled_clear(struct llg_fixed_sampled* sampled) {
    for (size_t i = 0; i < sampled->count; ++i) {
        struct llg_fixed_sampled_entry* entry = &sampled->entries[sampled->used[i]];
        entry->index = LLG_FIXED_SAMPLED_FREE;
        sv4_destroy(&entry->old);
    }
    sampled->count = 0;
    if (sampled->has_whole) llg_fixed_array_destroy(&sampled->whole);
    sampled->has_whole = 0;
}

/* Called on an empty table after a slot that saved `saved` values: a table
 * grown by a burst returns its memory once the bursts stop. */
static LLG_OUTLYING void fixed_sampled_settle(struct llg_fixed_sampled* sampled, size_t saved) {
    if (saved >= sampled->capacity / LLG_FIXED_SAMPLED_SHRINK_FILL) {
        sampled->sparse_slots = 0;
        return;
    }
    if (++sampled->sparse_slots < LLG_FIXED_SAMPLED_SHRINK_SLOTS) return;
    sampled->sparse_slots = 0;
    sampled->capacity /= 2;
    free(sampled->entries);
    free(sampled->used);
    sampled->entries = llg_checked_calloc(sampled->capacity, sizeof(*sampled->entries),
                                          "fixed sampled values");
    sampled->used = llg_checked_calloc(sampled->capacity / 2, sizeof(*sampled->used),
                                       "fixed sampled values");
    for (size_t i = 0; i < sampled->capacity; ++i)
        sampled->entries[i].index = LLG_FIXED_SAMPLED_FREE;
}

/* The saved values of the current slot, or NULL before its Preponed snapshot:
 * until then a write is itself what the snapshot will see. */
static struct llg_fixed_sampled* fixed_sampled_slot(llg_fixed_array_t* array) {
    struct llg_fixed_sampled* sampled = array->sampled;
    if (!g.sampled_time_valid || g.sampled_time != g.now) return NULL;
    if (sampled->time != g.now) {
        size_t saved = sampled->count;
        fixed_sampled_clear(sampled);
        // A table at its initial capacity has nothing to return.
        if (sampled->capacity > LLG_FIXED_INDEX_INITIAL_CAPACITY)
            fixed_sampled_settle(sampled, saved);
        sampled->time = g.now;
    }
    return sampled;
}

static struct llg_fixed_sampled_entry* fixed_sampled_slot_of(
    const struct llg_fixed_sampled* sampled, uint64_t index) {
    size_t slot = fixed_hash(index) & (sampled->capacity - 1);
    while (sampled->entries[slot].index != LLG_FIXED_SAMPLED_FREE &&
           sampled->entries[slot].index != index)
        slot = (slot + 1) & (sampled->capacity - 1);
    return &sampled->entries[slot];
}

static void fixed_sampled_reserve(struct llg_fixed_sampled* sampled) {
    if (sampled->count < sampled->capacity / 2) return;
    struct llg_fixed_sampled previous = *sampled;
    sampled->capacity = fixed_grow(previous.capacity);
    sampled->entries = llg_checked_calloc(sampled->capacity, sizeof(*sampled->entries),
                                          "fixed sampled values");
    /* At most half the table is filled after an insertion. */
    sampled->used = llg_checked_calloc(sampled->capacity / 2, sizeof(*sampled->used),
                                       "fixed sampled values");
    for (size_t i = 0; i < sampled->capacity; ++i)
        sampled->entries[i].index = LLG_FIXED_SAMPLED_FREE;
    for (size_t i = 0; i < previous.count; ++i) {
        const struct llg_fixed_sampled_entry* moved = &previous.entries[previous.used[i]];
        struct llg_fixed_sampled_entry* entry = fixed_sampled_slot_of(sampled, moved->index);
        *entry = *moved;
        sampled->used[i] = (size_t)(entry - sampled->entries);
    }
    free(previous.entries);
    free(previous.used);
}

static LLG_OUTLYING void fixed_sampled_record(llg_fixed_array_t* array, uint64_t index,
                                              sv4_t old) {
    struct llg_fixed_sampled* sampled = fixed_sampled_slot(array);
    if (!sampled || sampled->has_whole) return;
    fixed_sampled_reserve(sampled);
    struct llg_fixed_sampled_entry* entry = fixed_sampled_slot_of(sampled, index);
    if (entry->index == index) return;
    entry->index = index;
    entry->old = sv4_clone(&old);
    sampled->used[sampled->count++] = (size_t)(entry - sampled->entries);
}

/* Called before a change that replaces the default, while `array` still holds
 * the slot's values apart from the cells already saved. */
static void fixed_sampled_whole(llg_fixed_array_t* array) {
    struct llg_fixed_sampled* sampled = fixed_sampled_slot(array);
    if (!sampled || sampled->has_whole) return;
    fixed_array_snapshot(&sampled->whole, array, 0);
    sampled->has_whole = 1;
}

const sv4_t* llg_fixed_array_sampled_peek(const llg_fixed_array_t* array, uint64_t index) {
    if (!array || index >= array->total) fixed_bad_state("invalid fixed array index");
    if (array->owner) {
        if (array->origin == UINT64_MAX) return &array->initial;
        return llg_fixed_array_sampled_peek(array->owner, array->origin + index);
    }
    const struct llg_fixed_sampled* sampled = array->sampled;
    if (sampled && g.sampled_time_valid && g.sampled_time == g.now && sampled->time == g.now) {
        if (sampled->capacity) {
            const struct llg_fixed_sampled_entry* entry = fixed_sampled_slot_of(sampled, index);
            if (entry->index == index) return &entry->old;
        }
        if (sampled->has_whole) return llg_fixed_array_peek(&sampled->whole, index);
    }
    return llg_fixed_array_peek(array, index);
}

/* The value of the unstored cell `index` of an owner, borrowed in place: its
 * uniform range's value or the default; NULL for a cell of an image range. */
static const sv4_t* fixed_unstored(const llg_fixed_array_t* array, uint64_t index) {
    const llg_fixed_range_t* range = array->ranges ? fixed_range_at(array->ranges, index) : NULL;
    if (!range) return &array->initial;
    return range->image ? NULL : &range->value;
}

const sv4_t* llg_fixed_array_peek(const llg_fixed_array_t* array, uint64_t index) {
    if (!array || index >= array->total) fixed_bad_state("invalid fixed array index");
    if (array->owner) {
        if (array->origin == UINT64_MAX) return &array->initial;
        return llg_fixed_array_peek(array->owner, array->origin + index);
    }
    sv4_t* cell = fixed_find(array, index);
    if (cell) return cell;
    if (!array->ranges) return &array->initial;
    const sv4_t* value = fixed_unstored(array, index);
    /* An image cell has no value to borrow until it is computed and stored. */
    return value ? value : llg_fixed_array_cell((llg_fixed_array_t*)array, index);
}

/* The scratch value of llg_fixed_array_peek_read. */
static sv4_t fixed_peek_scratch = SV4_EMPTY;

const sv4_t* llg_fixed_array_peek_read(const llg_fixed_array_t* array, uint64_t index) {
    if (!array || index >= array->total) fixed_bad_state("invalid fixed array index");
    if (array->owner) {
        if (array->origin == UINT64_MAX) return &array->initial;
        return llg_fixed_array_peek_read(array->owner, array->origin + index);
    }
    sv4_t* cell = fixed_find(array, index);
    if (cell) return cell;
    const sv4_t* value = fixed_unstored(array, index);
    if (value) return value;
    sv4_replace(&fixed_peek_scratch, fixed_read(array, index));
    return &fixed_peek_scratch;
}

sv4_t llg_fixed_array_get(const llg_fixed_array_t* array, uint64_t index) {
    if (!array || index >= array->total) fixed_bad_state("invalid fixed array index");
    return fixed_read(array, index);
}

int32_t llg_fixed_array_cells_differ(const llg_fixed_array_t* array, uint64_t i, uint64_t j) {
    if (!array || i >= array->total || j >= array->total)
        fixed_bad_state("invalid fixed array index");
    const llg_fixed_array_t* owner = array->owner ? array->owner : array;
    if (array->owner) {
        if (array->origin == UINT64_MAX) return 0;
        i += array->origin;
        j += array->origin;
    }
    const sv4_t* first = fixed_find(owner, i);
    const sv4_t* second = fixed_find(owner, j);
    if (!first) first = fixed_unstored(owner, i);
    if (!second) second = fixed_unstored(owner, j);
    if (first && second) return first != second && !sv4_same(*first, *second);
    sv4_t a = fixed_read(owner, i), b = fixed_read(owner, j);
    int32_t differ = !sv4_same(a, b);
    sv4_destroy(&a);
    sv4_destroy(&b);
    return differ;
}

static sv4_t* fixed_page_position(llg_fixed_array_t* array, uint64_t index) {
    uint64_t pages = ((array->total - 1) >> LLG_FIXED_PAGE_SHIFT) + 1;
    int32_t one_level = array->total <= LLG_FIXED_DIRECTORY_CELLS;
    if (!array->capacity) {
        array->capacity = (size_t)(one_level ? pages : ((pages - 1) >> LLG_FIXED_DIRECTORY_SHIFT) + 1);
        array->pages = llg_checked_calloc(array->capacity,
                                          one_level ? sizeof(*array->pages) : sizeof(*array->directories),
                                          "fixed array pages");
    }
    size_t page = (size_t)(index >> LLG_FIXED_PAGE_SHIFT);
    sv4_t** slot;
    if (one_level) slot = &array->pages[page];
    else {
        sv4_t*** directory = &array->directories[page >> LLG_FIXED_DIRECTORY_SHIFT];
        if (!*directory) {
            /* The last directory holds only the pages left. */
            uint64_t left = pages - ((uint64_t)(page >> LLG_FIXED_DIRECTORY_SHIFT) << LLG_FIXED_DIRECTORY_SHIFT);
            *directory = llg_checked_calloc(left < LLG_FIXED_DIRECTORY_PAGES ? (size_t)left : LLG_FIXED_DIRECTORY_PAGES,
                                            sizeof(**directory), "fixed array page directory");
        }
        slot = &(*directory)[page & (LLG_FIXED_DIRECTORY_PAGES - 1)];
    }
    if (!*slot) {
        uint64_t first = (uint64_t)page << LLG_FIXED_PAGE_SHIFT, left = array->total - first;
        uint32_t cells = left < LLG_FIXED_PAGE_CELLS ? (uint32_t)left : LLG_FIXED_PAGE_CELLS;
        struct llg_fixed_block* block = fixed_block_new(array, first, cells, sizeof(sv4_t));
        block->used = block->cells;
        *slot = fixed_block_page(block);
    }
    return &(*slot)[index & (LLG_FIXED_PAGE_CELLS - 1)];
}

static sv4_t* fixed_sparse_add(llg_fixed_array_t* array, uint64_t index) {
    if (array->count >= array->capacity / 2) {
        size_t capacity = fixed_grow(array->capacity);
        llg_fixed_cell_t** buckets = llg_checked_calloc(capacity, sizeof(*buckets), "fixed array index");
        for (struct llg_fixed_block* block = array->blocks; block; block = block->next) {
            for (uint32_t i = 0; i < block->used; ++i) {
                llg_fixed_cell_t* cell = &fixed_block_sparse(block)[i];
                size_t slot = fixed_cell_slot(cell->index, capacity);
                cell->bucket_next = buckets[slot];
                buckets[slot] = cell;
            }
        }
        free(array->buckets);
        array->buckets = buckets;
        array->capacity = capacity;
    }
    struct llg_fixed_block* block = array->blocks;
    if (!block || block->used == block->cells)
        block = fixed_block_new(array, 0, LLG_FIXED_SPARSE_BLOCK_CELLS, sizeof(llg_fixed_cell_t));
    llg_fixed_cell_t* cell = &fixed_block_sparse(block)[block->used++];
    size_t slot = fixed_cell_slot(index, array->capacity);
    cell->index = index;
    cell->bucket_next = array->buckets[slot];
    array->buckets[slot] = cell;
    return &cell->value;
}

sv4_t* llg_fixed_array_cell(llg_fixed_array_t* array, uint64_t index) {
    if (!array || index >= array->total) fixed_bad_state("invalid fixed array index");
    if (array->owner) {
        if (array->origin == UINT64_MAX) fixed_bad_state("invalid writable fixed view");
        return llg_fixed_array_cell(array->owner, array->origin + index);
    }
    sv4_t* cell = fixed_find(array, index);
    if (cell) return cell;
    sv4_t value = fixed_read(array, index);
    cell = fixed_paged(array) ? fixed_page_position(array, index) : fixed_sparse_add(array, index);
    *cell = value; /* Consumes the fresh owner. */
    ++array->count;
    return cell;
}

void llg_fixed_array_reset(llg_fixed_array_t* array, sv4_t initial) {
    fixed_ranges_destroy(array->ranges);
    array->ranges = NULL;
    FIXED_EACH(cell, array) sv4_copy(cell.value, &initial);
    sv4_replace(&array->initial, initial);
}

void llg_fixed_array_destroy(void* object) {
    llg_fixed_array_t* array = object;
    fixed_ranges_destroy(array->ranges);
    FIXED_EACH(cell, array) {
        fixed_inertial_forget(cell.value);
        llg_clocking_forget_signal(cell.value);
        sv4_destroy(cell.value);
    }
    for (struct llg_fixed_block* block = array->blocks, *next; block; block = next) {
        next = block->next;
        fixed_block_unfile(block);
        free(block);
    }
    if (fixed_paged(array) && array->total > LLG_FIXED_DIRECTORY_CELLS)
        for (size_t i = 0; i < array->capacity; ++i) free(array->directories[i]);
    free(array->buckets);
    sv4_destroy(&array->initial);
    fixed_marked_arrays -= array->contents != NULL;
    if (array->sampled) {
        fixed_sampled_clear(array->sampled);
        free(array->sampled->entries);
        free(array->sampled->used);
        free(array->sampled);
        --fixed_marked_arrays;
    }
    *array = (llg_fixed_array_t){0};
}


struct fixed_publication { sv4_t* target; sv4_t old, value, replacement; };
struct fixed_transaction { size_t count; struct fixed_publication* cells; llg_fixed_range_t* ranges; sv4_t initial; };

/* A whole-array write leaves the forced bits of a forced cell (an element
 * force, SV 10.6.2); a forced cell is always materialized. */
static inline void fixed_publication_keep_forced(struct fixed_publication* entry) {
    if (g.forces_active && llg_is_forced(entry->target))
        force_keep_forced_bits(entry->target, &entry->value);
}

static void fixed_transaction_destroy(void* object) {
    struct fixed_transaction* transaction = object;
    for (size_t i = 0; i < transaction->count; ++i) {
        sv4_destroy(&transaction->cells[i].old);
        sv4_destroy(&transaction->cells[i].value);
        sv4_destroy(&transaction->cells[i].replacement);
    }
    free(transaction->cells);
    fixed_ranges_destroy(transaction->ranges);
    sv4_destroy(&transaction->initial);
}

/* A blocking copy between two arrays of one type whose represented cells
 * already pair up: only the cells that differ are written, without building
 * an image of the source. Returns 0, having changed nothing, when it does not
 * apply; `*unpaired` then says that a source cell has no destination yet,
 * which the image path does not add for a default-valued cell. Publication
 * walks the cells of `dst`, as on the image path, after every value is committed. */
static int32_t fixed_array_copy_in_place(llg_fixed_array_t* dst, const llg_fixed_array_t* src,
                                     int32_t two_state, int32_t* unpaired) {
    if (dst == src || g.private_evaluation || !sv4_same(dst->initial, src->initial)
        || llg_sv4_signed(dst->initial) != llg_sv4_signed(src->initial)
        || (two_state && sv4_is_unknown(src->initial)))
        return 0;
    size_t shared = 0, changed = 0;
    llg_value_scope_t* scope = NULL;
    struct fixed_transaction* prepared = NULL;
    uint32_t width = llg_sv4_width(dst->initial);
    int8_t sign = (int8_t)llg_sv4_signed(dst->initial);
    FIXED_EACH(cell, dst) {
        const sv4_t* source = fixed_peer(src, &cell);
        shared += source != NULL;
        const sv4_t* value = source ? source : &src->initial;
        if (sv4_same(*cell.value, *value) && !(two_state && sv4_is_unknown(*value))) continue;
        if (!prepared) {
            scope = llg_value_scope_begin_object(sizeof(*prepared), fixed_transaction_destroy);
            prepared = llg_value_scope_object(scope);
            prepared->cells = llg_checked_calloc(dst->count, sizeof(*prepared->cells), "fixed publication values");
        }
        struct fixed_publication* entry = &prepared->cells[prepared->count++];
        entry->target = cell.value;
        entry->old = sv4_clone(cell.value);
        entry->value = sv4_cast(*value, width, sign);
        if (two_state) sv4_replace(&entry->value, sv4_to_two_state(entry->value));
        fixed_publication_keep_forced(entry);
        entry->replacement = sv4_clone(&entry->value);
        ++changed;
    }
    if (shared != src->count) {
        if (scope) llg_value_scope_end(scope);
        *unpaired = 1;
        return 0;
    }
    for (size_t i = 0; i < changed; ++i)
        sv4_move(prepared->cells[i].target, &prepared->cells[i].replacement);
    for (size_t i = 0; i < changed; ++i) {
        struct fixed_publication* entry = &prepared->cells[i];
        if (!sv4_same(entry->old, entry->value)) sig_publish_changed(entry->target, entry->old, entry->value);
    }
    if (scope) llg_value_scope_end(scope);
    return 1;
}

/* `*value` with its `slice`-bit blocks in reverse order (SV 11.4.14.2), keeping
 * its cell type: the stream is unsigned. */
static void fixed_reverse_slices(sv4_t* value, uint32_t slice) {
    sv4_t streamed = sv4_stream(*value, slice, 1);
    sv4_replace(value, sv4_cast(streamed, llg_sv4_width(*value), (int8_t)llg_sv4_signed(*value)));
    sv4_destroy(&streamed);
}

static void fixed_array_simple_stream_copy(llg_fixed_array_t* dst, const llg_fixed_array_t* src,
                          int32_t two_state, int32_t nba, uint32_t slice) {
    if (region_is_read_only_now(g.current_region) && !region_private_store("fixed array write"))
        return;
    llg_value_scope_t* target_pin = value_target_pin(dst);
    if (dst->total != src->total) fixed_bad_state("fixed array copy shape mismatch");
    uint32_t width = llg_sv4_width(src->initial);
    if (slice && width % slice && slice % width) fixed_bad_state("unaligned fixed stream slice");
    int32_t unpaired = 0;
    if (!slice && !nba && fixed_array_copy_in_place(dst, src, two_state, &unpaired)) {
        if (target_pin) llg_value_scope_end(target_pin);
        return;
    }
    llg_value_scope_t* scope = llg_value_scope_begin_object(sizeof(llg_fixed_array_t), llg_fixed_array_destroy);
    llg_fixed_array_t* snapshot = llg_value_scope_object(scope);
    sv4_t initial = sv4_cast(src->initial, llg_sv4_width(dst->initial), llg_sv4_signed(dst->initial));
    if (slice && slice < width) fixed_reverse_slices(&initial, slice);
    if (two_state) {
        sv4_t converted = sv4_to_two_state(initial);
        sv4_move(&initial, &converted);
    }
    llg_fixed_array_init(snapshot, src->total, initial, NULL);
    FIXED_EACH(cell, src) {
        sv4_t value = sv4_cast(*cell.value, llg_sv4_width(dst->initial), llg_sv4_signed(dst->initial));
        if (slice && slice < width) fixed_reverse_slices(&value, slice);
        if (two_state) {
            sv4_t converted = sv4_to_two_state(value);
            sv4_move(&value, &converted);
        }
        uint64_t index = cell.index;
        if (slice) {
            uint64_t group = slice <= width ? 1 : slice / width;
            uint64_t low = src->total - 1 - index;
            uint64_t base = low / group * group;
            uint64_t count = src->total - base < group ? src->total - base : group;
            index = base + count - 1 - low % group;
        }
        if (!sv4_same(value, snapshot->initial))
            sv4_move(llg_fixed_array_cell(snapshot, index), &value);
        sv4_destroy(&value);
    }
    /* Allocate all missing destinations before the first publication. */
    FIXED_EACH(cell, snapshot) (void)llg_fixed_array_cell(dst, cell.index);
    if (nba) {
        llg_nba_t* update = new_nba(0);
        if (update) {
            update->kind = LLG_NBA_KIND_FIXED;
            update->fixed_target = dst;
            update->target_scope = value_scope_retain_target(dst);
            update->fixed_value = llg_checked_calloc(1, sizeof(*snapshot), "fixed array NBA snapshot");
            llg_fixed_array_init(update->fixed_value, snapshot->total, sv4_clone(&snapshot->initial), NULL);
            FIXED_EACH(cell, snapshot) sv4_copy(llg_fixed_array_cell(update->fixed_value, cell.index), cell.value);
            enqueue_nba(update);
        }
    } else {
        fixed_array_apply(dst, snapshot);
    }
    llg_value_scope_end(scope);
    /* Later copies of this pair run in place. */
    if (unpaired)
        FIXED_EACH(cell, src) (void)llg_fixed_array_cell(dst, cell.index);
    if (target_pin) llg_value_scope_end(target_pin);
}

static int32_t fixed_compare_leaf(const sv4_t* left, const sv4_t* right, int32_t case_eq) {
    /* Equal cells are the common case of a compare that goes on to the next
     * cell, and need no result value. */
    if (sv4_same(*left, *right) && (case_eq || !sv4_is_unknown(*left))) return 1;
    sv4_t result = case_eq ? sv4_case_eq(*left, *right) : sv4_eq(*left, *right);
    int32_t state = llg_sv4_state(result, 0);
    sv4_destroy(&result);
    return state;
}

/* Runtime `with` source over descriptor storage: reads each selected cell
 * through `peek`, so untouched cells are not materialized by the stream. */
sv4_t llg_fixed_array_stream_source(const llg_fixed_array_t* array,
                                    int64_t declaration_left, int64_t declaration_right,
                                    uint32_t element_width, sv4_t fallback,
                                    int32_t selector_kind, sv4_t first, sv4_t second) {
    int64_t left;
    int64_t right;
    size_t count;
    llg_fixed_stream_bounds(selector_kind, first, second, declaration_left,
                            declaration_right, &left, &right, &count);
    uint32_t width = count ? llg_fixed_stream_width(selector_kind, first, second, element_width) : 0;
    if (!width) {
        sv4_t empty = SV4_EMPTY;
        return empty;
    }
    sv4_t packed = sv4_zero(width, 0);
    uint32_t cursor = width;
    for (size_t i = 0; i < count; ++i) {
        int64_t offset = llg_fixed_stream_storage_offset(
            declaration_left, declaration_right, llg_fixed_stream_index_at(left, right, i));
        sv4_part_select_set(&packed, (int64_t)cursor - 1, (int64_t)(cursor - element_width),
                            offset < 0 ? fallback : *llg_fixed_array_peek_read(array, (uint64_t)offset));
        cursor -= element_width;
    }
    return packed;
}

int32_t llg_fixed_array_bitstream_source(llg_fixed_array_t* result, const llg_bitstream_t* stream,
                                     uint32_t cell_width) {
    if (!result || result->total) fixed_bad_state("invalid fixed stream operand");
    if (!stream->length) return 0;
    if (!cell_width || stream->length % cell_width)
        fixed_bad_state("bit stream fixed operand is not whole cells");
    uint64_t total = stream->length / cell_width;
    llg_fixed_array_init(result, total, sv4_zero(cell_width, 0), NULL);
    for (uint64_t i = 0; i < total; ++i) {
        sv4_t cell = llg_bitstream_bits(stream, i * cell_width, cell_width);
        if (!sv4_same(cell, result->initial)) sv4_move(llg_fixed_array_cell(result, i), &cell);
        sv4_destroy(&cell);
    }
    return 1;
}

void llg_bitstream_append_fixed_array(llg_bitstream_t* stream,
                                      const llg_fixed_array_t* array) {
    for (uint64_t index = 0; index < array->total; ++index)
        llg_bitstream_append_value(stream, *llg_fixed_array_peek_read(array, index));
}

void llg_real_column_assign(double* target, const double* source, uint64_t count) {
    for (uint64_t i = 0; i < count; ++i)
        if (!real_same(target[i], source[i])) llg_ba_d(&target[i], source[i]);
}

sv4_t llg_real_column_compare(const double* left, const double* right, uint64_t count, int32_t case_eq, int32_t negate) {
    int32_t equal = 1;
    if (case_eq) equal = memcmp(left, right, (size_t)count * sizeof(double)) == 0;
    else for (uint64_t index = 0; equal && index < count; ++index) equal = left[index] == right[index];
    return sv4_from_u64((uint64_t)(equal ^ !!negate), 1, 0);
}

sv4_t llg_fixed_array_compare(const llg_fixed_array_t* left,
                             const llg_fixed_array_t* right, int32_t case_eq, int32_t negate) {
    if (left->total != right->total) fixed_bad_state("fixed comparison shape mismatch");
    if (left->owner || right->owner || left->ranges || right->ranges) {
        /* Equal runs pair up, so unwritten cells compare once per run. */
        llg_fixed_runs_t a, b;
        llg_fixed_runs_begin(&a, left, 0, left->total, NULL);
        llg_fixed_runs_begin(&b, right, 0, right->total, NULL);
        const sv4_t *left_value = NULL, *right_value = NULL;
        uint64_t left_count = 0, right_count = 0;
        int32_t result = 1;
        while ((left_count || llg_fixed_runs_next(&a, &left_value, &left_count)) &&
               (right_count || llg_fixed_runs_next(&b, &right_value, &right_count))) {
            int32_t state = fixed_compare_leaf(left_value, right_value, case_eq);
            if (!state) {
                result = 0;
                break;
            }
            if (state > 1) result = 2;
            uint64_t step = left_count < right_count ? left_count : right_count;
            left_count -= step;
            right_count -= step;
        }
        llg_fixed_runs_end(&a);
        llg_fixed_runs_end(&b);
        if (!result) return sv4_from_u64((uint64_t)negate, 1, 0);
        return result > 1 ? sv4_x(1, 0) : sv4_from_u64((uint64_t)(result ^ !!negate), 1, 0);
    }
    int32_t result = 1;
    size_t represented = left->count, shared = 0;
    FIXED_EACH(cell, left) {
        const sv4_t* other = fixed_peer(right, &cell);
        shared += other != NULL;
        int32_t state = fixed_compare_leaf(cell.value, other ? other : &right->initial, case_eq);
        if (!state) return sv4_from_u64((uint64_t)negate, 1, 0);
        if (state > 1) result = 2;
    }
    /* Every cell of `right` was met above when all of them are shared. */
    if (shared != right->count) FIXED_EACH(cell, right) {
        if (fixed_find(left, cell.index)) continue;
        ++represented;
        int32_t state = fixed_compare_leaf(&left->initial, cell.value, case_eq);
        if (!state) return sv4_from_u64((uint64_t)negate, 1, 0);
        if (state > 1) result = 2;
    }
    if (represented < left->total) {
        int32_t state = fixed_compare_leaf(&left->initial, &right->initial, case_eq);
        if (!state) return sv4_from_u64((uint64_t)negate, 1, 0);
        if (state > 1) result = 2;
    }
    return result > 1 ? sv4_x(1, 0) : sv4_from_u64((uint64_t)(result ^ !!negate), 1, 0);
}

void llg_fixed_array_copy(llg_fixed_array_t* dst, const llg_fixed_array_t* src,
                          int32_t two_state, int32_t nba) {
    llg_fixed_array_stream_copy(dst, src, two_state, nba, 0);
}

void llg_fixed_array_fill(llg_fixed_array_t* dst, sv4_t value, int32_t two_state, int32_t nba) {
    llg_value_scope_t* scope = llg_value_scope_begin_object(sizeof(llg_fixed_array_t), llg_fixed_array_destroy);
    llg_fixed_array_t* source = llg_value_scope_object(scope);
    llg_fixed_array_init(source, dst->total, sv4_clone(&value), NULL);
    llg_fixed_array_copy(dst, source, two_state, nba);
    llg_value_scope_end(scope);
}

struct llg_fixed_image {
    size_t refs, count;
    llg_fixed_array_t* sources;
    uint64_t bit_count;
    uint32_t slice, cell_width;
    int32_t two_state, merge;
    /* A record-cell merge's period default and leaf starts; empty when
     * every cell is one leaf. */
    sv4_t cell_default, leaf_starts;
};

static void fixed_image_release(llg_fixed_image_t* image) {
    if (!image || --image->refs) return;
    for (size_t i = 0; i < image->count; ++i) llg_fixed_array_destroy(&image->sources[i]);
    free(image->sources);
    sv4_destroy(&image->cell_default);
    sv4_destroy(&image->leaf_starts);
    free(image);
}

static sv4_t fixed_convert(sv4_t value, uint32_t width, int32_t sign, int32_t two_state) {
    sv4_t result = sv4_cast(value, width, (int8_t)sign);
    if (two_state) sv4_replace(&result, sv4_to_two_state(result));
    return result;
}

/* Treap priorities: a hash of a creation count is deterministic and keeps the
 * expected depth logarithmic whatever order rows are written in. */
static uint64_t fixed_range_serial;

static llg_fixed_range_t* fixed_range_new(uint64_t start, uint64_t count) {
    llg_fixed_range_t* range = llg_checked_calloc(1, sizeof(*range), "fixed value range");
    range->start = start;
    range->count = count;
    range->priority = (uint64_t)fixed_hash(++fixed_range_serial);
    return range;
}

static void fixed_range_free(llg_fixed_range_t* range) {
    sv4_destroy(&range->value);
    fixed_image_release(range->image);
    free(range);
}

static void fixed_ranges_destroy(llg_fixed_range_t* range) {
    /* Rotating left children up frees the tree without recursion. */
    while (range) {
        llg_fixed_range_t* left = range->left;
        if (left) {
            range->left = left->right;
            left->right = range;
            range = left;
            continue;
        }
        llg_fixed_range_t* next = range->right;
        fixed_range_free(range);
        range = next;
    }
}

/* `*below` takes the ranges starting before `key`, `*rest` the others. */
static void fixed_ranges_split(llg_fixed_range_t* tree, uint64_t key, llg_fixed_range_t** below,
                               llg_fixed_range_t** rest) {
    while (tree) {
        if (tree->start < key) {
            *below = tree;
            below = &tree->right;
            tree = tree->right;
        } else {
            *rest = tree;
            rest = &tree->left;
            tree = tree->left;
        }
    }
    *below = NULL;
    *rest = NULL;
}

/* Every start in `left` is below every start in `right`. */
static llg_fixed_range_t* fixed_ranges_merge(llg_fixed_range_t* left, llg_fixed_range_t* right) {
    llg_fixed_range_t* root = NULL;
    llg_fixed_range_t** slot = &root;
    while (left && right) {
        if (left->priority >= right->priority) {
            *slot = left;
            slot = &left->right;
            left = left->right;
        } else {
            *slot = right;
            slot = &right->left;
            right = right->left;
        }
    }
    *slot = left ? left : right;
    return root;
}

/* The range holding cell `index`, or NULL. */
static const llg_fixed_range_t* fixed_range_at(const llg_fixed_range_t* tree, uint64_t index) {
    const llg_fixed_range_t* best = NULL;
    while (tree) {
        if (tree->start <= index) {
            best = tree;
            tree = tree->right;
        } else {
            tree = tree->left;
        }
    }
    return best && index - best->start < best->count ? best : NULL;
}

/* The first range starting after `index`, or NULL. */
static const llg_fixed_range_t* fixed_range_after(const llg_fixed_range_t* tree, uint64_t index) {
    const llg_fixed_range_t* best = NULL;
    while (tree) {
        if (tree->start > index) {
            best = tree;
            tree = tree->left;
        } else {
            tree = tree->right;
        }
    }
    return best;
}

static llg_fixed_range_t* fixed_ranges_last(llg_fixed_range_t* tree) {
    while (tree && tree->right) tree = tree->right;
    return tree;
}

static int32_t fixed_ranges_meet(const llg_fixed_range_t* left, const llg_fixed_range_t* right) {
    return !left->image && !right->image && left->start + left->count == right->start &&
           sv4_same(left->value, right->value);
}

/* `left` then `right` (as for merge); two uniform ranges of one value that
 * meet at the seam become one. */
static llg_fixed_range_t* fixed_ranges_join(llg_fixed_range_t* left, llg_fixed_range_t* right) {
    llg_fixed_range_t* last = fixed_ranges_last(left);
    if (last && right) {
        llg_fixed_range_t** slot = &right;
        while ((*slot)->left) slot = &(*slot)->left;
        llg_fixed_range_t* first = *slot;
        if (fixed_ranges_meet(last, first)) {
            last->count += first->count;
            *slot = first->right;
            fixed_range_free(first);
        }
    }
    return fixed_ranges_merge(left, right);
}

/* A copy of `range` over `[start, start + count)` whose first cell is the
 * range's cell `source`. A uniform value takes the cell type of `type` (NULL:
 * unchanged), and X and Z read as 0 when `two_state`. */
static llg_fixed_range_t* fixed_range_clone(const llg_fixed_range_t* range, uint64_t start, uint64_t count,
                                            uint64_t source, int32_t two_state, const sv4_t* type) {
    llg_fixed_range_t* result = fixed_range_new(start, count);
    if (range->image) {
        if (range->image->refs == SIZE_MAX) llg_fatal_allocation("fixed image references", SIZE_MAX, 1);
        ++range->image->refs;
        result->image = range->image;
        result->source = source;
        result->two_state = two_state || range->two_state;
    } else {
        result->value = type ? fixed_convert(range->value, llg_sv4_width(*type), llg_sv4_signed(*type), two_state)
                             : sv4_clone(&range->value);
    }
    return result;
}

/* Ranges in ascending order; a uniform range of the destination's default
 * (`redundant`) is left out, and one that meets the last of the same value
 * extends it. */
struct fixed_ranges_builder {
    llg_fixed_range_t *root, *last;
};

static void fixed_ranges_push(struct fixed_ranges_builder* built, llg_fixed_range_t* range,
                              const sv4_t* redundant) {
    if (!range->image && redundant && sv4_same(range->value, *redundant)) {
        fixed_range_free(range);
        return;
    }
    if (built->last && fixed_ranges_meet(built->last, range)) {
        built->last->count += range->count;
        fixed_range_free(range);
        return;
    }
    built->root = fixed_ranges_merge(built->root, range);
    built->last = range;
}

/* The ranges of `tree` within `[first, first + count)`, moved to start at
 * `target`, as for fixed_range_clone; with `fill`, the cells no range holds
 * take a uniform range of it. */
static llg_fixed_range_t* fixed_ranges_window(const llg_fixed_range_t* tree, uint64_t first, uint64_t count,
                                              uint64_t target, int32_t two_state, const sv4_t* type,
                                              const sv4_t* fill, const sv4_t* redundant) {
    struct fixed_ranges_builder built = {0};
    uint64_t at = first, end = first + count;
    const llg_fixed_range_t* range = fixed_range_at(tree, first);
    if (!range) range = fixed_range_after(tree, first);
    while (at < end) {
        if (range && range->start <= at) {
            uint64_t stop = range->start + range->count < end ? range->start + range->count : end;
            fixed_ranges_push(&built,
                              fixed_range_clone(range, target + (at - first), stop - at,
                                                range->source + (at - range->start), two_state, type),
                              redundant);
            at = stop;
            range = fixed_range_after(tree, range->start);
            continue;
        }
        uint64_t stop = range && range->start < end ? range->start : end;
        if (fill) {
            llg_fixed_range_t* uniform = fixed_range_new(target + (at - first), stop - at);
            uniform->value = fixed_convert(*fill, llg_sv4_width(*type), llg_sv4_signed(*type), two_state);
            fixed_ranges_push(&built, uniform, redundant);
        }
        at = stop;
    }
    return built.root;
}

/* `tree` with `[first, first + count)` holding just `ranges` (which lie in
 * it): the ranges reaching into the interval are cut at its bounds. */
static llg_fixed_range_t* fixed_ranges_assign(llg_fixed_range_t* tree, uint64_t first, uint64_t count,
                                              llg_fixed_range_t* ranges) {
    uint64_t end = first + count;
    llg_fixed_range_t *below, *inside, *above, *tail = NULL;
    fixed_ranges_split(tree, first, &below, &inside);
    fixed_ranges_split(inside, end, &inside, &above);
    llg_fixed_range_t* cut = fixed_ranges_last(below);
    llg_fixed_range_t* last = fixed_ranges_last(inside);
    llg_fixed_range_t* past = cut && cut->start + cut->count > end ? cut
        : last && last->start + last->count > end ? last : NULL;
    if (past)
        tail = fixed_range_clone(past, end, past->start + past->count - end, past->source + (end - past->start), 0,
                                 NULL);
    if (cut && cut->start + cut->count > first) cut->count = first - cut->start;
    fixed_ranges_destroy(inside);
    return fixed_ranges_join(fixed_ranges_join(below, ranges), fixed_ranges_join(tail, above));
}

static sv4_t fixed_image_read(const llg_fixed_image_t* image, uint64_t index) {
    if (image->merge) {
        /* SV 11.4.11: cells merge independently, and a record cell merges
         * leaf by leaf. */
        sv4_t left = fixed_read(&image->sources[0], index);
        sv4_t right = fixed_read(&image->sources[1], index);
        if (llg_sv4_width(image->cell_default)) {
            sv4_t merged = sv4_record_conditional_merge(left, right, image->cell_default,
                                                        image->leaf_starts);
            sv4_destroy(&left); sv4_destroy(&right);
            return merged;
        }
        int32_t state = fixed_compare_leaf(&left, &right, 0);
        sv4_destroy(&right);
        if (state == 1) return left;
        sv4_destroy(&left);
        return image->two_state ? sv4_zero(image->cell_width, 0) : sv4_x(image->cell_width, 0);
    }
    sv4_t result = sv4_zero(image->cell_width, 0);
    sv4_t cached = SV4_EMPTY;
    const llg_fixed_array_t* cached_source = NULL;
    uint64_t cached_index = UINT64_MAX;
    for (uint32_t bit = 0; bit < image->cell_width; ++bit) {
        uint64_t position = index * image->cell_width + (image->cell_width - 1 - bit);
        if (position >= image->bit_count) continue;
        if (image->slice) {
            uint64_t first_size = image->bit_count % image->slice;
            if (!first_size) first_size = image->slice;
            position = position < first_size ? image->bit_count - first_size + position
                : image->bit_count - first_size - ((position - first_size) / image->slice + 1) * image->slice
                    + (position - first_size) % image->slice;
        }
        const llg_fixed_array_t* source = NULL;
        uint64_t local = position;
        uint32_t width = 0;
        for (size_t i = 0; i < image->count; ++i) {
            width = llg_sv4_width(image->sources[i].initial);
            uint64_t bits = image->sources[i].total * width;
            if (local < bits) { source = &image->sources[i]; break; }
            local -= bits;
        }
        if (!source) fixed_bad_state("fixed stream source cursor overflow");
        uint64_t cell = local / width;
        if (cached_source != source || cached_index != cell) {
            sv4_replace(&cached, fixed_read(source, cell));
            cached_source = source;
            cached_index = cell;
        }
        uint32_t state = llg_sv4_state(cached, width - 1 - local % width);
        llg_sv4_set_state(&result, bit, image->two_state && state > 1 ? 0 : state);
    }
    sv4_destroy(&cached);
    return result;
}

static sv4_t fixed_read(const llg_fixed_array_t* array, uint64_t index) {
    if (index >= array->total) fixed_bad_state("fixed read exceeds view");
    if (array->owner) {
        return array->origin == UINT64_MAX ? sv4_clone(&array->initial)
            : fixed_read(array->owner, array->origin + index);
    }
    sv4_t* cell = fixed_find(array, index);
    if (cell) return sv4_clone(cell);
    const llg_fixed_range_t* range = array->ranges ? fixed_range_at(array->ranges, index) : NULL;
    if (!range) return sv4_clone(&array->initial);
    if (!range->image) return sv4_clone(&range->value);
    sv4_t value = fixed_image_read(range->image, range->source + index - range->start);
    sv4_t converted = fixed_convert(value, llg_sv4_width(array->initial), llg_sv4_signed(array->initial), range->two_state);
    sv4_destroy(&value);
    return converted;
}

void llg_fixed_array_view_init(llg_fixed_array_t* view, llg_fixed_array_t* owner, uint64_t origin, uint64_t total, int32_t two_state) {
    if (!view || !owner || !total || view->total) fixed_bad_state("invalid fixed view initialization");
    llg_fixed_array_init(view, total, two_state ? sv4_zero(llg_sv4_width(owner->initial), llg_sv4_signed(owner->initial))
        : sv4_x(llg_sv4_width(owner->initial), llg_sv4_signed(owner->initial)), NULL);
    view->owner = owner->owner ? owner->owner : owner;
    view->origin = origin == UINT64_MAX || owner->origin == UINT64_MAX || origin > owner->total || total > owner->total - origin
        ? UINT64_MAX : origin + owner->origin;
}

static void fixed_array_snapshot(llg_fixed_array_t* result, const llg_fixed_array_t* source, int32_t two_state) {
    const llg_fixed_array_t* owner = source->owner ? source->owner : source;
    uint64_t origin = source->owner ? source->origin : 0;
    sv4_t initial = fixed_convert(origin == UINT64_MAX ? source->initial : owner->initial,
        llg_sv4_width(source->initial), llg_sv4_signed(source->initial), two_state);
    llg_fixed_array_init(result, source->total, initial, NULL);
    if (origin == UINT64_MAX) return;
    result->ranges = fixed_ranges_window(owner->ranges, origin, source->total, 0, two_state, &result->initial, NULL,
                                         &result->initial);
    FIXED_EACH(cell, owner) {
        if (cell.index < origin || cell.index - origin >= source->total) continue;
        sv4_t value = fixed_convert(*cell.value, llg_sv4_width(initial), llg_sv4_signed(initial), two_state);
        sv4_move(llg_fixed_array_cell(result, cell.index - origin), &value);
    }
}

static void fixed_array_apply(llg_fixed_array_t* destination, const llg_fixed_array_t* snapshot) {
    llg_fixed_array_t* dst = destination->owner ? destination->owner : destination;
    uint64_t origin = destination->owner ? destination->origin : 0;
    if (origin == UINT64_MAX) return;
    if (destination->total != snapshot->total) fixed_bad_state("fixed publication shape mismatch");
    llg_value_scope_t* scope = llg_value_scope_begin_object(sizeof(struct fixed_transaction), fixed_transaction_destroy);
    struct fixed_transaction* prepared = llg_value_scope_object(scope);
    FIXED_EACH(cell, snapshot) (void)llg_fixed_array_cell(dst, origin + cell.index);
    /* A write of the whole array replaces its default and ranges. A write of
     * an interval keeps the default; there the snapshot's ranges, and its
     * default elsewhere, replace the ranges, which the commit cuts at the
     * interval's bounds. */
    int32_t whole = !origin && destination->total == dst->total;
    prepared->initial = sv4_clone(whole ? &snapshot->initial : &dst->initial);
    prepared->ranges = fixed_ranges_window(snapshot->ranges, 0, snapshot->total, origin, 0, &prepared->initial,
                                           whole ? NULL : &snapshot->initial, &prepared->initial);
    prepared->cells = llg_checked_calloc(dst->count, sizeof(*prepared->cells), "fixed publication values");
    FIXED_EACH(cell, dst) {
        if (cell.index < origin || cell.index - origin >= snapshot->total) continue;
        struct fixed_publication* entry = &prepared->cells[prepared->count++];
        entry->target = cell.value;
        entry->old = sv4_clone(cell.value);
        entry->value = fixed_read(snapshot, cell.index - origin);
        fixed_publication_keep_forced(entry);
        entry->replacement = sv4_clone(&entry->value);
    }
    int32_t default_changed = !whole || !sv4_same(dst->initial, prepared->initial) || dst->ranges || snapshot->ranges;
    if (dst->sampled && default_changed) fixed_sampled_whole(dst);
    /* Every owner and publication record is prepared before any value becomes
     * visible; only the cut of the ranges at an interval's bounds allocates
     * after this, and an allocation failure is fatal. */
    sv4_move(&dst->initial, &prepared->initial);
    if (whole) {
        llg_fixed_range_t* old_ranges = dst->ranges;
        dst->ranges = prepared->ranges;
        prepared->ranges = old_ranges;
    } else {
        dst->ranges = fixed_ranges_assign(dst->ranges, origin, snapshot->total, prepared->ranges);
        prepared->ranges = NULL;
    }
    for (size_t i = 0; i < prepared->count; ++i)
        sv4_move(prepared->cells[i].target, &prepared->cells[i].replacement);
    /* Observer callbacks run only after the complete image has been committed.
     * A private Postponed evaluation stores helper-owned cells unpublished. */
    for (size_t i = 0; i < prepared->count && !g.private_evaluation; ++i) {
        struct fixed_publication* entry = &prepared->cells[i];
        if (!sv4_same(entry->old, entry->value)) sig_publish_changed(entry->target, entry->old, entry->value);
    }
    if (default_changed) llg_dependency_changed(dst->contents);
    llg_value_scope_end(scope);
}

static void fixed_snapshot_publish(llg_fixed_array_t* dst, llg_fixed_array_t* snapshot, int32_t nba) {
    if (dst->owner && dst->origin == UINT64_MAX) return;
    if (nba) {
        llg_nba_t* update = new_nba(0);
        if (update) {
            update->kind = LLG_NBA_KIND_FIXED;
            update->fixed_target = dst;
            update->target_scope = value_scope_retain_target(dst);
            update->fixed_value = llg_checked_calloc(1, sizeof(*snapshot), "fixed array NBA image");
            *update->fixed_value = *snapshot;
            /* Snapshot cell identities are not exposed; keep their reverse-index owner accurate. */
            for (struct llg_fixed_block* block = snapshot->blocks; block; block = block->next) block->array = update->fixed_value;
            *snapshot = (llg_fixed_array_t){0};
            enqueue_nba(update);
        }
    } else fixed_array_apply(dst, snapshot);
}

/* Snapshot `count` stream sources into one lazily read bit image whose cells
 * are `cell_width` bits; cell bits past the sources read zero. */
static llg_fixed_image_t* fixed_stream_image(const llg_fixed_array_t* const* sources, size_t count, uint32_t slice, uint32_t cell_width, int32_t two_state) {
    llg_fixed_image_t* image = llg_checked_calloc(1, sizeof(*image), "fixed stream image");
    image->refs = 1; image->count = count; image->slice = slice;
    image->cell_width = cell_width; image->two_state = two_state;
    image->sources = llg_checked_calloc(count, sizeof(*image->sources), "fixed stream sources");
    for (size_t i = 0; i < count; ++i) {
        fixed_array_snapshot(&image->sources[i], sources[i], 0);
        uint64_t width = llg_sv4_width(sources[i]->initial);
        if (sources[i]->total > (UINT64_MAX - image->bit_count) / width) fixed_bad_state("fixed stream width overflow");
        image->bit_count += sources[i]->total * width;
    }
    return image;
}

/* Every operand may be empty (a runtime `with` selection of no elements), so
 * a stream of no sources publishes zeros: the empty stream is left-justified
 * and zero-filled (SV 11.4.14). */
void llg_fixed_array_stream_segments(llg_fixed_array_t* dst, const llg_fixed_array_t* const* sources, size_t count, int32_t two_state, int32_t nba, uint32_t slice) {
    if (region_is_read_only_now(g.current_region) && !region_private_store("fixed array stream"))
        return;
    llg_value_scope_t* pin = value_target_pin(dst);
    llg_value_scope_t* scope = llg_value_scope_begin_object(sizeof(llg_fixed_array_t), llg_fixed_array_destroy);
    llg_fixed_array_t* snapshot = llg_value_scope_object(scope);
    if (!count) {
        llg_fixed_array_init(snapshot, dst->total, sv4_zero(llg_sv4_width(dst->initial), llg_sv4_signed(dst->initial)), NULL);
    } else if (count == 1 && !slice && dst->total == sources[0]->total && llg_sv4_width(dst->initial) == llg_sv4_width(sources[0]->initial)) {
        fixed_array_snapshot(snapshot, sources[0], two_state);
    } else {
        llg_fixed_image_t* image = fixed_stream_image(sources, count, slice, llg_sv4_width(dst->initial), two_state);
        if (dst->total > UINT64_MAX / image->cell_width || image->bit_count > dst->total * image->cell_width) {
            fixed_image_release(image);
            fixed_bad_state("fixed stream exceeds destination");
        }
        llg_fixed_array_init(snapshot, dst->total, sv4_zero(image->cell_width, llg_sv4_signed(dst->initial)), NULL);
        llg_fixed_range_t* range = fixed_range_new(0, dst->total);
        range->image = image; snapshot->ranges = range;
    }
    fixed_snapshot_publish(dst, snapshot, nba);
    llg_value_scope_end(scope);
    if (pin) llg_value_scope_end(pin);
}

static uint32_t fixed_gcd(uint32_t a, uint32_t b) {
    while (b) { uint32_t t = a % b; a = b; b = t; }
    return a;
}

int32_t llg_fixed_array_stream_value(llg_fixed_array_t* result, const llg_fixed_array_t* const* sources, size_t count, uint32_t slice) {
    if (!result || result->total) fixed_bad_state("invalid fixed stream operand");
    /* The common divisor of every source cell width divides the stream
     * width, so the image has no padding cells. */
    uint32_t cell_width = 0;
    for (size_t i = 0; i < count; ++i) cell_width = fixed_gcd(cell_width, llg_sv4_width(sources[i]->initial));
    if (!count) return 0;
    llg_fixed_image_t* image = fixed_stream_image(sources, count, slice, cell_width, 0);
    llg_fixed_array_init(result, image->bit_count / cell_width, sv4_zero(cell_width, 0), NULL);
    llg_fixed_range_t* range = fixed_range_new(0, result->total);
    range->image = image; result->ranges = range;
    return 1;
}

int32_t llg_fixed_array_packed_source(llg_fixed_array_t* result, sv4_t value, uint32_t cell_width) {
    if (!result || result->total) fixed_bad_state("invalid fixed stream operand");
    uint32_t width = llg_sv4_width(value);
    if (!width) return 0;
    if (!cell_width || width % cell_width) fixed_bad_state("packed fixed operand is not whole cells");
    uint64_t total = width / cell_width;
    llg_fixed_array_init(result, total, sv4_zero(cell_width, 0), NULL);
    for (uint64_t i = 0; i < total; ++i) {
        int64_t high = (int64_t)(width - i * cell_width) - 1;
        sv4_t cell = sv4_part_select(value, high, high - (int64_t)cell_width + 1);
        if (!sv4_same(cell, result->initial)) sv4_move(llg_fixed_array_cell(result, i), &cell);
        sv4_destroy(&cell);
    }
    return 1;
}

void llg_fixed_array_dense_source(llg_fixed_array_t* result, const sv4_t* cells,
                                  uint64_t origin, uint64_t total, sv4_t fallback) {
    if (!result || result->total || !cells || !total) fixed_bad_state("invalid fixed stream operand");
    llg_fixed_array_init(result, total, sv4_clone(&fallback), NULL);
    if (origin == UINT64_MAX) return;
    for (uint64_t i = 0; i < total; ++i)
        if (!sv4_same(cells[origin + i], result->initial)) sv4_copy(llg_fixed_array_cell(result, i), &cells[origin + i]);
}

/* The packed image of a native item: record members run from the most
 * significant bits, as in a fixed array cell. */
static sv4_t fixed_item_image(const llg_value_t* item) {
    const llg_value_desc_t* desc = item->desc;
    if (desc->kind == LLG_VALUE_PACKED) return sv4_clone(&item->value.packed);
    if (desc->kind != LLG_VALUE_AGGREGATE && desc->kind != LLG_VALUE_FIXED_ARRAY &&
        desc->kind != LLG_VALUE_FIXED_CELLS)
        fixed_bad_state("native item has no packed image");
    sv4_t image = fixed_item_image(llg_value_item_read(item, 0));
    for (size_t i = 1; i < desc->item_count; ++i) {
        sv4_t part = fixed_item_image(llg_value_item_read(item, i));
        sv4_replace(&image, sv4_concat(image, part));
        sv4_destroy(&part);
    }
    return image;
}

/* Store the bits of `image` below `*low`, most significant member first. */
static void fixed_item_store(llg_value_t* item, sv4_t image, uint32_t* low) {
    const llg_value_desc_t* desc = item->desc;
    if (desc->kind == LLG_VALUE_PACKED) {
        uint32_t width = llg_sv4_width(item->value.packed);
        *low -= width;
        sv4_t part = sv4_part_select(image, (int64_t)*low + width - 1, *low);
        llg_sv4_set_signed(&part, llg_sv4_signed(item->value.packed));
        sv4_move(&item->value.packed, &part);
        return;
    }
    if (desc->kind != LLG_VALUE_AGGREGATE && desc->kind != LLG_VALUE_FIXED_ARRAY &&
        desc->kind != LLG_VALUE_FIXED_CELLS)
        fixed_bad_state("native item has no packed image");
    for (size_t i = 0; i < desc->item_count; ++i)
        fixed_item_store(llg_value_item_at(item, i), image, low);
}

void llg_fixed_array_items_source(llg_fixed_array_t* result, const llg_value_t* item,
                                  sv4_t fallback) {
    if (!result || result->total || !item ||
        (item->desc->kind != LLG_VALUE_FIXED_ARRAY && item->desc->kind != LLG_VALUE_FIXED_CELLS))
        fixed_bad_state("invalid fixed stream operand");
    llg_fixed_array_init(result, item->desc->item_count, sv4_clone(&fallback), NULL);
    for (uint64_t i = 0; i < result->total; ++i) {
        sv4_t cell = fixed_item_image(llg_value_item_read(item, (size_t)i));
        if (!sv4_same(cell, result->initial)) sv4_move(llg_fixed_array_cell(result, i), &cell);
        sv4_destroy(&cell);
    }
}

void llg_fixed_array_items_store(llg_value_t* item, const llg_fixed_array_t* array,
                                 uint64_t origin) {
    if (!item || !array ||
        (item->desc->kind != LLG_VALUE_FIXED_ARRAY && item->desc->kind != LLG_VALUE_FIXED_CELLS) ||
        origin > array->total || item->desc->item_count > array->total - origin)
        fixed_bad_state("invalid native fixed array item");
    for (uint64_t i = 0; i < item->desc->item_count; ++i) {
        const sv4_t* cell = llg_fixed_array_peek_read(array, origin + i);
        uint32_t low = llg_sv4_width(*cell);
        fixed_item_store(llg_value_item_at(item, (size_t)i), *cell, &low);
    }
}

void llg_dense_cells_items_store(llg_value_t* item, const sv4_t* cells, uint64_t total) {
    if (!item || !cells ||
        (item->desc->kind != LLG_VALUE_FIXED_ARRAY && item->desc->kind != LLG_VALUE_FIXED_CELLS) ||
        item->desc->item_count != total)
        fixed_bad_state("invalid native fixed array item");
    for (uint64_t i = 0; i < total; ++i) {
        uint32_t low = llg_sv4_width(cells[i]);
        fixed_item_store(llg_value_item_at(item, (size_t)i), cells[i], &low);
    }
}

void llg_dense_cells_assign_items(sv4_t* cells, uint64_t total, const llg_value_t* item,
                                  int32_t nba) {
    if (!item || !cells ||
        (item->desc->kind != LLG_VALUE_FIXED_ARRAY && item->desc->kind != LLG_VALUE_FIXED_CELLS) ||
        item->desc->item_count != total)
        fixed_bad_state("invalid native fixed array item");
    for (uint64_t i = 0; i < total; ++i) {
        sv4_t image = fixed_item_image(llg_value_item_read(item, (size_t)i));
        if (nba) llg_nba_after(&cells[i], image, 0);
        else llg_ba(&cells[i], image);
        sv4_destroy(&image);
    }
}

int32_t llg_fixed_array_with_source(llg_fixed_array_t* result, const llg_fixed_array_t* array,
                                int64_t declaration_left, int64_t declaration_right,
                                sv4_t fallback, int32_t selector_kind, sv4_t first, sv4_t second) {
    if (!result || result->total || !array) fixed_bad_state("invalid fixed stream operand");
    int64_t left, right;
    size_t count;
    llg_fixed_stream_bounds(selector_kind, first, second, declaration_left, declaration_right, &left, &right, &count);
    if (!count) return 0;
    uint64_t extent = (uint64_t)(declaration_left >= declaration_right ? declaration_left - declaration_right
                                                                         : declaration_right - declaration_left) + 1u;
    if (extent != array->total || llg_sv4_width(fallback) != llg_sv4_width(array->initial))
        fixed_bad_state("fixed `with` operand shape mismatch");
    llg_fixed_array_init(result, count, sv4_clone(&fallback), NULL);
    /* Selected offset i reads storage offset base + i: the selection is
     * oriented to storage order, which advances one cell per element. */
    int64_t minuend = declaration_left <= declaration_right ? left : declaration_left;
    int64_t subtrahend = declaration_left <= declaration_right ? declaration_left : left;
    uint64_t skip = minuend < subtrahend ? (uint64_t)subtrahend - (uint64_t)minuend : 0;
    uint64_t start = minuend < subtrahend ? 0 : (uint64_t)minuend - (uint64_t)subtrahend;
    if (skip >= count || start >= extent) return 1;
    uint64_t in_bounds = count - skip < extent - start ? count - skip : extent - start;
    const llg_fixed_array_t* owner = array->owner ? array->owner : array;
    uint64_t origin = array->owner ? array->origin : 0;
    if (origin == UINT64_MAX) return 1;
    start += origin;
    /* The owner's ranges, and its default elsewhere in the window. */
    result->ranges = fixed_ranges_window(owner->ranges, start, in_bounds, skip, 0, &result->initial, &owner->initial,
                                         &result->initial);
    FIXED_EACH(cell, owner) {
        if (cell.index < start || cell.index - start >= in_bounds) continue;
        sv4_copy(llg_fixed_array_cell(result, cell.index - start + skip), cell.value);
    }
    return 1;
}

void llg_fixed_array_stream_copy(llg_fixed_array_t* dst, const llg_fixed_array_t* src, int32_t two_state, int32_t nba, uint32_t slice) {
    uint32_t width = llg_sv4_width(src->initial);
    if (!dst->owner && !src->owner && !dst->ranges && !src->ranges && dst->total == src->total
        && llg_sv4_width(dst->initial) == width && (!slice || !(width % slice) || !(slice % width)))
        fixed_array_simple_stream_copy(dst, src, two_state, nba, slice);
    else { const llg_fixed_array_t* sources[] = {src}; llg_fixed_array_stream_segments(dst, sources, 1, two_state, nba, slice); }
}

void llg_fixed_array_merge(llg_fixed_array_t* dst, const llg_fixed_array_t* left, const llg_fixed_array_t* right, const sv4_t* cell_default, const sv4_t* leaf_starts, int32_t two_state) {
    if (dst->total != left->total || dst->total != right->total || !cell_default != !leaf_starts ||
        (cell_default && (llg_sv4_width(*cell_default) != llg_sv4_width(dst->initial) ||
                          llg_sv4_width(*leaf_starts) != llg_sv4_width(*cell_default))))
        fixed_bad_state("fixed conditional shape mismatch");
    llg_value_scope_t* scope = llg_value_scope_begin_object(sizeof(llg_fixed_array_t), llg_fixed_array_destroy);
    llg_fixed_array_t* snapshot = llg_value_scope_object(scope);
    llg_fixed_image_t* image = llg_checked_calloc(1, sizeof(*image), "fixed conditional image");
    image->refs = 1; image->count = 2; image->merge = 1;
    if (cell_default) {
        image->cell_default = sv4_clone(cell_default);
        image->leaf_starts = sv4_clone(leaf_starts);
    }
    image->cell_width = llg_sv4_width(dst->initial); image->two_state = two_state;
    image->sources = llg_checked_calloc(2, sizeof(*image->sources), "fixed conditional sources");
    fixed_array_snapshot(&image->sources[0], left, 0); fixed_array_snapshot(&image->sources[1], right, 0);
    llg_fixed_array_init(snapshot, dst->total, two_state ? sv4_zero(image->cell_width, 0) : sv4_x(image->cell_width, 0), NULL);
    llg_fixed_range_t* range = fixed_range_new(0, dst->total);
    range->image = image; snapshot->ranges = range;
    fixed_array_apply(dst, snapshot);
    llg_value_scope_end(scope);
}

/* Consecutive cells of dense storage (`dense`) or of a descriptor array
 * (`array`, from cell `first`). Descriptor reads peek, so unwritten cells are
 * not materialized; writes publish through the cell owner. */
typedef struct {
    sv4_t* dense;
    llg_fixed_array_t* array;
    uint64_t first;
} fixed_cell_run_t;

static const sv4_t* fixed_run_peek(const fixed_cell_run_t* run, uint64_t i) {
    return run->dense ? &run->dense[i] : llg_fixed_array_peek_read(run->array, run->first + i);
}

static sv4_t* fixed_run_cell(const fixed_cell_run_t* run, uint64_t i) {
    return run->dense ? &run->dense[i] : llg_fixed_array_cell(run->array, run->first + i);
}

static void fixed_run_check(const fixed_cell_run_t* run, uint64_t count) {
    if (!run->dense && (!run->array || run->first > run->array->total ||
                        count > run->array->total - run->first))
        fixed_bad_state("invalid fixed cell run");
}

/* OR the low `width` bits of `value` into `plane` at bit `offset`. */
static void fixed_plane_deposit(uint64_t* plane, uint64_t offset, uint64_t value,
                                uint32_t width) {
    if (width < 64u) value &= (UINT64_C(1) << width) - 1u;
    size_t word = (size_t)(offset / 64u);
    uint32_t shift = (uint32_t)(offset % 64u);
    plane[word] |= value << shift;
    if (shift && shift + width > 64u) plane[word + 1] |= value >> (64u - shift);
}

/* Cell width of a run of `count` cells, checked to fit `room` image bits. */
static uint32_t fixed_run_width(const fixed_cell_run_t* run, uint64_t count, uint64_t room) {
    fixed_run_check(run, count);
    uint32_t width = count ? llg_sv4_width(*fixed_run_peek(run, 0)) : 0;
    if (!width || count > room / width) fixed_bad_state("invalid cell run image");
    return width;
}

/* Gather a run's words into three limb planes of `words` words, below bit
 * `*offset`: inserting cell by cell into a wide value renormalizes the whole
 * value per cell, which is quadratic in the run length. The first cell is the
 * most significant. A peeked cell is read completely before the next peek,
 * which reuses the scratch value of a range cell. */
static void fixed_run_gather(const fixed_cell_run_t* run, uint64_t count, uint32_t width,
                             uint64_t* planes, size_t words, uint64_t* offset) {
    for (uint64_t i = 0; i < count; ++i) {
        const sv4_t* cell = fixed_run_peek(run, i);
        if (llg_sv4_width(*cell) != width) fixed_bad_state("cell run width mismatch");
        *offset -= width;
        for (size_t word = 0; word < llg_sv4_words(*cell); ++word) {
            uint32_t bits = width - (uint32_t)(word * 64u);
            if (bits > 64u) bits = 64u;
            for (uint32_t plane = 0; plane < 3u; ++plane)
                fixed_plane_deposit(planes + plane * words, *offset + word * 64u,
                                    llg_sv4_word(*cell, word, plane), bits);
        }
    }
}

static sv4_t fixed_run_image(const fixed_cell_run_t* run, uint64_t count) {
    uint32_t width = fixed_run_width(run, count, (uint64_t)(LLG_SUPPORTED_WIDTH_LIMIT - 1u));
    uint64_t total = count * width;
    size_t words = (size_t)((total + 63u) / 64u);
    uint64_t* planes = llg_checked_calloc(3u * words, sizeof(uint64_t), "cell run image");
    uint64_t offset = total;
    fixed_run_gather(run, count, width, planes, words, &offset);
    sv4_t image = sv4_from_limbs(planes, planes + words, planes + 2u * words,
                                 (uint32_t)total, 0);
    free(planes);
    return image;
}

/* Bits `start .. start + width - 1` (`width <= 64`) of one plane of `value`. */
static uint64_t fixed_plane_window(sv4_t value, uint64_t start, uint32_t width,
                                   uint32_t plane) {
    size_t word = (size_t)(start / 64u);
    uint32_t shift = (uint32_t)(start % 64u);
    uint64_t result = llg_sv4_word(value, word, plane) >> shift;
    if (shift && shift + width > 64u)
        result |= llg_sv4_word(value, word + 1, plane) << (64u - shift);
    return width < 64u ? result & ((UINT64_C(1) << width) - 1u) : result;
}

/* One cell of `width` bits from the image bits at `low`. Built from the image
 * words directly; a part select per cell would go through the general
 * selection path. `planes` holds three planes of `words` scratch words. */
static sv4_t fixed_cell_of_image(sv4_t image, uint64_t low, uint32_t width, size_t words,
                                 uint64_t* planes, int32_t is_signed, int32_t two_state) {
    for (size_t word = 0; word < words; ++word) {
        uint32_t bits = width - (uint32_t)(word * 64u);
        if (bits > 64u) bits = 64u;
        for (uint32_t plane = 0; plane < 3u; ++plane)
            planes[plane * words + word] =
                fixed_plane_window(image, low + word * 64u, bits, plane);
    }
    sv4_t value = sv4_from_limbs(planes, planes + words, planes + 2u * words, width,
                                 (int8_t)is_signed);
    if (two_state) sv4_replace(&value, sv4_to_two_state(value));
    return value;
}

static void fixed_run_store(const fixed_cell_run_t* run, uint64_t count, const sv4_t* image,
                            int64_t left, uint32_t width, int32_t is_signed, int32_t two_state,
                            int32_t nba) {
    fixed_run_check(run, count);
    if (!image || !width || left < (int64_t)width - 1 ||
        (uint64_t)left >= llg_sv4_width(*image) ||
        count > ((uint64_t)left + 1u) / width)
        fixed_bad_state("invalid cell run store");
    size_t words = (size_t)((width + 63u) / 64u);
    uint64_t one[3];
    uint64_t* planes = words == 1 ? one :
        llg_checked_calloc(3u * words, sizeof(uint64_t), "cell run store");
    for (uint64_t i = 0; i < count; ++i, left -= (int64_t)width) {
        sv4_t value = fixed_cell_of_image(*image, (uint64_t)left - width + 1u, width, words,
                                          planes, is_signed, two_state);
        sv4_t* cell = fixed_run_cell(run, i);
        if (nba) llg_nba_after(cell, value, 0);
        else llg_ba(cell, value);
        sv4_destroy(&value);
    }
    if (planes != one) free(planes);
}

LLG_INTERNAL void llg_comb_store_cells(sv4_t* cells, uint64_t count, const sv4_t* image,
                                       int64_t left, uint32_t width, int32_t is_signed,
                                       int32_t two_state, uint32_t output) {
    if (!cells || !image || !width || left < (int64_t)width - 1 ||
        (uint64_t)left >= llg_sv4_width(*image) || count > ((uint64_t)left + 1u) / width ||
        count > (uint64_t)(UINT32_MAX - output))
        fixed_bad_state("invalid combinational cell run store");
    size_t words = (size_t)((width + 63u) / 64u);
    uint64_t one[3];
    uint64_t* planes = words == 1 ? one :
        llg_checked_calloc(3u * words, sizeof(uint64_t), "combinational cell run store");
    for (uint64_t i = 0; i < count; ++i, left -= (int64_t)width) {
        sv4_t value = fixed_cell_of_image(*image, (uint64_t)left - width + 1u, width, words,
                                          planes, is_signed, two_state);
        llg_comb_store(&cells[i], &value, output + (uint32_t)i);
        sv4_destroy(&value);
    }
    if (planes != one) free(planes);
}

static void fixed_run_fill(const fixed_cell_run_t* run, uint64_t count, const sv4_t* value,
                           int32_t nba) {
    fixed_run_check(run, count);
    if (!value) fixed_bad_state("invalid cell run fill");
    for (uint64_t i = 0; i < count; ++i) {
        sv4_t* cell = fixed_run_cell(run, i);
        if (nba) llg_nba_after(cell, *value, 0);
        else llg_ba(cell, *value);
    }
}

sv4_t llg_dense_cells_image(const sv4_t* cells, uint64_t count) {
    if (!cells) fixed_bad_state("invalid dense cell image");
    /* Read only: the run's cells are only peeked. */
    fixed_cell_run_t run = {(sv4_t*)cells, NULL, 0};
    return fixed_run_image(&run, count);
}

void llg_dense_cells_store(sv4_t* cells, uint64_t count, const sv4_t* image, int64_t left,
                           uint32_t width, int32_t is_signed, int32_t two_state, int32_t nba) {
    if (!cells) fixed_bad_state("invalid dense cell store");
    fixed_cell_run_t run = {cells, NULL, 0};
    fixed_run_store(&run, count, image, left, width, is_signed, two_state, nba);
}

void llg_dense_cells_fill(sv4_t* cells, uint64_t count, const sv4_t* value, int32_t nba) {
    if (!cells) fixed_bad_state("invalid dense cell fill");
    fixed_cell_run_t run = {cells, NULL, 0};
    fixed_run_fill(&run, count, value, nba);
}

sv4_t llg_fixed_array_cells_image(const llg_fixed_array_t* array, uint64_t first,
                                  uint64_t count) {
    /* Read only: descriptor cells are only peeked. */
    fixed_cell_run_t run = {NULL, (llg_fixed_array_t*)array, first};
    return fixed_run_image(&run, count);
}

void llg_fixed_array_columns_image_to(sv4_t* dst, const llg_fixed_array_t* const* columns,
                                      size_t count) {
    uint64_t total = 0;
    for (size_t i = 0; i < count; ++i) {
        fixed_cell_run_t run = {NULL, (llg_fixed_array_t*)columns[i], 0};
        uint64_t cells = columns[i] ? columns[i]->total : 0;
        total += cells * fixed_run_width(&run, cells,
                                         (uint64_t)(LLG_SUPPORTED_WIDTH_LIMIT - 1u) - total);
    }
    size_t words = (size_t)((total + 63u) / 64u);
    uint64_t* planes = llg_checked_calloc(3u * words, sizeof(uint64_t), "column image");
    uint64_t offset = total;
    for (size_t i = 0; i < count; ++i) {
        fixed_cell_run_t run = {NULL, (llg_fixed_array_t*)columns[i], 0};
        uint64_t cells = columns[i]->total;
        fixed_run_gather(&run, cells, llg_sv4_width(*fixed_run_peek(&run, 0)), planes, words,
                         &offset);
    }
    sv4_replace(dst, sv4_from_limbs(planes, planes + words, planes + 2u * words,
                                    (uint32_t)total, 0));
    free(planes);
}

void llg_fixed_array_cells_store(llg_fixed_array_t* array, uint64_t first, uint64_t count,
                                 const sv4_t* image, int64_t left, uint32_t width,
                                 int32_t is_signed, int32_t two_state, int32_t nba) {
    fixed_cell_run_t run = {NULL, array, first};
    fixed_run_store(&run, count, image, left, width, is_signed, two_state, nba);
}

void llg_fixed_array_initial_cells(llg_fixed_array_t* array, sv4_t image, int32_t is_signed,
                                   int32_t two_state) {
    uint32_t width = llg_sv4_width(array->initial);
    uint64_t total = array->total;
    if (!width || (uint64_t)llg_sv4_width(image) != total * width)
        fixed_bad_state("invalid initial cell image");
    size_t words = (size_t)((width + 63u) / 64u);
    uint64_t* planes = llg_checked_calloc(3u * words, sizeof(uint64_t), "initial cells");
    for (uint64_t i = 0; i < total; ++i) {
        sv4_t value = fixed_cell_of_image(image, (total - 1u - i) * width, width, words, planes,
                                          is_signed, two_state);
        sv4_replace(llg_fixed_array_cell(array, i), value);
    }
    free(planes);
    sv4_destroy(&image);
}

void llg_fixed_array_cells_fill(llg_fixed_array_t* array, uint64_t first, uint64_t count,
                                const sv4_t* value, int32_t nba) {
    fixed_cell_run_t run = {NULL, array, first};
    fixed_run_fill(&run, count, value, nba);
}

void llg_real_cells_order(double* cells, uint64_t count, uint64_t element_cells,
                          int32_t method) {
    if (!cells || count < 2 || !element_cells) return;
    if (count > SIZE_MAX / (2 * sizeof(size_t)) ||
        element_cells > SIZE_MAX / sizeof(double) / count)
        llg_fatal_allocation("real array reorder", (size_t)count,
                             (size_t)element_cells);
    size_t elements = (size_t)count;
    size_t width = (size_t)element_cells;
    size_t total = elements * width;
    if (total > (SIZE_MAX - 2 * elements * sizeof(size_t)) / sizeof(double))
        llg_fatal_allocation("real array reorder", elements, width);
    // The workspace belongs to the process unwind stack: a publication that
    // ends the current coroutine still releases it.
    llg_value_scope_t* scope = llg_value_scope_begin_object(
        total * sizeof(double) + 2 * elements * sizeof(size_t), NULL);
    double* moved = (double*)llg_value_scope_object(scope);
    size_t* order = (size_t*)(moved + total);
    int32_t changed = 1;
    if (method == LLG_CONTAINER_METHOD_REVERSE) {
        for (size_t i = 0; i < elements; ++i) order[i] = elements - 1 - i;
    } else if ((method == LLG_CONTAINER_METHOD_SORT ||
                method == LLG_CONTAINER_METHOD_RSORT) && width == 1) {
        changed = llg_real_sort_order(cells, elements,
                                      method == LLG_CONTAINER_METHOD_RSORT,
                                      order);
    } else {
        fixed_bad_state("invalid real array reorder");
    }
    if (changed) {
        for (size_t i = 0; i < elements; ++i)
            memcpy(moved + i * width, cells + order[i] * width,
                   width * sizeof(double));
        for (size_t cell = 0; cell < total; ++cell)
            llg_ba_d(&cells[cell], moved[cell]);
    }
    llg_value_scope_end(scope);
}

static int32_t fixed_index_order(const void* left, const void* right) {
    uint64_t a = *(const uint64_t*)left, b = *(const uint64_t*)right;
    return (a > b) - (a < b);
}

void llg_fixed_runs_begin(llg_fixed_runs_t* runs, const llg_fixed_array_t* array, uint64_t first,
                          uint64_t count, const sv4_t* invalid) {
    if (!runs || !array || (!invalid && (first > array->total || count > array->total - first)))
        fixed_bad_state("invalid fixed cell runs");
    *runs = (llg_fixed_runs_t){0};
    if (invalid || (array->owner && array->origin == UINT64_MAX)) {
        /* An invalid selection or view reads one value everywhere. */
        runs->array = array;
        runs->uniform = invalid ? invalid : &array->initial;
        first = 0;
    } else {
        runs->array = array->owner ? array->owner : array;
        first += array->owner ? array->origin : 0;
    }
    runs->next = first;
    runs->end = first + count;
    if (runs->uniform || fixed_paged(runs->array) || !count) return;
    /* Hashed cells have no order: the written indices of the window, sorted. */
    size_t written = 0;
    FIXED_EACH(cell, runs->array) written += cell.index >= first && cell.index < runs->end;
    if (!written) return;
    runs->written = llg_checked_calloc(written, sizeof(*runs->written), "fixed cell runs");
    FIXED_EACH(cell, runs->array)
        if (cell.index >= first && cell.index < runs->end) runs->written[runs->written_count++] = cell.index;
    llg_sort(runs->written, runs->written_count, sizeof(*runs->written), fixed_index_order);
}

/* The first written cell of a paged array at or after `from` and before
 * `end`, or `end`; whole unallocated pages and directories are skipped. */
static uint64_t fixed_paged_next_written(const llg_fixed_array_t* array, uint64_t from, uint64_t end) {
    if (!array->capacity) return end;
    while (from < end) {
        uint64_t page = from >> LLG_FIXED_PAGE_SHIFT;
        if (array->total > LLG_FIXED_DIRECTORY_CELLS && !array->directories[page >> LLG_FIXED_DIRECTORY_SHIFT]) {
            from = ((page >> LLG_FIXED_DIRECTORY_SHIFT) + 1) << (LLG_FIXED_DIRECTORY_SHIFT + LLG_FIXED_PAGE_SHIFT);
            continue;
        }
        const sv4_t* cells = fixed_page_of(array, page);
        uint64_t page_end = (page + 1) << LLG_FIXED_PAGE_SHIFT;
        if (cells)
            for (uint64_t index = from; index < page_end && index < end; ++index)
                if (llg_sv4_width(cells[index & (LLG_FIXED_PAGE_CELLS - 1)])) return index;
        from = page_end;
    }
    return end;
}

/* The first run of the unwritten cells `[from, to)`: the default up to the
 * next range, or the range holding `from` up to its end; an image range gives
 * one cell. */
static uint64_t fixed_runs_gap(llg_fixed_runs_t* runs, uint64_t from, uint64_t to, const sv4_t** value) {
    const llg_fixed_array_t* array = runs->array;
    const llg_fixed_range_t* hit = array->ranges ? fixed_range_at(array->ranges, from) : NULL;
    if (!hit) {
        const llg_fixed_range_t* next = array->ranges ? fixed_range_after(array->ranges, from) : NULL;
        *value = &array->initial;
        return (next && next->start < to ? next->start : to) - from;
    }
    if (!hit->image) {
        uint64_t stop = hit->start + hit->count;
        *value = &hit->value;
        return (stop < to ? stop : to) - from;
    }
    sv4_t raw = fixed_image_read(hit->image, hit->source + from - hit->start);
    sv4_replace(&runs->held, fixed_convert(raw, llg_sv4_width(array->initial), llg_sv4_signed(array->initial),
                                           hit->two_state));
    sv4_destroy(&raw);
    *value = &runs->held;
    return 1;
}

int32_t llg_fixed_runs_next(llg_fixed_runs_t* runs, const sv4_t** value, uint64_t* count) {
    uint64_t from = runs->next;
    if (from >= runs->end) return 0;
    if (runs->uniform) {
        *value = runs->uniform;
        *count = runs->end - from;
        runs->next = runs->end;
        return 1;
    }
    /* A gap that ranges split into several runs keeps the written cell found
     * after it. */
    if (!runs->written_known || runs->written_at < from) {
        if (fixed_paged(runs->array)) runs->written_at = fixed_paged_next_written(runs->array, from, runs->end);
        else runs->written_at = runs->written_next < runs->written_count ? runs->written[runs->written_next] : runs->end;
        runs->written_known = 1;
    }
    uint64_t written = runs->written_at;
    if (written == from) {
        *value = fixed_find(runs->array, from);
        *count = 1;
        runs->written_next += !fixed_paged(runs->array);
    } else {
        *count = fixed_runs_gap(runs, from, written, value);
    }
    runs->next = from + *count;
    return 1;
}

void llg_fixed_runs_end(llg_fixed_runs_t* runs) {
    free(runs->written);
    sv4_destroy(&runs->held);
    *runs = (llg_fixed_runs_t){0};
}

static sv4_t fixed_fold_step(int32_t operation, sv4_t left, sv4_t right) {
    switch (operation) {
        case LLG_CONTAINER_REDUCE_SUM: return sv4_add(left, right);
        case LLG_CONTAINER_REDUCE_PRODUCT: return sv4_mul(left, right);
        case LLG_CONTAINER_REDUCE_AND: return sv4_and(left, right);
        case LLG_CONTAINER_REDUCE_OR: return sv4_or(left, right);
        case LLG_CONTAINER_REDUCE_XOR: return sv4_xor(left, right);
        default: fixed_bad_state("invalid fixed fold operation");
    }
}

void llg_fold_repeat_to(sv4_t* dst, int32_t operation, const sv4_t* value, uint64_t count) {
    if (!count) fixed_bad_state("empty fixed fold");
    /* Each operation is associative and commutative, so doubling folds the
     * copies in O(log count) steps. */
    sv4_t power = sv4_clone(value), result = SV4_EMPTY;
    for (;;) {
        if (count & 1u) {
            if (llg_sv4_width(result)) sv4_replace(&result, fixed_fold_step(operation, result, power));
            else result = sv4_clone(&power);
        }
        count >>= 1;
        if (!count) break;
        sv4_replace(&power, fixed_fold_step(operation, power, power));
    }
    sv4_destroy(&power);
    sv4_replace(dst, result);
}
