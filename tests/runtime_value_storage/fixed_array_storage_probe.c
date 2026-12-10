/* Descriptor ownership and storage are independent of the logical 16M extent. */
#include "llg_rt.c"
#include "probe.h"
#include <string.h>

static void lifecycle(void) {
    for (unsigned round = 0; round < 100; ++round) {
        llg_rt_init();
        llg_fixed_array_t source = {0}, target = {0}, converted = {0};
        llg_fixed_array_init(&source, UINT64_C(16777216), sv4_x(129, 0), NULL);
        llg_fixed_array_init(&target, UINT64_C(16777216), sv4_x(129, 0), NULL);
        llg_fixed_array_init(&converted, UINT64_C(16777216), sv4_zero(129, 0), NULL);
        for (uint64_t index = 0; index < 1000; ++index)
            CHECK(sv4_is_unknown(*llg_fixed_array_peek(&source, index)));
        CHECK(source.count == 0);
        sv4_t* stable = llg_fixed_array_cell(&target, 0);
        sv4_t value = sv4_from_u64(7, 129, 0);
        llg_ba(llg_fixed_array_cell(&source, 0), value);
        sv4_destroy(&value);
        llg_fixed_array_copy(&target, &source, 0, 0);
        CHECK(stable == llg_fixed_array_cell(&target, 0));
        expect_number(sv4_clone(stable), 7);
        expect_number(llg_fixed_array_compare(&source, &target, 1, 0), 1);
        CHECK(sv4_is_unknown(*llg_fixed_array_peek(&target, 1)));
        llg_fixed_array_copy(&converted, &source, 1, 0);
        expect_number(sv4_clone(llg_fixed_array_peek(&converted, 1)), 0);
        llg_fixed_array_copy(&target, &source, 0, 1);
        value = sv4_from_u64(11, 129, 0);
        llg_ba(llg_fixed_array_cell(&source, 0), value);
        sv4_destroy(&value);
        llg_rt_run();
        expect_number(sv4_clone(stable), 7);
        llg_fixed_array_copy(&source, &source, 0, 0);
        expect_number(sv4_clone(llg_fixed_array_peek(&source, 0)), 11);
        llg_fixed_array_copy(&target, &source, 0, 1);
        llg_rt_cleanup(); /* Cancels and destroys the uncommitted snapshot. */
        llg_fixed_array_destroy(&source);
        llg_fixed_array_destroy(&target);
        llg_fixed_array_destroy(&converted);
        CHECK(value_test_live() == 0 && value_test_bytes() == 0);
    }
    CHECK(value_test_peak_live() < 100);
}

static void stream_oracle(void) {
    llg_rt_init();
    llg_fixed_array_t source = {0}, target = {0};
    llg_fixed_array_init(&source, 5, sv4_zero(8, 0), NULL);
    llg_fixed_array_init(&target, 5, sv4_zero(8, 0), NULL);
    for (uint64_t i = 0; i < 5; ++i) {
        sv4_t value = sv4_from_u64(i + 1, 8, 0);
        llg_ba(llg_fixed_array_cell(&source, i), value);
        sv4_destroy(&value);
    }
    llg_fixed_array_stream_copy(&target, &source, 0, 0, 16);
    const uint64_t expected[5] = {4, 5, 2, 3, 1};
    for (uint64_t i = 0; i < 5; ++i)
        expect_number(sv4_clone(llg_fixed_array_peek(&target, i)), expected[i]);
    llg_rt_cleanup();
    llg_fixed_array_destroy(&source);
    llg_fixed_array_destroy(&target);
    CHECK(value_test_live() == 0);
}

/* Cells of every layout reach their array's marker from their address, across
 * block and directory boundaries, and inertial sites stay apart per cell and
 * site. */
