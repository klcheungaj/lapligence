#include "llg_rt.c"
#include "probe.h"

/* Dense sampled cell images (sampling.c) copy at a Preponed sample only the
 * cells written since the previous one, and the sampled save table of a
 * descriptor array (fixed_arrays.c) returns to its initial capacity once
 * bursts of writes stop. */

#define CELLS 64u
#define DESCRIPTOR_CELLS 5000u

static sv4_t first[CELLS], second[CELLS], outside;
static double reals[4];

/* The Preponed sample of the next time slot. */
static void next_slot(void) {
    g.now++;
    sample_preponed_values();
}

static void write_cell(sv4_t* cell, uint64_t value) {
    sv4_t owned = sv4_from_u64(value, 8, 0);
    llg_ba(cell, owned);
    sv4_destroy(&owned);
}

static void dense_images(void) {
    llg_rt_init();
    for (unsigned i = 0; i < CELLS; i++) {
        first[i] = sv4_from_u64(i, 8, 0);
        second[i] = sv4_from_u64(100u + i, 8, 0);
    }
    outside = sv4_zero(8, 0);
    for (unsigned i = 0; i < 4; i++) reals[i] = 0.5 + i;
    /* Registered out of address order: the lookup index sorts them. */
    const sv4_t* b = llg_sampled_cells(second, CELLS);
    const sv4_t* a = llg_sampled_cells(first, CELLS);
    const double* r = llg_sampled_real_cells(reals, 4);
    CHECK(a && b && r);
    CHECK(llg_sampled_cells(first, CELLS) == a);
    CHECK(g.sampled_cell_index_count == 3 && fixed_marked_arrays == 3);
    for (size_t i = 1; i < g.sampled_cell_index_count; i++)
        CHECK(g.sampled_cell_index[i - 1]->base < g.sampled_cell_index[i]->base);
    llg_sampled_cells_t* fa = sampled_cells_registered((uintptr_t)first);
    llg_sampled_cells_t* fb = sampled_cells_registered((uintptr_t)second);
    llg_sampled_cells_t* fr = sampled_cells_registered((uintptr_t)reals);
    CHECK(fa && fb && fr && fa->image == a && fb->image == b && fr->real_image == r);

    /* A store before the first sample that publishes nothing, as an
     * initializer does, still reaches the image: that sample copies all. */
    sv4_replace(&first[5], sv4_from_u64(55, 8, 0));
    next_slot();
    expect_number(sv4_clone(&a[5]), 55);
    CHECK(!fa->whole && fa->changed_count == 0);

    /* Each written cell is listed once; a signal outside the images is not. */
    write_cell(&first[3], 33);
    write_cell(&first[3], 34);
    write_cell(&second[CELLS - 1], 7);
    write_cell(&outside, 1);
    llg_ba_d(&reals[2], 9.0);
    CHECK(fa->changed_count == 1 && fa->changed[0] == 3 && fa->listed[3]);
    CHECK(fb->changed_count == 1 && fb->changed[0] == CELLS - 1);
    CHECK(fr->changed_count == 1 && fr->changed[0] == 2);
    /* Until the next sample the image keeps the slot's Preponed values. */
    expect_number(sv4_clone(&a[3]), 3);
    expect_number(sv4_clone(&b[CELLS - 1]), 100u + CELLS - 1);
    CHECK(r[2] == 2.5);
    next_slot();
    expect_number(sv4_clone(&a[3]), 34);
    expect_number(sv4_clone(&b[CELLS - 1]), 7);
    CHECK(r[2] == 9.0);
    CHECK(fa->changed_count == 0 && !fa->listed[3] && fb->changed_count == 0 &&
          fr->changed_count == 0);

    /* A slot without writes copies nothing and keeps every value. */
    next_slot();
    expect_number(sv4_clone(&a[3]), 34);
    expect_number(sv4_clone(&a[5]), 55);

    /* Every cell written twice in one slot: the list stays within the array. */
    for (unsigned round = 0; round < 2; round++)
        for (unsigned i = 0; i < CELLS; i++) write_cell(&first[i], 128u + round + i);
    CHECK(fa->changed_count == CELLS);
    next_slot();
    for (unsigned i = 0; i < CELLS; i++) expect_number(sv4_clone(&a[i]), 129u + i);

    /* Stores that publish nothing (a quiet VPI put) are listed too. */
    llg_store_unpublished(&first[7], sv4_from_u64(77, 8, 0));
    llg_store_unpublished_d(&reals[0], 4.0);
    CHECK(fa->changed_count == 1 && fr->changed_count == 1);
    next_slot();
    expect_number(sv4_clone(&a[7]), 77);
    CHECK(r[0] == 4.0);

    llg_rt_cleanup();
    CHECK(g.sampled_cells == NULL && g.sampled_cell_index == NULL &&
          g.sampled_cell_index_count == 0);
    CHECK(fixed_marked_arrays == 0 && fixed_dense_low == UINTPTR_MAX && fixed_dense_high == 0);
    for (unsigned i = 0; i < CELLS; i++) {
        sv4_destroy(&first[i]);
        sv4_destroy(&second[i]);
    }
    sv4_destroy(&outside);
}

