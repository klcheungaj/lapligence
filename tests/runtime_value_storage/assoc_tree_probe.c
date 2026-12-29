/* Associative-array entry tree (container/assoc_tree.c): random inserts,
 * deletes, lookups, neighbors, positions and traversals of integral, wide,
 * wildcard and string keys against a direct-indexed reference, with the
 * tree's structure checked (separator order, subtree counts, leaf links, no
 * empty node) after every batch; ascending, descending and random fills and
 * drains; copy, merge and equality of large arrays; and the recursive element
 * kind. */
#include "llg_container.c"
#include "probe.h"
#include <inttypes.h>
#include <string.h>

static uint64_t rng_state = UINT64_C(0x9E3779B97F4A7C15);

static uint64_t rng_next(void) {
    rng_state ^= rng_state << 13;
    rng_state ^= rng_state >> 7;
    rng_state ^= rng_state << 17;
    return rng_state;
}

static uint64_t rng_below(uint64_t bound) { return rng_next() % bound; }

/* Every key below `node` orders at or after `low` (when given) and before
 * `high` (when given); returns the entries below it. */
static size_t check_node(const void* node, uint32_t height, size_t stride, uint8_t order,
                         const llg_assoc_key_t* low, const llg_assoc_key_t* high,
                         const llg_assoc_leaf_t** previous) {
    if (height == 0) {
        const llg_assoc_leaf_t* leaf = node;
        CHECK(leaf->count > 0);
        CHECK(leaf->count <= leaf->capacity);
        CHECK(leaf->prev == *previous);
        if (*previous) CHECK((*previous)->next == leaf);
        *previous = leaf;
        for (uint32_t i = 0; i < leaf->count; ++i) {
            const llg_assoc_key_t* key = llg_assoc_leaf_entry(leaf, stride, i);
            llg_assoc_probe_t probe = llg_assoc_probe(order, key);
            if (i) {
                const llg_assoc_key_t* before = llg_assoc_leaf_entry(leaf, stride, i - 1u);
                CHECK(llg_assoc_entry_vs_probe(before, &probe) < 0);
            }
            if (low) CHECK(llg_assoc_separator_vs_probe(low, &probe) <= 0);
            if (high) CHECK(llg_assoc_separator_vs_probe(high, &probe) > 0);
        }
        return leaf->count;
    }
    const llg_assoc_branch_t* branch = node;
    CHECK(branch->count >= 1u && branch->count <= LLG_ASSOC_FANOUT);
    size_t total = 0;
    for (uint32_t i = 0; i < branch->count; ++i) {
        const llg_assoc_key_t* child_low = i ? &branch->keys[i - 1u] : low;
        const llg_assoc_key_t* child_high = i + 1u < branch->count ? &branch->keys[i] : high;
        size_t below = check_node(branch->children[i], height - 1u, stride, order,
                                  child_low, child_high, previous);
        CHECK(below == branch->sizes[i]);
        total += below;
    }
    return total;
}

static void check_tree(const llg_assoc_tree_t* tree, size_t stride, uint8_t order) {
    if (!tree->root) {
        CHECK(tree->size == 0 && tree->height == 0);
        return;
    }
    CHECK(tree->size > 0);
    CHECK(tree->height < LLG_ASSOC_MAX_HEIGHT);
    if (tree->height) CHECK(((const llg_assoc_branch_t*)tree->root)->count >= 2u);
    const llg_assoc_leaf_t* previous = NULL;
    CHECK(check_node(tree->root, tree->height, stride, order, NULL, NULL, &previous) ==
          tree->size);
    CHECK(previous && previous->next == NULL);
}

static size_t leaf_count(const llg_assoc_tree_t* tree) {
    size_t leaves = 0;
    llg_assoc_iter_t iter;
    const void* last = NULL;
    for (const void* entry = llg_assoc_tree_first(tree, sizeof(llg_assoc_entry_t), &iter);
         entry; entry = llg_assoc_iter_next(&iter)) {
        if (iter.leaf != last) ++leaves;
        last = iter.leaf;
    }
    return leaves;
}

