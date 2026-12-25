
/* ---- DPI-C import bridge and svdpi.h routines (SV Annex H) ----
 *
 * Embedded after the VPI bridge, which every model links, so the svdpi.h
 * routines are always present for user libraries. Thunks pass foreign code
 * buffers they own for one call; nothing here retains a pointer past it. */
#define DPI_PROTOTYPES
#define XXTERN DPI_EXTERN
#define EETERN DPI_EXTERN
#include "svdpi.h"

/* Chunks of a canonical vector of `width` bits (SV_PACKED_DATA_NELEMS). */
static size_t llg_dpi_chunks(uint64_t width) {
    return (size_t)((width + 31u) / 32u);
}

void llg_dpi_export_bits(const sv4_t* value, uint32_t* out, size_t count) {
    for (size_t i = 0; i < count; i += 2u) {
        llg_sv4_vpi_word_t word = llg_sv4_vpi_word(*value, i / 2u);
        /* A 2-state formal carries no unknowns; mask any defensively. */
        uint64_t bits = word.aval & ~word.bval;
        out[i] = (uint32_t)bits;
        if (i + 1u < count) out[i + 1u] = (uint32_t)(bits >> 32);
    }
}

void llg_dpi_export_logic(const sv4_t* value, void* out, size_t count) {
    llg_sv4_export_vpi32(*value, out, count, sizeof(svLogicVecVal));
}

void llg_dpi_import_bits(sv4_t* value, const uint32_t* in, size_t count) {
    size_t available = llg_dpi_chunks(llg_sv4_width(*value));
    if (count > available) count = available;
    for (size_t i = 0; i < count; i += 2u) {
        llg_sv4_vpi_word_t word = {in[i], 0};
        if (i + 1u < count) word.aval |= (uint64_t)in[i + 1u] << 32;
        llg_sv4_set_vpi_word(value, i / 2u, word);
    }
}

void llg_dpi_import_logic(sv4_t* value, const void* in, size_t count) {
    llg_sv4_import_vpi32(value, in, count, sizeof(svLogicVecVal));
}

void llg_dpi_fill_x(void* out, size_t count) {
    svLogicVecVal* chunks = (svLogicVecVal*)out;
    for (size_t i = 0; i < count; ++i) {
        chunks[i].aval = UINT32_MAX;
        chunks[i].bval = UINT32_MAX;
    }
}

/* Read `width` <= 32 bits at bit `lsb` of a canonical chunk array. */
static svLogicVecVal llg_dpi_get_field(const svLogicVecVal* chunks, uint64_t lsb, uint32_t width) {
    size_t index = (size_t)(lsb / 32u);
    uint32_t shift = (uint32_t)(lsb % 32u);
    uint64_t aval = chunks[index].aval >> shift;
    uint64_t bval = chunks[index].bval >> shift;
    if (shift + width > 32u) {
        aval |= (uint64_t)chunks[index + 1u].aval << (32u - shift);
        bval |= (uint64_t)chunks[index + 1u].bval << (32u - shift);
    }
    uint64_t mask = width >= 32u ? UINT32_MAX : (((uint64_t)1 << width) - 1u);
    svLogicVecVal field = {(uint32_t)(aval & mask), (uint32_t)(bval & mask)};
    return field;
}

/* Write `width` <= 32 bits at bit `lsb` of a canonical chunk array. */
static void llg_dpi_set_field(svLogicVecVal* chunks, uint64_t lsb, uint32_t width, svLogicVecVal field) {
    size_t index = (size_t)(lsb / 32u);
    uint32_t shift = (uint32_t)(lsb % 32u);
    uint64_t mask = width >= 32u ? UINT32_MAX : (((uint64_t)1 << width) - 1u);
    uint64_t aval = ((uint64_t)field.aval & mask) << shift;
    uint64_t bval = ((uint64_t)field.bval & mask) << shift;
    uint64_t keep = ~(mask << shift);
    chunks[index].aval = (uint32_t)((chunks[index].aval & keep) | aval);
    chunks[index].bval = (uint32_t)((chunks[index].bval & keep) | bval);
    if (shift + width > 32u) {
        uint64_t high_keep = ~(mask >> (32u - shift));
        chunks[index + 1u].aval = (uint32_t)((chunks[index + 1u].aval & high_keep) | (aval >> 32));
        chunks[index + 1u].bval = (uint32_t)((chunks[index + 1u].bval & high_keep) | (bval >> 32));
    }
}

/* Payload offset of the element at C index `k` of an array level: the
 * payload lists elements in declaration order (left bound first) from the
 * most significant end, the C layout lowest index first (H.7.3). */
static uint64_t llg_dpi_element_lsb(const llg_dpi_type_t* type, uint64_t lsb, size_t k) {
    size_t position = type->left <= type->right ? k : type->count - 1u - k;
    return lsb + (uint64_t)(type->count - 1u - position) * type->element->width;
}

static void llg_dpi_leaf_to_c(const llg_dpi_type_t* type, const svLogicVecVal* chunks,
                              uint64_t lsb, uint8_t* out) {
    switch (type->kind) {
    case LLG_DPI_BIT: {
        svLogicVecVal field = llg_dpi_get_field(chunks, lsb, 1u);
        *out = (svBit)(field.aval & ~field.bval & 1u);
        break;
    }
    case LLG_DPI_LOGIC: {
        svLogicVecVal field = llg_dpi_get_field(chunks, lsb, 1u);
        /* (aval, bval) 00/10/01/11 are sv_0/sv_1/sv_z/sv_x. */
        *out = (svLogic)((field.aval & 1u) | ((field.bval & 1u) << 1));
        break;
    }
    case LLG_DPI_INT: {
        uint64_t bits = 0;
        uint32_t width = (uint32_t)type->size * 8u;
        for (uint32_t done = 0; done < width; done += 32u) {
            uint32_t part = width - done < 32u ? width - done : 32u;
            svLogicVecVal field = llg_dpi_get_field(chunks, lsb + done, part);
            bits |= (uint64_t)(field.aval & ~field.bval) << done;
        }
        if (type->size == 1u) { uint8_t v = (uint8_t)bits; memcpy(out, &v, 1u); }
        else if (type->size == 2u) { uint16_t v = (uint16_t)bits; memcpy(out, &v, 2u); }
        else if (type->size == 4u) { uint32_t v = (uint32_t)bits; memcpy(out, &v, 4u); }
        else { memcpy(out, &bits, 8u); }
        break;
    }
    case LLG_DPI_BITVEC: {
        size_t count = llg_dpi_chunks(type->width);
        for (size_t i = 0; i < count; ++i) {
            uint32_t part = type->width - i * 32u < 32u ? (uint32_t)(type->width - i * 32u) : 32u;
            svLogicVecVal field = llg_dpi_get_field(chunks, lsb + i * 32u, part);
            svBitVecVal bits = field.aval & ~field.bval;
            memcpy(out + i * sizeof(svBitVecVal), &bits, sizeof(bits));
        }
        break;
    }
    case LLG_DPI_LOGICVEC: {
        size_t count = llg_dpi_chunks(type->width);
        for (size_t i = 0; i < count; ++i) {
            uint32_t part = type->width - i * 32u < 32u ? (uint32_t)(type->width - i * 32u) : 32u;
            svLogicVecVal field = llg_dpi_get_field(chunks, lsb + i * 32u, part);
            memcpy(out + i * sizeof(svLogicVecVal), &field, sizeof(field));
        }
        break;
    }
    default:
        break;
    }
}

static void llg_dpi_walk_to_c(const llg_dpi_type_t* type, const svLogicVecVal* chunks,
                              uint64_t lsb, uint8_t* out) {
    if (type->kind == LLG_DPI_ARRAY) {
        for (size_t k = 0; k < type->count; ++k)
            llg_dpi_walk_to_c(type->element, chunks, llg_dpi_element_lsb(type, lsb, k),
                              out + k * type->element->size);
    } else if (type->kind == LLG_DPI_STRUCT) {
        /* The first member is the most significant. */
        uint64_t member_lsb = lsb + type->width;
        for (size_t m = 0; m < type->count; ++m) {
            member_lsb -= type->members[m].type->width;
            llg_dpi_walk_to_c(type->members[m].type, chunks, member_lsb,
                              out + type->members[m].offset);
        }
    } else {
        llg_dpi_leaf_to_c(type, chunks, lsb, out);
    }
}

