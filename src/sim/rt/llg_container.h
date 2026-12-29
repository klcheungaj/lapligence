// llg_container.h -- scheduler-independent unpacked container storage.
#ifndef LLG_CONTAINER_H
#define LLG_CONTAINER_H

#include "llg_value.h"
#include "llg_string.h"
#include "llg_rng.h"

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
    LLG_CONTAINER_REDUCE_SUM = 0,
    LLG_CONTAINER_REDUCE_PRODUCT = 1,
    LLG_CONTAINER_REDUCE_AND = 2,
    LLG_CONTAINER_REDUCE_OR = 3,
    LLG_CONTAINER_REDUCE_XOR = 4,
};

typedef void (*llg_container_notify_fn)(sv4_t* contents, sv4_t* shape,
                                        int32_t change);

/* Packed inputs/indices/keys are borrowed for the call. Packed return values
 * are independent owners; destroy or move them. Init/destroy delimit each
 * container lifetime; setters deep-copy and replacements destroy old elements.
 * Pinned references own detached cells after removal and release them on the
 * final reference drop. A borrowed interior pointer cannot survive mutation.
 * Recursive value descriptors use llg_value_copy/llg_value_drop, never memcpy. */

/* Evaluate one packed array element for an array-method `with` clause. The
 * callback borrows the source element/index and receives an initialized empty
 * `out`. It must write an independent owner; the caller destroys that owner.
 * `context` is borrowed for the callback. */
typedef void (*llg_container_eval_fn)(sv4_t* out, sv4_t item, sv4_t index,
                                      void* context);

enum {
    LLG_VALUE_PACKED = 0,
    LLG_VALUE_REAL = 1,
    LLG_VALUE_STRING = 2,
    LLG_VALUE_CHANDLE = 3,
    LLG_VALUE_EVENT = 4,
    LLG_VALUE_AGGREGATE = 5,
    LLG_VALUE_FIXED_ARRAY = 6,
    /* A queue or dynamic array nested in a value: `item_count` is
     * LLG_VALUE_CONTAINER_DYNAMIC for a dynamic array,
     * LLG_VALUE_CONTAINER_QUEUE for an unbounded queue, and that plus the
     * maximum element count for a bounded queue. */
    LLG_VALUE_CONTAINER = 7,
    LLG_VALUE_OPAQUE = 8,
    /* A `process` handle: an identity whose element owns one reference. */
    LLG_VALUE_PROCESS = 9,
    /* An associative array nested in a value: `item_count` is 1 for a string
     * key, 2 for a class key, and `packed_*` give an integral key. */
    LLG_VALUE_ASSOC = 10,
    /* A fixed array of `item_count` elements of `element` whose elements are
     * stored on use in `value.cells` (container/value_cells.c); the emitter
     * chooses it over LLG_VALUE_FIXED_ARRAY above its dense limit. */
    LLG_VALUE_FIXED_CELLS = 11,
};
enum {
    LLG_VALUE_CONTAINER_DYNAMIC = 0,
    LLG_VALUE_CONTAINER_QUEUE = 1,
};

/* First member of every collected object; owned by the collector. `state`
 * packs, from bit 0, the mark epoch, the pin count and the creation serial.
 * It is one word with masks, not bitfields, so its layout is the same on
 * every compiler. The serial numbers objects from 1 and orders class keys of
 * associative arrays (S07-D9). gc/readme.md gives the choice of widths. */
#ifndef LLG_GC_MARK_BITS
#define LLG_GC_MARK_BITS 8
#endif
#ifndef LLG_GC_PIN_BITS
#define LLG_GC_PIN_BITS 16
#endif
#ifndef LLG_GC_SERIAL_BITS
#define LLG_GC_SERIAL_BITS 40
#endif
#define LLG_GC_MARK_MAX ((UINT64_C(1) << LLG_GC_MARK_BITS) - 1)
#define LLG_GC_PIN_MAX ((UINT64_C(1) << LLG_GC_PIN_BITS) - 1)
#define LLG_GC_SERIAL_MAX ((UINT64_C(1) << LLG_GC_SERIAL_BITS) - 1)
#define LLG_GC_PIN_SHIFT LLG_GC_MARK_BITS
#define LLG_GC_SERIAL_SHIFT (LLG_GC_MARK_BITS + LLG_GC_PIN_BITS)
typedef struct llg_gc_type llg_gc_type_t;
typedef struct llg_gc_tracer llg_gc_tracer_t;
struct llg_gc_type {
    const char* name;
    // Visit every outgoing handle (llg_gc_visit and friends).
    void (*trace)(void* object, llg_gc_tracer_t* tracer);
    // Optional: nonzero when the object's own storage contains an address
    // reported through llg_gc_visit_interior (see llg_gc_interior_hit).
    int32_t (*interior)(const void* object, const llg_gc_tracer_t* tracer);
    // Release the object's fields; never follows handles or frees `object`.
    void (*finalize)(void* object);
    // Optional (LLG_GC_VERIFY): poison an unreachable object kept allocated so
    // a later access through a missed root is reported, not undefined.
    void (*condemn)(void* object);
    // Position of the object's class among keys of a class-indexed array:
    // keys sort by rank, then creation (S07-D9). 0 for any other object.
    uint32_t rank;
};
typedef struct llg_gc_header {
    const llg_gc_type_t* type;
    uint64_t state;
} llg_gc_header_t;
_Static_assert(LLG_GC_MARK_BITS + LLG_GC_PIN_BITS + LLG_GC_SERIAL_BITS <= 64,
               "the header word holds its three fields");
_Static_assert(sizeof(void*) != 8 || sizeof(llg_gc_header_t) == 16,
               "a collected object starts with 16 header bytes");

static inline uint64_t llg_gc_serial(const llg_gc_header_t* object) {
    return object->state >> LLG_GC_SERIAL_SHIFT;
}

typedef struct llg_value_desc_t llg_value_desc_t;
typedef struct llg_value_member_desc_t llg_value_member_desc_t;
typedef struct llg_dyn_value_array_t llg_dyn_value_array_t;
typedef struct llg_queue_value_array_t llg_queue_value_array_t;
typedef struct llg_assoc_value_t llg_assoc_value_t;
typedef struct llg_nested_assoc_t llg_nested_assoc_t;
typedef struct llg_nested_seq_t llg_nested_seq_t;
typedef struct llg_value_t llg_value_t;
struct llg_queue_source_t;

struct llg_value_member_desc_t {
    const llg_value_desc_t* value;
};

struct llg_value_desc_t {
    uint8_t kind;
    uint64_t type_id;
    uint32_t packed_width;
    int8_t packed_signed;
    uint8_t packed_two_state;
    uint8_t real_short;
    size_t item_count;
    const llg_value_desc_t* element;
    const llg_value_member_desc_t* members;
    size_t member_count;
};

struct llg_value_t {
    const llg_value_desc_t* desc;
    union {
        sv4_t packed;
        double real;
        llg_string_t string;
        void* handle;
        llg_nested_seq_t* container;
        llg_nested_assoc_t* assoc;
        llg_value_t* items;
        llg_dyn_value_array_t* cells;
    } value;
};

/* Descriptor contract (SIM-003). A value descriptor is immutable static data
 * describing one recursive value type. Its storage identity decides copying:
 * DEEP values (packed, real, string, aggregate, fixed array, containers) copy
 * into independent owners; IDENTITY handles (event, class/semaphore/mailbox/
 * virtual-interface opaque handles and counted process handles) share the
 * referenced object and are reported by llg_value_trace; BORROWED chandles
 * copy the foreign pointer and are neither traced nor freed by the value
 * runtime. */
enum {
    LLG_VALUE_COPY_DEEP = 0,
    LLG_VALUE_COPY_IDENTITY = 1,
    LLG_VALUE_COPY_BORROWED = 2,
};

/* Identity-handle lifecycle hooks (SIM-006), installed by the scheduler at
 * runtime initialization. `event_new` returns a fresh
 * synchronization object owned by the scheduler until model close: SV Table
 * 6-7 makes a newly created event element (new[], default construction)
 * refer to a new event, while a missing or invalid element reads null
 * (Table 7-1). With no hooks installed new event elements are null and
 * process references are not counted. */
typedef struct llg_value_handle_hooks_t {
    void* (*event_new)(void);
    /* Reference counting for LLG_VALUE_PROCESS handles; every value holding
     * a non-null process handle owns one reference. */
    void (*retain)(void* handle);
    void (*release)(void* handle);
    /* Publish one change marker (llg_dependency_changed). */
    void (*publish)(sv4_t* marker);
    /* Store and publish a real variable (llg_ba_d). */
    void (*store_real)(double* target, double value);
    /* Generated code writes record and fixed-array leaves in place through
     * the scheduler, which can key a change record or clocking history by
     * the leaf's address until the turn's check. Called with the address of
     * each packed and real item just before its items array is freed
     * (llg_value_leaf_forget). */
    void (*forget)(void* leaf);
} llg_value_handle_hooks_t;
void llg_value_set_handle_hooks(const llg_value_handle_hooks_t* hooks);

/* Maximum descriptor nesting accepted by validation; deeper (or cyclic)
 * descriptors are rejected rather than recursed into. */
#define LLG_VALUE_DESC_MAX_DEPTH 64

/* Return the LLG_VALUE_COPY_* policy of `desc`, or -1 for an invalid kind. */
int32_t llg_value_desc_copy_policy(const llg_value_desc_t* desc);
/* Structural validation: known kinds, nonzero nominal aggregate identities,
 * member/item counts that agree and fit host allocation, packed widths below
 * LLG_SUPPORTED_WIDTH_LIMIT, and no cycle or nesting beyond
 * LLG_VALUE_DESC_MAX_DEPTH. Returns 1 when valid; has no side effects. */
int32_t llg_value_desc_valid(const llg_value_desc_t* desc);
/* Fatal diagnostic naming `label` when `desc` is invalid. Generated models
 * check each emitted root descriptor once at startup. */
void llg_value_desc_check(const llg_value_desc_t* desc, const char* label);

/* Visit every non-null identity-handle slot reachable from `value`
 * (aggregate members, fixed-array items and nested dynamic-array elements).
 * Borrowed chandles and value payloads are not visited. The slot pointer is
 * borrowed for the callback, which must not mutate the traversed value. */
typedef void (*llg_value_visit_fn)(void* const* slot,
                                   const llg_value_desc_t* desc,
                                   void* context);
void llg_value_trace(const llg_value_t* value, llg_value_visit_fn visit,
                     void* context);

/* Descriptor-backed native aggregate storage. `init` default-constructs an empty
 * value (packed leaves at their state-domain default, empty strings, null handles).
 * `destroy` releases a value and leaves it empty, with the `void*` signature of
 * value-scope destructors. `copy` replaces `dst` with a converted deep copy of
 * `src`, which may alias it; `try_copy` returns 0 on item allocation failure and
 * leaves `dst` unchanged, while `copy` makes that fatal. Leaf payload allocators
 * keep their own fatal OOM policy. */
void llg_native_value_init(llg_value_t* value, const llg_value_desc_t* desc);
void llg_native_value_destroy(void* value);
int32_t llg_native_value_try_copy(llg_value_t* dst, const llg_value_t* src);
void llg_native_value_copy(llg_value_t* dst, const llg_value_t* src);
/* Construct `dst` (empty or uninitialized) as a deep copy of `src` with
 * src's descriptor, in one allocation pass; allocation failure is fatal. */
void llg_native_value_clone(llg_value_t* dst, const llg_value_t* src);

/* SystemVerilog equality of recursive values (SV 7.2.2, 7.6, 11.4.5).
 * Packed leaves use `==` (a known mismatch dominates, otherwise X/Z is
 * unknown) or, with `case_equality`, compare X/Z literally; reals compare
 * numerically, strings by contents and handles by identity. Arrays and
 * containers of different sizes are unequal. Operands are borrowed. */
enum {
    LLG_VALUE_UNEQUAL = 0,
    LLG_VALUE_EQUAL = 1,
    LLG_VALUE_EQUALITY_UNKNOWN = 2,
};
int32_t llg_value_equality(const llg_value_t* a, const llg_value_t* b,
                       int32_t case_equality);

/* Explicit native roots: every live descriptor-backed value owned by model storage,
 * an activation scope or a call temporary is one registered root, so a collector can
 * enumerate reachable identity handles without scanning C stacks. `value` is the
 * first member. init links the root; destroy releases and unlinks it (value-scope
 * objects use it as their destructor, so lexical exit, cancellation and model close
 * all unregister), and destroying an unlinked root is a no-op. The registry is per
 * process and single-threaded, like the scheduler. */
typedef struct llg_native_root_t {
    llg_value_t value;
    struct llg_native_root_t* prev;
    struct llg_native_root_t* next;
} llg_native_root_t;

