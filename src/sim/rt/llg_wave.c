// llg_wave.c — bounded asynchronous VCD/FST waveform writer.
//
// The simulation thread produces records into a 1024-slot ring of exact-width
// snapshots (owned, never borrowed model limbs); one writer thread consumes them,
// with release/acquire publication, and destroys each snapshot after processing,
// ignored and error-path events included. Changes are recorded with the value at
// the end of each time step (IEEE 1364-2001 18.1.4, IEEE 1800-2009 21.7.1.4;
// S47-D1/D2): a store only marks its registration dirty, and the end-of-step call
// snapshots dirty storage. $dumpvars likewise starts at the end of its step
// (18.1.3, 21.7.1.3). A value changed and restored within a step leaves no record
// (S47-D14). The writer keeps the last value per identifier and writes each flush
// in registration order, so the file does not depend on the order of writes within
// a step. Checkpoints follow the step's records, with its final values (S47-D5).
// A model built with LLG_WAVE_DELTAS (S47-D15) writes every change instead, in
// execution order.

#define LLG_PLATFORM_POSIX_2008 1
#include "llg_platform.h"

#include "llg_wave.h"
#include "fstapi.h"

#include <ctype.h>
#include <errno.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "llg_platform_native.h"
#include "llg_msg.h"

#define LLG_WAVE_QUEUE_CAP 1024u
// End-of-step batches up to this size are sorted by insertion; larger ones
// by llg_sort.
#define LLG_WAVE_BATCH_INSERTION_MAX 16u
#define LLG_WAVE_NO_REG UINT32_MAX
#define LLG_WAVE_HIER_SEP '\x1f'

typedef enum {
    EV_FILE,
    EV_SNAPSHOT_BEGIN,
    EV_SNAPSHOT_END,
    EV_OFF,
    EV_FLUSH,
    EV_LIMIT,
    EV_CHANGE_SV4,
    EV_CHANGE_REAL,
    EV_CHANGE_EVENT,
    EV_CLOSE
} event_kind_t;

typedef enum { SNAP_DUMPVARS, SNAP_ON, SNAP_ALL } snapshot_kind_t;
typedef enum { FORMAT_NONE, FORMAT_VCD, FORMAT_FST } wave_format_t;

typedef struct {
    event_kind_t kind;
    uint64_t now;
    uint64_t arg;
    uint32_t first_reg;
    uint8_t snapshot;
    union {
        sv4_t sv4;
        double real;
        char* path;
    } payload;
} wave_event_t;

// How a registration appears in the file. A signal is `wire` like every
// module-level signal; block and subroutine storage is `reg`.
typedef enum { VAR_WIRE, VAR_REG, VAR_REAL, VAR_EVENT } var_kind_t;

typedef struct {
    char* name;
    // One scope-kind letter per name scope, or NULL for all modules; model
    // storage, not owned.
    const char* scopes;
    void* ptr;
    uint32_t width;
    uint32_t next_alias;
    // On the first registration of a storage address: the selected alias
    // whose identifier code carries the address's values, or LLG_WAVE_NO_REG.
    // Fixed when the dump starts; producer-only afterwards.
    uint32_t dump_reg;
    uint8_t is_real;
    uint8_t var_kind;
    uint8_t selected;
    // Producer-only: queued in `dirty` for the end of the current time step.
    uint8_t dirty;
} registration_t;

// Producer-side dump state (S47-D3..D6). IDLE: no $dumpvars yet, nothing is
// written. PENDING: a $dumpvars ran in the current time step; the dump starts
// at the end of the step. ON/OFF: started, value changes recorded or not.
typedef enum { DUMP_IDLE, DUMP_PENDING, DUMP_ON, DUMP_OFF } dump_state_t;

typedef struct {
    void* key;
    uint32_t first_reg;
    // The address's last alias in registration order: appends are O(1).
    uint32_t last_reg;
} map_entry_t;


#ifndef LLG_WAVE_DELTAS
// Writer-owned: the last value written for one identifier code.
typedef struct {
    union {
        sv4_t packed;
        double real;
    } value;
    uint8_t known;
} written_value_t;
#endif

typedef struct {
    FILE* file;
    void* fst;
    wave_format_t format;
    char* path;
    fstHandle* fst_handles;
    char* packed_text;
    size_t packed_text_cap;
    uint64_t last_time;
    uint64_t bytes_written;
    uint64_t byte_limit;
    int32_t have_time;
    int32_t header_written;
    // The declarations are written whole: $dumplimit stops value dumping,
    // not the header (S47-D8).
    int32_t in_header;
    int32_t active;
    int32_t snapshot_open;
    int32_t limit_reached;
#ifndef LLG_WAVE_DELTAS
    // The end-of-step records of the current flush, in arrival order (`arg`
    // holds the position) until they are sorted and written.
    wave_event_t* batch;
    uint32_t batch_count;
    uint32_t batch_cap;
    // Indexed by registration; allocated with the first record.
    written_value_t* written;
#endif
} writer_t;

typedef struct {
    registration_t* regs;
    uint32_t reg_count;
    uint32_t reg_cap;
    map_entry_t* map;
    uint32_t map_cap;
    // Open-addressed set of registration index + 1 by name, for the
    // duplicate-name check; registration ends at the freeze, which frees it.
    uint32_t* names;
    uint32_t names_cap;
    uint64_t precision_fs;
    wave_event_t queue[LLG_WAVE_QUEUE_CAP];
    llg_atomic_u64_t head;
    llg_atomic_u64_t tail;
    llg_atomic_u64_t ack;
    llg_atomic_int_t error;
    llg_atomic_int_t worker_alive;
    llg_atomic_int_t producer_waiting;
    llg_atomic_int_t consumer_waiting;
    llg_mutex_t mutex;
    llg_cond_t not_empty;
    llg_cond_t not_full;
    llg_cond_t ack_changed;
    llg_thread_t worker;
    llg_thread_id_t producer;
    int32_t initialized;
    int32_t worker_started;
    dump_state_t dump_state;
    // A $dumpoff executed while the start is pending: the dump starts in the
    // off state (S47-D5).
    int32_t pending_off;
    // The dump state this time step started in: the file records value
    // changes in the step when it is DUMP_ON. Controls change `dump_state`
    // at once and the file at the end of the step. An enum compared with
    // DUMP_ON, like the test it replaces, keeps the per-change check one
    // compare.
    dump_state_t step_state;
    // The end of this time step has work besides the dirty records: the
    // pending start of the dump, or a $dumpon, $dumpoff or $dumpall. One
    // flag keeps the end-of-step check of a step without either as cheap as
    // the single pending-start test it replaces.
    int32_t slot_work;
    // A $dumpall ran while the dump state was on in this time step.
    int32_t pending_all;
    // Whether EV_FILE was queued; later $dumpfile calls are ignored.
    int32_t file_sent;
    uint64_t dump_start_time;
    // Last $dumpfile name before the dump starts (S47-D7), or NULL for the
    // default `dump.vcd`.
    char* pending_file;
    // Registrations changed during the current time step, in first-change
    // order; capacity reg_count, allocated with the frozen map.
    uint32_t* dirty;
    uint32_t dirty_count;
    // A report raised on the writer thread, printed by the simulation thread
    // (0 none, 1 waiting, 2 printed). Simulation output such as the $finish
    // line is written in several stdio calls, so a report printed from the
    // writer thread could land inside one of its lines.
    llg_atomic_int_t deferred_report;
    char deferred_text[2048];
    // One-time warnings for ignored controls.
    int32_t warned_dumpvars;
    int32_t warned_dumpfile;
    // Set by llg_wave_start: the driver chose the file and selection, so the
    // design's $dumpfile/$dumpvars calls are ignored.
    int32_t driver_selection;
    // Run-time placement read at init, before the writer thread starts; this
    // unit stays independent of the scheduler runtime.
    char* out_dir;        // LLG_SIM_OUT_DIR, or NULL
    char* file_override;  // LLG_SIM_WAVE_FILE, else the llg_wave_start file, or NULL
} wave_state_t;

static wave_state_t g_wave;

static char* wave_strdup(const char* s) {
    size_t n = strlen(s) + 1u;
    char* copy = (char*)malloc(n);
    if (copy) memcpy(copy, s, n);
    return copy;
}

// The message text of a report; llg_msg renders and writes it in one call.
static void wave_format(char* line, size_t size, const char* fmt, va_list ap) {
    int32_t written = vsnprintf(line, size, fmt, ap);
    if (written < 0) line[0] = 0;
    // A registered name carries the internal hierarchy separator; a message
    // shows the path as the design writes it.
    for (char* at = line; *at; at++)
        if (*at == LLG_WAVE_HIER_SEP) *at = '.';
}

// Only the simulation thread prints; the writer thread leaves its report for
// llg_wave_slot_end or llg_wave_close. Before llg_wave_model_init no writer
// exists and the caller is the simulation thread.
static int32_t on_simulation_thread(void) {
    return !g_wave.initialized || llg_thread_equal(g_wave.producer, llg_thread_self());
}

static void print_deferred_report(void) {
    if (llg_atomic_int_load(&g_wave.deferred_report) != 1) return;
    llg_msg(LLG_MSG_WAVEFORM, NULL, "%s", g_wave.deferred_text);
    llg_atomic_int_store(&g_wave.deferred_report, 2);
}

