// llg_rt.h — event scheduler for the llg Verilog simulator's generated C11
// models. Four-state values are provided by llg_value.h.

// Processes are stackless llg_co coroutines. Each generated process descriptor
// names an explicit POD root frame and an llg_co function; blocking runtime
// services arm a wait and return READY, SUSPEND, or EXIT to generated code.
// The scheduler (`llg_rt_run`) keeps a separate queue for every
// IEEE 1800-2017 §4 execution region. Region queues are drained to a fixed
// point in the Figure 4-1 order;
// reactive work may enqueue design work and starts another design iteration
// before the postponed output point. Legacy Verilog scheduling remains the
// Active/Inactive/NBA subset of this state machine.
//
// Zero-time progress is bounded by two runtime limits.  The scheduler guard
// counts region passes and coroutine resumes (default LLG_ZERO_LOOP_LIMIT,
// set with the LLG_ZERO_LOOP_LIMIT environment variable).  The process guard
// counts generated loop back-edges, so a coroutine that never yields can be
// interrupted; it is off by default, because no step count tells a long
// terminating computation from one that never ends (decision SB-D3), and is
// set with LLG_PROCESS_STEP_LIMIT (or the legacy-compatible
// LLG_NONCONVERGENCE_LIMIT alias), or by LLG_ZERO_LOOP_LIMIT when neither is
// set; without a limit the generated checks count nothing.  Limits must be
// positive decimal uint64 values; invalid or overflowing values are diagnosed
// before simulation.
//
// Time is measured in integer ticks; 1 tick == the design precision (the
// finest `timescale` precision across the design).  The runtime itself is
// timescale-agnostic: the codegen scales every `#N` delay and `$time` read per
// the calling module's `timescale` unit before calling `llg_arm_time` /
// `llg_time`. Typed `%t` arguments retain that owning unit and are converted
// through the design-wide `$timeformat` state. `$finish` reports its validated level through
// `llg_rt_finish_with_level`, sets the current chain's exit kind, and returns;
// no coroutine is resumed after a finish. Generated `$stop` uses
// `llg_arm_stop`, which preserves every queue, activation frame, output
// stream, and simulation tick until the stop policy resumes it.

#ifndef LLG_RT_H
#define LLG_RT_H

// Generated model.c defines LLG_MODEL_PROCESS_ABI before including this file.
// Keep this check in every model translation unit so a stale generated model
// fails at compile time; llg_co's versioned symbols independently reject a
// stale runtime archive at link time.
#define LLG_PROCESS_ABI_VERSION 3
#if defined(LLG_MODEL_PROCESS_ABI) && \
    LLG_MODEL_PROCESS_ABI != LLG_PROCESS_ABI_VERSION
#error "generated model process ABI does not match llg_rt.h"
#endif

#include <stddef.h>
#include <stdint.h>

#include "llg_compiler.h"
#include "llg_msg.h"
#include "llg_value.h"
#include "llg_string.h"
#include "llg_rng.h"
#include "llg_constraint.h"
#include "llg_container.h"

typedef struct llg_fixed_cell llg_fixed_cell_t;
typedef struct llg_fixed_image llg_fixed_image_t;
typedef struct llg_fixed_range llg_fixed_range_t;
typedef struct llg_fixed_array {
    uint64_t total;
    size_t count, capacity;
    union {
        llg_fixed_cell_t** buckets; /* Sparse arrays: hash table. */
        sv4_t** pages;              /* Paged, one level: `capacity` pages. */
        sv4_t*** directories;       /* Paged, two levels: `capacity` directories. */
    };
    struct llg_fixed_block* blocks;
    sv4_t initial;
    sv4_t* contents;
    struct llg_fixed_array* owner;
    uint64_t origin;
    llg_fixed_range_t* ranges;
    struct llg_fixed_sampled* sampled;
} llg_fixed_array_t;


#ifndef LLG_ZERO_LOOP_LIMIT
#define LLG_ZERO_LOOP_LIMIT 10000000ULL
#endif

// No back-edge count ends a process unless a run sets a limit (SB-D3).
#ifndef LLG_PROCESS_STEP_LIMIT
#define LLG_PROCESS_STEP_LIMIT UINT64_MAX
#endif

// Live concurrent-assertion sequence threads (pending tokens plus attempts)
// across the model. Exhaustion is a reported execution error, never a
// silently dropped attempt. The LLG_SEQUENCE_THREAD_LIMIT environment
// variable (positive decimal uint64) overrides the default at run time.
#ifndef LLG_SEQUENCE_THREAD_LIMIT
#define LLG_SEQUENCE_THREAD_LIMIT 1000000ULL
#endif

// Native host stack of a generated model: scheduler entry, one polled
// coroutine segment, a plain-function chain as deep as the generated 256-call
// guard allows, and the runtime helpers (formatting, wide arithmetic including
// GMP temporaries, strings, containers, waveform writers). SystemVerilog
// recursion runs on heap frames and does not count. The value is the measured
// x86-64 worst case over GCC 14/Clang 19 at -O0/-O3 and both value backends:
// 255 nested functions that each format 24 arguments. Frames still grow with
// a statement's format-argument count, so this is a measured, not proven, bound.
#ifndef LLG_HOST_STACK_MEASURED_BYTES
#define LLG_HOST_STACK_MEASURED_BYTES (367u * 1024u)
#endif

// User DPI/VPI C code and libc run on the same stack and cannot be bounded
// here. glibc limits each internal alloca to 64 KiB; four such frames leave
// room for nested libc calls (printf/qsort class) below typical user code.
#ifndef LLG_HOST_STACK_FOREIGN_HEADROOM_BYTES
#define LLG_HOST_STACK_FOREIGN_HEADROOM_BYTES (256u * 1024u)
#endif

// POSIX hosts warn when RLIMIT_STACK is below this estimate (measured worst
// case plus foreign headroom, rounded up to 64 KiB: 640 KiB by default);
// generated MSVC projects reserve at least it with /STACK. Override per target
// with -D when its frames differ.
#ifndef LLG_HOST_STACK_ESTIMATE_BYTES
#define LLG_HOST_STACK_ESTIMATE_BYTES                                          \
    ((LLG_HOST_STACK_MEASURED_BYTES + LLG_HOST_STACK_FOREIGN_HEADROOM_BYTES +  \
      0xffffu) & ~0xffffu)
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* init/reset consume a fresh default; peek borrows until the next mutation: a
 * stored cell, the default or the value of a uniform pending range, without
 * storing the cell (an image range cell is stored to be borrowed).
 * cell remains stable until array destruction. Destroy globals after runtime cleanup.
 * copy snapshots its entire source before publishing any destination. */
void llg_fixed_array_init(llg_fixed_array_t*, uint64_t, sv4_t, sv4_t*);
/* Start every cell of a freshly initialized array from the consumed `image`,
 * first cell most significant. Nothing observes the array yet, so nothing is
 * published. */
void llg_fixed_array_initial_cells(llg_fixed_array_t* array, sv4_t image, int32_t is_signed,
                                   int32_t two_state);
/* Nothing in the model names this array's contents marker: writes skip it. */
void llg_fixed_array_unobserved(llg_fixed_array_t*);
/* Keep the Preponed value of each cell for llg_fixed_array_sampled_peek. */
void llg_fixed_array_sampled(llg_fixed_array_t*);
const sv4_t* llg_fixed_array_sampled_peek(const llg_fixed_array_t*, uint64_t);
void llg_fixed_array_reset(llg_fixed_array_t*, sv4_t);
void llg_fixed_array_view_init(llg_fixed_array_t*, llg_fixed_array_t*, uint64_t, uint64_t, int32_t);
void llg_fixed_array_stream_segments(llg_fixed_array_t*, const llg_fixed_array_t* const*, size_t, int32_t, int32_t, uint32_t);
void llg_fixed_array_merge(llg_fixed_array_t*, const llg_fixed_array_t*, const llg_fixed_array_t*, const sv4_t*, const sv4_t*, int32_t);
const sv4_t* llg_fixed_array_peek(const llg_fixed_array_t*, uint64_t);
/* Reads that store no cell a pending range covers: `peek_read` is valid only
 * until its next call or the array's next change (one shared scratch value
 * holds an image range cell); `get` returns an owner. */
const sv4_t* llg_fixed_array_peek_read(const llg_fixed_array_t*, uint64_t);
sv4_t llg_fixed_array_get(const llg_fixed_array_t*, uint64_t);
/* Whether cells `i` and `j` hold different values; stores no cell. */
int32_t llg_fixed_array_cells_differ(const llg_fixed_array_t*, uint64_t i, uint64_t j);
sv4_t* llg_fixed_array_cell(llg_fixed_array_t*, uint64_t);
void llg_fixed_array_destroy(void*);
void llg_fixed_array_copy(llg_fixed_array_t*, const llg_fixed_array_t*, int32_t, int32_t);
void llg_fixed_array_fill(llg_fixed_array_t*, sv4_t, int32_t, int32_t);
void llg_fixed_array_stream_copy(llg_fixed_array_t*, const llg_fixed_array_t*, int32_t, int32_t, uint32_t);
sv4_t llg_fixed_array_compare(const llg_fixed_array_t*, const llg_fixed_array_t*, int32_t, int32_t);
/* Blocking copy of a whole real column: a cell of equal bits is no write. */
void llg_real_column_assign(double* target, const double* source, uint64_t count);
/* One-bit equality of two columns of `count` doubles, or its negation; case
 * equality compares the bit patterns. */
sv4_t llg_real_column_compare(const double* left, const double* right, uint64_t count, int32_t case_eq, int32_t negate);
/* Pack a runtime `with` selection of a one-dimensional descriptor array in
 * stream order; indices outside the bounds stream `fallback` (borrowed). */
sv4_t llg_fixed_array_stream_source(const llg_fixed_array_t*, int64_t, int64_t, uint32_t, sv4_t, int32_t, sv4_t, sv4_t);
/* Descriptor stream operands (SV 11.4.14). Each initializes a zeroed
 * scratch array and returns 0, leaving it zeroed, when the operand has no
 * bits. packed_source splits a borrowed packed value into `cell_width`-bit
 * cells, left cell first. with_source presents a runtime `with` selection of
 * a one-dimensional descriptor array in storage order; indices outside the
 * bounds read the borrowed `fallback`, and no owner cell is materialized.
 * stream_value lazily images a nested stream of `count` sources. */
int32_t llg_fixed_array_packed_source(llg_fixed_array_t*, sv4_t, uint32_t);
int32_t llg_fixed_array_with_source(llg_fixed_array_t*, const llg_fixed_array_t*, int64_t, int64_t, sv4_t, int32_t, sv4_t, sv4_t);
int32_t llg_fixed_array_stream_value(llg_fixed_array_t*, const llg_fixed_array_t* const*, size_t, uint32_t);
/* Copy `total` dense cells from `origin` into a zeroed scratch array; an
 * invalid view (`origin` UINT64_MAX) reads the borrowed `fallback`. */
void llg_fixed_array_dense_source(llg_fixed_array_t*, const sv4_t*, uint64_t, uint64_t, sv4_t);
/* Transport between a descriptor array, or the `total` cells of dense
 * storage, and a native fixed-array item, whose elements are packed values
 * or records of them. dense_cells_assign_items writes each cell blocking
 * (`llg_ba`) or, with `nba`, zero-delay nonblocking (`llg_nba_after`). */
void llg_fixed_array_items_source(llg_fixed_array_t*, const llg_value_t*, sv4_t);
/* Cells origin.. of the array into every item of a fixed-array value. */
void llg_fixed_array_items_store(llg_value_t*, const llg_fixed_array_t*, uint64_t);
void llg_dense_cells_items_store(llg_value_t*, const sv4_t*, uint64_t);
void llg_dense_cells_assign_items(sv4_t*, uint64_t, const llg_value_t*, int32_t);
/* A descriptor stream operand holding the `cell_width`-bit cells of a
 * runtime-sized bit stream, left cell first; returns 0 for an empty stream. */
int32_t llg_fixed_array_bitstream_source(llg_fixed_array_t*, const llg_bitstream_t*, uint32_t);
/* Append every cell in storage order to a runtime-sized bit stream. */
void llg_bitstream_append_fixed_array(llg_bitstream_t*, const llg_fixed_array_t*);
/* Whole-value access to `count` consecutive cells of dense array storage, so
 * generated code makes one call per run instead of one access per element.
 * dense_cells_image returns the cells' concatenation, the first cell most
 * significant. dense_cells_store writes cell i from the borrowed `image` bits
 * `left - i*width` down to `left - (i+1)*width + 1` (in range), cast to the
 * cell's width and sign and cleared of X/Z when `two_state`. dense_cells_fill
 * writes the borrowed `value` to every cell. Writes are blocking (`llg_ba`)
 * or zero-delay nonblocking (`llg_nba_after`), in cell order. */
sv4_t llg_dense_cells_image(const sv4_t* cells, uint64_t count);
void llg_dense_cells_store(sv4_t* cells, uint64_t count, const sv4_t* image, int64_t left,
                           uint32_t width, int32_t is_signed, int32_t two_state, int32_t nba);
void llg_dense_cells_fill(sv4_t* cells, uint64_t count, const sv4_t* value, int32_t nba);
/* The same three operations on `count` consecutive cells of a descriptor
 * array from linear cell `first`. Reads peek (unwritten cells read the
 * array's initial value and stay unmaterialized); writes materialize. */
sv4_t llg_fixed_array_cells_image(const llg_fixed_array_t* array, uint64_t first,
                                  uint64_t count);
void llg_fixed_array_cells_store(llg_fixed_array_t* array, uint64_t first, uint64_t count,
                                 const sv4_t* image, int64_t left, uint32_t width,
                                 int32_t is_signed, int32_t two_state, int32_t nba);
void llg_fixed_array_cells_fill(llg_fixed_array_t* array, uint64_t first, uint64_t count,
                                const sv4_t* value, int32_t nba);
/* The cells of a descriptor array from linear cell `first`, `count` in all,
 * as runs of equal values in index order: a written cell is a run of one,
 * and the unwritten cells between are runs of the default or of a pending
 * range's value. Unwritten cells are neither materialized nor visited one by
 * one. A non-NULL `invalid` (borrowed) is the value of every cell of an
 * invalid selection instead. `next` borrows the run's value until the
 * following call; nothing may write the array between `begin` and `end`. */
typedef struct llg_fixed_runs {
    const llg_fixed_array_t* array;
    const sv4_t* uniform; /* The one value of an invalid selection or view. */
    uint64_t next, end;
    uint64_t written_at;  /* The next written cell, once `written_known`. */
    int32_t written_known;
    uint64_t* written;    /* A hashed array's written cells in the window, sorted. */
    size_t written_count, written_next;
    sv4_t held;           /* A range value computed for the current run. */
} llg_fixed_runs_t;
void llg_fixed_runs_begin(llg_fixed_runs_t* runs, const llg_fixed_array_t* array, uint64_t first,
                          uint64_t count, const sv4_t* invalid);
int32_t llg_fixed_runs_next(llg_fixed_runs_t* runs, const sv4_t** value, uint64_t* count);
void llg_fixed_runs_end(llg_fixed_runs_t* runs);
/* `dst` = `count` (at least one) copies of `value` folded by the container
 * reduction `operation`, as `count - 1` applications of it in turn would give:
 * each operation is associative and commutative. */
void llg_fold_repeat_to(sv4_t* dst, int32_t operation, const sv4_t* value, uint64_t count);

// Keep the library and every model translation unit on the host contract:
// llg_co.h then declares the chunk-allocation and report hooks this runtime
// defines (llg_rt_prelude.c) and maps LLG_CO_OOM and LLG_CO_BAD_STATE to
// them. CMake supplies the same definition when compiling llg_co.c, which
// includes llg_co.h directly, so the library's own reports use them too.
// llg_co_host_bad_state reports `co` and `fn` (SIM-030), then walks the
// current process's descriptor chain with llg_co_backtrace when a process
// resume is active; llg_co_host_oom is the fatal allocation report (SIM-031).
#ifndef LLG_CO_HOST_ALLOC
#define LLG_CO_HOST_ALLOC 1
#endif
#include "llg_co.h"

// Startup is mandatory even for models without arena calls. Separate debug
// link names reject mismatched liveness protocols despite identical layouts.
#ifdef LLG_CO_DEBUG
#define llg_rt_init llg_rt_init_debug
#define llg_rt_init_with_args llg_rt_init_with_args_debug
#define llg_rt_init_with_precision llg_rt_init_with_precision_debug
#define llg_rt_init_with_args_and_precision llg_rt_init_with_args_and_precision_debug
#endif

// Public generated-process entry type. The descriptor's `fn` is the sole
// entry pointer passed to spawn/fork services.
typedef llg_co_status_t (*llg_process_fn_t)(llg_co_frame_t* co,
                                            llg_co_chain_t* ch);

enum {
    LLG_EXIT_NONE = 0,
    LLG_EXIT_COMPLETE = 1, // run normal process-completion bookkeeping
    LLG_EXIT_ABANDON = 2,  // cancellation bookkeeping has already run
};
// Services set `chain.exiting` only for nonlocal process termination:
// finish/fatal, blocking-mailbox type failure, process/assertion-control kill,
// disable reaching self, program exit, budget abort, and terminating VPI
// calls. COMPLETE is used for finish/fatal/mailbox failures and for kill paths
// that request program completion; cancellation, disable, program exit and
// budget exhaustion use ABANDON. Services return normally after bookkeeping.

// Total retained coroutine-arena chunk bytes for the simulation thread.
#ifndef LLG_CO_CHUNK_CACHE_MAX_BYTES
#define LLG_CO_CHUNK_CACHE_MAX_BYTES (1024u * 1024u)
#endif

typedef struct {
    size_t system_allocations;
    size_t cache_hits;
    size_t system_frees;
    size_t cached_bytes;
    size_t peak_cached_bytes;
} llg_rt_co_cache_stats_t;

// Snapshot cumulative chunk-cache counters. The cache is owned by the
// simulation thread; callers must not race this accessor with simulation.
void llg_rt_co_cache_get_stats(llg_rt_co_cache_stats_t* stats);

// ── Collected objects (SIM-018, IEEE 1800-2009 §8.27) ───────────────────────
// Class objects live on a precise, non-moving mark-sweep heap. Collection runs
// only at scheduler safe points (after a process turn or region callback has
// returned, never inside a process turn or callback window) once enough
// objects were allocated. Roots are enumerated exactly: registered root
// producers, frame maps of suspended coroutines, handle cells, captured
// frames, native roots, mailboxes, queued NBAs, wait subscriptions and pins.
// A candidate handle is accepted only when it is the exact address of a live
// object, so opaque slots holding other identities (mailboxes, events,
// virtual interfaces, chandles) are ignored without being dereferenced.
// Objects never move: handle equality and random streams are unaffected.

// Objects allocated since the last collection before another is requested
// (run-time override LLG_GC_THRESHOLD).
#ifndef LLG_GC_DEFAULT_THRESHOLD
#define LLG_GC_DEFAULT_THRESHOLD 4096u
#endif
// After a collection the threshold becomes max(threshold, live * this / 100)
// (run-time override LLG_GC_GROWTH_PERCENT).
#ifndef LLG_GC_DEFAULT_GROWTH_PERCENT
#define LLG_GC_DEFAULT_GROWTH_PERCENT 100u
#endif

// llg_gc_header_t, the first member of every collected object, is in
// llg_container.h: the order of class keys reads it.
typedef void (*llg_gc_root_fn)(llg_gc_tracer_t* tracer, void* context);
typedef void (*llg_gc_payload_trace_fn)(const void* payload,
                                        llg_gc_tracer_t* tracer);
// One traced coroutine frame field: a handle (`void*`) or a pointer that may
// point into an object's storage.
enum { LLG_GC_FRAME_HANDLE = 0, LLG_GC_FRAME_INTERIOR = 1 };
typedef struct {
    uint32_t offset;
    uint32_t kind;
} llg_gc_frame_slot_t;
// A frame suspended at resume state `s` (< n_states) holds live traced
// fields slots[first[s]] .. slots[first[s] + count[s] - 1].
typedef struct {
    const llg_gc_frame_slot_t* slots;
    const uint32_t* first;
    const uint32_t* count;
    uint32_t n_states;
} llg_gc_frame_map_t;
typedef struct {
    uint64_t collections;
    uint64_t failed_collections;
    uint64_t allocated;
    uint64_t freed;
    uint64_t condemned;
    uint64_t live;
    uint64_t peak_live;
    uint64_t pinned;
    uint64_t last_marked;
    uint64_t mark_clears;
} llg_gc_stats_t;

// The model compares creation serials: running out of them is fatal.
void llg_gc_order_objects(void);

// Allocate a zeroed object of `size` bytes (>= sizeof(llg_gc_header_t)) whose
// header is initialized with `type`. Allocation failure is fatal.
void* llg_gc_alloc(size_t size, const llg_gc_type_t* type);
// Whether `handle` is the exact address of a live collected object.
int32_t llg_gc_is_object(const void* handle);
// Tracer callbacks, valid only inside trace/root/interior callbacks.
void llg_gc_visit(llg_gc_tracer_t* tracer, const void* handle);
void llg_gc_visit_interior(llg_gc_tracer_t* tracer, const void* address);
void llg_gc_visit_value(llg_gc_tracer_t* tracer, const llg_value_t* value);
// Trace a payload owned through destructor `drop` (registered payload tracers;
// payloads without one hold no handles).
void llg_gc_visit_payload(llg_gc_tracer_t* tracer, void (*drop)(void*),
                          const void* payload);
int32_t llg_gc_interior_hit(const llg_gc_tracer_t* tracer, const void* address);
// Root producers and tracers register after runtime initialization and stay
// registered until the next initialization. Return 0 on allocation failure.
int32_t llg_gc_register_roots(llg_gc_root_fn fn, void* context);
int32_t llg_gc_register_payload_tracer(void (*drop)(void*),
                                   llg_gc_payload_trace_fn trace);
int32_t llg_gc_register_frame_map(const llg_co_desc_t* desc,
                              const llg_gc_frame_map_t* map);
// Destructor tag of registered automatic handle cells (`void*` payloads).
void llg_gc_handle_cell_drop(void* cell);
// Payload tracers for descriptor-backed containers (dynamic arrays, queues,
// associative arrays), for generated container destructors.
void llg_gc_trace_dyn_values(const void* payload, llg_gc_tracer_t* tracer);
void llg_gc_trace_queue_values(const void* payload, llg_gc_tracer_t* tracer);
void llg_gc_trace_assoc_values(const void* payload, llg_gc_tracer_t* tracer);
// The keys of a class-keyed associative array of packed elements.
void llg_gc_trace_assoc(const void* payload, llg_gc_tracer_t* tracer);
// Foreign retention: a pinned object is a root. Pin/unpin of a non-object
// returns 0 and changes nothing; an unbalanced unpin is fatal.
int32_t llg_gc_pin(void* handle);
int32_t llg_gc_unpin(void* handle);
// Reclamation hook (VPI cbReclaimObj, IEEE 1800-2009 38.36.1): called once
// per collection with every object found unreachable, before any of them is
// finalized; `objects` is borrowed for the call. The hook must not allocate
// collected objects. A collection that finds nothing unreachable does not
// call it. NULL removes it.
typedef void (*llg_gc_reclaim_fn)(void* const* objects, size_t count);
void llg_gc_reclaim_hook(llg_gc_reclaim_fn hook);
// Collect now. Only the scheduler's safe points and embeddings without a
// running process may call it.
void llg_gc_collect(void);
void llg_gc_get_stats(llg_gc_stats_t* stats);
// Finalize and free every object (model close, after llg_rt_cleanup), print
// statistics when requested and reset the collector.
void llg_gc_teardown(void);

// Typed display values. The runtime owns string members after a display call
// or while a deferred monitor/strobe snapshot is live.
enum {
    LLG_FMT_PACKED = 0,
    LLG_FMT_REAL = 1,
    LLG_FMT_STRING = 2,
    // A net's strength view (see llg_net_t.strength): one byte per bit,
    // formatted only by `%v`.
    LLG_FMT_STRENGTH = 3,
    // Conversion text already rendered by the model (a `%p` pattern),
    // printed verbatim; owned like LLG_FMT_STRING.
    LLG_FMT_TEXT = 4,
};

// Assignment-pattern text (`%p`/`%0p`, SV 21.2.1.7) of one value, described
// by immutable generated tables. `storage` names the root's representation:
// FROM_PACKED `const sv4_t*` (a packed scalar or a flattened aggregate whose
// first member/element is most significant), FROM_REAL `const double*`,
// FROM_STRING `const llg_string_t*`, FROM_HANDLE `void* const*`, FROM_VALUE
// `const llg_value_t*`, FROM_PACKED_CONTAINER a packed dynamic array, queue or
// associative array and FROM_VALUE_CONTAINER its value-element form (selected
// by the type kind), FROM_NESTED_CONTAINER a container nested in a value.
// The source is only read; the returned string is owned by the caller.
enum {
    LLG_PATTERN_PACKED = 0,
    LLG_PATTERN_PACKED_STRUCT = 1,
    LLG_PATTERN_REAL = 2,
    LLG_PATTERN_STRING = 3,
    LLG_PATTERN_FIXED_ARRAY = 4,
    LLG_PATTERN_STRUCT = 5,
    LLG_PATTERN_UNION = 6,
    LLG_PATTERN_QUEUE = 7,
    LLG_PATTERN_DYNAMIC = 8,
    LLG_PATTERN_ASSOC = 9,
    LLG_PATTERN_CLASS = 10,
    LLG_PATTERN_CHANDLE = 11,
    LLG_PATTERN_EVENT = 12,
    LLG_PATTERN_VIRTUAL_INTERFACE = 13,
    LLG_PATTERN_PROCESS = 14,
};

enum {
    LLG_PATTERN_FROM_PACKED = 0,
    LLG_PATTERN_FROM_REAL = 1,
    LLG_PATTERN_FROM_STRING = 2,
    LLG_PATTERN_FROM_HANDLE = 3,
    LLG_PATTERN_FROM_VALUE = 4,
    LLG_PATTERN_FROM_PACKED_CONTAINER = 5,
    LLG_PATTERN_FROM_VALUE_CONTAINER = 6,
    LLG_PATTERN_FROM_FIXED_CELLS = 7,
};

// The cells a fixed-array type prints from LLG_PATTERN_FROM_FIXED_CELLS: of
// descriptor storage `array`, from linear cell `base` in declaration order. A
// non-NULL `fallback` (an invalid selector) is printed for every cell
// instead. All are borrowed.
typedef struct {
    const llg_fixed_array_t* array;
    uint64_t base;
    const sv4_t* fallback;
} llg_pattern_cells_t;

// Nested class objects printed by one `%p` before `(...)` replaces deeper
// objects; it bounds the walk's chain and native recursion.
#define LLG_PATTERN_MAX_DEPTH 64u
// Longest `%p` text; longer output is truncated with a warning (the LRM
// requires at least 1024 characters).
#define LLG_PATTERN_OUTPUT_LIMIT ((size_t)1u << 20)

// Types refer to each other by index into one model table;
// LLG_PATTERN_NO_TYPE selects a storage's generic form.
#define LLG_PATTERN_NO_TYPE UINT32_MAX
typedef struct llg_pattern_type llg_pattern_type_t;
typedef struct {
    const char* name;
    uint32_t type;
} llg_pattern_member_t;
// `words` holds the member value's bits, x and z limbs (3 * limbs entries).
typedef struct {
    const char* name;
    const uint64_t* words;
} llg_pattern_enum_t;
// `flat_width` is the packed or flattened width; `count` the members, enum
// members or fixed dimensions (`bounds` holds left/right per dimension); of an
// associative array, 1 when its keys are chandles.
// `spaced` holds the generator's LLG_PATTERN_SPACED* bits: where a non-empty
// array's full-form pattern is followed by one space after a closing brace.
#define LLG_PATTERN_SPACED 1u        // after the array wherever it is printed
#define LLG_PATTERN_SPACED_NESTED 2u // after it as an element or a member, unless
                                     // its record is itself a member
#define LLG_PATTERN_SPACED_ROWS 4u   // after each row of an inner fixed dimension
#define LLG_PATTERN_SPACED_RECORDS 8u // a fixed array of bit-like records: after
                                      // each innermost row in a LLG_PATTERN_BITS
                                      // walk, else after the array as an element
                                      // of a queue, dynamic or associative array
struct llg_pattern_type {
    uint8_t kind;
    uint8_t signed_flag;
    uint8_t shortreal;
    uint8_t spaced;
    uint32_t flat_width;
    size_t count;
    const llg_pattern_member_t* members;
    const llg_pattern_enum_t* enums;
    const int32_t* bounds;
    uint32_t element;
};
// One property of a class layout, base class properties first. A NULL name
// marks a hidden member (a randomization mode bit, a record's companion) that
// is not displayed. A record value (LLG_PATTERN_FROM_VALUE) keeps its queue,
// dynamic and associative members in the `companions` fields that follow it,
// in the order the walk reaches their empty slots.
typedef struct {
    const char* name;
    uint32_t type;
    uint8_t storage;
    uint32_t companions;
} llg_pattern_field_t;
typedef struct {
    size_t count;
    const llg_pattern_field_t* fields;
} llg_pattern_class_t;
// The model's view of a live object: its class id and property count, or 0
// for a reclaimed object; and the storage of property `index`.
typedef int32_t (*llg_pattern_object_fn)(void* handle, uint32_t* class_id,
                                     size_t* count);
typedef const void* (*llg_pattern_field_fn)(void* handle, size_t index);
void llg_pattern_set_classes(const llg_pattern_class_t* classes, uint32_t count,
                             llg_pattern_object_fn object,
                             llg_pattern_field_fn field);
// Class field types index the table passed to llg_pattern_format. `flags`:
// LLG_PATTERN_ABBREVIATED for `%0p`; LLG_PATTERN_NESTED for an element or a
// member of a record whose pattern the caller writes around it, and
// LLG_PATTERN_INNER_MEMBER instead where that record is itself a member;
// LLG_PATTERN_BITS where the printed value (the caller's, around a nested
// one) is a bit-like value not read as a container element.
#define LLG_PATTERN_ABBREVIATED 1u
#define LLG_PATTERN_NESTED 2u
#define LLG_PATTERN_INNER_MEMBER 4u
#define LLG_PATTERN_BITS 8u
llg_string_t llg_pattern_format(const llg_pattern_type_t* types,
                                uint32_t type_count, uint32_t type,
                                uint8_t storage, const void* source,
                                uint32_t flags);

// LLG_SEVERITY_INFO .. LLG_SEVERITY_FATAL are defined in llg_msg.h.

enum {
    LLG_ASSERTION_ASSERT = 0,
    LLG_ASSERTION_ASSUME = 1,
    LLG_ASSERTION_COVER = 2,
    LLG_ASSERTION_EXPECT = 3,
    /* Registration-only kind accepted by the sequence registrations: a
     * `cover sequence` is a cover that reports every match of an attempt
     * (IEEE 1800-2009 16.15.3). Runtime records keep LLG_ASSERTION_COVER. */
    LLG_ASSERTION_COVER_SEQUENCE = 4,
};

enum {
    LLG_ASSERTION_CONTROL_ON = 0,
    LLG_ASSERTION_CONTROL_OFF = 1,
    LLG_ASSERTION_CONTROL_KILL = 2,
    LLG_ASSERTION_CONTROL_FULL = 3,
    /* Action controls (IEEE 1800-2009 20.12) take the same level/selector
     * arguments as ON/OFF/KILL and change only which actions execute. */
    LLG_ASSERTION_CONTROL_PASS_ON = 4,
    LLG_ASSERTION_CONTROL_PASS_OFF = 5,
    LLG_ASSERTION_CONTROL_FAIL_ON = 6,
    LLG_ASSERTION_CONTROL_FAIL_OFF = 7,
    LLG_ASSERTION_CONTROL_NONVACUOUS_ON = 8,
    LLG_ASSERTION_CONTROL_VACUOUS_OFF = 9,
};

/* Result of llg_immediate_assertion_controls: the assertion is checked, and
 * whether its pass and fail actions currently execute. */
#define LLG_IMMEDIATE_CHECKED 1
#define LLG_IMMEDIATE_PASS_ACTION 2
#define LLG_IMMEDIATE_FAIL_ACTION 4

typedef struct {
    int32_t kind;
    // Physical unit of a packed/real `%t` argument in femtoseconds.  Zero
    // keeps the legacy ABI's design-precision fallback for hand-written
    // runtime callers; generated display evaluators always set it.
    uint64_t time_unit_fs;
    union {
        sv4_t packed;
        double real;
        llg_string_t string;
    } value;
} llg_fmt_arg_t;

typedef struct {
    int32_t kind;
    void* ptr;
} llg_display_read_t;

// `kind` of a trigger entry that names no storage: the monitor re-evaluates
// at every settled time slot because an argument reads through a class or
// virtual-interface handle. Other kinds are llg_fmt_kind values.
#define LLG_MONITOR_READ_POLL 100
// A trigger entry whose `ptr` holds the index of a displayed argument that
// only reads simulation time: it prints but triggers no report (SV 21.2.3).
#define LLG_MONITOR_TIME_ARG 101

// ── Collapsed inout nets ──────────────────────────────────────────────────────
//
// An inout port collapses its parent and child nets into ONE simulated net
// (IEEE 1800-2017 §23.3.3.7): every side writes a per-driver slot and readers
// see the wire/tri resolution of all slots. Standalone continuous-assignment
// groups carry per-slot drive-strength endpoints; collapsed inout and wired
// groups carry their per-slot strength endpoints through the same resolver.
// TRI0/TRI1 and SUPPLY0/SUPPLY1 retain their implicit pull/supply source.
// All-Z is produced only when no explicit or implicit source is active;
// equal-strength conflicts resolve according to the net's wired rule.
//
// The struct is a valid file-scope static initializer: driver cells are
// separate `sv4_t` globals whose addresses the codegen wires into `drivers`.
// `drivers`, `strength0` and `strength1` point at exact elaborated-size
// read-only tables emitted with the model. `driver_index` and
// `overlap_scratch` point at exact-size mutable arrays, so range queries do not
// allocate and no fixed driver ceiling exists. The alias list is grown on
// demand; `alias_capacity` tracks its allocation.

typedef struct llg_inertial llg_inertial_t;
llg_inertial_t** llg_fixed_array_inertial(sv4_t*, const void*);
typedef struct llg_net llg_net_t;
typedef struct llg_net_driver_index llg_net_driver_index_t;
typedef struct llg_net_alias_part llg_net_alias_part_t;
typedef struct llg_net_alias llg_net_alias_t;
typedef struct llg_net_alias_ref llg_net_alias_ref_t;
typedef struct llg_net_alias_span llg_net_alias_span_t;

// One intrusive interval-tree node per driver. Generated models provide an
// exact-size mutable array; no node is allocated while a contribution moves.
// Inactive drivers are electrically all-Z and are absent from the tree. A
// selected driver that turns all-Z over exactly its indexed range stays in
// the tree, still active: Z adds no drive, and its node is reused when it
// drives again.
struct llg_net_driver_index {
    uint32_t low;
    uint32_t high;
    uint32_t max_high;
    uint32_t priority;
    int32_t left;
    int32_t right;
    uint8_t active;
};