static void block_storage(void) {
    llg_rt_init();
    sv4_t marker = sv4_zero(1, 0);
    llg_fixed_array_t paged = {0}, sparse = {0}, directed = {0};
    const uint64_t directed_total = 3 * LLG_FIXED_DIRECTORY_CELLS + 5;
    llg_fixed_array_init(&paged, 100, sv4_zero(8, 0), &marker);
    llg_fixed_array_init(&sparse, LLG_FIXED_PAGED_CELLS + 1, sv4_zero(8, 0), &marker);
    llg_fixed_array_init(&directed, directed_total, sv4_zero(8, 0), &marker);
    CHECK(fixed_paged(&paged) && fixed_paged(&directed) && !fixed_paged(&sparse));
    sv4_t* cells[110];
    const uint64_t positions[4] = {0, 31, 32, 99};
    const uint64_t directed_positions[6] = {0, 63, 64, LLG_FIXED_DIRECTORY_CELLS - 1, LLG_FIXED_DIRECTORY_CELLS,
                                            directed_total - 1};
    for (size_t i = 0; i < 4; ++i) cells[i] = llg_fixed_array_cell(&paged, positions[i]);
    for (size_t i = 4; i < 104; ++i) cells[i] = llg_fixed_array_cell(&sparse, (i - 4) * 37);
    for (size_t i = 104; i < 110; ++i) cells[i] = llg_fixed_array_cell(&directed, directed_positions[i - 104]);
    CHECK(paged.count == 4 && sparse.count == 100 && directed.count == 6);
    CHECK(directed.capacity == 4);
    for (size_t i = 0; i < 110; ++i) {
        uint64_t before = llg_sv4_word(marker, 0, LLG_SV4_BITS) & 1u;
        sv4_t value = sv4_from_u64(i + 1, 8, 0);
        llg_ba(cells[i], value);
        sv4_destroy(&value);
        CHECK((llg_sv4_word(marker, 0, LLG_SV4_BITS) & 1u) != before);
    }
    for (size_t i = 0; i < 4; ++i) {
        CHECK(llg_fixed_array_cell(&paged, positions[i]) == cells[i]);
        expect_number(sv4_clone(llg_fixed_array_peek(&paged, positions[i])), i + 1);
    }
    for (size_t i = 4; i < 104; ++i) {
        CHECK(llg_fixed_array_cell(&sparse, (i - 4) * 37) == cells[i]);
        expect_number(sv4_clone(llg_fixed_array_peek(&sparse, (i - 4) * 37)), i + 1);
    }
    for (size_t i = 104; i < 110; ++i) {
        CHECK(llg_fixed_array_cell(&directed, directed_positions[i - 104]) == cells[i]);
        expect_number(sv4_clone(llg_fixed_array_peek(&directed, directed_positions[i - 104])), i + 1);
    }
    expect_number(sv4_clone(llg_fixed_array_peek(&paged, 33)), 0);
    expect_number(sv4_clone(llg_fixed_array_peek(&directed, 2 * LLG_FIXED_DIRECTORY_CELLS)), 0);
    CHECK(directed.count == 6);
    int first_site = 0, second_site = 0;
    llg_inertial_t** first = llg_fixed_array_inertial(cells[0], &first_site);
    CHECK(first == llg_fixed_array_inertial(cells[0], &first_site));
    CHECK(first != llg_fixed_array_inertial(cells[0], &second_site));
    CHECK(first != llg_fixed_array_inertial(cells[50], &first_site));
    CHECK(*first == NULL);
    llg_rt_cleanup();
    llg_fixed_array_destroy(&paged);
    llg_fixed_array_destroy(&sparse);
    llg_fixed_array_destroy(&directed);
    sv4_destroy(&marker);
    /* Marker flips cache their two constant values for the process. */
    CHECK(value_test_live() <= 2);
}

static size_t block_count(const llg_fixed_array_t* array) {
    size_t blocks = 0;
    for (const struct llg_fixed_block* block = array->blocks; block; block = block->next) ++blocks;
    return blocks;
}

static size_t directory_count(const llg_fixed_array_t* array) {
    size_t directories = 0;
    for (size_t i = 0; i < array->capacity; ++i) directories += array->directories[i] != NULL;
    return directories;
}

