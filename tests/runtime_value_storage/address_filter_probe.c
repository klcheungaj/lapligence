#include "llg_rt.c"
#include "probe.h"
#include "probe_co.h"

/* A filter never hides a key its index holds: a lookup of a live key finds
 * it through growth, removal and refiltering, and the filter turns most
 * absent keys away. */
enum { KEYS = 20000 };

static size_t passed(const llg_address_filter_t* filter, const sv4_t* keys, size_t count) {
    size_t n = 0;
    for (size_t i = 0; i < count; ++i) n += (size_t)address_filter_maybe(filter, &keys[i]);
    return n;
}

static void exercise_filter(sv4_t* keys) {
    enum { ENTRIES = 32768 };
    llg_address_filter_t filter = {0};
    address_filter_reset(&filter, ENTRIES, "probe filter");
    for (size_t i = 0; i < KEYS; i += 2) address_filter_set(&filter, &keys[i]);
    for (size_t i = 0; i < KEYS; i += 2) CHECK(address_filter_maybe(&filter, &keys[i]));
    /* Half the keys are absent; 13 bits per present key let through about 1
     * in 13 of them, well under a quarter. */
    size_t false_positives = passed(&filter, keys, KEYS) - KEYS / 2;
    CHECK(false_positives < KEYS / 2 / 4);
    /* A reset of the same size clears every bit in place. */
    uint64_t* words = filter.words;
    address_filter_reset(&filter, ENTRIES, "probe filter");
    CHECK(filter.words == words && passed(&filter, keys, KEYS) == 0);
    /* Every other address of a power-of-two stride, as of the cells of an
     * array, at 6.5 bits per present key: about 1 in 7 absent addresses
     * passes. The product's top bits alone let through two thirds of them at
     * a stride of 32 bytes; the fold of its halves keeps it under a third. */
    char* bytes = calloc((size_t)KEYS * 256, 1);
    CHECK(bytes != NULL);
    for (size_t stride = 8; stride <= 256; stride *= 2) {
        address_filter_reset(&filter, ENTRIES / 2, "probe filter");
        for (size_t i = 0; i < KEYS; i += 2) address_filter_set(&filter, bytes + i * stride);
        size_t strided = 0;
        for (size_t i = 1; i < KEYS; i += 2)
            strided += (size_t)address_filter_maybe(&filter, bytes + i * stride);
        CHECK(strided < KEYS / 2 / 3);
    }
    free(bytes);
    /* The smallest index still has a whole word of bits. */
    address_filter_reset(&filter, 1, "probe filter");
    address_filter_set(&filter, &keys[0]);
    CHECK(address_filter_maybe(&filter, &keys[0]));
    address_filter_release(&filter);
    CHECK(filter.words == NULL);
}

/* Rows: every live row is found, a freed row is not, and the bits freed rows
 * leave are dropped once they reach an eighth of the index. */