struct llg_net {
    sv4_t resolved;                       /* what readers/waiters see */
    uint32_t width;
    int8_t is_signed;
    int8_t resolution;
    int32_t n_drivers;
    sv4_t* const* drivers;                /* per-driver contribution cells */
    const uint8_t* strength0;             /* per-driver source drive levels */
    const uint8_t* strength1;
    llg_net_driver_index_t* driver_index; /* exact-size interval-tree nodes */
    int32_t* overlap_scratch;                 /* exact-size query output */
    int32_t index_root;
    int8_t propagation_enabled;
    llg_inertial_t* propagation;
    uint64_t propagation_rise;
    uint64_t propagation_fall;
    uint64_t propagation_turn_off;
    /* Module path destinations only: the path stage keeps one inertial
     * handle per bit (IEEE 1800-2009 30.4); NULL for every other net. */
    llg_inertial_t** propagation_bits;
    /* A net delay schedules the net as one vector through `propagation`,
     * its delay chosen by the new value of the least significant bit
     * (decision S2-D3). A vector net driven in separate parts instead
     * schedules part k, bits [segment_lsb[k], segment_lsb[k + 1]), through
     * segment_records[k]; n_segments is 0 for a net scheduled whole. */
    uint32_t n_segments;
    const uint32_t* segment_lsb;
    llg_inertial_t** segment_records;
    /* 0: no net delay, so a path destination publishes its path-delayed
     * value directly; 1: a constant net delay; 2: a runtime-valued net
     * delay, whose vector updates take the whole-value rule of a delayed
     * continuous assignment instead of the least significant bit (S2-D9). */
    int8_t net_delayed;
    /* The alias parts this net publishes into, grouped by alias (see
     * llg_net_alias_ref); runtime-owned, rebuilt by llg_net_alias_bind. */
    int32_t n_aliases;
    int32_t alias_capacity;
    llg_net_alias_ref_t* aliases;
    /* The group bits each alias entry reads, ordered for ranged
     * publication (llg_net_alias_span); runtime-owned, built on demand and
     * invalidated by every bind. `alias_spans_busy` counts the ranged
     * refreshes walking it. */
    llg_net_alias_span_t* alias_spans;
    int32_t alias_spans_valid;
    int32_t alias_spans_busy;
    /* Optional strength view, emitted only for nets with a strength consumer
     * (`%v`). Each net bit owns one two-state byte: the high nibble is
     * hi + 7 and the low nibble lo + 7, where [lo, hi] is the resolved
     * strength range on the signed scale (-7 = Su0 .. 0 = HiZ .. 7 = Su1).
     * It is published after every resolution, so strength-only changes wake
     * its readers while ordinary value readers stay asleep. */
    sv4_t* strength;
    /* Module paths into this net (IEEE 1800-2009 30.4), bound by
     * llg_module_paths_start. NULL for every net without a specify path, so
     * generated initializers leave it out. A bound net also has
     * propagation_enabled and a per-bit propagation_bits array. */
    struct llg_module_path_dest* path_dest;
    /* Set by llg_net_start_driven: the net holds X on its driven bits until
     * the first write of a driver covering them (T0-D3). Every write resolves
     * the whole net while it is set. */
    int8_t unsettled;
    /* Set by a VPI value put to the net (llg_vpi.c write_target): the put
     * value holds until one of the drivers changes, which then resolves
     * every bit again (IEEE 1800-2009 38.34), not only the bits of the
     * driver that changed. Cleared by llg_net_resolve. */
    int8_t overridden;
    /* 1 + this net's entry in the runtime's deferred-update table while a
     * driver write waits for the end of the region queue drain; 0 otherwise. */
    int32_t deferred_slot;
    /* The leading slots that belong to members of a bit-level alias group
     * (the formal of a merged selected port, a vector split by them): no
     * write targets them, so a group with one source resolves at once, as
     * the source's own net did, instead of deferring like a multi-driver
     * net. A write to one of them sets it to 0. llg_net_layout clears it;
     * the model then sets it from its `llg_net_silent` table. */
    int32_t silent_slots;
    /* For a net with several drivers, one bit per net bit that still holds
     * its start X because no driver covering it has written yet. NULL once
     * every such bit is written, and for every other net. */
    uint64_t* start_pending;
    /* The bits of this net that are nodes of a bidirectional switch network
     * (scheduler/switches.c), bound by llg_switches_start; NULL for every
     * other net, so generated initializers leave it out. */
    struct llg_switch_net* switch_net;
};

/* One contiguous run: view bits [signal_bit, signal_bit + bit_count) map to
 * group bits [group_bit, group_bit + bit_count) of one driver slot. Runs keep
 * declared-view metadata proportional to connected ranges, not bits. */
struct llg_net_alias_part {
    llg_net_t* net;
    int32_t slot;
    uint32_t signal_bit;
    uint32_t group_bit;
    uint32_t bit_count;
};

/* A declared view of resolved net bits. `storage` is the view's own
 * signal storage: it supplies the bits no part covers. A view whose parts
 * cover its whole width has no storage (NULL); `width` and `is_signed` then
 * shape its value. */
struct llg_net_alias {
    sv4_t* storage;
    sv4_t visible;
    uint32_t width;
    int8_t is_signed;
    const llg_net_alias_part_t* parts;
    uint32_t n_parts;
    /* Optional array-cell publication target; borrowed from model storage. */
    sv4_t* publication_target;
};

/* One part of `alias` that a net publishes into. A change of the net
 * rewrites only its own parts of the alias's visible value, so a vector split
 * into one net per bit costs one part per change, not one per bit. `part` is
 * UINT32_MAX for an alias whose parts do not cover its width: it is rebuilt
 * whole from its storage and every part. */
struct llg_net_alias_ref {
    llg_net_alias_t* alias;
    uint32_t part;
};

/* The group bits [low, high] that alias entry `ref` of a net reads (a
 * whole-rebuilt alias reads the hull of its parts on that net). A net keeps
 * them sorted by `low` as an implicit balanced search tree in which `reach`
 * is the highest `high` of each subtree, so a change of a few bits of a wide
 * group shared by many per-bit views refreshes only the views it overlaps. */
struct llg_net_alias_span {
    uint32_t low;
    uint32_t high;
    uint32_t reach;
    int32_t ref;
};

void llg_net_resolve(llg_net_t* net); /* strength-aware resolution, per limb */
/* Startup of a delayed or path-destination net with drivers, after its value
 * was filled with X: its strength view reads StX and, when `resolve` is set,
 * its resolved drivers propagate through its delay, so a driver that never
 * changes still reaches the net (decision S2-D10). A runtime-valued net
 * delay resolves once its updater stored the delay. */
void llg_net_start_unknown(llg_net_t* net, int32_t resolve);
/* Startup of an undelayed net with drivers: the `n_runs` pairs
 * (low bit, bit count) in `runs` are the bits its drivers write. Each holds X
 * (strength StX), the output of drivers that have not evaluated yet (6.7),
 * until the first write of a driver covering it, so a driver whose first
 * value is X makes no time-zero change, also while other drivers of the net
 * have not written (decision T0-D3). */
void llg_net_start_driven(llg_net_t* net, const uint32_t* runs, uint32_t n_runs);
/* Teardown: free the start state llg_net_start_driven left on a net whose
 * drivers did not all write. */
void llg_net_start_release(llg_net_t* net);

/* Generated models describe their nets as shapes shared by every net with
 * the same configuration, plus exact-size pools for the per-driver and
 * per-bit arrays of all nets, instead of one initialized record and array
 * set per net. `llg_net_layout` fills a net's configuration from its shape
 * and takes its arrays from the front of the pools, advancing them; the
 * model calls it once per net, in net order, at every start before any
 * other net service. Runtime state (aliases, strength view, path binding,
 * start and deferred state) is left as it is. `fill` is the start value of
 * the resolved net (0, 1, 2 = X or 3 = Z code of sv4_fill_to) and
 * `driven_runs` the (low bit, bit count) pairs of llg_net_start_driven, or
 * NULL. */
typedef struct llg_net_shape {
    uint32_t width;
    int8_t is_signed;
    int8_t resolution;
    int8_t propagation_enabled;
    int8_t net_delayed;
    uint8_t fill;
    uint8_t path_destination; /* one path-stage record per bit */
    int32_t n_drivers;
    const uint8_t* strength0;
    const uint8_t* strength1;
    uint64_t propagation_rise;
    uint64_t propagation_fall;
    uint64_t propagation_turn_off;
    uint32_t n_segments;
    const uint32_t* segment_lsb;
    const uint32_t* driven_runs;
    uint32_t n_driven_runs;
} llg_net_shape_t;

typedef struct llg_net_pools {
    sv4_t* cells;                         /* one contribution cell per driver */
    sv4_t** driver_slots;                 /* one pointer per driver */
    llg_net_driver_index_t* index_nodes;  /* one node per driver */
    int32_t* overlap_scratch;                 /* one entry per driver */
    llg_inertial_t** path_bits;           /* one per path destination bit */
    llg_inertial_t** segment_records;     /* one per delayed net part */
} llg_net_pools_t;

void llg_net_layout(llg_net_t* net, const llg_net_shape_t* shape,
                    llg_net_pools_t* pools);
void llg_net_write(llg_net_t* net, int32_t idx, sv4_t value);
/* A whole-slot write whose driver drives only the bits `value` does not
 * leave Z: a startup fill of a collapsed-net member or a delayed driver's
 * start value. Other drivers' bits keep their start X (T0-D3). */
void llg_net_write_driven(llg_net_t* net, int32_t idx, sv4_t value);
/* The same start for a driver of bits [lsb, lsb + width of value) only (a
 * narrow delayed contribution to a wider shared group): every bit of `value`
 * is driven, and the slot's other bits stay Z. */
void llg_net_write_driven_part(llg_net_t* net, int32_t idx, sv4_t value, uint32_t lsb);
// Selected writes replace the driver's previous range, so a moving selector
// releases its old contribution to Z. `value` has plan.width bits; reverse is
// true for ascending ordinary part-selects.
void llg_net_write_selected(llg_net_t* net, int32_t idx, sv4_t value,
                            const sv4_select_plan_t* plan, int32_t reverse);
void llg_net_index_reset(llg_net_t* net);
void llg_net_strength_reset(llg_net_t* net); /* startup view, no wakeups */
/* VPI vpiStrengthVal (IEEE 1800-2009 38.15, 38.36.1): the net's strength
 * view as llg_net_t.strength encodes it (the published view, or one
 * computed from the drivers when the net has none) replaces `*out`.
 * llg_net_strength_attach gives a net without a view the caller-owned,
 * empty `view` (initialized now, without wakeups) so that strength-only
 * changes publish; it returns 0 when the net already has a view.
 * llg_net_strength_detach takes such a view back. */
void llg_net_strength_snapshot(llg_net_t* net, sv4_t* out);
int32_t llg_net_strength_attach(llg_net_t* net, sv4_t* view);
void llg_net_strength_detach(llg_net_t* net, sv4_t* view);
void llg_net_alias_bind(llg_net_alias_t* alias);
/* One storage-less view that reads `part.bit_count` consecutive bits of one
 * net from `part.group_bit` (`part.signal_bit` is 0): generated models list
 * every such view as one row of a model-wide constant table instead of
 * emitting its own storage, part array, descriptor and start value. The view
 * is zero (SV4_EMPTY) until llg_net_views_start. */
typedef struct llg_net_view {
    llg_net_alias_t* view;
    llg_net_alias_part_t part;
    int8_t is_signed;
} llg_net_view_t;
/* Configure and bind the `count` views of `rows`, after every net is laid
 * out and started: each view takes its one part from its row (borrowed; the
 * table outlives the model run) and its start value from its net. Rows name
 * distinct views, each bound once, so no duplicate check is made. */
void llg_net_views_start(const llg_net_view_t* rows, size_t count);
/* Teardown: release the visible values of the `count` views of `rows`. */
void llg_net_views_release(const llg_net_view_t* rows, size_t count);
void llg_net_alias_clear(llg_net_t* net); /* release a model net's alias list */
sv4_t llg_net_alias_read(llg_net_alias_t* alias);
void llg_net_alias_write(llg_net_alias_t* alias, sv4_t value);

// ── Bidirectional pass switches (IEEE 1800-2009 28.8, 28.13-28.14, 4.9.5) ────
//
// A node is one bit of one net; a switch joins two nodes. The generated
// tables list the nodes of each connected switch network contiguously and
// stay owned by the model; llg_switches_start binds them until
// llg_rt_cleanup. A tran or rtran is always on; a tranif's state is set by
// llg_switch_control. Every member net then resolves through its network:
// its member bits take the network's value and strength.
typedef struct {
    llg_net_t* net;
    uint32_t bit;
} llg_switch_node_t;

enum {
    // rtran, rtranif0, rtranif1: Table 28-8 strength reduction (28.14).
    LLG_SWITCH_RESISTIVE = 1,
    // tranif0, tranif1, rtranif0, rtranif1: the state follows a control and
    // is unknown until it is first set (llg_switch_control or a direct
    // control).
    LLG_SWITCH_CONTROLLED = 2,
};

typedef struct {
    uint32_t a;
    uint32_t b;
    uint8_t flags;
} llg_switch_t;

void llg_switches_start(const llg_switch_node_t* nodes, uint32_t n_nodes,
                        const llg_switch_t* switches, uint32_t n_switches);
// `state` is the switch's conduction: 1 on, 0 off, x or z unknown (the
// generated expression already inverts a tranif0 control).
void llg_switch_control(uint32_t index, sv4_t state);

// A direct control: switch `sw` follows bit `bit` of the packed storage
// `signal` (1 on, 0 off, or the reverse with `invert`; x and z unknown).
// llg_switch_controls_start binds the table, which stays owned by the model,
// after llg_switches_start; the runtime watches each signal's storage, so
// the controls need no process.
typedef struct {
    sv4_t* signal;
    uint32_t bit;
    uint32_t sw;
    uint8_t invert;
} llg_switch_control_t;

void llg_switch_controls_start(const llg_switch_control_t* controls, uint32_t count);

// The runtime owns each inertial driver and its pending event. The caller's
// initially NULL handle, target and net must persist until cleanup, which
// resets the handle to NULL. Repeated evaluation never suspends the caller.
void llg_inertial_assign(llg_inertial_t** handle, sv4_t* target,
                         sv4_t value, uint64_t rise, uint64_t fall,
                         uint64_t turn_off);
void llg_inertial_net(llg_inertial_t** handle, llg_net_t* net, int32_t slot,
                      sv4_t value, uint64_t rise, uint64_t fall,
                      uint64_t turn_off);
void llg_inertial_selected_assign(llg_inertial_t** handle, sv4_t* target,
                                  sv4_t value, sv4_t mask, uint64_t rise,
                                  uint64_t fall, uint64_t turn_off);
void llg_inertial_selected_net(llg_inertial_t** handle, llg_net_t* net,
                               int32_t slot, sv4_t value, sv4_t mask,
                               uint64_t rise, uint64_t fall,
                               uint64_t turn_off);
// A delayed driver of the contiguous bits `plan` selects of net slot `slot`
// (a narrow contribution to a wider shared group). The record keeps only
// those bits, so scheduling and committing cost the part's width, not the
// group's. Same transition rules as llg_inertial_selected_net.
void llg_inertial_part_net(llg_inertial_t** handle, llg_net_t* net, int32_t slot,
                           sv4_t value, const sv4_select_plan_t* plan, int32_t reverse,
                           uint64_t rise, uint64_t fall, uint64_t turn_off);
// The output of a delayed enable gate: `zero` for strength0-only slot
// `zero_slot` and `one` for strength1-only slot `one_slot`, over the bits
// `plan` selects. One driver schedules both, with the delay of the combined
// output: 0 falls, 1 rises, Z turns off, and X, L and H take the smallest
// delay, whatever the old output was. The net publishes them as one update.
void llg_inertial_enable_net(llg_inertial_t** handle, llg_net_t* net, int32_t zero_slot,
                             int32_t one_slot, sv4_t zero, sv4_t one,
                             const sv4_select_plan_t* plan, int32_t reverse, uint64_t rise,
                             uint64_t fall, uint64_t turn_off);
// Drop the pending update of the driver behind `handle`, and move a
// pending update due later to the current time (no driver or none pending:
// no effect). A vpi_put_value to a delayed sequential UDP (IEEE 1800-2009
// 38.34) drops the transition its instance delay scheduled, wakes the gate
// process and, in a zero-delay call queued after it, makes the update that
// evaluation scheduled due now: the state is published with no delay and
// the evaluation path is unchanged.
void llg_inertial_drop(llg_inertial_t** handle);
void llg_inertial_due_now(llg_inertial_t** handle);

// ── Module path delays ────────────────────────────────────────────────────────

/* Module paths (IEEE 1364-2001 14.2-14.6, IEEE 1800-2009 30.4-30.7).
 * A generated model emits one set per module instance that declares paths.
 * Terminals are storage-bit ranges (bit 0 is the least significant storage
 * bit). `delays` holds scheduler ticks per transition in the order
 * 0->1, 1->0, 0->z, z->1, 1->z, z->0, 0->x, x->1, 1->x, x->0, x->z, z->x and
 * stays writable so back-annotation can replace it; a new value applies to
 * the next scheduled destination transition. `limits`, when set, holds the
 * reject limits then the error limits in the same order (writable too); NULL
 * takes the global percentages of `delays` (llg_module_paths_configure). */
#define LLG_PATH_TRANSITIONS 12

typedef struct llg_module_path {
    uint32_t source;       /* index into the set's sources */
    uint32_t source_lsb;
    uint32_t source_width;
    uint32_t dest_lsb;
    uint32_t dest_width;
    uint8_t full;          /* 1: `*>` every bit to every bit, 0: `=>` */
    uint8_t polarity;      /* 0 unknown, 1 positive, 2 negative (metadata) */
    uint64_t delays[LLG_PATH_TRANSITIONS];
    const char* origin;    /* "file:line:col" of the declaration */
    /* The source edge the path waits for, on the least significant bit of
     * its input terminal: 0 any transition, 1 posedge, 2 negedge, 3 either
     * edge (30.4.3). */
    uint8_t edge;
    /* 1 for an `ifnone` path: it applies only when no other path of its
     * group is active (30.4.4.4). */
    uint8_t ifnone;
    /* 0: unconditional; k: applies while the set's condition k - 1 is true
     * (its least significant bit is 1, x or z, 30.4.4.1). */
    uint32_t condition;
    /* Nonzero for the paths sharing their terminals with an `ifnone` path. */
    uint32_t group;
    uint64_t* limits;      /* NULL or 2 * LLG_PATH_TRANSITIONS ticks */
    /* 1 for an SDF interconnect delay into a load port: each new value of
     * the destination is delayed from the time it arrives (32.4.4). */
    uint8_t interconnect;
} llg_module_path_t;

typedef struct llg_module_path_set llg_module_path_set_t;

/* Style flags of a destination bit (30.7.4). */
#define LLG_PATH_STYLE_ON_DETECT 1u
#define LLG_PATH_STYLE_SHOW_CANCELLED 2u

typedef struct llg_module_path_dest {
    llg_net_t* net;
    llg_module_path_t* paths;
    uint32_t n_paths;
    /* Runtime state, owned between llg_module_paths_start and cleanup. */
    llg_module_path_set_t* set;
    uint64_t* path_stamps; /* per path: latest change of a full source range */
    /* NULL (on-event, no showcancelled) or LLG_PATH_STYLE_* flags per bit
     * from the specify block's declarations. */
    const uint8_t* styles;
} llg_module_path_dest_t;

struct llg_module_path_set {
    const char* scope;     /* hierarchical instance name */
    sv4_t* const* sources; /* borrowed model storage of each source signal */
    uint32_t n_sources;
    llg_module_path_dest_t* dests;
    uint32_t n_dests;
    /* Runtime state, owned between llg_module_paths_start and cleanup. */
    sv4_t* last;           /* per source: value at the last refresh */
    uint64_t** stamps;     /* per source bit: time of its last change */
    llg_module_path_set_t* next;
    /* Generated evaluator of the set's path conditions, read in the
     * instance's scope; it stores condition k in out[k]. NULL without
     * conditions. */
    void (*conditions)(sv4_t* out, void* context);
    uint32_t n_conditions;
    /* Runtime state, owned between llg_module_paths_start and cleanup. */
    sv4_t* condition_values;
    /* Per source bit: time of its last posedge (01, 0x, 0z, x1, z1) and
     * negedge (10, 1x, 1z, x0, z0), kept only when an edge path exists. */
    uint64_t** rise_stamps;
    uint64_t** fall_stamps;
    /* Passed to `conditions`: the instance record of an evaluator shared by
     * every instance of one cell definition, NULL for an evaluator of its
     * own. */
    const void* condition_context;
};

/* Generated models describe module path sets as templates shared by every
 * instance of one cell definition (the rows of every destination, in order,
 * with their delays, limits and styles) plus per-instance references. One
 * template row's `limits` is ignored; `row_limits` holds each row's limit
 * table or NULL. */
typedef struct llg_module_path_template {
    uint32_t n_sources;
    uint32_t n_dests;
    const uint32_t* dest_paths;              /* rows of each destination */
    const uint8_t* const* dest_styles;       /* per destination, or NULL */
    const llg_module_path_t* rows;
    const uint64_t* const* row_limits;       /* per row, or NULL */
    void (*conditions)(sv4_t* out, void* context);
    uint32_t n_conditions;
} llg_module_path_template_t;

/* Per-instance references and the writable tables of all sets, consumed in
 * set order by llg_module_paths_layout. */
typedef struct llg_module_path_pools {
    sv4_t* const* sources;          /* n_sources source storages per set */
    llg_net_t* const* dest_nets;    /* n_dests destination nets per set */
    llg_module_path_dest_t* dests;  /* one per destination */
    llg_module_path_t* rows;        /* one per path row */
    uint64_t* limits;               /* 2 * LLG_PATH_TRANSITIONS per limited row */
} llg_module_path_pools_t;

/* Configure `set` from its template and take its references and tables from
 * the front of the pools, advancing them. The model calls it once per set,
 * in set order, at every start before startup back-annotation and
 * llg_module_paths_start; rows and limits restart from the template. */
void llg_module_paths_layout(llg_module_path_set_t* set, const char* scope,
                             const llg_module_path_template_t* path_template,
                             const void* condition_context,
                             llg_module_path_pools_t* pools);

/* Global pulse controls (30.7.2, 30.7.4): reject and error limits as
 * percentages of each path delay (truncated; defaults 100), and a pulse
 * style (0 on-event, 1 on-detect) and showcancelled setting (0 or 1) that
 * replace every specify-block declaration; -1 keeps the declarations.
 * Called before llg_module_paths_start when a model sets an option. */
void llg_module_paths_configure(uint32_t reject_percent, uint32_t error_percent,
                                int32_t style, int32_t show_cancelled);
/* Bind the set's destination nets and take the current source values as the
 * reference for change detection. Called once per set during model
 * initialization, after net and signal storage exist; the runtime releases
 * the state in llg_rt_cleanup. A source that has not changed since counts as
 * changed at time 0. */
void llg_module_paths_start(llg_module_path_set_t* set);
/* Record the current time for every source bit that changed since the last
 * record. Generated hidden processes call it whenever a source changes. */
void llg_module_path_stamp(llg_module_path_set_t* set);
/* The bound sets, most recently started first, linked through `next`. */
llg_module_path_set_t* llg_module_path_sets(void);

/* System timing checks (IEEE 1364-2001 15, IEEE 1800-2009 31). Kinds: */
#define LLG_TIMING_SETUP 1u
#define LLG_TIMING_HOLD 2u
#define LLG_TIMING_RECOVERY 3u
#define LLG_TIMING_REMOVAL 4u
#define LLG_TIMING_SKEW 5u
#define LLG_TIMING_PERIOD 6u
#define LLG_TIMING_WIDTH 7u
#define LLG_TIMING_NOCHANGE 8u
#define LLG_TIMING_TIMESKEW 9u
#define LLG_TIMING_FULLSKEW 10u
/* Event transition bits (31.5; z counts as x, x<->z is no transition). */
#define LLG_TIMING_EDGE_01 0x01u
#define LLG_TIMING_EDGE_0X 0x02u
#define LLG_TIMING_EDGE_10 0x04u
#define LLG_TIMING_EDGE_1X 0x08u
#define LLG_TIMING_EDGE_X0 0x10u
#define LLG_TIMING_EDGE_X1 0x20u
/* The transitions a delayed signal delays by its rise delay; the others
 * (10, 1x, x0) take its fall delay. */
#define LLG_TIMING_EDGE_RISING \
    (LLG_TIMING_EDGE_01 | LLG_TIMING_EDGE_0X | LLG_TIMING_EDGE_X1)
/* `$timeskew`/`$fullskew` flags (31.4.2, 31.4.3). */
#define LLG_TIMING_EVENT_BASED 0x01u
#define LLG_TIMING_REMAIN_ACTIVE 0x02u
/* A `$setuphold`/`$recrem` row whose settled window cannot report (31.9.1
 * a); set and cleared when an SDF annotation resettles its pair. */
#define LLG_TIMING_DISABLED 0x80u

/* A terminal: `n_bits` bits of the borrowed model storage from `lsb`.
 * `line` is k + 1 when the terminal is the delayed signal of the set's line
 * k (its storage is written by the line), 0 otherwise. */
typedef struct llg_timing_terminal {
    sv4_t* value;
    uint32_t lsb;
    uint32_t n_bits;
    uint32_t line;
} llg_timing_terminal_t;

/* The reference or data event of a check: a change of terminal `terminal`
 * making one of the `edges` transitions on any bit (0: any transition),
 * while conditions `condition` - 1 (the `&&&` condition) and `condition2`
 * - 1 (a `$setuphold`/`$recrem` timestamp or timecheck condition) hold (0:
 * none). A condition holds when its least significant bit is 1, or x or z
 * for a nondeterministic (`==`, `!=`) condition (31.7): bit 0 of
 * `nondeterministic` for `condition`, bit 1 for `condition2`. */
typedef struct llg_timing_event {
    uint32_t terminal;
    uint8_t edges;
    uint8_t nondeterministic;
    uint32_t condition;
    uint32_t condition2;
} llg_timing_event_t;

/* One check. `limit` and `limit2` are design-precision ticks (the `$width`
 * threshold, the `$nochange` start and end offsets, the `$fullskew` second
 * limit) and may be rewritten for back-annotation; call
 * llg_timing_check_limits_changed afterwards while simulating. A negative
 * limit is the second `$nochange` form or a negative `$setuphold`/`$recrem`
 * limit whose delayed signals move the window (31.9). A limit on delayed
 * terminals is adjusted by the delays of the transitions it compares and an
 * adjusted nonnegative limit stops at 0. `notifier` is 0 or the set's
 * notifier k + 1. `text` is the check as reported, with \001 where the
 * reference event time goes, \002 where the data event time goes, and \003
 * and \004 where the current limit and limit2 go (instances whose limits SDF
 * annotation rewrites). */
typedef struct llg_timing_check {
    uint8_t kind;
    uint8_t flags;
    llg_timing_event_t reference;
    llg_timing_event_t data;
    int64_t limit;
    int64_t limit2;
    uint32_t notifier;
    const char* origin;
    const char* text;
    /* Runtime state; 0 is no event (events at time 0 never stamp). The
     * delays are those of the stamped transitions. */
    uint64_t reference_time;
    uint64_t data_time;
    uint64_t trail_time;
    uint64_t reference_delay;
    uint64_t data_delay;
    uint64_t deadline;
    uint8_t open;
    uint8_t state;
    /* Undelayed times of the data events a `$nochange` window decides at
     * its trailing edge. */
    int64_t* window_data;
    uint32_t n_window_data;
    uint32_t window_data_capacity;
} llg_timing_check_t;

typedef struct llg_timing_check_set llg_timing_check_set_t;

/* A pending transition of a delayed signal bit (four-state value). */
typedef struct llg_timing_pending {
    uint64_t time;
    uint32_t bit;
    uint8_t state;
} llg_timing_pending_t;

/* A delayed signal (31.9): terminal `target` follows terminal `source` with
 * transport delays, `rise` for transitions to 1 and from 0 to x or z,
 * `fall` for the others; a new transition of a bit cancels its pending ones
 * that are not earlier. The delayed storage is written through driver slot
 * `slot` of `net`, or as a variable when `net` is NULL. Delays are
 * writable; scheduled transitions keep their times. */
typedef struct llg_timing_line {
    uint32_t source;
    uint32_t target;
    llg_net_t* net;
    int32_t slot;
    uint64_t rise;
    uint64_t fall;
    /* Runtime state, owned between llg_timing_checks_start and cleanup. */
    uint8_t* last;   /* per source bit: 0, 1, 2 = x, 3 = z */
    uint8_t* state;  /* per target bit: the delayed value */
    llg_timing_pending_t* pending;
    uint32_t n_pending;
    uint32_t pending_capacity;
    llg_timing_check_set_t* set;
} llg_timing_line_t;

/* A `$setuphold`/`$recrem` whose limits SDF annotation may rewrite with
 * negative timing checks enabled: `before` (setup, removal) and `after`
 * (hold, recovery) are the limits before settlement; rows `before_row` and
 * `after_row` (-1: none) hold the settled limits and report `text` while a
 * limit stays negative, else their own text. Reference and data name the
 * undelayed terminals and the edges of the check's events. `text` is the
 * combined text of the before row, `text_after` that of the after row; each
 * row holds the other part's limit in limit2. */
typedef struct llg_timing_pair {
    uint32_t reference;
    uint8_t reference_edges;
    uint32_t data;
    uint8_t data_edges;
    int64_t before;
    int64_t after;
    int32_t before_row;
    int32_t after_row;
    const char* text;
    const char* text_after;
    const char* before_text;
    const char* after_text;
} llg_timing_pair_t;

struct llg_timing_check_set {
    const char* scope; /* hierarchical instance name */
    llg_timing_terminal_t* terminals;
    uint32_t n_terminals;
    llg_timing_check_t* checks;
    uint32_t n_checks;
    /* Generated evaluator of the set's event conditions, read in the
     * instance's scope; it stores condition k in out[k]. NULL without
     * conditions. */
    void (*conditions)(sv4_t* out, void* context);
    uint32_t n_conditions;
    /* Notifier variables, toggled by the runtime (31.6). */
    sv4_t* const* notifiers;
    uint32_t n_notifiers;
    llg_timing_line_t* lines;
    uint32_t n_lines;
    /* NULL unless an SDF annotation rewrites combined check limits. */
    llg_timing_pair_t* pairs;
    uint32_t n_pairs;
    /* Runtime state, owned between llg_timing_checks_start and cleanup. */
    uint8_t* last;           /* per terminal bit: 0, 1 or 2 (x or z) */
    uint32_t* offsets;       /* per terminal: its first bit in `last` */
    uint8_t* events;         /* per terminal: transitions of this step */
    uint32_t* readers;       /* checks reading terminal k: readers[reader_first[k] ..] */
    uint32_t* reader_first;
    uint32_t* changed;       /* terminals changed since the last step */
    uint32_t n_changed;
    uint8_t* dirty;          /* per terminal: listed in `changed` */
    uint64_t* candidates;    /* bit per check: read a changed terminal */
    sv4_t* condition_values;
    uint8_t* notify;         /* per notifier: toggle after this step */
    uint8_t queued;
    llg_timing_check_set_t* next;
    llg_timing_check_set_t* dirty_next;
    /* Passed to `conditions`: the instance record of an evaluator shared by
     * every instance of one cell definition, NULL for an evaluator of its
     * own. */
    const void* condition_context;
};

/* Generated models describe timing check sets as templates shared by every
 * instance of one cell definition plus per-instance references, like module
 * path sets. Template terminals leave `value` NULL and template lines leave
 * `net` NULL; the references supply them. */
typedef struct llg_timing_template {
    uint32_t n_terminals;
    const llg_timing_terminal_t* terminals;
    uint32_t n_checks;
    const llg_timing_check_t* checks;
    void (*conditions)(sv4_t* out, void* context);
    uint32_t n_conditions;
    uint32_t n_notifiers;
    uint32_t n_lines;
    const llg_timing_line_t* lines;
} llg_timing_template_t;

/* Per-instance references and the writable tables of all sets, consumed in
 * set order by llg_timing_checks_layout. */
typedef struct llg_timing_pools {
    sv4_t* const* values;          /* per set: terminal storages, then notifiers */
    llg_net_t* const* line_nets;   /* per set: one per line, NULL for a variable */
    llg_timing_terminal_t* terminals;
    llg_timing_check_t* checks;
    llg_timing_line_t* lines;
} llg_timing_pools_t;

/* Configure `set` from its template, `pairs` (NULL unless SDF annotation
 * resettles combined checks) and the front of the pools, advancing them.
 * The model calls it once per set, in set order, at every start before
 * startup back-annotation and llg_timing_checks_start; check limits restart
 * from the template. */
void llg_timing_checks_layout(llg_timing_check_set_t* set, const char* scope,
                              const llg_timing_template_t* checks_template,
                              const void* condition_context,
                              llg_timing_pair_t* pairs, uint32_t n_pairs,
                              llg_timing_pools_t* pools);

/* Turn violation reports on or off (default on); called before
 * llg_timing_checks_start when a model turns them off. */
void llg_timing_checks_configure(int32_t messages);
/* The one-bit two-state variable whose change wakes the generated process
 * that calls llg_timing_checks_run; called before the sets start. */
void llg_timing_checks_doorbell(sv4_t* doorbell);
/* Take the current terminal values as the reference for change detection
 * and watch every terminal. Called once per set during model
 * initialization; the runtime releases the state in llg_rt_cleanup. */
void llg_timing_checks_start(llg_timing_check_set_t* set);
/* Run every set whose terminals changed since its last step: derive the
 * transitions, schedule delayed signals, record timestamps, check the
 * windows of the checks reading a changed terminal and toggle the
 * notifiers of violated checks. */
void llg_timing_checks_run(void);
/* Re-arm the pending timers of a set after its limits were rewritten. */
void llg_timing_check_limits_changed(llg_timing_check_set_t* set);
/* The started sets, most recently started first, linked through `next`. */
llg_timing_check_set_t* llg_timing_check_sets(void);
/* Observer of timing violations (VPI cbTchkViolation): runs for every
 * violation of row `check` of `set`, after the report and before the
 * notifiers of the step toggle, whether messages and notifiers are on or
 * off. Without a hook each violation pays one predictable branch. */
typedef void (*llg_timing_violation_fn)(llg_timing_check_set_t* set,
                                        const llg_timing_check_t* check);
void llg_timing_violation_hook(llg_timing_violation_fn hook);

/* SDF back-annotation (IEEE 1800-2009 32). The model generator reads,
 * resolves and values every `$sdf_annotate` file; an annotation is the
 * resulting list of operations, applied in order when the call executes.
 * Values are design-precision ticks. Kinds: */
#define LLG_SDF_PATH 1u  /* twelve delays and pulse limits of `path` */
#define LLG_SDF_CHECK 2u /* `limit` (or `limit2`) of `check` in `checks` */
#define LLG_SDF_GATE 3u  /* rise, fall and turn-off delays at `gate` */
#define LLG_SDF_PAIR 4u  /* a limit of combined check `index` of `checks` */
#define LLG_SDF_LOAD 5u  /* source entry `index` (0: every source) of `load` */
/* Flags: */
#define LLG_SDF_INCREMENT 1u /* add to the current values (INCREMENT) */
#define LLG_SDF_PERCENT 2u   /* limits in millionths of a percent of the delay */
#define LLG_SDF_SECOND 4u    /* the check's limit2; the pair's later limit */
/* Bits 3-4: how a load combines its sources' delays (INTERCONNECT_MIPD):
 * 0 the largest, 1 the smallest, 2 the average, 3 the last annotated. */
#define LLG_SDF_MIPD_SHIFT 3u
/* A path op whose path has no pulse-limit table first takes the limits the
 * global percentages give its current delays, so new delays leave the
 * limits as they were (VPI vpi_put_delays without pulse values, 38.32). */
#define LLG_SDF_KEEP_LIMITS 32u

/* An interconnect load port bit: the delays of each source entry (entry 0:
 * from every source) and whether it was annotated; `path` is the port net's
 * interconnect path, whose delays combine the annotated entries. */