/* Entry slots allocated in the leaves. */
static size_t leaf_slots(const llg_assoc_tree_t* tree) {
    size_t slots = 0;
    llg_assoc_iter_t iter;
    const void* last = NULL;
    for (const void* entry = llg_assoc_tree_first(tree, sizeof(llg_assoc_entry_t), &iter);
         entry; entry = llg_assoc_iter_next(&iter)) {
        if (iter.leaf != last) slots += ((const llg_assoc_leaf_t*)iter.leaf)->capacity;
        last = iter.leaf;
    }
    return slots;
}

static sv4_t key_of(int64_t key) { return sv4_from_i64(key, 32); }

static uint64_t value_of(const llg_assoc_t* array, int64_t key) {
    sv4_t k = key_of(key);
    sv4_t value = llg_assoc_get_integral(array, k);
    sv4_destroy(&k);
    uint64_t number = sv4_to_u64(value);
    sv4_destroy(&value);
    return number;
}

#define RANGE 4096

/* Reference: present[k + RANGE / 2] and its value. */
static uint8_t present[RANGE];
static uint64_t values[RANGE];

static void check_against_reference(const llg_assoc_t* array) {
    check_tree(&array->entries, sizeof(llg_assoc_entry_t), LLG_ASSOC_ORDER_INTEGRAL);
    size_t count = 0;
    llg_assoc_iter_t iter;
    const llg_assoc_entry_t* entry = llg_assoc_first_entry(array, &iter);
    for (int64_t k = 0; k < RANGE; ++k) {
        if (!present[k]) continue;
        CHECK(entry);
        CHECK(sv4_to_i64(entry->key.integral) == k - RANGE / 2);
        CHECK(sv4_to_u64(entry->value) == values[k]);
        const llg_assoc_entry_t* at = llg_assoc_entry_at(array, count);
        CHECK(at == entry);
        entry = llg_assoc_iter_next(&iter);
        ++count;
    }
    CHECK(!entry);
    CHECK(count == llg_assoc_count(array));
    /* Backward. */
    entry = llg_assoc_tree_last(&array->entries, sizeof(*entry), &iter);
    for (int64_t k = RANGE - 1; k >= 0; --k) {
        if (!present[k]) continue;
        CHECK(entry && sv4_to_i64(entry->key.integral) == k - RANGE / 2);
        entry = llg_assoc_iter_prev(&iter);
    }
    CHECK(!entry);
}

static void check_neighbors(const llg_assoc_t* array, int64_t probe) {
    sv4_t key = key_of(probe);
    int32_t has = llg_assoc_next_integral(array, &key);
    int64_t expected = -1;
    for (int64_t k = probe + RANGE / 2 + 1; k < RANGE; ++k)
        if (k >= 0 && present[k]) { expected = k; break; }
    CHECK(has == (expected >= 0));
    if (has) CHECK(sv4_to_i64(key) == expected - RANGE / 2);
    sv4_destroy(&key);
    key = key_of(probe);
    has = llg_assoc_prev_integral(array, &key);
    expected = -1;
    for (int64_t k = probe + RANGE / 2 - 1; k >= 0; --k)
        if (k < RANGE && present[k]) { expected = k; break; }
    CHECK(has == (expected >= 0));
    if (has) CHECK(sv4_to_i64(key) == expected - RANGE / 2);
    sv4_destroy(&key);
}