static void exercise_rows(sv4_t* keys) {
    llg_rt_init();
    llg_wait_subscription_t* nodes = calloc(KEYS, sizeof(*nodes));
    CHECK(nodes != NULL);
    uint64_t epoch = wait_source_epoch;
    for (size_t i = 0; i < KEYS; ++i) {
        nodes[i].source = wait_source_get(&keys[i]);
        wait_subscription_insert(&nodes[i], &nodes[i].source->head);
    }
    CHECK(wait_source_epoch == epoch + KEYS);
    CHECK(g.n_wait_sources == KEYS && g.wait_source_stale == 0);
    for (size_t i = 0; i < KEYS; ++i) CHECK(wait_source_find(&keys[i]) == nodes[i].source);
    epoch = wait_source_epoch;
    size_t refilters = 0;
    for (size_t i = 0; i < KEYS; i += 2) {
        size_t stale = g.wait_source_stale;
        wait_subscription_unlink(&nodes[i]);
        if (g.wait_source_stale < stale) ++refilters;
        CHECK(g.wait_source_stale <= g.wait_sources_capacity / LLG_WAIT_SOURCE_FILTER_STALE_DIVISOR);
    }
    CHECK(wait_source_epoch == epoch + KEYS / 2);
    CHECK(refilters > 0);
    for (size_t i = 0; i < KEYS; ++i)
        CHECK(wait_source_find(&keys[i]) == (i % 2 ? nodes[i].source : NULL));
    /* Rows come back for the freed keys, from the pool. */
    for (size_t i = 0; i < KEYS; i += 2) {
        nodes[i].source = wait_source_get(&keys[i]);
        wait_subscription_insert(&nodes[i], &nodes[i].source->head);
    }
    for (size_t i = 0; i < KEYS; ++i) CHECK(wait_source_find(&keys[i]) == nodes[i].source);
    /* A lookup changes no epoch. */
    epoch = wait_source_epoch;
    CHECK(wait_source_find(&keys[1]) != NULL && wait_source_epoch == epoch);
    for (size_t i = 0; i < KEYS; ++i) wait_subscription_unlink(&nodes[i]);
    CHECK(g.n_wait_sources == 0);
    for (size_t i = 0; i < KEYS; ++i) CHECK(wait_source_find(&keys[i]) == NULL);
    free(nodes);
    /* Each lifetime ends its epoch: a row found in it is stale in the next. */
    epoch = wait_source_epoch;
    llg_rt_cleanup();
    CHECK(g.wait_source_filter.words == NULL);
    CHECK(wait_source_epoch != epoch);
}

/* The address index (clock signals, sampled values) finds every record
 * through each growth of the index and its filter. */
typedef struct {
    void* unused;
    const void* key;
} probe_record_t;

static void exercise_address_index(sv4_t* keys) {
    llg_address_index_t index = {0};
    probe_record_t* records = calloc(KEYS, sizeof(*records));
    CHECK(records != NULL);
    for (size_t i = 0; i < KEYS; i += 2) {
        records[i].key = &keys[i];
        address_index_insert(&index, &records[i], offsetof(probe_record_t, key));
        CHECK(address_index_find(&index, &keys[i], offsetof(probe_record_t, key)) == &records[i]);
    }
    for (size_t i = 0; i < KEYS; ++i)
        CHECK(address_index_find(&index, &keys[i], offsetof(probe_record_t, key)) ==
              (i % 2 ? NULL : &records[i]));
    CHECK(passed(&index.filter, keys, KEYS) - KEYS / 2 < KEYS / 2 / 4);
    address_index_release(&index);
    CHECK(index.filter.words == NULL && index.items == NULL);
    free(records);
}

/* Bindings added one by one, through every growth of the binding index and
 * its filter: each bound storage finds its binding, and most storage without
 * one is turned away. */
static void exercise_bindings(sv4_t* keys) {
    llg_rt_init();
    sv4_t marker = SV4_EMPTY;
    for (size_t i = 0; i < KEYS; i += 2) {
        llg_dependency_bind(&keys[i], &marker);
        CHECK(dependency_key_head(&keys[i]) != NULL);
        CHECK(dependency_key_head(&keys[i])->key == &keys[i]);
    }
    for (size_t i = 0; i < KEYS; ++i) CHECK((dependency_key_head(&keys[i]) != NULL) == (i % 2 == 0));
    CHECK(passed(&llg_dependency_filter, keys, KEYS) - KEYS / 2 < KEYS / 2 / 4);
    llg_rt_cleanup();
    CHECK(llg_dependency_filter.words == NULL);
    sv4_destroy(&marker);
}

int main(void) {
    sv4_t* keys = calloc(KEYS, sizeof(*keys));
    CHECK(keys != NULL);
    exercise_filter(keys);
    exercise_rows(keys);
    exercise_address_index(keys);
    exercise_bindings(keys);
    free(keys);
    puts("address filters: OK");
    return 0;
}