typedef struct llg_sdf_load {
    llg_module_path_t* path;
    uint64_t* entries; /* n_entries * LLG_PATH_TRANSITIONS */
    uint8_t* annotated;
    uint32_t n_entries;
} llg_sdf_load_t;

/* One operation. Bit t of `delay`, `reject` and `error` marks a value of
 * transition t (path), of rise, fall, turn-off (gate) or of the limit
 * (check); the values start at `first` in the annotation's `values`:
 * delays, then reject limits, then error limits. Bit t of `derive` sets
 * both limits of transition t from the new delay by the global pulse
 * percentages (32.7). */
typedef struct llg_sdf_op {
    uint8_t kind;
    uint8_t flags;
    uint16_t delay;
    uint16_t reject;
    uint16_t error;
    uint16_t derive;
    uint32_t first;
    uint32_t index;
    llg_module_path_t* path;
    llg_timing_check_t* check;
    llg_timing_check_set_t* checks;
    uint64_t* gate;
    llg_sdf_load_t* load;
} llg_sdf_op_t;

typedef struct llg_sdf_annotation {
    const llg_sdf_op_t* ops;
    uint32_t n_ops;
    const int64_t* values;
} llg_sdf_annotation_t;

/* Apply an annotation. Absolute values replace, incremented ones add; a
 * delay or limit never drops below 0, and a path's pulse limits never
 * exceed its delay. Pending events keep their scheduled times; later events
 * use the new values. */
void llg_sdf_apply(const llg_sdf_annotation_t* annotation);
/* The delays a runtime-valued gate of a model generated for VPI
 * applications uses: `slot` (six entries of the gate delay table) holds the
 * rise, fall and turn-off delays in use, then the values its delay
 * expressions had when last evaluated, all UINT64_MAX at start. When the
 * expressions' new values differ from those, they become the delays in use;
 * otherwise a value vpi_put_delays wrote stays (38.32). Returns `slot`. */
const uint64_t* llg_gate_delays_refresh(uint64_t* slot, uint64_t rise, uint64_t fall,
                                        uint64_t turn_off);
/* The interconnect load of bit `bit` of `net`, an input or inout port's own
 * net that no SDF entry annotated: on first use the runtime gives the net an
 * interconnect stage (a path set with one interconnect path and load per
 * bit, all delays 0) and binds it, as model generation does for an SDF
 * interconnect load (VPI module input port delays, IEEE 1800-2009 37.14).
 * NULL for a net that cannot take one: a module path destination, a switch
 * network node or a net other names view. The runtime owns the stage until
 * cleanup. */
llg_sdf_load_t* llg_sdf_port_load(llg_net_t* net, uint32_t bit);
/* The reject and error limits of transition `t` of `path` as the path
 * stage applies them: its limit table, else the global percentages of its
 * delay, never above the delay. */
void llg_module_path_pulse_limits(const llg_module_path_t* path, uint32_t t,
                                  uint64_t* reject, uint64_t* error);
/* 1 when bit `bit` of a path destination has a scheduled update; then its
 * absolute time and four-state value (0, 1, 2 = x, 3 = z) are stored. */
int32_t llg_net_path_pending(const llg_net_t* net, uint32_t bit, uint64_t* time,
                         int32_t* state);
/* Scheduled updates of bit `bit` of a path destination in time order: 1 when
 * update `index` exists (0 is the one llg_net_path_pending reports; later
 * ones exist while a pulse passes or is filtered to x), then its absolute
 * time and four-state value are stored. */
int32_t llg_net_path_event(const llg_net_t* net, uint32_t bit, uint32_t index,
                       uint64_t* time, int32_t* state);

// ── Scheduler ─────────────────────────────────────────────────────────────────

// Registered owners scoped to a process (or the root runtime). Heap cells
// can escape lexical exit; caller-owned cells must not. Completion/cancellation
// drains scopes before coroutine frame/arena storage is reclaimed. End scopes normally
// as soon as their values die, not only during runtime teardown.
// Registering entry points: llg_value_scope_begin*, llg_value_scope_register*,
// llg_ref_scope_begin_owned and llg_native_ref_detached_* are the only calls
// that return with an owner registered on the caller's chain; every other
// runtime call ends what it registers before it returns. The emitter marks a
// lexical region only when it calls one of them (emit_c owned/regions.rs keeps
// the list): a new entry point that leaves an owner registered must be added
// there.
typedef struct llg_proc llg_proc_t;
// Runtime-owned links and payload ownership. Caller-owned nodes are initialized
// by registration, never copied while active, and remain live until scope end.
typedef struct llg_value_scope {
    struct llg_value_scope* next;
    struct llg_value_scope* all_next;
    struct llg_value_scope* all_prev;
    size_t references;
    int32_t active;
    int32_t intrusive;
    llg_proc_t* owner;
    size_t count;
    sv4_t* values;
    void* object;
    void (*destroy_object)(void*);
} llg_value_scope_t;
llg_value_scope_t* llg_value_scope_begin(size_t count);
// The evaluator temporaries of a generated frame: as llg_value_scope_begin,
// for cells that are never a write, NBA, drive, wait, clocking or force
// target, so nothing looks them up by address. They skip the address index
// and, at release, the clocking/change forget.
llg_value_scope_t* llg_value_scope_begin_temporaries(size_t count);
// Register caller-owned empty cells/node without allocating either. Their
// addresses must outlive registration and must not escape lexical scope exit.
// End destroys payloads and removes exact descriptor keys, but never frees the
// node/cells. The same storage may be registered again after end/unwind.
llg_value_scope_t* llg_value_scope_register(llg_value_scope_t* node,
                                          sv4_t* values, size_t count);
// As above for packed frame cells whose addresses, by the emitter's proof,
// reach no retainer and no write that publishes: like the temporaries, they
// skip the address index and, at release, the clocking/change forget.
llg_value_scope_t* llg_value_scope_register_cells(llg_value_scope_t* node,
                                                sv4_t* values, size_t count);
// As above for zero-initialized native payloads. Destructor borrows the payload.
llg_value_scope_t* llg_value_scope_register_object(llg_value_scope_t* node,
    void* object, void (*destroy)(void*));
// The allocated or caller-owned array neither moves nor is replaced while
// registered; generated coroutines rely on this to keep the pointer in a C
// local reloaded from the frame after each resume.
sv4_t* llg_value_scope_values(llg_value_scope_t* scope);
void llg_value_scope_end(llg_value_scope_t* scope);
// Zeroed native storage shares lexical/nonlocal cleanup with packed scopes.
// The destructor borrows the storage; it must not free it, yield or notify HDL.
llg_value_scope_t* llg_value_scope_begin_object(size_t size, void (*destroy)(void*));
/* Private default cells, in a value scope, for a `ref` actual whose index
   selects no leaf (SV 7.4.6): reads see the default, writes stay private. */
llg_string_t* llg_native_ref_detached_string(void);
void** llg_native_ref_detached_handle(void);
double* llg_native_ref_detached_real(void);
void* llg_value_scope_object(llg_value_scope_t* scope);
// A mark borrows the current active-scope head. It is valid until its enclosing
// scope ends. End-since performs lexical return/goto cleanup, excluding mark.
llg_value_scope_t* llg_value_scope_mark(void);
void llg_value_scopes_end_since(llg_value_scope_t* mark);

typedef struct llg_process_handle llg_process_handle_t;
typedef struct llg_semaphore llg_semaphore_t;
typedef struct llg_frame llg_frame_t;
typedef struct llg_activation llg_activation_t;
typedef struct llg_mailbox llg_mailbox_t;
typedef struct { sv4_t* sig; int32_t kind; } llg_event_spec_t;
// One typed storage dependency. Exactly one pointer is non-null; real
// dependencies point directly at the generated double companion. Real
// equality follows the write path's bitwise comparison and never converts
// through packed storage.
typedef struct {
    sv4_t* sig;
    double* real;
    sv4_t* value; /* Optional value behind a change-marker signal. */
    uint32_t lsb;
    uint32_t width; /* Zero selects the whole storage. */
} llg_wait_dependency_t;

// ── Mailboxes (IEEE 1800-2009 §15.4) ────────────────────────────────────────
// Message and destination descriptors are borrowed for one operation. A
// string in a message descriptor is owned by the descriptor until the
// runtime either queues/delivers it or destroys it on a failed try operation;
// packed and handle values are copied by value/identity respectively.
// LLG_MAILBOX_VALUE messages (SIM-017) own a recursive descriptor-backed
// value: records, unpacked arrays and whole queues/dynamic arrays. Their
// copies are deep except for identity handles, exactly as llg_value_t.
enum {
    LLG_MAILBOX_PACKED = 0,
    LLG_MAILBOX_REAL = 1,
    LLG_MAILBOX_STRING = 2,
    LLG_MAILBOX_HANDLE = 3,
    LLG_MAILBOX_UNTYPED = 4,
    LLG_MAILBOX_VALUE = 5,
};

typedef struct {
    int32_t kind;
    // Zero: structural scalar. Otherwise the canonical nominal type (enums,
    // classes) or, for LLG_MAILBOX_VALUE, the model's equivalence class of
    // the aggregate type (SV 6.22.2), decided when the model was generated.
    uint64_t type_id;
    uint32_t width;
    int8_t is_signed;
    int8_t two_state;
    int8_t shortreal;
    // A packed message that is a string literal: a string target matches too.
    int8_t string_literal;
    union {
        sv4_t packed;
        double real;
        llg_string_t string;
        void* handle;
        llg_value_t native;
    } value;
} llg_mailbox_value_t;

typedef struct {
    int32_t kind;
    uint64_t type_id; // as llg_mailbox_value_t.type_id
    uint32_t width;
    int8_t is_signed;
    int8_t two_state;
    int8_t shortreal;
    // Set by llg_mailbox_delivery_target: a blocked get writes this storage
    // when put delivers the message (decision AB-O3).
    int8_t at_delivery;
    llg_ref_t* reference; // optional packed destination descriptor
    // Optional change marker of a handle destination: every write of the
    // destination that changes the handle publishes it (SV 9.4.2), also a
    // write at the put (llg_mailbox_published_target).
    sv4_t* changed;
    union {
        sv4_t* packed;
        double* real;
        llg_string_t* string;
        void** handle;
        llg_value_t* native; // an initialized value of an equivalent type
    } target;
} llg_mailbox_target_t;

llg_mailbox_value_t llg_mailbox_typed_value(llg_mailbox_value_t value, uint64_t type_id);
llg_mailbox_target_t llg_mailbox_typed_target(llg_mailbox_target_t target, uint64_t type_id);
// Marks storage that stays valid while its process waits (static storage or
// the waiting activation's own frame) and publishes no change marker.
llg_mailbox_target_t llg_mailbox_delivery_target(llg_mailbox_target_t target);
// A handle destination whose changes publish `changed` (NULL: storage no
// other process can observe).
llg_mailbox_target_t llg_mailbox_published_target(llg_mailbox_target_t target,
                                                  sv4_t* changed);
llg_mailbox_target_t llg_mailbox_target_ref(llg_ref_t* target);
llg_mailbox_value_t llg_mailbox_value_packed(sv4_t value, uint32_t width,
                                              int32_t is_signed, int32_t two_state);
// A string literal of `width` bits: a two-state unsigned packed message that
// a string variable receives too (decision AB-O4).
llg_mailbox_value_t llg_mailbox_value_string_literal(sv4_t value, uint32_t width);
llg_mailbox_value_t llg_mailbox_value_real(double value, int32_t shortreal);
llg_mailbox_value_t llg_mailbox_value_string(llg_string_t value);
llg_mailbox_value_t llg_mailbox_value_handle(void* value);
llg_mailbox_target_t llg_mailbox_target_packed(sv4_t* target, uint32_t width,
                                                int32_t is_signed, int32_t two_state);
llg_mailbox_target_t llg_mailbox_target_real(double* target, int32_t shortreal);
llg_mailbox_target_t llg_mailbox_target_string(llg_string_t* target);
llg_mailbox_target_t llg_mailbox_target_handle(void** target);
// Deep copy of `value` (borrowed) as a message of aggregate type `type_id`.
llg_mailbox_value_t llg_mailbox_value_native(const llg_value_t* value,
                                             uint64_t type_id);
llg_mailbox_target_t llg_mailbox_target_native(llg_value_t* target,
                                               uint64_t type_id);
llg_mailbox_t* llg_mailbox_new(sv4_t bound, int32_t kind, uint32_t width,
                               int32_t is_signed, int32_t two_state, int32_t shortreal);
// A typed mailbox of an aggregate message type (LLG_MAILBOX_VALUE).
llg_mailbox_t* llg_mailbox_new_value(sv4_t bound, uint64_t type_id);
uint64_t llg_mailbox_num(const llg_mailbox_t* mailbox);
// Change marker of the mailbox's message count for a wait on num(),
// allocated on first use and freed with the mailbox; NULL selects a
// marker that never changes.
sv4_t* llg_mailbox_dependency(llg_mailbox_t* mailbox);
// Blocking put/get are one-shot arms. READY means the transfer completed
// synchronously; SUSPEND means the runtime owns the queued value until
// wake/cancellation; EXIT means a blocking type/null error requested
// LLG_EXIT_COMPLETE.
//
// A blocked get completes in one defined order (SIM-017, AB-O3): when a
// message arrives, the runtime checks its type against the waiter's
// destination, removes it from the queue (a peek copies it) and wakes the
// waiter, so the message belongs to that receiver from the put on. A
// destination marked by llg_mailbox_delivery_target is written then;
// any other destination is held as the waiter's pending delivery and
// written when it resumes, through llg_mailbox_delivery_take with the same
// destination descriptor, so the write always lands in live storage. A
// waiter killed, disabled or torn down before it resumes keeps what it was
// delivered: a pending delivery is dropped with it and never returns to
// the mailbox, so no message is received twice.
llg_co_arm_t llg_arm_mailbox_put_value(llg_proc_t* self,
                                       llg_mailbox_t* mailbox,
                                       llg_mailbox_value_t value);
int32_t llg_mailbox_try_put_value(llg_mailbox_t* mailbox,
                              llg_mailbox_value_t value);
llg_co_arm_t llg_arm_mailbox_get_value(llg_proc_t* self,
                                       llg_mailbox_t* mailbox,
                                       llg_mailbox_target_t target, int32_t peek);
int32_t llg_mailbox_try_get_value(llg_mailbox_t* mailbox,
                              llg_mailbox_target_t target, int32_t peek);
// Called after a blocking get/peek arm: writes a pending delivery (if the
// arm suspended) into `target`. A no-op when the arm completed synchronously.
void llg_mailbox_delivery_take(llg_proc_t* self, llg_mailbox_target_t target);
// Tracing roots for a collector (SIM-018): visit every identity-handle slot
// held by queued messages, blocked putters' messages and pending deliveries.
// Handle-kind messages pass a NULL descriptor (an opaque identity whose
// class the mailbox does not record); value messages are traced through
// llg_value_trace. The callback must not mutate mailbox state.
void llg_mailbox_trace(llg_value_visit_fn visit, void* context);

// Execution regions, in reference-algorithm order. PLI control points are
// explicit even when no public VPI registration has been lowered yet. The
// semantic aliases keep generated Verilog-facing code readable.
typedef enum {
    LLG_REGION_PREPONED = 0,
    LLG_REGION_PREPONED_PLI,
    LLG_REGION_PRE_ACTIVE_PLI,
    LLG_REGION_ACTIVE,
    LLG_REGION_INACTIVE,
    LLG_REGION_PRE_NBA_PLI,
    LLG_REGION_PRE_NBA,
    LLG_REGION_NBA,
    LLG_REGION_POST_NBA,
    LLG_REGION_POST_NBA_PLI,
    LLG_REGION_PRE_OBSERVED_PLI,
    LLG_REGION_PRE_OBSERVED,
    LLG_REGION_OBSERVED,
    LLG_REGION_POST_OBSERVED,
    LLG_REGION_POST_OBSERVED_PLI,
    LLG_REGION_REACTIVE,
    LLG_REGION_RE_INACTIVE,
    LLG_REGION_PRE_RE_NBA_PLI,
    LLG_REGION_PRE_RE_NBA,
    LLG_REGION_RE_NBA,
    LLG_REGION_POST_RE_NBA,
    LLG_REGION_POST_RE_NBA_PLI,
    LLG_REGION_PRE_POSTPONED_PLI,
    LLG_REGION_PRE_POSTPONED,
    LLG_REGION_POSTPONED,
    LLG_REGION_POSTPONED_PLI,
    LLG_REGION_COUNT
} llg_region_t;

#define LLG_REGION_NONBLOCKING_ASSIGN LLG_REGION_NBA
#define LLG_REGION_RE_NONBLOCKING_ASSIGN LLG_REGION_RE_NBA

// The live process registry grows on demand; this constant survives only as
// the standalone runtime self-test's sequential-fork iteration base and must
// not be treated as a concurrency ceiling.
#define LLG_MAX_PROCS 4096

// Stable SystemVerilog process states. The numeric order is the declaration
// order of the LRM `process::state` enum and is part of the generated-model
// ABI: FINISHED=0, RUNNING=1, WAITING=2, SUSPENDED=3, KILLED=4.
enum {
    LLG_PROCESS_FINISHED = 0,
    LLG_PROCESS_RUNNING = 1,
    LLG_PROCESS_WAITING = 2,
    LLG_PROCESS_SUSPENDED = 3,
    LLG_PROCESS_KILLED = 4,
};

// Event kinds used by llg_event_spec_t.
enum {
    LLG_EV_ANY = 0,     // any change
    LLG_EV_POSEDGE = 1, // 0->1, 0->X, X->1
    LLG_EV_NEGEDGE = 2, // 1->0, 1->X, X->0
};

void llg_rt_init(void);
// Initialize the runtime and retain the generated model's argv view for
// `$test$plusargs`/`$value$plusargs`. The runtime never takes ownership of
// `argv`; callers keep it valid for the duration of the simulation.
void llg_rt_init_with_args(int32_t argc, char** argv);
// Initialize a runtime whose scheduler ticks represent `precision_fs`
// femtoseconds. Generated models use this entry point so the default
// `$timeformat` unit is the design precision, while standalone callers retain
// the one-femtosecond default through llg_rt_init().
void llg_rt_init_with_precision(uint64_t precision_fs);
// Combine the generated model's command-line view with its scheduler tick
// precision. The runtime borrows `argv` for the duration of the simulation.
void llg_rt_init_with_args_and_precision(int32_t argc, char** argv,
                                         uint64_t precision_fs);
// Request a scheduler stop after the current process turn returns. Generated
// functions and VPI vpiStop use this deferred form because they cannot suspend
// a stackless coroutine at their own call depth.
void llg_rt_request_stop(int32_t verbosity, const char* location);
// Release all runtime-owned scheduler, coroutine, fork-group, monitor and
// strobe allocations. Call only when no runtime coroutine is executing; init
// and run invoke it automatically. Repeated calls are safe.
void llg_rt_cleanup(void);
// Run until $finish, a deadlock, all processes ending, or a `$stop` whose
// policy is `exit`. The default stop policy is `resume`, which automatically
// resumes the stopped process at the same simulation time so noninteractive
// command-line runs cannot hang waiting for input. An embedding may select
// `exit`, inspect `llg_rt_is_suspended`, call `llg_rt_resume`, and invoke
// `llg_rt_run` again.
void llg_rt_run(void);
// True when the runtime stopped because of a configuration, nonconvergence,
// or other controlled simulation failure.  The result survives cleanup.
int32_t llg_rt_failed(void);
// True when a `$fatal` severity task ran in the last run (IEEE 1800-2009
// 20.9: the run ends with an error code). Unlike llg_rt_failed it does not
// mark the run as a simulator failure; a generated model's exit status is
// nonzero when either holds. The result survives cleanup.
int32_t llg_rt_fatal_severity_ran(void);
// Region currently being drained. During initialization this is PREPONED.
llg_region_t llg_current_region(void);
// Return a stable printable name for diagnostics and callback traces.
const char* llg_region_name(llg_region_t region);
// True for sampling/observation/output regions while the scheduler is running.
int32_t llg_region_is_read_only(void);
// Request scheduler termination from a native callback and return through the
// foreign frame. When a process is current (for example during VPI calltf),
// also set its chain to LLG_EXIT_COMPLETE; the generated native-call boundary
// performs the Terminate check after the callback returns.
void llg_rt_request_finish(void);
// Mark a simulator-generated failure before terminating through a severity task.
void llg_rt_mark_failed(void);
/* The variable whose static initializer is running, when it can reach a
 * deferred statement; NULL otherwise. Generated checks read it before such a
 * statement, and `llg_rt_static_effect` stops the run (SV 13.4.4). The
 * strings are model constants. */
extern const char* llg_static_init_variable;
void llg_rt_static_init_enter(const char* variable, const char* location);
void llg_rt_static_init_leave(void);
void llg_rt_static_effect(const char* what, const char* location,
                          const char* subroutine);
// simulator.index_checks, from LLG_INDEX_CHECKS (`on`, the default, or
// `off`). With the check on, an access some simulators stop the run on, where
// IEEE 1800 gives a result, stops it instead: llg_rt_index_stop reports the
// operation, the current process and `detail`, then ends the run at once
// with status 1, without finals.
int32_t llg_rt_index_checks(void);
void llg_rt_index_stop(const char* operation, const char* detail);
// Make the run that a following fatal severity task ends skip its final
// procedures: some simulator-generated errors stop the run at once, without
// the end-of-simulation work a `$finish` or `$fatal` does.
void llg_rt_skip_finals(void);
// Request normal completion of the current process and scheduler. These
// services set chain.exiting=LLG_EXIT_COMPLETE and return. Coroutine callers
// must immediately use LLG_CO_EXIT_CHECK; plain functions must immediately
// test llg_rt_exiting() and branch to their unwind return label.
void llg_rt_finish(void);
void llg_rt_finish_with_level(int32_t verbosity, const char* location);
// A `$dump*` task of a model generated without waveform dumping (decision
// S47-D16): does nothing but report SIM-024 at the first such call of the
// run, naming `task` and how to turn dumping on. `location` is a message
// site like `llg_rt_finish_with_level`'s.
void llg_rt_wave_ignored(const char* task, const char* location);
// True only while the current process or transient final record has a pending
// COMPLETE/ABANDON exit, or, during static initialization (no current
// process), once the run is finishing. This out-of-line query is for plain
// generated functions and the initialization frame; coroutine code reads its
// chain with LLG_CO_EXIT_CHECK.
int32_t llg_rt_exiting(void);
// llg_rt_exiting() because the run ended, not because the process did.
int32_t llg_rt_run_ended(void);
// The foreign code of a killed process goes on until it returns, and a
// subroutine it calls runs to its end: put the exit of the current process off
// for the call and take it up again. Zero when no exit is pending or the run
// ended.
int32_t llg_rt_exit_put_off(void);
void llg_rt_exit_resume(int32_t exiting);
// Deferred stop for generated functions and vpi_control(vpiStop). Reports the
// stop now and, when called during a scheduler process turn, records a request
// that the scheduler observes immediately after llg_co_run returns and before
// any other process, region, or callback work. No continuation is requeued.
// During static initialization (after init, before the first llg_rt_run) the
// request is held and acted on when llg_rt_run starts, before any process
// runs: under the EXIT policy llg_rt_run then returns suspended. Elsewhere
// outside a process turn (finals, idle embeddings, a suspended scheduler) the
// reported request is ignored with a warning. Coroutine-body `$stop` uses
// llg_arm_stop so it can preserve its exact continuation.
void llg_rt_request_stop(int32_t verbosity, const char* location);
// `$stop` as a deferred assertion action (SV 16.4), which runs as a Reactive
// callback rather than a process turn. Reports the stop and suspends the
// scheduler after the action returns; the remaining matured reports run when
// it resumes. During $finish/final draining it only reports.
void llg_rt_action_stop(int32_t verbosity, const char* location);
// vpi_control(vpiStop/vpiFinish) from any VPI context (SV 38.4: the task runs
// "upon return of the application routine"). A stop inside a process turn is
// the deferred llg_rt_request_stop; inside a region callback it is
// llg_rt_action_stop. Both return 0, reporting nothing, when no running and
// unfinished scheduler can take the request. `verbosity` must be 0..2.
int32_t llg_rt_control_stop(int32_t verbosity);
// vpi_control(vpiStop) from cbEndOfCompile/cbStartOfSimulation, before the
// first llg_rt_run: reports `$stop` at time 0 and, under the EXIT policy,
// suspends so that llg_rt_run returns before any process runs (the RESUME
// policy continues at once). Returns 0 when the scheduler is not initialized
// or is already running, finishing or suspended. `verbosity` must be 0..2.
int32_t llg_rt_control_stop_before_run(int32_t verbosity);
// Report the `$finish` message for `verbosity` (0..2) once and request
// termination like llg_rt_request_finish. Returns 0 when a finish is already
// pending.
int32_t llg_rt_control_finish(int32_t verbosity);
// The time at which the last run ended (the time final procedures see), or
// the current time while the scheduler state is live (running or suspended).
uint64_t llg_rt_end_time(void);

// Value-change watches (VPI cbValueChange). A watch on a published packed or
// real storage address makes every changing publication of that address call
// the installed hook after all runtime consumers ran. Storage without a watch
// pays nothing: publication already finds the address's wait row. Watches
// are counted per address and end with the runtime lifetime (cleanup);
// removing a watch from an earlier lifetime is a no-op.
typedef void (*llg_value_watch_fn)(const void* key);
// True while llg_rt_run drains the scheduler (not during startup, after the
// run ended, while suspended or in final procedures).
int32_t llg_rt_running(void);
// Hook called at the start of every Pre-Active PLI pass (each scheduler
// iteration of a time slot, SV 4.10), with the current region set to
// LLG_REGION_PRE_ACTIVE_PLI so it may queue zero-delay callbacks there.
void llg_time_slot_hook(void (*hook)(void));
void llg_value_watch_hook(llg_value_watch_fn hook);
// A value watch sees each write of `key`'s storage: its publication calls the
// runtime's coverage and disable consumers. A watch at the check sees one
// change per check (T1-D11) and calls the hook then, or at once for a write
// outside a process turn. Add returns 0 for a NULL key.
int32_t llg_value_watch_add(const void* key);
void llg_value_watch_remove(const void* key);
int32_t llg_value_watch_add_at_check(const void* key);
void llg_value_watch_remove_at_check(const void* key);

enum {
    LLG_STOP_POLICY_RESUME = 0,
    LLG_STOP_POLICY_EXIT = 1,
};

// Select how `$stop` behaves when the scheduler reaches the stop point. This
// may be called before `llg_rt_init` or while the runtime is suspended. It
// returns zero for an invalid policy or a running scheduler and one on
// success. `LLG_STOP_POLICY_RESUME` is the default.
int32_t llg_rt_set_stop_policy(int32_t policy);
int32_t llg_rt_stop_policy(void);
// True after a stop with the EXIT policy suspended scheduling. An arm stop
// also retains a process continuation; a deferred stop has no continuation.
// Scheduler state remains live until `llg_rt_resume` or cleanup.
int32_t llg_rt_is_suspended(void);
// Continue after a stopped scheduler. An arm stop queues its continuation at
// the same simulation time; a deferred stop simply resumes scheduler work.
// Returns one when a stop was resumed and zero when none is pending.
int32_t llg_rt_resume(void);
uint64_t llg_time(void);              // current tick count
// Current time rounded to the nearest local unit; exact half units round up.
// The caller applies any result-width conversion (for example, $stime's
// low-32-bit result) after this operation.
/* Physical femtoseconds represented by one scheduler tick. */
uint64_t llg_time_precision_fs(void);
uint64_t llg_time_scaled(uint64_t precision_fs, uint64_t unit_fs);
// Set the design-wide `$timeformat` state. The suffix is consumed by the
// runtime on both success and controlled failure. Arguments are evaluated by
// generated code before this call, in source order.
void llg_timeformat(sv4_t units, sv4_t precision, llg_string_t suffix,
                    sv4_t minimum_field_width);
// Diagnostic count of allocated process objects, including completed fork
// parents retained while detached descendants are still live.
int32_t llg_rt_process_count(void);

// ── IEEE stochastic analysis queues ─────────────────────────────────────────
//
// These queues implement the Verilog stochastic analysis system tasks
// (IEEE 1364-2001 §17.6 / IEEE 1800-2009 §20.16). They are deliberately
// separate from SystemVerilog queue containers: each queue stores a job ID,
// an information ID, and the simulation tick at which the job arrived.
// Integer arguments are checked four-state values; unknown or out-of-range
// values are reported as a controlled runtime failure instead of being
// silently truncated. Output values are written through the ordinary
// procedural-write path so force rules remain consistent with HDL.
enum {
    LLG_Q_OK = 0,
    LLG_Q_FULL = 1,
    LLG_Q_UNKNOWN_ID = 2,
    LLG_Q_EMPTY = 3,
    LLG_Q_BAD_TYPE = 4,
    LLG_Q_BAD_LENGTH = 5,
    LLG_Q_DUPLICATE_ID = 6,
    LLG_Q_NO_MEMORY = 7,
};

void llg_q_initialize(sv4_t q_id, sv4_t q_type, sv4_t max_length,
                      sv4_t* status);
void llg_q_add(sv4_t q_id, sv4_t job_id, sv4_t inform_id, sv4_t* status);
void llg_q_remove(sv4_t q_id, sv4_t* job_id, sv4_t* inform_id,
                  sv4_t* status);
sv4_t llg_q_full(sv4_t q_id, sv4_t* status);
void llg_q_exam(sv4_t q_id, sv4_t stat_code, sv4_t* stat_value,
                sv4_t* status);

// ── Process/object random streams ───────────────────────────────────────────
//
// Every generated process owns one stream. A static process derives from the
// initialization stream of the instance that declares it, in that instance's
// creation order; forked children derive from their parent in branch-creation
// order. A draw mutates only its owning stream. Seeds and range bounds read
// X/Z bits as 0 (2-state `int` formals). Shuffle draws from the calling
// thread's stream.
sv4_t llg_urandom(void);
sv4_t llg_urandom_seed(sv4_t seed);
// Seed variables of `$random` and the `$dist_*` functions (Annex N passes a
// 32-bit seed): the seed is the variable's low min(width, 32) bits,
// zero-extended, and 0 when any of them is X or Z; the merge returns a new
// value shaped like `old` (borrowed) with those bits replaced by `seed` and
// the upper bits kept.
int32_t llg_random_seed_read(sv4_t seed);
sv4_t llg_random_seed_merge(sv4_t old, int32_t seed);
sv4_t llg_urandom_range(sv4_t max, sv4_t min, int32_t has_min);
// `randcase` (IEEE 1800-2009 18.16): picks the index of the item whose share
// of the exact weight sum contains one draw from the calling process stream,
// or -1 (after a warning naming `location`) when every weight is zero. A
// negative signed weight reports an error, ends the run without final
// procedures (the caller must take its exit check) and returns -1. The
// weights are borrowed for the call; `sum_width` is the bit width that holds
// their exact sum and `count` is at least 1.
int32_t llg_randcase_select(const sv4_t* const* weights, size_t count,
                            uint32_t sum_width, const char* location);
// A randsequence production's rule (IEEE 1800-2009 18.17.1): like
// `llg_randcase_select` (X/Z weight bits read as 0, a negative weight ends
// the run without final procedures and returns -1), and the all-zero warning
// names the production.
int32_t llg_randsequence_select(const sv4_t* const* weights, size_t count,
                                uint32_t sum_width, const char* location);
// `rand join` (18.17.5): the index of the next sequence to advance given the
// remaining lengths (unsigned, borrowed) and a ratio in [0, 1], or -1 when
// every length is zero. Draws from the calling process stream.
int32_t llg_randsequence_join_pick(const sv4_t* const* remaining, size_t count,
                                   double ratio);
void llg_process_srandom(sv4_t seed);
llg_string_t llg_process_get_randstate(void);
int32_t llg_process_set_randstate(llg_string_t state);
// Class-object streams. A generated class layout owns the state when the
// model inspects object streams; `llg_object_rng_create` seeds it from the
// creating thread (or only consumes that draw when `object` is NULL). The
// srandom/get/set operations take the object's state. NULL is a null receiver:
// srandom is a no-op, the access having been reported, and the state operations
// address the calling process (S28-D10). set_randstate consumes `state`.
// A model that observes random streams calls this before spawning: static
// processes then seed from their instance's initialization stream (18.14.1)
// instead of the root stream in model spawn order. Reset by llg_rt_cleanup.
void llg_rt_use_instance_random_streams(void);
// Brackets one static handle initializer of the instance `label` names (its
// last component is dropped): objects created inside seed from that
// instance's initialization stream. `label` must outlive the model.
void llg_rng_initializer_scope_begin(const char* label);
void llg_rng_initializer_scope_end(void);
void llg_object_rng_create(llg_rng_state_t* object);
void llg_object_srandom(llg_rng_state_t* object, sv4_t seed);
llg_string_t llg_object_get_randstate(const llg_rng_state_t* object);
void llg_object_set_randstate(llg_rng_state_t* object, llg_string_t state);

// randomize() glue (IEEE 1800-2009 18.6, 18.12; scheduler/randomize.c).
// Values are resized to `width` (zero extension) and passed as 2-state words;
// an X/Z bit marks the input LLG_CR_INPUT_XZ (S29-D1). A leaf whose
// evaluation met a null handle passes `null_dereference` (18.5.12 E).
void llg_cr_set_var_sv4(llg_cr_session_t* s, uint32_t var, sv4_t value, uint32_t width,
                        int32_t active);
void llg_cr_set_leaf_sv4(llg_cr_session_t* s, uint32_t leaf, sv4_t value, uint32_t width,
                         int32_t null_dereference);
// The solved value of an active variable as an independent owner.
sv4_t llg_cr_value_sv4(const llg_cr_session_t* s, uint32_t var, uint32_t width,
                       int8_t is_signed);
// A randc variable's cycle state (rand_cyclic_state_width bits, 2-state)
// in, and its updated state out after a successful solve (S30-D3).
void llg_cr_set_cyclic_sv4(llg_cr_session_t* s, uint32_t var, sv4_t state, uint32_t width);
sv4_t llg_cr_cyclic_sv4(const llg_cr_session_t* s, uint32_t var, uint32_t width);
/* Problems with units (SIM-030): the instance forms of the above. */
void llg_cr_iset_var_sv4(llg_cr_session_t* s, uint32_t inst, uint32_t var, sv4_t value,
                         uint32_t width, int32_t active);
void llg_cr_iset_leaf_sv4(llg_cr_session_t* s, uint32_t inst, uint32_t leaf, sv4_t value,
                          uint32_t width, int32_t null_dereference);
void llg_cr_iset_cyclic_sv4(llg_cr_session_t* s, uint32_t inst, uint32_t var, sv4_t state,
                            uint32_t width);
void llg_cr_set_elem_sv4(llg_cr_session_t* s, uint32_t inst, uint32_t array, uint32_t index,
                         sv4_t value, uint32_t width);
void llg_cr_set_key_sv4(llg_cr_session_t* s, uint32_t inst, uint32_t array, uint32_t index,
                         sv4_t value, uint32_t width);
sv4_t llg_cr_ivalue_sv4(const llg_cr_session_t* s, uint32_t inst, uint32_t var, uint32_t width,
                        int8_t is_signed);
sv4_t llg_cr_icyclic_sv4(const llg_cr_session_t* s, uint32_t inst, uint32_t var, uint32_t width);
sv4_t llg_cr_elem_value_sv4(const llg_cr_session_t* s, uint32_t inst, uint32_t array,
                            uint32_t index, uint32_t width, int8_t is_signed);
// A constraint function's result for the solver (X/Z marks the input).
void llg_cr_set_call_result_sv4(llg_cr_session_t* s, uint32_t call, sv4_t value,
                                uint32_t width);