/* The granule map in front of the image search: every cell of an image is
 * in a set granule and a cell more than a granule away from every image is
 * not, through rebuilds (an image below the mapped range) and additions
 * inside it. The images are carved from one pool, so the storage between
 * them lies within the images' bounds. */
#define POOL 4096u
static sv4_t pool[POOL];
static const struct {
    unsigned first, count;
} pool_images[] = {{2048u, 64u}, {0u, 64u}, {4000u, 50u}, {1000u, 1u}};
#define POOL_IMAGES (sizeof(pool_images) / sizeof(pool_images[0]))

static unsigned pool_distance(unsigned cell, size_t images) {
    unsigned best = POOL;
    for (size_t i = 0; i < images; i++) {
        unsigned low = pool_images[i].first, high = low + pool_images[i].count - 1u;
        unsigned d = cell < low ? low - cell : cell > high ? cell - high : 0u;
        if (d < best) best = d;
    }
    return best;
}

static void dense_map(void) {
    llg_rt_init();
    for (unsigned i = 0; i < POOL; i++) pool[i] = sv4_zero(8, 0);
    const unsigned granule_cells =
        (unsigned)(((size_t)1 << LLG_SAMPLED_CELL_MAP_MIN_SHIFT) / sizeof(sv4_t)) + 1u;
    for (size_t added = 1; added <= POOL_IMAGES; added++) {
        CHECK(llg_sampled_cells(&pool[pool_images[added - 1u].first],
                                pool_images[added - 1u].count) != NULL);
        CHECK(fixed_dense_shift == LLG_SAMPLED_CELL_MAP_MIN_SHIFT);
        for (unsigned cell = 0; cell < POOL; cell++) {
            unsigned d = pool_distance(cell, added);
            int maybe = fixed_dense_maybe((uintptr_t)&pool[cell]);
            if (d == 0) CHECK(maybe);
            if (d > granule_cells) CHECK(!maybe);
        }
    }
    /* A write between the images lists nothing; one inside lists its cell. */
    next_slot();
    write_cell(&pool[500], 5);
    write_cell(&pool[1000], 6);
    write_cell(&pool[3000], 7);
    for (llg_sampled_cells_t* item = g.sampled_cells; item; item = item->next)
        CHECK(item->changed_count == (item->base == (uintptr_t)&pool[1000] ? 1u : 0u));
    next_slot();
    llg_rt_cleanup();
    CHECK(fixed_dense_map == NULL);
    for (unsigned i = 0; i < POOL; i++) sv4_destroy(&pool[i]);
}

static llg_fixed_array_t descriptor;
static uint8_t shadow[DESCRIPTOR_CELLS];

/* Changes cell `index` in the current slot: the sampled value is the one
 * before the change. */