static void llg_dpi_leaf_from_c(const llg_dpi_type_t* type, const uint8_t* in,
                                svLogicVecVal* chunks, uint64_t lsb) {
    switch (type->kind) {
    case LLG_DPI_BIT: {
        svLogicVecVal field = {(uint32_t)(*in & 1u), 0};
        llg_dpi_set_field(chunks, lsb, 1u, field);
        break;
    }
    case LLG_DPI_LOGIC: {
        svLogicVecVal field = {(uint32_t)(*in & 1u), (uint32_t)((*in >> 1) & 1u)};
        llg_dpi_set_field(chunks, lsb, 1u, field);
        break;
    }
    case LLG_DPI_INT: {
        uint64_t bits = 0;
        if (type->size == 1u) { uint8_t v; memcpy(&v, in, 1u); bits = v; }
        else if (type->size == 2u) { uint16_t v; memcpy(&v, in, 2u); bits = v; }
        else if (type->size == 4u) { uint32_t v; memcpy(&v, in, 4u); bits = v; }
        else { memcpy(&bits, in, 8u); }
        uint32_t width = (uint32_t)type->size * 8u;
        for (uint32_t done = 0; done < width; done += 32u) {
            uint32_t part = width - done < 32u ? width - done : 32u;
            svLogicVecVal field = {(uint32_t)(bits >> done), 0};
            llg_dpi_set_field(chunks, lsb + done, part, field);
        }
        break;
    }
    case LLG_DPI_BITVEC: {
        size_t count = llg_dpi_chunks(type->width);
        for (size_t i = 0; i < count; ++i) {
            uint32_t part = type->width - i * 32u < 32u ? (uint32_t)(type->width - i * 32u) : 32u;
            svBitVecVal bits;
            memcpy(&bits, in + i * sizeof(svBitVecVal), sizeof(bits));
            svLogicVecVal field = {bits, 0};
            llg_dpi_set_field(chunks, lsb + i * 32u, part, field);
        }
        break;
    }
    case LLG_DPI_LOGICVEC: {
        size_t count = llg_dpi_chunks(type->width);
        for (size_t i = 0; i < count; ++i) {
            uint32_t part = type->width - i * 32u < 32u ? (uint32_t)(type->width - i * 32u) : 32u;
            svLogicVecVal field;
            memcpy(&field, in + i * sizeof(svLogicVecVal), sizeof(field));
            llg_dpi_set_field(chunks, lsb + i * 32u, part, field);
        }
        break;
    }
    default:
        break;
    }
}

static void llg_dpi_walk_from_c(const llg_dpi_type_t* type, const uint8_t* in,
                                svLogicVecVal* chunks, uint64_t lsb) {
    if (type->kind == LLG_DPI_ARRAY) {
        for (size_t k = 0; k < type->count; ++k)
            llg_dpi_walk_from_c(type->element, in + k * type->element->size, chunks,
                                llg_dpi_element_lsb(type, lsb, k));
    } else if (type->kind == LLG_DPI_STRUCT) {
        uint64_t member_lsb = lsb + type->width;
        for (size_t m = 0; m < type->count; ++m) {
            member_lsb -= type->members[m].type->width;
            llg_dpi_walk_from_c(type->members[m].type, in + type->members[m].offset, chunks,
                                member_lsb);
        }
    } else {
        llg_dpi_leaf_from_c(type, in, chunks, lsb);
    }
}

static svLogicVecVal* llg_dpi_scratch(size_t count) {
    svLogicVecVal* chunks = (svLogicVecVal*)calloc(count ? count : 1u, sizeof(svLogicVecVal));
    if (!chunks) llg_msg_abort_allocation("DPI-C argument", count, sizeof(svLogicVecVal));
    return chunks;
}

void llg_dpi_to_c(const llg_dpi_type_t* type, const sv4_t* payload, void* out) {
    size_t count = llg_dpi_chunks(type->width);
    svLogicVecVal* chunks = llg_dpi_scratch(count);
    llg_sv4_export_vpi32(*payload, chunks, count, sizeof(svLogicVecVal));
    memset(out, 0, type->size);
    llg_dpi_walk_to_c(type, chunks, 0, (uint8_t*)out);
    free(chunks);
}

void llg_dpi_from_c(const llg_dpi_type_t* type, const void* in, sv4_t* payload) {
    size_t count = llg_dpi_chunks(type->width);
    svLogicVecVal* chunks = llg_dpi_scratch(count);
    llg_dpi_walk_from_c(type, (const uint8_t*)in, chunks, 0);
    llg_sv4_import_vpi32(payload, chunks, count, sizeof(svLogicVecVal));
    free(chunks);
}

static void llg_dpi_walk_init(const llg_dpi_type_t* type, uint8_t* out) {
    switch (type->kind) {
    case LLG_DPI_ARRAY:
        for (size_t k = 0; k < type->count; ++k)
            llg_dpi_walk_init(type->element, out + k * type->element->size);
        break;
    case LLG_DPI_STRUCT:
        for (size_t m = 0; m < type->count; ++m)
            llg_dpi_walk_init(type->members[m].type, out + type->members[m].offset);
        break;
    case LLG_DPI_LOGIC:
        *out = sv_x;
        break;
    case LLG_DPI_LOGICVEC:
        llg_dpi_fill_x(out, llg_dpi_chunks(type->width));
        break;
    default:
        break;
    }
}

void llg_dpi_init_c(const llg_dpi_type_t* type, void* out) {
    memset(out, 0, type->size);
    llg_dpi_walk_init(type, (uint8_t*)out);
}

/* ---- Aggregates outside the payload: native values, real cells and
 * container elements <-> C layout (H.7.8, H.8.10.1) ---- */

static void llg_dpi_bad_shape(void) {
    llg_msg(LLG_MSG_INTERNAL, NULL, "a DPI-C layout table does not match the value it converts");
    abort();
}

static int32_t llg_dpi_is_leaf(const llg_dpi_type_t* type) {
    return type->kind != LLG_DPI_ARRAY && type->kind != LLG_DPI_STRUCT;
}

/* Storage position of the element at C index `k` of an array level: storage
 * lists elements in declaration order (left bound first), the C layout the
 * lowest index first (H.7.3). */
static size_t llg_dpi_position(const llg_dpi_type_t* type, size_t k) {
    return type->left <= type->right ? k : type->count - 1u - k;
}

/* Flat items below one element of array level `type`: the elements of its
 * joined inner dimensions, or of every inner dimension when `all`. */
static size_t llg_dpi_stride(const llg_dpi_type_t* type, int32_t all) {
    size_t stride = 1u;
    for (const llg_dpi_type_t* inner = type->element;
         inner->kind == LLG_DPI_ARRAY && (all || inner->joined); inner = inner->element)
        stride *= inner->count;
    return stride;
}

/* One packed cell holding the payload of `type`. A leaf of at most 64 bits,
 * the usual element, converts without a scratch allocation. */
static void llg_dpi_cell_to_c(const llg_dpi_type_t* type, const sv4_t* cell, uint8_t* out) {
    if (llg_dpi_is_leaf(type) && type->width <= 64u) {
        llg_sv4_vpi_word_t word = llg_sv4_vpi_word(*cell, 0);
        svLogicVecVal chunks[2];
        chunks[0].aval = (uint32_t)word.aval;
        chunks[0].bval = (uint32_t)word.bval;
        chunks[1].aval = (uint32_t)(word.aval >> 32);
        chunks[1].bval = (uint32_t)(word.bval >> 32);
        llg_dpi_leaf_to_c(type, chunks, 0, out);
        return;
    }
    llg_dpi_to_c(type, cell, out);
}

static void llg_dpi_cell_from_c(const llg_dpi_type_t* type, const uint8_t* in, sv4_t* cell) {
    if (llg_dpi_is_leaf(type) && type->width <= 64u) {
        svLogicVecVal chunks[2] = {{0, 0}, {0, 0}};
        llg_sv4_vpi_word_t word;
        llg_dpi_leaf_from_c(type, in, chunks, 0);
        word.aval = (uint64_t)chunks[0].aval | ((uint64_t)chunks[1].aval << 32);
        word.bval = (uint64_t)chunks[0].bval | ((uint64_t)chunks[1].bval << 32);
        llg_sv4_set_vpi_word(cell, 0, word);
        return;
    }
    llg_dpi_from_c(type, in, cell);
}

/* String leaves read back from C. Every changed pointer is copied before
 * any leaf is replaced: foreign code may have stored one leaf's characters,
 * which the value still owns, in another leaf. */
typedef struct llg_dpi_strings {
    struct llg_dpi_string_store {
        llg_string_t* target;
        llg_string_t fresh;
    }* stores;
    size_t count;
    size_t capacity;
} llg_dpi_strings_t;

static void llg_dpi_string_read(llg_dpi_strings_t* strings, const uint8_t* in,
                                llg_string_t* target) {
    const char* text;
    memcpy(&text, in, sizeof(text));
    /* The unchanged pointer of an inout leaf keeps its string (H.8.10). */
    if (text && text == target->data) return;
    if (strings->count == strings->capacity) {
        size_t capacity = strings->capacity ? strings->capacity * 2u : 8u;
        void* grown = realloc(strings->stores, capacity * sizeof(*strings->stores));
        if (!grown)
            llg_msg_abort_allocation("DPI-C argument", capacity, sizeof(*strings->stores));
        strings->stores = (struct llg_dpi_string_store*)grown;
        strings->capacity = capacity;
    }
    strings->stores[strings->count].target = target;
    strings->stores[strings->count].fresh = llg_string_bytes(text ? text : "", text ? strlen(text) : 0u);
    ++strings->count;
}