// The same for call `x` of the expansion, and its argument `arg`.
void llg_cr_xcall_set_result_sv4(llg_cr_session_t* s, uint32_t x, sv4_t value, uint32_t width);
sv4_t llg_cr_xcall_arg_sv4(const llg_cr_session_t* s, uint32_t x, uint32_t arg, uint32_t width,
                           int8_t is_signed);
// One solve step (llg_cr_step) drawing from `stream`, or from the calling
// thread's stream when NULL (S29-D3). Returns 4 while constraint functions
// are ready (LLG_CR_NEED_CALLS); otherwise reports the outcome and returns
// 1 when the caller may commit, 0 after a failure. UNSAT warns; RESOURCE and
// ERROR are run-time errors (exit status 1, S29-D5).
int32_t llg_randomize_step(const llg_cr_problem_t* problem, llg_cr_session_t* s,
                           llg_rng_state_t* stream, const char* site);

// Stable dependency markers used by generated fixed-array and container
// readers. A marker's address remains valid when a resizable container moves
// its backing storage. Bindings are cleared by llg_rt_cleanup.
void llg_dependency_bind(sv4_t* target, sv4_t* dependency);
void llg_dependency_bind_real(double* target, sv4_t* dependency);
// The cells of a dense array that waits name one by one: `count` cells of
// `bytes` each from `cells`.
typedef struct {
    const void* cells;
    uint64_t count;
    uint32_t bytes;
} llg_late_cells_t;
// Waiters on the cells of `arrays` wake after the waiters of the other
// storage a check settles, as they did through per-cell change markers (the
// order of a check's wakes: scheduler readme). The model registers its arrays
// once at start; the runtime keeps their ranges until llg_rt_cleanup.
void llg_cells_settle_late(const llg_late_cells_t* arrays, size_t n);
// The model's static storage: `bytes` from `first`, and `count` objects of
// `bytes` each at the addresses `storage` lists. The model notes every
// extent at start, before its processes run; a storage within their envelope
// finds its wait-source row through a direct link instead of the address
// index (scheduler readme). The runtime keeps the span until llg_rt_cleanup.
void llg_storage_span(const void* first, size_t bytes);
void llg_storage_span_pointers(const void* const* storage, size_t count, size_t bytes);
// Destroy hook (llg_frame_capture_object) of a change marker that a frame
// slot owns: a fork-shared string that a wait observes. It does not free the
// marker's own storage.
void llg_dependency_marker_destroy(void* marker);
void llg_dependency_changed(sv4_t* dependency);
// A handle stored in `*slot` changed from `previous`; `dependency` is its
// change marker. In a process turn or an NBA region the toggle waits for the
// check and is dropped if the slot holds `previous` again (T1-D11); the marker
// and the slot must live until then. Otherwise this is llg_dependency_changed.
void llg_handle_changed(sv4_t* dependency, void* const* slot, void* previous);
// A store changed a native record whose contents marker is `dependency`. In a
// process turn or an NBA region a marker something waits on toggles once, at
// the check, however many stores the turn made (T1-D11); the marker must live
// until then. Otherwise this is llg_dependency_changed. The toggle says only
// that the record changed: a waiter evaluates what it reads again.
void llg_record_changed(sv4_t* dependency);
// `dependency`, or a marker that is never written when it is NULL (an
// activation container no other process can change).
sv4_t* llg_dependency_or_never(sv4_t* dependency);
void llg_dependency_notify(sv4_t* contents, sv4_t* shape, int32_t change);

void llg_display(const char* fmt, ...);  // formatted output followed by a newline
void llg_write(const char* fmt, ...);    // formatted output without a newline
// Typed formatting calls consume packed/string members, but not the argument
// array allocation. Initialize each member as an independent owner.
void llg_display_typed(const char* fmt, llg_fmt_arg_t* args, int32_t n,
                       const char* scope);
void llg_write_typed(const char* fmt, llg_fmt_arg_t* args, int32_t n,
                     const char* scope);
// Format into a newly-owned string. The format value and argument array are
// consumed exactly once, including destruction of every owned packed/string member.
llg_string_t llg_string_format_typed(llg_string_t format, llg_fmt_arg_t* args,
                                     int32_t n, const char* scope);
// A format known only at run time: `binding` is the caller's `%l` text
// (`library.cell`), `defaults` holds one conversion (`%d`, `%s`, ...) per
// argument for those the format does not consume. Literal formats have both
// expanded during lowering.
llg_string_t llg_string_format_bound(llg_string_t format, llg_fmt_arg_t* args,
                                     int32_t n, const char* scope, const char* binding,
                                     const char* defaults);
// Runtime severity tasks use the same typed formatter as display tasks and
// write one source-context diagnostic to stderr. The argument array is
// consumed exactly once, including destruction of owned packed values and strings.
void llg_rt_severity_typed(int32_t severity, const char* fmt, llg_fmt_arg_t* args,
                           int32_t n, const char* scope, const char* location);
// Formats and consumes `args`, requests LLG_EXIT_COMPLETE, and returns. The
// caller must perform the same immediate exit check as after llg_rt_finish.
void llg_rt_fatal_typed(int32_t finish_number, const char* fmt,
                        llg_fmt_arg_t* args, int32_t n,
                        const char* scope, const char* location);
// Counts reset at llg_rt_init and remain available through final-block
// execution. Invalid levels return zero.
uint64_t llg_rt_severity_count(int32_t severity);
// Observer of run-time errors (VPI cbError, IEEE 1800-2009 38.36.3): runs
// after each run-time error or fatal error was reported, before a fatal one
// ends the run. Reports are `$error`/`$fatal` (20.10), failing assertions
// without an action block and the errors the runtime detects itself;
// `message` is the reported text and `location` the source location or
// NULL. Without a hook each report pays one branch.
typedef void (*llg_rt_error_fn)(int32_t fatal, const char* message, const char* location);
void llg_rt_error_hook(llg_rt_error_fn hook);
void llg_rt_note_error(int32_t fatal, const char* message, const char* location);
// A failed handle access (`failure`: a null class handle, SV 8.4) at `site`:
// what the check guards, then optionally the unit separator and the framed
// site (scope, separator, `file:line:col`) the error and the fatal end are
// located at. Reports the error, marks the run failed and ends it like
// $fatal. Quiet while the process is exiting.
LLG_COLD void llg_rt_failed_access(const char* failure, const char* site);
/* `handle`, reported as `failure` at `site` when it is null. */
static inline void* llg_rt_require(void* handle, const char* failure, const char* site) {
    if (LLG_CO_UNLIKELY(!handle)) llg_rt_failed_access(failure, site);
    return handle;
}
// Immediate assertion default-failure and successful-cover callbacks. The
// identity is retained at the call boundary for future per-assertion APIs.
void llg_assertion_failure(int32_t kind, uint64_t identity, const char* label,
                           const char* location);
void llg_assertion_cover(uint64_t identity, const char* label, const char* location);
uint64_t llg_assertion_count(int32_t kind);
uint64_t llg_assertion_vacuous_count(void);
// Records a failure of an immediate assertion whose fail action is
// suppressed by $assertfailoff: the counter changes, nothing is reported.
void llg_assertion_failure_quiet(int32_t kind);
// The control state (LLG_IMMEDIATE_* bits) of a simple immediate assertion
// in `scope`. Emitted only in designs that call an assertion control task.
int32_t llg_immediate_assertion_controls(int32_t kind, const char* label, const char* scope);
// KILL may cancel the current assertion-action process. In that case it sets
// ABANDON, or COMPLETE when program-completion bookkeeping requests finish,
// before returning; generated callers perform an immediate Terminate check.
int32_t llg_assertion_control(int32_t kind, const sv4_t* args, int32_t n_args,
                          const char* const* scopes, int32_t n_scopes);
// Arm a procedural expect (16.18). The caller runs the action block itself
// after it resumes: `has_fail_action` is whether an else arm exists, which
// replaces the default failure report. llg_assertion_expect_outcome then
// returns 0 (ended without a result), 1 (success) or 2 (failure).
int32_t llg_assertion_expect_start(uint64_t identity, int32_t has_fail_action);
int32_t llg_assertion_expect_outcome(uint64_t identity);

// Concurrent assertion callbacks are generated as side-effect-free sampled
// predicates and Reactive-region action processes. The runtime owns the
// attempt queues and never evaluates a property against live NBA state.
typedef int32_t (*llg_concurrent_assertion_predicate_fn)(void* data);
/* Each present action is spawned as a Reactive process through its descriptor.
 * A descriptor is NULL when that action arm is absent. */

// A sequence graph is an owned, finite NFA whose transition delays are
// measured in sampled clock edges.  The graph itself is emitted as static C
// data; the runtime owns only the active token sets.  UINT64_MAX denotes an
// unbounded upper endpoint and UINT32_MAX denotes an epsilon transition.
#define LLG_SEQUENCE_UNBOUNDED UINT64_MAX
#define LLG_SEQUENCE_EPSILON UINT32_MAX
typedef int32_t (*llg_sequence_atom_fn)(uint32_t atom, void* data);
typedef void (*llg_sequence_init_fn)(void* data);
typedef void (*llg_sequence_match_fn)(uint32_t item, void* data);
typedef struct {
    uint32_t from;
    uint32_t to;
    uint64_t min_delay;
    uint64_t max_delay;
    /* Generated model storage owns the pointer. NULL inherits the registered
     * assertion clock; a present pointer identifies this segment's direct
     * sampled clock and `edge`. */
    sv4_t* clock;
    int32_t edge;
    uint32_t atom;
    uint32_t match_start;
    uint32_t match_count;
    uint32_t enter_scope;
    uint32_t exit_scope;
    /* One-based index into the graph's join table; zero means no action. */
    uint32_t enter_join;
    uint32_t exit_join;
} llg_sequence_transition_t;
/* A join forks one thread into each operand at its enter edge and pairs the
 * operand endpoints at the exit edges: AND ends at the later operand
 * endpoint, INTERSECT needs both operands to end on the same clock tick.
 * An operand admitting the empty word counts as matched at the fork for AND. */
#define LLG_SEQUENCE_JOIN_AND 1u
#define LLG_SEQUENCE_JOIN_INTERSECT 2u
typedef struct {
    uint32_t kind;
    uint32_t left_start;
    uint32_t right_start;
    uint8_t left_empty;
    uint8_t right_empty;
} llg_sequence_join_t;
typedef struct {
    uint32_t states;
    uint32_t start;
    uint32_t accept;
    uint32_t transition_count;
    const llg_sequence_transition_t* transitions;
    uint32_t first_match_state_count;
    const uint32_t* first_match_states;
    llg_sequence_atom_fn atom;
    void* data;
    llg_sequence_init_fn init;
    int32_t first_match;
    uint32_t local_count;
    const struct llg_sequence_local* locals;
    uint32_t match_item_count;
    llg_sequence_match_fn match;
    int32_t admits_empty;
    sv4_t* leading_clock;
    int32_t leading_edge;
    uint32_t join_count;
    const llg_sequence_join_t* joins;
} llg_sequence_graph_t;
typedef struct llg_sequence_local {
    uint32_t width;
    int8_t is_signed;
    uint8_t two_state;
    uint64_t declaration;
} llg_sequence_local_t;
/* Match-item callbacks use these helpers to address storage owned by their
 * current sequence attempt. The runtime validates the opaque attempt/slot
 * pair before returning a pointer, so generated callbacks cannot escape the
 * attempt's lifetime. */
int32_t llg_sequence_local_inherited(void* attempt, uint32_t slot);
sv4_t* llg_sequence_local_addr(void* attempt, uint32_t slot);
sv4_t llg_sequence_local_read(void* attempt, uint32_t slot);
void llg_sequence_local_write(sv4_t* target, sv4_t value);
/* A batch is the predicate assertions of one leading clock edge whose first
 * evaluation of each attempt generated chunk functions run in line
 * (compiled per-clock evaluation). Each assertion has a state byte at its
 * position (its place in registration order, counted from 0); a member's
 * holds LLG_ASSERTION_BATCH_EDGE while a leading edge that reached it waits
 * for the Observed region, LLG_ASSERTION_BATCH_OFF while it is disabled and
 * LLG_ASSERTION_BATCH_ATTEMPTS while it has attempts in progress. In the
 * Observed pass after an edge, each chunk function of the batch runs once
 * with the state bytes and returns its vacuous successes. A member whose
 * state is exactly EDGE evaluates in line, its disable iff condition first;
 * a result that is no quiet pass (a failure, a `|=>` attempt that lives
 * on), and a member with EDGE and ATTEMPTS, hand their predicate
 * values to llg_assertion_batch_values, after which the member's attempts
 * go on as those of any predicate assertion, in registration order. Other
 * members are skipped. `values` holds LLG_ASSERTION_BATCH_ANTECEDENT and
 * LLG_ASSERTION_BATCH_CONSEQUENT (the predicate is true) and, for each one
 * evaluated, LLG_ASSERTION_BATCH_ANTECEDENT_READ or
 * LLG_ASSERTION_BATCH_CONSEQUENT_READ.
 *
 * A member whose state is exactly EDGE and whose evaluation is quiet (a
 * vacuous success, a quiet pass, or no attempt while disable iff holds) may
 * settle: its chunk function adds LLG_ASSERTION_BATCH_SETTLED, with
 * LLG_ASSERTION_BATCH_SETTLED_VACUOUS for a vacuous success, and later
 * edges count that outcome without evaluating it. The runtime clears both
 * bits when the outcome may differ: an input row's input changes
 * (llg_assertion_register_inputs), the disable iff condition changes, or
 * any other state bit changes. Only a member whose predicates read nothing
 * but its input rows' inputs settles on a vacuous success or a pass, and
 * the runtime calls no chunk function whose members with EDGE have all
 * settled. */
typedef struct llg_assertion_batch llg_assertion_batch_t;
typedef uint64_t (*llg_assertion_batch_fn)(uint8_t* state);
#define LLG_ASSERTION_BATCH_EDGE 1u
#define LLG_ASSERTION_BATCH_OFF 2u
#define LLG_ASSERTION_BATCH_ATTEMPTS 4u
#define LLG_ASSERTION_BATCH_SETTLED 8u
#define LLG_ASSERTION_BATCH_SETTLED_VACUOUS 16u
#define LLG_ASSERTION_BATCH_SETTLED_BITS                                                    \
    (LLG_ASSERTION_BATCH_SETTLED | LLG_ASSERTION_BATCH_SETTLED_VACUOUS)
#define LLG_ASSERTION_BATCH_ANTECEDENT 1u
#define LLG_ASSERTION_BATCH_CONSEQUENT 2u
#define LLG_ASSERTION_BATCH_ANTECEDENT_READ 4u
#define LLG_ASSERTION_BATCH_CONSEQUENT_READ 8u
void llg_assertion_batch_values(uint32_t position, uint32_t values);
// Queue one deferred immediate-assertion result. The condition result and
// selected action are fixed at statement execution; the runtime matures the
// report in Reactive and owns `frame` until the callback (or teardown).
typedef void (*llg_deferred_assertion_fn)(llg_frame_t* frame);
int32_t llg_deferred_assertion_enabled(int32_t kind, const char* label, const char* scope);
void llg_deferred_assertion_scoped(int32_t kind, int32_t passed, uint64_t identity,
    const char* label, const char* location, const char* scope,
    llg_deferred_assertion_fn action, llg_frame_t* frame);
// `disable` of a deferred assertion cancels its pending reports; `disable`
// of a procedure's outermost scope flushes the executing processes' report
// queues (SV 16.4.4). Emitted before the matching llg_disable_target.
void llg_deferred_assertion_cancel(uint64_t identity);
// Queue a subroutine call attached to a sequence match (IEEE 1800-2009
// 16.11). Its by-value arguments were copied into `frame` when the match
// was evaluated; `call` runs with it in the Reactive region, in match order.
// Takes ownership of `frame`.
void llg_sequence_match_call(llg_deferred_assertion_fn call, llg_frame_t* frame);
void llg_deferred_assertion_flush_scope(uint32_t declaration, uint32_t instance);
void llg_deferred_assertion(int32_t kind, int32_t passed, uint64_t identity,
                            const char* label, const char* location,
                            llg_deferred_assertion_fn action,
                            llg_frame_t* frame);

/* A property program (IEEE 1800-2009 16.12-16.14) is a static node table
 * whose operands index earlier nodes; `root` is evaluated once per attempt.
 * A CALL node names a recursive property instance (16.13.17): it starts the
 * node `first`, which may follow it, when the evaluation reaches it.
 * Node operand fields by kind:
 *   BOOLEAN       first = atom
 *   SEQUENCE      first = sequence graph; STRONG flag
 *   NOT           first = operand
 *   AND/OR/IMPLIES/IFF  first, second = operands
 *   IMPLICATION / FOLLOWED_BY  first = antecedent graph, second = consequent;
 *                 OVERLAPPED for |-> and #-#
 *   IF            first = condition atom, second = then, third = else or NONE;
 *                 with LOCALS, first = a sequence graph whose first transition's
 *                 atom is the condition, read with the node's local variables
 *   NEXTTIME      first = operand, min = tick count; STRONG flag
 *   ALWAYS / EVENTUALLY  first = operand, [min, max] ticks; STRONG flag
 *   UNTIL         first = left, second = right; STRONG, OVERLAPPED (until_with)
 *   ABORT         first = condition atom, second = operand; ACCEPT, SYNC;
 *                 without SYNC, third = the condition atom on current values
 *   CALL          first = node the recursive instance evaluates
 * Atoms read Preponed sampled values, except the current-value atoms of
 * ABORT `third`, checked in Observed after the clock ticks. Ticks are counted on the node's clock:
 * the assertion's leading clock, or with `clock_count` nonzero the entry
 * `clock` of `clocks` (whose entry 0 is the leading clock). A node starts at
 * the nearest tick of its clock at or after the point where its parent
 * starts it, or strictly after it for `|=>`, `#=#` and `nexttime` (16.14.2,
 * F.5.1). */
#define LLG_PROPERTY_BOOLEAN 1u
#define LLG_PROPERTY_SEQUENCE 2u
#define LLG_PROPERTY_NOT 3u
#define LLG_PROPERTY_AND 4u
#define LLG_PROPERTY_OR 5u
#define LLG_PROPERTY_IMPLIES 6u
#define LLG_PROPERTY_IFF 7u
#define LLG_PROPERTY_IMPLICATION 8u
#define LLG_PROPERTY_FOLLOWED_BY 9u
#define LLG_PROPERTY_IF 10u
#define LLG_PROPERTY_NEXTTIME 11u
#define LLG_PROPERTY_ALWAYS 12u
#define LLG_PROPERTY_EVENTUALLY 13u
#define LLG_PROPERTY_UNTIL 14u
#define LLG_PROPERTY_ABORT 15u
#define LLG_PROPERTY_CALL 16u
#define LLG_PROPERTY_STRONG 1u
#define LLG_PROPERTY_OVERLAPPED 2u
#define LLG_PROPERTY_ACCEPT 4u
#define LLG_PROPERTY_SYNC 8u
#define LLG_PROPERTY_LOCALS 16u
#define LLG_PROPERTY_NONE UINT32_MAX
typedef int32_t (*llg_property_atom_fn)(uint32_t atom, void* data);
typedef struct {
    uint32_t kind;
    uint32_t flags;
    uint32_t first;
    uint32_t second;
    uint32_t third;
    uint64_t min;
    uint64_t max;
    uint32_t clock;
} llg_property_node_t;
/* One clock of a multiclocked property program: a signal edge. */
typedef struct {
    sv4_t* signal;
    int32_t edge;
} llg_property_clock_t;
typedef struct {
    uint32_t node_count;
    const llg_property_node_t* nodes;
    uint32_t root;
    uint32_t sequence_count;
    const llg_sequence_graph_t* const* sequences;
    uint32_t atom_count;
    llg_property_atom_fn atom;
    /* Zero for a singly clocked program; otherwise the clocks of every node
     * and sequence transition, the leading clock first. */
    uint32_t clock_count;
    const llg_property_clock_t* clocks;
} llg_property_program_t;

// ── Command-line plusargs ───────────────────────────────────────────────────
//
// Plusargs are the argv entries beginning with '+'. Test queries use literal
// prefix matching after the leading '+'. Value queries accept the standard
// %d/%o/%h/%x/%b/%e/%f/%g/%s conversions (including uppercase and leading-0
// forms); an unmatched query returns zero and leaves its destination unchanged.
// A pattern or format is a byte count: an integral one can hold NUL characters,
// which match nothing.
int32_t llg_test_plusargs(const char* pattern, size_t length);
int32_t llg_value_plusargs_packed(const char* format, size_t format_len, sv4_t* out,
                              uint32_t width, int32_t is_signed, int32_t two_state);
int32_t llg_value_plusargs_real(const char* format, size_t format_len, double* out);
int32_t llg_value_plusargs_string(const char* format, size_t format_len, llg_string_t* out);
// Execute one `$system` command in the generated simulator process. This
// host boundary is disabled unless LLG_ALLOW_SYSTEM is set to 1, true, yes,
// or on. When disabled, the runtime diagnoses the attempted command, marks
// the simulation failed, and returns an all-known -1 status without invoking
// a shell. `has_command == 0` preserves the standard's omitted-argument
// `system(NULL)` query; `has_command == 1` passes the owned command, including
// an explicit empty string, to the host C `system()` function. The returned
// 32-bit signed value is the host C `system()` status; its nonzero encoding is
// platform-specific and is not normalized here. `command` is consumed
// regardless of whether execution is permitted.
sv4_t llg_system(llg_string_t command, int32_t has_command);

// ── Fixed-array streaming selectors ─────────────────────────────────────────
// A runtime `with` selector on a fixed unpacked destination array is resolved
// in the generated translation unit. These helpers expose the container
// selector math without requiring the generated model to include the
// container header. `first`/`second` carry the selector's source-language
// bounds; the returned bit width is the actual selected extent, never the
// index expression's storage width.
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
/* Pack the runtime-selected elements of a fixed unpacked array into one
 * packed value in stream order, using `fallback` (the element's
 * default-uninitialized value) for logical indices outside the bounds. */
sv4_t llg_fixed_stream_source(const sv4_t* values, int64_t declaration_left,
                              int64_t declaration_right, uint32_t element_width,
                              sv4_t fallback, int32_t selector_kind,
                              sv4_t first, sv4_t second);
/* Fixed-array `with` helpers for arrays without model storage, represented
 * by their whole declaration-order image (left declared element in the MSBs).
 * `storage_offset` returns -1 outside the bounds. `image_stream_source`
 * packs the selection like `llg_fixed_stream_source`; `image_stream_scatter`
 * writes the leading selected elements of `segment` into the in-bounds
 * positions of `image`; `image_element_lsb` locates one in-bounds element.
 * Packed operands are borrowed; only `image` is modified. */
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
/* Left-align a runtime-sized stream in a fixed-size bit-stream target; an
 * oversize stream is an error (IEEE 1800-2009 11.4.14). Borrows `value`. */
sv4_t llg_stream_to_fixed(sv4_t value, uint32_t width, int32_t is_signed);
/* Bit-stream cast of a dynamically sized source to a fixed-size type: the
 * sizes must match (IEEE 1800-2009 6.24.3). Borrows `value`. */
sv4_t llg_stream_cast_fixed(sv4_t value, uint32_t width, int32_t is_signed);

// ── File descriptors and output ─────────────────────────────────────────────
// A mode-string fopen returns a bit-31-tagged FD. Preopened FDs 0x80000000,
// 0x80000001 and 0x80000002 name stdin, stdout and stderr. A one-argument
// fopen returns an MCD with bit 31 clear; MCD bit 0 is stdout and other bits
// are independently allocated output channels. Only MCDs may be combined.
// Runtime-owned FILE objects close at cleanup; host standard streams are borrowed.
uint32_t llg_file_descriptor(sv4_t value);
// Consumes the owned path/mode strings; an omitted mode selects write mode.
uint32_t llg_file_open(llg_string_t path, llg_string_t mode, int32_t has_mode);
void llg_file_close(uint32_t descriptor);
int32_t llg_file_flush(uint32_t descriptor, int32_t all);
void llg_file_rewind(uint32_t descriptor);
int64_t llg_file_tell(uint32_t descriptor);
int32_t llg_file_seek(uint32_t descriptor, sv4_t offset, sv4_t operation);
int32_t llg_file_error(uint32_t descriptor, llg_string_t* message);
int32_t llg_file_error_packed(uint32_t descriptor, llg_ref_t* target);
int32_t llg_file_eof(uint32_t descriptor);
void llg_file_display_typed(uint32_t descriptor, const char* fmt,
                            llg_fmt_arg_t* args, int32_t n, const char* scope,
                            int32_t newline);
// VPI multichannel-descriptor services (IEEE 1800-2009 38.24-38.29) over the
// same table, for `llg_vpi.c`. Channel masks select bit 0 (stdout) and the
// `$fopen` MCD channels; a descriptor with bit 31 set is an FD, which only
// `llg_file_name` accepts.
// `llg_file_mcd_open` borrows `path`, returns the open channel already named
// `path` or opens a new one in write mode, and returns 0 on failure; it sets
// `*open_fd` to the FD when the failure is that `path` is open as an FD.
uint32_t llg_file_mcd_open(const char* path, uint32_t* open_fd);
// Closes the selected open channels other than stdout; returns the selected
// channels left unclosed (stdout, channels not open, or the whole FD).
uint32_t llg_file_mcd_close(uint32_t mcd);
// The path a single open channel or FD was opened with ("stdin", "stdout",
// "stderr" for the host streams), borrowed until it closes; NULL otherwise.
const char* llg_file_name(uint32_t descriptor);
// Write `length` bytes to each selected open channel and flush it; returns
// the channels written (`llg_file_mcd_flush`: flushed).
uint32_t llg_file_mcd_write(uint32_t mcd, const char* text, size_t length);
uint32_t llg_file_mcd_flush(uint32_t mcd);

// ── Memory file tasks ────────────────────────────────────────────────────────
// Consume an owned path and read/write a fixed packed memory view. `dims` and
// `strides` describe the remaining unpacked dimensions in declaration order;
// the runtime addresses the first dimension from the file and walks all
// suffix dimensions in row-major order. `origin` and `view_total` select the
// view in the generated array's flat storage.
// `dims` carries the declaration's left/right bounds; start/finish are used
// only when the corresponding flag is non-zero. Radix is 2 for binary and 16
// for hexadecimal files. File syntax accepts whitespace, comments, radix
// digits, and `@` address jumps while preserving four-state X/Z digits.
// Addressing policy is 0 for the Verilog-2001 declaration-order defaults and
// 1 for the SystemVerilog-2009 low-to-high defaults. Explicit start/finish
// bounds are honored in source order for either policy.
// The unsuffixed entry points retain the one-dimensional ABI; generated
// multidimensional calls use the `_view` entry points below.
enum {
    LLG_MEMORY_ADDRESSING_VERILOG_2001 = 0,
    LLG_MEMORY_ADDRESSING_SYSTEMVERILOG_2009 = 1,
};
// `$sreadmemb/$sreadmemh` (IEEE 1800-2009 D.14): the next memory load reads
// `data` (not copied, valid until `llg_memory_text_end`) instead of opening
// the file its `path` names, which then only labels its diagnostics. Bracket
// exactly one load call.
void llg_memory_text_begin(const char* data, size_t length);
void llg_memory_text_end(void);
void llg_memory_read(llg_string_t path, sv4_t* memory, uint64_t total,
                     uint32_t elem_width, int8_t elem_signed, int8_t two_state,
                     const int32_t* dims, int32_t n_dims, sv4_t start, sv4_t finish,
                     int32_t has_start, int32_t has_finish, int32_t addressing_policy,
                     int32_t radix);
void llg_memory_write(llg_string_t path, sv4_t* memory, uint64_t total,
                      uint32_t elem_width, int8_t elem_signed, int8_t two_state,
                      const int32_t* dims, int32_t n_dims, sv4_t start, sv4_t finish,
                      int32_t has_start, int32_t has_finish, int32_t addressing_policy,
                      int32_t radix);
void llg_memory_read_view(llg_string_t path, sv4_t* memory, uint64_t total,
                          uint32_t elem_width, int8_t elem_signed, int8_t two_state,
                          const int32_t* dims, int32_t n_dims,
                          const uint64_t* strides, uint64_t origin,
                          uint64_t view_total, sv4_t start, sv4_t finish,
                          int32_t has_start, int32_t has_finish, int32_t addressing_policy,
                          int32_t radix);
void llg_fixed_memory_read_view(llg_string_t path, llg_fixed_array_t* memory, uint64_t total,
                          uint32_t elem_width, int8_t elem_signed, int8_t two_state,
                          const int32_t* dims, int32_t n_dims,
                          const uint64_t* strides, uint64_t origin,
                          uint64_t view_total, sv4_t start, sv4_t finish,
                          int32_t has_start, int32_t has_finish, int32_t addressing_policy,
                          int32_t radix);
void llg_memory_write_view(llg_string_t path, sv4_t* memory, uint64_t total,
                           uint32_t elem_width, int8_t elem_signed, int8_t two_state,
                           const int32_t* dims, int32_t n_dims,
                           const uint64_t* strides, uint64_t origin,
                           uint64_t view_total, sv4_t start, sv4_t finish,
                           int32_t has_start, int32_t has_finish, int32_t addressing_policy,
                           int32_t radix);
void llg_fixed_memory_write_view(llg_string_t path, llg_fixed_array_t* memory, uint64_t total,
                           uint32_t elem_width, int8_t elem_signed, int8_t two_state,
                           const int32_t* dims, int32_t n_dims,
                           const uint64_t* strides, uint64_t origin,
                           uint64_t view_total, sv4_t start, sv4_t finish,
                           int32_t has_start, int32_t has_finish, int32_t addressing_policy,
                           int32_t radix);

// Image entry points address the packed image of a fixed array without model
// storage: `width` = `total` * `elem_width` bits of `*storage` starting at bit
// `offset`, cell 0 in the most significant bits. A published image is a
// variable's own storage (a whole variable or local, or a constant member of
// one): a load stores each changed word in place, skips every store when
// `llg_ba` would (forced target, read-only region) and publishes the target
// once after the last word. An unpublished image is a lexical copy that the
// generated code stores back after a load; writing it publishes nothing.
typedef struct {
    sv4_t* storage;
    uint32_t offset;
    uint8_t publish;
} llg_memory_image_t;
void llg_image_memory_read_view(llg_string_t path, const llg_memory_image_t* memory,
                          uint64_t total,
                          uint32_t elem_width, int8_t elem_signed, int8_t two_state,
                          const int32_t* dims, int32_t n_dims,
                          const uint64_t* strides, uint64_t origin,
                          uint64_t view_total, sv4_t start, sv4_t finish,
                          int32_t has_start, int32_t has_finish, int32_t addressing_policy,
                          int32_t radix);
void llg_image_memory_write_view(llg_string_t path, const llg_memory_image_t* memory,
                           uint64_t total,
                           uint32_t elem_width, int8_t elem_signed, int8_t two_state,
                           const int32_t* dims, int32_t n_dims,
                           const uint64_t* strides, uint64_t origin,
                           uint64_t view_total, sv4_t start, sv4_t finish,
                           int32_t has_start, int32_t has_finish, int32_t addressing_policy,
                           int32_t radix);

// Container entry points address a dynamic array, queue or fixed-size class
// property in place. With `n_dims` 0 the view is `[0:size-1]` of the current
// size and `total`, `origin` and `view_total` are ignored. With `total` 0 and
// one ascending dimension the view is that slice of the current size, which
// must contain it.
#define LLG_CONTAINER_MEMORY_DECL(name, type)                                        \
    void name(llg_string_t path, type* memory, uint64_t total, uint32_t elem_width,  \
              int8_t elem_signed, int8_t two_state, const int32_t* dims, int32_t n_dims, \
              const uint64_t* strides, uint64_t origin, uint64_t view_total,         \
              sv4_t start, sv4_t finish, int32_t has_start, int32_t has_finish,              \
              int32_t addressing_policy, \
              int32_t radix);
LLG_CONTAINER_MEMORY_DECL(llg_dyn_memory_read_view, struct llg_dyn_array_t)
LLG_CONTAINER_MEMORY_DECL(llg_dyn_memory_write_view, struct llg_dyn_array_t)
LLG_CONTAINER_MEMORY_DECL(llg_queue_memory_read_view, struct llg_queue_t)
LLG_CONTAINER_MEMORY_DECL(llg_queue_memory_write_view, struct llg_queue_t)
// Associative entry points take an integral-index array; only the path,
// element, start/finish, enum and radix arguments apply (IEEE 1800-2009
// 21.4.1, 21.5.3; decisions S27-D15..D17).
LLG_CONTAINER_MEMORY_DECL(llg_assoc_memory_read_view, struct llg_assoc_t)
LLG_CONTAINER_MEMORY_DECL(llg_assoc_memory_write_view, struct llg_assoc_t)
#undef LLG_CONTAINER_MEMORY_DECL

// Row entry points load or dump element `row` of a dynamic array, queue or
// integral-index associative array (`row` is then the key) whose elements are
// fixed arrays of `row_cells` packed words, in place, through the view
// `dims`/`strides`/`origin`/`view_total` inside it. An unknown or missing
// element is an error, except that an associative load creates a missing
// element and a dump of one writes the default value (decisions
// S27-D23, S27-D24). The whole container is not a memory (S27-D22).
#define LLG_ROWS_MEMORY_DECL(name, type)                                                 \
    void name(llg_string_t path, type* memory, sv4_t row, uint64_t row_cells,            \
              uint32_t elem_width, int8_t elem_signed, int8_t two_state,                 \
              const int32_t* dims, int32_t n_dims, const uint64_t* strides, uint64_t origin, \
              uint64_t view_total, sv4_t start, sv4_t finish, int32_t has_start,             \
              int32_t has_finish, int32_t addressing_policy, int32_t radix);
LLG_ROWS_MEMORY_DECL(llg_dyn_rows_memory_read_view, struct llg_dyn_value_array_t)
LLG_ROWS_MEMORY_DECL(llg_dyn_rows_memory_write_view, struct llg_dyn_value_array_t)
LLG_ROWS_MEMORY_DECL(llg_queue_rows_memory_read_view, struct llg_queue_value_array_t)
LLG_ROWS_MEMORY_DECL(llg_queue_rows_memory_write_view, struct llg_queue_value_array_t)
LLG_ROWS_MEMORY_DECL(llg_assoc_rows_memory_read_view, struct llg_assoc_value_t)
LLG_ROWS_MEMORY_DECL(llg_assoc_rows_memory_write_view, struct llg_assoc_value_t)
#undef LLG_ROWS_MEMORY_DECL

// ── File input ─────────────────────────────────────────────────────────────
// Formatted input uses an HDL-aware scanner rather than the host scanf family:
// packed destinations preserve X/Z and arbitrary model widths, while return
// values count successful assignments only.  Target descriptors are borrowed
// for the duration of one call and are never retained by the runtime.
enum {
    LLG_FILE_INPUT_PACKED = 0,
    LLG_FILE_INPUT_REAL = 1,
    LLG_FILE_INPUT_STRING = 2,
};

typedef struct {
    int32_t kind;
    llg_ref_t* packed;
    double* real;
    llg_string_t* string;
    int32_t shortreal;
} llg_file_input_target_t;

int32_t llg_file_getc(uint32_t descriptor);
int32_t llg_file_ungetc(uint32_t descriptor, sv4_t character);
int32_t llg_file_gets(uint32_t descriptor, llg_string_t* target);
int32_t llg_file_gets_packed(uint32_t descriptor, llg_ref_t* target);
int32_t llg_file_scanf(uint32_t descriptor, const char* format,
                   const llg_file_input_target_t* targets, int32_t target_count);
int32_t llg_string_scanf(const char* source, size_t source_length,
                     const char* format,
                     const llg_file_input_target_t* targets, int32_t target_count);