static void check_random_integral(void) {
    memset(present, 0, sizeof(present));
    llg_assoc_t array;
    llg_assoc_init_integral(&array, 64, 0, 1, 32, 1, 1);
    for (uint32_t round = 0; round < 60; ++round) {
        /* Phases bias toward growth, then toward shrinking. */
        uint32_t insert_bias = (round / 10u) % 2u == 0 ? 70u : 30u;
        for (uint32_t op = 0; op < 400; ++op) {
            int64_t k = (int64_t)rng_below(RANGE);
            sv4_t key = key_of(k - RANGE / 2);
            if (rng_below(100) < insert_bias) {
                uint64_t number = rng_next();
                sv4_t value = sv4_from_u64(number, 64, 0);
                CHECK(llg_assoc_set_integral(&array, key, value));
                sv4_destroy(&value);
                present[k] = 1;
                values[k] = number;
            } else {
                CHECK(llg_assoc_delete_integral(&array, key) == present[k]);
                present[k] = 0;
            }
            CHECK(llg_assoc_exists_integral(&array, key) == present[k]);
            sv4_destroy(&key);
        }
        check_against_reference(&array);
        for (uint32_t i = 0; i < 64; ++i)
            check_neighbors(&array, (int64_t)rng_below(RANGE + 8) - RANGE / 2 - 4);
        for (int64_t k = 0; k < RANGE; k += 97)
            if (present[k]) CHECK(value_of(&array, k - RANGE / 2) == values[k]);
    }
    /* Drain in random order. */
    for (int64_t k = 0; k < RANGE; ++k) {
        int64_t j = (int64_t)rng_below(RANGE);
        if (!present[j]) continue;
        sv4_t key = key_of(j - RANGE / 2);
        CHECK(llg_assoc_delete_integral(&array, key));
        sv4_destroy(&key);
        present[j] = 0;
        if (k % 256 == 0) check_against_reference(&array);
    }
    for (int64_t k = 0; k < RANGE; ++k) {
        if (!present[k]) continue;
        sv4_t key = key_of(k - RANGE / 2);
        CHECK(llg_assoc_delete_integral(&array, key));
        sv4_destroy(&key);
        present[k] = 0;
    }
    CHECK(llg_assoc_count(&array) == 0 && array.entries.root == NULL);
    llg_assoc_destroy(&array);
}

/* Pattern 3: runs of 16 ascending keys from scattered bases. */
static uint64_t fill_key(int32_t pattern, size_t count, size_t i) {
    if (pattern == 0) return i;
    if (pattern == 1) return count - i;
    if (pattern == 2) return (i * UINT64_C(2654435761)) % UINT64_C(1000003);
    return ((i / 16u) * UINT64_C(2654435761)) % UINT64_C(1000003) * 32u + i % 16u;
}

/* Fills in key order keep leaves full, other orders keep most leaf slots in
 * use; any fill and drain keeps the tree valid and ends empty. */
static void check_fills(void) {
    const size_t count = 100000;
    size_t capacity = llg_assoc_leaf_capacity(sizeof(llg_assoc_entry_t));
    for (int32_t pattern = 0; pattern < 4; ++pattern) {
        llg_assoc_t array;
        llg_assoc_init_integral(&array, 16, 0, 1, 64, 0, 1);
        sv4_t value = sv4_from_u64(7, 16, 0);
        for (size_t i = 0; i < count; ++i) {
            sv4_t key = sv4_from_u64(fill_key(pattern, count, i), 64, 0);
            CHECK(llg_assoc_set_integral(&array, key, value));
            sv4_destroy(&key);
        }
        CHECK(llg_assoc_count(&array) == count);
        check_tree(&array.entries, sizeof(llg_assoc_entry_t), LLG_ASSOC_ORDER_INTEGRAL);
        size_t leaves = leaf_count(&array.entries);
        if (pattern < 2) CHECK(leaves <= count / capacity + 2u);
        else CHECK(leaves <= count / (capacity / 2u) + 2u);
        size_t slots = leaf_slots(&array.entries);
        printf("assoc_tree fill pattern %" PRId32 ": %zu leaves, %.3f of %zu slots used\n",
               pattern, leaves, (double)count / (double)slots, slots);
        CHECK(slots * 4u <= count * 5u + 2u * capacity);
        for (size_t i = 0; i < count; i += 3) {
            const llg_assoc_entry_t* entry = llg_assoc_entry_at(&array, i);
            CHECK(entry);
            if (pattern == 0) CHECK(sv4_to_u64(entry->key.integral) == i);
            if (pattern == 1) CHECK(sv4_to_u64(entry->key.integral) == i + 1u);
        }
        CHECK(!llg_assoc_entry_at(&array, count));
        /* Drain every other entry, then the rest. */
        for (int32_t pass = 0; pass < 2; ++pass) {
            for (size_t i = (size_t)pass; i < count; i += 2) {
                sv4_t key = sv4_from_u64(fill_key(pattern, count, i), 64, 0);
                CHECK(llg_assoc_delete_integral(&array, key));
                sv4_destroy(&key);
            }
            check_tree(&array.entries, sizeof(llg_assoc_entry_t), LLG_ASSOC_ORDER_INTEGRAL);
        }
        CHECK(llg_assoc_count(&array) == 0 && array.entries.root == NULL);
        sv4_destroy(&value);
        llg_assoc_destroy(&array);
    }
}