void llg_native_root_init(llg_native_root_t* root, const llg_value_desc_t* desc);
void llg_native_root_destroy(void* root);
/* Number of live roots; zero after a model closes without native leaks. */
size_t llg_native_roots_count(void);
/* Trace the identity handles of every live root (see llg_value_trace). */
void llg_native_roots_trace(llg_value_visit_fn visit, void* context);

struct llg_native_ref;

typedef struct llg_value_cells llg_value_cells_t;

/* A dynamic array, or a fixed array of values (SIM-011). A fixed array above
 * LLG_VALUE_DENSE_CELLS elements keeps its elements in lazy `cells` and has
 * no `data` (container/value_cells.c); every other array is dense. */
struct llg_dyn_value_array_t {
    llg_value_t* data;
    size_t size;
    const llg_value_desc_t* element;
    sv4_t* contents_dependency;
    sv4_t* shape_dependency;
    llg_container_notify_fn notify;
    /* Live element references (llg_native_ref), NULL for almost every array. */
    struct llg_native_ref* references;
    llg_value_cells_t* cells;
};

/* The cell at `position` (below the size) of an array with lazy cells:
 * `cell` creates it for a write, `cell_read` gives the array's read-only
 * default for a position never written. */
llg_value_t* llg_dyn_value_cell(const llg_dyn_value_array_t* array, uint64_t position);
llg_value_t* llg_dyn_value_cell_read(const llg_dyn_value_array_t* array, uint64_t position);

/* Element access at a position known not to be negative, X or Z: inline, so
 * a constant select costs one bound check. Without an element, a read gives
 * the default and a write changes nothing. `element_at` is the element a
 * write stores into; `read_at` may be the read-only default instead. */
static inline llg_value_t* llg_dyn_value_element_at(const llg_dyn_value_array_t* array,
                                                    uint64_t position) {
    if (position >= array->size) return NULL;
    return array->data ? &array->data[position] : llg_dyn_value_cell(array, position);
}
static inline llg_value_t* llg_dyn_value_read_at(const llg_dyn_value_array_t* array,
                                                 uint64_t position) {
    if (position >= array->size) return NULL;
    return array->data ? &array->data[position] : llg_dyn_value_cell_read(array, position);
}
/* Element `position` (below the count) of a LLG_VALUE_FIXED_CELLS value:
 * `cells_at` is the element a write stores into, `cells_read` may be the
 * read-only default of a position never written. */
static inline llg_value_t* llg_value_cells_at(llg_value_t* value, uint64_t position) {
    return llg_dyn_value_element_at(value->value.cells, position);
}
static inline llg_value_t* llg_value_cells_read(const llg_value_t* value, uint64_t position) {
    return llg_dyn_value_read_at(value->value.cells, position);
}
/* Item `index` of an aggregate or fixed-array value: `item_at` is the item a
 * write stores into, `item_read` may be the default of an element never
 * stored. */
static inline llg_value_t* llg_value_item_at(llg_value_t* value, size_t index) {
    return value->desc->kind == LLG_VALUE_FIXED_CELLS ? llg_value_cells_at(value, index)
                                                      : &value->value.items[index];
}
static inline const llg_value_t* llg_value_item_read(const llg_value_t* value, size_t index) {
    return value->desc->kind == LLG_VALUE_FIXED_CELLS ? llg_value_cells_read(value, index)
                                                      : &value->value.items[index];
}
/* A fixed array of `count` elements, each holding its initial value; `array`
 * is empty (just initialized). */
void llg_dyn_value_fixed(llg_dyn_value_array_t* array, uint64_t count);
/* Every element in one contiguous run for a reader that takes a pointer and
 * a count: the dense storage, or shallow copies that borrow the cells and the
 * default. free() `*scratch` once read, before the array changes. */
const llg_value_t* llg_dyn_value_borrow_all(const llg_dyn_value_array_t* array,
                                            llg_value_t** scratch);
/* Every element as one dense run of owners for a writer that may store into
 * any of them; llg_dyn_value_put_all ends the write (a no-op for dense
 * storage, which `take_all` returns itself). Notifies nothing. */
llg_value_t* llg_dyn_value_take_all(llg_dyn_value_array_t* array);
void llg_dyn_value_put_all(llg_dyn_value_array_t* array, llg_value_t* data);
/* Visit every stored element (a lazy array's cells, not its default). */
typedef void (*llg_dyn_value_visit_fn)(void* context, const llg_value_t* value);
void llg_dyn_value_visit(const llg_dyn_value_array_t* array, llg_dyn_value_visit_fn visit,
                         void* context);

void llg_dyn_value_init(llg_dyn_value_array_t* array,
                        const llg_value_desc_t* element);
void llg_dyn_value_destroy(llg_dyn_value_array_t* array);
void llg_dyn_value_delete(llg_dyn_value_array_t* array);
void llg_dyn_value_copy(llg_dyn_value_array_t* dst,
                        const llg_dyn_value_array_t* src);
void llg_dyn_value_new(llg_dyn_value_array_t* dst, sv4_t size,
                       const llg_dyn_value_array_t* initializer);
/* Copy `count` elements of `src` starting at storage position `src_start`
 * into `dst` at `dst_start` (a fixed-array slice read or write, SV 7.4.6):
 * source positions outside `src` read the element default, destination
 * positions outside `dst` and an X/Z `dst_start` write nothing. Every source
 * element is copied before the first write, so `dst` may be `src`. Packed
 * positions are borrowed; changed elements notify contents readers. */
void llg_dyn_value_copy_range(llg_dyn_value_array_t* dst, sv4_t dst_start,
                              const llg_dyn_value_array_t* src,
                              sv4_t src_start, uint64_t count);
/* Ambiguous-condition merge of two arrays (SV 11.4.11): elements merge leaf
 * by leaf, recursing through record members, fixed-array items and nested
 * containers; each leaf that is known equal in both keeps that value, every
 * other leaf takes its type's default-uninitialized value. Arrays of
 * different sizes merge to the larger size; a position only one array has
 * merges with the element default, so its leaves take their defaults and a
 * nested container keeps its size. `a` and `b` are borrowed and may alias
 * `dst`. */
void llg_dyn_value_merge(llg_dyn_value_array_t* dst,
                         const llg_dyn_value_array_t* a,
                         const llg_dyn_value_array_t* b);
void llg_dyn_value_assign_reals(llg_dyn_value_array_t* dst,
                                const double* values, size_t count);
void llg_dyn_value_assign_strings(llg_dyn_value_array_t* dst,
                                  llg_string_t* values, size_t count);
void llg_dyn_value_assign_chandles(llg_dyn_value_array_t* dst,
                                   void* const* values, size_t count);
size_t llg_dyn_value_size(const llg_dyn_value_array_t* array);
double llg_dyn_value_get_real(const llg_dyn_value_array_t* array, sv4_t index);
llg_string_t llg_dyn_value_get_string(const llg_dyn_value_array_t* array,
                                      sv4_t index);
void* llg_dyn_value_get_chandle(const llg_dyn_value_array_t* array,
                                sv4_t index);
static inline void* llg_dyn_value_chandle_at(const llg_dyn_value_array_t* array,
                                             uint64_t position) {
    const llg_value_t* value = llg_dyn_value_read_at(array, position);
    return value ? value->value.handle : NULL;
}
int32_t llg_dyn_value_store_chandle_at(llg_dyn_value_array_t* array, llg_value_t* target,
                                   void* value);
static inline int32_t llg_dyn_value_set_chandle_at(llg_dyn_value_array_t* array, uint64_t position,
                                               void* value) {
    const llg_value_t* current = llg_dyn_value_read_at(array, position);
    if (!current) return 0;
    if (current->value.handle == value) return 1;
    return llg_dyn_value_store_chandle_at(array, llg_dyn_value_element_at(array, position), value);
}
/* Store the string owner `*value`, leaving it empty. */
int32_t llg_dyn_value_move_string_at(llg_dyn_value_array_t* array, uint64_t position,
                                 llg_string_t* value);
sv4_t llg_dyn_value_get_nested(const llg_dyn_value_array_t* array,
                               const sv4_t* indices, size_t count);
double llg_dyn_value_get_nested_real(const llg_dyn_value_array_t* array,
                                     const sv4_t* indices, size_t count);
llg_string_t llg_dyn_value_get_nested_string(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count);
void* llg_dyn_value_get_nested_chandle(
    const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count);
int32_t llg_dyn_value_set_real(llg_dyn_value_array_t* array, sv4_t index,
                           double value);
int32_t llg_dyn_value_set_string(llg_dyn_value_array_t* array, sv4_t index,
                             llg_string_t value);
int32_t llg_dyn_value_set_chandle(llg_dyn_value_array_t* array, sv4_t index,
                              void* value);
int32_t llg_dyn_value_set_nested(llg_dyn_value_array_t* array,
                             const sv4_t* indices, size_t count, sv4_t value);
int32_t llg_dyn_value_set_nested_real(llg_dyn_value_array_t* array,
                                  const sv4_t* indices, size_t count,
                                  double value);
int32_t llg_dyn_value_set_nested_string(llg_dyn_value_array_t* array,
                                    const sv4_t* indices, size_t count,
                                    llg_string_t value);
int32_t llg_dyn_value_set_nested_chandle(llg_dyn_value_array_t* array,
                                     const sv4_t* indices, size_t count,
                                     void* value);
int32_t llg_dyn_value_set_nested_container(
    llg_dyn_value_array_t* array, const sv4_t* indices, size_t count,
    const llg_dyn_value_array_t* source);

enum {
    LLG_CONTAINER_CHANGED_CONTENTS = 1,
    LLG_CONTAINER_CHANGED_SHAPE = 2,
};

/* Runtime selectors used by streaming concatenations.  NONE streams the
 * whole container; INDEX, RANGE, and INDEXED_PLUS/MINUS use the first and
 * second packed arguments as their source-language bounds. */
enum {
    LLG_STREAM_SELECTOR_NONE = 0,
    LLG_STREAM_SELECTOR_INDEX = 1,
    LLG_STREAM_SELECTOR_RANGE = 2,
    LLG_STREAM_SELECTOR_INDEXED_PLUS = 3,
    LLG_STREAM_SELECTOR_INDEXED_MINUS = 4,
};

uint32_t llg_stream_selector_width(int32_t selector_kind, sv4_t first,
                                   sv4_t second, uint32_t element_width);

/* Fixed-unpacked-array streaming targets resolve their runtime `with`
 * selector in the generated translation unit, which cannot see the static
 * selector helpers above. `llg_fixed_stream_bounds` returns the requested
 * logical index range and element count; `llg_fixed_stream_index_at` maps a
 * stream offset to the logical index at that offset. Preflight source size
 * before publishing staged writes. A false `target_in_bounds` result requires
 * an error AND writes to the in-range elements, not a silent clipped success.
 * Operands are borrowed; these helpers neither allocate nor publish writes. */
void llg_fixed_stream_bounds(int32_t selector_kind, sv4_t first, sv4_t second,
                             int64_t declaration_left, int64_t declaration_right,
                             int64_t* left, int64_t* right, size_t* count);
uint32_t llg_fixed_stream_width(int32_t selector_kind, sv4_t first, sv4_t second,
                                uint32_t element_width);
void llg_stream_require_bits(int64_t available, uint32_t required);
int32_t llg_fixed_stream_target_in_bounds(int64_t declaration_left,
                                      int64_t declaration_right,
                                      int64_t left, int64_t right, size_t count);
int64_t llg_fixed_stream_index_at(int64_t left, int64_t right, size_t offset);
/* Pack the selected fixed-array elements into one value in stream order. The
 * declared bounds map a logical index to storage order; out-of-range elements
 * contribute `fallback`, the element's default-uninitialized value, and the
 * selector bounds are independent of the array size. */
sv4_t llg_fixed_stream_source(const sv4_t* values, int64_t declaration_left,
                              int64_t declaration_right, uint32_t element_width,
                              sv4_t fallback, int32_t selector_kind,
                              sv4_t first, sv4_t second);
/* Fixed-array `with` helpers for arrays without model storage, held as their whole
 * declaration-order image (left element in the MSBs). `storage_offset` returns -1
 * outside the bounds; `image_stream_source` packs the selection like
 * `llg_fixed_stream_source`; `image_stream_scatter` writes the leading selected
 * elements of `segment` into the in-bounds positions of `image`;
 * `image_element_lsb` locates one in-bounds element. Packed operands are borrowed;
 * only `image` is modified. */
/* Consume `bits` from the left of an unpack source, then reorder them by the
 * stream operator. A wider source keeps its leftmost bits (SV 11.4.14.3);
 * a narrower one is a fatal error. Borrows `value`. */
sv4_t llg_stream_unpack_source(sv4_t value, uint64_t bits, uint32_t slice,
                               int32_t right_to_left);
int64_t llg_fixed_stream_storage_offset(int64_t declaration_left,
                                        int64_t declaration_right,
                                        int64_t logical);