// Scoped forms used by generated models: `scope` is the `%m` text and
// `time_unit_fs` the calling scope's unit for `%t` (21.3.4.3).
int32_t llg_file_scanf_scoped(uint32_t descriptor, const char* format,
                          const llg_file_input_target_t* targets, int32_t target_count,
                          const char* scope, uint64_t time_unit_fs);
int32_t llg_string_scanf_scoped(const char* source, size_t source_length,
                            const char* format,
                            const llg_file_input_target_t* targets, int32_t target_count,
                            const char* scope, uint64_t time_unit_fs);
// The bytes of a borrowed packed scan source or format, leading zero bytes
// dropped; `*unknown` reports X/Z bits, which make the scan return EOF.
llg_string_t llg_scan_text_from_packed(sv4_t value, int32_t* unknown);
int32_t llg_file_read_packed(uint32_t descriptor, llg_ref_t* target);
int32_t llg_file_read_array(uint32_t descriptor, sv4_t* values, uint32_t elem_width,
                        int32_t elem_signed, int32_t elem_two_state, uint64_t total,
                        const int32_t* dimensions, int32_t dimension_count,
                        int32_t has_start, sv4_t start, int32_t has_count, sv4_t count);
int32_t llg_fixed_file_read_array(uint32_t descriptor, llg_fixed_array_t* values, uint32_t elem_width,
                        int32_t elem_signed, int32_t elem_two_state, uint64_t total,
                        const int32_t* dimensions, int32_t dimension_count,
                        int32_t has_start, sv4_t start, int32_t has_count, sv4_t count);
// `$fread` into a whole packed dynamic array or queue: addresses 0..size-1.
struct llg_dyn_array_t;
struct llg_queue_t;
int32_t llg_dyn_file_read(uint32_t descriptor, struct llg_dyn_array_t* array,
                      int32_t has_start, sv4_t start, int32_t has_count, sv4_t count);
int32_t llg_queue_file_read(uint32_t descriptor, struct llg_queue_t* queue,
                        int32_t has_start, sv4_t start, int32_t has_count, sv4_t count);

// ── $monitor / $strobe ────────────────────────────────────────────────────────
//
// A monitor's or strobe's arguments are re-evaluated by generated code through
// `eval`, which writes one owned `llg_fmt_arg_t` per argument into `out`, so
// the runtime reads CURRENT values each time it prints (after the NBA region
// commits, for $strobe). Format strings use the same typed formatter as
// immediate display/write, including `%m`, real, and string conversions.

typedef void (*llg_mon_eval_fn)(sv4_t* out, void* context);
typedef void (*llg_real_eval_fn)(double* out, void* context);
typedef void (*llg_display_eval_fn)(llg_fmt_arg_t* out, void* context);

// Register (or replace) the active $monitor.  `reads` contains the signal
// pointers that trigger re-evaluation; display-only time queries are not
// triggers.  Registration queues a report for the scheduler's settled
// observation point rather than printing immediately.  Only the most recent
// $monitor is active; a new call replaces it.  $fmonitor lists
// (llg_file_monitor_with_typed_reads) are separate entries: any number are
// active at once, none replaces or is replaced by $monitor, and $fclose
// removes a list when its last channel closes.  An invalid or closed
// descriptor registers nothing and sets the $ferror status.  Reports of one
// slot print in registration order, after that slot's strobes.
void llg_monitor_with_reads(const char* fmt, int32_t n, llg_mon_eval_fn eval,
                            sv4_t* const* reads, int32_t n_reads);
// Compatibility entry point for callers without an explicit trigger set.
void llg_monitor(const char* fmt, int32_t n, llg_mon_eval_fn eval);
// Queue a $strobe: prints `fmt` once with the argument values read after the
// NBA region of the current time step commits (unlike $display, which reads
// them when the statement executes). Printing waits for active/inactive/NBA
// iteration to settle, including driver updates triggered by NBAs.
void llg_strobe(const char* fmt, int32_t n, llg_mon_eval_fn eval);
void llg_monitor_with_typed_reads(const char* fmt, int32_t n,
                                  llg_display_eval_fn eval, const char* scope,
                                  const llg_display_read_t* reads, int32_t n_reads);
void llg_strobe_typed(const char* fmt, int32_t n, llg_display_eval_fn eval,
                      const char* scope);
// Writes the storage each resolved trigger of a monitor selects now, one entry
// per trigger. Runs after every evaluation, so a rebound handle moves the
// triggers: the handle's own trigger made the monitor evaluate.
typedef void (*llg_monitor_reads_fn)(llg_display_read_t* out, void* context);
// llg_monitor_with_typed_reads with `n_resolved` triggers `resolve` names and
// the class-method receiver `context`, which the monitor hands to `eval` and
// `resolve` and keeps reachable until it is replaced. `resolve` may be NULL.
void llg_monitor_with_dynamic_reads(const char* fmt, int32_t n,
                                    llg_display_eval_fn eval, const char* scope,
                                    const llg_display_read_t* reads, int32_t n_reads,
                                    llg_monitor_reads_fn resolve, int32_t n_resolved,
                                    void* context);
void llg_file_monitor_with_dynamic_reads(
    uint32_t descriptor, const char* fmt, int32_t n, llg_display_eval_fn eval,
    const char* scope, const llg_display_read_t* reads, int32_t n_reads,
    llg_monitor_reads_fn resolve, int32_t n_resolved, void* context);
// llg_strobe_typed with the class-method receiver `context`, which the strobe
// hands to `eval` and keeps reachable until it reports.
void llg_strobe_with_context(const char* fmt, int32_t n, llg_display_eval_fn eval,
                             const char* scope, void* context);
void llg_file_strobe_with_context(uint32_t descriptor, const char* fmt, int32_t n,
                                  llg_display_eval_fn eval, const char* scope,
                                  void* context);
void llg_file_monitor_with_typed_reads(
    uint32_t descriptor, const char* fmt, int32_t n, llg_display_eval_fn eval,
    const char* scope, const llg_display_read_t* reads, int32_t n_reads);
void llg_file_strobe_typed(uint32_t descriptor, const char* fmt, int32_t n,
                           llg_display_eval_fn eval, const char* scope);
// $monitoron / $monitoroff: set / clear the monitor flag, which only the
// $monitor list observes.  The flag outlives the list (a $monitor issued
// while it is clear stays silent), the last-printed snapshot is kept, and
// enabling queues one report at the next settled observation point even when
// values are unchanged.
void llg_monitor_set(int32_t on);

// Spawn one process. `desc` and its `fn` remain immutable for the process
// lifetime. The runtime co-allocates desc->frame_size bytes immediately after
// the process's chain, initializes the chain, and owns the process/root frame
// until safe reclamation. Generated code initializes frame payload fields at
// their declaration sites; frames themselves are POD and own no cleanup. A
// process function obtains `self` with LLG_CO_OWNER(ch, llg_proc_t); the
// runtime addresses the root as LLG_CO_ROOT(&p->chain). Arena/recursive/large
// callees use `ch->arena` through LLG_CO_ARENA_ENTER/LLG_CO_CALL_ARENA.
// LLG_CO_DEBUG fills fresh root/callee payloads with LLG_CO_POISON_BYTE before
// initialization. Generated sibling overlays are poisoned after lexical owner
// cleanup; retained heap cells and live parent fields are preserved. Poison is
// observable stale-byte data, not a read trap, and adds no release operations.
// `llg_co_desc_t.host_flags` of a process root. LLG_DESC_BLOCKABLE marks a
// process that can still complete (an `initial` procedure); its waits, and
// those of the fork branches and detached processes it starts, make a run with
// no future events a deadlock. Processes without the flag (always*,
// continuous assignments, gates, links, assertions, runtime-owned waiters) wait
// forever by design, so a run that ends with only their waits left is a normal
// end of simulation. The emitter sets it from the owned IR; the scheduler's
// end check is one counter compare.
#define LLG_DESC_BLOCKABLE 1u
// LLG_DESC_PROCEDURAL marks the root of a VPI thread (IEEE 1800-2009 37.40):
// an initial or always procedure, or a fork branch. Only models built with
// a VPI catalog set it; the scheduler reads it only while a VPI application
// watches thread creation.
#define LLG_DESC_PROCEDURAL 2u
llg_proc_t* llg_spawn(const llg_co_desc_t* desc, const char* name);
// Spawn a non-program process directly into an explicit execution region.
// Ordinary initial/always, continuous and link processes use this or
// llg_spawn (ACTIVE). Concurrent-assertion actions also enter through this
// service in Reactive; there is no separate function-pointer spawn ABI.
llg_proc_t* llg_spawn_in_region(const llg_co_desc_t* desc,
                                const char* name, llg_region_t region);
// Spawn in Reactive with a stable elaborated program-instance identity.
// Only initial procedures count toward natural completion; fork descendants
// inherit the origin but never extend the lifetime of their program.
llg_proc_t* llg_spawn_program_in_region(const llg_co_desc_t* desc,
                                         const char* name, llg_region_t region,
                                         uint64_t instance, int32_t is_initial);
// Shared bodies borrow an immutable model-lifetime instance record. Initialize
// its pointer in the root payload before the queued process can run. The offset
// is generated with offsetof and must describe one complete pointer field.
// A shared root frame begins with this head.
typedef struct {
    llg_co_frame_t co;
    const void* instance;
} llg_instance_root_t;
llg_proc_t* llg_spawn_instance_in_region(const llg_co_desc_t* desc,
    const char* name, llg_region_t region, const void* record, size_t record_offset);
llg_proc_t* llg_spawn_program_instance_in_region(const llg_co_desc_t* desc,
    const char* name, llg_region_t region, uint64_t instance, int32_t is_initial,
    const void* record, size_t record_offset);
// Combinational members (scheduler/combinational.c, decision T1-D15): the
// zero-delay continuous assignments, port links, gates and always_comb,
// always_latch and always @* procedures whose evaluation only computes
// stores from what they read. A member is a plain function, not a process:
// the runtime calls it with `describe` NULL to evaluate it once, with
// `temps` its temporaries and `context` the instance record of a body shared
// between instances (else NULL). With `describe` set, the function calls
// llg_comb_describe and returns when that returns nonzero; when it returns
// 0, the function runs the statements an always @* member runs before its
// first wait (statement coverage hits) and returns.
typedef struct llg_comb_describe llg_comb_describe_t;
typedef void (*llg_comb_fn_t)(void* context, sv4_t* temps, llg_comb_describe_t* describe);
// One member, in the order of the model's startup spawns: its function, its
// context, its label (the process name messages use) and its rank, from 1 to
// the highest rank: its level in the logic.
typedef struct {
    llg_comb_fn_t fn;
    const void* context;
    const char* label;
    uint32_t rank;
} llg_comb_member_t;
// The member waits before its first evaluation (always @*).
#define LLG_COMB_WAITS_FIRST 1u
// Report the member being described: its `n` dependencies (the list its
// wait would arm, each with storage that stays put for the whole run), the
// `n_outputs` packed signals it stores through llg_comb_store (output k is
// `outputs[k]`), how many temporaries it uses and its LLG_COMB_* flags.
// Copies everything; returns 1 when the member must return.
LLG_INTERNAL int32_t llg_comb_describe(llg_comb_describe_t* describe,
                                       const llg_wait_dependency_t* deps, int32_t n,
                                       sv4_t* const* outputs, uint32_t n_outputs,
                                       uint32_t temps, uint32_t flags);
// llg_comb_describe with output runs: entry k names `counts[k]` consecutive
// cells from `outputs[k]`, outputs numbered in entry and cell order, so a
// member storing a whole array run names it without a pointer per cell.
LLG_INTERNAL int32_t llg_comb_describe_runs(llg_comb_describe_t* describe,
                                            const llg_wait_dependency_t* deps, int32_t n,
                                            sv4_t* const* outputs, const uint32_t* counts,
                                            uint32_t n_entries, uint32_t temps, uint32_t flags);
// Register the model's members (`members` stays valid for the run) before
// the first startup spawn: each describes itself once.
LLG_INTERNAL void llg_comb_register(const llg_comb_member_t* members, uint32_t count,
                                    uint32_t highest);
// The startup spawns of members `first` to `first + count - 1` (T0-D2): one
// Active event at the position of their spawns starts them all.
LLG_INTERNAL void llg_comb_start(uint32_t first, uint32_t count);
// A member absorbed into a group (execution/fusion.rs): its row and the row
// of the group's root.
typedef struct {
    uint32_t absorbed;
    uint32_t root;
} llg_comb_group_t;
// The `count` absorbed members of the model's groups, by ascending absorbed
// row (`groups` stays valid for the run), registered after
// llg_comb_register. Until the first Active queue of the run has emptied
// every member evaluates alone; from then on what an absorbed member read
// marks its root instead, and a root's evaluation computes the absorbed
// members' values itself (llg_comb_fused).
LLG_INTERNAL void llg_comb_fuse(const llg_comb_group_t* groups, uint32_t count);
// Nonzero once the groups llg_comb_fuse registered evaluate as one: a root
// computes its absorbed members' values in place of reading their outputs.
LLG_INTERNAL extern uint8_t llg_comb_fused;
// A member's blocking store of `value` into its output `output` (`target`,
// as described): a plain store with an inline change test when only members
// observe the signal, else the ordinary write (llg_ba_from).
LLG_INTERNAL void llg_comb_store(sv4_t* target, const sv4_t* value, uint32_t output);
// The same for a narrow value: its words `a`, `b`, of the target's static
// shape, which the target keeps (value/class.h).
LLG_INTERNAL void llg_comb_store_v(sv4_t* target, uint64_t a, uint64_t b, uint32_t output);
// llg_comb_store of the whole value llg_ba_bits_v would store: the `count`
// bits (`a`, `b`) from bit `low` of `target`.
LLG_INTERNAL void llg_comb_store_bits_v(sv4_t* target, int64_t low, uint32_t count, uint64_t a,
                                        uint64_t b, uint32_t output);
// llg_comb_store of `count` consecutive cells from outputs `output` on, cell
// i taking the borrowed `image` bits llg_dense_cells_store gives it.
LLG_INTERNAL void llg_comb_store_cells(sv4_t* cells, uint64_t count, const sv4_t* image,
                                       int64_t left, uint32_t width, int32_t is_signed,
                                       int32_t two_state, uint32_t output);
// The writer of a plain-group store that is no member: it publishes.
#define LLG_COMB_PUBLISH UINT32_MAX
// A driver's store into a plain net group (codegen IrNetGroup::plain: every
// bit has one strong, undelayed driver, so the group has no driver slot):
// `count` bits of a value replace the bits of `net->resolved` from bit `low`,
// and the alias views reading them refresh. `low` may place the bits partly
// or wholly outside the net, and only those inside are stored (IEEE
// 1800-2009 11.5.1); INT64_MIN stores none (an unknown index).
// llg_net_store_bits_v takes a value of 1 to 64 bits as its words `a`, `b`
// (value/class.h); llg_net_store_bits takes `value`, a descriptor of exactly
// `count` bits. `output` is a member's output index of `&net->resolved`,
// whose store takes the plain-store rule as llg_comb_store does, or
// LLG_COMB_PUBLISH. llg_net_store_in_v and llg_net_store_in are the same
// stores of 1 to 64 bits the emitter places wholly inside the net (`low` at
// least 0, `low + count` at most its width), so they apply no window.
LLG_INTERNAL void llg_net_store_bits_v(llg_net_t* net, int64_t low, uint32_t count, uint64_t a,
                                       uint64_t b, uint32_t output);
LLG_INTERNAL void llg_net_store_bits(llg_net_t* net, int64_t low, uint32_t count,
                                     const sv4_t* value, uint32_t output);
LLG_INTERNAL void llg_net_store_in_v(llg_net_t* net, int64_t low, uint32_t count, uint64_t a,
                                     uint64_t b, uint32_t output);
LLG_INTERNAL void llg_net_store_in(llg_net_t* net, int64_t low, uint32_t count,
                                   const sv4_t* value, uint32_t output);
// Current process while the scheduler is inside one llg_co_run call or a
// plain final call; NULL during initialization, scheduler bookkeeping, and
// callbacks without a process. The scheduler sets and clears this around
// every resume and installs a transient process record around each final.
llg_proc_t* llg_current(void);
// Foreign call contexts (ADV-018, llg_dpi_context.c) observe the end of a
// process before its value scopes, activations and frames are released:
// `unwind` is 1 for a killed process, whose suspended DPI chains are
// unwound through the disable protocol, and 0 for one that completed,
// finished the simulation or is torn down, whose chains never resume.
void llg_rt_set_process_end_hook(void (*hook)(llg_proc_t* proc, int32_t unwind));
// VPI time queue (IEEE 1800-2009 37.76): the distinct times after the
// current time at which events are pending, ascending, as a malloc'd array
// the caller frees (NULL when there are none or on allocation failure, with
// `*count` 0). `*current` is set when events of the current time slot
// precede the read-only synchronization point.
uint64_t* llg_rt_pending_times(size_t* count, int32_t* current);
// VPI threads (IEEE 1800-2009 37.40, 38.36.1). A thread is named by its
// registry slot and its per-run process identity, so a stale name never
// reaches a reused slot; nothing pins the process. The hook, set by the VPI
// bridge only while an application needs thread events, receives
// LLG_RT_THREAD_START after a process is registered (procedural roots only),
// LLG_RT_THREAD_END before any registered process's storage is released,
// and LLG_RT_THREAD_ENTER before a turn of a process marked with
// llg_rt_thread_watch_enter.
enum { LLG_RT_THREAD_START = 0, LLG_RT_THREAD_END = 1, LLG_RT_THREAD_ENTER = 2 };
void llg_rt_set_thread_hook(void (*hook)(int32_t slot, uint64_t identity, int32_t event));
// The running process (-1 outside a process turn) and its identity.
int32_t llg_rt_current_thread(uint64_t* identity);
// 1 when (slot, identity) names a live process (registered, neither
// completed nor killed), 2 when that process is also a procedural root.
int32_t llg_rt_thread_live(int32_t slot, uint64_t identity);
// The live fork parent of a live thread; 0 when it has none.
int32_t llg_rt_thread_parent(int32_t slot, uint64_t identity, int32_t* parent_slot,
                         uint64_t* parent_identity);
// The live procedural threads (children of (parent_slot, parent_identity)
// when parent_slot >= 0) in creation order, as malloc'd slot and identity
// arrays the caller frees; returns the count, 0 with NULL arrays when none.
size_t llg_rt_threads(int32_t parent_slot, uint64_t parent_identity, int32_t** slots,
                      uint64_t** identities);
// Mark or clear LLG_RT_THREAD_ENTER delivery for a live thread.
void llg_rt_thread_watch_enter(int32_t slot, uint64_t identity, int32_t on);
// Call `visit` with the registry slot, identity, root descriptor and root
// frame of each live process, in registry order. Only the VPI bridge calls
// it, on demand; the frame is borrowed for the call.
void llg_rt_visit_processes(void (*visit)(void* context, int32_t slot, uint64_t identity,
                                          const llg_co_desc_t* desc, const void* root),
                            void* context);
// Wake the live process (slot, identity) from its wait, as a change of a
// value it waits on would: 2 when it was woken, 1 when it was already due
// to run (or is held suspended), 0 when no such process lives. A VPI put to
// a sequential UDP wakes the instance's gate process this way, so the
// process publishes the new state with no extra wait dependency.
int32_t llg_rt_thread_wake(int32_t slot, uint64_t identity);
// Return the activation frame retained by a process, or NULL for ordinary
// static-storage processes. The returned pointer is borrowed from `self`.
llg_frame_t* llg_proc_frame(llg_proc_t* self);
// Terminate the originating program's initials and descendants. Calls from
// a non-program origin are ignored. When `self` belongs to a program this
// performs cancellation bookkeeping, sets self->chain.exiting to
// LLG_EXIT_ABANDON, and returns for immediate generated-code propagation.
void llg_program_exit(llg_proc_t* self);

// ── Fine-grain process handles (IEEE 1800-2009 §9.7) ─────────────────────────
//
// A handle is a stable identity independent of the coroutine allocation. It
// remains queryable after the process has completed or been killed, until all
// HDL references and outstanding await registrations release it. `self` is a
// borrowed handle; assignment/capture operations retain the value explicitly.
llg_process_handle_t* llg_process_self(llg_proc_t* self);
int32_t llg_process_status(const llg_process_handle_t* handle);
void llg_process_retain(llg_process_handle_t* handle);
void llg_process_release(llg_process_handle_t* handle);
void llg_process_assign(llg_process_handle_t** target,
                        llg_process_handle_t* source);
// Same for a generated evaluation temporary, which may hold a handle in a
// read-only region.
void llg_process_assign_temp(llg_process_handle_t** target,
                             llg_process_handle_t* source);
// Register an automatic process-handle slot before its first assignment. The
// runtime retains the slot's value until the owning process is completed or
// killed, even when the C block that declared the slot has already unwound.
void llg_process_local_register(llg_process_handle_t** slot);
// Pin a handle stored into uncounted handle storage (class properties,
// non-input formals, function results, fork-shared slots): the identity then
// stays valid until runtime cleanup. Idempotent; returns `handle`.
llg_process_handle_t* llg_process_pin(llg_process_handle_t* handle);
// Kill/resume are nonblocking process-control services. Kill sets
// self->chain.exiting to ABANDON when cancellation reaches `self`, or COMPLETE
// when program completion requests finish. Generated code checks immediately.
// Random-stream methods of a process handle (SV 18.14); the target's own
// stream, never the caller's. A null handle is a null object access; a
// terminated target reports an error and the call has no effect.
void llg_process_handle_srandom(llg_process_handle_t* handle, sv4_t seed);
llg_string_t llg_process_handle_get_randstate(llg_process_handle_t* handle);
int32_t llg_process_handle_set_randstate(llg_process_handle_t* handle,
                                     llg_string_t state);
// Kill the target and every descendant, including those whose parent has
// finished (SV 9.7). A finished target stays FINISHED; its live descendants
// end.
void llg_process_kill(llg_proc_t* self, llg_process_handle_t* handle);
void llg_process_resume(llg_proc_t* self, llg_process_handle_t* handle);

// ── Semaphores (IEEE 1800-2009 §15.3) ─────────────────────────────────────────
//
// A semaphore owns its key count and FIFO waiter queue in the runtime.  The
// generated model only holds an opaque pointer; each key-count argument is a
// four-state value so invalid/unknown counts are diagnosed at the boundary.
llg_semaphore_t* llg_semaphore_new(sv4_t key_count);
void llg_semaphore_put(llg_semaphore_t* semaphore, sv4_t key_count);
int32_t llg_semaphore_try_get(llg_semaphore_t* semaphore, sv4_t key_count);

// Tests of a run-time member select's decision tree: whether `index` is known
// and equals (is below) the declared index `key`. Out of line because a select
// site holds one test per element.
int32_t llg_index_eq(sv4_t index, int64_t key);
int32_t llg_index_lt(sv4_t index, int64_t key);

// Nonzero when the run has a finite process step limit; set once by the
// runtime's limit configuration at initialization, never by generated code.
extern int32_t llg_process_steps_limited;
// Cooperative generated-loop interruption point: counts one step of the
// current process when the run has a process step limit. Zero means the loop
// may continue. Nonzero means the process budget was exhausted: the
// diagnostic and failure bookkeeping are complete and chain.exiting is
// ABANDON. A coroutine returns EXIT; a plain function branches to its unwind
// label.
int32_t llg_budget_point(const char* location);
// The check generated code makes at a loop back-edge: without a limit it
// tests one global and makes no call. LLG_CO_DEBUG builds always call, so the
// runtime-service check of an exiting process still runs at every point.
static inline int32_t llg_budget_check(const char* location) {
#ifndef LLG_CO_DEBUG
    if (!LLG_CO_UNLIKELY(llg_process_steps_limited)) return 0;
#endif
    return LLG_CO_UNLIKELY(llg_budget_point(location)) ? 1 : 0;
}
// Report a SystemVerilog unique/unique0/priority branch check. `check` is
// 1=unique, 2=unique0, 3=priority; `matched` counts matching case groups (or
// is zero/one for a conditional); `has_default` suppresses no-match reports.
// Diagnostics are warnings and do not stop simulation; `location`
// (`file:line:col`, or NULL) is their location field.
void llg_unique_priority_check(int32_t check, int32_t matched, int32_t has_default,
                               const char* location);

// ── final blocks ──────────────────────────────────────────────────────────────
//
// `final begin … end` processes (SV 1800-2005 §10.7) run ONCE at the end of
// simulation — after `llg_rt_run` returns on $finish, deadlock, or running
// out of future events.  Generated `main()` registers them via
// `llg_spawn_final` before `llg_rt_run` and calls `llg_rt_run_finals()`
// afterwards.
//
// They run in the state the run ended in (CS-D6): `llg_rt_run` then leaves
// the runtime as it is, processes included, and `llg_rt_run_finals` ends with
// the one `llg_rt_cleanup`. No process of the run executes again.
//
// Finals run SEQUENTIALLY to completion in registration order.  Timing
// controls inside a final are rejected by codegen (LRM §10.7) — fork/join
// included, so a final never suspends and never leaves children behind.
// `$finish` inside a final terminates that final immediately and skips all
// remaining final procedures, as required by LRM §10.7.
// `$time` inside finals reports the time of the last scheduler event.

// Register one final-block function (no coroutine or frame is created here).
// Finals are plain `void fn(void)` calls run with a transient current record.
// Timing, fork and suspendable calls are forbidden in finals.
void llg_spawn_final(void (*fn)(void), const char* name);
// Run every registered final process sequentially and then release the
// runtime.  A no-op when nothing was registered.  Repeated init/run cycles
// reset the registration list.
void llg_rt_run_finals(void);

// ── fork/join ─────────────────────────────────────────────────────────────────
//
// Processes spawn children with `llg_fork`; each child owns a chain and a POD
// root frame co-allocated with its process record. Children are resumed only
// by the scheduler, never inline. A
// `llg_fork_group_t` tracks the children of one `fork` statement:
//
//     llg_fork_group_t* g = llg_fork_group_new(LLG_JOIN);
//     llg_fork(&child_a_desc, "a", g);
//     llg_fork(&child_b_desc, "b", g);
//     LLG_CO_AWAIT(co, ch, n, llg_arm_join(self, g));
//
// `join_none` children are created in source order but become eligible only
// when their parent first suspends or terminates. `llg_arm_wait_fork` suspends
// until every live group of the current process is done (useful after join_none /
// join_any, whose groups outlive the parent's wait). `llg_disable_fork` kills
// all descendants of the current process, including children still pending
// their first execution. Updates they have scheduled commit, except those bound
// to them (S09-D8): an update retains its target and value, not its process.

typedef struct llg_fork_group llg_fork_group_t;

// Join kinds shared with the executable IR's C emission.
enum {
    LLG_JOIN = 0,      // wait for every child
    LLG_JOIN_NONE = 1, // return immediately
    LLG_JOIN_ANY = 2,  // wait for the first child to finish
};

// Create a fork group owned by the current process (registers it on the
// process's live-group list).
llg_fork_group_t* llg_fork_group_new(int32_t join_kind);
// Create a named fork group whose resolved target can be disabled from any
// process in the same elaborated instance. Anonymous groups use the function
// above and carry no disable target.
llg_fork_group_t* llg_fork_group_new_target(int32_t join_kind,
                                            uint32_t declaration,
                                            uint32_t instance);
// Spawn desc->fn as a child of `grp`; the runtime borrows the immutable
// descriptor and name and owns the process/root-frame allocation.
llg_proc_t* llg_fork(const llg_co_desc_t* desc, const char* name,
                     llg_fork_group_t* grp);
// Spawn a child with one retained reference to `frame`. The child releases
// that reference on completion or cancellation; the caller retains ownership
// of its own reference and may release it after this call.
llg_proc_t* llg_fork_with_frame(const llg_co_desc_t* desc,
                                const char* name, llg_fork_group_t* grp,
                                llg_frame_t* frame);
// Spawn an independent process that is not a child of the caller: no fork
// group tracks it, so `wait fork`, `disable fork` and the caller's completion
// or cancellation never observe it. It inherits the caller's program origin
// (without extending that program's lifetime), random state lineage and
// Active/Reactive set, starts in the current time slot, and retains one
// reference to `frame` exactly like llg_fork_with_frame. Used for
// process-evaluated nonblocking event assignments, whose pending update must
// outlive the issuing process like a runtime-owned NBA.
llg_proc_t* llg_spawn_detached_with_frame(const llg_co_desc_t* desc,
                                          const char* name,
                                          llg_frame_t* frame);
// The same, except that the process ends with its issuer like a descendant
// (S09-D8) although `wait fork` does not wait for it: the process-evaluated
// event control of a nonblocking trigger.
llg_proc_t* llg_spawn_bound_with_frame(const llg_co_desc_t* desc,
                                       const char* name,
                                       llg_frame_t* frame);
// Spawn a runtime-owned Active process that belongs to no process: no
// parent, fork group or program origin, so `wait fork`, `disable fork` and
// the end of the calling process or program never observe it. Callable
// from a process or during model initialization. Its random stream is
// derived from the root without drawing from any stream. Retains one
// reference to `frame` like llg_fork_with_frame. Called from a process
// turn, the new process runs its first turn at once, nested in the caller's,
// until it suspends; it returns NULL if that turn ended it. Elsewhere it is
// queued in the Active region.
// Used for the per-instance sampling-event waiter of a covergroup, which
// lives as long as its instance and arms its event inside `new()` (S44-D6).
llg_proc_t* llg_spawn_owned_with_frame(const llg_co_desc_t* desc,
                                       const char* name,
                                       llg_frame_t* frame);
// Create and manage typed activation storage. Slots hold copied values by
// default. Frame-to-frame aliases retain their source frame. Joined fork
// aliases borrow a registered numeric cell in the suspended parent activation;
// model-storage aliases borrow generated static cells. No activation slot
// retains a host stack pointer.
typedef enum {
    LLG_FRAME_PACKED = 0,
    LLG_FRAME_REAL = 1,
    LLG_FRAME_OPAQUE = 2,
    // An owned string value, destroyed when the frame is released.
    LLG_FRAME_STRING = 3,
    // An owned heap object (a container), destroyed and freed when the frame
    // is released.
    LLG_FRAME_OBJECT = 4,
} llg_frame_slot_kind_t;
llg_frame_t* llg_frame_new(size_t slots);
void llg_frame_retain(llg_frame_t* frame);
void llg_frame_release(llg_frame_t* frame);
void llg_frame_capture_value(llg_frame_t* frame, size_t slot, sv4_t value);
void llg_frame_capture_real(llg_frame_t* frame, size_t slot, double value);
// Opaque object identities (including event objects) remain valid until model
// teardown. A joined child may instead borrow a parent coroutine's event handle
// address; the parent must outlive the child, including cancellation cleanup.
void llg_frame_capture_opaque(llg_frame_t* frame, size_t slot, void* value);
// Copy `value` into a string slot owned by the frame.
void llg_frame_capture_string(llg_frame_t* frame, size_t slot,
                              const llg_string_t* value);
// The string cell of a slot (following frame-to-frame aliases); stable for
// the life of the frame.
llg_string_t* llg_frame_string_address(llg_frame_t* frame, size_t slot);
// Allocate a zeroed object of `size` bytes owned by the slot; `destroy` (may
// be NULL) runs on it before it is freed with the frame.
void* llg_frame_capture_object(llg_frame_t* frame, size_t slot, size_t size,
                               void (*destroy)(void*));
// The object of a slot (following frame-to-frame aliases).
void* llg_frame_object_address(llg_frame_t* frame, size_t slot);
// The handle cell of an opaque slot (following frame-to-frame aliases).
void** llg_frame_opaque_address(llg_frame_t* frame, size_t slot);
// The change marker of an opaque handle slot (following frame-to-frame
// aliases): allocated by the first call with `allocate` set (a fork-shared
// handle that a wait can observe) and released with the frame; NULL while
// none was allocated, so stores through other aliases publish nothing.
sv4_t* llg_frame_opaque_marker(llg_frame_t* frame, size_t slot, int32_t allocate);
// The frame that owns a slot's storage (following frame-to-frame aliases), so
// a branch can reach the other slots of a shared environment frame.
llg_frame_t* llg_frame_slot_frame(llg_frame_t* frame, size_t slot);
void llg_frame_alias_value(llg_frame_t* frame, size_t slot, sv4_t* target);
void llg_frame_alias_real(llg_frame_t* frame, size_t slot, double* target);
void llg_frame_alias_slot(llg_frame_t* frame, size_t slot,
                          llg_frame_t* target, size_t target_slot);
llg_frame_slot_kind_t llg_frame_slot_kind(const llg_frame_t* frame,
                                          size_t slot);
// Return the stable numeric cell for a joined child borrowing its enclosing
// activation. The parent must remain suspended until that child completes.
sv4_t* llg_frame_value_address(llg_frame_t* frame, size_t slot);
double* llg_frame_real_address(llg_frame_t* frame, size_t slot);
sv4_t llg_frame_read_value(const llg_frame_t* frame, size_t slot);
void llg_frame_write_value(llg_frame_t* frame, size_t slot, sv4_t value);
double llg_frame_read_real(const llg_frame_t* frame, size_t slot);
void* llg_frame_read_opaque(const llg_frame_t* frame, size_t slot);
void llg_frame_write_real(llg_frame_t* frame, size_t slot, double value);
// Kill every descendant of the current process, including those whose parent
// has finished (SV 9.6.3).
void llg_disable_fork(llg_proc_t* self);

// Named block/task activation registry. Declaration and instance identities
// come from the owned semantic database; textual names never reach this ABI.
llg_activation_t* llg_activation_enter(uint32_t declaration,
                                       uint32_t instance);
void llg_activation_exit(llg_activation_t* activation);
// Exit of the named block that is a fork branch's whole body: when a disable
// ended it, the branch process terminates KILLED rather than FINISHED (SV 9.7).
void llg_activation_exit_terminal(llg_activation_t* activation);
int32_t llg_activation_cancelled(void);
// Disabling an activation that reaches `self` completes cancellation
// bookkeeping, sets LLG_EXIT_ABANDON, and returns for immediate propagation.
// This is the only setter of an activation's `disabled` flag: generated code
// checks llg_activation_cancelled() only after resume points and after
// operations that may reach this call.
void llg_disable_target(llg_proc_t* self, uint32_t declaration,
                        uint32_t instance);
// Observer of `disable` (VPI cbDisable): runs inside llg_disable_target after
// it disabled at least one activation or fork group of (declaration,
// instance), before the disabling process unwinds. Without a hook each
// disable pays one predictable branch.
typedef void (*llg_disable_watch_fn)(uint32_t declaration, uint32_t instance);
void llg_disable_watch_hook(llg_disable_watch_fn hook);

// ── Coroutine arms ───────────────────────────────────────────────────────────
//
// Arms validate and either satisfy or register exactly one blocking request;
// they never resume or visit the scheduler. READY continues in the same turn.
// SUSPEND means the waiter is fully registered and join_none children have
// been released. EXIT means `self->chain.exiting` is already set. Every arm in
// this ABI is one-shot and is emitted with LLG_CO_AWAIT, not AWAIT_RETRY.

