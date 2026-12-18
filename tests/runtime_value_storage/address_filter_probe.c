#include "llg_rt.c"
#include "probe.h"
#include "probe_co.h"

/* A filter never hides a key its index holds: a lookup of a live key finds
 * it through growth, removal and refiltering, and the filter turns most
 * absent keys away. Keys lie 24 bytes apart, the compact backend's packed
 * value; every other address of some power-of-two strides passes more often
 * (address_filter_bit). */
enum { KEYS = 20000, KEY_STRIDE = 24 };

static char* key_bytes;

static sv4_t* key(size_t i) {
    return (sv4_t*)(void*)(key_bytes + i * KEY_STRIDE);
}

static size_t passed(const llg_address_filter_t* filter, size_t count) {
    size_t n = 0;
    for (size_t i = 0; i < count; ++i) n += (size_t)address_filter_maybe(filter, key(i));
    return n;
}

static void exercise_filter(void) {
    enum { ENTRIES = 32768 };
    llg_address_filter_t filter = {0};
    address_filter_reset(&filter, ENTRIES, "probe filter");
    for (size_t i = 0; i < KEYS; i += 2) address_filter_set(&filter, key(i));
    for (size_t i = 0; i < KEYS; i += 2) CHECK(address_filter_maybe(&filter, key(i)));
    /* Half the keys are absent; 13 bits per present key let through about 1
     * in 13 of them, well under a quarter. */
    size_t false_positives = passed(&filter, KEYS) - KEYS / 2;
    CHECK(false_positives < KEYS / 2 / 4);
    /* A reset of the same size clears every bit in place. */
    uint64_t* words = filter.words;
    address_filter_reset(&filter, ENTRIES, "probe filter");
    CHECK(filter.words == words && passed(&filter, KEYS) == 0);
    /* The smallest index still has a whole word of bits. */
    address_filter_reset(&filter, 1, "probe filter");
    address_filter_set(&filter, key(0));
    CHECK(address_filter_maybe(&filter, key(0)));
    address_filter_release(&filter);
    CHECK(filter.words == NULL);
}

/* Rows: every live row is found, a freed row is not, and the bits freed rows
 * leave are dropped once the set bits outnumber the rows by an eighth of the
 * index. */
static void exercise_rows(void) {
    llg_rt_init();
    llg_wait_subscription_t* nodes = calloc(KEYS, sizeof(*nodes));
    CHECK(nodes != NULL);
    uint64_t inserts = wait_source_inserts;
    for (size_t i = 0; i < KEYS; ++i) {
        nodes[i].source = wait_source_get(key(i));
        wait_subscription_insert(&nodes[i], &nodes[i].source->head);
        /* A small index stays at most half full: short probe sequences. */
        if (g.wait_sources_capacity < LLG_WAIT_SOURCES_DENSE)
            CHECK(g.n_wait_sources <= g.wait_sources_capacity / 2);
    }
    CHECK(g.wait_sources_capacity > LLG_WAIT_SOURCES_DENSE);
    CHECK(wait_source_inserts == inserts + KEYS);
    CHECK(g.n_wait_sources == KEYS && g.wait_source_filter.ones <= KEYS);
    for (size_t i = 0; i < KEYS; ++i) CHECK(wait_source_find(key(i)) == nodes[i].source);
    inserts = wait_source_inserts;
    size_t refilters = 0;
    for (size_t i = 0; i < KEYS; i += 2) {
        size_t ones = g.wait_source_filter.ones;
        wait_subscription_unlink(&nodes[i]);
        if (g.wait_source_filter.ones < ones) ++refilters;
        CHECK(g.wait_source_filter.ones <=
              g.n_wait_sources + g.wait_sources_capacity / LLG_WAIT_SOURCE_FILTER_STALE_DIVISOR);
    }
    /* Freeing creates nothing, and a pooled row names no key. */
    CHECK(wait_source_inserts == inserts);
    for (size_t i = 0; i < KEYS; i += 2) CHECK(nodes[i].source->key == NULL);
    CHECK(refilters > 0);
    for (size_t i = 0; i < KEYS; ++i)
        CHECK(wait_source_find(key(i)) == (i % 2 ? nodes[i].source : NULL));
    /* Rows come back for the freed keys, from the pool. */
    for (size_t i = 0; i < KEYS; i += 2) {
        nodes[i].source = wait_source_get(key(i));
        wait_subscription_insert(&nodes[i], &nodes[i].source->head);
    }
    for (size_t i = 0; i < KEYS; ++i) CHECK(wait_source_find(key(i)) == nodes[i].source);
    /* A lookup creates nothing. */
    inserts = wait_source_inserts;
    CHECK(wait_source_find(key(1)) != NULL && wait_source_inserts == inserts);
    for (size_t i = 0; i < KEYS; ++i) wait_subscription_unlink(&nodes[i]);
    CHECK(g.n_wait_sources == 0);
    for (size_t i = 0; i < KEYS; ++i) CHECK(wait_source_find(key(i)) == NULL);
    free(nodes);
    /* A new lifetime starts past every count of the last one. */
    inserts = wait_source_inserts;
    llg_rt_cleanup();
    CHECK(g.wait_source_filter.words == NULL);
    CHECK(wait_source_lifetime > inserts && wait_source_inserts == wait_source_lifetime);
}