static void wave_error(const char* fmt, ...) {
    if (!llg_atomic_int_cas(&g_wave.error, 0, 1)) return;
    va_list ap;
    va_start(ap, fmt);
    if (on_simulation_thread()) {
        char line[2048];
        wave_format(line, sizeof(line), fmt, ap);
        llg_msg(LLG_MSG_WAVEFORM, NULL, "%s", line);
    } else {
        // The error CAS admits one report, so the text has a single writer;
        // the release store publishes it to the acquire load above. The
        // simulation thread renders it (and counts it) later.
        wave_format(g_wave.deferred_text, sizeof(g_wave.deferred_text), fmt, ap);
        llg_atomic_int_store(&g_wave.deferred_report, 1);
    }
    va_end(ap);
}

// Ignored controls warn once per kind and leave the dump running. Times are
// written like VCD timestamps, in design precision ticks. Warnings come only
// from the simulation thread.
static void wave_warning(int32_t* once, const char* fmt, ...) {
    if (*once) return;
    *once = 1;
    char line[2048];
    va_list ap;
    va_start(ap, fmt);
    wave_format(line, sizeof(line), fmt, ap);
    va_end(ap);
    llg_msg(LLG_MSG_RUNTIME_WARNING, NULL, "waveform: %s", line);
}

static int32_t require_producer(const char* operation) {
    if (!g_wave.initialized) {
        llg_msg(LLG_MSG_WAVEFORM, NULL, "%s called before llg_wave_model_init", operation);
        return 0;
    }
    if (!llg_thread_equal(g_wave.producer, llg_thread_self())) {
        wave_error("%s called from a second producer thread", operation);
        return 0;
    }
    return 1;
}

static uint32_t hash_ptr(const void* ptr) {
    uintptr_t x = (uintptr_t)ptr;
    x ^= x >> 33;
    x *= (uintptr_t)0xff51afd7ed558ccdULL;
    x ^= x >> 33;
    return (uint32_t)x;
}

static uint32_t hash_name(const char* name) {
    uint64_t x = 0xcbf29ce484222325ULL;
    for (const char* p = name; *p; p++) {
        x ^= (uint8_t)*p;
        x *= 0x100000001b3ULL;
    }
    x ^= x >> 33;
    x *= 0xff51afd7ed558ccdULL;
    x ^= x >> 33;
    return (uint32_t)x;
}

static uint32_t name_slot(const char* name) {
    uint32_t slot = hash_name(name) & (g_wave.names_cap - 1u);
    while (g_wave.names[slot] &&
           strcmp(g_wave.regs[g_wave.names[slot] - 1u].name, name) != 0)
        slot = (slot + 1u) & (g_wave.names_cap - 1u);
    return slot;
}

// Keeps the name set at most half full for `count` names; it is rebuilt from
// the registrations, so it also comes back after the freeze released it.
static int32_t reserve_names(uint32_t count) {
    if ((uint64_t)count * 2u <= g_wave.names_cap) return 1;
    if (count > (UINT32_MAX >> 2)) return 0;
    uint32_t cap = g_wave.names_cap ? g_wave.names_cap : 64u;
    while (cap < count * 2u) cap <<= 1u;
    uint32_t* names = (uint32_t*)calloc(cap, sizeof(uint32_t));
    if (!names) return 0;
    free(g_wave.names);
    g_wave.names = names;
    g_wave.names_cap = cap;
    for (uint32_t i = 0; i < g_wave.reg_count; i++)
        g_wave.names[name_slot(g_wave.regs[i].name)] = i + 1u;
    return 1;
}

static int32_t freeze_registrations(void) {
    uint32_t cap = 8u;
    while (cap < g_wave.reg_count * 2u) cap <<= 1u;
    g_wave.map = (map_entry_t*)calloc(cap, sizeof(map_entry_t));
    if (!g_wave.map) {
        wave_error("out of memory while freezing signal registrations");
        return 0;
    }
    g_wave.map_cap = cap;
    g_wave.dirty = (uint32_t*)malloc(
        (size_t)(g_wave.reg_count ? g_wave.reg_count : 1u) * sizeof(uint32_t));
    if (!g_wave.dirty) {
        wave_error("out of memory while freezing signal registrations");
        return 0;
    }
    for (uint32_t i = 0; i < g_wave.reg_count; i++) {
        registration_t* reg = &g_wave.regs[i];
        uint32_t slot = hash_ptr(reg->ptr) & (cap - 1u);
        while (g_wave.map[slot].key && g_wave.map[slot].key != reg->ptr)
            slot = (slot + 1u) & (cap - 1u);
        if (!g_wave.map[slot].key) {
            g_wave.map[slot].key = reg->ptr;
            g_wave.map[slot].first_reg = i;
            g_wave.map[slot].last_reg = i;
        } else {
            uint32_t first = g_wave.map[slot].first_reg;
            if (g_wave.regs[first].is_real != reg->is_real ||
                g_wave.regs[first].width != reg->width) {
                wave_error("aliases of `%s` have incompatible waveform types",
                           reg->name);
                return 0;
            }
            g_wave.regs[g_wave.map[slot].last_reg].next_alias = i;
            g_wave.map[slot].last_reg = i;
        }
    }
    free(g_wave.names);
    g_wave.names = NULL;
    g_wave.names_cap = 0;
    return 1;
}

static uint32_t lookup_registration(const void* ptr) {
    if (!g_wave.map_cap || !ptr) return LLG_WAVE_NO_REG;
    uint32_t slot = hash_ptr(ptr) & (g_wave.map_cap - 1u);
    while (g_wave.map[slot].key) {
        if (g_wave.map[slot].key == ptr) return g_wave.map[slot].first_reg;
        slot = (slot + 1u) & (g_wave.map_cap - 1u);
    }
    return LLG_WAVE_NO_REG;
}

static void event_destroy(wave_event_t* event) {
    if (event->kind == EV_CHANGE_SV4)
        sv4_destroy(&event->payload.sv4);
    else if (event->kind == EV_FILE) free(event->payload.path);
    *event = (wave_event_t){0};
}

// Destination is an empty ring slot or a new local. Clearing source is part of
// the transfer; it must happen before publishing head/tail to the other thread.
static void event_move(wave_event_t* destination, wave_event_t* source) {
    *destination = *source;
    *source = (wave_event_t){0};
}

// The waiting flags form a Dekker handshake: each side stores (index or flag)
// and then loads the other side's variable. Release/acquire alone lets both
// loads observe stale values (x86 store buffering), so a parked thread could
// miss the publication and its wakeup; a lost wakeup before close's join or a
// flush acknowledgement wait deadlocks the model. llg_atomic_store_load_fence
// after each store guarantees that at least one side observes the other.

// Consumes the event, including its snapshot allocation.
static void queue_push(wave_event_t* event) {
    uint64_t head = llg_atomic_u64_load(&g_wave.head);
    uint64_t tail = llg_atomic_u64_load(&g_wave.tail);
    if (head - tail >= LLG_WAVE_QUEUE_CAP) {
        llg_mutex_lock(&g_wave.mutex);
        llg_atomic_int_store(&g_wave.producer_waiting, 1);
        llg_atomic_store_load_fence();
        while (head - llg_atomic_u64_load(&g_wave.tail) >= LLG_WAVE_QUEUE_CAP) {
            llg_cond_wait(&g_wave.not_full, &g_wave.mutex);
            head = llg_atomic_u64_load(&g_wave.head);
        }
        llg_atomic_int_store(&g_wave.producer_waiting, 0);
        llg_mutex_unlock(&g_wave.mutex);
    }

    event_move(&g_wave.queue[head % LLG_WAVE_QUEUE_CAP], event);
    llg_atomic_u64_store(&g_wave.head, head + 1u);
    llg_atomic_store_load_fence();
    if (llg_atomic_int_load(&g_wave.consumer_waiting)) {
        llg_mutex_lock(&g_wave.mutex);
        llg_cond_signal(&g_wave.not_empty);
        llg_mutex_unlock(&g_wave.mutex);
    }
}

static wave_event_t queue_pop(void) {
    uint64_t tail = llg_atomic_u64_load(&g_wave.tail);
    uint64_t head = llg_atomic_u64_load(&g_wave.head);
    if (tail == head) {
        llg_mutex_lock(&g_wave.mutex);
        llg_atomic_int_store(&g_wave.consumer_waiting, 1);
        llg_atomic_store_load_fence();
        while (tail == llg_atomic_u64_load(&g_wave.head)) {
            llg_cond_wait(&g_wave.not_empty, &g_wave.mutex);
            tail = llg_atomic_u64_load(&g_wave.tail);
        }
        llg_atomic_int_store(&g_wave.consumer_waiting, 0);
        llg_mutex_unlock(&g_wave.mutex);
    }

    wave_event_t event = {0};
    event_move(&event, &g_wave.queue[tail % LLG_WAVE_QUEUE_CAP]);
    llg_atomic_u64_store(&g_wave.tail, tail + 1u);
    llg_atomic_store_load_fence();
    if (llg_atomic_int_load(&g_wave.producer_waiting)) {
        llg_mutex_lock(&g_wave.mutex);
        llg_cond_signal(&g_wave.not_full);
        llg_mutex_unlock(&g_wave.mutex);
    }
    return event;
}