// #delay; zero schedules Inactive/Re-Inactive in the same time step.
llg_co_arm_t llg_arm_time(llg_proc_t* self, uint64_t ticks);
// Set the explicit region used by the next signal/dependency wait. Generated
// sensitivity terminators use this to migrate a coroutine across region sets.
void llg_wait_resume_in_region(llg_region_t region);
// Signal/dependency arms copy their descriptor arrays before SUSPEND. Copy
// contract: llg_arm_any copies `sigs`, llg_arm_any_dependencies copies `deps`
// and llg_arm_any_events copies `specs`; none keeps a pointer into them, so
// generated coroutines pass each as a compound literal in the arm call and the
// array need not outlive it. Keep that true when changing these arms.
llg_co_arm_t llg_arm_edge(llg_proc_t* self, sv4_t* sig, int32_t posedge);
// Signal/real dependency wakes preserve reverse wait-registration order within
// each resume region, whose process queue is FIFO. Duplicate addresses retain
// all descriptor checks but create one scheduler membership per waiter/source.
llg_co_arm_t llg_arm_any(llg_proc_t* self, sv4_t** sigs, int32_t n);
llg_co_arm_t llg_arm_any_dependencies(llg_proc_t* self,
                                      const llg_wait_dependency_t* deps,
                                      int32_t n);
llg_co_arm_t llg_arm_any_events(llg_proc_t* self,
                                const llg_event_spec_t* specs, int32_t n);
// Clock domains (scheduler/domains.c, decision T1-D16): the arms of
// llg_arm_edge, llg_arm_any and llg_arm_any_events for the one event control
// of a clock domain member, an `always @(e) s` procedure the model found to
// run as its domain's turn (src/sim/execution/domains.rs); the model emits
// them at that event control only, and no other process calls them. The
// members whose controls arm one list of signals and edges wait as one
// process and run back to back in spawn order when the list fires. A member
// arms once, at its first iteration, and so joins its domain; each turn
// resumes it at that control, and it ends the turn with LLG_CO_SUSPEND_AT of
// the control's resume point instead of arming again. The copy contract
// above holds for them too.
llg_co_arm_t llg_domain_join_edge(llg_proc_t* self, sv4_t* sig, int32_t posedge);
llg_co_arm_t llg_domain_join_any(llg_proc_t* self, sv4_t** sigs, int32_t n);
llg_co_arm_t llg_domain_join_any_events(llg_proc_t* self, const llg_event_spec_t* specs,
                                        int32_t n);
// A member whose idle turns may be skipped (simulator.skip_idle,
// src/sim/execution/domain_skip.rs) names, right before its join, the `n`
// packed or real storages its turn reads or writes, each with storage that
// stays put for the whole run and no change-marker value; a turn runs only
// when one of them changed since the last turn or that turn was not idle.
// Copies everything.
LLG_INTERNAL void llg_domain_skip_reads(llg_proc_t* self, const llg_wait_dependency_t* deps,
                                        int32_t n);
// Before any read set: room for the read sets of `members` members that name
// `entries` storages in all, which the model counts, so that the tables are
// sized once.
LLG_INTERNAL void llg_domain_skip_reserve(uint32_t members, uint32_t entries);
// An implicit or process-evaluated event control's dependency wait: unlike
// llg_arm_any_dependencies (a wait condition's), an occurrence while the
// process is suspended is withheld and resume() resensitizes it (SV 9.7).
llg_co_arm_t llg_arm_event_dependencies(llg_proc_t* self,
                                        const llg_wait_dependency_t* deps,
                                        int32_t n);
// llg_arm_any_dependencies (llg_arm_event_dependencies when `event`) over
// `deps` plus every storage the `ref` descriptors in `refs` name (several for
// an unpacked aggregate or a view into one). Both arrays are copied as for
// llg_arm_any_dependencies.
llg_co_arm_t llg_arm_ref_dependencies(llg_proc_t* self,
                                      const llg_wait_dependency_t* deps, int32_t n,
                                      const llg_ref_t* const* refs, int32_t n_refs,
                                      int32_t event);
// The dependencies of `self`'s last dependency wait in the order they
// changed since it was armed: those whose change woke it, then each other
// one the first time it changed before the process ran. An entry names the
// storage and, for a selected dependency, its offset (else
// LLG_WAIT_CHANGE_WHOLE). The call also makes the next dependency wait of
// `self` record that order, so a loop that calls it before every wait sees
// each wake's order; the entries stay valid until that wait is armed. A
// sequential UDP takes its input changes in this order (IEEE 1800-2009 4.7
// lets it evaluate between any two statements of the writer).
#define LLG_WAIT_CHANGE_WHOLE UINT32_MAX
typedef struct {
    const void* key;
    uint32_t bit;
} llg_wait_change_t;
typedef struct {
    const llg_wait_change_t* changes;
    size_t n;
} llg_wait_changes_t;
// Whether `change` covers the one-bit input `input` (offset `bit` of `key`,
// LLG_WAIT_CHANGE_WHOLE for the whole storage).
static inline int32_t llg_wait_change_is(llg_wait_change_t change,
                                     llg_wait_change_t input) {
    return change.key == input.key &&
           (change.bit == input.bit || change.bit == LLG_WAIT_CHANGE_WHOLE ||
            input.bit == LLG_WAIT_CHANGE_WHOLE);
}
llg_wait_changes_t llg_wait_changes(llg_proc_t* self);
// Mark the next event-control wait of `self` as evaluated by the process: if
// an occurrence was withheld while it was suspended, resume() wakes it with
// llg_wait_refreshed() true so it takes its armed values again instead of
// comparing against values from before the suspension.
void llg_wait_refresh_on_resume(llg_proc_t* self);
// The next expression wait reads each `iff` qualifier at the write that
// produced its event, not at the check that publishes the change (T1-D11,
// AA-D6): an event-list sampled-value clock's gate.
void llg_wait_gate_at_write(llg_proc_t* self);
int32_t llg_wait_refreshed(const llg_proc_t* self);
llg_co_arm_t llg_arm_level(llg_proc_t* self, sv4_t* sig, sv4_t value);

// Synchronization and process-control arms deliver before wake and therefore
// are one-shot. Suspending process/mailbox destinations must be frame fields
// or registered stable storage. Suspending self releases pending join_none
// children; suspending another process returns READY in the caller.
llg_co_arm_t llg_arm_join(llg_proc_t* self, llg_fork_group_t* grp);
llg_co_arm_t llg_arm_wait_fork(llg_proc_t* self);
llg_co_arm_t llg_arm_process_suspend(llg_proc_t* self,
                                     llg_process_handle_t* handle);
llg_co_arm_t llg_arm_process_await(llg_proc_t* self,
                                   llg_process_handle_t* handle);
llg_co_arm_t llg_arm_semaphore_get(llg_proc_t* self,
                                   llg_semaphore_t* semaphore,
                                   sv4_t key_count);
// Coroutine-body `$stop` only. SUSPEND preserves the exact chain continuation
// and queues. Functions and VPI use the non-suspending deferred request.
llg_co_arm_t llg_arm_stop(llg_proc_t* self, int32_t verbosity,
                          const char* location);

// ── Named events ──────────────────────────────────────────────────────────────
//
// A named event (`event ev; -> ev; @(ev);`, LRM 1364-1995 §9.7.3) carries no
// value: it is purely a wakeup channel.  Triggering wakes EVERY process
// currently suspended on the event, in deterministic waiter-table order —
// registration order until earlier partial unlinks (swap-with-last) reorder
// the table; a trigger with no waiters is lost — events are edge-triggered,
// not stateful, so trigger-before-wait never latches.  Each event holds a
// waiter table that grows on demand with checked allocation, so the number of
// concurrent waiters on one event is bounded only by available memory.
//
// The struct is a valid zero initializer: generated models define one global
// per declared event. Ordinary waiters and persistent-trigger waiters are
// separate so a trigger never latches an ordinary `@(event)` control. The
// generation distinguishes a completed runtime from its next initialization,
// so a static generated event cannot retain `.triggered` across runs.
// `llg_event_object_reset` releases the grown tables; generated model
// init/teardown calls it so a static event object cannot leak or retain a
// dangling table across runs.

typedef struct {
    llg_proc_t** waiters;
    int32_t n_waiters;
    size_t waiters_capacity;
    llg_proc_t** triggered_waiters;
    int32_t n_triggered_waiters;
    size_t triggered_waiters_capacity;
    uint64_t triggered_time;
    uint64_t triggered_generation;
    // Monotonic count of triggers in this run. A process that evaluates its
    // own event control compares counts to learn that the event fired while
    // it was parked on a list that also names value sources.
    uint64_t trigger_count;
    int32_t triggered;
    // VPI cbValueChange watches on this object (llg_event_watch_add). The
    // VPI layer owns the count, so llg_event_object_reset keeps it.
    uint32_t vpi_watches;
} llg_event_object_t;

// VPI cbValueChange watches on an event object (IEEE 1800-2009 38.36.1):
// while the count is nonzero, every trigger calls the value-watch hook
// (llg_value_watch_hook) with the object as key after waking its waiters.
// Objects without a watch pay one predictable branch per trigger.
void llg_event_watch_add(llg_event_object_t* ev);
void llg_event_watch_remove(llg_event_object_t* ev);
// Release any grown waiter tables and clear the event state. Safe on a
// zero-initialized object and idempotent.
void llg_event_object_reset(llg_event_object_t* ev);
// A fresh synchronization object for an automatic event declaration. Like
// new event elements of resizable containers it is owned by the scheduler
// until model close, so handles copied out of the activation stay valid.
llg_event_object_t* llg_event_object_new(void);
/* The event of one associative array entry; a missing entry is created with
 * a new event. An invalid key creates nothing and yields null. */
void* llg_assoc_event_entry_integral(llg_assoc_value_t* array, sv4_t key);
void* llg_assoc_event_entry_string(llg_assoc_value_t* array, const void* key,
                                   size_t key_length);

// `object` is an llg_event_object_t*, typed void* so that a `ref` event formal
// bound to a class event property can address the property's void* handle slot
// directly (IrCallArg::EventSlot): the same type on both sides keeps those
// accesses within ISO C's aliasing rules without -fno-strict-aliasing.
typedef struct {
    void* object;
} llg_event_t;

// The live procedural threads suspended on the object named event `event`
// currently refers to, as llg_rt_threads lists them (37.25 detail 1).
size_t llg_rt_event_waiters(const llg_event_t* event, int32_t** slots, uint64_t** identities);
// The live procedural threads suspended in a get, peek or put of the mailbox
// `resource`, or in a get of the semaphore `resource` (37.29 detail 3).
size_t llg_rt_resource_waiters(const void* resource, int32_t** slots, uint64_t** identities);

// Resolve a fixed unpacked event-array select using declaration-order
// flattening. Unknown/out-of-range indices resolve to a null handle, which
// preserves the ordinary null-event trigger/wait behavior.
llg_event_t* llg_event_array_select(llg_event_t* const* elements,
                                     uint64_t total,
                                     const int32_t* left,
                                     const int32_t* right,
                                     const sv4_t* indices,
                                     int32_t n);

// Assigning a handle changes only the future object resolved by the target;
// waiter registrations already attached to the previous object are retained.
void llg_event_assign(llg_event_t* target, const llg_event_t* source);
void llg_event_assign_null(llg_event_t* target);

// Wake every current waiter of `ev` and clear its waiter list.
/* Internal clocking-block publication, not an ordinary HDL trigger. */
int32_t llg_clocking_event_observed(llg_event_t* event);
void llg_event_trigger(llg_event_t* ev);
// Return whether the synchronization object was triggered in the current
// simulation time slot. A null handle is never triggered.
int32_t llg_event_triggered(const llg_event_t* ev);
// The object of an event that a wait starts on. A null event reports a null
// event access, ends the simulation and returns NULL.
llg_event_object_t* llg_event_waited_object(const llg_event_t* ev);
// Number of triggers of `object` since the runtime was initialized; zero of
// null. Read-only and allocation-free.
uint64_t llg_event_trigger_count(const llg_event_object_t* object);
/* `.matched` of endpoint `endpoint` at a tick of its destination clock
 * `slot`: a match since the previous tick of that clock. */
int32_t llg_sequence_matched(uint32_t endpoint, uint32_t slot);
/* `.triggered` of endpoint `endpoint` inside an assertion: it matched in the
 * current time step. */
int32_t llg_sequence_triggered(uint32_t endpoint);
// Queue a nonblocking event trigger for the NBA region. The event pointer is
// copied into runtime-owned queue state, so the issuing process may finish
// before the trigger commits.
void llg_nba_event(llg_event_t* ev);
// Queue a timed trigger (`->> #d ev`) `ticks` from now; zero stays in the
// current time slot's NBA region. Unlike the trigger above it ends with the
// issuing process (S09-D8): kill, disable, disable fork and $exit drop it like
// a descendant of the process, also after the process has finished.
void llg_nba_event_after(llg_event_t* ev, uint64_t ticks);
// A single named event uses inline copied storage; larger lists are heap-owned.
// Named-event arms copy the event list before SUSPEND. Triggered returns READY
// if the event is already set in this slot. `result` for wait_order must point
// at a frame field; the runtime writes 1 (success) or -1 (out of order) before
// waking, and leaves zero while pending. Copy contract: llg_arm_events copies
// `evs` and llg_arm_order copies `evs` (it keeps only the resolved event
// objects, never the array or the handles), so generated coroutines pass the
// list as a compound literal; `result` is kept and must stay a frame field.
// Waiting on a null event reports a null event access, ends the simulation and
// returns EXIT.
llg_co_arm_t llg_arm_event(llg_proc_t* self, llg_event_t* ev);
llg_co_arm_t llg_arm_events(llg_proc_t* self,
                            const llg_event_t* const* evs, int32_t n);
llg_co_arm_t llg_arm_event_triggered(llg_proc_t* self,
                                     const llg_event_t* ev);
llg_co_arm_t llg_arm_assertion(llg_proc_t* self, uint64_t identity);
llg_co_arm_t llg_arm_order(llg_proc_t* self,
                           const llg_event_t* const* evs, int32_t n,
                           int32_t* result);

// One source of a mixed signal/event or-list (`@(posedge a or ev)`): exactly
// one of `sig`/`ev` is set.  Exactly one such wait covers ALL entries, so a
// trigger arriving while the process is parked on the signal half is not lost.
typedef struct {
    sv4_t* sig;               // signal entry (NULL for an event entry)
    int32_t kind;                 // LLG_EV_* edge kind for signal entries
    const llg_event_t* ev;   // event entry (NULL for a signal entry)
} llg_wait_src_t;

// Atomic mixed wait until any signal entry matches its edge kind or any event
// entry is triggered. The runtime copies `srcs` before SUSPEND and does not
// keep it or any pointer into it (the signals and event objects it names are
// model storage), so `srcs` need not outlive the call.
llg_co_arm_t llg_arm_mixed(llg_proc_t* self,
                           const llg_wait_src_t* srcs, int32_t n);

// One clocking-cycle arm. When `accept_current` is nonzero it returns READY if
// a source already fired in this slot (the ##0 rule); otherwise it registers
// the same one-shot wait as llg_arm_mixed. Generated code keeps a uint64_t
// remaining-cycle field, emits one LLG_CO_AWAIT per loop iteration, and
// decrements after each wake. No runtime retry arm retains the count. `srcs`
// is copied (via llg_arm_mixed) and need not outlive the call, so generated
// code passes it as a compound literal at each arm site.
llg_co_arm_t llg_arm_clocking_cycle(llg_proc_t* self,
                                    const llg_wait_src_t* srcs, int32_t n,
                                    int32_t accept_current);

// Evaluators and dependencies refer to model storage. The runtime copies
// every descriptor and dependency array before suspending the caller, so
// llg_arm_expressions copies `specs` and each `dependencies` array and keeps
// no pointer into them; generated coroutines pass both as compound literals.
// `event` and `eval_context` name model/frame storage, not the arrays. The
// nonblocking registrations below copy the arrays too, but generated code
// still declares those arrays (they are not arms).
// Callbacks must not suspend or mutate scheduler-observed storage. When a
// generated descriptor supplies eval_context or condition_context, it passes
// ownership of one initial llg_frame_t reference to the expression wait; the
// wait releases that reference on wake, cancellation, or runtime teardown.
typedef struct {
    sv4_t* sig;
    llg_mon_eval_fn eval;
    llg_mon_eval_fn condition;
    const llg_event_t* event;
    // Resolved at wait registration so a later handle assignment does not
    // move or suppress this expression waiter.
    llg_event_object_t* event_object;
    sv4_t** reads;
    int32_t n_reads;
    int32_t kind;
    double* real_sig;
    llg_real_eval_fn real_eval;
    llg_wait_dependency_t* dependencies;
    int32_t n_dependencies;
    int32_t real;
    void* eval_context;
    void* condition_context;
} llg_expr_event_spec_t;
llg_co_arm_t llg_arm_expressions(llg_proc_t* self,
                                 const llg_expr_event_spec_t* specs, int32_t n);
// An llg_arm_expressions source for a plain or edge control (`kind`) on the
// value `ref` names. A whole descriptor waits on its variable itself; any
// other descriptor waits on every storage it names and compares the value it
// reads, through a new context reference the wait releases (see
// llg_expr_event_spec_t).
llg_expr_event_spec_t llg_ref_wait_spec(const llg_ref_t* ref, int32_t kind);
/* Whether a `ref` descriptor names an element that exists (see
 * reference_writes.c); generated calls test it for a formal a task waits on. */
int32_t llg_ref_selected(const llg_ref_t* ref);
// Register a nonblocking trigger whose source control is evaluated at issue
// time. The copied descriptors remain live until one source matches; the
// target event is then submitted to the ordinary NBA queue. `repeat` is zero
// for an immediate trigger and otherwise the number of matches required. A
// timed trigger: it ends with the issuing process until it commits.
void llg_nba_event_when(const llg_expr_event_spec_t* specs, int32_t n,
                        llg_event_t* target, uint64_t repeat);
// Register a nonblocking assignment whose source control is evaluated at
// issue time. The runtime owns `frame` until the source matches or teardown;
// `action` submits the detached NBA using the captured frame values. A zero
// repeat count invokes `action` immediately, without registering a waiter.
// Triggers of a named event count after the turn they happen in, once for each
// event. A `bound` one ends with the issuing process until the source matches.
typedef void (*llg_event_assignment_fn)(llg_frame_t* frame);
void llg_nba_event_assign_when(const llg_expr_event_spec_t* specs, int32_t n,
                               uint64_t repeat,
                               llg_event_assignment_fn action,
                               llg_frame_t* frame, int32_t bound);
// Normalize a packed repeat count without truncating values wider than 64 bits.
uint64_t llg_repeat_count(sv4_t value);

// One-shot region callback hooks. `data` remains caller-owned and is passed
// unchanged. A zero delay schedules the callback in the current time slot;
// positive delays enter the timed callback queue. Writable iterative regions
// may re-enter design/reactive work; read-only phases reject current-slot
// scheduling except for the Observed-to-Reactive assertion handoff.
typedef void (*llg_region_callback_fn)(void* data);
int32_t llg_schedule_region_callback(llg_region_t region,
                                 llg_region_callback_fn callback, void* data);
int32_t llg_schedule_region_callback_after(llg_region_t region,
                                       llg_region_callback_fn callback,
                                       void* data, uint64_t ticks);
// Explicit name for PLI users; currently one-shot and otherwise identical to
// llg_schedule_region_callback.
int32_t llg_register_pli_callback(llg_region_t region,
                              llg_region_callback_fn callback, void* data);
// Identity of one queued callback: the runtime lifetime (bumped by every
// llg_rt_cleanup) and the issue sequence within it. Callers may keep it
// after the callback runs; a later cancel is then rejected as stale.
typedef struct {
    uint64_t generation;
    uint64_t sequence;
} llg_region_callback_id_t;
// llg_schedule_region_callback_after that also reports the callback's
// identity in `*id` (which may be NULL) for llg_cancel_region_callback.
int32_t llg_schedule_region_callback_id(llg_region_t region,
                                    llg_region_callback_fn callback,
                                    void* data, uint64_t ticks,
                                    llg_region_callback_id_t* id);
// Remove a still-queued callback without calling it. Returns 1 when removed;
// 0 when it already ran or was cancelled, or when `id` belongs to an earlier
// runtime lifetime. `data` stays caller-owned either way.
int32_t llg_cancel_region_callback(llg_region_callback_id_t id);

// Delayed Active-region calls (VPI delayed puts, 38.34). Each pending call is
// carried by a runtime-owned carrier process whose coroutine is
// `#ticks; callback(data); done`. A positive delay puts its timer into the
// ordinary timed queue when the call is scheduled, so at its time the
// callback runs in the Active region, ordered with process timer wakeups by
// scheduling sequence; a zero delay appends the carrier to the current Active
// region queue. The callback runs in the carrier's process turn, so its
// writes behave as blocking writes. Carriers stay outside the process
// registry: kill, disable, program completion, process statistics and
// process handles never see them, while a pending carrier keeps the
// simulation alive. $finish and llg_rt_cleanup discard pending carriers
// without calling them; `data` stays caller-owned. `name` (static storage)
// names the carrier in diagnostics. Returns 0, scheduling nothing, on a
// time overflow or in a read-only region.
typedef struct {
    uint64_t generation;
    llg_proc_t* carrier;
} llg_delayed_call_id_t;
int32_t llg_schedule_delayed_call(const char* name, llg_region_callback_fn callback,
                              void* data, uint64_t ticks,
                              llg_delayed_call_id_t* id);
// Discard a carrier whose callback has not started. Returns 1 when
// discarded, 0 when its callback has started or `id` belongs to an earlier
// runtime lifetime. Within one lifetime an id must not be cancelled after its
// callback returned (the carrier is then reclaimed).
int32_t llg_cancel_delayed_call(llg_delayed_call_id_t id);

// Register a signal for a copied, immutable value sampled at the beginning of
// each time slot. The returned pointer is runtime-owned and valid until the
// next llg_rt_cleanup. Unregistered signals produce a controlled diagnostic.
// The signal also serves Observed clocking copies; history is not retained.
void llg_sampled_register(sv4_t* signal);
// Like llg_sampled_register, and keep the per-slot history that clocking
// input skews of at most `ticks` read. Repeated registrations keep the
// largest depth; older slots are released as time advances.
void llg_sampled_register_history(sv4_t* signal, uint64_t ticks);
// Register a signal for its Preponed value only (procedural `$sampled`,
// IEEE 1800-2009 16.9.3). It keeps no per-slot history, so its memory stays
// constant. A later history registration promotes it. Returns the
// runtime-owned image, which keeps its address until llg_rt_cleanup, so
// generated code reads it without a lookup; NULL after a reported error.
const sv4_t* llg_sampled_register_value(sv4_t* signal);
const sv4_t* llg_sampled_value(const sv4_t* signal);
int32_t llg_sampled_copy(const sv4_t* signal, sv4_t* out);
// Real variables keep their own numeric Preponed snapshot. Reading an
// unregistered real reports the same controlled diagnostic and yields 0.0.
// Returns the image as llg_sampled_register_value does.
const double* llg_sampled_register_real(double* signal);
double llg_sampled_real(const double* signal);
// Keep a Preponed image of the `count` cells of a dense unpacked array that a
// sampled expression selects (IEEE 1800-2009 16.5.1, 16.9.3): every cell is
// copied at the beginning of each time slot, so a sampled read indexes the
// returned image directly. The image is runtime-owned, starts from the
// cells' current values and stays valid until llg_rt_cleanup; NULL reports
// an invalid registration.
const sv4_t* llg_sampled_cells(const sv4_t* cells, uint64_t count);
const double* llg_sampled_real_cells(const double* cells, uint64_t count);
/// Sampled-value clocks (IEEE 1800-2009 16.9.3). A clock owns the ticks
/// shared by every history domain sampled on it; identities are dense small
/// integers assigned by the generated model. An edge clock ticks when
/// `signal` makes the `edge` transition (LLG_EV_POSEDGE or LLG_EV_NEGEDGE)
/// and the optional `gate` (`iff` and the `$past` gating expression) is true
/// in the current values at that moment, like an event control's `iff`. An
/// event clock ticks only through llg_sampled_clock_tick, which a generated
/// process calls after waiting on any other legal clocking event (event
/// lists, `edge`, value changes, named and clocking-block events, expression
/// edges); its `gate` is evaluated when the tick is reported. Repeated ticks
/// in one time step count once.
typedef int32_t (*llg_sampled_gate_fn)(void* data);
int32_t llg_sampled_clock_register_edge(uint64_t clock, sv4_t* signal, int32_t edge,
                                    llg_sampled_gate_fn gate, void* data);
typedef void (*llg_assertion_capture_fn)(void* data, sv4_t* slots);
/* Captured operand `slot` of the queued events being evaluated (a fresh
 * owner), or a run-stopping error outside such an evaluation. */
sv4_t llg_assertion_captured(uint32_t slot);
/* $rising_gclk (0), $falling_gclk (1), $steady_gclk (2) or $changing_gclk
 * (3) of the operand captured in `slot` at the evaluated event, whose
 * sampled value at the next global clock tick is `future` (Annex F.3.4.4). */
int32_t llg_assertion_future_status(int32_t kind, uint32_t slot, const sv4_t* future);
typedef void (*llg_free_solve_fn)(llg_frame_t* frame);
/* While `solve` runs: whether assume `assume` of the set (its index in
 * `assumes`) has a clock event in this pass (`due` 0), or also owes the
 * consequent of a pending `|=>` attempt at it (`due` 1). 0 otherwise. */
int32_t llg_checker_assume_flag(uint32_t assume, int32_t due);
// Queue one pending instance of procedural assertion `index` on the current
// process. Flush points and `disable` clear pending instances like pending
// deferred assertion reports (16.15.6.2, 16.15.6.4); the Observed region
// matures the rest.
void llg_assertion_queue(uint32_t index);
// Queue an instance that saved the values of the automatic variables and
// `const'` casts it reads (16.15.6.1) in `frame`, which it takes over: the
// instance's attempt and its action process read them through
// llg_assertion_instance_value, and the frame is released when the attempt
// ends or the instance is flushed or discarded.
void llg_assertion_queue_values(uint32_t index, llg_frame_t* frame);
// The values an `expect` saves for the attempt it starts (16.18), taken over
// by the llg_assertion_expect_start that follows.
void llg_assertion_expect_values(uint64_t identity, llg_frame_t* frame);
// Saved value `slot` of the procedural assertion instance whose attempt is
// being evaluated, or whose action block the current process runs (a fresh
// owner); a run-stopping error anywhere else.
sv4_t llg_assertion_instance_value(uint32_t slot);
int32_t llg_sampled_clock_register_event(uint64_t clock, llg_sampled_gate_fn gate,
                                     void* data);
void llg_sampled_clock_tick(uint64_t clock);
/* One tick of a planned assertion clock: a clocking event other than one
 * edge of a direct signal (value change, `edge`, event lists, expression
 * edges, named and clocking-block events, gated non-leading clocks) is
 * waited on by a generated process, which pulses the hidden one-bit
 * `signal` 0->1->0; concurrent assertions are clocked on its posedge. A
 * clock ticks at most once per time step (IEEE 1800-2009 16.5), so a second
 * pulse in the same step is dropped. */
void llg_assertion_clock_pulse(sv4_t* signal);
/// One sampled history domain: an expression sampled on one clock. The
/// callback stores the expression's Preponed value into `out`, an
/// initialized owner. `history_ticks` (at least 1) is the deepest `$past`
/// tick count read from the domain; status functions need 1. The domain
/// keeps at most that many earlier time steps plus the current one in a ring
/// that grows only up to that bound, so recording a tick never allocates
/// once the ring is full and memory never grows with simulated time.
typedef void (*llg_sampled_domain_eval_fn)(void* data, sv4_t* out);
int32_t llg_sampled_domain_register(uint64_t identity, uint64_t clock,
                                llg_sampled_domain_eval_fn value, void* data,
                                uint64_t history_ticks);
sv4_t llg_sampled_domain_past(uint64_t identity, uint64_t ticks);
/// Compare the Preponed value of the calling time step with the value of the
/// most recent strictly earlier tick (or the initial value). `kind`: 0 rose,
/// 1 fell, 2 stable, 3 changed. A real argument's history holds its 64-bit
/// IEEE image, so stable and changed compare reals bit for bit.
int32_t llg_sampled_domain_status(uint64_t identity, int32_t kind);

/* ── Registration tables ──────────────────────────────────────────────────
 *
 * The constant registration data of a model come in tables, which a call
 * reads only while it registers them. Rows hold no address, so no row needs
 * a load-time relocation and the rows stay in clean read-only pages. Their
 * 16-bit fields index the table, which holds at most 65,535 references and
 * pool bytes:
 * - a reference field holds 0 for none, or r + 1 for reference r of its
 *   table, which the table's `refs` function stores: code, not data, holds
 *   the addresses;
 * - a text field holds 0 for none, or o + 1 for the NUL-terminated string
 *   at byte o of the table's `pool`.
 * A call registers the rows of its `count` tables in order. Registration
 * precedes run, and a call refuses a malformed table or row as the
 * registration it stands for refuses its arguments: it reports a run-time
 * error, ends the run and returns 0. A model makes the calls in the order
 * of the declarations below. Rows add to those earlier calls registered,
 * except that one llg_assertion_register_batches call takes every batch,
 * and each llg_assertion_register_table call ends with every batch
 * complete. */

/* A function reference: any function pointer converts to it and back
 * (C11 6.3.2.3p8); each field says the type it converts back to. */
typedef void (*llg_reg_fn)(void);
typedef union {
    void* object;
    llg_reg_fn function;
} llg_reg_ref_t;
/* Stores the `ref_count` references of a table into `refs`: an object
 * reference to `object`, converted to `void*`, a function reference to
 * `function`. Volatile, so each address is stored on its own: compilers
 * otherwise gather some into vector constants, which need relocations. */
typedef void (*llg_reg_refs_fn)(volatile llg_reg_ref_t* refs);
/* The bytes of a table pool. */
typedef char llg_reg_pool_t;
/* `count` rows of the call's row type; a pool of `pool_bytes` bytes, the
 * last a NUL (NULL and 0 when no row has text), which registration does
 * not read: a text field is checked against `pool_bytes` only, and its text
 * is read when it is reported; `refs` (NULL when `ref_count` is 0). */
typedef struct {
    const void* rows;
    const llg_reg_pool_t* pool;
    llg_reg_refs_fn refs;
    uint32_t count;
    uint32_t pool_bytes;
    uint32_t ref_count;
} llg_reg_table_t;

/* Signals whose Preponed images sampled reads find through `*value_image`
 * (llg_sampled_register_value) or, for a real, `*real_image`
 * (llg_sampled_register_real): exactly one of `value` and `real` is set.
 * References: `value` sv4_t*, `value_image` const sv4_t**, `real` double*,
 * `real_image` const double**. */
typedef struct {
    uint16_t value;
    uint16_t value_image;
    uint16_t real;
    uint16_t real_image;
} llg_sampled_signal_row_t;
int32_t llg_sampled_register_signals(const llg_reg_table_t* tables, uint32_t count);
/* The `count` cells of a dense unpacked array whose Preponed image sampled
 * reads index through `*image` (llg_sampled_cells) or, for reals,
 * `*real_image` (llg_sampled_real_cells): exactly one of `cells` and
 * `real_cells` is set. Rows precede the domains, whose initial values read
 * the images. References: `cells` const sv4_t*, `image` const sv4_t**,
 * `real_cells` const double*, `real_image` const double**. */
typedef struct {
    uint64_t count;
    uint16_t cells;
    uint16_t image;
    uint16_t real_cells;
    uint16_t real_image;
} llg_sampled_cells_row_t;
int32_t llg_sampled_register_cell_images(const llg_reg_table_t* tables, uint32_t count);
/* Sampled-value clock `clock`: an `edge` clock of `signal`
 * (llg_sampled_clock_register_edge) or, with no `signal` and no `edge`, an
 * event clock (llg_sampled_clock_register_event); `gate` may be 0.
 * References: `signal` sv4_t*, `gate` llg_sampled_gate_fn. */
typedef struct {
    uint64_t clock;
    int32_t edge;
    uint16_t signal;
    uint16_t gate;
} llg_sampled_clock_row_t;
int32_t llg_sampled_register_clocks(const llg_reg_table_t* tables, uint32_t count);
/* History domain `identity` of sampled clock `clock`
 * (llg_sampled_domain_register). Reference: `value`
 * llg_sampled_domain_eval_fn. */
typedef struct {
    uint64_t identity;
    uint64_t clock;
    uint64_t history_ticks;
    uint16_t value;
} llg_sampled_domain_row_t;
int32_t llg_sampled_register_domains(const llg_reg_table_t* tables, uint32_t count);
/* The inputs of followed history domains, after the domains: a row names
 * registered domain `domain` and one image its sample reads, exactly one of
 * a sampled signal image (`signal`, registered by
 * llg_sampled_register_signals) and a dense array's cell image (`cells`,
 * registered by llg_sampled_register_cell_images). A domain with a row must
 * read nothing else but constants: while none of its inputs changes, a
 * tick takes the domain's newest sample again without calling `value`.
 * References: `signal` sv4_t*, `cells` const sv4_t* or const double*. */
typedef struct {
    uint64_t domain;
    uint16_t signal;
    uint16_t cells;
} llg_sampled_domain_input_row_t;
int32_t llg_sampled_register_domain_inputs(const llg_reg_table_t* tables, uint32_t count);

/* Batch b (row b of `tables`) of `members` predicate assertions led by
 * `edge` of `clock` (reference: sv4_t*), evaluated by `chunk_count` chunk
 * functions, each of the next `chunk_members` members in registration order
 * (the last of the rest). The rows of `chunks` are the chunk functions of
 * every batch in batch order, in `chunk_tables` tables (reference:
 * llg_assertion_batch_fn). Batches precede
 * every assertion; their members follow in llg_assertion_register_table,
 * which must register all of them. */
typedef struct {
    uint32_t members;
    uint32_t chunk_count;
    uint32_t chunk_members;
    int32_t edge;
    uint16_t clock;
} llg_assertion_batch_row_t;
typedef struct {
    uint16_t chunk;
} llg_assertion_chunk_row_t;
int32_t llg_assertion_register_batches(const llg_reg_table_t* tables, uint32_t count,
                                       const llg_reg_table_t* chunks, uint32_t chunk_tables);

/* The rarer roles of a concurrent assertion, taken right after its row,
 * whose table its references index:
 * - `clock_gate` (llg_sampled_gate_fn): its clocking event
 *   `@(edge clk iff cond)` occurs only when the gate (reading current
 *   values, called with NULL) is true at the clock write (IEEE 1800-2009
 *   9.4.2.3).
 * - LLG_ASSERTION_EXTRA_FUTURE: global clocking future sampled value
 *   functions (16.9.4). Its evaluation needs sampled values of the next tick
 *   of sampled clock `future_clock` (the global clock): each Observed pass
 *   with its clock events calls `future_capture`
 *   (llg_assertion_capture_fn, with the assertion's data; 0 only when
 *   `future_slots` is 0) to store the `future_slots` operands the attempt
 *   reads at those events into an owned array, and queues the events. At
 *   the first global clock tick strictly after their time step the events
 *   are evaluated in order, the predicates reading the captured operands
 *   through llg_assertion_captured and the future values as current
 *   sampled values, so actions run at that tick. Disable iff and
 *   $assertkill discard the attempts running at their own point of the
 *   queue. Events after the last global clock tick are never evaluated.
 *   The queue counts against LLG_SEQUENCE_THREAD_LIMIT.
 * - `endpoint_event` (llg_event_t*): the assertion, a cover of every match
 *   of a sequence instance, is sequence endpoint `endpoint_index`, numbered
 *   from zero in registration order (16.9.11, 16.14.5-16.14.6, 9.4.2.4).
 *   Each match triggers the event in the Observed region and latches the
 *   `.matched` status of each of the `endpoint_slots` destination clocks:
 *   the references from `endpoint_clocks` on (sv4_t*), their edges the
 *   `endpoint_slots` values of `endpoint_edges` (const int32_t*; both
 *   copied). Endpoints have no counters or actions and ignore assertion
 *   control tasks.
 * - LLG_ASSERTION_EXTRA_SINGLE_ATTEMPT: one evaluation attempt, begun at its
 *   first leading clock event (an assertion that is the whole body of an
 *   initial procedure, 16.15.6).
 * - LLG_ASSERTION_EXTRA_PROCEDURAL: procedural concurrent assertion
 *   `procedural_index` (dense from 0 in registration order, 16.15.6): a
 *   leading clock event begins one attempt per matured instance of it,
 *   never one on its own. */