static void llg_dpi_strings_store(llg_dpi_strings_t* strings) {
    for (size_t i = 0; i < strings->count; ++i)
        llg_string_move_take(strings->stores[i].target, &strings->stores[i].fresh);
    free(strings->stores);
}

static void llg_dpi_native_to_c(const llg_dpi_type_t* type, const llg_value_desc_t* desc,
                                const llg_value_t* value, uint8_t* out);

/* The flat `items` of array level `type`, each of type `element`. */
static void llg_dpi_level_to_c(const llg_dpi_type_t* type, const llg_value_desc_t* element,
                               const llg_value_t* items, uint8_t* out) {
    size_t stride = llg_dpi_stride(type, 0);
    int32_t joined = type->element->kind == LLG_DPI_ARRAY && type->element->joined;
    for (size_t k = 0; k < type->count; ++k) {
        const llg_value_t* item = items + llg_dpi_position(type, k) * stride;
        uint8_t* at = out + k * type->element->size;
        if (joined) {
            llg_dpi_level_to_c(type->element, element, item, at);
        } else {
            llg_dpi_native_to_c(type->element, element, item, at);
        }
    }
}

static void llg_dpi_native_to_c(const llg_dpi_type_t* type, const llg_value_desc_t* desc,
                                const llg_value_t* value, uint8_t* out) {
    if (!desc) llg_dpi_bad_shape();
    switch (type->kind) {
    case LLG_DPI_ARRAY:
        if ((desc->kind != LLG_VALUE_FIXED_ARRAY && desc->kind != LLG_VALUE_FIXED_CELLS) ||
            desc->item_count != type->count * llg_dpi_stride(type, 0))
            llg_dpi_bad_shape();
        if (desc->kind == LLG_VALUE_FIXED_CELLS) {
            llg_value_t* scratch;
            llg_dpi_level_to_c(type, desc->element,
                               llg_dyn_value_borrow_all(value->value.cells, &scratch), out);
            free(scratch);
            break;
        }
        llg_dpi_level_to_c(type, desc->element, value->value.items, out);
        break;
    case LLG_DPI_STRUCT:
        if (desc->kind != LLG_VALUE_AGGREGATE || desc->member_count != type->count)
            llg_dpi_bad_shape();
        for (size_t m = 0; m < type->count; ++m)
            llg_dpi_native_to_c(type->members[m].type, desc->members[m].value,
                                &value->value.items[m], out + type->members[m].offset);
        break;
    case LLG_DPI_REAL: {
        double real = value->value.real;
        if (desc->kind != LLG_VALUE_REAL) llg_dpi_bad_shape();
        memcpy(out, &real, sizeof(real));
        break;
    }
    case LLG_DPI_SHORTREAL: {
        float real = (float)value->value.real;
        if (desc->kind != LLG_VALUE_REAL) llg_dpi_bad_shape();
        memcpy(out, &real, sizeof(real));
        break;
    }
    case LLG_DPI_STRING: {
        const char* text = value->value.string.data ? value->value.string.data : "";
        if (desc->kind != LLG_VALUE_STRING) llg_dpi_bad_shape();
        memcpy(out, &text, sizeof(text));
        break;
    }
    case LLG_DPI_CHANDLE: {
        void* handle = value->value.handle;
        if (desc->kind != LLG_VALUE_CHANDLE) llg_dpi_bad_shape();
        memcpy(out, &handle, sizeof(handle));
        break;
    }
    default:
        if (desc->kind != LLG_VALUE_PACKED) llg_dpi_bad_shape();
        llg_dpi_cell_to_c(type, &value->value.packed, out);
        break;
    }
}

static void llg_dpi_native_from_c(const llg_dpi_type_t* type, const uint8_t* in,
                                  const llg_value_desc_t* desc, llg_value_t* value,
                                  llg_dpi_strings_t* strings);

static void llg_dpi_level_from_c(const llg_dpi_type_t* type, const uint8_t* in,
                                 const llg_value_desc_t* element, llg_value_t* items,
                                 llg_dpi_strings_t* strings) {
    size_t stride = llg_dpi_stride(type, 0);
    int32_t joined = type->element->kind == LLG_DPI_ARRAY && type->element->joined;
    for (size_t k = 0; k < type->count; ++k) {
        llg_value_t* item = items + llg_dpi_position(type, k) * stride;
        const uint8_t* at = in + k * type->element->size;
        if (joined) {
            llg_dpi_level_from_c(type->element, at, element, item, strings);
        } else {
            llg_dpi_native_from_c(type->element, at, element, item, strings);
        }
    }
}

static void llg_dpi_native_from_c(const llg_dpi_type_t* type, const uint8_t* in,
                                  const llg_value_desc_t* desc, llg_value_t* value,
                                  llg_dpi_strings_t* strings) {
    if (!desc) llg_dpi_bad_shape();
    switch (type->kind) {
    case LLG_DPI_ARRAY:
        if ((desc->kind != LLG_VALUE_FIXED_ARRAY && desc->kind != LLG_VALUE_FIXED_CELLS) ||
            desc->item_count != type->count * llg_dpi_stride(type, 0))
            llg_dpi_bad_shape();
        if (desc->kind == LLG_VALUE_FIXED_CELLS) {
            /* The dense copy's string leaves take their text before it
             * moves back into the cells. */
            llg_value_t* data = llg_dyn_value_take_all(value->value.cells);
            llg_dpi_strings_t local = {NULL, 0, 0};
            llg_dpi_level_from_c(type, in, desc->element, data, &local);
            llg_dpi_strings_store(&local);
            llg_dyn_value_put_all(value->value.cells, data);
            break;
        }
        llg_dpi_level_from_c(type, in, desc->element, value->value.items, strings);
        break;
    case LLG_DPI_STRUCT:
        if (desc->kind != LLG_VALUE_AGGREGATE || desc->member_count != type->count)
            llg_dpi_bad_shape();
        for (size_t m = 0; m < type->count; ++m)
            llg_dpi_native_from_c(type->members[m].type, in + type->members[m].offset,
                                  desc->members[m].value, &value->value.items[m], strings);
        break;
    case LLG_DPI_REAL: {
        double real;
        if (desc->kind != LLG_VALUE_REAL) llg_dpi_bad_shape();
        memcpy(&real, in, sizeof(real));
        value->value.real = real;
        break;
    }
    case LLG_DPI_SHORTREAL: {
        float real;
        if (desc->kind != LLG_VALUE_REAL) llg_dpi_bad_shape();
        memcpy(&real, in, sizeof(real));
        value->value.real = (double)real;
        break;
    }
    case LLG_DPI_STRING:
        if (desc->kind != LLG_VALUE_STRING) llg_dpi_bad_shape();
        llg_dpi_string_read(strings, in, &value->value.string);
        break;
    case LLG_DPI_CHANDLE: {
        void* handle;
        if (desc->kind != LLG_VALUE_CHANDLE) llg_dpi_bad_shape();
        memcpy(&handle, in, sizeof(handle));
        value->value.handle = handle;
        break;
    }
    default:
        if (desc->kind != LLG_VALUE_PACKED) llg_dpi_bad_shape();
        llg_dpi_cell_from_c(type, in, &value->value.packed);
        break;
    }
}

void llg_dpi_value_to_c(const llg_dpi_type_t* type, const llg_value_t* value, void* out) {
    llg_dpi_native_to_c(type, value->desc, value, (uint8_t*)out);
}

void llg_dpi_value_from_c(const llg_dpi_type_t* type, const void* in, llg_value_t* value) {
    llg_dpi_strings_t strings = {NULL, 0, 0};
    llg_dpi_native_from_c(type, (const uint8_t*)in, value->desc, value, &strings);
    llg_dpi_strings_store(&strings);
}

void llg_dpi_items_to_c(const llg_dpi_type_t* type, const llg_value_desc_t* element,
                        const llg_value_t* items, size_t count, void* out) {
    if (type->kind != LLG_DPI_ARRAY || count != type->count * llg_dpi_stride(type, 0))
        llg_dpi_bad_shape();
    llg_dpi_level_to_c(type, element, items, (uint8_t*)out);
}

void llg_dpi_items_from_c(const llg_dpi_type_t* type, const void* in,
                          const llg_value_desc_t* element, llg_value_t* items, size_t count) {
    llg_dpi_strings_t strings = {NULL, 0, 0};
    if (type->kind != LLG_DPI_ARRAY || count != type->count * llg_dpi_stride(type, 0))
        llg_dpi_bad_shape();
    llg_dpi_level_from_c(type, (const uint8_t*)in, element, items, &strings);
    llg_dpi_strings_store(&strings);
}

