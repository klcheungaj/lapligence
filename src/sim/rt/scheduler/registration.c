// Registration tables (llg_rt.h): a reader holds the references of one table
// in owned storage while its rows register and decodes their reference and
// text fields. Registration runs once, before any hot path, so its code sits
// in the outlying section (LLG_OUTLYING) like the other code only some
// designs reach.

typedef struct {
    const llg_reg_table_t* table;
    llg_reg_ref_t* refs;
    // A field named no reference or no text of the table.
    int32_t bad;
} llg_reg_reader_t;

// Whether `table` is well formed; if so its references are stored.
static LLG_OUTLYING int32_t reg_reader_open(llg_reg_reader_t* reader,
                                            const llg_reg_table_t* table) {
    reader->table = table;
    reader->refs = NULL;
    reader->bad = 0;
    if (!table->rows || !table->count || !table->refs != !table->ref_count ||
        !table->pool != !table->pool_bytes ||
        (table->pool && table->pool[table->pool_bytes - 1u] != '\0'))
        return 0;
    if (table->ref_count) {
        // Zeroed, so a reference the table's function left out reads as none.
        reader->refs = (llg_reg_ref_t*)llg_checked_calloc(table->ref_count, sizeof(*reader->refs),
                                                          "registration references");
        table->refs(reader->refs);
    }
    return 1;
}

static LLG_OUTLYING void reg_reader_close(llg_reg_reader_t* reader) {
    free(reader->refs);
    reader->refs = NULL;
}

// Field `field` as an object reference: NULL for 0.
static LLG_OUTLYING void* reg_object(llg_reg_reader_t* reader, uint32_t field) {
    if (!field) return NULL;
    if (field > reader->table->ref_count || !reader->refs[field - 1u].object) {
        reader->bad = 1;
        return NULL;
    }
    return reader->refs[field - 1u].object;
}

// Field `field` as a function reference: NULL for 0.
static LLG_OUTLYING llg_reg_fn reg_function(llg_reg_reader_t* reader, uint32_t field) {
    if (!field) return NULL;
    if (field > reader->table->ref_count || !reader->refs[field - 1u].function) {
        reader->bad = 1;
        return NULL;
    }
    return reader->refs[field - 1u].function;
}

// The `count` object references from field `field` on (NULL for none: then
// `field` is 0).
static LLG_OUTLYING const llg_reg_ref_t* reg_objects(llg_reg_reader_t* reader, uint32_t field,
                                                     uint32_t count) {
    const uint32_t refs = reader->table->ref_count;
    if (!count || !field || count > refs || field - 1u > refs - count) {
        if (count || field) reader->bad = 1;
        return NULL;
    }
    const llg_reg_ref_t* first = &reader->refs[field - 1u];
    for (uint32_t index = 0; index < count; index++)
        if (!first[index].object) reader->bad = 1;
    return first;
}

// Field `field` as text: NULL for 0. The pool ends with a NUL, so every
// offset in it starts a terminated string.
static LLG_OUTLYING const char* reg_text(llg_reg_reader_t* reader, uint32_t field) {
    if (!field) return NULL;
    if (field > reader->table->pool_bytes) {
        reader->bad = 1;
        return NULL;
    }
    return reader->table->pool + (field - 1u);
}

// Registers row `index` of a call (counted across its tables); reports its
// own refusal.
typedef int32_t (*llg_reg_row_fn)(llg_reg_reader_t* reader, const void* row, uint32_t index,
                                  void* context);

// The rows of `count` tables, `size` bytes each, through `row` in order. A
// malformed table goes to `refused` with the index its first row would have.
static LLG_OUTLYING int32_t reg_tables_register(const llg_reg_table_t* tables, uint32_t count,
                                                size_t size, llg_reg_row_fn row, void* context,
                                                int32_t (*refused)(uint32_t index)) {
    if (!tables || !count) return refused(0);
    uint32_t index = 0;
    for (uint32_t table = 0; table < count; table++) {
        llg_reg_reader_t reader;
        if (!reg_reader_open(&reader, &tables[table])) return refused(index);
        const unsigned char* rows = (const unsigned char*)tables[table].rows;
        int32_t registered = 1;
        for (uint32_t at = 0; registered && at < tables[table].count; at++, index++)
            registered = row(&reader, rows + (size_t)at * size, index, context);
        reg_reader_close(&reader);
        if (!registered) return 0;
    }
    return 1;
}