#define LLG_ASSERTION_EXTRA_FUTURE 1u
#define LLG_ASSERTION_EXTRA_SINGLE_ATTEMPT 2u
#define LLG_ASSERTION_EXTRA_PROCEDURAL 4u
typedef struct {
    uint64_t future_clock;
    uint32_t future_slots;
    uint32_t endpoint_index;
    uint32_t endpoint_slots;
    uint32_t procedural_index;
    uint32_t flags;
    uint16_t clock_gate;
    uint16_t future_capture;
    uint16_t endpoint_event;
    uint16_t endpoint_clocks;
    uint16_t endpoint_edges;
} llg_assertion_extra_t;

/* A concurrent assertion of `kind` led by `edge` of `clock` (sv4_t*), its
 * position its row index; `disable` (sv4_t*) is its disable iff condition
 * (or 0). Each present action is spawned as a Reactive process through its
 * descriptor `pass_desc`, `fail_desc` (const llg_co_desc_t*); with
 * LLG_ASSERTION_ROW_PASS_SHARED (LLG_ASSERTION_ROW_FAIL_SHARED) the field
 * names instead the llg_assertion_action_class_t of a body the actions of
 * many assertions share, and `pass_member` (`fail_member`) is the action's
 * instance record in it, otherwise 0. `extra`
 * (const llg_assertion_extra_t*) holds its rarer roles; `label`,
 * `location` and `scope` are text. `form` says how its attempts evaluate:
 * - LLG_ASSERTION_FORM_PREDICATE: the sampled predicates `antecedent` (or
 *   0) and `consequent` (llg_concurrent_assertion_predicate_fn), `|->` with
 *   LLG_ASSERTION_ROW_OVERLAPPED. `abort_condition` (the same type), the
 *   bounded accept_on (reject_on with LLG_ASSERTION_ROW_ABORT_REJECT),
 *   reads the live values, or the sampled ones with
 *   LLG_ASSERTION_ROW_ABORT_SYNC.
 * - LLG_ASSERTION_FORM_SEQUENCE: the sequence graphs `antecedent` (or 0)
 *   and `consequent` (const llg_sequence_graph_t*), the flags and
 *   `abort_condition` as for a predicate; LLG_ASSERTION_COVER_SEQUENCE
 *   reports every match.
 * - LLG_ASSERTION_FORM_PROPERTY: the property program `consequent` (const
 *   llg_property_program_t*).
 * - LLG_ASSERTION_FORM_BATCHED: a member of batch `batch`, an assert or
 *   assume with no pass action and no assertion coverage item, whose
 *   predicates its batch's chunk functions evaluate; its clock is the
 *   batch's (`clock` and `edge` 0), LLG_ASSERTION_ROW_ANTECEDENT says it
 *   has an antecedent.
 * Fields a form does not use are zero. */
#define LLG_ASSERTION_FORM_PREDICATE 0u
#define LLG_ASSERTION_FORM_SEQUENCE 1u
#define LLG_ASSERTION_FORM_PROPERTY 2u
#define LLG_ASSERTION_FORM_BATCHED 3u
#define LLG_ASSERTION_ROW_OVERLAPPED 1u
#define LLG_ASSERTION_ROW_ABORT_REJECT 2u
#define LLG_ASSERTION_ROW_ABORT_SYNC 4u
#define LLG_ASSERTION_ROW_ANTECEDENT 8u
#define LLG_ASSERTION_ROW_PASS_SHARED 16u
#define LLG_ASSERTION_ROW_FAIL_SHARED 32u
/* The action processes of many assertions that share one body: member m
 * spawns `desc` with instance record `records + m * stride` (m < count),
 * the record pointer at offsetof(llg_instance_root_t, instance) of its
 * root frame. Model storage owns every pointer. */
typedef struct {
    const llg_co_desc_t* desc;
    const void* records;
    uint32_t stride;
    uint32_t count;
} llg_assertion_action_class_t;
typedef struct {
    uint64_t identity;
    uint32_t batch;
    uint16_t clock;
    uint16_t disable;
    uint16_t antecedent;
    uint16_t consequent;
    uint16_t abort_condition;
    uint16_t pass_desc;
    uint16_t fail_desc;
    uint16_t extra;
    uint16_t label;
    uint16_t location;
    uint16_t scope;
    uint8_t form;
    uint8_t kind;
    uint8_t edge;
    uint8_t flags;
    uint32_t pass_member;
    uint32_t fail_member;
} llg_assertion_row_t;
int32_t llg_assertion_register_table(const llg_reg_table_t* tables, uint32_t count);
/* The inputs of settling batch members (LLG_ASSERTION_BATCH_SETTLED), after
 * every assertion: a row names the member at `position` and one input it
 * reads, exactly one of a sampled signal image (`signal`, registered by
 * llg_sampled_register_signals), a dense array's cell image (`cells`,
 * registered by llg_sampled_register_cell_images) or the history domain
 * whose identity is `domain` - 1 (0: none), of the member's clock edge with
 * no gate, whose latest `window` samples the member reads. References:
 * `signal` sv4_t*, `cells` const sv4_t* or const double*. */
typedef struct {
    uint64_t domain;
    uint32_t position;
    uint32_t window;
    uint16_t signal;
    uint16_t cells;
} llg_assertion_input_row_t;
int32_t llg_assertion_register_inputs(const llg_reg_table_t* tables, uint32_t count);

/* Free checker variables (IEEE 1800-2009 17.7.2), one set per checker
 * instance in solving order. `solve` (llg_free_solve_fn) assigns the active
 * free variables of the instance; the runtime calls it with a NULL frame
 * just before the Observed region, once per time step when `count` is 0
 * (implicitly clocked variables) and otherwise whenever a leading clock
 * event of one of the `count` assume statements `assumes` (const
 * uint64_t*: identities, copied) waits for that Observed pass. The text
 * `label` names a process of the checker instance and selects the instance
 * stream the set draws from. Sets follow the assertions. */
typedef struct {
    uint32_t count;
    uint16_t solve;
    uint16_t assumes;
    uint16_t label;
} llg_free_set_row_t;
int32_t llg_checker_register_free_sets(const llg_reg_table_t* tables, uint32_t count);
// Clocking input copies. Each publishes a changed sample to its waiters.
// llg_clocking_sample copies the Preponed (#1step) value; observed copies are
// queued into the current time slot's observed region; history copies read the
// preponed sample at or before `ticks` simulation ticks in the past, where
// `ticks` must not exceed the source's llg_sampled_register_history depth.
int32_t llg_clocking_sample(const sv4_t* source, sv4_t* sample);
int32_t llg_clocking_sample_observed(sv4_t* source, sv4_t* sample);
int32_t llg_clocking_sample_history(sv4_t* source, sv4_t* sample,
                                uint64_t ticks);
// Real clockvar samples: `source` is the packed 64-bit `$realtobits` image
// of the clocking expression, registered like a packed source; the selected
// image is decoded into the real sample.
int32_t llg_clocking_sample_real(const sv4_t* source, double* sample);
int32_t llg_clocking_sample_observed_real(sv4_t* source, double* sample);
int32_t llg_clocking_sample_history_real(sv4_t* source, double* sample,
                                     uint64_t ticks);

// Forget clocking history before freeing/reusing an externally owned packed
// descriptor that received runtime writes. Registered packed value scopes do
// this at final release; model storage survives until llg_rt_cleanup. This does
// not unregister waits, sampling or assertions: their borrowed sources must
// still outlive their consumers. NULL and already-forgotten signals are harmless.
void llg_clocking_forget_signal(sv4_t* signal);
// The same for a packed or real leaf of a native value (the container
// runtime's `forget` hook): change records and clocking history are keyed by
// address only, so one lookup serves both kinds without reading the leaf.
void llg_value_leaf_forget(void* leaf);
// Records current-slot edge history for `signal` from now until it is
// forgotten: a clocking drive or `##` cycle wait whose clocking event names
// `signal`, and an assertion clock pulse on it, ask whether it changed
// earlier in the slot. Publication records history only for storage
// registered here or as a sequence, sampled-value or assertion clock, so a
// caller registers every signal those readers name before the first change
// they may ask about; generated models do so after init. NULL is ignored.
// Entries are released by llg_clocking_forget_signal or llg_rt_cleanup.
void llg_rt_clocking_history_signal(sv4_t* signal);

// Assignments.  llg_nba commits in the NBA region, whether or not its process
// still exists then (see llg_nba_bind_begin); llg_ba writes immediately and
// notifies waiters.
// Packed write/enqueue inputs are borrowed. Retained values/masks are cloned;
// targets must be initialized stable cells that outlive pending writes.
void llg_nba(sv4_t* target, sv4_t value);
// Capture values now, retaining target storage through the future NBA commit.
// A zero tick delay stays in the current time slot's NBA region.
void llg_nba_after(sv4_t* target, sv4_t value, uint64_t ticks);
/* Model-owned net/driver descriptors outlive all queued writes. */
void llg_nba_net_after(llg_net_t* net, int32_t slot, sv4_t value, uint64_t ticks);
void llg_nba_net_masked_after(llg_net_t* net, int32_t slot, sv4_t value,
                              sv4_t mask, uint64_t ticks);
void llg_nba_net_selected_after(llg_net_t* net, int32_t slot, sv4_t value,
                                const sv4_select_plan_t* plan, int32_t reverse,
                                uint64_t ticks);
// Synchronous drives use the target clocking event. If the event has not
// occurred in the current time slot, the runtime retains the captured value
// until the next matching event before applying the output skew. `cycles`
// is the drive's `##n` (SV 14.16): an on-event drive matures `n` events
// later, an off-event drive at the `max(n, 1)`-th following event.
void llg_clocking_nba_sync_after(sv4_t* target, sv4_t value, uint64_t ticks,
                                 uint64_t cycles,
                                 const llg_wait_src_t* specs, int32_t n_specs);
void llg_clocking_nba_net_sync_after(llg_net_t* net, int32_t slot, sv4_t value,
                                     uint64_t ticks, uint64_t cycles,
                                     const llg_wait_src_t* specs, int32_t n_specs);
void llg_nba_d_after(double* target, double value, uint64_t ticks);
void llg_clocking_nba_d_sync_after(double* target, double value, uint64_t ticks,
                                   uint64_t cycles,
                                   const llg_wait_src_t* specs, int32_t n_specs);
// Native NBAs to persistent storage. The string value is consumed; the
// chandle or class handle value is stored as-is at commit, which toggles
// `dependency` (the handle's change marker, or NULL) when the value changes.
void llg_string_nba_after(llg_string_t* target, llg_string_t value,
                          uint64_t ticks);
void llg_chandle_nba_after(void** target, void* value, uint64_t ticks,
                           sv4_t* dependency);
// The same for a process handle variable, which counts a reference to the
// handle it holds; `value` is pinned (llg_process_pin).
void llg_process_nba_after(llg_process_handle_t** target, llg_process_handle_t* value,
                           uint64_t ticks, sv4_t* dependency);
// Nonblocking write to persistent descriptor-backed array storage (a
// fixed-array view of string, record or handle elements, SIM-007). The
// source elements (`count` from storage position `src_start`, or the whole
// source when `whole`) are copied at issue; `dst_start` is captured at issue.
// The commit replaces the whole target, or writes the in-range positions
// from `dst_start`, and notifies changed contents. The target must outlive
// the pending write. Packed positions and `src` are borrowed.
struct llg_dyn_value_array_t;
// Whole-container nonblocking write: `src` is copied now and replaces `target`
// at commit (`target` NULL: the item of an active nonblocking locator).
enum {
    LLG_NBA_CONTAINER_DYN = 0,
    LLG_NBA_CONTAINER_QUEUE = 1,
    LLG_NBA_CONTAINER_ASSOC = 2,
    LLG_NBA_CONTAINER_DYN_VALUE = 3,
    LLG_NBA_CONTAINER_QUEUE_VALUE = 4,
    LLG_NBA_CONTAINER_ASSOC_VALUE = 5,
};
void llg_container_nba_after(int32_t kind, void* target, const void* src, uint64_t ticks);
// A write that takes its value and selectors now and is queued later
// (`t <= @(e) v`, SV 9.4.5). Between `open` and `close`, where no other
// statement runs, every nonblocking write builds its update into the hold,
// which owns it for the GC and for cleanup. `release` queues them as if issued now, `ticks` later, and ends the
// hold; a process killed while it waits leaves the hold to cleanup.
void* llg_nba_hold_new(void);
void llg_nba_hold_open(void* held);
void llg_nba_hold_close(void);
void llg_nba_hold_release(void* held, uint64_t ticks);
// The updates of this time slot queued between `begin` and `end`, where no
// other statement runs, end with the issuing process (S09-D8).
void llg_nba_bind_begin(void);
void llg_nba_bind_end(void);
// The next NBA queued writes the item at `items` of a value, found when it
// commits rather than at the address the NBA call names: an element of `array`
// at `indices` (fixed here), or `root`. Copies its arguments.
// `llg_nba_locate_end` ends the request if no NBA was queued; no other
// statement runs in between.
void llg_nba_locate_element(struct llg_dyn_value_array_t* array,
                            const sv4_t* indices, size_t index_count,
                            const uint32_t* items, size_t item_count);
void llg_nba_locate_value(struct llg_value_t* root, const uint32_t* items,
                          size_t item_count);
// The NBA located by the call before this one also toggles the contents
// marker of the record it writes into when it commits (llg_record_changed).
void llg_nba_locate_marker(sv4_t* marker);
void llg_nba_locate_end(void);
void llg_dyn_value_nba(struct llg_dyn_value_array_t* target, sv4_t dst_start,
                       const struct llg_dyn_value_array_t* src, sv4_t src_start,
                       uint64_t count, int32_t whole);
// The same write committed in the NBA region `ticks` after issue (an
// intra-assignment delay, SV 10.4.2).
void llg_dyn_value_nba_after(struct llg_dyn_value_array_t* target,
                             sv4_t dst_start,
                             const struct llg_dyn_value_array_t* src,
                             sv4_t src_start, uint64_t count, int32_t whole,
                             uint64_t ticks);
// Selected writes retain only the plan's valid contiguous slice. Ascending
// declared part-selects set reverse so queued bits remain in storage order.
void llg_nba_selected_after(sv4_t* target, sv4_t value,
                            const sv4_select_plan_t* plan, int32_t reverse,
                            uint64_t ticks);
// The static shadow of a variable whose every write is a zero-delay
// nonblocking assignment of one module `always` procedure (codegen
// `lowering/statements/nba_shadows.rs` decides which). The model owns one per
// such variable and instance, zero-initialized apart from `target`, and
// releases it with llg_nba_shadow_destroy after llg_rt_cleanup. An update
// that leaves the target as it is, while the shadow holds nothing, is no
// update event (IEEE 1800-2009 4.3) and touches nothing. The first update of
// an NBA batch that changes the target takes the sequence number a queued
// update would take there and holds the shadow; every later update of the
// batch applies to `value` (a selected one copies the target into it first
// when it opens the shadow), and the NBA region writes `value` to `target`
// once, at that position among the queued updates, so the target is first
// written where the record of its first changing update would have been.
// `next` is NULL while nothing is held. Values and plans are borrowed as by
// llg_nba_after. `row` and `row_epoch` are the runtime's: the wait-source row
// of `target`, or, with the low bit set, none and the plain-store fact of
// `target` (scheduler/nonblocking.c), and the runtime count it was found at,
// so that a commit finds both without a lookup. A shadow starts a cache line,
// so its update and commit each read one line (scheduler/nonblocking.c). It
// is whole lines by construction: the line bytes beside the fields carry the
// alignment, so no backend pads the type for it (MSVC C4324): one line on the
// compact backend and on 32-bit targets, two for the legacy descriptor.
#if LLG_SV4_USE_GMP || UINTPTR_MAX <= UINT32_MAX
#define LLG_NBA_SHADOW_LINES 1u
#else
#define LLG_NBA_SHADOW_LINES 2u
#endif
typedef struct llg_nba_shadow {
    union {
        struct {
            struct llg_nba_shadow* next;
            sv4_t* target;
            uint64_t sequence;
            sv4_t value;
            uint64_t row;
            uint64_t row_epoch;
        };
        _Alignas(64) uint8_t lines[LLG_NBA_SHADOW_LINES * 64u];
    };
} llg_nba_shadow_t;
_Static_assert(sizeof(llg_nba_shadow_t) == LLG_NBA_SHADOW_LINES * 64u,
               "a shadow's fields fit its lines");
_Static_assert(_Alignof(llg_nba_shadow_t) == 64, "a shadow starts a cache line");
// An update by descriptor: a value wider than 64 bits, or the exact result
// of a narrow tree (a known narrow value takes llg_nba_shadow_v). `value` is
// read during the call only: the model passes the address of the value it
// computed, so no descriptor is copied.
LLG_INTERNAL void llg_nba_shadow(llg_nba_shadow_t* shadow, const sv4_t* value);
// An update llg_nba_shadow_v does not finish in line: the shadow holds a
// value or the update changes the target.
LLG_INTERNAL void llg_nba_shadow_update_v(llg_nba_shadow_t* shadow, uint64_t a, uint64_t b);
// The update of a narrow value: the words `a`, `b` of a value of the
// target's static shape (`width` bits, sign `is_signed`; value/class.h),
// passed in registers. `target` is the shadow's target, which the model
// passes as it names the variable, so the test does not load it from the
// shadow. An update that leaves the target as it is costs the compare
// (llg_nba_shadow_idle: the shadow holds nothing and the words are the
// target's). Every shadow site is an always procedure's statement in its
// Active-region turn, which may mutate, so llg_nba_shadow_update_v tests the
// region under LLG_CO_DEBUG only and stores the words into a value that keeps
// the target's shape.
static inline int32_t llg_nba_shadow_idle(const llg_nba_shadow_t* shadow, const sv4_t* target,
                                          uint64_t a, uint64_t b, uint32_t width,
                                          int8_t is_signed) {
    // The shape is the target's; only LLG_CO_DEBUG checks it.
    (void)width;
    (void)is_signed;
    return shadow->next == NULL && LLG_NV_A(target, width, is_signed) == a &&
           LLG_NV_B(target, width, is_signed) == b;
}
static inline void llg_nba_shadow_v(llg_nba_shadow_t* shadow, const sv4_t* target, uint64_t a,
                                    uint64_t b, uint32_t width, int8_t is_signed) {
    if (!llg_nba_shadow_idle(shadow, target, a, b, width, is_signed))
        llg_nba_shadow_update_v(shadow, a, b);
}
void llg_nba_shadow_selected(llg_nba_shadow_t* shadow, sv4_t value,
                             const sv4_select_plan_t* plan, int32_t reverse);
void llg_nba_shadow_destroy(llg_nba_shadow_t* shadow);
// The same for a cell of an unpacked array whose every write is such an
// update: the model owns one zero-initialized shadow per cell, `shadow` is
// the one of `cell`, and an update that may hold it sets its target, so a
// cell no changing update reaches costs only its untouched table entry.
// llg_nba_shadows_destroy releases `count` shadows of one table after
// llg_rt_cleanup.
static inline void llg_nba_element_shadow(llg_nba_shadow_t* shadow, sv4_t* cell,
                                          const sv4_t* value) {
    shadow->target = cell;
    llg_nba_shadow(shadow, value);
}
static inline void llg_nba_element_shadow_v(llg_nba_shadow_t* shadow, sv4_t* cell, uint64_t a,
                                            uint64_t b, uint32_t width, int8_t is_signed) {
    if (llg_nba_shadow_idle(shadow, cell, a, b, width, is_signed)) return;
    shadow->target = cell;
    llg_nba_shadow_update_v(shadow, a, b);
}
void llg_nba_element_shadow_selected(llg_nba_shadow_t* shadow, sv4_t* cell, sv4_t value,
                                     const sv4_select_plan_t* plan, int32_t reverse);
void llg_nba_shadows_destroy(llg_nba_shadow_t* shadows, size_t count);
// A tagged-member NBA (SV 11.9): the target and value are fixed at issue,
// and the commit repeats each borrowed active-tag check against the target's
// storage at that time. A failed check reports a source-addressed runtime
// error and drops the write, so a retag between issue and commit can never
// leave a payload of another member's type. `checks` and `location` are
// copied/borrowed static literals; `checks` itself need not outlive the call.
void llg_nba_tagged_selected_after(sv4_t* target, sv4_t value,
                                   const sv4_select_plan_t* plan, int32_t reverse,
                                   uint64_t ticks,
                                   const llg_ref_tag_check_t* checks,
                                   size_t check_count, const char* location);
// Merge only known-one mask positions into the target at commit time. This is
// the general fallback; contiguous masks are narrowed internally.
void llg_nba_masked(sv4_t* target, sv4_t value, sv4_t mask, uint64_t ticks);
void llg_clocking_nba_sync_masked_after(
    sv4_t* target, sv4_t value, sv4_t mask, uint64_t ticks, uint64_t cycles,
    const llg_wait_src_t* specs, int32_t n_specs);
void llg_clocking_nba_net_sync_masked_after(
    llg_net_t* net, int32_t slot, sv4_t value, sv4_t mask, uint64_t ticks,
    uint64_t cycles, const llg_wait_src_t* specs, int32_t n_specs);
void llg_clocking_nba_sync_selected_after(
    sv4_t* target, sv4_t value, const sv4_select_plan_t* plan, int32_t reverse,
    uint64_t ticks, uint64_t cycles, const llg_wait_src_t* specs, int32_t n_specs);
void llg_clocking_nba_net_sync_selected_after(
    llg_net_t* net, int32_t slot, sv4_t value, const sv4_select_plan_t* plan, int32_t reverse,
    uint64_t ticks, uint64_t cycles, const llg_wait_src_t* specs, int32_t n_specs);
void llg_ba(sv4_t* target, sv4_t value);
// llg_ba borrowing `value` by address. Generated stores use it so that
// unoptimized AArch64 (and other ABIs passing large structs through a
// caller-owned copy) do not reserve a separate stack copy per call site.
void llg_ba_from(sv4_t* target, const sv4_t* value);
// The blocking store of `value` into the bits of `target` that `plan`
// selects (`reverse`: from the value's other end, as the NBA entries take
// it), with the effects of llg_ba of the whole updated value. A published
// target wider than 64 bits is updated in place: no temporary holds the
// whole value.
void llg_ba_selected(sv4_t* target, const sv4_t* value, const sv4_select_plan_t* plan,
                     int32_t reverse);
// A blocking whole write to a packed local in a frame cell that the emitter
// proved unobservable: no wait, reference, fork capture, monitor, force,
// foreign code or VPI application can name it (emit_c frame_cells.rs). It
// stores the value under the region rules of llg_ba and publishes nothing.
// llg_ba_local takes a descriptor (a value wider than 64 bits, a narrow
// tree's exact result, or the whole updated value of a selected store),
// llg_ba_local_v the words of a narrow whole value of the local's static
// shape (value/class.h). A body that runs only in the Active region of a
// model without an asynchronous accept_on/reject_on, where neither rule
// applies, stores such a local in line instead (emit_c storage.md).
void llg_ba_local(sv4_t* target, const sv4_t* value);
void llg_ba_local_v(sv4_t* target, uint64_t a, uint64_t b);
// llg_ba_selected for such a local: the selected bits are stored in place.
void llg_ba_local_selected(sv4_t* target, const sv4_t* value, const sv4_select_plan_t* plan,
                           int32_t reverse);
// The blocking store of the `count` (1 to 64) bits (`a`, `b`, value/class.h)
// into the bits of `target`, of any width, from bit `low`: only the bits
// inside the target are written (IEEE 1800-2009 11.5.1), and INT64_MIN
// selects none (llg_nv_bit_low, llg_nv_part_low). llg_ba_bits_v has the
// effects of llg_ba of the whole updated value, llg_ba_local_bits_v those of
// llg_ba_local for a proven frame cell; no select plan or temporary of the
// selected bits is built.
void llg_ba_bits_v(sv4_t* target, int64_t low, uint32_t count, uint64_t a, uint64_t b);
void llg_ba_local_bits_v(sv4_t* target, int64_t low, uint32_t count, uint64_t a, uint64_t b);
// Commit a write through a canonical `ref` descriptor immediately. Selected
// aliases update the original storage once, preserving normal wakeups and
// force/continuous-assignment checks.
// Every generated call with packed refs owns one pin scope, entered before
// actual evaluation. Normal return releases it; process teardown unwinds it.
typedef struct llg_ref_scope llg_ref_scope_t;
llg_ref_scope_t* llg_ref_scope_begin(void);
void llg_ref_scope_end(llg_ref_scope_t* scope);
// Call-local queue cells released by normal and nonlocal value-scope cleanup.
void llg_ref_scope_begin_owned(void);
llg_ref_t* llg_ref_queue(llg_queue_t* queue, uint64_t index);
// Retained dynamic-array element and associative entry references (13.5.2).
struct llg_dyn_array_t;
struct llg_assoc_t;
llg_ref_t* llg_ref_dyn(struct llg_dyn_array_t* array, sv4_t index);
llg_ref_t* llg_ref_assoc_integral(struct llg_assoc_t* array, sv4_t key);
llg_ref_t* llg_ref_assoc_string(struct llg_assoc_t* array, const void* key,
                                size_t key_length);
void llg_ref_write(llg_ref_t* ref, sv4_t value);
// Runtime-facing read reports checked tagged-union reference-view failures.
sv4_t llg_rt_ref_read(const llg_ref_t* ref);
/* Borrow value and mask; update only the selected logical reference bits. */
void llg_ref_write_masked(llg_ref_t* ref, sv4_t value, sv4_t mask);
/* Capture persistent fixed leaves now; the descriptor graph may expire before commit. */
void llg_ref_nba_masked(llg_ref_t* ref, sv4_t value, sv4_t mask, uint64_t ticks);
// Modify one packed bit through the original descriptor, preserving alias
// notification and retained queue-element identity. Invalid indices no-op.
void llg_ref_write_bit(llg_ref_t* ref, uint64_t index, sv4_t value);
void llg_nba_d(double* target, double value);
void llg_ba_d(double* target, double value);
// VPI vpi_put_value_array with vpiPropagateOff (IEEE 1800-2009 38.35): store
// like llg_ba/llg_ba_d (a forced target keeps its forced value) without
// publishing the change, so no waiter, continuous assignment or watch sees
// it. `value` is consumed.
void llg_store_unpublished(sv4_t* target, sv4_t value);
void llg_store_unpublished_d(double* target, double value);
// Reorder `count` elements of `element_cells` contiguous real cells in place
// (LLG_CONTAINER_METHOD_REVERSE/SORT/RSORT; sorting needs one-cell elements).
// Keys compare numerically and NaN keys keep their positions. The new order is
// snapshotted first, then every cell publishes through llg_ba_d.
void llg_real_cells_order(double* cells, uint64_t count, uint64_t element_cells,
                          int32_t method);

// ── force / release ───────────────────────────────────────────────────────────
//
// A force entry is an overriding live driver. Its callback is evaluated when
// the force is installed and whenever one of its explicitly registered source
// values changes. Packed targets are described as one or more canonical
// storage parts; a net pointer on a part keeps the underlying driver
// resolution available for release and re-application. No pre-force value is
// saved: variables retain the currently forced value on release, while nets
// are recomputed from their current driver slots. The live-entry table grows
// on demand with checked allocation.

typedef struct {
    sv4_t* target;
    llg_net_t* net;
    int64_t left;
    int64_t right;
    uint32_t width;
    uint32_t value_lsb;
    int32_t two_state;
} llg_force_part_t;

typedef struct {
    sv4_t* sig;
    double* real;
    int32_t is_real;
} llg_force_read_t;

typedef void (*llg_force_eval_fn)(sv4_t* out);
typedef void (*llg_force_real_eval_fn)(double* out);

// A part may name an array cell (an element of a static unpacked array, or a
// member of one, selected when the statement executes). A NULL target is an
// element the statement's index selected none of (SV 7.4.6): the part is
// skipped, and a statement left without parts does nothing. A part may cover
// only some bits of a variable (a member of an element held as one packed
// image); writes then change only the uncovered bits.
void llg_force_expr_parts(const llg_force_part_t* parts, int32_t n_parts,
                          uint32_t stream_slice, int32_t stream_right_to_left,
                          llg_force_eval_fn eval,
                          const llg_force_read_t* reads, int32_t n_reads);
void llg_release_parts(const llg_force_part_t* parts, int32_t n_parts,
                       uint32_t stream_slice, int32_t stream_right_to_left);
// The continuous drivers of the variables a release may name (IEEE 1800-2009
// 10.6.2). One row per driver and released storage: a release of a cell in
// [storage[row], storage[row] + cells) (`stride` bytes each; `cells` 0: any
// cell of the keyed array `storage[row]`) re-establishes the driver. Rows of
// one shape are a class, a run of rows starting at `first` (ascending; the
// first class starts at row 0), with one action:
// - LLG_REDRIVE_COPY: `operand[row]`, a packed variable, is copied to the cell;
// - LLG_REDRIVE_LIMBS: `operand[row]` is the `uint64_t` value, X and Z limbs
//   (in that order, each of the cell's width) of a constant assigned to it;
// - LLG_REDRIVE_BITS: `operand[row]` is the `uint64_t` bit offset and width
//   of a constant written to those bits of the cell, then its value, X and Z
//   limbs (each of that width);
// - LLG_REDRIVE_COMMITTED: a delayed driver; the value it last committed is
//   assigned again and a pending update matures as scheduled;
// - LLG_REDRIVE_EVALUATE: `evaluate(operand[row])` runs the driver's
//   assignment once (`operand`: the instance record of a body shared between
//   instances, else NULL);
// - LLG_REDRIVE_RUN_ONCE: as EVALUATE, for a driver that ran once and has
//   no process left (a call or a real value), so every release runs it;
// - LLG_REDRIVE_PROCESS: the driver is the live process with root descriptor
//   `process` and, for a body shared between instances, the instance record
//   `operand[row]` at `instance_offset` of its root frame (else 0); it is
//   woken as by a change of a value it waits on.
// - LLG_REDRIVE_MEMBER: the driver is the combinational member whose row of
//   the table llg_comb_register took is `operand[row]`; it is marked as by a
//   change of a value it reads.
// The first four and RUN_ONCE act in place for every release, so the variable holds the
// driven value when the release returns. A `release` statement
// (llg_release_parts, llg_release_real) also runs the EVALUATE rows in place
// and ignores PROCESS and MEMBER rows; a release through VPI (the `_scheduled` entries)
// wakes the PROCESS and MEMBER rows instead, so an expression driver delivers its value
// when it next runs in the same time step, and ignores EVALUATE rows: a
// catalog model then needs no generated code per driver, only these tables.
// The per-row data are flat arrays, which compile in a fraction of the time
// of one structure per row. Table and scratch arrays (`order`, `busy`: one
// entry per row) belong to the model. Nothing reads them outside a release,
// so a model that releases nothing pays the registration only.
enum {
    LLG_REDRIVE_COPY = 0,
    LLG_REDRIVE_LIMBS = 1,
    LLG_REDRIVE_COMMITTED = 2,
    LLG_REDRIVE_EVALUATE = 3,
    LLG_REDRIVE_PROCESS = 4,
    LLG_REDRIVE_BITS = 5,
    LLG_REDRIVE_RUN_ONCE = 6,
    LLG_REDRIVE_MEMBER = 7
};
typedef struct {
    uint32_t first;
    uint32_t cells;
    uint32_t stride;
    uint32_t action;
    uint32_t instance_offset;
    void (*evaluate)(void* context);
    const llg_co_desc_t* process;
} llg_redrive_class_t;
typedef struct {
    const void* const* storage;
    const void* const* operand;
    const llg_redrive_class_t* classes;
    uint32_t* order;
    uint8_t* busy;
    uint32_t class_count;
    uint32_t count;
} llg_redrive_table_t;
LLG_OUTLYING void llg_redrives_register(const llg_redrive_table_t* table);
// Release through VPI (see the redrive rows above); otherwise like
// llg_release_parts without a stream and llg_release_real.
LLG_OUTLYING void llg_release_parts_scheduled(const llg_force_part_t* parts, int32_t n_parts);
LLG_OUTLYING void llg_release_real_scheduled(double* target);
void llg_force_real(double* target, llg_force_real_eval_fn eval,
                    const llg_force_read_t* reads, int32_t n_reads);
// Whether a live force binding still reads `sig` (packed) or `real`. Exactly
// one pointer is non-null. An effectful force site evaluates its RHS into a
// hidden source in its guard process only while this holds, so the helper's
// effects never run after release or replacement. Read-only.
int32_t llg_force_source_active(const sv4_t* sig, const double* real);
// Live force bindings, for VPI driver and load queries (IEEE 1800-2009 37.16
// details 11-12): entry `index` of the live-entry table. Returns 0 past the
// last entry, else 1 with the borrowed parts of a live packed entry, the
// target of a live real one, or neither for an unused entry or one that
// vpi_put_value installed (not a force statement). Read-only; the
// borrowed parts stay valid until the next force or release statement.
int32_t llg_force_entry_view(int32_t index, const llg_force_part_t** parts, int32_t* n_parts,
                         double** real);
void llg_release_real(double* target);

// Legacy constant-value entry points retained for runtime self-tests and
// hand-written generated models. They use the same live-entry table but have
// no source dependencies.
void llg_force(sv4_t* sig, sv4_t value);
void llg_release(sv4_t* sig);
// Constant-value forces used by vpi_put_value(vpiForceFlag). `value` is
// borrowed and copied into the live entry.
void llg_force_value_parts(const llg_force_part_t* parts, int32_t n_parts, sv4_t value);
void llg_force_real_value(double* target, double value);
// Observer of force and release statements (VPI cbForce/cbRelease). It runs
// after each statement took effect: `release` is 0 for a force and 1 for a
// release; a packed statement passes its borrowed parts (`real` NULL), a real
// one its target (`parts` NULL, `n_parts` 0). The constant-value VPI entry
// points above do not report. Without a hook each statement pays one
// predictable branch.
typedef void (*llg_force_watch_fn)(int32_t release, const llg_force_part_t* parts, int32_t n_parts,
                                   double* real);
void llg_force_watch_hook(llg_force_watch_fn hook);

// Borrowed command line of the run (argc; argv through `argv`).
int32_t llg_rt_command_line(char*** argv);

/* Destination-passing forms of the packed-returning calls above, used by
 * generated code (see value/destinations.h). `X_to(dst, ...)` replaces the
 * initialized owner at dst with exactly the result `X(...)` would return. Packed
 * arguments are borrowed by address; string arguments are consumed through
 * their address and left empty, like the returning forms' by-value strings. */
void llg_fixed_array_compare_to(sv4_t* dst, const llg_fixed_array_t* p0, const llg_fixed_array_t* p1, int32_t p2, int32_t p3);
void llg_real_column_compare_to(sv4_t* dst, const double* left, const double* right, uint64_t count, int32_t case_eq, int32_t negate);
void llg_dense_cells_image_to(sv4_t* dst, const sv4_t* cells, uint64_t count);
/* Writes to `dst` the image of a record's `count` columns, whole: the first
 * column is the most significant, each in `llg_fixed_array_cells_image` order.
 * Reads peek. */
void llg_fixed_array_columns_image_to(sv4_t* dst, const llg_fixed_array_t* const* columns,
                                      size_t count);
void llg_fixed_array_cells_image_to(sv4_t* dst, const llg_fixed_array_t* array, uint64_t first,
                                  uint64_t count);