static void change(uint64_t index) {
    uint8_t old = shadow[index];
    shadow[index] = (uint8_t)(old % 250u + 1u);
    write_cell(llg_fixed_array_cell(&descriptor, index), shadow[index]);
    expect_number(sv4_clone(llg_fixed_array_sampled_peek(&descriptor, index)), old);
    expect_number(sv4_clone(llg_fixed_array_peek(&descriptor, index)), shadow[index]);
}

static void burst(void) {
    next_slot();
    for (uint64_t i = 0; i < DESCRIPTOR_CELLS; i++) change(i);
}

/* One slot that changes `count` cells, then the capacity the table has. */
static size_t slot_changing(uint64_t count) {
    next_slot();
    for (uint64_t i = 0; i < count; i++) change((g.now * 7u + i) % DESCRIPTOR_CELLS);
    return descriptor.sampled->capacity;
}

static void save_table_shrinks(void) {
    llg_rt_init();
    llg_fixed_array_init(&descriptor, DESCRIPTOR_CELLS, sv4_zero(8, 0), NULL);
    llg_fixed_array_sampled(&descriptor);
    burst();
    const size_t peak = descriptor.sampled->capacity;
    CHECK(peak == 16384u);
    /* The slot after the burst resets nothing; then each run of
     * LLG_FIXED_SAMPLED_SHRINK_SLOTS sparse slots halves the table, down to
     * its initial capacity. */
    for (uint64_t slot = 1; slot <= 64u * 12u; slot++) {
        size_t halvings = (size_t)((slot - 1u) / LLG_FIXED_SAMPLED_SHRINK_SLOTS);
        size_t expected = halvings >= 10u ? LLG_FIXED_INDEX_INITIAL_CAPACITY : peak >> halvings;
        CHECK(slot_changing(1) == expected);
    }
    /* A second burst grows it again, and a slot filling an eighth of the
     * table restarts the count. */
    burst();
    CHECK(descriptor.sampled->capacity == peak);
    for (unsigned slot = 1; slot <= 62u; slot++) CHECK(slot_changing(1) == peak);
    CHECK(slot_changing(peak / LLG_FIXED_SAMPLED_SHRINK_FILL) == peak);
    for (unsigned slot = 0; slot < 64u; slot++) CHECK(slot_changing(1) == peak);
    CHECK(slot_changing(1) == peak / 2u);
    llg_rt_cleanup();
    llg_fixed_array_destroy(&descriptor);
    CHECK(value_test_live() <= 2);
}

/* The references of the probe's registration tables (llg_rt.h), which
 * every table shares: a table is built once its rows took theirs. */
#define PROBE_REFS 2048u
static llg_reg_ref_t probe_refs[PROBE_REFS];
static uint32_t probe_ref_count;

static void probe_store(volatile llg_reg_ref_t* refs) {
    for (uint32_t index = 0; index < probe_ref_count; index++) refs[index] = probe_refs[index];
}

static uint16_t probe_object(const void* object) {
    CHECK(probe_ref_count < PROBE_REFS);
    probe_refs[probe_ref_count].object = (void*)(uintptr_t)object;
    return (uint16_t)++probe_ref_count;
}

static uint16_t probe_function(llg_reg_fn function) {
    CHECK(probe_ref_count < PROBE_REFS);
    probe_refs[probe_ref_count].function = function;
    return (uint16_t)++probe_ref_count;
}

static llg_reg_table_t probe_table(const void* rows, uint32_t count) {
    return (llg_reg_table_t){.rows = rows, .refs = probe_store, .count = count,
                             .ref_count = probe_ref_count};
}

/* The registration tables register each row as its own call does, rows in
 * table order, and refuse a row naming neither or both kinds of storage. */
static sv4_t table_signals[3], table_cells[4], table_clock;
static double table_real, table_real_cells[2];
static const sv4_t* table_images[3];
static const double* table_real_image;
static const sv4_t* table_cell_image;
static const double* table_real_cells_image;