static const char* path_extension(const char* path) {
    const char* dot = strrchr(path, '.');
    const char* slash = strrchr(path, '/');
    const char* backslash = strrchr(path, '\\');
    if (!dot || (slash && dot < slash) || (backslash && dot < backslash))
        return "";
    return dot;
}

static int32_t extension_is(const char* ext, const char* wanted) {
    while (*ext && *wanted) {
        if (tolower((uint8_t)*ext++) != tolower((uint8_t)*wanted++))
            return 0;
    }
    return *ext == 0 && *wanted == 0;
}

// Encode one source identifier component without loss. `$` is reserved as the
// escape prefix and therefore encoded itself; this makes the transformation
// injective (`a-b`, `a_b`, and `a$b` can never collapse to one trace name).
// A leading-digit marker is likewise unambiguous because a source `$` never
// passes through literally.  Hierarchy boundaries are handled separately.
static char* serialize_identifier(const char* src, size_t len) {
    static const char hex[] = "0123456789ABCDEF";
    if (len > (SIZE_MAX - 8u) / 3u) {
        wave_error("waveform identifier is too long");
        return NULL;
    }
    char* dst = (char*)malloc(len * 3u + 8u);
    if (!dst) {
        wave_error("out of memory while serializing waveform hierarchy");
        return NULL;
    }
    size_t out = 0;
    if (!len) {
        memcpy(dst, "$01", 3u);
        out = 3u;
    } else if (src[0] >= '0' && src[0] <= '9') {
        memcpy(dst, "$00", 3u);
        out = 3u;
    }
    for (size_t i = 0; i < len; i++) {
        uint8_t c = (uint8_t)src[i];
        int32_t ascii_alnum = (c >= 'a' && c <= 'z') ||
                          (c >= 'A' && c <= 'Z') ||
                          (c >= '0' && c <= '9');
        if (ascii_alnum || c == '_') {
            dst[out++] = (char)c;
        } else {
            dst[out++] = '$';
            dst[out++] = hex[c >> 4u];
            dst[out++] = hex[c & 0x0fu];
        }
    }
    dst[out] = 0;
    return dst;
}

static void compact_id(uint32_t value, char out[8]) {
    size_t n = 0;
    do {
        out[n++] = (char)('!' + (value % 94u));
        value /= 94u;
    } while (value && n < 7u);
    out[n] = 0;
}

static void precision_string(uint64_t fs, char out[32]) {
    static const struct { uint64_t fs; const char* name; } units[] = {
        {1000000000000000ULL, "s"}, {1000000000000ULL, "ms"},
        {1000000000ULL, "us"}, {1000000ULL, "ns"},
        {1000ULL, "ps"}, {1ULL, "fs"}
    };
    if (!fs) fs = 1;
    for (size_t i = 0; i < sizeof(units) / sizeof(units[0]); i++) {
        if (fs % units[i].fs) continue;
        uint64_t scale = fs / units[i].fs;
        if (scale == 1u || scale == 10u || scale == 100u) {
            (void)snprintf(out, 32u, "%llu%s", (unsigned long long)scale,
                           units[i].name);
            return;
        }
    }
    (void)snprintf(out, 32u, "%llufs", (unsigned long long)fs);
}

static int32_t writer_raw(writer_t* w, const char* bytes, size_t len) {
    if (fwrite(bytes, 1u, len, w->file) != len) {
        wave_error("write failed for `%s`: %s", w->path, strerror(errno));
        return 0;
    }
    w->bytes_written += len;
    return 1;
}

// The first record that does not fit stops the dump. An open checkpoint is
// closed so the file stays well-formed, and a comment records the stop
// (IEEE 1364-2001 18.1.5); these closing bytes may pass the limit.
static void writer_limit_reached(writer_t* w) {
    static const char comment[] = "$comment\n  dump limit reached\n$end\n";
    w->limit_reached = 1;
    if (w->snapshot_open && !writer_raw(w, "$end\n", 5u)) return;
    w->snapshot_open = 0;
    (void)writer_raw(w, comment, sizeof(comment) - 1u);
}

static int32_t writer_fits(writer_t* w, size_t len) {
    if (!w->byte_limit || w->in_header) return 1;
    if (w->bytes_written <= w->byte_limit &&
        len <= w->byte_limit - w->bytes_written)
        return 1;
    writer_limit_reached(w);
    return 0;
}

static int32_t writer_bytes(writer_t* w, const char* bytes, size_t len) {
    if (!w->file || w->limit_reached) return 0;
    if (!writer_fits(w, len)) return 0;
    return writer_raw(w, bytes, len);
}

/* Writes "<prefix><bits> <id>\n" as one record without a width-scaled
 * buffer: the whole record is checked against the byte limit first, so a
 * limit never leaves a truncated value change, then the pieces go straight
 * to the stream. */
static int32_t writer_value_record(writer_t* w, const char* prefix, size_t prefix_len,
                               const char* bits, size_t bits_len,
                               const char* id) {
    size_t id_len = strlen(id);
    size_t total = prefix_len + bits_len + (bits_len ? 1u : 0u) + id_len + 1u;
    if (!w->file || w->limit_reached) return 0;
    if (!writer_fits(w, total)) return 0;
    return writer_raw(w, prefix, prefix_len) &&
           writer_raw(w, bits, bits_len) &&
           (!bits_len || writer_raw(w, " ", 1u)) &&
           writer_raw(w, id, id_len) && writer_raw(w, "\n", 1u);
}

static int32_t writer_printf(writer_t* w, const char* fmt, ...) {
    char buf[4096];
    va_list ap;
    va_start(ap, fmt);
    int32_t n = vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    if (n < 0 || (size_t)n >= sizeof(buf)) {
        wave_error("internal VCD record exceeded its fixed buffer");
        return 0;
    }
    return writer_bytes(w, buf, (size_t)n);
}

static uint32_t canonical_index(uint32_t reg_index) {
    return lookup_registration(g_wave.regs[reg_index].ptr);
}

static uint32_t selected_canonical(uint32_t reg_index) {
    uint32_t first = canonical_index(reg_index);
    if (first == LLG_WAVE_NO_REG) return first;
    for (uint32_t i = first; i != LLG_WAVE_NO_REG;
         i = g_wave.regs[i].next_alias) {
        if (g_wave.regs[i].selected) return i;
    }
    return LLG_WAVE_NO_REG;
}

// The selected_canonical of every registration, or NULL after reporting.
// Each alias chain is walked twice from its first registration, so the table
// is linear in the registrations however many aliases an address has.
static uint32_t* canonical_table(void) {
    uint32_t* table = (uint32_t*)malloc(
        (size_t)(g_wave.reg_count ? g_wave.reg_count : 1u) * sizeof(uint32_t));
    if (!table) {
        wave_error("out of memory while ordering waveform aliases");
        return NULL;
    }
    for (uint32_t i = 0; i < g_wave.reg_count; i++) {
        if (canonical_index(i) != i) continue;
        uint32_t chosen = selected_canonical(i);
        for (uint32_t j = i; j != LLG_WAVE_NO_REG; j = g_wave.regs[j].next_alias)
            table[j] = chosen;
    }
    return table;
}

static uint32_t separator_count(const char* name) {
    uint32_t count = 0;
    if (!name) return 0;
    for (const char* p = name; *p; p++)
        if (*p == LLG_WAVE_HIER_SEP) count++;
    return count;
}

static int32_t valid_hierarchy_name(const char* name) {
    if (!name || !*name || name[0] == LLG_WAVE_HIER_SEP) return 0;
    size_t length = strlen(name);
    if (name[length - 1u] == LLG_WAVE_HIER_SEP) return 0;
    for (size_t i = 1u; i < length; i++) {
        if (name[i] == LLG_WAVE_HIER_SEP &&
            name[i - 1u] == LLG_WAVE_HIER_SEP)
            return 0;
    }
    return 1;
}

static int32_t registration_matches(const registration_t* reg, const char* selection,
                                uint32_t depth) {
    if (!reg || !valid_hierarchy_name(reg->name) ||
        !valid_hierarchy_name(selection))
        return 0;
    size_t registration_len = strlen(reg->name);
    size_t selection_len = strlen(selection);
    if (selection_len > registration_len ||
        memcmp(reg->name, selection, selection_len) != 0)
        return 0;
    if (registration_len == selection_len) return 1;
    const char* rest = reg->name + selection_len;
    // A selected array or loop generate block covers its indexed elements
    // (`mem[3]`, `g[0]`); below an element scope the depth counts as below
    // the selection itself.
    while (*rest == '[') {
        const char* close = strchr(rest, ']');
        if (!close) return 0;
        rest = close + 1;
    }
    if (*rest == 0) return 1;
    if (*rest != LLG_WAVE_HIER_SEP) return 0;
    if (depth == 0) return 1;
    uint32_t reg_depth = separator_count(reg->name);
    uint32_t selection_depth = separator_count(selection);
    return reg_depth >= selection_depth &&
           reg_depth - selection_depth <= depth;
}