void llg_fixed_array_stream_source_to(sv4_t* dst, const llg_fixed_array_t* array, int64_t declaration_left, int64_t declaration_right, uint32_t element_width, const sv4_t* fallback, int32_t selector_kind, const sv4_t* first, const sv4_t* second);
void llg_net_alias_read_to(sv4_t* dst, llg_net_alias_t* alias);
void llg_q_full_to(sv4_t* dst, const sv4_t* q_id, sv4_t* status);
void llg_urandom_to(sv4_t* dst);
void llg_urandom_seed_to(sv4_t* dst, const sv4_t* seed);
void llg_urandom_range_to(sv4_t* dst, const sv4_t* max, const sv4_t* min, int32_t has_min);
void llg_sequence_local_read_to(sv4_t* dst, void* attempt, uint32_t slot);
void llg_system_to(sv4_t* dst, llg_string_t* command, int32_t has_command);
void llg_frame_read_value_to(sv4_t* dst, const llg_frame_t* frame, size_t slot);
void llg_sampled_domain_past_to(sv4_t* dst, uint64_t identity, uint64_t ticks);
void llg_assertion_captured_to(sv4_t* dst, uint32_t slot);
void llg_assertion_instance_value_to(sv4_t* dst, uint32_t slot);
void llg_rt_ref_read_to(sv4_t* dst, const llg_ref_t* ref);
/* String destination forms: `X_to(dst, ...)` replaces the expression owner at
 * dst (destroyed first; it must carry no change callback) with the string
 * `X(...)` would return. Argument conventions match the packed forms above. */
void llg_process_get_randstate_to(llg_string_t* dst);
void llg_process_handle_get_randstate_to(llg_string_t* dst, llg_process_handle_t* handle);
void llg_string_format_typed_to(llg_string_t* dst, llg_string_t* format, llg_fmt_arg_t* args, int32_t n, const char* scope);
void llg_string_format_bound_to(llg_string_t* dst, llg_string_t* format, llg_fmt_arg_t* args, int32_t n, const char* scope, const char* binding, const char* defaults);
/* Implemented with the container runtime; declared in both headers. */
void llg_fixed_stream_source_to(sv4_t* dst, const sv4_t* values, int64_t declaration_left, int64_t declaration_right, uint32_t element_width, const sv4_t* fallback, int32_t selector_kind, const sv4_t* first, const sv4_t* second);
void llg_stream_unpack_source_to(sv4_t* dst, const sv4_t* value, uint64_t bits, uint32_t slice, int32_t right_to_left);
void llg_fixed_image_stream_source_to(sv4_t* dst, const sv4_t* image, int64_t declaration_left, int64_t declaration_right, uint32_t element_width, const sv4_t* fallback, int32_t selector_kind, const sv4_t* first, const sv4_t* second);
void llg_stream_to_fixed_to(sv4_t* dst, const sv4_t* value, uint32_t width, int32_t is_signed);
void llg_stream_cast_fixed_to(sv4_t* dst, const sv4_t* value, uint32_t width, int32_t is_signed);

/* ── Functional coverage (IEEE 1800-2009 19, coverage/coverage.c) ─────────────
 * A coverpoint with more bins than this keeps its counters in a sparse table
 * sized by the bins actually hit, so a large auto_bin_max costs memory only
 * for sampled values. */
#ifndef LLG_COV_DENSE_BINS
#define LLG_COV_DENSE_BINS 4096u
#endif
/* The most classes of select-equivalent cross products a cross's bin
 * counts may enumerate (19.11.2); more is reported as an llg limitation. */
#ifndef LLG_COV_CROSS_CLASSES
#define LLG_COV_CROSS_CLASSES (UINT64_C(1) << 20)
#endif
/* The automatic bins of a coverpoint without `bins` declarations (19.5.2);
 * EXPLICIT points have none. */
enum { LLG_COV_POINT_AUTO = 0, LLG_COV_POINT_ENUM = 1, LLG_COV_POINT_EXPLICIT = 2 };
enum {
    LLG_COV_OPTION_WEIGHT = 0,
    LLG_COV_OPTION_GOAL = 1,
    LLG_COV_OPTION_AT_LEAST = 2,
    LLG_COV_OPTION_AUTO_BIN_MAX = 3,
    LLG_COV_OPTION_DETECT_OVERLAP = 4,
    LLG_COV_OPTION_GET_INST_COVERAGE = 5,
    LLG_COV_OPTION_PER_INSTANCE = 6,
    LLG_COV_OPTION_CROSS_NUM_PRINT_MISSING = 7
};
/* Covergroup type options (Table 19-3), at the group or an item. */
enum {
    LLG_COV_TYPE_OPTION_WEIGHT = 0,
    LLG_COV_TYPE_OPTION_GOAL = 1,
    LLG_COV_TYPE_OPTION_STROBE = 2,
    LLG_COV_TYPE_OPTION_MERGE_INSTANCES = 3
};
/* String options: option.name (group only) and option.comment or
 * type_option.comment (19.10). */
enum { LLG_COV_TEXT_NAME = 0, LLG_COV_TEXT_COMMENT = 1 };
/* The keyword of a declared bin (19.5); DEFAULT is `bins b = default`. */
enum {
    LLG_COV_BIN_BINS = 0,
    LLG_COV_BIN_IGNORE = 1,
    LLG_COV_BIN_ILLEGAL = 2,
    LLG_COV_BIN_DEFAULT = 3,
    LLG_COV_BIN_ILLEGAL_DEFAULT = 4
};
/* `bins b`, `bins b[]` (one bin per value) and `bins b[N]` (19.5). */
enum { LLG_COV_SHAPE_SCALAR = 0, LLG_COV_SHAPE_PER_VALUE = 1, LLG_COV_SHAPE_COUNT = 2 };
/* One bound of a value item: a key resolved at compile time, a slot value
 * (a covergroup argument, 19.5) resolved by 19.5.6 when the instance is
 * ready, or `$`. A static item has two KEY bounds. */
enum {
    LLG_COV_BOUND_KEY = 0,
    LLG_COV_BOUND_SLOT = 1,
    LLG_COV_BOUND_MIN = 2,
    LLG_COV_BOUND_MAX = 3
};
/* Keys order a coverpoint's values numerically: the value masked to the
 * coverpoint width, with the sign bit flipped for a signed coverpoint. */
typedef struct {
    uint64_t lo, hi; /* keys, or slot indices */
    uint8_t lo_kind, hi_kind;
    const char* site; /* a slot item's location, for 19.5.6 warnings */
} llg_cov_item_t;
typedef struct {
    const char* name;
    const char* site;      /* declaration location, for run-time messages */
    uint8_t kind;          /* LLG_COV_BIN_* */
    uint8_t shape;         /* LLG_COV_SHAPE_* */
    uint8_t count_is_slot; /* COUNT: `count` names a slot */
    int32_t guard;         /* index of the bin's `iff` guard, or -1 */
    uint64_t count;        /* COUNT: N, or its slot */
    uint32_t first_item, n_items;
} llg_cov_bin_t;
/* Transition bins (19.5.1). Keys fall into classes, maximal key ranges that
 * every transition item holds entirely or not at all: class i holds the keys
 * from bounds[i] up to the next bound. A step accepts a set of classes (a
 * bitset of `words` words at `accept + step * words`); each set is an
 * automaton over (step, repetition count) states numbered from the steps'
 * `state`. A step without repetition is CONSECUTIVE [1:1]; a nonconsecutive
 * repetition that ends its set is GOTO. */
enum {
    LLG_COV_REPEAT_CONSECUTIVE = 0,
    LLG_COV_REPEAT_GOTO = 1,
    LLG_COV_REPEAT_NONCONSECUTIVE = 2
};
typedef struct {
    uint8_t repeat; /* LLG_COV_REPEAT_* */
    uint8_t last;   /* the final step of its set */
    uint32_t lo, hi;
    uint32_t state; /* the state of repetition count 0 */
    uint32_t set;
} llg_cov_step_t;
typedef struct {
    uint32_t bin, first_step, n_steps;
} llg_cov_tset_t;
typedef struct {
    const char* name;
    const char* site;
    uint8_t kind;  /* LLG_COV_BIN_*; DEFAULT and ILLEGAL_DEFAULT: `default sequence` */
    uint8_t array; /* `b[]`: one bin per sequence */
    int32_t guard;
    /* Bins counted by coverage (19.11.1): 0 or 1 for a scalar bin, the
     * number of sequences of an array bin. */
    uint64_t coverable;
} llg_cov_tbin_t;
typedef struct {
    uint32_t n_classes;
    const uint64_t* bounds;
    uint32_t words;
    const uint64_t* accept;
    uint32_t n_steps;
    const llg_cov_step_t* steps;
    uint32_t n_sets;
    const llg_cov_tset_t* sets;
    const uint32_t* start_index; /* n_classes + 1 offsets into start_sets */
    const uint32_t* start_sets;  /* per class: sets whose first step accepts it */
    uint32_t n_states;
    uint32_t window; /* the longest array-bin sequence */
    uint32_t n_bins;
    const llg_cov_tbin_t* bins;
    int32_t default_bin; /* the `default sequence` bin, or -1 */
    /* Pairs of `bins` declarations that share a sequence, for
     * option.detect_overlap. */
    uint32_t n_overlaps;
    const uint32_t* overlaps;
    /* Transition values read from slots (a covergroup argument, 19.5):
     * step s holds items[step_items[s]] up to items[step_items[s + 1]].
     * Each instance then resolves them by 19.5.6 when it is ready and builds
     * its own classes, accept sets, start lists and scalar `bins` coverable
     * counts; `bounds` and `accept` above hold the constant values only.
     * Such tables have no ignore or illegal bins and no overlaps. NULL for
     * constant tables. */
    const llg_cov_item_t* items;
    const uint32_t* step_items;
} llg_cov_trans_t;
typedef struct {
    const char* name;
    const char* site; /* declaration location, for run-time messages (NULL: none) */
    uint32_t width;  /* 1..64 */
    uint8_t is_signed;
    uint8_t kind;    /* LLG_COV_POINT_* */
    uint8_t dynamic; /* a bin reads a slot: the layout is built per instance */
    uint32_t n_keys;
    const uint64_t* keys; /* ENUM: ascending member keys, one bin each */
    uint32_t n_bins;
    const llg_cov_bin_t* bins; /* declared value bins, in source order */
    const llg_cov_item_t* items;
    const llg_cov_trans_t* trans; /* transition bins, or NULL */
    uint8_t crossed;              /* a cross reads the bins each sample counts */
    int64_t type_weight;          /* type_option.weight, for merged type coverage */
} llg_cov_point_t;
/* Crosses (19.6). Along each dimension (a crossed coverpoint), the
 * coordinates are the coverpoint's coverable bins in counter order. A select
 * condition `binsof(point[.decl]) [intersect {items}]`, possibly negated, is
 * a set of coordinates of its dimension; a box is a conjunction of
 * conditions; a bin's select expression is a union of boxes. */
typedef struct {
    uint32_t dim;
    int32_t decl; /* the coverpoint's value bins declaration, or -1 */
    uint8_t intersect;
    uint8_t negate;
    uint32_t first_item, n_items; /* into the cross's items */
} llg_cov_select_t;
typedef struct {
    uint32_t first_select, n_selects; /* into box_selects */
} llg_cov_box_t;
typedef struct {
    const char* name;
    const char* site;
    uint8_t kind; /* LLG_COV_BIN_BINS, _IGNORE or _ILLEGAL */
    int32_t guard;
    uint32_t first_box, n_boxes;
} llg_cov_xbin_t;
typedef struct {
    const char* name;
    const char* site; /* declaration location, for run-time messages (NULL: none) */
    uint32_t n_dims;
    const uint32_t* dims; /* coverpoint indices */
    uint32_t n_selects;
    const llg_cov_select_t* selects;
    const llg_cov_item_t* items;
    uint32_t n_boxes;
    const llg_cov_box_t* boxes;
    const uint32_t* box_selects;
    uint32_t n_bins;
    const llg_cov_xbin_t* bins;
    uint8_t dynamic; /* an intersect value reads a slot */
    int64_t type_weight;
} llg_cov_cross_t;
/* A coverpoint of 65 to 128 bits, whose llg_cov_point_t has 64-bit
 * unsigned keys. Its values fall into classes: segment i holds the value
 * keys (the value's bits, sign bit flipped when signed; two words, low
 * first) from segments[i].lo up to the next segment and starts at key
 * `base`; an exact segment has one key per value, any other one key. With
 * no segments the coverpoint has automatic bins, counted from the whole
 * value (19.5.2). */
typedef struct {
    uint64_t lo[2];
    uint64_t base;
    uint8_t exact;
} llg_cov_wide_seg_t;
typedef struct {
    uint32_t width;
    uint8_t is_signed;
    uint32_t n_segments;
    const llg_cov_wide_seg_t* segments;
} llg_cov_wide_t;
typedef struct llg_cov_inst llg_cov_inst_t;
typedef struct llg_cov_layout llg_cov_layout_t;
/* The declared type options of one coverpoint or cross (Table 19-3, 19-4). */
typedef struct {
    int64_t weight;
    int64_t goal;
    const char* comment; /* NULL is "" */
} llg_cov_type_decl_t;
/* The same options once a procedural write changed one of them (19.7.1). */
typedef struct {
    int64_t weight;
    int64_t goal;
    char* comment; /* runtime-owned; NULL is "" */
} llg_cov_type_item_t;
/* One covergroup declaration identity: every instance ever created, for
 * type coverage (19.11.3). Mutable model storage owned by the runtime;
 * generated code initializes every current value to its declared value. */
typedef struct llg_cov_type {
    const char* name;
    /* type_option.weight, goal and merge_instances: procedural writes change
     * them (19.7.1); llg_cov_release_all restores the declared values. */
    int64_t weight;
    llg_cov_inst_t* first;
    llg_cov_inst_t* last;
    uint64_t n_instances;
    struct llg_cov_type* next_used;
    uint8_t used;
    uint8_t merge;       /* type_option.merge_instances (19.11.3) */
    uint8_t merge_error; /* a merged cross limitation was reported */
    uint8_t strobe;      /* type_option.strobe */
    int64_t declared_weight;
    uint8_t declared_merge;
    int64_t goal;
    int64_t declared_goal;
    const char* declared_comment;
    char* comment;       /* a procedurally written comment */
    uint8_t comment_set; /* `comment` replaces declared_comment */
    /* Item type options: the declaration's, then a runtime copy on the
     * first procedural write. */
    uint32_t n_items;
    const llg_cov_type_decl_t* declared_items;
    llg_cov_type_item_t* items;
    /* Records loaded by $load_coverage_db (19.9), in the instance list. */
    uint64_t n_loaded;
} llg_cov_type_t;
/* One elaborated covergroup declaration: its coverpoints and the objects its
 * coverage event samples. */
typedef struct llg_cov_group {
    const char* name;
    /* Hierarchical declaration path, the base of default instance names. */
    const char* path;
    uint64_t created; /* instances created in this run */
    uint32_t n_points;
    const llg_cov_point_t* points;
    /* Coverage items are numbered points first, then crosses, wherever an
     * API takes a `point` index. */
    uint32_t n_crosses;
    const llg_cov_cross_t* crosses;
    uint32_t n_slots; /* argument values bins read (llg_cov_slot) */
    llg_cov_type_t* type;
    void** registry;
    size_t n_registered;
    size_t registry_capacity;
    struct llg_cov_group* next_registered;
    uint8_t registered;
    /* type_option.strobe: calls the formal-free sample method on one
     * object; NULL when the group samples at the event (19.7.1). */
    void (*strobe_sample)(void* object);
    uint8_t strobe_pending; /* a registry pass is queued for this slot */
    /* Layouts shared by instances whose bins depend on nothing per
     * instance, one per point and then one per cross; built by the first
     * llg_cov_ready. */
    llg_cov_layout_t** layouts;
    struct llg_cov_xlayout** xlayouts;
    /* Per coverpoint: its llg_cov_wide_t when wider than 64 bits, else
     * NULL; NULL when no coverpoint is. */
    const llg_cov_wide_t* const* wide;
} llg_cov_group_t;
/* Create the runtime record of one instance with Table 19-1 defaults; apply
 * llg_cov_option and llg_cov_slot, then llg_cov_ready before the first
 * sample or query. */
void* llg_cov_new(llg_cov_group_t* group);
/* `point` < 0 selects the group scope. Invalid values report at `site`. */
void llg_cov_option(void* inst, int32_t point, uint32_t option, sv4_t value, const char* site);
/* The value of argument slot `slot` that bins of this instance read. */
void llg_cov_slot(void* inst, uint32_t slot, sv4_t value);
void llg_cov_ready(void* inst);
/* After llg_cov_ready, for a group whose transition values read slots
 * (llg_cov_trans_t.step_items): build each such coverpoint's tables for
 * this instance. Other records are unchanged. */
void llg_cov_resolve_transitions(void* inst);
/* Count one sampled value; X/Z values and stopped scopes count nothing.
 * `value` is only read during the call, so generated code passes the address
 * of the sampled variable itself when the coverpoint is a plain read.
 * `guards` holds the group's bin `iff` results, or is NULL without any. */
void llg_cov_hit(void* inst, uint32_t point, const sv4_t* value, const uint8_t* guards);
/* llg_cov_hit for a coverpoint wider than 64 bits (the group's `wide`):
 * `value` has the declared width and is only read during the call. */
void llg_cov_hit_wide(void* inst, uint32_t point, const sv4_t* value, const uint8_t* guards);
/* The coverpoint's `iff` was false at a sample: the transition sequences in
 * progress end (decision S45-D9). */
void llg_cov_skip(void* inst, uint32_t point);
/* Begin one sample of a group with crosses, before its llg_cov_hit calls. */
void llg_cov_sample_begin(void* inst);
/* Count the products of the bins the crossed coverpoints counted in this
 * sample (19.6); call after every llg_cov_hit of the sample. */
void llg_cov_cross_hit(void* inst, uint32_t cross, const uint8_t* guards);
void llg_cov_control(void* inst, int32_t point, int32_t start);
/* Objects sampled by the group's coverage event, pinned for the run. */
void llg_cov_register(llg_cov_group_t* group, void* object);
size_t llg_cov_registered(const llg_cov_group_t* group);
/* Whether an event-driven sample of the instance can count anything: false
 * while the whole instance is stopped, so its waiter skips the sample. */
int32_t llg_cov_sampling(const void* inst);
/* type_option.strobe (19.7.1): queue one sample of `object` (whose record
 * is `inst`), or one pass over the group's registered objects, for the
 * Postponed region of the current time slot. Further requests in the same
 * slot are merged. */
void llg_cov_strobe(llg_cov_group_t* group, void* inst, void* object);
void llg_cov_strobe_registered(llg_cov_group_t* group);
void* llg_cov_registered_at(const llg_cov_group_t* group, size_t index);
/* Coverage percentages (19.11); `point` < 0 selects the whole group.
 * With non-NULL `covered` and `total`, also store the bin numbers of the
 * two-argument forms of 19.8 (saturated to int, decision S46-D7). */
double llg_cov_inst_coverage(const void* inst, int32_t point);
double llg_cov_inst_coverage_counts(const void* inst, int32_t point, int32_t* covered,
                                    int32_t* total);
/* Type coverage of one declaration identity: its live instances and the
 * records $load_coverage_db read. */
double llg_cov_type_coverage(llg_cov_type_t* type, int32_t point);
double llg_cov_type_coverage_counts(llg_cov_type_t* type, int32_t point, int32_t* covered,
                                    int32_t* total);
double llg_cov_total_coverage(void);
/* Procedural option access (19.7, 19.7.1). Integer options read as int,
 * flags as bit (19.10). */
int64_t llg_cov_option_get(const void* inst, int32_t point, uint32_t option);
void llg_cov_type_option(llg_cov_type_t* type, int32_t point, uint32_t option, sv4_t value,
                         const char* site);
int64_t llg_cov_type_option_get(const llg_cov_type_t* type, int32_t point, uint32_t option);
/* String options (option.name, option.comment, type_option.comment):
 * writes consume `value`; reads return an owned string. */
void llg_cov_text(void* inst, int32_t point, uint32_t which, llg_string_t value);
llg_string_t llg_cov_text_get(const void* inst, int32_t point, uint32_t which);
void llg_cov_type_text(llg_cov_type_t* type, int32_t point, llg_string_t value);
llg_string_t llg_cov_type_text_get(const llg_cov_type_t* type, int32_t point);
/* The coverage database (19.9): every covergroup declaration and type of the
 * model, registered at startup. The declarations identify the database's
 * schema; the types are restored to their declared options at cleanup. */
void llg_cov_model(llg_cov_group_t* const* groups, size_t n_groups, llg_cov_type_t* const* types,
                   size_t n_types);
void llg_cov_set_db_name(llg_string_t name);
void llg_cov_load_db(llg_string_t name, const char* site);
/* Save the database named by $set_coverage_db_name, once per run, after
 * final procedures (19.9); called by llg_rt_cleanup. */
void llg_cov_end_of_run(void);
void llg_cov_release_all(void);

/* ── Assertion coverage and coverage access (IEEE 1800-2009 40.2-40.3) ──
 *
 * One item per assertion statement instance, with the counters of 40.5.3.
 * The generated model owns the item array (static storage); llg_acov_model
 * zeroes the counters and binds the table before assertions register. A
 * model without the table has no assertion coverage: every assertion runs
 * with a NULL item and the 40.3.2 functions report SV_COV_NOCOV for it. */
enum {
    LLG_ACOV_CONCURRENT = 0,
    LLG_ACOV_COVER_SEQUENCE = 1,
    LLG_ACOV_IMMEDIATE = 2,
    LLG_ACOV_DEFERRED = 3,
};

typedef struct llg_acov_item {
    uint64_t identity;    /* the statement's owned semantic identity */
    const char* name;     /* label; "" when unnamed */
    const char* full_name; /* hierarchical name; "" when unnamed */
    const char* file;     /* source file of the statement; NULL when unknown */
    uint32_t line;        /* source line and column (39.3.2); 0 when unknown */
    uint32_t column;
    uint32_t end_line;    /* where the statement ends (37.45); 0 when unknown */
    uint32_t end_column;
    /* The statement's VPI expression object entry (llg_vpi_code_t row + 1)
     * holding its clocking event, disable condition, property, condition
     * and action statements; 0 in a model without expression objects. */
    uint32_t code;
    int32_t instance;     /* owning instance index, -1 for $root */
    uint8_t kind;         /* LLG_ASSERTION_ASSERT/ASSUME/COVER */
    uint8_t form;         /* LLG_ACOV_* */
    /* Run-time state: collection stopped by $coverage_control (40.3.2.1). */
    uint8_t stopped;
    /* Run-time state of an immediate or deferred item: the LLG_ACOV_CTL_*
     * bits VPI assertion control set (39.5); concurrent assertions keep
     * theirs on their runtime record. */
    uint8_t control;
    /* Run-time state: VPI assertion callbacks placed on the item (39.4.2).
     * The attempt events of an unwatched item cost one test each. */
    uint32_t watches;
    /* 40.5.3 counters. successes are nonvacuous (matches of a cover
     * sequence); failures count assert/assume only. */
    uint64_t attempts;
    uint64_t successes;
    uint64_t vacuous;
    uint64_t failures;
    uint64_t disabled;
    uint64_t killed;
} llg_acov_item_t;

typedef struct llg_acov_instance {
    const char* path;
    const char* definition;
    int32_t parent; /* -1 for a top-level instance */
} llg_acov_instance_t;

enum {
    LLG_COVERAGE_CONTROL = 0,
    LLG_COVERAGE_GET_MAX = 1,
    LLG_COVERAGE_GET = 2,
    LLG_COVERAGE_MERGE = 3,
    LLG_COVERAGE_SAVE = 4,
};

void llg_acov_model(llg_acov_item_t* items, size_t n_items, const llg_acov_instance_t* instances,
                    size_t n_instances);
/* One enabled check of an immediate assertion: `passed` is its outcome. */
void llg_acov_check(llg_acov_item_t* item, int32_t passed);
/* $coverage_control/_get_max/_get/_merge/_save. `args` holds the integral
 * arguments; `instance` names the scope (an instance index, -1 $root, -2 the
 * definition named by `text`); merge and save name the database in `text`.
 * Returns the SV_COV_* status or the coverage count. */
int32_t llg_coverage_call(int32_t function, const sv4_t* args, int32_t n_args, int32_t instance,
                          llg_string_t text, int32_t has_text, const char* site);

/* The assertion coverage tables for the VPI bridge (llg_vpi.c, 39.3,
 * 40.5): NULL beyond the bound tables. */
size_t llg_acov_item_count(void);
const llg_acov_item_t* llg_acov_item_at(size_t index);
size_t llg_acov_instance_count(void);
const llg_acov_instance_t* llg_acov_instance_at(size_t index);
/* The instance index of the instance named `path`, or -1. */
int32_t llg_acov_instance_named(const char* path);
/* The items owned directly by `instance` with a nonvacuous success
 * (S46-D4, MODULE semantics). */
size_t llg_acov_covered_in(int32_t instance);
/* vpi_control coverage operations (40.5.4, S46-D10): `control` and `type`
 * are the SV_COV_* values of 40.3.1. `item` >= 0 selects one item;
 * otherwise `instance` (MODULE semantics). Returns the SV_COV_* status. */
int32_t llg_coverage_control_vpi(int32_t control, int32_t type, int32_t instance, int64_t item);
/* vpiCoverageSave (`merge` 0) and vpiCoverageMerge (`merge` 1). */
int32_t llg_coverage_file_vpi(int32_t merge, int32_t type, const char* name);

/* ── FSM coverage (IEEE 1800-2009 40.4, 40.5.3) ──
 *
 * One generated row per FSM that 40.4 pragmas declare, in a model that keeps
 * the coverage tables. llg_fcov_model (after the storage initializers) zeroes
 * the counters, takes the state expression's current value as the first
 * reached state, and watches the storage of every part (llg_value_watch_add),
 * so only the FSMs' own signals pay, one lookup per changing publication. A
 * change of the state expression to a state counts one visit of that state;
 * any other value (unknown bits, or no state) leaves the FSM in no state. A
 * direct change from one state to another also counts that transition, in a
 * table the runtime grows per FSM (40.2.1 b) 3) ii)). A stopped FSM drops
 * its watches. */
typedef struct {
    sv4_t* storage;    /* the part's packed signal storage */
    uint32_t lsb;      /* its first bit in that storage */
    uint32_t size;     /* its bits */
} llg_fcov_part_t;

typedef struct {
    const char* name;  /* the parameter that names the state */
    uint64_t value;
} llg_fcov_state_t;

typedef struct llg_fcov_fsm {
    const char* name;      /* FSM name (40.4.2) */
    const char* full_name;
    /* vpiFsmStateExpression (40.5.3): the hierarchical name of the state
     * signal, with `select` set for the part-select [left:right]; NULL for
     * a concatenation. */
    const char* expression;
    int64_t select_left;
    int64_t select_right;
    uint8_t select;
    uint8_t stopped;       /* run-time: collection stopped (40.3.2.1) */
    uint8_t known;         /* run-time: `value` holds the state expression */
    uint8_t pad;
    const char* file;      /* the `tool state_vector` pragma */
    uint32_t line;
    uint32_t column;
    int32_t instance;      /* coverage instance (llg_acov_instance_t) */
    uint32_t size;         /* state expression bits, 1 to 64 */
    uint32_t n_parts;      /* most significant part first */
    uint32_t n_states;
    const llg_fcov_part_t* parts;
    const llg_fcov_state_t* states;
    uint64_t* visits;      /* n_states counters, generated storage */
    uint64_t value;        /* run-time: the last state expression value */
    int32_t current;       /* run-time: the state index of `value`, or -1 */
    uint32_t n_transitions; /* run-time: observed transitions */
    uint32_t transition_capacity;
    /* run-time: n_transitions rows sorted by (from, to), owned by
     * coverage/fsm.c */
    struct llg_fcov_transition* transitions;
} llg_fcov_fsm_t;

void llg_fcov_model(llg_fcov_fsm_t* fsms, size_t n_fsms);
/* The FSM table for the VPI bridge (llg_vpi.c): NULL beyond the table. */
size_t llg_fcov_count(void);
const llg_fcov_fsm_t* llg_fcov_at(size_t index);
/* The reached states of the FSMs owned directly by `instance` (MODULE
 * semantics, like llg_acov_covered_in). */
size_t llg_fcov_covered_in(int32_t instance);

/* ── Statement and toggle coverage (IEEE 1800-2009 40.2.2, 40.3.2) ──
 *
 * Present only in a model generated with them (decision S46-D13): a
 * `$coverage_*` call names the kind, or the model keeps the VPI catalog.
 *
 * Statement coverage: one generated counter per statement entity, all in
 * one model array (`llg_scov[entity]`) that the statement's code increments
 * each time the statement starts; llg_scov_model binds it before any
 * process runs and keeps per-entity offsets, so STOP, START, RESET and
 * merges never touch the generated code and a stopped entity costs the
 * same increment. The entities' source positions, instances and VPI code
 * rows are packed (llg_scov_packed_t) and decoded on the first query that
 * needs them.
 *
 * Toggle coverage: one generated row per packed net or variable of an
 * instance (decision S46-D14). llg_tcov_model (after the storage
 * initializers) allocates the per-bit state and, when started, watches the
 * storage (llg_value_watch_add): a changing publication updates the bits'
 * 0/1 sightings and their 0->1 / 1->0 counts. A stopped signal drops its
 * watch, so a model whose toggle coverage never starts pays nothing per
 * publication. */
/* The packed statement entity table: `chunk_count` rows of
 * LLG_SCOV_PACK_ROW bytes, each LLG_SCOV_PACK_ROW - 1 payload bytes and a
 * NUL; its payload is a string pool of `pool_bytes` (NUL-terminated file
 * names) followed by the item stream (`item_bytes`), in the varint
 * alphabet of the VPI catalog blob (io.md). Per entity: the file (0: the
 * previous entity's, else pool offset + 1), then zigzag deltas from the
 * previous entity of the line, the column, the VPI code row + 1 (0: none)
 * and the instance (-1: $root); the first entity's predecessor is all zero
 * with instance -1. Layout written by src/sim/emit_c/owned/coverage.rs. */
#define LLG_SCOV_PACK_ROW 4096u
typedef struct llg_scov_packed {
    const char* chunks;
    uint32_t chunk_count;
    uint64_t pool_bytes;
    uint64_t item_bytes;
} llg_scov_packed_t;

typedef struct llg_tcov_signal {
    sv4_t* storage;       /* the signal's packed storage */
    const char* full_name;
    int32_t instance;     /* owning instance index */
    uint32_t width;       /* bits, each a coverable entity */
    int32_t object;       /* VPI catalog row of the net or variable, -1: none */
} llg_tcov_signal_t;

/* `started` is nonzero when the design requests the kind (40.3.2.1:
 * coverage starts at the beginning of simulation); otherwise it stays
 * available but stopped until a START. */
/* `counters` holds `n_items` counters (the runtime zeroes them: a model
 * started again restarts at 0); `items` describes them. */
void llg_scov_model(uint64_t* counters, size_t n_items, const llg_scov_packed_t* items,
                    int32_t started);
void llg_tcov_model(const llg_tcov_signal_t* signals, size_t n_signals, int32_t started);
/* The VPI bridge (llg_vpi.c, 40.5.3). Statement entities: the entity a VPI
 * statement object (code row) stands for, or -1; its execution count while
 * collecting. Toggle signals: the signal of a catalog row, or -1; the
 * covered bits and the 0/1 changes of bits [lsb, lsb + n). */
int64_t llg_scov_at_code(uint32_t code_row);
uint64_t llg_scov_hits(size_t entity);
size_t llg_scov_covered_in(int32_t instance);
int64_t llg_tcov_at_object(int32_t row);
uint32_t llg_tcov_width(size_t signal);
void llg_tcov_bits(size_t signal, uint32_t lsb, uint32_t n, uint64_t* covered, uint64_t* toggles);
size_t llg_tcov_covered_in(int32_t instance);

/* ── VPI assertion callbacks and control (IEEE 1800-2009 39.4, 39.5) ──
 *
 * The attempt events of an item with `watches` reach the hook in the order
 * they happen. An event raised inside the assertion engines (an Observed
 * pass, a disable iff or abort condition change, a control task, a VPI
 * control) is queued and delivered when the engine returns, so a callback
 * may call any VPI routine, assertion control included, and never sees an
 * attempt list half updated. `cb_time` is the time of the event: for an
 * assertion with global clocking future sampled value functions the event
 * is delivered at the following global clock tick (39.4.2.1). `start` is
 * the time the attempt began. */
enum {
    LLG_ACOV_EVENT_START = 0,
    LLG_ACOV_EVENT_SUCCESS = 1,  /* nonvacuous success, or a cover match */
    LLG_ACOV_EVENT_VACUOUS = 2,  /* vacuous success */
    LLG_ACOV_EVENT_FAILURE = 3,  /* also a cover attempt that did not match */
    LLG_ACOV_EVENT_DISABLED = 4, /* disable iff ended the attempt */
    LLG_ACOV_EVENT_KILLED = 5,   /* a control discarded the attempt */
    /* $assertoff/$assertkill (CONTROL_OFF) or $asserton (CONTROL_ON)
     * selected the assertion; `start` is the time of the task. */
    LLG_ACOV_EVENT_CONTROL_OFF = 6,
    LLG_ACOV_EVENT_CONTROL_ON = 7,
};
typedef void (*llg_assertion_watch_fn)(const llg_acov_item_t* item, int32_t event, uint64_t cb_time,
                                       uint64_t start);
void llg_assertion_watch_hook(llg_assertion_watch_fn hook);
/* Add (`delta` 1) or remove (-1) one watch of item `index`. */
void llg_acov_watch(size_t index, int32_t delta);

/* Control bits of an immediate or deferred item (llg_acov_item_t.control). */
enum {
    LLG_ACOV_CTL_OFF = 1,
    LLG_ACOV_CTL_PASS_OFF = 2,
    LLG_ACOV_CTL_VACUOUS_OFF = 4,
    LLG_ACOV_CTL_FAIL_OFF = 8,
};

/* The operations of 39.5.2 on one item; the 39.5.1 system operations apply
 * them to every selected item. RESET, KILL and KILL_ALL discard attempts in
 * progress, which count as killed (40.5.3); KILL and KILL_ALL raise
 * LLG_ACOV_EVENT_KILLED for each, RESET raises none (decision A17-D2). */
enum {
    LLG_ACOV_OP_DISABLE = 0,
    LLG_ACOV_OP_ENABLE = 1,
    LLG_ACOV_OP_RESET = 2,
    LLG_ACOV_OP_KILL = 3,     /* the attempts that began at `start` */
    LLG_ACOV_OP_KILL_ALL = 4, /* every attempt in progress, then disable */
    LLG_ACOV_OP_PASS_OFF = 5,
    LLG_ACOV_OP_PASS_ON = 6,
    LLG_ACOV_OP_FAIL_OFF = 7,
    LLG_ACOV_OP_FAIL_ON = 8,
    LLG_ACOV_OP_VACUOUS_OFF = 9,
    LLG_ACOV_OP_NONVACUOUS_ON = 10,
};
/* Apply `operation` to item `index`. Returns 0 for an index out of range or
 * an unknown operation. */
int32_t llg_acov_control(size_t index, int32_t operation, uint64_t start);
/* Whether item `index` has an attempt in progress that began at `start`
 * (vpiAssertionKill). Attempts of an assertion with global clocking future
 * sampled value functions that are still queued count as present. */
int32_t llg_acov_attempt_at(size_t index, uint64_t start);
/* vpiAssertionSysEnd (39.5.1): from now on no control task or VPI control
 * enables an assertion again. */
void llg_assertions_end(void);

#ifdef __cplusplus
}
#endif

#endif // LLG_RT_H