/* A waiter that re-arms after each wake frees its row and creates it again:
 * the key comes back to its own bit, so the filter is never rebuilt. A bit
 * set for a key without a row stands for the stale bits a rebuild drops. */
static void exercise_row_churn(void) {
    enum { LIVE = 8, WAKES = 1000 };
    llg_rt_init();
    llg_wait_subscription_t nodes[LIVE] = {{0}};
    for (size_t i = 0; i < LIVE; ++i) {
        nodes[i].source = wait_source_get(key(i));
        wait_subscription_insert(&nodes[i], &nodes[i].source->head);
    }
    address_filter_set(&g.wait_source_filter, key(KEYS - 1));
    CHECK(address_filter_maybe(&g.wait_source_filter, key(KEYS - 1)));
    size_t ones = g.wait_source_filter.ones;
    for (size_t wake = 0; wake < WAKES; ++wake) {
        wait_subscription_unlink(&nodes[0]);
        nodes[0].source = wait_source_get(key(0));
        wait_subscription_insert(&nodes[0], &nodes[0].source->head);
    }
    CHECK(g.wait_source_filter.ones == ones);
    CHECK(address_filter_maybe(&g.wait_source_filter, key(KEYS - 1)));
    for (size_t i = 0; i < LIVE; ++i) CHECK(wait_source_find(key(i)) == nodes[i].source);
    for (size_t i = 0; i < LIVE; ++i) wait_subscription_unlink(&nodes[i]);
    llg_rt_cleanup();
}

/* A shadow's kept absence: with the target's bit clear it outlives the rows of
 * other keys coming and going, and a row created for the target ends it; with
 * the bit set (a freed row's, or another key's) any created row ends it. */
static void exercise_shadow_absence(void) {
    enum { LIVE = 4 };
    llg_rt_init();
    llg_wait_subscription_t nodes[LIVE] = {{0}}, target = {0};
    for (size_t i = 0; i < LIVE; ++i) {
        nodes[i].source = wait_source_get(key(i));
        wait_subscription_insert(&nodes[i], &nodes[i].source->head);
    }
    size_t clear = LIVE;
    while (address_filter_maybe(&g.wait_source_filter, key(clear))) ++clear;
    llg_nba_shadow_t shadow = {0};
    shadow.target = key(clear);
    CHECK(nba_shadow_row(&shadow) == NULL && (shadow.row_epoch & 1u));
    uint64_t kept = shadow.row_epoch;
    for (size_t wake = 0; wake < 100; ++wake) {
        wait_subscription_unlink(&nodes[0]);
        nodes[0].source = wait_source_get(key(0));
        wait_subscription_insert(&nodes[0], &nodes[0].source->head);
        CHECK(nba_shadow_row(&shadow) == NULL && shadow.row_epoch == kept);
    }
    target.source = wait_source_get(key(clear));
    wait_subscription_insert(&target, &target.source->head);
    CHECK(nba_shadow_row(&shadow) == target.source);
    /* Freed, the target keeps its bit: only the count of created rows holds
     * the absence now, and the row it gets again is found. */
    wait_subscription_unlink(&target);
    CHECK(nba_shadow_row(&shadow) == NULL && !(shadow.row_epoch & 1u));
    target.source = wait_source_get(key(clear));
    wait_subscription_insert(&target, &target.source->head);
    CHECK(nba_shadow_row(&shadow) == target.source);
    wait_subscription_unlink(&target);
    for (size_t i = 0; i < LIVE; ++i) wait_subscription_unlink(&nodes[i]);
    llg_rt_cleanup();
}

/* A shadow's kept row: the target's row through its row being freed and
 * created again, its pooled row going to another key, and a new lifetime. */