void llg_dpi_values_to_c(const llg_dpi_type_t* type, const llg_dyn_value_array_t* array, void* out) {
    llg_value_t* scratch;
    const llg_value_t* items = llg_dyn_value_borrow_all(array, &scratch);
    llg_dpi_items_to_c(type, array->element, items, array->size, out);
    free(scratch);
}

void llg_dpi_values_from_c(const llg_dpi_type_t* type, const void* in, llg_dyn_value_array_t* array) {
    llg_value_t* items = llg_dyn_value_take_all(array);
    llg_dpi_items_from_c(type, in, array->element, items, array->size);
    llg_dyn_value_put_all(array, items);
}

void llg_dpi_cells_to_c(const llg_dpi_type_t* type, const sv4_t* cells, size_t count, void* out) {
    if (type->kind != LLG_DPI_ARRAY || count != type->count) llg_dpi_bad_shape();
    for (size_t k = 0; k < count; ++k)
        llg_dpi_cell_to_c(type->element, &cells[llg_dpi_position(type, k)],
                          (uint8_t*)out + k * type->element->size);
}

void llg_dpi_cells_from_c(const llg_dpi_type_t* type, const void* in, sv4_t* cells, size_t count) {
    if (type->kind != LLG_DPI_ARRAY || count != type->count) llg_dpi_bad_shape();
    for (size_t k = 0; k < count; ++k)
        llg_dpi_cell_from_c(type->element, (const uint8_t*)in + k * type->element->size,
                            &cells[llg_dpi_position(type, k)]);
}

/* Real cells lie flat over every dimension, whatever array types nest. */
static void llg_dpi_real_level_to_c(const llg_dpi_type_t* type, const double* cells,
                                    uint8_t* out) {
    if (type->kind == LLG_DPI_ARRAY) {
        size_t stride = llg_dpi_stride(type, 1);
        for (size_t k = 0; k < type->count; ++k)
            llg_dpi_real_level_to_c(type->element, cells + llg_dpi_position(type, k) * stride,
                                    out + k * type->element->size);
    } else if (type->kind == LLG_DPI_REAL) {
        memcpy(out, cells, sizeof(double));
    } else if (type->kind == LLG_DPI_SHORTREAL) {
        float real = (float)*cells;
        memcpy(out, &real, sizeof(real));
    } else {
        llg_dpi_bad_shape();
    }
}

static void llg_dpi_real_level_from_c(const llg_dpi_type_t* type, const uint8_t* in,
                                      double* cells) {
    if (type->kind == LLG_DPI_ARRAY) {
        size_t stride = llg_dpi_stride(type, 1);
        for (size_t k = 0; k < type->count; ++k)
            llg_dpi_real_level_from_c(type->element, in + k * type->element->size,
                                      cells + llg_dpi_position(type, k) * stride);
    } else if (type->kind == LLG_DPI_REAL) {
        memcpy(cells, in, sizeof(double));
    } else if (type->kind == LLG_DPI_SHORTREAL) {
        float real;
        memcpy(&real, in, sizeof(real));
        *cells = (double)real;
    } else {
        llg_dpi_bad_shape();
    }
}

void llg_dpi_reals_to_c(const llg_dpi_type_t* type, const double* cells, void* out) {
    llg_dpi_real_level_to_c(type, cells, (uint8_t*)out);
}

void llg_dpi_reals_from_c(const llg_dpi_type_t* type, const void* in, double* cells) {
    llg_dpi_real_level_from_c(type, (const uint8_t*)in, cells);
}

void llg_dpi_dynamic_level(llg_dpi_type_t* level, const llg_dpi_type_t* element, size_t count) {
    /* svSize and svHigh report an int (H.12.2). */
    if (count > (size_t)INT32_MAX || (element->size && count > SIZE_MAX / element->size)) {
        llg_msg(LLG_MSG_INTERNAL, NULL,
                "a dynamic array or queue of %llu elements is too large for a DPI-C open array",
                (unsigned long long)count);
        abort();
    }
    memset(level, 0, sizeof(*level));
    level->kind = LLG_DPI_ARRAY;
    level->dynamic = 1u;
    level->size = count * element->size;
    level->left = 0;
    level->right = (int32_t)count - 1;
    level->count = count;
    level->element = element;
}

static void llg_dpi_walk_empty_strings(const llg_dpi_type_t* type, uint8_t* out) {
    switch (type->kind) {
    case LLG_DPI_ARRAY:
        for (size_t k = 0; k < type->count; ++k)
            llg_dpi_walk_empty_strings(type->element, out + k * type->element->size);
        break;
    case LLG_DPI_STRUCT:
        for (size_t m = 0; m < type->count; ++m)
            llg_dpi_walk_empty_strings(type->members[m].type, out + type->members[m].offset);
        break;
    case LLG_DPI_STRING: {
        const char* text = "";
        memcpy(out, &text, sizeof(text));
        break;
    }
    default:
        break;
    }
}

void llg_dpi_init_native(const llg_dpi_type_t* type, void* out) {
    memset(out, 0, type->size);
    llg_dpi_walk_empty_strings(type, (uint8_t*)out);
}

/* ---- svdpi.h: version and canonical bit/part selects (H.10.1.3, H.11.5) */

/* ---- Context call chains: svScope, user data, caller and disable state
 * (SV 35.5.3, 35.9, Annex H.9.3) */

enum {
    LLG_DPI_CHAIN_NONE = 0,       /* SystemVerilog code is running */
    LLG_DPI_CHAIN_NONCONTEXT = 1, /* foreign code of a noncontext import */
    LLG_DPI_CHAIN_CONTEXT = 2     /* foreign code of a context import */
};

struct llg_dpi_user {
    void* key;
    void* data;
    llg_dpi_user_t* next;
};

const llg_dpi_site_t* llg_dpi_next_site = NULL;

static llg_dpi_scope_t* llg_dpi_table = NULL;
static size_t llg_dpi_table_count = 0;
/* The live call-chain state; each crossing keeps the state it replaced. */
static llg_dpi_call_t llg_dpi_now = {NULL, NULL, 0, LLG_DPI_CHAIN_NONE, 0};
/* Innermost guarded foreign call (llg_dpi_guard_t) of the thread that holds
 * the run token; foreign call contexts swap it on each hand-off. */
static llg_dpi_guard_t* llg_dpi_guard_top = NULL;
/* The token holder is a foreign call context unwinding after its process was
 * killed (ADV-018): the chain is disabled and may not call exports. */
static int32_t llg_dpi_unwinding = 0;
/* Hooks of the foreign call contexts (llg_dpi_context.c), set when the first
 * context starts, so models without one never link that unit. */
static void (*llg_dpi_park_hook)(void) = NULL;
static void (*llg_dpi_context_shutdown_hook)(void) = NULL;

void llg_dpi_model_init(llg_dpi_scope_t* scopes, size_t count) {
    llg_dpi_table = scopes;
    llg_dpi_table_count = count;
    llg_vpi_on_shutdown(llg_dpi_shutdown);
}

void llg_dpi_shutdown(void) {
    if (llg_dpi_context_shutdown_hook) llg_dpi_context_shutdown_hook();
    for (size_t i = 0; i < llg_dpi_table_count; ++i) {
        llg_dpi_user_t* entry = llg_dpi_table[i].user;
        while (entry) {
            llg_dpi_user_t* next = entry->next;
            free(entry);
            entry = next;
        }
        llg_dpi_table[i].user = NULL;
    }
    llg_dpi_table = NULL;
    llg_dpi_table_count = 0;
    llg_dpi_next_site = NULL;
    memset(&llg_dpi_now, 0, sizeof(llg_dpi_now));
    llg_dpi_guard_top = NULL;
    llg_dpi_unwinding = 0;
}

void llg_dpi_context_hooks(void (*park)(void), void (*shutdown)(void)) {
    llg_dpi_park_hook = park;
    llg_dpi_context_shutdown_hook = shutdown;
}

llg_dpi_guard_t* llg_dpi_context_switch(llg_dpi_guard_t* guards, int32_t unwinding) {
    llg_dpi_guard_t* previous = llg_dpi_guard_top;
    llg_dpi_guard_top = guards;
    llg_dpi_unwinding = unwinding;
    return previous;
}

void llg_dpi_chain_snapshot(llg_dpi_call_t* out) {
    *out = llg_dpi_now;
}

int32_t llg_dpi_context_abandoned(void) {
    return llg_dpi_unwinding;
}

/* The table entry `scope` designates, or NULL for any other value: user
 * code may pass anything, so only addresses of table entries are used. */
static llg_dpi_scope_t* llg_dpi_valid_scope(const void* scope) {
    if (!scope || llg_dpi_table_count == 0) return NULL;
    uintptr_t base = (uintptr_t)llg_dpi_table;
    uintptr_t address = (uintptr_t)scope;
    if (address < base) return NULL;
    uintptr_t offset = address - base;
    if (offset % sizeof(llg_dpi_scope_t) != 0) return NULL;
    size_t index = (size_t)(offset / sizeof(llg_dpi_scope_t));
    return index < llg_dpi_table_count ? &llg_dpi_table[index] : NULL;
}