/* A huge array allocates only the pages and directories it writes, beside a
 * top table of its extent / LLG_FIXED_DIRECTORY_CELLS entries; reads allocate
 * nothing. Both sides of the paging bound keep their cells. */
static void paging_growth(void) {
    llg_rt_init();
    const uint64_t total = UINT64_C(1) << 24;
    llg_fixed_array_t huge = {0};
    llg_fixed_array_init(&huge, total, sv4_zero(32, 0), NULL);
    for (uint64_t i = 0; i < 100000; ++i) expect_number(sv4_clone(llg_fixed_array_peek(&huge, i * 167)), 0);
    CHECK(huge.count == 0 && huge.capacity == 0 && huge.blocks == NULL);
    for (uint64_t i = 0; i < 10; ++i) {
        sv4_t value = sv4_from_u64(i + 1, 32, 0);
        llg_ba(llg_fixed_array_cell(&huge, i * (total / 10) + 3), value);
        sv4_destroy(&value);
    }
    CHECK(huge.count == 10 && block_count(&huge) == 10);
    CHECK(huge.capacity == total / LLG_FIXED_DIRECTORY_CELLS && directory_count(&huge) == 10);
    for (uint64_t i = 0; i < 100000; ++i) (void)llg_fixed_array_peek(&huge, i * 167);
    CHECK(huge.count == 10 && block_count(&huge) == 10 && directory_count(&huge) == 10);
    for (uint64_t i = 0; i < 10; ++i)
        expect_number(sv4_clone(llg_fixed_array_peek(&huge, i * (total / 10) + 3)), i + 1);
    llg_fixed_array_destroy(&huge);

    llg_fixed_array_t at = {0}, above = {0};
    llg_fixed_array_init(&at, LLG_FIXED_PAGED_CELLS, sv4_zero(8, 0), NULL);
    llg_fixed_array_init(&above, LLG_FIXED_PAGED_CELLS + 1, sv4_zero(8, 0), NULL);
    CHECK(fixed_paged(&at) && !fixed_paged(&above));
    const uint64_t ends[2] = {0, LLG_FIXED_PAGED_CELLS - 1};
    for (size_t i = 0; i < 2; ++i) {
        sv4_t value = sv4_from_u64(i + 5, 8, 0);
        llg_ba(llg_fixed_array_cell(&at, ends[i]), value);
        llg_ba(llg_fixed_array_cell(&above, ends[i]), value);
        sv4_destroy(&value);
    }
    sv4_t value = sv4_from_u64(9, 8, 0);
    llg_ba(llg_fixed_array_cell(&above, LLG_FIXED_PAGED_CELLS), value);
    sv4_destroy(&value);
    CHECK(at.capacity == LLG_FIXED_TOP_DIRECTORIES && directory_count(&at) == 2 && block_count(&at) == 2);
    CHECK(above.count == 3 && block_count(&above) == 1);
    for (size_t i = 0; i < 2; ++i) {
        expect_number(sv4_clone(llg_fixed_array_peek(&at, ends[i])), i + 5);
        expect_number(sv4_clone(llg_fixed_array_peek(&above, ends[i])), i + 5);
    }
    expect_number(sv4_clone(llg_fixed_array_peek(&above, LLG_FIXED_PAGED_CELLS)), 9);
    expect_number(sv4_clone(llg_fixed_array_peek(&at, LLG_FIXED_PAGED_CELLS / 2)), 0);
    llg_rt_cleanup();
    llg_fixed_array_destroy(&at);
    llg_fixed_array_destroy(&above);
    CHECK(value_test_live() <= 2);
}

int main(int argc, char** argv) {
    if (argc > 1 && strcmp(argv[1], "invalid-index") == 0) {
        llg_fixed_array_t value = {0};
        llg_fixed_array_init(&value, 1, sv4_zero(8, 0), NULL);
        (void)llg_fixed_array_cell(&value, UINT64_MAX);
        return 1;
    }
    lifecycle();
    stream_oracle();
    block_storage();
    paging_growth();
    puts("fixed array storage: OK");
    return 0;
}