static void check_copy_merge_equal(void) {
    llg_assoc_t a, b, c, merged;
    llg_assoc_init_integral(&a, 32, 0, 1, 32, 0, 1);
    llg_assoc_init_integral(&b, 32, 0, 1, 32, 0, 1);
    llg_assoc_init_integral(&c, 32, 0, 1, 32, 0, 1);
    llg_assoc_init_integral(&merged, 32, 0, 1, 32, 0, 1);
    for (uint64_t i = 0; i < 5000; ++i) {
        sv4_t key = sv4_from_u64(i * 3u, 32, 0);
        sv4_t value = sv4_from_u64(i, 32, 0);
        CHECK(llg_assoc_set_integral(&a, key, value));
        sv4_destroy(&key);
        key = sv4_from_u64(i * 5u, 32, 0);
        CHECK(llg_assoc_set_integral(&b, key, value));
        sv4_destroy(&key);
        sv4_destroy(&value);
    }
    llg_assoc_copy(&c, &a);
    check_tree(&c.entries, sizeof(llg_assoc_entry_t), LLG_ASSOC_ORDER_INTEGRAL);
    sv4_t same = llg_assoc_equal(&a, &c, 0, 0);
    CHECK(sv4_to_u64(same) == 1);
    sv4_destroy(&same);
    same = llg_assoc_equal(&a, &b, 0, 0);
    CHECK(sv4_to_u64(same) == 0);
    sv4_destroy(&same);
    llg_assoc_merge(&merged, &a, &b);
    check_tree(&merged.entries, sizeof(llg_assoc_entry_t), LLG_ASSOC_ORDER_INTEGRAL);
    /* Keys 0..14995 step 3 and 0..24995 step 5, union. */
    size_t expected = 0;
    for (uint64_t k = 0; k < 25000; ++k)
        if ((k % 3 == 0 && k < 15000) || k % 5 == 0) ++expected;
    CHECK(llg_assoc_count(&merged) == expected);
    llg_assoc_destroy(&a);
    llg_assoc_destroy(&b);
    llg_assoc_destroy(&c);
    llg_assoc_destroy(&merged);
}

static sv4_t wide_key(int64_t k) {
    sv4_t base = sv4_from_i64(k, 100);
    sv4_t shift = sv4_from_u64(40, 32, 0);
    sv4_t key = sv4_shl(base, shift);
    sv4_destroy(&base);
    sv4_destroy(&shift);
    return key;
}

/* Wide (100-bit) and wildcard keys order by value; a wildcard key keeps only
 * its significant bits. */
static void check_wide_and_wildcard(void) {
    llg_assoc_t wide, wild;
    llg_assoc_init_integral(&wide, 8, 0, 1, 100, 1, 1);
    llg_assoc_init_integral(&wild, 8, 0, 1, 0, 0, 0);
    sv4_t value = sv4_from_u64(1, 8, 0);
    for (int64_t i = -3000; i < 3000; ++i) {
        int64_t k = (i * 7919) % 3001;
        sv4_t key = wide_key(k);
        CHECK(llg_assoc_set_integral(&wide, key, value));
        sv4_destroy(&key);
        key = sv4_from_i64(k, 64);
        CHECK(llg_assoc_set_integral(&wild, key, value));
        sv4_destroy(&key);
    }
    check_tree(&wide.entries, sizeof(llg_assoc_entry_t), LLG_ASSOC_ORDER_INTEGRAL);
    check_tree(&wild.entries, sizeof(llg_assoc_entry_t), LLG_ASSOC_ORDER_INTEGRAL);
    CHECK(llg_assoc_count(&wide) == llg_assoc_count(&wild));
    sv4_t first = SV4_EMPTY;
    CHECK(llg_assoc_first_integral(&wide, &first));
    sv4_t expected = wide_key(-3000);
    CHECK(sv4_same(first, expected));
    sv4_destroy(&expected);
    sv4_destroy(&first);
    sv4_destroy(&value);
    llg_assoc_destroy(&wide);
    llg_assoc_destroy(&wild);
}

static void random_text(char* text, size_t* length) {
    *length = (size_t)rng_below(6);
    for (size_t i = 0; i < *length; ++i) text[i] = (char)('a' + rng_below(4));
}

