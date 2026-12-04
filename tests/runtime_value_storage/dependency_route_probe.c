#include "llg_rt.c"
#include "probe.h"
#include "probe_co.h"

/* A deferred write routes bound markers (change_route_markers) only for
 * storage with an array contents marker or a packed binding of its own
 * (publish_routes_markers). The dependency index hashes addresses into
 * buckets that other storage shares, so the gate compares keys: storage
 * whose bucket holds only another storage's binding routes nothing,
 * wherever the addresses put the two. */
int main(void) {
    enum { CELLS = 4096 };
    llg_rt_init();
    sv4_t* cells = calloc(CELLS, sizeof(*cells));
    CHECK(cells != NULL);
    sv4_t marker = sv4_zero(1, 0);
    CHECK(!publish_routes_markers(&cells[0], NULL));
    llg_dependency_bind(&cells[0], &marker);
    CHECK(publish_routes_markers(&cells[0], NULL));
    /* Among 4096 addresses some share the bound cell's bucket. */
    size_t bucket = dependency_bucket(&cells[0]);
    size_t shared = 0;
    for (size_t i = 1; i < CELLS; ++i) {
        if (dependency_bucket(&cells[i]) != bucket) continue;
        ++shared;
        CHECK(dependency_bucket_head(&cells[i]) != NULL);
        CHECK(!publish_routes_markers(&cells[i], NULL));
        CHECK(publish_routes_markers(&cells[i], &marker));
    }
    CHECK(shared > 0);
    llg_rt_cleanup();
    free(cells);
    sv4_destroy(&marker);
    puts("dependency route gate: OK");
    return 0;
}