static void table_domain_value(void* data, sv4_t* out) {
    (void)data;
    sv4_replace(out, sv4_from_u64(1, 1, 0));
}

static void registration_tables(void) {
    llg_rt_init();
    probe_ref_count = 0;
    for (unsigned i = 0; i < 3; i++) table_signals[i] = sv4_from_u64(i, 8, 0);
    for (unsigned i = 0; i < 4; i++) table_cells[i] = sv4_from_u64(10u + i, 8, 0);
    table_clock = sv4_zero(1, 0);
    table_real = 1.5;
    const llg_sampled_signal_row_t signal_rows_0[2] = {
        {.value = probe_object(&table_signals[0]), .value_image = probe_object(&table_images[0])},
        {.real = probe_object(&table_real), .real_image = probe_object(&table_real_image)}};
    const llg_sampled_signal_row_t signal_rows_1[2] = {
        {.value = probe_object(&table_signals[1]), .value_image = probe_object(&table_images[1])},
        {.value = probe_object(&table_signals[2]), .value_image = probe_object(&table_images[2])}};
    const llg_reg_table_t signals[2] = {probe_table(signal_rows_0, 2),
                                        probe_table(signal_rows_1, 2)};
    CHECK(llg_sampled_register_signals(signals, 2) == 1);
    for (unsigned i = 0; i < 3; i++) {
        CHECK(table_images[i] && table_images[i] == llg_sampled_register_value(&table_signals[i]));
        expect_number(sv4_clone(table_images[i]), i);
    }
    CHECK(table_real_image && *table_real_image == 1.5);
    const llg_sampled_cells_row_t cells[2] = {
        {.cells = probe_object(table_cells), .image = probe_object(&table_cell_image), .count = 4},
        {.real_cells = probe_object(table_real_cells),
         .real_image = probe_object(&table_real_cells_image), .count = 2}};
    const llg_reg_table_t cell_tables[1] = {probe_table(cells, 2)};
    CHECK(llg_sampled_register_cell_images(cell_tables, 1) == 1);
    CHECK(table_cell_image == llg_sampled_cells(table_cells, 4));
    expect_number(sv4_clone(&table_cell_image[3]), 13);
    CHECK(table_real_cells_image == llg_sampled_real_cells(table_real_cells, 2));
    /* Clock 1 is an edge of the clock signal, clock 0 an event clock. */
    const llg_sampled_clock_row_t clocks[2] = {
        {.clock = 1, .signal = probe_object(&table_clock), .edge = LLG_EV_POSEDGE}, {.clock = 0}};
    const llg_reg_table_t clock_tables[1] = {probe_table(clocks, 2)};
    CHECK(llg_sampled_register_clocks(clock_tables, 1) == 1);
    CHECK(find_sampled_clock(1) && find_sampled_clock(1)->signal == &table_clock);
    CHECK(find_sampled_clock(0) && !find_sampled_clock(0)->signal);
    const llg_sampled_domain_row_t domain = {
        .identity = 0, .clock = 1, .value = probe_function((llg_reg_fn)table_domain_value),
        .history_ticks = 2};
    const llg_reg_table_t domain_tables[1] = {probe_table(&domain, 1)};
    CHECK(llg_sampled_register_domains(domain_tables, 1) == 1);
    CHECK(find_sampled_domain(0) != NULL);
    CHECK(!g.finish && !llg_last_failure);
    llg_rt_cleanup();
    /* Both kinds, neither kind, an edge without a signal, an empty table, a
     * reference the table does not hold. */
    for (int variant = 0; variant < 5; variant++) {
        llg_rt_init();
        probe_ref_count = 0;
        const llg_sampled_signal_row_t both = {
            .value = probe_object(&table_signals[0]), .value_image = probe_object(&table_images[0]),
            .real = probe_object(&table_real), .real_image = probe_object(&table_real_image)};
        const llg_sampled_signal_row_t neither = {.value_image = probe_object(&table_images[0])};
        const llg_sampled_signal_row_t stray = {
            .value = probe_object(&table_signals[0]),
            .value_image = (uint16_t)(probe_ref_count + 1u)};
        const llg_reg_table_t bad_signals[1] = {
            probe_table(variant == 0 ? &both : variant == 1 ? &neither : &stray, 1)};
        const llg_sampled_clock_row_t edge = {.clock = 0, .edge = LLG_EV_POSEDGE};
        const llg_reg_table_t bad_clocks[1] = {probe_table(&edge, 1)};
        const llg_reg_table_t empty[2] = {probe_table(cells, 2), probe_table(cells, 0)};
        int32_t ok = variant == 2   ? llg_sampled_register_clocks(bad_clocks, 1)
                     : variant == 3 ? llg_sampled_register_cell_images(empty, 2)
                                    : llg_sampled_register_signals(bad_signals, 1);
        CHECK(ok == 0 && g.finish && llg_last_failure);
        llg_last_failure = 0;
        llg_rt_cleanup();
    }
    for (unsigned i = 0; i < 3; i++) sv4_destroy(&table_signals[i]);
    for (unsigned i = 0; i < 4; i++) sv4_destroy(&table_cells[i]);
    sv4_destroy(&table_clock);
}