static void exercise_shadow_rows(void) {
    llg_rt_init();
    llg_wait_subscription_t a = {0}, b = {0};
    llg_nba_shadow_t shadow = {0};
    shadow.target = key(1);
    CHECK(nba_shadow_row(&shadow) == NULL);
    /* A row created for the target is found; one for another key is not. */
    b.source = wait_source_get(key(2));
    wait_subscription_insert(&b, &b.source->head);
    CHECK(nba_shadow_row(&shadow) == NULL);
    a.source = wait_source_get(key(1));
    wait_subscription_insert(&a, &a.source->head);
    llg_wait_source_t* row = a.source;
    CHECK(nba_shadow_row(&shadow) == row);
    /* Freed and created again on the next wait: the pool returns the row. */
    wait_subscription_unlink(&a);
    CHECK(nba_shadow_row(&shadow) == NULL);
    a.source = wait_source_get(key(1));
    wait_subscription_insert(&a, &a.source->head);
    CHECK(a.source == row && nba_shadow_row(&shadow) == row);
    /* Freed while kept and handed to another key: the kept row is not taken
     * for the target's. */
    wait_subscription_unlink(&b);
    wait_subscription_unlink(&a);
    b.source = wait_source_get(key(3));
    wait_subscription_insert(&b, &b.source->head);
    CHECK(b.source == row && row->key == key(3));
    CHECK(nba_shadow_row(&shadow) == NULL);
    a.source = wait_source_get(key(1));
    wait_subscription_insert(&a, &a.source->head);
    row = a.source;
    CHECK(nba_shadow_row(&shadow) == row);
    /* The next lifetime never reads the row kept from this one. */
    wait_subscription_unlink(&a);
    wait_subscription_unlink(&b);
    llg_rt_cleanup();
    llg_rt_init();
    CHECK(nba_shadow_row(&shadow) == NULL);
    a.source = wait_source_get(key(1));
    wait_subscription_insert(&a, &a.source->head);
    CHECK(nba_shadow_row(&shadow) == a.source);
    wait_subscription_unlink(&a);
    llg_rt_cleanup();
}

/* Whether the commit of `shadow` is a plain store now (commit_nbas). */
static int32_t shadow_plain(llg_nba_shadow_t* shadow) {
    return nba_shadow_row(shadow) == NULL && nba_shadow_plain(shadow);
}

/* A shadow's plain-store fact: a target without a row that nothing observes
 * outside one commits as a plain store, and the fact outlives the rows of
 * other keys. Each registration of a consumer outside the row ends it for the
 * target it names (clocking history, bound marker, sampled history, clock
 * signal, sampled array cells), a value-scope cell never has it, and a row of
 * the target, an active force, a deferred trigger, a wide value or one of
 * another width take the publishing commit. */