sv4_t llg_fixed_image_stream_source(sv4_t image, int64_t declaration_left,
                                    int64_t declaration_right,
                                    uint32_t element_width, sv4_t fallback,
                                    int32_t selector_kind, sv4_t first,
                                    sv4_t second);
void llg_fixed_image_stream_scatter(sv4_t* image, sv4_t segment,
                                    int64_t declaration_left,
                                    int64_t declaration_right,
                                    uint32_t element_width, int64_t left,
                                    int64_t right, size_t count);
int64_t llg_fixed_image_element_lsb(int64_t declaration_left,
                                    int64_t declaration_right, int64_t logical,
                                    uint32_t element_width);
/* Clear X/Z in the element-relative two-state runs (`run_count` pairs of
 * lsb, width) of every element of a selected stream segment, in place. */
void llg_stream_segment_two_state(sv4_t* segment, uint32_t element_width,
                                  const uint32_t* runs, size_t run_count);
/* Assign a runtime-sized streaming concatenation to a fixed-size bit-stream
 * target: the stream is left-aligned and zero-filled on the right, and a
 * stream larger than the target is an error (IEEE 1800-2009 11.4.14). The
 * source is borrowed; the returned value is owned by the caller. */
sv4_t llg_stream_to_fixed(sv4_t value, uint32_t width, int32_t is_signed);
/* Bit-stream cast of a dynamically sized source to a fixed-size type: the
 * sizes must match (IEEE 1800-2009 6.24.3). Borrows `value`. */
sv4_t llg_stream_cast_fixed(sv4_t value, uint32_t width, int32_t is_signed);

enum {
    LLG_CONTAINER_METHOD_FIND = 0,
    LLG_CONTAINER_METHOD_FIND_INDEX = 1,
    LLG_CONTAINER_METHOD_FIND_FIRST = 2,
    LLG_CONTAINER_METHOD_FIND_FIRST_INDEX = 3,
    LLG_CONTAINER_METHOD_FIND_LAST = 4,
    LLG_CONTAINER_METHOD_FIND_LAST_INDEX = 5,
    LLG_CONTAINER_METHOD_MIN = 6,
    LLG_CONTAINER_METHOD_MAX = 7,
    LLG_CONTAINER_METHOD_UNIQUE = 8,
    LLG_CONTAINER_METHOD_UNIQUE_INDEX = 9,
    LLG_CONTAINER_METHOD_SORT = 10,
    LLG_CONTAINER_METHOD_RSORT = 11,
    LLG_CONTAINER_METHOD_REVERSE = 12,
    LLG_CONTAINER_METHOD_SHUFFLE = 13,
};

typedef struct llg_dyn_array_t {
    sv4_t* data;
    size_t size;
    uint32_t element_width;
    int8_t element_signed;
    uint8_t element_two_state;
    sv4_t* contents_dependency;
    sv4_t* shape_dependency;
    llg_container_notify_fn notify;
    // Borrowed list of retained `ref` element cells; holders own the cells.
    struct llg_element_cell* references;
    // A fixed array above LLG_VALUE_DENSE_CELLS elements (llg_dyn_fixed)
    // keeps its elements here, stored on use, and has no `data`
    // (container/value_cells.c).
    llg_dyn_value_array_t* cells;
} llg_dyn_array_t;

int32_t llg_dyn_value_set_nested_container_from_packed(
    llg_dyn_value_array_t* array, const sv4_t* indices, size_t count,
    const llg_dyn_array_t* source);

/* Queue storage for recursive/non-packed elements.  Packed queues use the
 * inline llg_queue_t representation below. */
struct llg_queue_value_array_t {
    // The elements are data[0..size), in a block of `capacity` slots that
    // begins `head` slots before them: popping the front element moves
    // `data` on (container/queue_values.c, llg_queue_value_reserve).
    llg_value_t* data;
    size_t size;
    size_t capacity;
    size_t head;
    size_t limit;
    const llg_value_desc_t* element;
    sv4_t* contents_dependency;
    sv4_t* shape_dependency;
    llg_container_notify_fn notify;
    uint64_t mutation_epoch;
    struct llg_native_ref* references;
};

void llg_queue_value_init(llg_queue_value_array_t* queue,
                          const llg_value_desc_t* element,
                          uint64_t maximum_elements);
void llg_queue_value_destroy(llg_queue_value_array_t* queue);
void llg_queue_value_delete(llg_queue_value_array_t* queue);
void llg_queue_value_copy(llg_queue_value_array_t* dst,
                          const llg_queue_value_array_t* src);
void llg_queue_value_merge(llg_queue_value_array_t* dst,
                           const llg_queue_value_array_t* a,
                           const llg_queue_value_array_t* b);
void llg_queue_value_assign_reals(llg_queue_value_array_t* dst,
                                  const double* values, size_t count);
void llg_queue_value_assign_strings(llg_queue_value_array_t* dst,
                                    llg_string_t* values, size_t count);
void llg_queue_value_assign_chandles(llg_queue_value_array_t* dst,
                                     void* const* values, size_t count);
void llg_queue_value_assign_sources(llg_queue_value_array_t* dst,
                                    const struct llg_queue_source_t* sources,
                                    size_t source_count);
size_t llg_queue_value_size(const llg_queue_value_array_t* queue);
sv4_t llg_queue_value_get(const llg_queue_value_array_t* queue, sv4_t index);
double llg_queue_value_get_real(const llg_queue_value_array_t* queue,
                                sv4_t index);
llg_string_t llg_queue_value_get_string(const llg_queue_value_array_t* queue,
                                        sv4_t index);
void* llg_queue_value_get_chandle(const llg_queue_value_array_t* queue,
                                  sv4_t index);
sv4_t llg_queue_value_get_nested(const llg_queue_value_array_t* queue,
                                 const sv4_t* indices, size_t count);
double llg_queue_value_get_nested_real(const llg_queue_value_array_t* queue,
                                       const sv4_t* indices, size_t count);
llg_string_t llg_queue_value_get_nested_string(
    const llg_queue_value_array_t* queue, const sv4_t* indices, size_t count);
void* llg_queue_value_get_nested_chandle(
    const llg_queue_value_array_t* queue, const sv4_t* indices, size_t count);
int32_t llg_queue_value_set(llg_queue_value_array_t* queue, sv4_t index,
                        sv4_t value);
int32_t llg_queue_value_set_real(llg_queue_value_array_t* queue, sv4_t index,
                             double value);
int32_t llg_queue_value_set_string(llg_queue_value_array_t* queue, sv4_t index,
                               llg_string_t value);
int32_t llg_queue_value_set_chandle(llg_queue_value_array_t* queue, sv4_t index,
                                void* value);
int32_t llg_queue_value_set_nested(llg_queue_value_array_t* queue,
                               const sv4_t* indices, size_t count, sv4_t value);
int32_t llg_queue_value_set_nested_real(llg_queue_value_array_t* queue,
                                    const sv4_t* indices, size_t count,
                                    double value);
int32_t llg_queue_value_set_nested_string(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    llg_string_t value);
int32_t llg_queue_value_set_nested_chandle(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    void* value);
int32_t llg_queue_value_set_nested_container(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    const llg_dyn_value_array_t* source);
int32_t llg_queue_value_set_nested_container_from_packed(
    llg_queue_value_array_t* queue, const sv4_t* indices, size_t count,
    const llg_dyn_array_t* source);
void llg_queue_value_push_front(llg_queue_value_array_t* queue, sv4_t value);
void llg_queue_value_push_back(llg_queue_value_array_t* queue, sv4_t value);
void llg_queue_value_push_front_real(llg_queue_value_array_t* queue,
                                     double value);
void llg_queue_value_push_back_real(llg_queue_value_array_t* queue,
                                    double value);
void llg_queue_value_push_front_string(llg_queue_value_array_t* queue,
                                       llg_string_t value);
void llg_queue_value_push_back_string(llg_queue_value_array_t* queue,
                                      llg_string_t value);
void llg_queue_value_push_front_chandle(llg_queue_value_array_t* queue,
                                        void* value);
void llg_queue_value_push_back_chandle(llg_queue_value_array_t* queue,
                                       void* value);
void llg_queue_value_push_front_container(
    llg_queue_value_array_t* queue, const llg_dyn_value_array_t* source);
void llg_queue_value_push_back_container(
    llg_queue_value_array_t* queue, const llg_dyn_value_array_t* source);
void llg_queue_value_push_front_container_from_packed(
    llg_queue_value_array_t* queue, const llg_dyn_array_t* source);
void llg_queue_value_push_back_container_from_packed(
    llg_queue_value_array_t* queue, const llg_dyn_array_t* source);
int32_t llg_queue_value_insert(llg_queue_value_array_t* queue, sv4_t index,
                           sv4_t value);
int32_t llg_queue_value_insert_real(llg_queue_value_array_t* queue, sv4_t index,
                                double value);
int32_t llg_queue_value_insert_string(llg_queue_value_array_t* queue, sv4_t index,
                                  llg_string_t value);
int32_t llg_queue_value_insert_chandle(llg_queue_value_array_t* queue,
                                   sv4_t index, void* value);
int32_t llg_queue_value_insert_container(llg_queue_value_array_t* queue,
                                     sv4_t index,
                                     const llg_dyn_value_array_t* source);
int32_t llg_queue_value_insert_container_from_packed(
    llg_queue_value_array_t* queue, sv4_t index, const llg_dyn_array_t* source);
int32_t llg_queue_value_delete_index(llg_queue_value_array_t* queue, sv4_t index);
/* Whole-container `==`/`!=`/`===`/`!==` (`negate` selects the inequality
 * forms); the one-bit unsigned result is a fresh owner, X when the equality
 * is unknown. Operands are borrowed. */
sv4_t llg_dyn_value_equal(const llg_dyn_value_array_t* a,
                          const llg_dyn_value_array_t* b, int32_t case_equality,
                          int32_t negate);
sv4_t llg_queue_value_equal(const llg_queue_value_array_t* a,
                            const llg_queue_value_array_t* b,
                            int32_t case_equality, int32_t negate);
sv4_t llg_dyn_equal(const llg_dyn_array_t* a, const llg_dyn_array_t* b,
                    int32_t case_equality, int32_t negate);
sv4_t llg_queue_equal(const llg_queue_t* a, const llg_queue_t* b,
                      int32_t case_equality, int32_t negate);
/* Whole elements and in-place members of descriptor-backed containers
 * (SIM-006). Locators return the element at `indices` (`count` >= 1, nested
 * through container elements) or NULL for an invalid index or missing key;
 * `create` inserts a missing associative entry with its initial value, as a
 * write does (SV 7.8). The pointer is borrowed until the next mutation of
 * that container; after storing through it, call the matching `touch`.
 * `llg_value_element_desc` gives the descriptor `count` levels deep. */
const llg_value_desc_t* llg_value_element_desc(const llg_value_desc_t* element,
                                               size_t count);
llg_value_t* llg_dyn_value_element(llg_dyn_value_array_t* array,
                                   const sv4_t* indices, size_t count);
/* As llg_dyn_value_element, for a caller that may store into the element:
 * a lazy cell is created; nested levels are read as there. */
llg_value_t* llg_dyn_value_element_cell(llg_dyn_value_array_t* array,
                                        const sv4_t* indices, size_t count);
llg_value_t* llg_queue_value_element(llg_queue_value_array_t* queue,
                                     const sv4_t* indices, size_t count);
/* The locators above for a write: a queue at any level (the array's own,
 * for a queue) takes a position at its size as an append of an element with
 * its initial value (SV 7.10.1), so the write creates the levels it passes
 * through; `create` of an associative locator does the same below the key. */
llg_value_t* llg_dyn_value_element_write(llg_dyn_value_array_t* array,
                                         const sv4_t* indices, size_t count);
llg_value_t* llg_queue_value_element_write(llg_queue_value_array_t* queue,
                                           const sv4_t* indices, size_t count);
/* A cell of an unpacked-array element (`da[k][j]`, `q[k][j]`) whose element
 * the locator above did not find (decision S07-D19). A queue write at the
 * queue's size appends an element holding its initial value and returns it
 * (SV 7.10.1). Otherwise, under index checks, the run stops (the
 * industry-standard behaviour); with the checks off the text applies
 * (SV 7.4.6): NULL, after the queue's invalid-write warning for a queue
 * write. */
llg_value_t* llg_dyn_value_cell_miss(const llg_dyn_value_array_t* array,
                                     sv4_t index, int32_t write);
llg_value_t* llg_queue_value_cell_miss(llg_queue_value_array_t* queue,
                                       sv4_t index, int32_t write);
/* A whole unpacked-array element write (`q[k] = '{...}`) that
 * `llg_queue_value_set_element` refused: the same rules as a cell write,
 * except that a refused write at the queue's size (a full bounded queue)
 * was already reported. */
void llg_queue_value_store_miss(const llg_queue_value_array_t* queue,
                                sv4_t index);
