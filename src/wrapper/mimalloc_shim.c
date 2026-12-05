/*
 * mimalloc_shim.c — redirect C allocator symbols to mimalloc via --wrap.
 *
 * With -Wl,--wrap=malloc, every unresolved `malloc` reference becomes `__wrap_malloc`,
 * forwarded here to the mi_* functions, so C and C++ allocations (Slang, fmt) use mimalloc
 * without touching operator new/delete (which would clash with the static libstdc++). The
 * mi_* prototypes are declared locally, so no mimalloc include path is needed; build.rs
 * compiles mimalloc's static.c beside this file.
 */

#include <stddef.h>

/* Forward-declare the mimalloc primitives we need. */
extern void *mi_malloc(size_t size);
extern void *mi_calloc(size_t count, size_t size);
extern void *mi_realloc(void *p, size_t newsize);
extern void  mi_free(void *p);
extern void *mi_aligned_alloc(size_t alignment, size_t size);

void *__wrap_malloc(size_t size)                            { return mi_malloc(size); }
void *__wrap_calloc(size_t n, size_t size)                  { return mi_calloc(n, size); }
void *__wrap_realloc(void *p, size_t size)                  { return mi_realloc(p, size); }
void  __wrap_free(void *p)                                  { mi_free(p); }
void *__wrap_aligned_alloc(size_t alignment, size_t size)   { return mi_aligned_alloc(alignment, size); }
int   __wrap_posix_memalign(void **pp, size_t alignment, size_t size) {
    *pp = mi_aligned_alloc(alignment, size);
    return *pp ? 0 : 12; /* ENOMEM */
}