/* Report a DPI-C protocol violation as a fatal simulation error (SV 35.5.3,
 * 35.9) and request completion. Foreign code cannot be unwound, so the
 * caller returns a default value and the chain finishes normally. */
static void llg_dpi_fatal(const char* what, const char* c_name, const char* detail) {
    if (llg_rt_exiting()) return;
    llg_msg(LLG_MSG_DPI_ERROR, NULL, "%s%s", what, detail ? detail : "");
    llg_rt_mark_failed();
    llg_rt_fatal_typed(0, "DPI-C protocol violation", NULL, 0, "", c_name);
}

void llg_dpi_import_enter(llg_dpi_call_t* saved, llg_dpi_scope_t* scope, int32_t task, int32_t depth) {
    *saved = llg_dpi_now;
    (void)task;
    llg_dpi_now.scope = scope;
    llg_dpi_now.site = llg_dpi_next_site;
    llg_dpi_now.depth = depth;
    llg_dpi_now.chain = scope ? LLG_DPI_CHAIN_CONTEXT : LLG_DPI_CHAIN_NONCONTEXT;
    llg_dpi_now.acked = 0;
    llg_dpi_next_site = NULL;
}

void llg_dpi_guard_push(llg_dpi_guard_t* guard) {
    guard->outer = llg_dpi_guard_top;
    llg_dpi_guard_top = guard;
}

void llg_dpi_guard_pop(llg_dpi_guard_t* guard) {
    llg_dpi_guard_top = guard->outer;
}

/* Abandon the foreign code of the innermost guarded import; without a guard
 * it continues. */
static void llg_dpi_abandon_foreign_code(void) {
    llg_dpi_guard_t* guard = llg_dpi_guard_top;
    if (!guard) return;
    llg_dpi_guard_top = guard->outer;
    longjmp(guard->jump, 1);
}

void llg_dpi_import_abort(const llg_dpi_call_t* saved) {
    llg_dpi_now = *saved;
}

void llg_dpi_import_leave(const llg_dpi_call_t* saved, const char* c_name, int32_t task) {
    int32_t acked = llg_dpi_now.acked;
    llg_dpi_now = *saved;
    if (!task && !acked && llg_activation_cancelled()) {
        char detail[160];
        snprintf(detail, sizeof(detail),
                 "`%s` returned from a disable without calling svAckDisabledState "
                 "(SV 35.9 item c)", c_name);
        llg_dpi_fatal("DPI-C import function ", c_name, detail);
    }
}

void llg_dpi_import_abandoned(const llg_dpi_call_t* saved, int32_t status, const char* c_name) {
    llg_dpi_now = *saved;
    if (status == 0) {
        char detail[160];
        snprintf(detail, sizeof(detail),
                 "`%s` returned 0 although a disable cancelled it (SV 35.9 item b)",
                 c_name);
        llg_dpi_fatal("DPI-C import task ", c_name, detail);
    }
}

int32_t llg_dpi_task_status(int32_t status, const char* c_name) {
    int32_t disabled = llg_activation_cancelled();
    if (status != 0 && !disabled) {
        if (!llg_rt_exiting()) {
            llg_msg(LLG_MSG_DPI_ERROR, NULL, "DPI-C import task `%s` returned nonzero, but nothing disabled it (SV 35.9: an imported task returns 1 only after a disable)", c_name);
            llg_rt_mark_failed();
            llg_rt_fatal_typed(0, "DPI-C disable protocol violation", NULL, 0, "", c_name);
        }
        return 1;
    }
    if (status == 0 && disabled) {
        char detail[160];
        snprintf(detail, sizeof(detail),
                 "`%s` returned 0 although a disable cancelled it (SV 35.9 item b)",
                 c_name);
        llg_dpi_fatal("DPI-C import task ", c_name, detail);
        return 1;
    }
    return status != 0;
}

void llg_dpi_export_returns(void) {
    if (llg_rt_run_ended()) llg_dpi_abandon_foreign_code();
}

llg_dpi_fn_t llg_dpi_export_target(uint32_t id, const char* c_name, int32_t task) {
    char detail[256];
    if (llg_dpi_now.chain != LLG_DPI_CHAIN_CONTEXT) {
        snprintf(detail, sizeof(detail),
                 "`%s` was called %s; only a context import call chain may call "
                 "exported subroutines (SV 35.5.3)",
                 c_name,
                 llg_dpi_now.chain == LLG_DPI_CHAIN_NONCONTEXT
                     ? "from a noncontext import"
                     : "outside a DPI-C import call");
        llg_dpi_fatal("DPI-C export ", c_name, detail);
        return NULL;
    }
    /* 35.8 makes an exported task called from an imported function illegal
     * without a mandated check; a zero-time task runs (decision S41-D8). One
     * that can consume time is refused by llg_dpi_export_begin. */
    (void)task;
    if (llg_dpi_unwinding || llg_activation_cancelled()) {
        snprintf(detail, sizeof(detail),
                 "`%s` was called after a disable cancelled the calling import "
                 "(SV 35.9 item d)", c_name);
        llg_dpi_fatal("DPI-C export ", c_name, detail);
        /* Foreign code unwinding a killed process must not run on: its
         * context blocks for good instead of returning (ADV-018). */
        if (llg_dpi_unwinding && llg_dpi_park_hook) llg_dpi_park_hook();
        return NULL;
    }
    llg_dpi_scope_t* scope = llg_dpi_now.scope;
    if (scope) {
        for (uint32_t i = 0; i < scope->export_count; ++i) {
            if (scope->exports[i].id == id) return scope->exports[i].fn;
            if (scope->exports[i].id > id) break;
        }
    }
    snprintf(detail, sizeof(detail),
             "`%s` is not exported from the current scope `%s`; call svSetScope "
             "with a scope that exports it (SV 35.5.3)",
             c_name, scope ? scope->name : "<none>");
    llg_dpi_fatal("DPI-C export ", c_name, detail);
    return NULL;
}

int32_t llg_dpi_export_enter(llg_dpi_call_t* saved) {
    *saved = llg_dpi_now;
    saved->exiting = (uint8_t)llg_rt_exit_put_off();
    llg_dpi_now.chain = LLG_DPI_CHAIN_NONE;
    llg_dpi_now.site = NULL;
    return saved->depth + 1;
}

int32_t llg_dpi_export_abandoned(const llg_dpi_call_t* saved) {
    llg_dpi_now = *saved;
    return 1;
}

int32_t llg_dpi_export_leave(const llg_dpi_call_t* saved, int32_t task) {
    /* 35.9: a disable of the export task itself ended with its own
     * activation, so only a cancelled caller activation remains. */
    int32_t status = task && llg_activation_cancelled() ? 1 : 0;
    llg_dpi_now = *saved;
    if (saved->exiting) llg_rt_exit_resume(saved->exiting);
    return status;
}

svScope svGetScope(void) {
    return llg_dpi_now.chain == LLG_DPI_CHAIN_CONTEXT ? (svScope)llg_dpi_now.scope : NULL;
}

svScope svSetScope(const svScope scope) {
    if (llg_dpi_now.chain != LLG_DPI_CHAIN_CONTEXT) return NULL;
    svScope previous = (svScope)llg_dpi_now.scope;
    llg_dpi_scope_t* target = llg_dpi_valid_scope(scope);
    if (target) {
        llg_dpi_now.scope = target;
    } else {
        llg_msg(LLG_MSG_DPI_ERROR, NULL, "svSetScope: %p is not a scope; the context scope is unchanged", scope);
    }
    return previous;
}

const char* svGetNameFromScope(const svScope scope) {
    llg_dpi_scope_t* target = llg_dpi_valid_scope(scope);
    return target ? target->name : NULL;
}