llg_value_t* llg_assoc_value_element_integral(llg_assoc_value_t* array,
                                              const sv4_t* indices,
                                              size_t count, int32_t create);
llg_value_t* llg_assoc_value_element_string(llg_assoc_value_t* array,
                                            const void* key, size_t length,
                                            int32_t create);
/* The element a read selects, never NULL for a key: a key with no entry
 * reads the array's default value (its `default:` value, or else the element
 * type's default) with the warning of a read of a nonexistent entry
 * (SV 7.8.6, 7.9.11). Read only: the default is no entry. The integral form
 * follows `count` - 1 further indices into nested queues and arrays and is
 * NULL past the end of one. */
llg_value_t* llg_assoc_value_read_integral(llg_assoc_value_t* array,
                                           const sv4_t* indices, size_t count);
llg_value_t* llg_assoc_value_read_string(llg_assoc_value_t* array,
                                         const void* key, size_t length);
/* Make the nested element at `indices` (`count` >= 2) exist before a checked
 * `$cast` source runs (decision S11-D5): a missing associative entry is
 * created, and at each level a position one past the end appends an element
 * holding its initial value. The caller has already stopped on every
 * position no write can reach, so an append only meets a queue level.
 * Returns 1 when the whole path then exists. */
int32_t llg_dyn_value_extend_nested(llg_dyn_value_array_t* array,
                                const sv4_t* indices, size_t count);
int32_t llg_queue_value_extend_nested(llg_queue_value_array_t* queue,
                                  const sv4_t* indices, size_t count);
int32_t llg_assoc_value_extend_nested_integral(llg_assoc_value_t* array,
                                           const sv4_t* indices, size_t count);
void llg_dyn_value_touch(llg_dyn_value_array_t* array);
void llg_queue_value_touch(llg_queue_value_array_t* queue);
void llg_assoc_value_touch(llg_assoc_value_t* array);

/* Element references of descriptor-backed containers (SV 13.5.2, 7.10.3): the
 * reference's stable copy of the element is addressed, so stores reach the element
 * at once (container/native_references.c). The caller owns one count, released by
 * llg_native_ref_release or llg_native_ref_scope_release. */
void* llg_dyn_value_ref_acquire(llg_dyn_value_array_t* array, sv4_t index,
                                int32_t fixed);
void* llg_queue_value_ref_acquire(llg_queue_value_array_t* queue, sv4_t index);
void* llg_assoc_value_ref_acquire_integral(llg_assoc_value_t* array, sv4_t key);
void* llg_assoc_value_ref_acquire_string(llg_assoc_value_t* array,
                                         const void* key, size_t length);
void llg_native_ref_release(void* reference);
void llg_native_ref_scope_release(void* object);
/* A record element's queue, dynamic-array or associative member lives in a
 * nested slot, not in the standalone container its `ref` formal addresses. A mirror keeps
 * the two equal while the formal lives: changes of
 * `container` (a call-owned companion) assign the slot `item`, whole, and
 * tell the element's container; changes of the element's container recopy the
 * slot. Each direction costs the member's size. The holder's value scope
 * object ends it through llg_native_ref_mirror_scope_release, before the
 * container is destroyed. */
enum {
    LLG_NATIVE_MIRROR_DYN = 0,
    LLG_NATIVE_MIRROR_QUEUE = 1,
    LLG_NATIVE_MIRROR_DYN_VALUE = 2,
    LLG_NATIVE_MIRROR_QUEUE_VALUE = 3,
    LLG_NATIVE_MIRROR_ASSOC = 4,
    LLG_NATIVE_MIRROR_ASSOC_VALUE = 5,
};
void* llg_native_ref_mirror(void* reference, llg_value_t* item, void* container,
                            int32_t kind);
void llg_native_ref_mirror_scope_release(void* object);
/* A statement changed the array nested in `item` in place, through an alias
 * of it (IrContainerStmt::TouchValue): each mirror of that slot copies it
 * again, so the formal reads the change. */
void llg_native_ref_slot_stored(const llg_value_t* item);
llg_string_t* llg_native_ref_string(void* reference);
void** llg_native_ref_handle(void* reference);
/* The stable `double` of a real element or member, for a real `ref` formal.
 * Real stores publish through the runtime, which calls
 * llg_native_ref_real_stored while any such reference lives. */
double* llg_native_ref_real(void* reference);
extern size_t llg_native_real_refs_live;
void llg_native_ref_real_stored(double* cell);
/* The record a reference names, for a native record `ref` formal. */
llg_value_t* llg_native_ref_value(void* reference);
/* Whether the acquire selected an element; an unselected index binds the
 * default of the element type, which no write ever reaches. */
int32_t llg_native_ref_selected(void* reference);
/* A reference to a value that is no container element, for its members. */
void* llg_native_ref_root(llg_value_t* value);
/* Select one item of the record or fixed array `reference` names, taking
 * over the caller's count; a negative position selects nothing. After the
 * last item, llg_native_ref_bind makes the result a reference to that member:
 * stores through it publish its marker and the root container's change, the
 * member's items stay where they are, and an invalid selection reads the
 * default and ignores writes. */
void* llg_native_ref_item(void* reference, int64_t position);
void* llg_native_ref_bind(void* reference);
/* A position from an index value; -1 for an unknown one. */
/* Whether a run-time index selects a declared one; X and Z select none. */
/* The zero-based position of declared `index` in a fixed-array dimension of
 * bounds `left`:`right`, or -1 for an unknown or out-of-range index. */
static inline int64_t llg_native_item_position(sv4_t index, int64_t left, int64_t right) {
    int64_t declared = 0;
    if (!sv4_to_index_i64(index, &declared)) return -1;
    if (left <= right) return declared >= left && declared <= right ? declared - left : -1;
    return declared <= left && declared >= right ? left - declared : -1;
}

/* An item position of a queued nonblocking write; an invalid one writes
 * nothing at commit. */
#define LLG_NATIVE_ITEM_INVALID UINT32_MAX
static inline uint32_t llg_native_item_step(int64_t position) {
    return position < 0 ? LLG_NATIVE_ITEM_INVALID : (uint32_t)position;
}

int32_t llg_native_ref_selects(sv4_t index, int64_t declared);
/* A store through a record `ref` formal, or into a subroutine record that
   roots member references, finished; `value` is the formal or the record.
   Tells a container element's readers, the record holding a member a formal
   binds, the member references inside the record and a watched record's
   marker, and does nothing for other actuals. */
void llg_native_ref_value_stored(llg_value_t* value);
/* A record some wait observes, while a call binds it, or one of its members,
 * to a `ref` formal: a store through the formal reaches
 * llg_native_ref_value_stored with the record's address, and `changed` then
 * runs on the record's contents marker. The watch is a value-scope object of
 * the call, zeroed by the scope, with llg_record_watch_end as its destroy
 * hook; `value` and `marker` must outlive the call. */
typedef struct llg_record_watch {
    const llg_value_t* value;
    sv4_t* marker;
    void (*changed)(sv4_t* marker);
    struct llg_record_watch* prev;
    struct llg_record_watch* next;
    uint8_t linked;
} llg_record_watch_t;
void llg_record_watch_begin(llg_record_watch_t* watch, const llg_value_t* value,
                                sv4_t* marker, void (*changed)(sv4_t* marker));
void llg_record_watch_end(void* watch);
int64_t llg_native_ref_position(sv4_t index);
/* Retained-cell accessors of an `llg_ref_t` naming a packed member. */
sv4_t llg_native_ref_packed_read(const void* reference);
int32_t llg_native_ref_packed_write(void* reference, sv4_t value);
sv4_t* llg_native_ref_dependency(const void* reference);
/* The change marker of one reference: it toggles when this element changes,
 * through the reference or the container, and never for other elements. */
sv4_t* llg_native_ref_marker(void* reference);
/* A waited reference into a class record property, bound right after
 * llg_native_ref_bind: direct stores into the property toggle only `marker`,
 * its object's marker, so waiters on the reference follow `marker` instead
 * of the reference's own. Stores through the reference reach `marker` through
 * the call's llg_record_watch_t. `marker` must outlive the reference. */
void llg_native_ref_observe(void* reference, sv4_t* marker);
/* The marker of a record reference a wait follows. It toggles after any change
 * of a container (see llg_native_refs_publish_watched) and the wait re-reads
 * the record. */
sv4_t* llg_native_ref_watch(void* reference);
/* A reference marker has this width, which no other change marker has: a
 * store through a handle `ref` formal publishes only a marker, and
 * llg_dependency_changed uses the width to run llg_native_ref_stored. */
#define LLG_NATIVE_REF_MARKER_WIDTH 2u
/* Copy the reference's value to its element after a store through it. */
void llg_native_ref_stored(sv4_t* marker);
/* Replace initialized `dst` with a converted copy of `element`, or with the
 * Table 7-1 default when `element` is NULL. */
/* Size of a nested container element returned by a locator; 0 for a missing
 * element or a non-container value. */
size_t llg_value_container_size(const llg_value_t* value);
void llg_value_element_read(llg_value_t* dst, const llg_value_t* element);
/* Queue and dynamic-array members of records (SIM-007) are a nested sequence in
 * the element's slot `item`, or a null slot plus a companion container in a native
 * record. `to` replaces initialized `dst` with a converted copy of the slot's
 * elements (a bounded queue keeps its head and warns); `from` deep-copies `src`
 * into the slot's sequence in place, so an alias of it stays bound. Neither
 * notifies the owner; a member of an element is bound in place
 * (llg_nested_seq_bind). */
void llg_value_item_to_dyn(llg_dyn_array_t* dst, const llg_value_t* item);
void llg_value_item_to_queue(llg_queue_t* dst, const llg_value_t* item);
void llg_value_item_to_dyn_value(llg_dyn_value_array_t* dst,
                                 const llg_value_t* item);
void llg_value_item_to_queue_value(llg_queue_value_array_t* dst,
                                   const llg_value_t* item);
void llg_value_item_from_dyn(llg_value_t* item, const llg_dyn_array_t* src);
void llg_value_item_from_queue(llg_value_t* item, const llg_queue_t* src);
void llg_value_item_from_dyn_value(llg_value_t* item,
                                   const llg_dyn_value_array_t* src);
void llg_value_item_from_queue_value(llg_value_t* item,
                                     const llg_queue_value_array_t* src);
/* Whole-element writes borrow `value` and copy it with conversion; they
 * return 0 without writing for an invalid index (a queue accepts `$+1`). */
/* In-place stores into one leaf of a record element from a source of the
 * leaf's own type; each returns whether the leaf changed, and the writer
 * publishes through llg_dyn_value_touch once. take_string consumes `value`. */
int32_t llg_value_item_set_packed(llg_value_t* item, sv4_t value);
int32_t llg_value_item_set_real(llg_value_t* item, double value);
int32_t llg_value_item_set_string(llg_value_t* item, const llg_string_t* value);
int32_t llg_value_item_take_string(llg_value_t* item, llg_string_t value);
int32_t llg_value_item_set_handle(llg_value_t* item, void* value);
int32_t llg_dyn_value_set_element(llg_dyn_value_array_t* array,
                              const sv4_t* indices, size_t count,
                              const llg_value_t* value);
int32_t llg_queue_value_set_element(llg_queue_value_array_t* queue,
                                const sv4_t* indices, size_t count,
                                const llg_value_t* value);
void llg_queue_value_push_value(llg_queue_value_array_t* queue, int32_t back,
                                const llg_value_t* value);
int32_t llg_queue_value_insert_value(llg_queue_value_array_t* queue, sv4_t index,
                                 const llg_value_t* value);
int32_t llg_assoc_value_set_element_integral(llg_assoc_value_t* array,
                                         const sv4_t* indices, size_t count,
                                         const llg_value_t* value);
int32_t llg_assoc_value_set_element_string(llg_assoc_value_t* array,
                                       const void* key, size_t length,
                                       const llg_value_t* value);
/* Remove an endpoint into initialized `dst` (the default when empty). */
void llg_queue_value_pop_value(llg_queue_value_array_t* queue, int32_t back,
                               llg_value_t* dst);

/* Remove the front (`back` == 0) or back element and return it as an
 * independent result: a real, the moved string (into the empty or
 * expression-owned `dst`) or the handle identity. An empty queue yields the
 * Table 7-1 value (0.0, "", null) and does not notify. */
double llg_queue_value_pop_real(llg_queue_value_array_t* queue, int32_t back);
void llg_queue_value_pop_string_to(llg_string_t* dst,
                                   llg_queue_value_array_t* queue, int32_t back);
void* llg_queue_value_pop_chandle(llg_queue_value_array_t* queue, int32_t back);
/* Process elements transfer their reference into `*dst`, releasing the
 * handle it previously held. */
void llg_queue_value_pop_process_to(void** dst, llg_queue_value_array_t* queue,
                                    int32_t back);

void llg_dyn_init(llg_dyn_array_t* array, uint32_t element_width,
                  int8_t element_signed, int32_t element_two_state);