// Adds one $dumpvars call's selection: every call of the step contributes
// (S47-D3). Without names, `depth` levels below every top-level scope are
// selected, all of them for depth 0 (S47-D4).
static void select_registrations(uint32_t depth, const char* const* names,
                                 uint32_t name_count) {
    for (uint32_t i = 0; i < g_wave.reg_count; i++) {
        registration_t* reg = &g_wave.regs[i];
        if (reg->selected) continue;
        reg->selected = name_count == 0 &&
                        (depth == 0 || separator_count(reg->name) <= depth);
        if (reg->selected) continue;
        for (uint32_t name_index = 0; name_index < name_count; name_index++) {
            if (names[name_index] &&
                registration_matches(reg, names[name_index], depth)) {
                reg->selected = 1;
                break;
            }
        }
    }
}

static uint32_t scope_count(const char* name) {
    uint32_t count = 0;
    for (const char* p = name; *p; p++)
        if (*p == LLG_WAVE_HIER_SEP) count++;
    return count;
}

static void scope_segment(const char* name, uint32_t wanted, const char** start,
                          size_t* len) {
    const char* part = name;
    for (uint32_t i = 0; i < wanted; i++) {
        const char* separator = strchr(part, LLG_WAVE_HIER_SEP);
        if (!separator) {
            *start = part;
            *len = strlen(part);
            return;
        }
        part = separator + 1;
    }
    const char* dot = strchr(part, LLG_WAVE_HIER_SEP);
    *start = part;
    *len = dot ? (size_t)(dot - part) : strlen(part);
}

static uint32_t common_scope_count(const char* a, const char* b) {
    if (!a || !b) return 0;
    uint32_t limit = scope_count(a);
    uint32_t b_count = scope_count(b);
    if (b_count < limit) limit = b_count;
    uint32_t common = 0;
    while (common < limit) {
        const char* a_part;
        const char* b_part;
        size_t a_len;
        size_t b_len;
        scope_segment(a, common, &a_part, &a_len);
        scope_segment(b, common, &b_part, &b_len);
        if (a_len != b_len || memcmp(a_part, b_part, a_len) != 0) break;
        common++;
    }
    return common;
}

static int32_t registration_name_compare(const void* lhs, const void* rhs) {
    uint32_t a = *(const uint32_t*)lhs;
    uint32_t b = *(const uint32_t*)rhs;
    int32_t order = strcmp(g_wave.regs[a].name, g_wave.regs[b].name);
    if (order) return order;
    return a < b ? -1 : a > b;
}

static uint32_t* sorted_registrations(void) {
    uint32_t* order = (uint32_t*)malloc(
        (size_t)(g_wave.reg_count ? g_wave.reg_count : 1u) * sizeof(uint32_t));
    if (!order) {
        wave_error("out of memory while ordering waveform hierarchy");
        return NULL;
    }
    for (uint32_t i = 0; i < g_wave.reg_count; i++) order[i] = i;
    llg_sort(order, g_wave.reg_count, sizeof(uint32_t), registration_name_compare);
    return order;
}

static char* literal_identifier(const char* src, size_t len) {
    char* dst = (char*)malloc(len + 1u);
    if (!dst) {
        wave_error("out of memory while serializing waveform hierarchy");
        return NULL;
    }
    memcpy(dst, src, len);
    dst[len] = 0;
    return dst;
}

// The `$scope` keyword and FST scope type of one scope letter.
static const char* vcd_scope_kind(char kind) {
    switch (kind) {
        case 'b':
        case 'B': return "begin";
        case 'k':
        case 'K': return "fork";
        case 't': return "task";
        case 'f': return "function";
        default: return "module";
    }
}

static enum fstScopeType fst_scope_kind(char kind) {
    switch (kind) {
        case 'b':
        case 'B': return FST_ST_VCD_BEGIN;
        case 'k':
        case 'K': return FST_ST_VCD_FORK;
        case 't': return FST_ST_VCD_TASK;
        case 'f': return FST_ST_VCD_FUNCTION;
        default: return FST_ST_VCD_MODULE;
    }
}

static void scope_transition(writer_t* w, const char* previous,
                             const registration_t* next) {
    const char* current = next ? next->name : NULL;
    uint32_t previous_count = previous ? scope_count(previous) : 0;
    uint32_t current_count = current ? scope_count(current) : 0;
    uint32_t common = common_scope_count(previous, current);
    for (uint32_t i = common; i < previous_count; i++) {
        if (w->format == FORMAT_VCD) writer_printf(w, "$upscope $end\n");
        else fstWriterSetUpscope(w->fst);
    }
    for (uint32_t i = common; i < current_count; i++) {
        const char* part;
        size_t len;
        scope_segment(current, i, &part, &len);
        char kind = next->scopes ? next->scopes[i] : 'm';
        // A generated name has its `$` written; serialized source names never
        // do, so the two cannot collide.
        char* serialized = kind == 'B' || kind == 'K' ? literal_identifier(part, len)
                                                      : serialize_identifier(part, len);
        if (!serialized) return;
        if (w->format == FORMAT_VCD) {
            const char* keyword = vcd_scope_kind(kind);
            writer_bytes(w, "$scope ", 7u);
            writer_bytes(w, keyword, strlen(keyword));
            writer_bytes(w, " ", 1u);
            writer_bytes(w, serialized, strlen(serialized));
            writer_bytes(w, " $end\n", 6u);
        } else {
            fstWriterSetScope(w->fst, fst_scope_kind(kind), serialized, NULL);
        }
        free(serialized);
    }
}

static char* leaf_name(const char* name) {
    const char* leaf = strrchr(name, LLG_WAVE_HIER_SEP);
    leaf = leaf ? leaf + 1 : name;
    return serialize_identifier(leaf, strlen(leaf));
}

static void vcd_var(writer_t* w, uint32_t reg_index, uint32_t canonical) {
    const registration_t* reg = &g_wave.regs[reg_index];
    char* serialized = leaf_name(reg->name);
    if (!serialized) return;
    char id[8];
    compact_id(canonical, id);
    switch ((var_kind_t)reg->var_kind) {
        case VAR_REAL: writer_printf(w, "$var real 64 %s ", id); break;
        case VAR_EVENT: writer_printf(w, "$var event 1 %s ", id); break;
        case VAR_REG: writer_printf(w, "$var reg %" PRIu32 " %s ", reg->width, id); break;
        case VAR_WIRE: writer_printf(w, "$var wire %" PRIu32 " %s ", reg->width, id); break;
    }
    writer_bytes(w, serialized, strlen(serialized));
    writer_bytes(w, " $end\n", 6u);
    free(serialized);
}

static void vcd_header(writer_t* w) {
    char timescale[32];
    precision_string(g_wave.precision_fs, timescale);
    writer_printf(w, "$date\n  reproducible build\n$end\n");
    writer_printf(w, "$version\n  Lapligence asynchronous waveform writer\n$end\n");
    writer_printf(w, "$timescale %s $end\n", timescale);
    uint32_t* canonical = canonical_table();
    if (!canonical) return;
    uint32_t* order = sorted_registrations();
    if (!order) {
        free(canonical);
        return;
    }
    const char* previous = NULL;
    for (uint32_t pos = 0; pos < g_wave.reg_count; pos++) {
        uint32_t i = order[pos];
        if (!g_wave.regs[i].selected) continue;
        scope_transition(w, previous, &g_wave.regs[i]);
        vcd_var(w, i, canonical[i]);
        previous = g_wave.regs[i].name;
    }
    scope_transition(w, previous, NULL);
    free(order);
    free(canonical);
    writer_printf(w, "$enddefinitions $end\n");
}

static void fst_header(writer_t* w) {
    char timescale[32];
    precision_string(g_wave.precision_fs, timescale);
    fstWriterSetVersion(w->fst, "Lapligence asynchronous waveform writer");
    fstWriterSetDate(w->fst, "reproducible build");
    fstWriterSetTimescaleFromString(w->fst, timescale);
    fstWriterSetParallelMode(w->fst, 0);
    fstWriterSetPackType(w->fst, FST_WR_PT_ZLIB);
    w->fst_handles = (fstHandle*)calloc(g_wave.reg_count ? g_wave.reg_count : 1u,
                                        sizeof(fstHandle));
    if (!w->fst_handles) {
        wave_error("out of memory while creating FST handles");
        return;
    }
    uint32_t* canonical_of = canonical_table();
    uint32_t* order = canonical_of ? sorted_registrations() : NULL;
    if (!order) {
        free(canonical_of);
        return;
    }
    const char* previous = NULL;
    for (uint32_t pos = 0; pos < g_wave.reg_count; pos++) {
        uint32_t i = order[pos];
        const registration_t* reg = &g_wave.regs[i];
        if (!reg->selected) continue;
        scope_transition(w, previous, reg);
        char* serialized = leaf_name(reg->name);
        if (!serialized) {
            free(order);
            free(canonical_of);
            return;
        }
        uint32_t canonical = canonical_of[i];
        fstHandle alias = w->fst_handles[canonical];
        enum fstVarType type = FST_VT_VCD_WIRE;
        if (reg->var_kind == VAR_REAL) type = FST_VT_VCD_REAL;
        else if (reg->var_kind == VAR_REG) type = FST_VT_VCD_REG;
        else if (reg->var_kind == VAR_EVENT) type = FST_VT_VCD_EVENT;
        fstHandle handle = fstWriterCreateVar(
            w->fst, type, FST_VD_IMPLICIT, reg->is_real ? 64u : reg->width,
            serialized, alias);
        free(serialized);
        if (!handle) {
            wave_error("failed to create FST variable `%s`", reg->name);
            free(order);
            free(canonical_of);
            return;
        }
        if (!alias) w->fst_handles[canonical] = handle;
        w->fst_handles[i] = handle;
        previous = reg->name;
    }
    scope_transition(w, previous, NULL);
    free(order);
    free(canonical_of);
}