svScope svGetScopeFromName(const char* scopeName) {
    if (!scopeName) return NULL;
    size_t low = 0;
    size_t high = llg_dpi_table_count;
    while (low < high) {
        size_t middle = low + (high - low) / 2;
        int32_t order = strcmp(llg_dpi_table[middle].name, scopeName);
        if (order == 0) return (svScope)&llg_dpi_table[middle];
        if (order < 0) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    return NULL;
}

int svPutUserData(const svScope scope, void* userKey, void* userData) {
    llg_dpi_scope_t* target = llg_dpi_valid_scope(scope);
    if (!target || !userKey || !userData) return -1;
    for (llg_dpi_user_t* entry = target->user; entry; entry = entry->next) {
        if (entry->key == userKey) {
            entry->data = userData;
            return 0;
        }
    }
    llg_dpi_user_t* entry = (llg_dpi_user_t*)malloc(sizeof(*entry));
    if (!entry) return -1;
    entry->key = userKey;
    entry->data = userData;
    entry->next = target->user;
    target->user = entry;
    return 0;
}

void* svGetUserData(const svScope scope, void* userKey) {
    llg_dpi_scope_t* target = llg_dpi_valid_scope(scope);
    if (!target || !userKey) return NULL;
    for (llg_dpi_user_t* entry = target->user; entry; entry = entry->next) {
        if (entry->key == userKey) return entry->data;
    }
    return NULL;
}

/* Any import call has a caller position (decision S41-D3; H.9.3 leaves its
 * availability open). A model without context imports or exports does not
 * track the chain: its import thunk leaves the position in
 * `llg_dpi_next_site` for the call alone. */
int svGetCallerInfo(const char** fileName, int* lineNumber) {
    const llg_dpi_site_t* site =
        llg_dpi_now.chain == LLG_DPI_CHAIN_NONE ? llg_dpi_next_site : llg_dpi_now.site;
    if (!site) return 0;
    if (fileName) *fileName = site->file;
    if (lineNumber) *lineNumber = site->line;
    return 1;
}

int svIsDisabledState(void) {
    return llg_dpi_now.chain != LLG_DPI_CHAIN_NONE &&
           (llg_dpi_unwinding || llg_activation_cancelled());
}

void svAckDisabledState(void) {
    if (llg_dpi_now.chain != LLG_DPI_CHAIN_NONE) llg_dpi_now.acked = 1;
}

/* ---- Time services ----
 *
 * svdpi.h gives each routine one sentence and Annex H none, so decision
 * S40-D7 fixes the rest: units are powers of ten in seconds, as
 * vpiTimeUnit reports them; a NULL scope means the simulation time unit
 * (the design's finest precision, the scheduler tick); svGetTime neither
 * reads nor writes `type` and fills both forms of the time, the 64-bit
 * integer as $time rounds it and the real as $realtime scales it. */

/* Femtoseconds of the unit `exponent` (2 to -15) names. */
static uint64_t llg_dpi_unit_fs(int32_t exponent) {
    uint64_t fs = 1u;
    for (int32_t i = -15; i < exponent; ++i) fs *= 10u;
    return fs;
}

/* The scope a time service asked about: 1 with `*target` NULL for the
 * simulation time unit, 0 for a value that is no scope. */
static int32_t llg_dpi_time_scope(const svScope scope, llg_dpi_scope_t** target) {
    *target = NULL;
    if (!scope) return 1;
    *target = llg_dpi_valid_scope(scope);
    return *target != NULL;
}

int svGetTime(const svScope scope, svTimeVal* time) {
    llg_dpi_scope_t* target;
    if (!time || !llg_dpi_time_scope(scope, &target)) return -1;
    uint64_t precision = llg_time_precision_fs();
    if (!precision) precision = 1u;
    uint64_t unit = target ? llg_dpi_unit_fs(target->time_unit) : precision;
    uint64_t scaled = llg_time_scaled(precision, unit);
    time->high = (uint32_t)(scaled >> 32);
    time->low = (uint32_t)scaled;
    time->real = (double)llg_time() * (double)precision / (double)unit;
    return 0;
}

int svGetTimeUnit(const svScope scope, int32_t* time_unit) {
    llg_dpi_scope_t* target;
    if (!time_unit || !llg_dpi_time_scope(scope, &target)) return -1;
    if (target) {
        *time_unit = target->time_unit;
    } else {
        uint64_t precision = llg_time_precision_fs();
        int32_t exponent = -15;
        for (; precision >= 10u; precision /= 10u) ++exponent;
        *time_unit = exponent;
    }
    return 0;
}

int svGetTimePrecision(const svScope scope, int32_t* time_precision) {
    llg_dpi_scope_t* target;
    if (!time_precision || !llg_dpi_time_scope(scope, &target)) return -1;
    if (target) {
        *time_precision = target->time_precision;
        return 0;
    }
    return svGetTimeUnit(NULL, time_precision);
}

const char* svDpiVersion(void) {
    return "1800-2005";
}

svBit svGetBitselBit(const svBitVecVal* s, int i) {
    if (!s || i < 0) return sv_0;
    return (svBit)((s[i / 32] >> (i % 32)) & 1u);
}

svLogic svGetBitselLogic(const svLogicVecVal* s, int i) {
    if (!s || i < 0) return sv_x;
    uint32_t a = (s[i / 32].aval >> (i % 32)) & 1u;
    uint32_t b = (s[i / 32].bval >> (i % 32)) & 1u;
    return (svLogic)(a | (b << 1));
}

void svPutBitselBit(svBitVecVal* d, int i, svBit s) {
    if (!d || i < 0) return;
    uint32_t mask = (uint32_t)1u << (i % 32);
    d[i / 32] = (s & 1u) ? (d[i / 32] | mask) : (d[i / 32] & ~mask);
}

void svPutBitselLogic(svLogicVecVal* d, int i, svLogic s) {
    if (!d || i < 0) return;
    uint32_t mask = (uint32_t)1u << (i % 32);
    d[i / 32].aval = (s & 1u) ? (d[i / 32].aval | mask) : (d[i / 32].aval & ~mask);
    d[i / 32].bval = (s & 2u) ? (d[i / 32].bval | mask) : (d[i / 32].bval & ~mask);
}

/* Part selects move 1..32 bits; other widths and negative indices are
 * undetermined (H.11.5) and leave the destination unchanged. */
void svGetPartselBit(svBitVecVal* d, const svBitVecVal* s, int i, int w) {
    if (!d || !s || i < 0 || w <= 0 || w > 32) return;
    uint64_t bits = s[i / 32] >> (i % 32);
    if (i % 32 + w > 32) bits |= (uint64_t)s[i / 32 + 1] << (32 - i % 32);
    uint64_t mask = w == 32 ? UINT32_MAX : (((uint64_t)1 << w) - 1u);
    *d = (svBitVecVal)((*d & ~mask) | (bits & mask));
}

void svGetPartselLogic(svLogicVecVal* d, const svLogicVecVal* s, int i, int w) {
    if (!d || !s || i < 0 || w <= 0 || w > 32) return;
    svLogicVecVal field = llg_dpi_get_field(s, (uint64_t)i, (uint32_t)w);
    uint64_t mask = w == 32 ? UINT32_MAX : (((uint64_t)1 << w) - 1u);
    d->aval = (uint32_t)((d->aval & ~mask) | field.aval);
    d->bval = (uint32_t)((d->bval & ~mask) | field.bval);
}

void svPutPartselBit(svBitVecVal* d, const svBitVecVal s, int i, int w) {
    if (!d || i < 0 || w <= 0 || w > 32) return;
    svLogicVecVal field = {s, 0};
    svLogicVecVal pair[2];
    size_t index = (size_t)i / 32u;
    size_t span = (size_t)(i % 32 + w > 32 ? 2 : 1);
    for (size_t k = 0; k < span; ++k) {
        pair[k].aval = d[index + k];
        pair[k].bval = 0;
    }
    llg_dpi_set_field(pair, (uint64_t)(i % 32), (uint32_t)w, field);
    for (size_t k = 0; k < span; ++k) d[index + k] = pair[k].aval;
}

void svPutPartselLogic(svLogicVecVal* d, const svLogicVecVal s, int i, int w) {
    if (!d || i < 0 || w <= 0 || w > 32) return;
    llg_dpi_set_field(d, (uint64_t)i, (uint32_t)w, s);
}

/* ---- svdpi.h: open arrays (H.12) ---- */

/* The array level of dimension `d` (1-based, slowest first), or NULL. */
static const llg_dpi_type_t* llg_dpi_level(const llg_dpi_open_t* open, int32_t d) {
    if (!open || d < 1 || d > open->dims) return NULL;
    const llg_dpi_type_t* level = open->type;
    for (int32_t i = 1; i < d; ++i) level = level->element;
    return level;
}

/* The element below every unpacked dimension. */
static const llg_dpi_type_t* llg_dpi_open_element(const llg_dpi_open_t* open) {
    const llg_dpi_type_t* element = open->type;
    for (int32_t i = 0; i < open->dims; ++i) element = element->element;
    return element;
}

/* Packed width of an element with a packed part (dimension 0), else 0. */
static uint32_t llg_dpi_packed_width(const llg_dpi_type_t* element) {
    switch (element->kind) {
    case LLG_DPI_BIT:
    case LLG_DPI_LOGIC:
    case LLG_DPI_INT:
    case LLG_DPI_BITVEC:
    case LLG_DPI_LOGICVEC:
        return element->width;
    default:
        return 0;
    }
}

/* Dimension `d` as [left:right]; 0 for the packed part, linearized and
 * normalized (H.12.2). Returns 0 when `d` names no dimension. */
static int32_t llg_dpi_range(const svOpenArrayHandle h, int32_t d, int32_t* left, int32_t* right) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (!open) return 0;
    if (d == 0) {
        uint32_t width = llg_dpi_packed_width(llg_dpi_open_element(open));
        if (!width) return 0;
        *left = (int32_t)width - 1;
        *right = 0;
        return 1;
    }
    const llg_dpi_type_t* level = llg_dpi_level(open, d);
    if (!level) return 0;
    *left = level->left;
    *right = level->right;
    /* A dynamic array or queue dimension is [0:size-1], [0:-1] when empty,
     * and its increment is -1 whatever its size (SV 20.7). */
    return level->dynamic ? 2 : 1;
}