void llg_dyn_destroy(llg_dyn_array_t* array);
void llg_dyn_delete(llg_dyn_array_t* array);
void llg_dyn_copy(llg_dyn_array_t* dst, const llg_dyn_array_t* src);
/* `llg_dyn_value_copy_range` between packed dynamic arrays: a row or
 * slice of a multidimensional class property of integral cells. */
void llg_dyn_copy_range(llg_dyn_array_t* dst, sv4_t dst_start,
                        const llg_dyn_array_t* src, sv4_t src_start,
                        uint64_t count);
/* Ambiguous-condition merges (SV 11.4.11) of packed dynamic arrays, queues
 * and associative arrays and of recursive queues and associative arrays,
 * with the leaf rule of `llg_dyn_value_merge`. Sequences merge position by
 * position to the larger size; associative arrays merge to the union of
 * their keys, and a key or position only one operand has merges with the
 * element default. `a` and `b` are borrowed and must not alias `dst`. */
void llg_dyn_merge(llg_dyn_array_t* dst, const llg_dyn_array_t* a,
                   const llg_dyn_array_t* b);
void llg_dyn_assign_values(llg_dyn_array_t* dst, const sv4_t* values,
                           size_t count);
/* Write `count` borrowed values at consecutive storage positions from
 * `start` (a row of a multidimensional class property written from a
 * fixed-array value): an X/Z or negative start writes nothing, positions
 * past the end are not written (SV 7.4.6); changed cells notify contents
 * readers once. */
void llg_dyn_set_range(llg_dyn_array_t* dst, sv4_t start, const sv4_t* values,
                       size_t count);
void llg_dyn_new(llg_dyn_array_t* dst, sv4_t size,
                 const llg_dyn_array_t* initializer);
/* A fixed array of `count` elements at their default (a class property or
 * other fixed view of packed elements); `dst` is empty. Above
 * LLG_VALUE_DENSE_CELLS elements they are stored on use. */
void llg_dyn_fixed(llg_dyn_array_t* dst, uint64_t count);
/* The elements as one contiguous run for a reader: the dense storage, or
 * shallow copies borrowing the cells and the default. free() `*scratch` once
 * read, before the array changes. */
const sv4_t* llg_dyn_borrow_all(const llg_dyn_array_t* array, sv4_t** scratch);
/* The elements as one dense run of owners for a writer; llg_dyn_put_all
 * ends the write (a no-op for dense storage, which `take_all` returns
 * itself). Notifies nothing. */
sv4_t* llg_dyn_take_all(llg_dyn_array_t* array);
void llg_dyn_put_all(llg_dyn_array_t* array, sv4_t* data);
sv4_t llg_dyn_stream(const llg_dyn_array_t* array, uint32_t slice,
                     int32_t right_to_left, int32_t selector_kind, sv4_t first,
                     sv4_t second);
void llg_dyn_unstream_assign(llg_dyn_array_t* dst, sv4_t source,
                             uint32_t slice, int32_t right_to_left,
                             int32_t selector_kind, sv4_t first, sv4_t second);
void llg_dyn_resize(llg_dyn_array_t* array, sv4_t size);
size_t llg_dyn_size(const llg_dyn_array_t* array);
sv4_t llg_dyn_get(const llg_dyn_array_t* array, sv4_t index);
int32_t llg_dyn_set(llg_dyn_array_t* array, sv4_t index, sv4_t value);
sv4_t llg_dyn_reduce(const llg_dyn_array_t* array, int32_t operation);
sv4_t llg_dyn_reduce_with(const llg_dyn_array_t* array, int32_t operation,
                          uint32_t result_width, int8_t result_signed,
                          int32_t result_two_state, llg_container_eval_fn eval,
                          void* context);
void llg_dyn_method_assign(llg_queue_t* dst, const llg_dyn_array_t* src,
                           int32_t method, llg_container_eval_fn eval,
                           void* context);
void llg_dyn_method(llg_dyn_array_t* array, int32_t method,
                    llg_container_eval_fn eval, void* context);
/* `shuffle` draws from the stream `source` returns (a generated model passes
 * the calling thread's stream, IEEE 1800-2009 18.14). Without a source it
 * uses a private stream that llg_container_seed reseeds. */
void llg_container_seed(uint64_t seed);
void llg_container_set_rng_source(llg_rng_state_t* (*source)(void));
/* Index checks (simulator.index_checks): with a hook installed, an access the
 * check covers calls it with the operation and what made the access invalid,
 * instead of applying the text's result and warning; the hook stops the run.
 * Covered: queue insert and delete(index) with an index outside the queue or
 * with X or Z bits, and associative-array reads and writes through a key with
 * X or Z bits. NULL (the default) follows the text. */
typedef void (*llg_index_stop_fn)(const char* operation, const char* detail);
void llg_container_set_index_stop(llg_index_stop_fn hook);

/* Fixed-array sort workspace for generated models. The model evaluates each
 * element's key once, in declaration order, into `keys`; llg_fixed_order_sort
 * then stores in order[i] the original position of the element that belongs
 * at position i (stable; unknown keys stay in place, as for container sort).
 * `row` saves one element of `row_cells` cells while the model applies a
 * permutation cycle through its own storage writes. Allocation failure is
 * fatal; destroy releases every owner and accepts a partially used workspace. */
typedef struct llg_fixed_order_t {
    sv4_t* keys;
    size_t* order;
    sv4_t* row;
    size_t count;
    size_t row_cells;
} llg_fixed_order_t;
void llg_fixed_order_init(llg_fixed_order_t* order, uint64_t count,
                          uint64_t row_cells);
int32_t llg_fixed_order_sort(llg_fixed_order_t* order, int32_t descending);
void llg_fixed_order_destroy(void* order);

struct llg_queue_t {
    // The elements are data[0..size), with their identities in
    // element_ids[0..size). Both arrays are blocks of `capacity` slots that
    // begin `head` slots before them: popping the front element moves
    // `data` and `element_ids` on (container/queues.c, llg_queue_reserve).
    sv4_t* data;
    uint64_t* element_ids;
    size_t size;
    size_t capacity;
    size_t head;
    // Maximum element count; SIZE_MAX denotes an unbounded queue.
    size_t limit;
    uint32_t element_width;
    int8_t element_signed;
    uint8_t element_two_state;
    sv4_t* contents_dependency;
    sv4_t* shape_dependency;
    llg_container_notify_fn notify;
    uint64_t next_element_id;
    struct llg_queue_cell* references; // borrowed list; reference holders own the cells
};

typedef struct llg_queue_source_t {
    const llg_queue_t* queue;
    sv4_t left;
    sv4_t right;
    uint8_t left_unbounded;
    uint8_t right_unbounded;
    const llg_queue_value_array_t* value_queue;
    uint8_t value_kind;
} llg_queue_source_t;

void llg_queue_init(llg_queue_t* queue, uint32_t element_width,
                    int8_t element_signed, int32_t element_two_state,
                    uint64_t maximum_elements);
void llg_queue_destroy(llg_queue_t* queue);
void llg_queue_delete(llg_queue_t* queue);
void llg_queue_copy(llg_queue_t* dst, const llg_queue_t* src);
void llg_queue_merge(llg_queue_t* dst, const llg_queue_t* a,
                     const llg_queue_t* b);
void llg_queue_assign_values(llg_queue_t* dst, const sv4_t* values,
                             size_t count);
sv4_t llg_queue_stream(const llg_queue_t* queue, uint32_t slice,
                       int32_t right_to_left, int32_t selector_kind, sv4_t first,
                       sv4_t second);
void llg_queue_unstream_assign(llg_queue_t* dst, sv4_t source,
                               uint32_t slice, int32_t right_to_left,
                               int32_t selector_kind, sv4_t first, sv4_t second);
void llg_queue_assign_sources(llg_queue_t* dst,
                              const llg_queue_source_t* sources,
                              size_t source_count);
size_t llg_queue_size(const llg_queue_t* queue);
sv4_t llg_queue_get(const llg_queue_t* queue, sv4_t index);
int32_t llg_queue_set(llg_queue_t* queue, sv4_t index, sv4_t value);
int32_t llg_queue_insert(llg_queue_t* queue, sv4_t index, sv4_t value);
int32_t llg_queue_delete_index(llg_queue_t* queue, sv4_t index);
void llg_queue_push_front(llg_queue_t* queue, sv4_t value);
void llg_queue_push_back(llg_queue_t* queue, sv4_t value);
/* Output forms publish into caller-owned storage before notifying. Use a
 * registered output when notifications may terminate a coroutine. The returned
 * value convenience forms require notifications to return normally. */
void llg_queue_pop_front_into(llg_queue_t* queue, sv4_t* out);
void llg_queue_pop_back_into(llg_queue_t* queue, sv4_t* out);
sv4_t llg_queue_pop_front(llg_queue_t* queue);
sv4_t llg_queue_pop_back(llg_queue_t* queue);
sv4_t llg_queue_front(const llg_queue_t* queue);
sv4_t llg_queue_back(const llg_queue_t* queue);
sv4_t llg_queue_reduce(const llg_queue_t* queue, int32_t operation);
sv4_t llg_queue_reduce_with(const llg_queue_t* queue, int32_t operation,
                            uint32_t result_width, int8_t result_signed,
                            int32_t result_two_state, llg_container_eval_fn eval,
                            void* context);
void llg_queue_method_assign(llg_queue_t* dst, const llg_queue_t* src,
                             int32_t method, llg_container_eval_fn eval,
                             void* context);
/* Stable order of real keys, ascending or (when `descending`) descending:
 * on return order[i] names the original position whose key belongs at i.
 * `order` holds 2 * count entries (the upper half is merge scratch). NaN keys
 * are unordered and keep their positions; the keys between them sort
 * independently, like unknown packed keys. Returns whether any key moves. */
int32_t llg_real_sort_order(const double* keys, size_t count, int32_t descending,
                        size_t* order);
/* In-place sort/rsort/reverse/shuffle of a resizable container whose
 * elements are real/shortreal values (LLG_CONTAINER_METHOD_*). Values are
 * compared numerically, never as bit patterns. */
void llg_dyn_value_method(llg_dyn_value_array_t* array, int32_t method);
/* `with` evaluator over a real iterator item; `out` receives the packed
 * truth of the clause. `context` is borrowed for the callback. */
typedef void (*llg_container_real_eval_fn)(sv4_t* out, double item,
                                           sv4_t index, void* context);
/* Queue-valued locator methods over `count` real elements (find*, min, max,
 * unique). Value results replace the real queue `dst`; the *_index forms
 * replace the integral queue `dst_indices`. find* select items whose clause
 * is known true; min/max/unique compare values numerically without a clause
 * (NaN is unordered: it is skipped by min/max unless every element is NaN,
 * and every NaN is unique). The source elements are borrowed. */
void llg_real_method_assign_values(llg_queue_value_array_t* dst,
                                   const llg_value_t* data, size_t count,
                                   int32_t method, llg_container_real_eval_fn eval,
                                   void* context);
void llg_real_method_assign_indices(llg_queue_t* dst_indices,
                                    const llg_value_t* data, size_t count,
                                    int32_t method, llg_container_real_eval_fn eval,
                                    void* context);
void llg_queue_value_method(llg_queue_value_array_t* queue, int32_t method);
void llg_queue_method(llg_queue_t* queue, int32_t method,
                      llg_container_eval_fn eval, void* context);
/* Retain an element independently of queue membership. Acquisitions of the
 * same live element share one cell. Release once per acquisition, including
 * cancellation; deleting/replacing/destroying the queue only disconnects it. */
void* llg_queue_ref_acquire(llg_queue_t* queue, uint64_t index);
void llg_queue_ref_release(void* cell);
sv4_t llg_queue_cell_read(const void* cell);
int32_t llg_queue_cell_write(void* cell, sv4_t value);
/* The contents marker a `ref` wait on a retained element follows: the
 * queue's while it lives (writes to a removed element's cell publish it as
 * well), NULL for an invalid actual or after the queue was destroyed. */
sv4_t* llg_queue_cell_dependency(const void* cell);
/* Whether the acquire selected an element. Meaningful right after the
 * acquire: a cell outdated later keeps its identity. An unselected index
 * binds a default cell that no write reaches. */
int32_t llg_queue_cell_selected(const void* cell);
uint64_t llg_queue_ref_identity(const llg_queue_t* queue, uint64_t index);
sv4_t llg_queue_ref_read(const llg_queue_t* queue, uint64_t identity);
int32_t llg_queue_ref_write(llg_queue_t* queue, uint64_t identity, sv4_t value);

/* The key of an associative entry: an integral or class-handle key, or the
 * bytes of a string key. The index type tells which member is live; a zeroed
 * key is empty for both. */
typedef struct {
    union {
        sv4_t integral;
        struct {
            uint8_t* string;
            size_t length;
        };
    };
} llg_assoc_key_t;