static void writer_close_file(writer_t* w) {
    if (w->fst) {
        fstWriterClose(w->fst);
        w->fst = NULL;
    }
    if (w->file) {
        if (fclose(w->file) != 0)
            wave_error("close failed for `%s`: %s", w->path, strerror(errno));
        w->file = NULL;
    }
    free(w->fst_handles);
    w->fst_handles = NULL;
    free(w->path);
    w->path = NULL;
    free(w->packed_text);
    w->packed_text = NULL;
    w->packed_text_cap = 0;
    w->format = FORMAT_NONE;
}

static int32_t writer_open_resolved(writer_t* w, const char* path);

// LLG_SIM_WAVE_FILE replaces the requested name; a relative result is placed
// under LLG_SIM_OUT_DIR (created by runtime initialization).
static char* wave_output_path(const char* requested) {
    const char* name = g_wave.file_override ? g_wave.file_override : requested;
    if (!g_wave.out_dir || name[0] == '\0' || llg_path_is_absolute(name))
        return wave_strdup(name);
    size_t dir_len = strlen(g_wave.out_dir);
    size_t name_len = strlen(name);
    char* joined = (char*)malloc(dir_len + name_len + 2u);
    if (!joined) return NULL;
    memcpy(joined, g_wave.out_dir, dir_len);
    joined[dir_len] = '/';
    memcpy(joined + dir_len + 1u, name, name_len + 1u);
    return joined;
}

static int32_t writer_open(writer_t* w, const char* requested) {
    if (w->format != FORMAT_NONE) {
        wave_error("$dumpfile cannot change `%s` to `%s` after writing started",
                   w->path, requested);
        return 0;
    }
    char* path = wave_output_path(requested);
    if (!path) {
        wave_error("out of memory while opening `%s`", requested);
        return 0;
    }
    int32_t ok = writer_open_resolved(w, path);
    free(path);
    return ok;
}

// `.fst` (any case) selects FST; every other name is a VCD file, like the
// LRM's own `dump1.dump` and `verilog.dump` examples (S47-D7).
static int32_t writer_open_resolved(writer_t* w, const char* path) {
    w->format = extension_is(path_extension(path), ".fst") ? FORMAT_FST : FORMAT_VCD;
    w->path = wave_strdup(path);
    if (!w->path) {
        wave_error("out of memory while opening `%s`", path);
        return 0;
    }
    if (w->format == FORMAT_VCD) {
        w->file = fopen(path, "wb");
        if (!w->file) {
            wave_error("cannot open `%s`: %s", path, strerror(errno));
            w->format = FORMAT_NONE;
            return 0;
        }
    } else {
        w->fst = fstWriterCreate(path, 1);
        if (!w->fst) {
            wave_error("cannot create FST file `%s`", path);
            w->format = FORMAT_NONE;
            return 0;
        }
        if (w->byte_limit) fstWriterSetDumpSizeLimit(w->fst, w->byte_limit);
    }
    return !llg_atomic_int_load(&g_wave.error);
}

static int32_t writer_write_header(writer_t* w) {
    if (w->header_written) return 1;
    w->in_header = 1;
    if (w->format == FORMAT_VCD) vcd_header(w);
    else if (w->format == FORMAT_FST) fst_header(w);
    w->in_header = 0;
    w->header_written = 1;
    return !llg_atomic_int_load(&g_wave.error);
}

static int32_t ensure_writer_open(writer_t* w) {
    return w->format != FORMAT_NONE || writer_open(w, "dump.vcd");
}

static void acknowledge(uint64_t sequence) {
    llg_atomic_u64_store(&g_wave.ack, sequence);
    llg_mutex_lock(&g_wave.mutex);
    llg_cond_broadcast(&g_wave.ack_changed);
    llg_mutex_unlock(&g_wave.mutex);
}

static void writer_time(writer_t* w, uint64_t now) {
    if (w->have_time && w->last_time == now) return;
    if (w->format == FORMAT_VCD) writer_printf(w, "#%llu\n", (unsigned long long)now);
    else if (w->format == FORMAT_FST) fstWriterEmitTimeChange(w->fst, now);
    w->last_time = now;
    w->have_time = 1;
}

static void sv4_text(const sv4_t* value, uint32_t width, char* out) {
    llg_sv4_export_text(*value, width, out);
}

static void writer_sv4_aliases(writer_t* w, uint32_t first,
                               const sv4_t* value) {
    for (uint32_t i = first; i != LLG_WAVE_NO_REG; i = g_wave.regs[i].next_alias) {
        const registration_t* reg = &g_wave.regs[i];
        if (!reg->selected) continue;
        if (reg->width >= LLG_SUPPORTED_WIDTH_LIMIT) {
            wave_error("packed waveform width exceeds supported limit");
            return;
        }
        size_t required = (size_t)reg->width + 1u;
        if (required > w->packed_text_cap) {
            char* text = (char*)realloc(w->packed_text, required);
            if (!text) {
                wave_error("out of memory while formatting packed waveform value");
                return;
            }
            w->packed_text = text;
            w->packed_text_cap = required;
        }
        char* bits = w->packed_text;
        sv4_text(value, reg->width, bits);
        if (w->format == FORMAT_VCD) {
            char id[8];
            compact_id(i, id);
            if (reg->width == 1u) writer_value_record(w, bits, 1u, "", 0u, id);
            else writer_value_record(w, "b", 1u, bits, reg->width, id);
            break; // aliases share the same VCD identifier
        }
        fstWriterEmitValueChange(w->fst, w->fst_handles[i], bits);
        break; // libfst aliases share the canonical handle
    }
}

static void writer_real_aliases(writer_t* w, uint32_t first, double value) {
    while (first != LLG_WAVE_NO_REG && !g_wave.regs[first].selected)
        first = g_wave.regs[first].next_alias;
    if (first == LLG_WAVE_NO_REG) return;
    if (w->format == FORMAT_VCD) {
        char id[8];
        compact_id(first, id);
        writer_printf(w, "r%.17g %s\n", value, id);
    } else {
        fstWriterEmitValueChange(w->fst, w->fst_handles[first], &value);
    }
}

// An event has no value: every change is the same mark.
static void writer_event(writer_t* w, uint32_t first) {
    while (first != LLG_WAVE_NO_REG && !g_wave.regs[first].selected)
        first = g_wave.regs[first].next_alias;
    if (first == LLG_WAVE_NO_REG) return;
    if (w->format == FORMAT_VCD) {
        char id[8];
        compact_id(first, id);
        writer_printf(w, "x%s\n", id);
    } else {
        fstWriterEmitValueChange(w->fst, w->fst_handles[first], "x");
    }
}

static void vcd_off_values(writer_t* w) {
    uint32_t* canonical = canonical_table();
    if (!canonical) return;
    for (uint32_t i = 0; i < g_wave.reg_count; i++) {
        if (!g_wave.regs[i].selected || canonical[i] != i) continue;
        char id[8];
        compact_id(i, id);
        if (g_wave.regs[i].var_kind == VAR_REAL) writer_printf(w, "rNaN %s\n", id);
        else if (g_wave.regs[i].width == 1u) writer_printf(w, "x%s\n", id);
        else writer_printf(w, "bx %s\n", id);
    }
    free(canonical);
}

#ifndef LLG_WAVE_DELTAS
// Whether two snapshots of one registration hold the same bit states. The
// neutral word reads are inline in every value backend.
static int32_t same_states(sv4_t a, sv4_t b) {
    size_t words = llg_sv4_words(a);
    for (size_t word = 0; word < words; word++) {
        if (llg_sv4_word(a, word, LLG_SV4_BITS) != llg_sv4_word(b, word, LLG_SV4_BITS) ||
            llg_sv4_word(a, word, LLG_SV4_X) != llg_sv4_word(b, word, LLG_SV4_X) ||
            llg_sv4_word(a, word, LLG_SV4_Z) != llg_sv4_word(b, word, LLG_SV4_Z))
            return 0;
    }
    return 1;
}

// Whether an end-of-step record repeats the last value written for its
// identifier code (S47-D14). Checkpoint records are always written; an event
// has no value, so each of its records is a change.
static int32_t writer_repeats(const writer_t* w, const wave_event_t* e) {
    if (e->snapshot || !w->written) return 0;
    const written_value_t* last = &w->written[e->first_reg];
    if (!last->known) return 0;
    if (e->kind == EV_CHANGE_SV4) return same_states(last->value.packed, e->payload.sv4);
    // Bitwise, like the runtime's real write: -0.0 and NaN payloads differ.
    return memcmp(&last->value.real, &e->payload.real, sizeof(double)) == 0;
}