int svLeft(const svOpenArrayHandle h, int d) {
    int32_t left = 0, right = 0;
    return llg_dpi_range(h, d, &left, &right) ? left : 0;
}

int svRight(const svOpenArrayHandle h, int d) {
    int32_t left = 0, right = 0;
    return llg_dpi_range(h, d, &left, &right) ? right : 0;
}

int svLow(const svOpenArrayHandle h, int d) {
    int32_t left = 0, right = 0;
    int32_t kind = llg_dpi_range(h, d, &left, &right);
    if (!kind) return 0;
    return kind == 2 || left < right ? left : right;
}

int svHigh(const svOpenArrayHandle h, int d) {
    int32_t left = 0, right = 0;
    int32_t kind = llg_dpi_range(h, d, &left, &right);
    if (!kind) return 0;
    return kind == 2 || left <= right ? right : left;
}

int svIncrement(const svOpenArrayHandle h, int d) {
    int32_t left = 0, right = 0;
    int32_t kind = llg_dpi_range(h, d, &left, &right);
    if (!kind) return 0;
    return kind != 2 && left >= right ? 1 : -1;
}

int svSize(const svOpenArrayHandle h, int d) {
    int32_t left = 0, right = 0;
    int32_t kind = llg_dpi_range(h, d, &left, &right);
    if (!kind) return 0;
    if (kind == 2) return right + 1;
    return (left > right ? left - right : right - left) + 1;
}

int svDimensions(const svOpenArrayHandle h) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (!open) return 0;
    return open->dims + (llg_dpi_packed_width(llg_dpi_open_element(open)) ? 1 : 0);
}

void* svGetArrayPtr(const svOpenArrayHandle h) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    return open ? open->data : NULL;
}

int svSizeOfArray(const svOpenArrayHandle h) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    return open && open->type->size <= (size_t)INT32_MAX ? (int32_t)open->type->size : 0;
}

/* Element address for exactly `count` original-range indices, else NULL. */
/* An element access whose number of indices differs from the array's
 * unpacked dimensions is a fatal error (S40-D6): the foreign code of the
 * import that received the handle is abandoned at the access, and the run
 * ends. An index outside its dimension only selects no element (SV 7.4.6,
 * S40-D4). */
static uint8_t* llg_dpi_element_at(const svOpenArrayHandle h, int32_t count, const int32_t* index) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (open && count != open->dims && !llg_rt_exiting()) {
        llg_msg(LLG_MSG_DPI_ERROR, NULL, "DPI-C open array element access with %" PRId32 " index(es) to an array with %" PRId32 " unpacked dimension(s)", count, open->dims);
        llg_rt_mark_failed();
        llg_rt_fatal_typed(0, "DPI-C open array index count", NULL, 0, "", "svdpi.h");
        llg_dpi_abandon_foreign_code();
    }
    if (!open || count != open->dims || count < 1) return NULL;
    const llg_dpi_type_t* level = open->type;
    uint8_t* address = (uint8_t*)open->data;
    for (int32_t i = 0; i < count; ++i) {
        /* A dynamic dimension is [0:count-1]: empty, [0:-1], it has no
         * element. */
        int64_t low = level->dynamic || level->left < level->right ? level->left : level->right;
        int64_t offset = (int64_t)index[i] - low;
        if (offset < 0 || (uint64_t)offset >= level->count) return NULL;
        address += (size_t)offset * level->element->size;
        level = level->element;
    }
    return address;
}

static uint8_t* llg_dpi_element_va(const svOpenArrayHandle h, int32_t first, va_list rest) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    int32_t index[64];
    if (!open || open->dims < 1 || open->dims > 64) return NULL;
    index[0] = first;
    for (int32_t i = 1; i < open->dims; ++i) index[i] = va_arg(rest, int32_t);
    return llg_dpi_element_at(h, open->dims, index);
}

void* svGetArrElemPtr(const svOpenArrayHandle h, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    uint8_t* address = llg_dpi_element_va(h, indx1, rest);
    va_end(rest);
    return address;
}

void* svGetArrElemPtr1(const svOpenArrayHandle h, int indx1) {
    int32_t index[1] = {indx1};
    return llg_dpi_element_at(h, 1, index);
}

void* svGetArrElemPtr2(const svOpenArrayHandle h, int indx1, int indx2) {
    int32_t index[2] = {indx1, indx2};
    return llg_dpi_element_at(h, 2, index);
}

void* svGetArrElemPtr3(const svOpenArrayHandle h, int indx1, int indx2, int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    return llg_dpi_element_at(h, 3, index);
}

/* Copy one packed element to canonical chunks. A 2-state (svBit) read of a
 * 4-state element returns its value (aval) bits, so X reads 1 and Z reads 0
 * (S40-D4; Annex H is silent). An invalid index reads the element type's
 * default (SV 7.4.6), which is 0 through the svBit accessors. */
static void llg_dpi_get_vec(const svOpenArrayHandle h, const uint8_t* element,
                            svLogicVecVal* out, int32_t logic) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (!open) return;
    const llg_dpi_type_t* type = llg_dpi_open_element(open);
    uint32_t width = llg_dpi_packed_width(type);
    if (!width) return;
    size_t count = llg_dpi_chunks(width);
    int32_t four_state = type->kind == LLG_DPI_LOGIC || type->kind == LLG_DPI_LOGICVEC;
    if (!element) {
        for (size_t i = 0; i < count; ++i) {
            out[i].aval = four_state && logic ? UINT32_MAX : 0u;
            out[i].bval = four_state && logic ? UINT32_MAX : 0u;
        }
    } else {
        memset(out, 0, count * sizeof(svLogicVecVal));
        llg_dpi_leaf_from_c(type, element, out, 0);
        if (width % 32u) {
            uint32_t mask = ((uint32_t)1u << (width % 32u)) - 1u;
            out[count - 1u].aval &= mask;
            out[count - 1u].bval &= mask;
        }
    }
    if (!logic)
        for (size_t i = 0; i < count; ++i) out[i].bval = 0;
}

static void llg_dpi_put_vec(const svOpenArrayHandle h, uint8_t* element,
                            const svLogicVecVal* in) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (!open || !element) return;
    const llg_dpi_type_t* type = llg_dpi_open_element(open);
    uint32_t width = llg_dpi_packed_width(type);
    if (!width) return;
    size_t count = llg_dpi_chunks(width);
    svLogicVecVal* chunks = llg_dpi_scratch(count);
    memcpy(chunks, in, count * sizeof(svLogicVecVal));
    if (type->kind != LLG_DPI_LOGIC && type->kind != LLG_DPI_LOGICVEC)
        for (size_t i = 0; i < count; ++i) chunks[i].aval &= ~chunks[i].bval, chunks[i].bval = 0;
    llg_dpi_leaf_to_c(type, chunks, 0, element);
    free(chunks);
}

static void llg_dpi_get_bits(svBitVecVal* d, const svOpenArrayHandle h, const uint8_t* element) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (!d || !open) return;
    size_t count = llg_dpi_chunks(llg_dpi_packed_width(llg_dpi_open_element(open)));
    if (!count) return;
    svLogicVecVal* chunks = llg_dpi_scratch(count);
    llg_dpi_get_vec(h, element, chunks, 0);
    for (size_t i = 0; i < count; ++i) d[i] = chunks[i].aval;
    free(chunks);
}

static void llg_dpi_put_bits(const svOpenArrayHandle h, uint8_t* element, const svBitVecVal* s) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (!s || !open || !element) return;
    size_t count = llg_dpi_chunks(llg_dpi_packed_width(llg_dpi_open_element(open)));
    if (!count) return;
    svLogicVecVal* chunks = llg_dpi_scratch(count);
    for (size_t i = 0; i < count; ++i) chunks[i].aval = s[i], chunks[i].bval = 0;
    llg_dpi_put_vec(h, element, chunks);
    free(chunks);
}

void svPutBitArrElemVecVal(const svOpenArrayHandle d, const svBitVecVal* s, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    llg_dpi_put_bits(d, llg_dpi_element_va(d, indx1, rest), s);
    va_end(rest);
}

void svPutBitArrElem1VecVal(const svOpenArrayHandle d, const svBitVecVal* s, int indx1) {
    int32_t index[1] = {indx1};
    llg_dpi_put_bits(d, llg_dpi_element_at(d, 1, index), s);
}

void svPutBitArrElem2VecVal(const svOpenArrayHandle d, const svBitVecVal* s, int indx1, int indx2) {
    int32_t index[2] = {indx1, indx2};
    llg_dpi_put_bits(d, llg_dpi_element_at(d, 2, index), s);
}