/* The entries of an associative array in key order (container/assoc_tree.c):
 * a B+ tree whose leaves hold the entries, each starting with its
 * llg_assoc_key_t, so insert, delete and lookup by key take O(log n) and
 * appending in key order fills whole leaves. An array of at most one leaf
 * keeps it as its root. A leaf grows in steps up to its full size and the
 * halves of a split are sized to their entries, so leaves stay mostly full
 * whatever the key order. Internal nodes count the entries below each child,
 * so the entry at a position (key order) is found in O(log n). An entry
 * pointer stays valid until the next insert or delete. */
typedef struct {
    void* root;
    size_t size;
    uint32_t height;
} llg_assoc_tree_t;

/* A position in key order for llg_assoc_tree_first/last and
 * llg_assoc_iter_next/prev. */
typedef struct {
    void* leaf;
    uint32_t index;
    uint32_t stride;
} llg_assoc_iter_t;

/* The first or last entry (entries of `stride` bytes), or NULL when empty;
 * `iter` then steps from it. */
void* llg_assoc_tree_first(const llg_assoc_tree_t* tree, size_t stride,
                           llg_assoc_iter_t* iter);
void* llg_assoc_tree_last(const llg_assoc_tree_t* tree, size_t stride,
                          llg_assoc_iter_t* iter);
void* llg_assoc_iter_next(llg_assoc_iter_t* iter);
void* llg_assoc_iter_prev(llg_assoc_iter_t* iter);
/* The entry at `index` in key order, or NULL past the end. */
void* llg_assoc_tree_at(const llg_assoc_tree_t* tree, size_t stride,
                        size_t index);

/* Associative storage for recursive/non-packed elements. */
typedef struct {
    llg_assoc_key_t key;
    llg_value_t value;
} llg_assoc_value_entry_t;

struct llg_assoc_value_t {
    llg_assoc_tree_t entries;
    const llg_value_desc_t* element;
    uint8_t key_kind;
    /* See llg_assoc_t.key_class. */
    uint8_t key_class;
    uint32_t key_width;
    int8_t key_signed;
    uint8_t key_two_state;
    llg_value_t default_value;
    uint8_t has_default_value;
    sv4_t* contents_dependency;
    sv4_t* shape_dependency;
    llg_container_notify_fn notify;
    uint64_t mutation_epoch;
    struct llg_native_ref* references;
};

void llg_assoc_value_init_integral(llg_assoc_value_t* array,
                                   const llg_value_desc_t* element,
                                   uint32_t key_width, int8_t key_signed,
                                   int32_t key_two_state);
void llg_assoc_value_init_string(llg_assoc_value_t* array,
                                 const llg_value_desc_t* element);
void llg_assoc_value_init_class(llg_assoc_value_t* array,
                                const llg_value_desc_t* element);
void llg_assoc_value_destroy(llg_assoc_value_t* array);
void llg_assoc_value_delete(llg_assoc_value_t* array);
void llg_assoc_value_copy(llg_assoc_value_t* dst,
                          const llg_assoc_value_t* src);
void llg_assoc_value_merge(llg_assoc_value_t* dst, const llg_assoc_value_t* a,
                           const llg_assoc_value_t* b);
size_t llg_assoc_value_count(const llg_assoc_value_t* array);
sv4_t llg_assoc_value_get_integral(const llg_assoc_value_t* array, sv4_t key);
double llg_assoc_value_get_integral_real(const llg_assoc_value_t* array,
                                         sv4_t key);
llg_string_t llg_assoc_value_get_integral_string(
    const llg_assoc_value_t* array, sv4_t key);
void* llg_assoc_value_get_integral_chandle(
    const llg_assoc_value_t* array, sv4_t key);
sv4_t llg_assoc_value_get_nested_integral(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count);
double llg_assoc_value_get_nested_integral_real(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count);
llg_string_t llg_assoc_value_get_nested_integral_string(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count);
void* llg_assoc_value_get_nested_integral_chandle(
    const llg_assoc_value_t* array, const sv4_t* indices, size_t count);
int32_t llg_assoc_value_set_integral(llg_assoc_value_t* array, sv4_t key,
                                 sv4_t value);
int32_t llg_assoc_value_set_integral_real(llg_assoc_value_t* array, sv4_t key,
                                      double value);
int32_t llg_assoc_value_set_integral_string(llg_assoc_value_t* array, sv4_t key,
                                        llg_string_t value);
int32_t llg_assoc_value_set_integral_chandle(llg_assoc_value_t* array, sv4_t key,
                                         void* value);
int32_t llg_assoc_value_set_nested_integral_container(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    const llg_dyn_value_array_t* source);
int32_t llg_assoc_value_set_nested_integral_container_from_packed(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    const llg_dyn_array_t* source);
int32_t llg_assoc_value_set_nested_integral(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    sv4_t value);
int32_t llg_assoc_value_set_nested_integral_real(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    double value);
int32_t llg_assoc_value_set_nested_integral_string(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    llg_string_t value);
int32_t llg_assoc_value_set_nested_integral_chandle(
    llg_assoc_value_t* array, const sv4_t* indices, size_t count,
    void* value);
int32_t llg_assoc_value_exists_integral(const llg_assoc_value_t* array, sv4_t key);
int32_t llg_assoc_value_delete_integral(llg_assoc_value_t* array, sv4_t key);
/* The default element value, marked set (a pattern's `default:`, SV 7.9.11):
 * the caller builds it in place, as a lexical array's own storage. */
llg_value_t* llg_assoc_value_default_slot(llg_assoc_value_t* array);
void llg_assoc_value_set_default(llg_assoc_value_t* array, sv4_t value);
void llg_assoc_value_set_default_real(llg_assoc_value_t* array, double value);
void llg_assoc_value_set_default_string(llg_assoc_value_t* array,
                                        llg_string_t value);
void llg_assoc_value_set_default_chandle(llg_assoc_value_t* array, void* value);
void llg_assoc_value_reset_default(llg_assoc_value_t* array);
/* Give `dst` the default of `src`, set or not, leaving both arrays' entries. */
void llg_assoc_value_copy_default(llg_assoc_value_t* dst,
                                  const llg_assoc_value_t* src);
int32_t llg_assoc_value_first_integral(const llg_assoc_value_t* array, sv4_t* key);
int32_t llg_assoc_value_last_integral(const llg_assoc_value_t* array, sv4_t* key);
int32_t llg_assoc_value_next_integral(const llg_assoc_value_t* array, sv4_t* key);
int32_t llg_assoc_value_prev_integral(const llg_assoc_value_t* array, sv4_t* key);
llg_string_t llg_assoc_value_get_string(const llg_assoc_value_t* array,
                                        const void* key, size_t key_length);
double llg_assoc_value_get_string_real(const llg_assoc_value_t* array,
                                       const void* key, size_t key_length);
llg_string_t llg_assoc_value_get_string_string(const llg_assoc_value_t* array,
                                               const void* key,
                                               size_t key_length);
void* llg_assoc_value_get_string_chandle(const llg_assoc_value_t* array,
                                         const void* key, size_t key_length);
int32_t llg_assoc_value_set_string(llg_assoc_value_t* array, const void* key,
                               size_t key_length, sv4_t value);
int32_t llg_assoc_value_set_string_real(llg_assoc_value_t* array, const void* key,
                                    size_t key_length, double value);
int32_t llg_assoc_value_set_string_string(llg_assoc_value_t* array,
                                      const void* key, size_t key_length,
                                      llg_string_t value);
int32_t llg_assoc_value_set_string_chandle(llg_assoc_value_t* array,
                                       const void* key, size_t key_length,
                                       void* value);
int32_t llg_assoc_value_exists_string(const llg_assoc_value_t* array,
                                  const void* key, size_t key_length);
int32_t llg_assoc_value_delete_string(llg_assoc_value_t* array, const void* key,
                                  size_t key_length);
int32_t llg_assoc_value_first_string(const llg_assoc_value_t* array,
                                 const uint8_t** key, size_t* key_length);
int32_t llg_assoc_value_last_string(const llg_assoc_value_t* array,
                                const uint8_t** key, size_t* key_length);
int32_t llg_assoc_value_next_string(const llg_assoc_value_t* array,
                                const void* current, size_t current_length,
                                const uint8_t** key, size_t* key_length);
int32_t llg_assoc_value_prev_string(const llg_assoc_value_t* array,
                                const void* current, size_t current_length,
                                const uint8_t** key, size_t* key_length);

enum {
    LLG_ASSOC_INTEGRAL = 0,
    LLG_ASSOC_STRING = 1,
};

typedef struct {
    llg_assoc_key_t key;
    sv4_t value;
} llg_assoc_entry_t;

typedef struct llg_assoc_t {
    llg_assoc_tree_t entries;
    uint32_t element_width;
    int8_t element_signed;
    uint8_t element_two_state;
    uint8_t key_kind;
    // A class index (7.8.3): an integral key of 64 bits holding the object's
    // address, ordered by the object's creation serial so the order does not
    // depend on addresses. The object a key names stays reachable as long as
    // the entry does (llg_gc_trace_assoc and friends); null has serial 0.
    uint8_t key_class;
    // Zero denotes the wildcard integral index type. Wildcard keys are
    // canonicalized to minimal significant width; traversal is rejected because IEEE
    // 1800-2009 7.8.1 forbids it.
    uint32_t key_width;
    int8_t key_signed;
    uint8_t key_two_state;
    // Missing associative entries read this value without allocating an
    // entry.  `has_default_value` distinguishes an explicit assignment
    // pattern default from the element-type default for copy semantics.
    sv4_t default_value;
    uint8_t has_default_value;
    sv4_t* contents_dependency;
    sv4_t* shape_dependency;
    llg_container_notify_fn notify;
    // Borrowed list of retained `ref` element cells; holders own the cells.
    struct llg_element_cell* references;
} llg_assoc_t;

void llg_assoc_init_integral(llg_assoc_t* array, uint32_t element_width,
                             int8_t element_signed, int32_t element_two_state,
                             uint32_t key_width, int8_t key_signed,
                             int32_t key_two_state);
void llg_assoc_init_string(llg_assoc_t* array, uint32_t element_width,
                           int8_t element_signed, int32_t element_two_state);
void llg_assoc_init_class(llg_assoc_t* array, uint32_t element_width,
                          int8_t element_signed, int32_t element_two_state);
void llg_assoc_destroy(llg_assoc_t* array);
void llg_assoc_delete(llg_assoc_t* array);
void llg_assoc_copy(llg_assoc_t* dst, const llg_assoc_t* src);
void llg_assoc_merge(llg_assoc_t* dst, const llg_assoc_t* a,
                     const llg_assoc_t* b);

/* An associative array nested in a value. It keeps the storage a variable of
 * its type has (`llg_assoc_t` for packed elements, else `llg_assoc_value_t`)
 * in one stable allocation, so container operations address it in place. The
 * owning value holds one pin and a lexical alias another: an element deleted
 * while a statement uses it stays valid until the statement ends. A null
 * value is the empty array. */
struct llg_nested_assoc_t {
    uint32_t pins;
    /* Live aliases (llg_nested_assoc_bind_live) that forward its changes to
     * its owner while they hold it; it shares the word of `pins`. */
    uint32_t publishers;
    const llg_value_desc_t* desc;
    union {
        llg_assoc_t packed;
        llg_assoc_value_t values;
    } array;
};

/* As llg_dyn_equal; the arrays hold the same keys with equal elements. */
sv4_t llg_assoc_equal(const llg_assoc_t* a, const llg_assoc_t* b,
                      int32_t case_equality, int32_t negate);
sv4_t llg_assoc_value_equal(const llg_assoc_value_t* a,
                            const llg_assoc_value_t* b, int32_t case_equality,
                            int32_t negate);

llg_nested_assoc_t* llg_nested_assoc_new(const llg_value_desc_t* desc);
llg_nested_assoc_t* llg_nested_assoc_clone(const llg_nested_assoc_t* source);
void llg_nested_assoc_release(llg_nested_assoc_t* nested);
size_t llg_nested_assoc_size(const llg_nested_assoc_t* nested);
/* Whether two arrays hold equal keys and elements and the same `default:`
 * value; null is empty without one. */
int32_t llg_nested_assoc_equal(const llg_nested_assoc_t* a,
                           const llg_nested_assoc_t* b);
/* SystemVerilog equality (LLG_VALUE_EQUAL and friends); null is empty. */
int32_t llg_nested_assoc_equality(const llg_nested_assoc_t* a,
                                  const llg_nested_assoc_t* b,
                                  int32_t case_equality);
void llg_nested_assoc_trace(const llg_nested_assoc_t* nested,
                            llg_value_visit_fn visit, void* context);
/* Pin the array of the initialized element `value`, allocating a null one,
 * and return the storage to bind. `*pin` receives the pin the lexical owner
 * gives back through llg_nested_assoc_unpin (a value-scope destructor taking
 * the address of the pin). */