static void exercise_shadow_plain_fact(void) {
    enum { TARGETS = 6, CELLS = 4 };
    llg_rt_init();
    sv4_t signals[TARGETS], cells[CELLS], marker = SV4_EMPTY;
    for (size_t i = 0; i < TARGETS; ++i) signals[i] = sv4_from_u64(0, 8, 0);
    for (size_t i = 0; i < CELLS; ++i) cells[i] = sv4_from_u64(0, 8, 0);
    llg_nba_shadow_t shadows[TARGETS + 1];
    memset(shadows, 0, sizeof shadows);
    for (size_t i = 0; i <= TARGETS; ++i) {
        shadows[i].target = i < TARGETS ? &signals[i] : &cells[1];
        shadows[i].value = sv4_from_u64(1, 8, 0);
        CHECK(shadow_plain(&shadows[i]));
        CHECK((shadows[i].row & 3u) == 3u);
    }
    llg_wait_subscription_t other = {0}, own = {0};
    for (size_t wake = 0; wake < 3; ++wake) {
        uint64_t fact = shadows[0].row;
        other.source = wait_source_get(key(0));
        wait_subscription_insert(&other, &other.source->head);
        CHECK(shadow_plain(&shadows[0]) && shadows[0].row == fact);
        wait_subscription_unlink(&other);
    }
    llg_rt_clocking_history_signal(&signals[1]);
    CHECK(!shadow_plain(&shadows[1]) && shadow_plain(&shadows[0]));
    llg_dependency_bind(&signals[2], &marker);
    CHECK(!shadow_plain(&shadows[2]) && shadow_plain(&shadows[0]));
    llg_sampled_register_history(&signals[3], 1);
    CHECK(!shadow_plain(&shadows[3]) && shadow_plain(&shadows[0]));
    (void)clock_signal_get(&signals[4]);
    CHECK(!shadow_plain(&shadows[4]) && shadow_plain(&shadows[0]));
    CHECK(llg_sampled_cells(cells, CELLS) != NULL);
    CHECK(!shadow_plain(&shadows[TARGETS]) && shadow_plain(&shadows[0]));
    llg_value_scope_t* scope = llg_value_scope_begin(1);
    uint64_t fact = 0;
    CHECK(!plain_store_learn(&fact, llg_value_scope_values(scope)) && (fact & 3u) == 1u);
    llg_value_scope_end(scope);
    /* The gates of every commit: an active force closes it, and its release
     * reopens it although the force table keeps the slot. */
    sv4_t forced = sv4_from_u64(3, 8, 0);
    llg_force(&signals[5], forced);
    CHECK(g.forces_active == 1 && !shadow_plain(&shadows[5]));
    llg_release(&signals[5]);
    CHECK(g.force_count == 1 && g.forces_active == 0 && shadow_plain(&shadows[5]));
    sv4_destroy(&forced);
    llg_deferred_trigger_t trigger;
    memset(&trigger, 0, sizeof trigger);
    g.deferred_triggers = &trigger;
    CHECK(!shadow_plain(&shadows[5]));
    g.deferred_triggers = NULL;
    sv4_replace(&shadows[5].value, sv4_from_u64(1, 9, 0));
    CHECK(!shadow_plain(&shadows[5]));
    sv4_replace(&signals[5], sv4_from_u64(0, 100, 0));
    sv4_replace(&shadows[5].value, sv4_from_u64(1, 100, 0));
    CHECK(!shadow_plain(&shadows[5]));
    /* A row of the target publishes; once it is freed the fact is learnt
     * again. */
    own.source = wait_source_get(&signals[0]);
    wait_subscription_insert(&own, &own.source->head);
    CHECK(nba_shadow_row(&shadows[0]) == own.source);
    wait_subscription_unlink(&own);
    CHECK(shadow_plain(&shadows[0]));
    llg_rt_cleanup();
    for (size_t i = 0; i <= TARGETS; ++i) llg_nba_shadow_destroy(&shadows[i]);
    for (size_t i = 0; i < TARGETS; ++i) sv4_destroy(&signals[i]);
    for (size_t i = 0; i < CELLS; ++i) sv4_destroy(&cells[i]);
    sv4_destroy(&marker);
}

/* The address index (clock signals, sampled values) finds every record
 * through each growth of the index and its filter. */
typedef struct {
    void* unused;
    const void* key;
} probe_record_t;

static void exercise_address_index(void) {
    llg_address_index_t index = {0};
    probe_record_t* records = calloc(KEYS, sizeof(*records));
    CHECK(records != NULL);
    for (size_t i = 0; i < KEYS; i += 2) {
        records[i].key = key(i);
        address_index_insert(&index, &records[i], offsetof(probe_record_t, key));
        CHECK(address_index_find(&index, key(i), offsetof(probe_record_t, key)) == &records[i]);
    }
    for (size_t i = 0; i < KEYS; ++i)
        CHECK(address_index_find(&index, key(i), offsetof(probe_record_t, key)) ==
              (i % 2 ? NULL : &records[i]));
    CHECK(passed(&index.filter, KEYS) - KEYS / 2 < KEYS / 2 / 4);
    address_index_release(&index);
    CHECK(index.filter.words == NULL && index.items == NULL);
    free(records);
}

/* Bindings added one by one, through every growth of the binding index and
 * its filter: each bound storage finds its binding, and most storage without
 * one is turned away. */
static void exercise_bindings(void) {
    llg_rt_init();
    sv4_t marker = SV4_EMPTY;
    for (size_t i = 0; i < KEYS; i += 2) {
        llg_dependency_bind(key(i), &marker);
        CHECK(dependency_key_head(key(i)) != NULL);
        CHECK(dependency_key_head(key(i))->key == key(i));
    }
    for (size_t i = 0; i < KEYS; ++i) CHECK((dependency_key_head(key(i)) != NULL) == (i % 2 == 0));
    CHECK(passed(&llg_dependency_filter, KEYS) - KEYS / 2 < KEYS / 2 / 4);
    llg_rt_cleanup();
    CHECK(llg_dependency_filter.words == NULL);
    sv4_destroy(&marker);
}

int main(void) {
    key_bytes = calloc(KEYS, KEY_STRIDE);
    CHECK(key_bytes != NULL);
    exercise_filter();
    exercise_rows();
    exercise_row_churn();
    exercise_shadow_absence();
    exercise_shadow_rows();
    exercise_shadow_plain_fact();
    exercise_address_index();
    exercise_bindings();
    free(key_bytes);
    puts("address filters: OK");
    return 0;
}