// Keeps the value just written; a packed record's snapshot moves here.
static void writer_remember(writer_t* w, wave_event_t* e) {
    if (!w->written) {
        w->written = (written_value_t*)calloc(g_wave.reg_count ? g_wave.reg_count : 1u,
                                              sizeof(written_value_t));
        if (!w->written) {
            wave_error("out of memory while keeping written waveform values");
            return;
        }
    }
    written_value_t* last = &w->written[e->first_reg];
    if (e->kind == EV_CHANGE_SV4) sv4_move(&last->value.packed, &e->payload.sv4);
    else last->value.real = e->payload.real;
    last->known = 1;
}
#endif

static void process_event(writer_t* w, wave_event_t* e) {
    if (e->kind == EV_FILE) {
        if (!llg_atomic_int_load(&g_wave.error)) (void)writer_open(w, e->payload.path);
        return;
    }
    if (e->kind == EV_LIMIT) {
        w->byte_limit = e->arg;
        if (w->format == FORMAT_FST) fstWriterSetDumpSizeLimit(w->fst, e->arg);
        return;
    }
    // A flush or limit before the dump starts creates no file.
    if (llg_atomic_int_load(&g_wave.error) ||
        (w->format == FORMAT_NONE && e->kind == EV_FLUSH)) {
        if (e->kind == EV_FLUSH) acknowledge(e->arg);
        return;
    }
    if (!ensure_writer_open(w)) {
        if (e->kind == EV_FLUSH) acknowledge(e->arg);
        return;
    }
    switch (e->kind) {
        case EV_SNAPSHOT_BEGIN: {
            if (!writer_write_header(w)) break;
            writer_time(w, e->now);
            snapshot_kind_t kind = (snapshot_kind_t)e->arg;
            if (kind == SNAP_DUMPVARS || kind == SNAP_ON) w->active = 1;
            if (w->format == FORMAT_VCD) {
                const char* directive = kind == SNAP_DUMPVARS ? "$dumpvars\n" :
                                        kind == SNAP_ON ? "$dumpon\n" : "$dumpall\n";
                if (writer_bytes(w, directive, strlen(directive)))
                    w->snapshot_open = 1;
            } else if (kind == SNAP_DUMPVARS || kind == SNAP_ON) {
                fstWriterEmitDumpActive(w->fst, 1);
            }
            break;
        }
        case EV_SNAPSHOT_END:
            if (w->format == FORMAT_VCD && w->snapshot_open &&
                writer_bytes(w, "$end\n", 5u))
                w->snapshot_open = 0;
            break;
        case EV_OFF:
            if (!writer_write_header(w)) break;
            writer_time(w, e->now);
            w->active = 0;
            if (w->format == FORMAT_VCD) {
                if (writer_bytes(w, "$dumpoff\n", 9u)) w->snapshot_open = 1;
                vcd_off_values(w);
                if (w->snapshot_open && writer_bytes(w, "$end\n", 5u))
                    w->snapshot_open = 0;
            } else {
                fstWriterEmitDumpActive(w->fst, 0);
            }
            break;
        case EV_CHANGE_SV4:
            if (w->active || e->snapshot) {
                if (!writer_write_header(w)) break;
#ifndef LLG_WAVE_DELTAS
                if (writer_repeats(w, e)) break;
#endif
                writer_time(w, e->now);
                writer_sv4_aliases(w, e->first_reg, &e->payload.sv4);
#ifndef LLG_WAVE_DELTAS
                writer_remember(w, e);
#endif
            }
            break;
        case EV_CHANGE_REAL:
            if (w->active || e->snapshot) {
                if (!writer_write_header(w)) break;
#ifndef LLG_WAVE_DELTAS
                if (writer_repeats(w, e)) break;
#endif
                writer_time(w, e->now);
                writer_real_aliases(w, e->first_reg, e->payload.real);
#ifndef LLG_WAVE_DELTAS
                writer_remember(w, e);
#endif
            }
            break;
        case EV_CHANGE_EVENT:
            if (w->active || e->snapshot) {
                if (!writer_write_header(w)) break;
                writer_time(w, e->now);
                writer_event(w, e->first_reg);
            }
            break;
        case EV_FLUSH:
            if (!writer_write_header(w)) {
                acknowledge(e->arg);
                break;
            }
            writer_time(w, e->now);
            if (w->format == FORMAT_VCD) {
                if (fflush(w->file) != 0)
                    wave_error("flush failed for `%s`: %s", w->path, strerror(errno));
            } else {
                fstWriterFlushContext(w->fst);
                if (fstWriterGetFseekFailed(w->fst))
                    wave_error("FST seek/write failed for `%s`", w->path);
            }
            acknowledge(e->arg);
            break;
        case EV_CLOSE:
        case EV_FILE:
        case EV_LIMIT:
            break;
    }
}

#ifndef LLG_WAVE_DELTAS
static int32_t batch_before(const wave_event_t* a, const wave_event_t* b) {
    if (a->first_reg != b->first_reg) return a->first_reg < b->first_reg;
    return a->arg < b->arg;
}

static int32_t batch_compare(const void* lhs, const void* rhs) {
    const wave_event_t* a = (const wave_event_t*)lhs;
    const wave_event_t* b = (const wave_event_t*)rhs;
    return batch_before(a, b) ? -1 : batch_before(b, a) ? 1 : 0;
}

// Writes the waiting end-of-step records in registration order (arrival
// order for one registration). Moving whole events only permutes owners.
static void writer_write_batch(writer_t* w) {
    uint32_t count = w->batch_count;
    if (count > LLG_WAVE_BATCH_INSERTION_MAX) {
        llg_sort(w->batch, count, sizeof(*w->batch), batch_compare);
    } else {
        for (uint32_t i = 1; i < count; i++) {
            wave_event_t moving = w->batch[i];
            uint32_t j = i;
            for (; j > 0 && batch_before(&moving, &w->batch[j - 1u]); j--)
                w->batch[j] = w->batch[j - 1u];
            w->batch[j] = moving;
        }
    }
    for (uint32_t i = 0; i < count; i++) {
        process_event(w, &w->batch[i]);
        event_destroy(&w->batch[i]);
    }
    w->batch_count = 0;
}

// Consumes the event. The records of one flush arrive together with one
// time; a record of another time ends the waiting batch.
static void writer_batch_add(writer_t* w, wave_event_t* e) {
    if (w->batch_count && w->batch[0].now != e->now) writer_write_batch(w);
    if (w->batch_count == w->batch_cap) {
        uint32_t cap = w->batch_cap ? w->batch_cap * 2u : 64u;
        wave_event_t* grown = (wave_event_t*)realloc(w->batch, (size_t)cap * sizeof(*grown));
        if (!grown) {
            wave_error("out of memory while ordering waveform records");
            event_destroy(e);
            return;
        }
        w->batch = grown;
        w->batch_cap = cap;
    }
    e->arg = w->batch_count;
    event_move(&w->batch[w->batch_count++], e);
}

static void writer_free_records(writer_t* w) {
    for (uint32_t i = 0; i < w->batch_count; i++) event_destroy(&w->batch[i]);
    free(w->batch);
    w->batch = NULL;
    w->batch_count = w->batch_cap = 0;
    if (w->written) {
        for (uint32_t i = 0; i < g_wave.reg_count; i++)
            if (w->written[i].known && g_wave.regs[i].var_kind != VAR_REAL)
                sv4_destroy(&w->written[i].value.packed);
        free(w->written);
        w->written = NULL;
    }
}
#endif

static LLG_THREAD_RETURN writer_thread(void* unused) {
    (void)unused;
    writer_t writer;
    memset(&writer, 0, sizeof(writer));
    for (;;) {
        wave_event_t event = queue_pop();
#ifndef LLG_WAVE_DELTAS
        // An end-of-step record waits for the rest of its flush; any other
        // event first writes the waiting records.
        if ((event.kind == EV_CHANGE_SV4 || event.kind == EV_CHANGE_REAL ||
             event.kind == EV_CHANGE_EVENT) && !event.snapshot) {
            writer_batch_add(&writer, &event);
            continue;
        }
        writer_write_batch(&writer);
#endif
        if (event.kind == EV_CLOSE) {
            if (writer.format != FORMAT_NONE) {
                (void)writer_write_header(&writer);
                writer_time(&writer, event.now);
                if (writer.format == FORMAT_FST &&
                    fstWriterGetFseekFailed(writer.fst))
                    wave_error("FST seek/write failed for `%s`", writer.path);
            }
            writer_close_file(&writer);
            event_destroy(&event);
            break;
        }
        process_event(&writer, &event);
        // process_event can return early after an output error or ignore a
        // disabled/unselected value; ownership ends here on every such path.
        event_destroy(&event);
    }
#ifndef LLG_WAVE_DELTAS
    writer_free_records(&writer);
#endif
    llg_atomic_int_store(&g_wave.worker_alive, 0);
    llg_mutex_lock(&g_wave.mutex);
    llg_cond_broadcast(&g_wave.ack_changed);
    llg_cond_broadcast(&g_wave.not_full);
    llg_mutex_unlock(&g_wave.mutex);
    return LLG_THREAD_RESULT;
}

static int32_t start_worker(void) {
    if (g_wave.worker_started) return 1;
    if (llg_atomic_int_load(&g_wave.error)) return 0;
    if (!freeze_registrations()) return 0;
    llg_atomic_int_store(&g_wave.worker_alive, 1);
    char error[128];
    if (llg_thread_start(&g_wave.worker, writer_thread, NULL, error, sizeof(error)) != 0) {
        llg_atomic_int_store(&g_wave.worker_alive, 0);
        wave_error("cannot start writer thread: %s", error);
        return 0;
    }
    g_wave.worker_started = 1;
    return 1;
}