static void check_strings(void) {
    llg_assoc_t array;
    llg_assoc_value_t values_array;
    llg_assoc_init_string(&array, 8, 0, 1);
    llg_assoc_value_init_string(&values_array, &(llg_value_desc_t){LLG_VALUE_STRING, 0, 0, 0, 0, 0, 0, NULL, NULL, 0});
    sv4_t value = sv4_from_u64(3, 8, 0);
    for (uint32_t op = 0; op < 20000; ++op) {
        char text[8];
        size_t length;
        random_text(text, &length);
        if (rng_below(3)) {
            CHECK(llg_assoc_set_string(&array, text, length, value));
            CHECK(llg_assoc_value_set_string_string(&values_array, text, length,
                                                    llg_string_bytes(text, length)));
        } else {
            int32_t had = llg_assoc_exists_string(&array, text, length);
            CHECK(llg_assoc_delete_string(&array, text, length) == had);
            CHECK(llg_assoc_value_delete_string(&values_array, text, length) == had);
        }
        if (op % 1000 == 0) {
            check_tree(&array.entries, sizeof(llg_assoc_entry_t), LLG_ASSOC_ORDER_STRING);
            check_tree(&values_array.entries, sizeof(llg_assoc_value_entry_t),
                       LLG_ASSOC_ORDER_STRING);
            CHECK(llg_assoc_count(&array) == llg_assoc_value_count(&values_array));
            /* first/next walks both in the same order; each value is its key. */
            const uint8_t* key = NULL;
            size_t key_length = 0;
            size_t walked = 0;
            int32_t more = llg_assoc_first_string(&array, &key, &key_length);
            while (more) {
                llg_string_t held = llg_assoc_value_get_string(&values_array, key, key_length);
                CHECK(held.len == key_length && (!key_length || memcmp(held.data, key, key_length) == 0));
                llg_string_destroy(&held);
                ++walked;
                char current[8];
                if (key_length) memcpy(current, key, key_length);
                more = llg_assoc_next_string(&array, current, key_length, &key, &key_length);
            }
            CHECK(walked == llg_assoc_count(&array));
        }
    }
    sv4_destroy(&value);
    llg_assoc_destroy(&array);
    llg_assoc_value_destroy(&values_array);
}

/* The probe's comparison of keys of at most 64 bits agrees with the general
 * one for every width and signedness pair. */
static void check_narrow_compare(void) {
    static const uint32_t widths[] = {0, 1, 7, 8, 31, 32, 33, 63, 64, 65, 100};
    const size_t kinds = sizeof(widths) / sizeof(widths[0]);
    for (int32_t round = 0; round < 20000; ++round) {
        uint32_t wa = widths[rng_below(kinds)], wb = widths[rng_below(kinds)];
        int8_t sa = (int8_t)rng_below(2), sb = (int8_t)rng_below(2);
        uint64_t va = rng_below(4) ? rng_next() : rng_below(3);
        uint64_t vb = rng_below(4) ? va ^ rng_below(4) : rng_next();
        llg_assoc_key_t a, b;
        a.integral = wa > 64u ? sv4_zero(wa, sa) : sv4_from_u64(va, wa, sa);
        b.integral = wb > 64u ? sv4_zero(wb, sb) : sv4_from_u64(vb, wb, sb);
        if (wa > 64u) llg_sv4_set_word(&a.integral, 0, va, 0, 0);
        if (wb > 64u) llg_sv4_set_word(&b.integral, 0, vb, 0, 0);
        llg_assoc_probe_t probe = llg_assoc_probe(LLG_ASSOC_ORDER_INTEGRAL, &b);
        int32_t general = llg_integral_compare(a.integral, b.integral);
        CHECK(llg_assoc_entry_vs_probe(&a, &probe) == general);
        CHECK(llg_assoc_separator_vs_probe(&a, &probe) == general);
        sv4_destroy(&a.integral);
        sv4_destroy(&b.integral);
    }
}

int main(void) {
    size_t live = value_test_live();
    check_random_integral();
    check_narrow_compare();
    check_fills();
    check_copy_merge_equal();
    check_wide_and_wildcard();
    check_strings();
    CHECK(value_test_live() == live);
    puts("assoc tree probe passed");
    return 0;
}