/* Many images registered from tables out of address order: the index grows
 * through every power of two, stays ordered by base, and finds each image,
 * which a second registration of the same cells shares. */
#define MANY_IMAGES 1000u
static sv4_t many_cells[MANY_IMAGES * 2u];
static const sv4_t* many_images[MANY_IMAGES];

static void many_cell_images(void) {
    llg_rt_init();
    probe_ref_count = 0;
    for (unsigned i = 0; i < MANY_IMAGES * 2u; i++)
        many_cells[i] = sv4_from_u64(i % 256u, 8, 0);
    static llg_sampled_cells_row_t rows[MANY_IMAGES];
    static const sv4_t* row_cells[MANY_IMAGES];
    for (unsigned i = 0; i < MANY_IMAGES; i++) {
        /* Ascending pairs of two cells, every seventh one from the top. */
        unsigned at = i % 7u == 3u ? MANY_IMAGES - 1u - i / 7u : i;
        row_cells[i] = &many_cells[2u * at];
        rows[i] = (llg_sampled_cells_row_t){
            .cells = probe_object(row_cells[i]), .image = probe_object(&many_images[i]),
            .count = 2};
    }
    llg_reg_table_t tables[4];
    for (unsigned table = 0; table < 4; table++)
        tables[table] = probe_table(rows + 256u * table, table < 3 ? 256u : MANY_IMAGES - 768u);
    int32_t registered = llg_sampled_register_cell_images(tables, 4);
    /* Rows of the top and of the bottom meet: a later row may name cells an
     * earlier one has, which shares its image. */
    CHECK(registered == 1);
    for (size_t i = 1; i < g.sampled_cell_index_count; i++)
        CHECK(g.sampled_cell_index[i - 1]->base < g.sampled_cell_index[i]->base);
    for (unsigned i = 0; i < MANY_IMAGES; i++) {
        llg_sampled_cells_t* item = sampled_cells_registered((uintptr_t)row_cells[i]);
        CHECK(item && item->image == many_images[i]);
        CHECK(llg_sampled_cells(row_cells[i], 2) == many_images[i]);
        const unsigned cell = (unsigned)(row_cells[i] - many_cells) + 1u;
        expect_number(sv4_clone(&many_images[i][1]), cell % 256u);
    }
    CHECK(sampled_cells_registered((uintptr_t)&many_cells[1]) == NULL);
    llg_rt_cleanup();
    for (unsigned i = 0; i < MANY_IMAGES * 2u; i++) sv4_destroy(&many_cells[i]);
}

int main(void) {
    registration_tables();
    many_cell_images();
    dense_images();
    dense_map();
    save_table_shrinks();
    puts("sampled cells: OK");
    return 0;
}
