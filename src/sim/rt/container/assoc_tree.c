
/* Associative-array key order and entry storage (llg_assoc_tree_t) -------- */

static int32_t llg_key_negative(sv4_t value) {
    return llg_sv4_width(value) && llg_sv4_signed(value) &&
        ((llg_sv4_word(value, (llg_sv4_width(value) - 1u) / 64u, LLG_SV4_BITS) >>
          ((llg_sv4_width(value) - 1u) % 64u)) & 1u);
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

static int32_t llg_assoc_string_compare(const void* a, size_t a_len, const void* b,
                                    size_t b_len) {
    size_t shared = a_len < b_len ? a_len : b_len;
    int32_t cmp = shared ? memcmp(a, b, shared) : 0;
    if (cmp) return cmp < 0 ? -1 : 1;
    return a_len < b_len ? -1 : a_len > b_len;
}

enum {
    LLG_ASSOC_ORDER_INTEGRAL = 0,
    LLG_ASSOC_ORDER_CLASS = 1,
    LLG_ASSOC_ORDER_STRING = 2,
};

static uint8_t llg_assoc_order_of(uint8_t key_kind, uint8_t key_class) {
    return key_kind == LLG_ASSOC_STRING ? LLG_ASSOC_ORDER_STRING
           : key_class                  ? LLG_ASSOC_ORDER_CLASS
                                        : LLG_ASSOC_ORDER_INTEGRAL;
}

/* Key order of two entry keys of one index type. */
static int32_t llg_assoc_key_compare(uint8_t order, const llg_assoc_key_t* a,
                                     const llg_assoc_key_t* b) {
    if (order == LLG_ASSOC_ORDER_STRING)
        return llg_assoc_string_compare(a->string, a->length, b->string, b->length);
    if (order == LLG_ASSOC_ORDER_CLASS) {
        uint64_t x = llg_class_key_order(a->integral);
        uint64_t y = llg_class_key_order(b->integral);
        return x < y ? -1 : x > y;
    }
    return llg_integral_compare(a->integral, b->integral);
}

static void llg_assoc_key_clone(llg_assoc_key_t* dst, const llg_assoc_key_t* src) {
    dst->integral = sv4_clone(&src->integral);
    dst->length = src->length;
    dst->string = NULL;
    if (src->length) {
        dst->string = llg_alloc_items(src->length, 1);
        memcpy(dst->string, src->string, src->length);
    }
}

static void llg_assoc_key_destroy(llg_assoc_key_t* key) {
    sv4_destroy(&key->integral);
    free(key->string);
    key->string = NULL;
    key->length = 0;
}

/* Tunables. A leaf holds about LLG_ASSOC_LEAF_BYTES of entries (an insert or
 * delete moves at most one leaf's entries); a branch has up to
 * LLG_ASSOC_FANOUT children. A node with less than a quarter of its capacity
 * is merged with or refilled from a sibling. */
#define LLG_ASSOC_LEAF_BYTES 4096u
#define LLG_ASSOC_LEAF_MIN_CAPACITY 8u
#define LLG_ASSOC_ROOT_CAPACITY 4u
#define LLG_ASSOC_FANOUT 64u
/* Beyond any reachable height: nodes other than the two ends of a level keep
 * a quarter of their capacity. */
#define LLG_ASSOC_MAX_HEIGHT 32u

typedef struct llg_assoc_leaf {
    struct llg_assoc_leaf* prev;
    struct llg_assoc_leaf* next;
    uint32_t count;
    uint32_t capacity;
    uint64_t entries[];
} llg_assoc_leaf_t;

/* keys[i] orders after every key below children[i] and not after any key
 * below children[i + 1]. A separator is a copy owned by the branch; for class
 * keys it holds the order value (llg_class_key_order), never the handle, so it
 * does not name an object a deleted entry let go. One spare child slot takes
 * an insert before a full branch splits. */
typedef struct {
    uint32_t count;
    void* children[LLG_ASSOC_FANOUT + 1u];
    size_t sizes[LLG_ASSOC_FANOUT + 1u];
    llg_assoc_key_t keys[LLG_ASSOC_FANOUT];
} llg_assoc_branch_t;

typedef struct {
    llg_assoc_branch_t* node;
    uint32_t index;
    /* The child is the first or last node of its level. */
    uint8_t first;
    uint8_t last;
} llg_assoc_step_t;

typedef struct {
    const llg_assoc_key_t* key;
    uint64_t class_order;
    uint8_t order;
} llg_assoc_probe_t;

static llg_assoc_probe_t llg_assoc_probe(uint8_t order, const llg_assoc_key_t* key) {
    llg_assoc_probe_t probe;
    probe.key = key;
    probe.order = order;
    probe.class_order = order == LLG_ASSOC_ORDER_CLASS
        ? llg_class_key_order(key->integral) : 0;
    return probe;
}

static int32_t llg_assoc_entry_vs_probe(const llg_assoc_key_t* entry,
                                        const llg_assoc_probe_t* probe) {
    if (probe->order == LLG_ASSOC_ORDER_CLASS) {
        uint64_t order = llg_class_key_order(entry->integral);
        return order < probe->class_order ? -1 : order > probe->class_order;
    }
    return llg_assoc_key_compare(probe->order, entry, probe->key);
}

static int32_t llg_assoc_separator_vs_probe(const llg_assoc_key_t* separator,
                                            const llg_assoc_probe_t* probe) {
    if (probe->order == LLG_ASSOC_ORDER_CLASS) {
        uint64_t order = sv4_to_u64(separator->integral);
        return order < probe->class_order ? -1 : order > probe->class_order;
    }
    return llg_assoc_key_compare(probe->order, separator, probe->key);
}

static void llg_assoc_separator_make(llg_assoc_key_t* separator, uint8_t order,
                                     const llg_assoc_key_t* key) {
    if (order == LLG_ASSOC_ORDER_CLASS) {
        separator->integral = sv4_from_u64(llg_class_key_order(key->integral), 64, 0);
        separator->string = NULL;
        separator->length = 0;
    } else {
        llg_assoc_key_clone(separator, key);
    }
}

static void* llg_assoc_leaf_entry(const llg_assoc_leaf_t* leaf, size_t stride,
                                  uint32_t index) {
    return (char*)leaf->entries + (size_t)index * stride;
}

static uint32_t llg_assoc_leaf_capacity(size_t stride) {
    size_t capacity = LLG_ASSOC_LEAF_BYTES / stride;
    return capacity < LLG_ASSOC_LEAF_MIN_CAPACITY ? LLG_ASSOC_LEAF_MIN_CAPACITY
                                                  : (uint32_t)capacity;
}

static llg_assoc_leaf_t* llg_assoc_leaf_resize(llg_assoc_leaf_t* leaf, size_t stride,
                                               uint32_t capacity) {
    size_t bytes = offsetof(llg_assoc_leaf_t, entries) + (size_t)capacity * stride;
    llg_assoc_leaf_t* resized = realloc(leaf, bytes);
    if (!resized) llg_msg_abort_allocation("container", 1, bytes);
    if (!leaf) {
        resized->prev = NULL;
        resized->next = NULL;
        resized->count = 0;
    }
    resized->capacity = capacity;
    return resized;
}

static llg_assoc_branch_t* llg_assoc_branch_new(void) {
    llg_assoc_branch_t* branch = llg_alloc_items(1, sizeof(*branch));
    branch->count = 0;
    return branch;
}

static size_t llg_assoc_node_size(const void* node, int32_t leaf) {
    if (leaf) return ((const llg_assoc_leaf_t*)node)->count;
    const llg_assoc_branch_t* branch = node;
    size_t size = 0;
    for (uint32_t i = 0; i < branch->count; ++i) size += branch->sizes[i];
    return size;
}

/* The child of `branch` whose range holds the probe. */
static uint32_t llg_assoc_branch_child(const llg_assoc_branch_t* branch,
                                       const llg_assoc_probe_t* probe) {
    uint32_t low = 0, high = branch->count - 1u;
    while (low < high) {
        uint32_t mid = low + (high - low) / 2u;
        if (llg_assoc_separator_vs_probe(&branch->keys[mid], probe) <= 0)
            low = mid + 1u;
        else
            high = mid;
    }
    return low;
}

/* The first position in `leaf` whose key does not order before the probe. */
static uint32_t llg_assoc_leaf_position(const llg_assoc_leaf_t* leaf, size_t stride,
                                        const llg_assoc_probe_t* probe,
                                        int32_t* found) {
    uint32_t low = 0, high = leaf->count;
    while (low < high) {
        uint32_t mid = low + (high - low) / 2u;
        if (llg_assoc_entry_vs_probe(llg_assoc_leaf_entry(leaf, stride, mid), probe) < 0)
            low = mid + 1u;
        else
            high = mid;
    }
    *found = low < leaf->count &&
             llg_assoc_entry_vs_probe(llg_assoc_leaf_entry(leaf, stride, low), probe) == 0;
    return low;
}

/* The leaf whose range holds the probe; `path` (when given) receives the
 * branches above it, root first. */
static llg_assoc_leaf_t* llg_assoc_tree_descend(const llg_assoc_tree_t* tree,
                                                const llg_assoc_probe_t* probe,
                                                llg_assoc_step_t* path) {
    void* node = tree->root;
    uint8_t first = 1, last = 1;
    for (uint32_t level = 0; level < tree->height; ++level) {
        llg_assoc_branch_t* branch = node;
        uint32_t index = llg_assoc_branch_child(branch, probe);
        first = first && index == 0;
        last = last && index + 1u == branch->count;
        if (path) {
            path[level].node = branch;
            path[level].index = index;
            path[level].first = first;
            path[level].last = last;
        }
        node = branch->children[index];
    }
    return node;
}

static void* llg_assoc_tree_find(const llg_assoc_tree_t* tree, size_t stride,
                                 uint8_t order, const llg_assoc_key_t* key) {
    if (!tree->root) return NULL;
    llg_assoc_probe_t probe = llg_assoc_probe(order, key);
    llg_assoc_leaf_t* leaf = llg_assoc_tree_descend(tree, &probe, NULL);
    int32_t found;
    uint32_t position = llg_assoc_leaf_position(leaf, stride, &probe, &found);
    return found ? llg_assoc_leaf_entry(leaf, stride, position) : NULL;
}

/* After `left` (a node at the level below `path[depth - 1]`, its child at
 * that step's index) split into itself and `right`, separated by the owned
 * `separator`: add `right` to the parents, splitting full ones, and count the
 * new entry in every branch above. */
static void llg_assoc_tree_link(llg_assoc_tree_t* tree, llg_assoc_step_t* path,
                                uint32_t depth, void* left, void* right,
                                llg_assoc_key_t separator) {
    int32_t leaf = 1;
    while (depth > 0) {
        llg_assoc_step_t* step = &path[--depth];
        llg_assoc_branch_t* branch = step->node;
        uint32_t index = step->index;
        if (!right) {
            ++branch->sizes[index];
            continue;
        }
        uint32_t at = index + 1u;
        uint32_t tail = branch->count - at;
        memmove(&branch->children[at + 1u], &branch->children[at], tail * sizeof(void*));
        memmove(&branch->sizes[at + 1u], &branch->sizes[at], tail * sizeof(size_t));
        memmove(&branch->keys[index + 1u], &branch->keys[index],
                tail * sizeof(llg_assoc_key_t));
        branch->children[at] = right;
        branch->sizes[index] = llg_assoc_node_size(left, leaf);
        branch->sizes[at] = llg_assoc_node_size(right, leaf);
        branch->keys[index] = separator;
        ++branch->count;
        right = NULL;
        if (branch->count <= LLG_ASSOC_FANOUT) continue;
        /* Ascending or descending inserts at an end of the level leave the old
         * node full instead of half full. */
        uint32_t split = branch->count / 2u;
        if (step->last && at + 1u == branch->count)
            split = branch->count - 1u;
        else if (step->first && at == 1u)
            split = 2u;
        llg_assoc_branch_t* sibling = llg_assoc_branch_new();
        sibling->count = branch->count - split;
        memcpy(sibling->children, &branch->children[split], sibling->count * sizeof(void*));
        memcpy(sibling->sizes, &branch->sizes[split], sibling->count * sizeof(size_t));
        memcpy(sibling->keys, &branch->keys[split],
               (sibling->count - 1u) * sizeof(llg_assoc_key_t));
        separator = branch->keys[split - 1u];
        branch->count = split;
        left = branch;
        right = sibling;
        leaf = 0;
    }
    if (!right) return;
    if (tree->height >= LLG_ASSOC_MAX_HEIGHT)
        llg_container_fatal("associative-array tree too deep");
    llg_assoc_branch_t* root = llg_assoc_branch_new();
    root->count = 2;
    root->children[0] = left;
    root->children[1] = right;
    root->sizes[0] = llg_assoc_node_size(left, leaf);
    root->sizes[1] = llg_assoc_node_size(right, leaf);
    root->keys[0] = separator;
    tree->root = root;
    ++tree->height;
}

/* A new entry at `position` of `leaf` (reached through `path`), its key a
 * clone of `key` and the rest zeroed. */
static void* llg_assoc_tree_place(llg_assoc_tree_t* tree, size_t stride, uint8_t order,
                                  llg_assoc_step_t* path, llg_assoc_leaf_t* leaf,
                                  uint32_t position, const llg_assoc_key_t* key) {
    if (tree->size == SIZE_MAX)
        llg_container_fatal("associative-array size overflow");
    uint32_t capacity = llg_assoc_leaf_capacity(stride);
    if (leaf->count == leaf->capacity && tree->height == 0 && leaf->capacity < capacity) {
        uint32_t grown = leaf->capacity < capacity / 2u ? leaf->capacity * 2u : capacity;
        leaf = llg_assoc_leaf_resize(leaf, stride, grown);
        tree->root = leaf;
    }
    char* slot;
    llg_assoc_leaf_t* right = NULL;
    if (leaf->count < leaf->capacity) {
        slot = llg_assoc_leaf_entry(leaf, stride, position);
        memmove(slot + stride, slot, (size_t)(leaf->count - position) * stride);
        ++leaf->count;
    } else {
        uint32_t count = leaf->count;
        uint32_t split = (count + 1u) / 2u;
        if (position == count && !leaf->next)
            split = count;
        else if (position == 0 && !leaf->prev)
            split = 1u;
        right = llg_assoc_leaf_resize(NULL, stride, capacity);
        if (position < split) {
            right->count = count - (split - 1u);
            memcpy(right->entries, llg_assoc_leaf_entry(leaf, stride, split - 1u),
                   (size_t)right->count * stride);
            slot = llg_assoc_leaf_entry(leaf, stride, position);
            memmove(slot + stride, slot, (size_t)(split - 1u - position) * stride);
        } else {
            uint32_t at = position - split;
            memcpy(right->entries, llg_assoc_leaf_entry(leaf, stride, split),
                   (size_t)at * stride);
            memcpy(llg_assoc_leaf_entry(right, stride, at + 1u),
                   llg_assoc_leaf_entry(leaf, stride, position),
                   (size_t)(count - position) * stride);
            right->count = count + 1u - split;
            slot = llg_assoc_leaf_entry(right, stride, at);
        }
        leaf->count = split;
        right->prev = leaf;
        right->next = leaf->next;
        if (leaf->next) leaf->next->prev = right;
        leaf->next = right;
    }
    memset(slot, 0, stride);
    llg_assoc_key_clone((llg_assoc_key_t*)(void*)slot, key);
    ++tree->size;
    llg_assoc_key_t separator = {SV4_EMPTY, NULL, 0};
    if (right)
        llg_assoc_separator_make(&separator, order, (const llg_assoc_key_t*)(void*)right->entries);
    llg_assoc_tree_link(tree, path, tree->height, leaf, right, separator);
    return slot;
}

/* The entry of `key`, made (its key a clone, the rest zeroed) when absent;
 * `*inserted` tells which. */
static void* llg_assoc_tree_insert(llg_assoc_tree_t* tree, size_t stride, uint8_t order,
                                   const llg_assoc_key_t* key, int32_t* inserted) {
    llg_assoc_step_t path[LLG_ASSOC_MAX_HEIGHT];
    *inserted = 0;
    if (!tree->root) {
        uint32_t capacity = llg_assoc_leaf_capacity(stride);
        tree->root = llg_assoc_leaf_resize(
            NULL, stride,
            capacity < LLG_ASSOC_ROOT_CAPACITY ? capacity : LLG_ASSOC_ROOT_CAPACITY);
        tree->height = 0;
    }
    llg_assoc_probe_t probe = llg_assoc_probe(order, key);
    llg_assoc_leaf_t* leaf = llg_assoc_tree_descend(tree, &probe, path);
    int32_t found;
    uint32_t position = llg_assoc_leaf_position(leaf, stride, &probe, &found);
    if (found) return llg_assoc_leaf_entry(leaf, stride, position);
    *inserted = 1;
    return llg_assoc_tree_place(tree, stride, order, path, leaf, position, key);
}

/* A new last entry for `key`, which must order after every key present. */
static void* llg_assoc_tree_append(llg_assoc_tree_t* tree, size_t stride, uint8_t order,
                                   const llg_assoc_key_t* key) {
    llg_assoc_step_t path[LLG_ASSOC_MAX_HEIGHT];
    if (!tree->root) {
        int32_t inserted;
        return llg_assoc_tree_insert(tree, stride, order, key, &inserted);
    }
    void* node = tree->root;
    for (uint32_t level = 0; level < tree->height; ++level) {
        llg_assoc_branch_t* branch = node;
        path[level].node = branch;
        path[level].index = branch->count - 1u;
        path[level].first = level == 0 ? branch->count == 1u
                                       : path[level - 1u].first && branch->count == 1u;
        path[level].last = 1;
        node = branch->children[branch->count - 1u];
    }
    llg_assoc_leaf_t* leaf = node;
    return llg_assoc_tree_place(tree, stride, order, path, leaf, leaf->count, key);
}

static void llg_assoc_branch_remove(llg_assoc_branch_t* branch, uint32_t child,
                                    uint32_t key) {
    uint32_t tail = branch->count - child - 1u;
    memmove(&branch->children[child], &branch->children[child + 1u], tail * sizeof(void*));
    memmove(&branch->sizes[child], &branch->sizes[child + 1u], tail * sizeof(size_t));
    memmove(&branch->keys[key], &branch->keys[key + 1u],
            (branch->count - 2u - key) * sizeof(llg_assoc_key_t));
    --branch->count;
}

/* Even out the adjacent leaves children[at] and children[at + 1] of `parent`,
 * merging them when one leaf holds both. Returns whether they merged. */
static int32_t llg_assoc_leaves_balance(llg_assoc_branch_t* parent, uint32_t at,
                                        size_t stride, uint8_t order) {
    llg_assoc_leaf_t* left = parent->children[at];
    llg_assoc_leaf_t* right = parent->children[at + 1u];
    uint32_t total = left->count + right->count;
    if (total <= left->capacity) {
        memcpy(llg_assoc_leaf_entry(left, stride, left->count), right->entries,
               (size_t)right->count * stride);
        left->count = total;
        left->next = right->next;
        if (right->next) right->next->prev = left;
        free(right);
        llg_assoc_key_destroy(&parent->keys[at]);
        llg_assoc_branch_remove(parent, at + 1u, at);
        parent->sizes[at] = total;
        return 1;
    }
    uint32_t target = total / 2u;
    if (left->count < target) {
        uint32_t moved = target - left->count;
        memcpy(llg_assoc_leaf_entry(left, stride, left->count), right->entries,
               (size_t)moved * stride);
        memmove(right->entries, llg_assoc_leaf_entry(right, stride, moved),
                (size_t)(right->count - moved) * stride);
        left->count += moved;
        right->count -= moved;
    } else {
        uint32_t moved = left->count - target;
        memmove(llg_assoc_leaf_entry(right, stride, moved), right->entries,
                (size_t)right->count * stride);
        memcpy(right->entries, llg_assoc_leaf_entry(left, stride, target),
               (size_t)moved * stride);
        left->count -= moved;
        right->count += moved;
    }
    llg_assoc_key_destroy(&parent->keys[at]);
    llg_assoc_separator_make(&parent->keys[at], order,
                             (const llg_assoc_key_t*)(void*)right->entries);
    parent->sizes[at] = left->count;
    parent->sizes[at + 1u] = right->count;
    return 0;
}

/* llg_assoc_leaves_balance for branches; separators rotate through `parent`. */
static int32_t llg_assoc_branches_balance(llg_assoc_branch_t* parent, uint32_t at) {
    llg_assoc_branch_t* left = parent->children[at];
    llg_assoc_branch_t* right = parent->children[at + 1u];
    uint32_t a = left->count, b = right->count, total = a + b;
    if (total <= LLG_ASSOC_FANOUT) {
        left->keys[a - 1u] = parent->keys[at];
        memcpy(&left->children[a], right->children, b * sizeof(void*));
        memcpy(&left->sizes[a], right->sizes, b * sizeof(size_t));
        memcpy(&left->keys[a], right->keys, (b - 1u) * sizeof(llg_assoc_key_t));
        left->count = total;
        free(right);
        llg_assoc_branch_remove(parent, at + 1u, at);
        parent->sizes[at] = llg_assoc_node_size(left, 0);
        return 1;
    }
    uint32_t target = total / 2u;
    if (a < target) {
        uint32_t moved = target - a;
        left->keys[a - 1u] = parent->keys[at];
        memcpy(&left->children[a], right->children, moved * sizeof(void*));
        memcpy(&left->sizes[a], right->sizes, moved * sizeof(size_t));
        memcpy(&left->keys[a], right->keys, (moved - 1u) * sizeof(llg_assoc_key_t));
        parent->keys[at] = right->keys[moved - 1u];
        memmove(right->children, &right->children[moved], (b - moved) * sizeof(void*));
        memmove(right->sizes, &right->sizes[moved], (b - moved) * sizeof(size_t));
        memmove(right->keys, &right->keys[moved], (b - moved - 1u) * sizeof(llg_assoc_key_t));
        left->count = a + moved;
        right->count = b - moved;
    } else {
        uint32_t moved = a - target;
        memmove(&right->children[moved], right->children, b * sizeof(void*));
        memmove(&right->sizes[moved], right->sizes, b * sizeof(size_t));
        memmove(&right->keys[moved], right->keys, (b - 1u) * sizeof(llg_assoc_key_t));
        right->keys[moved - 1u] = parent->keys[at];
        memcpy(right->children, &left->children[target], moved * sizeof(void*));
        memcpy(right->sizes, &left->sizes[target], moved * sizeof(size_t));
        memcpy(right->keys, &left->keys[target], (moved - 1u) * sizeof(llg_assoc_key_t));
        parent->keys[at] = left->keys[target - 1u];
        left->count = target;
        right->count = b + moved;
    }
    parent->sizes[at] = llg_assoc_node_size(left, 0);
    parent->sizes[at + 1u] = llg_assoc_node_size(right, 0);
    return 0;
}

/* Restore the fill of the nodes on `path` after a delete from `leaf`. */
static void llg_assoc_tree_rebalance(llg_assoc_tree_t* tree, size_t stride, uint8_t order,
                                     llg_assoc_step_t* path, llg_assoc_leaf_t* leaf) {
    uint32_t minimum = llg_assoc_leaf_capacity(stride) / 4u;
    uint32_t count = leaf->count;
    int32_t at_leaves = 1;
    for (uint32_t depth = tree->height; depth > 0; --depth) {
        if (count >= minimum && count > 0) return;
        llg_assoc_branch_t* parent = path[depth - 1u].node;
        uint32_t index = path[depth - 1u].index;
        if (count == 0) {
            /* An empty node leaves its parent; an empty parent follows. */
            if (at_leaves) {
                llg_assoc_leaf_t* empty = parent->children[index];
                if (empty->prev) empty->prev->next = empty->next;
                if (empty->next) empty->next->prev = empty->prev;
            }
            free(parent->children[index]);
            if (parent->count == 1u) {
                parent->count = 0;
            } else {
                uint32_t key = index > 0 ? index - 1u : 0u;
                llg_assoc_key_destroy(&parent->keys[key]);
                llg_assoc_branch_remove(parent, index, key);
            }
        } else if (parent->count == 1u) {
            /* No sibling: an end node left alone by an end split. */
            return;
        } else {
            uint32_t at = index > 0 ? index - 1u : 0u;
            int32_t merged = at_leaves
                ? llg_assoc_leaves_balance(parent, at, stride, order)
                : llg_assoc_branches_balance(parent, at);
            if (!merged) return;
        }
        count = parent->count;
        minimum = LLG_ASSOC_FANOUT / 4u;
        at_leaves = 0;
    }
    if (tree->height == 0) {
        if (!((llg_assoc_leaf_t*)tree->root)->count) {
            free(tree->root);
            tree->root = NULL;
        }
        return;
    }
    while (tree->height > 0) {
        llg_assoc_branch_t* root = tree->root;
        if (root->count > 1u) return;
        tree->root = root->count ? root->children[0] : NULL;
        free(root);
        --tree->height;
        if (!tree->root) {
            tree->height = 0;
            return;
        }
    }
}

/* Remove the entry of `key`, moving its bytes to `removed` for the caller to
 * destroy; zero when there is none. */
static int32_t llg_assoc_tree_remove(llg_assoc_tree_t* tree, size_t stride, uint8_t order,
                                     const llg_assoc_key_t* key, void* removed) {
    if (!tree->root) return 0;
    llg_assoc_step_t path[LLG_ASSOC_MAX_HEIGHT];
    llg_assoc_probe_t probe = llg_assoc_probe(order, key);
    llg_assoc_leaf_t* leaf = llg_assoc_tree_descend(tree, &probe, path);
    int32_t found;
    uint32_t position = llg_assoc_leaf_position(leaf, stride, &probe, &found);
    if (!found) return 0;
    char* slot = llg_assoc_leaf_entry(leaf, stride, position);
    memcpy(removed, slot, stride);
    memmove(slot, slot + stride, (size_t)(leaf->count - position - 1u) * stride);
    --leaf->count;
    --tree->size;
    for (uint32_t level = 0; level < tree->height; ++level)
        --path[level].node->sizes[path[level].index];
    llg_assoc_tree_rebalance(tree, stride, order, path, leaf);
    return 1;
}

/* The first entry whose key orders after `key` (direction > 0), or the last
 * that orders before it; `key` need not be present. */
static void* llg_assoc_tree_neighbor(const llg_assoc_tree_t* tree, size_t stride,
                                     uint8_t order, const llg_assoc_key_t* key,
                                     int32_t direction) {
    if (!tree->root) return NULL;
    llg_assoc_probe_t probe = llg_assoc_probe(order, key);
    llg_assoc_leaf_t* leaf = llg_assoc_tree_descend(tree, &probe, NULL);
    int32_t found;
    uint32_t position = llg_assoc_leaf_position(leaf, stride, &probe, &found);
    if (direction > 0) {
        if (found) ++position;
        if (position < leaf->count) return llg_assoc_leaf_entry(leaf, stride, position);
        return leaf->next ? leaf->next->entries : NULL;
    }
    if (position > 0) return llg_assoc_leaf_entry(leaf, stride, position - 1u);
    return leaf->prev ? llg_assoc_leaf_entry(leaf->prev, stride, leaf->prev->count - 1u)
                      : NULL;
}

static void llg_assoc_node_free(void* node, uint32_t height) {
    if (height) {
        llg_assoc_branch_t* branch = node;
        for (uint32_t i = 0; i < branch->count; ++i)
            llg_assoc_node_free(branch->children[i], height - 1u);
        for (uint32_t i = 0; i + 1u < branch->count; ++i)
            llg_assoc_key_destroy(&branch->keys[i]);
    }
    free(node);
}

/* Free the nodes; the caller has destroyed the entries. */
static void llg_assoc_tree_clear(llg_assoc_tree_t* tree) {
    if (tree->root) llg_assoc_node_free(tree->root, tree->height);
    tree->root = NULL;
    tree->size = 0;
    tree->height = 0;
}

void* llg_assoc_tree_first(const llg_assoc_tree_t* tree, size_t stride,
                           llg_assoc_iter_t* iter) {
    iter->stride = (uint32_t)stride;
    iter->index = 0;
    iter->leaf = NULL;
    if (!tree->size) return NULL;
    void* node = tree->root;
    for (uint32_t level = 0; level < tree->height; ++level)
        node = ((llg_assoc_branch_t*)node)->children[0];
    iter->leaf = node;
    return ((llg_assoc_leaf_t*)node)->entries;
}

void* llg_assoc_tree_last(const llg_assoc_tree_t* tree, size_t stride,
                          llg_assoc_iter_t* iter) {
    iter->stride = (uint32_t)stride;
    iter->index = 0;
    iter->leaf = NULL;
    if (!tree->size) return NULL;
    void* node = tree->root;
    for (uint32_t level = 0; level < tree->height; ++level) {
        llg_assoc_branch_t* branch = node;
        node = branch->children[branch->count - 1u];
    }
    llg_assoc_leaf_t* leaf = node;
    iter->leaf = leaf;
    iter->index = leaf->count - 1u;
    return llg_assoc_leaf_entry(leaf, stride, iter->index);
}

void* llg_assoc_iter_next(llg_assoc_iter_t* iter) {
    llg_assoc_leaf_t* leaf = iter->leaf;
    if (!leaf) return NULL;
    if (++iter->index >= leaf->count) {
        leaf = leaf->next;
        iter->leaf = leaf;
        iter->index = 0;
        if (!leaf) return NULL;
    }
    return llg_assoc_leaf_entry(leaf, iter->stride, iter->index);
}

void* llg_assoc_iter_prev(llg_assoc_iter_t* iter) {
    llg_assoc_leaf_t* leaf = iter->leaf;
    if (!leaf) return NULL;
    if (iter->index == 0) {
        leaf = leaf->prev;
        iter->leaf = leaf;
        if (!leaf) return NULL;
        iter->index = leaf->count;
    }
    --iter->index;
    return llg_assoc_leaf_entry(leaf, iter->stride, iter->index);
}

void* llg_assoc_tree_at(const llg_assoc_tree_t* tree, size_t stride, size_t index) {
    if (index >= tree->size) return NULL;
    void* node = tree->root;
    for (uint32_t level = 0; level < tree->height; ++level) {
        const llg_assoc_branch_t* branch = node;
        uint32_t child = 0;
        while (index >= branch->sizes[child]) index -= branch->sizes[child++];
        node = branch->children[child];
    }
    return llg_assoc_leaf_entry(node, stride, (uint32_t)index);
}