static void join_worker(void) { llg_thread_join(g_wave.worker); }

static void enqueue_simple(event_kind_t kind, uint64_t now, uint64_t arg) {
    wave_event_t event = {0};
    event.kind = kind;
    event.now = now;
    event.arg = arg;
    queue_push(&event);
}

// Capture an independent snapshot before publishing it to the writer thread.
// The destination event is newly initialized and owns no previous snapshot.
static int32_t capture_sv4(wave_event_t* event, const sv4_t* value) {
    if (llg_sv4_width(*value) >= LLG_SUPPORTED_WIDTH_LIMIT) {
        wave_error("packed source width reaches supported limit");
        return 0;
    }
    event->payload.sv4 = sv4_clone(value);
    return 1;
}

// The change record of one registration's current value.
static int32_t fill_change(wave_event_t* event, const registration_t* reg) {
    switch ((var_kind_t)reg->var_kind) {
        case VAR_REAL:
            event->kind = EV_CHANGE_REAL;
            event->payload.real = *(double*)reg->ptr;
            return 1;
        case VAR_EVENT:
            event->kind = EV_CHANGE_EVENT;
            return 1;
        case VAR_WIRE:
        case VAR_REG:
            break;
    }
    event->kind = EV_CHANGE_SV4;
    return capture_sv4(event, (const sv4_t*)reg->ptr);
}

// Streams the current values of every selected address; the ring's
// backpressure bounds the snapshot memory whatever the design size.
static void enqueue_snapshot(uint64_t now, snapshot_kind_t kind) {
    enqueue_simple(EV_SNAPSHOT_BEGIN, now, (uint64_t)kind);
    for (uint32_t i = 0; i < g_wave.reg_count; i++) {
        registration_t* reg = &g_wave.regs[i];
        if (reg->dump_reg == LLG_WAVE_NO_REG) continue;
        wave_event_t event = {0};
        event.now = now;
        event.first_reg = reg->dump_reg;
        event.snapshot = 1;
        if (!fill_change(&event, reg)) continue;
        queue_push(&event);
    }
    enqueue_simple(EV_SNAPSHOT_END, now, 0);
}

// Record the end-of-step value of every address changed since the last
// flush. Values are read from model storage on the producer thread and
// copied into the ring.
static void flush_dirty(uint64_t now) {
    for (uint32_t n = 0; n < g_wave.dirty_count; n++) {
        registration_t* reg = &g_wave.regs[g_wave.dirty[n]];
        reg->dirty = 0;
        wave_event_t event = {0};
        event.now = now;
        event.first_reg = reg->dump_reg;
        if (!fill_change(&event, reg)) continue;
        queue_push(&event);
    }
    g_wave.dirty_count = 0;
}

// A checkpoint already carries the current value of every dirty address.
static void clear_dirty(void) {
    for (uint32_t n = 0; n < g_wave.dirty_count; n++)
        g_wave.regs[g_wave.dirty[n]].dirty = 0;
    g_wave.dirty_count = 0;
}

static void send_file(const char* path) {
    if (g_wave.file_sent) return;
    g_wave.file_sent = 1;
    wave_event_t event = {0};
    event.kind = EV_FILE;
    size_t len = strlen(path);
    event.payload.path = (char*)malloc(len + 1u);
    if (!event.payload.path) {
        wave_error("$dumpfile path allocation failed");
        return;
    }
    memcpy(event.payload.path, path, len + 1u);
    queue_push(&event);
}

// The pending $dumpvars takes effect: open the file, fix the selection and
// write the $dumpvars checkpoint with the values at this point, the end of
// the step that called it (or the close of the run).
static void start_dump(uint64_t now) {
    if (!start_worker()) {
        g_wave.dump_state = DUMP_IDLE;
        g_wave.slot_work = 0;
        return;
    }
    send_file(g_wave.pending_file ? g_wave.pending_file : "dump.vcd");
    for (uint32_t i = 0; i < g_wave.reg_count; i++) {
        registration_t* reg = &g_wave.regs[i];
        reg->dump_reg = lookup_registration(reg->ptr) == i ? selected_canonical(i)
                                                           : LLG_WAVE_NO_REG;
    }
    g_wave.dump_state = DUMP_ON;
    g_wave.step_state = DUMP_ON;
    enqueue_snapshot(now, SNAP_DUMPVARS);
    if (g_wave.pending_off) {
        g_wave.pending_off = 0;
        g_wave.dump_state = DUMP_OFF;
        g_wave.step_state = DUMP_OFF;
        enqueue_simple(EV_OFF, now, 0);
    } else if (g_wave.pending_all) {
        enqueue_snapshot(now, SNAP_ALL);
    }
    g_wave.pending_all = 0;
    g_wave.slot_work = 0;
}

// The controls of the step that ends take effect: its records come first,
// then the checkpoint that leads from the state the step started in to the
// state it ends in, with the final values. A dump switched off and on again
// within the step (or the reverse) writes no checkpoint for it.
static void apply_controls(uint64_t now) {
    int32_t on = g_wave.dump_state == DUMP_ON;
    if (g_wave.step_state == DUMP_ON) {
        flush_dirty(now);
        if (!on) enqueue_simple(EV_OFF, now, 0);
        else if (g_wave.pending_all) enqueue_snapshot(now, SNAP_ALL);
    } else if (on) {
        clear_dirty();
        enqueue_snapshot(now, SNAP_ON);
        if (g_wave.pending_all) enqueue_snapshot(now, SNAP_ALL);
    }
    g_wave.step_state = g_wave.dump_state;
    g_wave.pending_all = 0;
    g_wave.slot_work = 0;
}

static void free_state(void) {
    // The worker has joined (or never started). Normally every slot is already
    // empty after queue_pop; retain this cleanup for any unconsumed owners.
    for (uint32_t i = 0; i < LLG_WAVE_QUEUE_CAP; i++)
        event_destroy(&g_wave.queue[i]);
    for (uint32_t i = 0; i < g_wave.reg_count; i++) free(g_wave.regs[i].name);
    free(g_wave.regs);
    free(g_wave.map);
    free(g_wave.names);
    free(g_wave.dirty);
    llg_mutex_destroy(&g_wave.mutex);
    llg_cond_destroy(&g_wave.not_empty);
    llg_cond_destroy(&g_wave.not_full);
    llg_cond_destroy(&g_wave.ack_changed);
    free(g_wave.out_dir);
    free(g_wave.file_override);
    free(g_wave.pending_file);
    memset(&g_wave, 0, sizeof(g_wave));
}

int32_t llg_wave_model_init(uint64_t precision_fs) {
    if (g_wave.initialized) {
        llg_msg(LLG_MSG_WAVEFORM, NULL, "model initialized twice without close");
        return -1;
    }
    memset(&g_wave, 0, sizeof(g_wave));
    llg_mutex_init(&g_wave.mutex);
    llg_cond_init(&g_wave.not_empty);
    llg_cond_init(&g_wave.not_full);
    llg_cond_init(&g_wave.ack_changed);
    g_wave.precision_fs = precision_fs ? precision_fs : 1u;
    g_wave.producer = llg_thread_self();
    const char* out_dir = getenv("LLG_SIM_OUT_DIR");
    const char* file_override = getenv("LLG_SIM_WAVE_FILE");
    if (out_dir && out_dir[0]) g_wave.out_dir = wave_strdup(out_dir);
    if (file_override && file_override[0]) g_wave.file_override = wave_strdup(file_override);
    if ((out_dir && out_dir[0] && !g_wave.out_dir) ||
        (file_override && file_override[0] && !g_wave.file_override)) {
        llg_msg(LLG_MSG_WAVEFORM, NULL, "out of memory reading output settings");
        free(g_wave.out_dir);
        free(g_wave.file_override);
        g_wave.out_dir = g_wave.file_override = NULL;
        return -1;
    }
    g_wave.initialized = 1;
    return 0;
}

static int32_t register_value(const char* name, const char* scopes, void* ptr,
                          uint32_t width, var_kind_t var_kind) {
    int32_t is_real = var_kind == VAR_REAL;
    if (!require_producer("registration")) return -1;
    if (g_wave.worker_started) {
        wave_error("signal `%s` registered after waveform writer startup",
                   name ? name : "(null)");
        return -1;
    }
    if (!valid_hierarchy_name(name) || !ptr ||
        (!is_real && (width == 0 || width >= LLG_SUPPORTED_WIDTH_LIMIT))) {
        wave_error("invalid waveform registration");
        return -1;
    }
    if (!reserve_names(g_wave.reg_count + 1u)) {
        wave_error("out of memory while registering `%s`", name);
        return -1;
    }
    uint32_t name_index = name_slot(name);
    if (g_wave.names[name_index]) {
        wave_error("duplicate waveform name `%s`", name);
        return -1;
    }
    if (g_wave.reg_count == g_wave.reg_cap) {
        uint32_t cap = g_wave.reg_cap ? g_wave.reg_cap * 2u : 64u;
        registration_t* regs = (registration_t*)realloc(
            g_wave.regs, (size_t)cap * sizeof(registration_t));
        if (!regs) {
            wave_error("out of memory while registering `%s`", name);
            return -1;
        }
        g_wave.regs = regs;
        g_wave.reg_cap = cap;
    }
    registration_t* reg = &g_wave.regs[g_wave.reg_count++];
    reg->name = wave_strdup(name);
    reg->ptr = ptr;
    reg->width = width;
    reg->scopes = scopes;
    reg->is_real = (uint8_t)is_real;
    reg->var_kind = (uint8_t)var_kind;
    reg->next_alias = LLG_WAVE_NO_REG;
    reg->selected = 0;
    reg->dirty = 0;
    reg->dump_reg = LLG_WAVE_NO_REG;
    if (!reg->name) {
        g_wave.reg_count--;
        wave_error("out of memory while registering `%s`", name);
        return -1;
    }
    g_wave.names[name_index] = g_wave.reg_count;
    return 0;
}