void svPutBitArrElem3VecVal(const svOpenArrayHandle d, const svBitVecVal* s, int indx1, int indx2,
                            int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    llg_dpi_put_bits(d, llg_dpi_element_at(d, 3, index), s);
}

void svPutLogicArrElemVecVal(const svOpenArrayHandle d, const svLogicVecVal* s, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    if (s) llg_dpi_put_vec(d, llg_dpi_element_va(d, indx1, rest), s);
    va_end(rest);
}

void svPutLogicArrElem1VecVal(const svOpenArrayHandle d, const svLogicVecVal* s, int indx1) {
    int32_t index[1] = {indx1};
    if (s) llg_dpi_put_vec(d, llg_dpi_element_at(d, 1, index), s);
}

void svPutLogicArrElem2VecVal(const svOpenArrayHandle d, const svLogicVecVal* s, int indx1,
                              int indx2) {
    int32_t index[2] = {indx1, indx2};
    if (s) llg_dpi_put_vec(d, llg_dpi_element_at(d, 2, index), s);
}

void svPutLogicArrElem3VecVal(const svOpenArrayHandle d, const svLogicVecVal* s, int indx1,
                              int indx2, int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    if (s) llg_dpi_put_vec(d, llg_dpi_element_at(d, 3, index), s);
}

void svGetBitArrElemVecVal(svBitVecVal* d, const svOpenArrayHandle s, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    llg_dpi_get_bits(d, s, llg_dpi_element_va(s, indx1, rest));
    va_end(rest);
}

void svGetBitArrElem1VecVal(svBitVecVal* d, const svOpenArrayHandle s, int indx1) {
    int32_t index[1] = {indx1};
    llg_dpi_get_bits(d, s, llg_dpi_element_at(s, 1, index));
}

void svGetBitArrElem2VecVal(svBitVecVal* d, const svOpenArrayHandle s, int indx1, int indx2) {
    int32_t index[2] = {indx1, indx2};
    llg_dpi_get_bits(d, s, llg_dpi_element_at(s, 2, index));
}

void svGetBitArrElem3VecVal(svBitVecVal* d, const svOpenArrayHandle s, int indx1, int indx2,
                            int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    llg_dpi_get_bits(d, s, llg_dpi_element_at(s, 3, index));
}

void svGetLogicArrElemVecVal(svLogicVecVal* d, const svOpenArrayHandle s, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    if (d) llg_dpi_get_vec(s, llg_dpi_element_va(s, indx1, rest), d, 1);
    va_end(rest);
}

void svGetLogicArrElem1VecVal(svLogicVecVal* d, const svOpenArrayHandle s, int indx1) {
    int32_t index[1] = {indx1};
    if (d) llg_dpi_get_vec(s, llg_dpi_element_at(s, 1, index), d, 1);
}

void svGetLogicArrElem2VecVal(svLogicVecVal* d, const svOpenArrayHandle s, int indx1, int indx2) {
    int32_t index[2] = {indx1, indx2};
    if (d) llg_dpi_get_vec(s, llg_dpi_element_at(s, 2, index), d, 1);
}

void svGetLogicArrElem3VecVal(svLogicVecVal* d, const svOpenArrayHandle s, int indx1, int indx2,
                              int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    if (d) llg_dpi_get_vec(s, llg_dpi_element_at(s, 3, index), d, 1);
}

/* Scalar element access (H.12.6) reads bit 0 of the element. */
static svLogic llg_dpi_get_scalar(const svOpenArrayHandle h, const uint8_t* element, int32_t logic) {
    svLogicVecVal chunks[2];
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (!open || !llg_dpi_packed_width(llg_dpi_open_element(open))) return logic ? sv_x : sv_0;
    if (llg_dpi_chunks(llg_dpi_packed_width(llg_dpi_open_element(open))) > 1u) {
        svLogicVecVal* wide = llg_dpi_scratch(llg_dpi_chunks(llg_dpi_packed_width(llg_dpi_open_element(open))));
        llg_dpi_get_vec(h, element, wide, logic);
        chunks[0] = wide[0];
        free(wide);
    } else {
        llg_dpi_get_vec(h, element, chunks, logic);
    }
    return (svLogic)((chunks[0].aval & 1u) | ((chunks[0].bval & 1u) << 1));
}

static void llg_dpi_put_scalar(const svOpenArrayHandle h, uint8_t* element, svLogic value) {
    const llg_dpi_open_t* open = (const llg_dpi_open_t*)h;
    if (!open || !element) return;
    uint32_t width = llg_dpi_packed_width(llg_dpi_open_element(open));
    if (!width) return;
    size_t count = llg_dpi_chunks(width);
    svLogicVecVal* chunks = llg_dpi_scratch(count);
    llg_dpi_get_vec(h, element, chunks, 1);
    chunks[0].aval = (chunks[0].aval & ~1u) | (value & 1u);
    chunks[0].bval = (chunks[0].bval & ~1u) | ((value >> 1) & 1u);
    llg_dpi_put_vec(h, element, chunks);
    free(chunks);
}

svBit svGetBitArrElem(const svOpenArrayHandle s, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    svLogic value = llg_dpi_get_scalar(s, llg_dpi_element_va(s, indx1, rest), 0);
    va_end(rest);
    return (svBit)value;
}

svBit svGetBitArrElem1(const svOpenArrayHandle s, int indx1) {
    int32_t index[1] = {indx1};
    return (svBit)llg_dpi_get_scalar(s, llg_dpi_element_at(s, 1, index), 0);
}

svBit svGetBitArrElem2(const svOpenArrayHandle s, int indx1, int indx2) {
    int32_t index[2] = {indx1, indx2};
    return (svBit)llg_dpi_get_scalar(s, llg_dpi_element_at(s, 2, index), 0);
}

svBit svGetBitArrElem3(const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    return (svBit)llg_dpi_get_scalar(s, llg_dpi_element_at(s, 3, index), 0);
}

svLogic svGetLogicArrElem(const svOpenArrayHandle s, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    svLogic value = llg_dpi_get_scalar(s, llg_dpi_element_va(s, indx1, rest), 1);
    va_end(rest);
    return value;
}

svLogic svGetLogicArrElem1(const svOpenArrayHandle s, int indx1) {
    int32_t index[1] = {indx1};
    return llg_dpi_get_scalar(s, llg_dpi_element_at(s, 1, index), 1);
}

svLogic svGetLogicArrElem2(const svOpenArrayHandle s, int indx1, int indx2) {
    int32_t index[2] = {indx1, indx2};
    return llg_dpi_get_scalar(s, llg_dpi_element_at(s, 2, index), 1);
}

svLogic svGetLogicArrElem3(const svOpenArrayHandle s, int indx1, int indx2, int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    return llg_dpi_get_scalar(s, llg_dpi_element_at(s, 3, index), 1);
}

void svPutLogicArrElem(const svOpenArrayHandle d, svLogic value, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    llg_dpi_put_scalar(d, llg_dpi_element_va(d, indx1, rest), value);
    va_end(rest);
}

void svPutLogicArrElem1(const svOpenArrayHandle d, svLogic value, int indx1) {
    int32_t index[1] = {indx1};
    llg_dpi_put_scalar(d, llg_dpi_element_at(d, 1, index), value);
}

void svPutLogicArrElem2(const svOpenArrayHandle d, svLogic value, int indx1, int indx2) {
    int32_t index[2] = {indx1, indx2};
    llg_dpi_put_scalar(d, llg_dpi_element_at(d, 2, index), value);
}

void svPutLogicArrElem3(const svOpenArrayHandle d, svLogic value, int indx1, int indx2, int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    llg_dpi_put_scalar(d, llg_dpi_element_at(d, 3, index), value);
}

void svPutBitArrElem(const svOpenArrayHandle d, svBit value, int indx1, ...) {
    va_list rest;
    va_start(rest, indx1);
    llg_dpi_put_scalar(d, llg_dpi_element_va(d, indx1, rest), (svLogic)(value & 1u));
    va_end(rest);
}

void svPutBitArrElem1(const svOpenArrayHandle d, svBit value, int indx1) {
    int32_t index[1] = {indx1};
    llg_dpi_put_scalar(d, llg_dpi_element_at(d, 1, index), (svLogic)(value & 1u));
}

void svPutBitArrElem2(const svOpenArrayHandle d, svBit value, int indx1, int indx2) {
    int32_t index[2] = {indx1, indx2};
    llg_dpi_put_scalar(d, llg_dpi_element_at(d, 2, index), (svLogic)(value & 1u));
}

void svPutBitArrElem3(const svOpenArrayHandle d, svBit value, int indx1, int indx2, int indx3) {
    int32_t index[3] = {indx1, indx2, indx3};
    llg_dpi_put_scalar(d, llg_dpi_element_at(d, 3, index), (svLogic)(value & 1u));
}