void* llg_nested_assoc_bind(llg_value_t* value, llg_nested_assoc_t** pin);
void llg_nested_assoc_unpin(void* pin);
/* llg_nested_assoc_bind for an alias whose changes must reach the owner's
 * waiters as they happen (a task `ref` formal that can suspend), as
 * llg_nested_seq_bind_live does for a nested queue or dynamic array. The
 * lexical owner gives the pin back through llg_nested_assoc_unpin_live. */
void* llg_nested_assoc_bind_live(llg_value_t* value, llg_nested_assoc_t** pin,
                                 sv4_t* contents, llg_container_notify_fn notify);
void llg_nested_assoc_unpin_live(void* pin);
/* An associative member of a record value is the array nested in its slot
 * (LLG_VALUE_ASSOC; null is the empty array without a default). As
 * llg_value_item_to_dyn and its siblings, `to` replaces `dst` with a copy of
 * the entries and the `default:` value (SV 7.9.11) and `from` copies `src`
 * into the slot's array in place; neither notifies the slot's owner. */
void llg_value_item_to_assoc(llg_assoc_t* dst, const llg_value_t* item);
void llg_value_item_to_assoc_value(llg_assoc_value_t* dst,
                                   const llg_value_t* item);
void llg_value_item_from_assoc(llg_value_t* item, const llg_assoc_t* src);
void llg_value_item_from_assoc_value(llg_value_t* item,
                                     const llg_assoc_value_t* src);
/* A queue or dynamic array nested in a value (element or record member) keeps its
 * storage in one stable allocation, so container operations address it in place
 * and a bounded queue keeps its bound. The owning value holds one pin and a lexical
 * alias another, so an element deleted or replaced while a statement uses it stays
 * valid until the statement ends. A null value is the empty sequence. Publishing
 * is up to the owner (`llg_*_value_touch`). */
enum {
    LLG_NESTED_SEQ_DYN = 0,
    LLG_NESTED_SEQ_QUEUE = 1,
    LLG_NESTED_SEQ_DYN_VALUES = 2,
    LLG_NESTED_SEQ_QUEUE_VALUES = 3,
};
struct llg_nested_seq_t {
    size_t pins;
    const llg_value_desc_t* desc;
    uint8_t kind;
    /* Live aliases (llg_nested_seq_bind_live) that forward its changes to
     * its owner while they hold it; it sits in the padding after `kind`. */
    uint32_t publishers;
    union {
        llg_dyn_array_t dyn;
        llg_queue_t queue;
        llg_dyn_value_array_t dyn_values;
        llg_queue_value_array_t queue_values;
    } array;
};

llg_nested_seq_t* llg_nested_seq_new(const llg_value_desc_t* desc);
/* A converted deep copy of `source` as a sequence of type `desc`; null for an
 * empty one. A bounded queue keeps its head and warns. */
llg_nested_seq_t* llg_nested_seq_clone(const llg_value_desc_t* desc,
                                       const llg_nested_seq_t* source);
void llg_nested_seq_release(llg_nested_seq_t* seq);
size_t llg_nested_seq_size(const llg_nested_seq_t* seq);
/* Whether two sequences hold identical elements; null is empty. */
int32_t llg_nested_seq_equal(const llg_nested_seq_t* a, const llg_nested_seq_t* b);
/* SystemVerilog equality (LLG_VALUE_EQUAL and friends); null is empty. */
int32_t llg_nested_seq_equality(const llg_nested_seq_t* a,
                            const llg_nested_seq_t* b, int32_t case_equality);
void llg_nested_seq_trace(const llg_nested_seq_t* seq, llg_value_visit_fn visit,
                          void* context);
/* The ambiguous-condition merge of two sequences (`llg_dyn_value_merge`) as
 * a sequence of type `desc`; null when both are empty. */
llg_nested_seq_t* llg_nested_seq_merge(const llg_value_desc_t* desc,
                                       const llg_nested_seq_t* a,
                                       const llg_nested_seq_t* b);
/* Pin the sequence of the initialized slot `value`, allocating a null one,
 * and return the storage to bind. `*pin` receives the pin the lexical owner
 * gives back through llg_nested_seq_unpin (a value-scope destructor taking
 * the address of the pin). */
void* llg_nested_seq_bind(llg_value_t* value, llg_nested_seq_t** pin);
void llg_nested_seq_unpin(void* pin);
/* llg_nested_seq_bind for an alias whose changes must reach the owner's
 * waiters as they happen (a task `ref` formal that can suspend): while any
 * such alias holds the sequence, its changes notify `contents` through
 * `notify`, the owner container's contents dependency and notifier (a change
 * of the nested size is a change of the owner's contents). The lexical owner
 * gives the pin back through llg_nested_seq_unpin_live. */
void* llg_nested_seq_bind_live(llg_value_t* value, llg_nested_seq_t** pin,
                               sv4_t* contents, llg_container_notify_fn notify);
void llg_nested_seq_unpin_live(void* pin);
/* One level of an index path below slot `owner`. `value_at` gives the
 * element of a sequence of values, NULL for an invalid index, a null or
 * packed sequence or another kind of slot. A sequence of packed elements
 * has no element values: `get_packed` reads one (the Table 7-1 default for
 * an invalid index) and `set_packed` stores one, where a queue takes a write
 * at its size as an append (SV 7.10.1); it returns 0 without writing for
 * any other invalid index and adds what the owner must publish to `*change`. */
llg_value_t* llg_nested_seq_value_at(const llg_value_t* owner, sv4_t index);
/* The element a whole write at `index` stores into: as `value_at`, and at
 * the size of a queue a new element holding its initial value (a bounded
 * queue at its bound takes none and warns). */
llg_value_t* llg_nested_seq_write_at(llg_value_t* owner, sv4_t index,
                                     int32_t* change);
int32_t llg_nested_seq_holds_packed(const llg_value_t* owner);
sv4_t llg_nested_seq_get_packed(const llg_value_t* owner, sv4_t index);
int32_t llg_nested_seq_set_packed(llg_value_t* owner, sv4_t index, sv4_t value,
                              int32_t* change);
/* Push or insert a copy of `source`, storage of the queue's element type. */
void llg_queue_value_push_assoc(llg_queue_value_array_t* queue, int32_t back,
                                const void* source);
int32_t llg_queue_value_insert_assoc(llg_queue_value_array_t* queue, sv4_t index,
                                 const void* source);
/* Retained cells for `ref` actuals that select a dynamic-array element or an
 * associative entry (IEEE 1800-2009 13.5.2). A cell follows its element until
 * an operation outdates it: new[], delete() or whole assignment of the dynamic
 * array; delete of the entry, delete() or whole assignment of the associative
 * array; or destruction. An outdated cell keeps the element's last value and
 * stays shared by every reference to it. Acquire returns an owned count. */
void* llg_dyn_ref_acquire(llg_dyn_array_t* array, sv4_t index);
void* llg_assoc_ref_acquire_integral(llg_assoc_t* array, sv4_t key);
void* llg_assoc_ref_acquire_string(llg_assoc_t* array, const void* key,
                                   size_t key_length);
void llg_element_ref_release(void* cell);
sv4_t llg_element_cell_read(const void* cell);
int32_t llg_element_cell_write(void* cell, sv4_t value);
/* As llg_queue_cell_dependency, for dynamic and associative array cells. */
sv4_t* llg_element_cell_dependency(const void* cell);
/* As llg_queue_cell_selected, for dynamic and associative array cells. */
int32_t llg_element_cell_selected(const void* cell);
size_t llg_assoc_count(const llg_assoc_t* array);
sv4_t llg_assoc_value_at(const llg_assoc_t* array, size_t index);
sv4_t llg_assoc_reduce(const llg_assoc_t* array, int32_t operation);
sv4_t llg_assoc_reduce_with(const llg_assoc_t* array, int32_t operation,
                            uint32_t result_width, int8_t result_signed,
                            int32_t result_two_state, llg_container_eval_fn eval,
                            void* context);
void llg_assoc_method_assign(llg_queue_t* dst, const llg_assoc_t* src,
                             int32_t method, llg_container_eval_fn eval,
                             void* context);

sv4_t llg_assoc_get_integral(const llg_assoc_t* array, sv4_t key);
int32_t llg_assoc_set_integral(llg_assoc_t* array, sv4_t key, sv4_t value);
int32_t llg_assoc_exists_integral(const llg_assoc_t* array, sv4_t key);
int32_t llg_assoc_delete_integral(llg_assoc_t* array, sv4_t key);
void llg_assoc_set_default(llg_assoc_t* array, sv4_t value);
void llg_assoc_reset_default(llg_assoc_t* array);
/* Give `dst` the default of `src`, set or not, leaving both arrays' entries. */
void llg_assoc_copy_default(llg_assoc_t* dst, const llg_assoc_t* src);
int32_t llg_assoc_first_integral(const llg_assoc_t* array, sv4_t* key);
int32_t llg_assoc_last_integral(const llg_assoc_t* array, sv4_t* key);
int32_t llg_assoc_next_integral(const llg_assoc_t* array, sv4_t* key);
int32_t llg_assoc_prev_integral(const llg_assoc_t* array, sv4_t* key);

sv4_t llg_assoc_get_string(const llg_assoc_t* array, const void* key,
                           size_t key_length);
int32_t llg_assoc_set_string(llg_assoc_t* array, const void* key, size_t key_length,
                         sv4_t value);
int32_t llg_assoc_exists_string(const llg_assoc_t* array, const void* key,
                            size_t key_length);
int32_t llg_assoc_delete_string(llg_assoc_t* array, const void* key,
                            size_t key_length);
int32_t llg_assoc_first_string(const llg_assoc_t* array, const uint8_t** key,
                           size_t* key_length);
int32_t llg_assoc_last_string(const llg_assoc_t* array, const uint8_t** key,
                          size_t* key_length);
int32_t llg_assoc_next_string(const llg_assoc_t* array, const void* current,
                          size_t current_length, const uint8_t** key,
                          size_t* key_length);
int32_t llg_assoc_prev_string(const llg_assoc_t* array, const void* current,
                          size_t current_length, const uint8_t** key,
                          size_t* key_length);

/* Destination-passing forms of the packed-returning calls above, used by
 * generated code (see value/destinations.h). `X_to(dst, ...)` replaces the
 * initialized owner at dst with exactly the result `X(...)` would return. Packed
 * arguments are borrowed by address; string arguments are consumed through
 * their address and left empty, like the returning forms' by-value strings. */
void llg_dyn_value_get_nested_to(sv4_t* dst, const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count);
void llg_fixed_stream_source_to(sv4_t* dst, const sv4_t* values, int64_t declaration_left, int64_t declaration_right, uint32_t element_width, const sv4_t* fallback, int32_t selector_kind, const sv4_t* first, const sv4_t* second);
void llg_stream_unpack_source_to(sv4_t* dst, const sv4_t* value, uint64_t bits, uint32_t slice, int32_t right_to_left);
void llg_fixed_image_stream_source_to(sv4_t* dst, const sv4_t* image, int64_t declaration_left, int64_t declaration_right, uint32_t element_width, const sv4_t* fallback, int32_t selector_kind, const sv4_t* first, const sv4_t* second);
void llg_stream_to_fixed_to(sv4_t* dst, const sv4_t* value, uint32_t width, int32_t is_signed);
void llg_stream_cast_fixed_to(sv4_t* dst, const sv4_t* value, uint32_t width, int32_t is_signed);
void llg_queue_value_get_to(sv4_t* dst, const llg_queue_value_array_t* queue, const sv4_t* index);
void llg_queue_value_get_nested_to(sv4_t* dst, const llg_queue_value_array_t* queue, const sv4_t* indices, size_t count);
void llg_dyn_stream_to(sv4_t* dst, const llg_dyn_array_t* array, uint32_t slice, int32_t right_to_left, int32_t selector_kind, const sv4_t* first, const sv4_t* second);
void llg_dyn_get_to(sv4_t* dst, const llg_dyn_array_t* array, const sv4_t* index);
void llg_dyn_reduce_to(sv4_t* dst, const llg_dyn_array_t* array, int32_t operation);
void llg_dyn_reduce_with_to(sv4_t* dst, const llg_dyn_array_t* array, int32_t operation, uint32_t result_width, int8_t result_signed, int32_t result_two_state, llg_container_eval_fn eval, void* context);
void llg_queue_stream_to(sv4_t* dst, const llg_queue_t* queue, uint32_t slice, int32_t right_to_left, int32_t selector_kind, const sv4_t* first, const sv4_t* second);
void llg_queue_get_to(sv4_t* dst, const llg_queue_t* queue, const sv4_t* index);
void llg_queue_pop_front_to(sv4_t* dst, llg_queue_t* queue);
void llg_queue_pop_back_to(sv4_t* dst, llg_queue_t* queue);
void llg_queue_front_to(sv4_t* dst, const llg_queue_t* queue);
void llg_queue_back_to(sv4_t* dst, const llg_queue_t* queue);
void llg_queue_reduce_to(sv4_t* dst, const llg_queue_t* queue, int32_t operation);
void llg_queue_reduce_with_to(sv4_t* dst, const llg_queue_t* queue, int32_t operation, uint32_t result_width, int8_t result_signed, int32_t result_two_state, llg_container_eval_fn eval, void* context);
void llg_queue_cell_read_to(sv4_t* dst, const void* cell);
void llg_queue_ref_read_to(sv4_t* dst, const llg_queue_t* queue, uint64_t identity);
void llg_assoc_value_get_integral_to(sv4_t* dst, const llg_assoc_value_t* array, const sv4_t* key);
void llg_assoc_value_get_nested_integral_to(sv4_t* dst, const llg_assoc_value_t* array, const sv4_t* indices, size_t count);
void llg_assoc_value_at_to(sv4_t* dst, const llg_assoc_t* array, size_t index);
void llg_assoc_reduce_to(sv4_t* dst, const llg_assoc_t* array, int32_t operation);
void llg_assoc_reduce_with_to(sv4_t* dst, const llg_assoc_t* array, int32_t operation, uint32_t result_width, int8_t result_signed, int32_t result_two_state, llg_container_eval_fn eval, void* context);
void llg_assoc_get_integral_to(sv4_t* dst, const llg_assoc_t* array, const sv4_t* key);
void llg_assoc_get_string_to(sv4_t* dst, const llg_assoc_t* array, const void* key, size_t key_length);