int32_t llg_wave_register_sv4(const char* name, sv4_t* value, uint32_t width) {
    return register_value(name, NULL, value, width, VAR_WIRE);
}

int32_t llg_wave_register_real(const char* name, double* value) {
    return register_value(name, NULL, value, 64u, VAR_REAL);
}

int32_t llg_wave_register_scoped_sv4(const char* name, const char* scopes, sv4_t* value,
                                 uint32_t width) {
    return register_value(name, scopes, value, width, VAR_REG);
}

int32_t llg_wave_register_scoped_real(const char* name, const char* scopes, double* value) {
    return register_value(name, scopes, value, 64u, VAR_REAL);
}

int32_t llg_wave_register_event(const char* name, const char* scopes,
                            llg_event_object_t* event) {
    return register_value(name, scopes, event, 1u, VAR_EVENT);
}

// The last name before the dump starts is used (S47-D7); the file is opened
// when the dump starts, so a run without $dumpvars writes no file.
void llg_wave_file(const char* path, uint64_t now) {
    (void)now;
    if (!require_producer("$dumpfile") || g_wave.driver_selection || !path) return;
    if (g_wave.dump_state == DUMP_ON || g_wave.dump_state == DUMP_OFF) {
        wave_warning(&g_wave.warned_dumpfile,
                     "$dumpfile(\"%s\") ignored: the dump started at #%llu",
                     path, (unsigned long long)g_wave.dump_start_time);
        return;
    }
    char* copy = wave_strdup(path);
    if (!copy) {
        wave_error("$dumpfile path allocation failed");
        return;
    }
    free(g_wave.pending_file);
    g_wave.pending_file = copy;
}

void llg_wave_file_bytes(const char* path, size_t len, uint64_t now) {
    char* copy = (char*)malloc(len + 1u);
    if (!copy) {
        wave_error("$dumpfile path allocation failed");
        return;
    }
    if (len) memcpy(copy, path, len);
    copy[len] = 0;
    llg_wave_file(copy, now);
    free(copy);
}

void llg_wave_dumpvars(uint64_t now) {
    llg_wave_dumpvars_select(now, 0, NULL, 0);
}

void llg_wave_dumpvars_select(uint64_t now, uint32_t depth,
                              const char* const* names, uint32_t name_count) {
    if (!require_producer("$dumpvars") || g_wave.driver_selection) return;
    if (name_count && !names) {
        wave_error("$dumpvars selection list is null");
        return;
    }
    if (g_wave.dump_state == DUMP_ON || g_wave.dump_state == DUMP_OFF) {
        // All $dumpvars calls shall execute at the same simulation time
        // (IEEE 1364-2001 18.1.2); a later call cannot change the header.
        wave_warning(&g_wave.warned_dumpvars,
                     "$dumpvars at #%llu ignored: the dump started at #%llu",
                     (unsigned long long)now,
                     (unsigned long long)g_wave.dump_start_time);
        return;
    }
    select_registrations(depth, names, name_count);
    if (g_wave.dump_state == DUMP_IDLE) {
        g_wave.dump_state = DUMP_PENDING;
        g_wave.dump_start_time = now;
        g_wave.slot_work = 1;
    }
}

int32_t llg_wave_start(const char* path, uint32_t depth, const char* const* names,
                   uint32_t name_count) {
    if (!require_producer("waveform start")) return -1;
    if (!path || g_wave.driver_selection) {
        wave_error("invalid driver waveform start");
        return -1;
    }
    // LLG_SIM_WAVE_FILE, read at init, still wins over the generated name.
    if (!g_wave.file_override) {
        g_wave.file_override = wave_strdup(path);
        if (!g_wave.file_override) {
            wave_error("out of memory while recording `%s`", path);
            return -1;
        }
    }
    llg_wave_dumpvars_select(0, depth, names, name_count);
    g_wave.driver_selection = 1;
    // The driver's file is certain to be written: open it now so an
    // unwritable path is reported before the run.
    if (start_worker()) send_file(path);
    return llg_atomic_int_load(&g_wave.error) ? -1 : 0;
}

// The controls change the dump state at once; the file follows at the end of
// the step (apply_controls).
void llg_wave_on(uint64_t now) {
    (void)now;
    if (!require_producer("$dumpon")) return;
    if (g_wave.dump_state == DUMP_PENDING) g_wave.pending_off = 0;
    if (g_wave.dump_state != DUMP_OFF) return;
    g_wave.dump_state = DUMP_ON;
    g_wave.slot_work = 1;
}

void llg_wave_off(uint64_t now) {
    (void)now;
    if (!require_producer("$dumpoff")) return;
    if (g_wave.dump_state == DUMP_PENDING) {
        g_wave.pending_off = 1;
        g_wave.pending_all = 0;
    }
    if (g_wave.dump_state != DUMP_ON) return;
    g_wave.dump_state = DUMP_OFF;
    g_wave.pending_all = 0;
    g_wave.slot_work = 1;
}

// A $dumpall after the step's $dumpvars is written after its checkpoint.
void llg_wave_dumpall(uint64_t now) {
    (void)now;
    if (!require_producer("$dumpall")) return;
    if (g_wave.dump_state == DUMP_PENDING && !g_wave.pending_off) {
        g_wave.pending_all = 1;
        return;
    }
    if (g_wave.dump_state != DUMP_ON) return;
    g_wave.pending_all = 1;
    g_wave.slot_work = 1;
}

void llg_wave_flush(uint64_t now) {
    if (!require_producer("$dumpflush")) return;
    if (g_wave.step_state == DUMP_ON) flush_dirty(now);
    if (!g_wave.worker_started) return;
    uint64_t sequence = llg_atomic_u64_load(&g_wave.ack) + 1u;
    enqueue_simple(EV_FLUSH, now, sequence);
    llg_mutex_lock(&g_wave.mutex);
    while (llg_atomic_u64_load(&g_wave.ack) < sequence &&
           llg_atomic_int_load(&g_wave.worker_alive))
        llg_cond_wait(&g_wave.ack_changed, &g_wave.mutex);
    llg_mutex_unlock(&g_wave.mutex);
}

void llg_wave_limit(uint64_t bytes, uint64_t now) {
    if (!require_producer("$dumplimit") || !start_worker()) return;
    enqueue_simple(EV_LIMIT, now, bytes);
}

void llg_wave_slot_end(uint64_t now) {
    print_deferred_report();
    // `slot_work` is only ever 0 or 1; comparing with 1 keeps the test of a
    // step without controls one compare against memory.
    if (g_wave.slot_work == 1) {
        if (g_wave.dump_state == DUMP_PENDING) start_dump(now);
        else apply_controls(now);
    } else if (g_wave.dirty_count) {
        flush_dirty(now);
    }
}

static void mark_changed(const void* ptr) {
    if (g_wave.step_state != DUMP_ON || !require_producer("signal change")) return;
    uint32_t first = lookup_registration(ptr);
    if (first == LLG_WAVE_NO_REG) return;
    registration_t* reg = &g_wave.regs[first];
#ifdef LLG_WAVE_DELTAS
    // Every change is its own record at the current time, in execution order.
    if (reg->dump_reg == LLG_WAVE_NO_REG) return;
    wave_event_t event = {0};
    event.now = llg_time();
    event.first_reg = reg->dump_reg;
    if (fill_change(&event, reg)) queue_push(&event);
#else
    if (reg->dirty || reg->dump_reg == LLG_WAVE_NO_REG) return;
    reg->dirty = 1;
    g_wave.dirty[g_wave.dirty_count++] = first;
#endif
}

void llg_wave_changed_sv4(const sv4_t* ptr) { mark_changed(ptr); }

void llg_wave_changed_real(const double* ptr) { mark_changed(ptr); }

void llg_wave_changed_event(const llg_event_object_t* ptr) { mark_changed(ptr); }

int32_t llg_wave_close(uint64_t now) {
    if (!g_wave.initialized) return 0;
    if (!require_producer("waveform close")) return -1;
    // Final procedures belong to the last time step: its pending start or
    // changes are recorded at the close time.
    llg_wave_slot_end(now);
    if (g_wave.worker_started) {
        enqueue_simple(EV_CLOSE, now, 0);
        join_worker();
    }
    print_deferred_report();
    int32_t result = llg_atomic_int_load(&g_wave.error) ? -1 : 0;
    free_state();
    return result;
}
