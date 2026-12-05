#include "llg_rt.c"
#include "probe.h"
#include "probe_co.h"

/* A deferred write routes bound markers (change_route_markers) only for
 * storage with an array contents marker or a packed binding of its own
 * (publish_routes_markers). The dependency index probes from a slot that
 * other storage can share, so the gate compares keys: storage whose probe
 * starts at the bound storage's entry routes nothing, wherever the addresses
 * put the two. */
int main(void) {
    enum { CELLS = 4096 };
    llg_rt_init();
    sv4_t* cells = calloc(CELLS, sizeof(*cells));
    CHECK(cells != NULL);
    sv4_t marker = sv4_zero(1, 0);
    CHECK(!publish_routes_markers(&cells[0], NULL));
    llg_dependency_bind(&cells[0], &marker);
    CHECK(publish_routes_markers(&cells[0], NULL));
    /* Among 4096 addresses some start their probe at the bound cell's slot. */
    size_t mask = llg_dependency_index_capacity - 1;
    size_t home = address_hash(&cells[0]) & mask;
    size_t shared = 0;
    for (size_t i = 1; i < CELLS; ++i) {
        if ((address_hash(&cells[i]) & mask) != home) continue;
        ++shared;
        CHECK(dependency_key_head(&cells[i]) == NULL);
        CHECK(!publish_routes_markers(&cells[i], NULL));
        CHECK(publish_routes_markers(&cells[i], &marker));
    }
    CHECK(shared > 0);
    llg_rt_cleanup();

    /* The bindings of one storage walk, and so toggle their markers, newest
     * first since the index last grew, then the older ones oldest first: the
     * first growth relinks the 64 bindings before the 65th. */
    enum { MARKERS = 70, BEFORE_GROWTH = 64 };
    static sv4_t markers[MARKERS];
    llg_rt_init();
    for (int32_t i = 0; i < MARKERS; ++i) llg_dependency_bind(&cells[1], &markers[i]);
    int32_t at = 0;
    for (llg_dependency_binding_t* binding = dependency_key_head(&cells[1]); binding;
         binding = binding->key_next, ++at) {
        int32_t expected = at < MARKERS - BEFORE_GROWTH ? MARKERS - 1 - at
                                                        : at - (MARKERS - BEFORE_GROWTH);
        CHECK(at < MARKERS && binding->dependency == &markers[expected]);
    }
    CHECK(at == MARKERS);
    llg_rt_cleanup();
    free(cells);
    sv4_destroy(&marker);
    puts("dependency route gate: OK");
    return 0;
}