/* String destination forms: `X_to(dst, ...)` replaces the expression owner at
 * dst (destroyed first; it must carry no change callback) with the string
 * `X(...)` would return. Argument conventions match the packed forms above. */
static inline void llg_dyn_value_string_at_to(llg_string_t* dst, const llg_dyn_value_array_t* array, uint64_t position);
static inline void llg_dyn_value_string_at_to(llg_string_t* dst, const llg_dyn_value_array_t* array,
                                              uint64_t position) {
    const llg_value_t* value = llg_dyn_value_read_at(array, position);
    if (value) llg_string_clone_to(dst, &value->value.string);
    else llg_string_replace(dst, (llg_string_t){0});
}
static inline llg_string_t llg_dyn_value_string_at(const llg_dyn_value_array_t* array,
                                                   uint64_t position) {
    const llg_value_t* value = llg_dyn_value_read_at(array, position);
    return value ? llg_string_clone(&value->value.string) : (llg_string_t){0};
}
void llg_dyn_value_get_string_to(llg_string_t* dst, const llg_dyn_value_array_t* array, const sv4_t* index);
void llg_dyn_value_get_nested_string_to(llg_string_t* dst, const llg_dyn_value_array_t* array, const sv4_t* indices, size_t count);
void llg_queue_value_get_string_to(llg_string_t* dst, const llg_queue_value_array_t* queue, const sv4_t* index);
void llg_queue_value_get_nested_string_to(llg_string_t* dst, const llg_queue_value_array_t* queue, const sv4_t* indices, size_t count);
void llg_assoc_value_get_integral_string_to(llg_string_t* dst, const llg_assoc_value_t* array, const sv4_t* key);
void llg_assoc_value_get_nested_integral_string_to(llg_string_t* dst, const llg_assoc_value_t* array, const sv4_t* indices, size_t count);
void llg_assoc_value_get_string_to(llg_string_t* dst, const llg_assoc_value_t* array, const void* key, size_t key_length);
void llg_assoc_value_get_string_string_to(llg_string_t* dst, const llg_assoc_value_t* array, const void* key, size_t key_length);

/* Whole-array assignment between a dynamic array and a queue of one
 * recursive element type (SV 7.6); packed arrays use the assign_values calls
 * with the source's element storage. */
void llg_dyn_value_copy_from_queue(llg_dyn_value_array_t* dst,
                                   const llg_queue_value_array_t* src);
void llg_queue_value_copy_from_dyn(llg_queue_value_array_t* dst,
                                   const llg_dyn_value_array_t* src);

/* Set membership (SV 11.4.13). The selector is borrowed for the call. An
 * array or value is searched down to its singular values: packed values match
 * by `==?` with the selector on the left, or as reals when either side is
 * real, strings by contents and handles by identity. A match decides; without
 * one an unknown comparison makes the LLG_VALUE_EQUALITY_* result unknown. */
typedef struct llg_inside_selector_t {
    uint8_t kind; /* LLG_VALUE_PACKED, _REAL, _STRING, or _CHANDLE for a handle */
    union {
        const sv4_t* packed;
        double real;
        const llg_string_t* string;
        const void* handle;
    } value;
} llg_inside_selector_t;

static inline llg_inside_selector_t llg_inside_packed_selector(const sv4_t* value) {
    llg_inside_selector_t selector;
    selector.kind = LLG_VALUE_PACKED;
    selector.value.packed = value;
    return selector;
}
static inline llg_inside_selector_t llg_inside_real_selector(double value) {
    llg_inside_selector_t selector;
    selector.kind = LLG_VALUE_REAL;
    selector.value.real = value;
    return selector;
}
static inline llg_inside_selector_t llg_inside_string_selector(const llg_string_t* value) {
    llg_inside_selector_t selector;
    selector.kind = LLG_VALUE_STRING;
    selector.value.string = value;
    return selector;
}
static inline llg_inside_selector_t llg_inside_handle_selector(const void* value) {
    llg_inside_selector_t selector;
    selector.kind = LLG_VALUE_CHANDLE;
    selector.value.handle = value;
    return selector;
}

int32_t llg_value_inside(const llg_value_t* value, llg_inside_selector_t selector);
int32_t llg_dyn_value_inside(const llg_dyn_value_array_t* array,
                             llg_inside_selector_t selector);
int32_t llg_queue_value_inside(const llg_queue_value_array_t* queue,
                               llg_inside_selector_t selector);
int32_t llg_assoc_value_inside(const llg_assoc_value_t* array,
                               llg_inside_selector_t selector);
/* The one-bit result of a search, a fresh owner. */
sv4_t llg_inside_result(int32_t match);

/* Array-method results built from positions recorded by the generated loops
 * (SIM-019; `with` evaluated once per element in index or key order). Positions
 * are ordinals (associative entries in key order); unknown, negative or
 * out-of-range positions are skipped. The gather calls copy selected elements into
 * `dst`, or with `keys` their indices (positions for dynamic arrays and queues,
 * integral keys for associative arrays; `gather_string_keys` copies string keys).
 * Destinations are replaced like a queue assignment, so `dst` may alias `src`. */
/* Index results of a dynamic array or queue of `count` elements: the valid
 * positions themselves. */
void llg_method_gather_positions(llg_queue_t* dst, const llg_queue_t* positions,
                                 size_t count);
void llg_dyn_gather(llg_queue_t* dst, const llg_dyn_array_t* src,
                    const llg_queue_t* positions, int32_t keys);
void llg_queue_gather(llg_queue_t* dst, const llg_queue_t* src,
                      const llg_queue_t* positions, int32_t keys);
void llg_assoc_gather(llg_queue_t* dst, const llg_assoc_t* src,
                      const llg_queue_t* positions, int32_t keys);
void llg_assoc_gather_string_keys(llg_queue_value_array_t* dst,
                                  const llg_assoc_t* src,
                                  const llg_queue_t* positions);
void llg_dyn_value_gather(llg_queue_value_array_t* dst,
                          const llg_dyn_value_array_t* src,
                          const llg_queue_t* positions);
void llg_queue_value_gather(llg_queue_value_array_t* dst,
                            const llg_queue_value_array_t* src,
                            const llg_queue_t* positions);
void llg_assoc_value_gather(llg_queue_value_array_t* dst,
                            const llg_assoc_value_t* src,
                            const llg_queue_t* positions);
void llg_assoc_value_gather_keys(llg_queue_t* dst, const llg_assoc_value_t* src,
                                 const llg_queue_t* positions);
void llg_assoc_value_gather_string_keys(llg_queue_value_array_t* dst,
                                        const llg_assoc_value_t* src,
                                        const llg_queue_t* positions);
/* Replace `positions` with the ascending positions of the first element of
 * each distinct key: packed keys compare with sv4_same, real keys
 * numerically (NaN equals nothing) and string keys by bytes. Expected O(n)
 * for packed and string keys, O(n log n) for real keys. */
void llg_method_unique_positions(llg_queue_t* positions, const llg_queue_t* keys);
void llg_method_unique_value_positions(llg_queue_t* positions,
                                       const llg_queue_value_array_t* keys);
/* Stable sort/rsort of a dynamic array or queue by one precomputed key per
 * element: exactly one of `packed_keys` (packed relational order, unknown
 * keys stay in place) and `value_keys` (real: numeric, NaN stays in place;
 * string: byte order) is non-null. A key count that no longer matches the
 * receiver leaves it unchanged with a warning. */
void llg_dyn_sort_by_keys(llg_dyn_array_t* array, const llg_queue_t* packed_keys,
                          const llg_queue_value_array_t* value_keys,
                          int32_t descending);
void llg_queue_sort_by_keys(llg_queue_t* queue, const llg_queue_t* packed_keys,
                            const llg_queue_value_array_t* value_keys,
                            int32_t descending);
void llg_dyn_value_sort_by_keys(llg_dyn_value_array_t* array,
                                const llg_queue_t* packed_keys,
                                const llg_queue_value_array_t* value_keys,
                                int32_t descending);
void llg_queue_value_sort_by_keys(llg_queue_value_array_t* queue,
                                  const llg_queue_t* packed_keys,
                                  const llg_queue_value_array_t* value_keys,
                                  int32_t descending);

/* Runtime-sized bit streams for streaming operators and bit-stream casts with
 * resizable operands or destinations (IEEE 1800-2009 6.24.3, 11.4.14). The
 * stream is not bounded by the packed value width; only `llg_bitstream_value`
 * materializes it as one packed value. Appends borrow their operands.
 * `reverse` reorders `slice`-bit blocks sliced from the right, for a pack and
 * for the source an unpack consumes alike. Destinations with `exact` (a
 * bit-stream cast) require whole elements; otherwise the stream is
 * left-aligned and zero-filled. */
/* One 64-bit stream word per plane, indexed by LLG_SV4_BITS/X/Z. */
typedef struct {
    uint64_t plane[3];
} llg_bitstream_word_t;
typedef struct llg_bitstream_t {
    llg_bitstream_word_t* words;
    uint64_t length;
    uint64_t capacity;
} llg_bitstream_t;
void llg_bitstream_init(llg_bitstream_t* stream);
void llg_bitstream_destroy(llg_bitstream_t* stream);
void llg_bitstream_append_value(llg_bitstream_t* stream, sv4_t value);
void llg_bitstream_append_values(llg_bitstream_t* stream, const sv4_t* values,
                                 uint64_t count);
void llg_bitstream_append_stream(llg_bitstream_t* stream,
                                 const llg_bitstream_t* source);
void llg_bitstream_append_dyn(llg_bitstream_t* stream,
                              const llg_dyn_array_t* array, int32_t selector_kind,
                              sv4_t first, sv4_t second);
void llg_bitstream_append_queue(llg_bitstream_t* stream,
                                const llg_queue_t* queue, int32_t selector_kind,
                                sv4_t first, sv4_t second);
void llg_bitstream_append_assoc(llg_bitstream_t* stream,
                                const llg_assoc_t* array);
/* Containers of recursive values: every integral and string leaf in
 * declaration and index order (SV 11.4.14.1). */
void llg_bitstream_append_dyn_values(llg_bitstream_t* stream,
                                     const llg_dyn_value_array_t* array,
                                     int32_t selector_kind, sv4_t first,
                                     sv4_t second);
void llg_bitstream_append_queue_values(llg_bitstream_t* stream,
                                       const llg_queue_value_array_t* queue,
                                       int32_t selector_kind, sv4_t first,
                                       sv4_t second);
void llg_bitstream_append_string(llg_bitstream_t* stream, llg_string_t value);
void llg_bitstream_take(llg_bitstream_t* stream, uint64_t bits);
void llg_bitstream_reverse(llg_bitstream_t* stream, uint32_t slice);
sv4_t llg_bitstream_value(const llg_bitstream_t* stream);
/* Stream bits [position, position + width) as one packed value. */
sv4_t llg_bitstream_bits(const llg_bitstream_t* stream, uint64_t position,
                         uint32_t width);
void llg_bitstream_value_to(sv4_t* dst, const llg_bitstream_t* stream);
void llg_bitstream_to_dyn(llg_dyn_array_t* dst, const llg_bitstream_t* stream,
                          int32_t exact);
void llg_bitstream_to_queue(llg_queue_t* dst, const llg_bitstream_t* stream,
                            int32_t exact);
llg_string_t llg_bitstream_string(const llg_bitstream_t* stream, int32_t exact);

#ifdef __cplusplus
}
#endif

#endif // LLG_CONTAINER_H
