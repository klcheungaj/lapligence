/* SIM-006 recursive container values: whole record elements, in-place
 * element locators, identity-handle elements and their lifecycle hooks,
 * repeated deletion, (SIM-007) record container members moving between
 * nested slots and containers, and queues and dynamic arrays nested in
 * values bound in place, with tracked packed-owner accounting. */
#include "llg_container.c"
#include "probe.h"
#include <string.h>

static const llg_value_desc_t wide_desc = {LLG_VALUE_PACKED, 0, 129, 0, 0, 0, 0, NULL, NULL, 0};
static const llg_value_desc_t text_desc = {LLG_VALUE_STRING, 0, 0, 0, 0, 0, 0, NULL, NULL, 0};
static const llg_value_desc_t real_desc = {LLG_VALUE_REAL, 0, 0, 0, 0, 0, 0, NULL, NULL, 0};
static const llg_value_member_desc_t record_members[] = {{&text_desc}, {&wide_desc}, {&real_desc}};
static const llg_value_desc_t record_desc = {
    LLG_VALUE_AGGREGATE, 3, 0, 0, 0, 0, 3, NULL, record_members, 3};
static const llg_value_desc_t process_desc = {LLG_VALUE_PROCESS, 0, 0, 0, 0, 0, 0, NULL, NULL, 0};
static const llg_value_desc_t event_desc = {LLG_VALUE_EVENT, 0, 0, 0, 0, 0, 0, NULL, NULL, 0};

static int live_refs;
static int32_t live_changes;
static void count_change(sv4_t* contents, sv4_t* shape, int32_t change) {
    (void)contents;
    (void)shape;
    live_changes |= change;
}
static int created_events;
static int event_objects[8];

static void count_retain(void* handle) { if (handle) ++live_refs; }
static void count_release(void* handle) { if (handle) --live_refs; }
static void* fresh_event(void) {
    CHECK(created_events < 8);
    return &event_objects[created_events++];
}
static const llg_value_handle_hooks_t hooks = {
    fresh_event, count_retain, count_release, NULL, NULL, NULL};

static void fill_record(llg_value_t* record, const char* text, uint64_t number, double real) {
    llg_native_value_init(record, &record_desc);
    llg_string_destroy(&record->value.items[0].value.string);
    record->value.items[0].value.string = llg_string_bytes(text, strlen(text));
    sv4_destroy(&record->value.items[1].value.packed);
    record->value.items[1].value.packed = sv4_from_u64(number, 129, 0);
    record->value.items[2].value.real = real;
}

static void expect_text(const llg_value_t* record, const char* text) {
    const llg_string_t* value = &record->value.items[0].value.string;
    CHECK(value->len == strlen(text));
    CHECK(value->len == 0 || memcmp(value->data, text, value->len) == 0);
}

static void check_record_queue(void) {
    llg_queue_value_array_t queue, copy;
    llg_queue_value_init(&queue, &record_desc, UINT64_MAX);
    llg_queue_value_init(&copy, &record_desc, UINT64_MAX);
    llg_value_t record = {0};
    fill_record(&record, "first", 7, 1.5);
    for (unsigned i = 0; i < 40; ++i) llg_queue_value_push_value(&queue, 1, &record);
    llg_native_value_destroy(&record);
    fill_record(&record, "front!", 9, 2.5);
    llg_queue_value_push_value(&queue, 0, &record);
    sv4_t one = sv4_from_u64(1, 32, 0);
    CHECK(llg_queue_value_insert_value(&queue, one, &record));
    CHECK(llg_queue_value_size(&queue) == 42);
    /* An in-place member write through the locator changes only that copy. */
    llg_value_t* element = llg_queue_value_element(&queue, &one, 1);
    CHECK(element);
    sv4_destroy(&element->value.items[1].value.packed);
    element->value.items[1].value.packed = sv4_from_u64(99, 129, 0);
    llg_queue_value_touch(&queue);
    llg_queue_value_copy(&copy, &queue);
    element->value.items[2].value.real = 8.0;
    llg_value_t read = {0};
    llg_native_value_init(&read, &record_desc);
    llg_value_element_read(&read, llg_queue_value_element(&copy, &one, 1));
    expect_number(sv4_clone(&read.value.items[1].value.packed), 99);
    CHECK(read.value.items[2].value.real == 2.5);
    /* A missing element reads the Table 7-1 default. */
    sv4_t far = sv4_from_u64(500, 32, 0);
    CHECK(!llg_queue_value_element(&queue, &far, 1));
    llg_value_element_read(&read, NULL);
    expect_text(&read, "");
    CHECK(read.value.items[2].value.real == 0.0);
    llg_queue_value_pop_value(&queue, 0, &read);
    expect_text(&read, "front!");
    CHECK(llg_queue_value_size(&queue) == 41);
    llg_queue_value_copy(&copy, &queue);
    size_t retained = value_test_live();
    for (unsigned i = 0; i < 200; ++i) {
        llg_queue_value_push_value(&queue, 1, &record);
        llg_queue_value_pop_value(&queue, 1, &read);
        llg_queue_value_copy(&copy, &queue);
        CHECK(value_test_live() == retained);
    }
    /* Repeated deletion and destruction after deletion are idempotent. */
    llg_queue_value_delete(&queue);
    llg_queue_value_delete(&queue);
    CHECK(llg_queue_value_size(&queue) == 0);
    llg_queue_value_destroy(&queue);
    llg_queue_value_destroy(&copy);
    llg_native_value_destroy(&read);
    llg_native_value_destroy(&record);
    sv4_destroy(&one);
    sv4_destroy(&far);
    CHECK(value_test_live() == 0);
}

static void check_assoc_records(void) {
    llg_assoc_value_t by_name, by_key;
    llg_assoc_value_init_string(&by_name, &record_desc);
    llg_assoc_value_init_integral(&by_key, &record_desc, 8, 0, 0);
    CHECK(!llg_assoc_value_element_string(&by_name, "k", 1, 0));
    llg_value_t* created = llg_assoc_value_element_string(&by_name, "k", 1, 1);
    CHECK(created);
    /* A created entry holds the element default: X for a 4-state member. */
    CHECK(sv4_is_unknown(created->value.items[1].value.packed));
    sv4_t unknown = sv4_x(8, 0);
    CHECK(!llg_assoc_value_element_integral(&by_key, &unknown, 1, 1));
    sv4_t key = sv4_from_u64(3, 8, 0);
    llg_value_t record = {0};
    fill_record(&record, "v", 5, 0.5);
    CHECK(!llg_assoc_value_set_element_integral(&by_key, &unknown, 1, &record));
    CHECK(llg_assoc_value_set_element_integral(&by_key, &key, 1, &record));
    CHECK(llg_assoc_value_element_integral(&by_key, &key, 1, 0));
    llg_assoc_value_destroy(&by_name);
    llg_assoc_value_destroy(&by_key);
    llg_native_value_destroy(&record);
    sv4_destroy(&unknown);
    sv4_destroy(&key);
    CHECK(value_test_live() == 0);
}

static void check_identity_handles(void) {
    llg_value_set_handle_hooks(&hooks);
    llg_queue_value_array_t processes, copy;
    llg_queue_value_init(&processes, &process_desc, UINT64_MAX);
    llg_queue_value_init(&copy, &process_desc, UINT64_MAX);
    int a = 0, b = 0;
    llg_queue_value_push_back_chandle(&processes, &a);
    llg_queue_value_push_back_chandle(&processes, &b);
    llg_queue_value_push_back_chandle(&processes, NULL);
    CHECK(live_refs == 2);
    llg_queue_value_copy(&copy, &processes);
    CHECK(live_refs == 4);
    llg_queue_value_method(&processes, LLG_CONTAINER_METHOD_REVERSE);
    CHECK(live_refs == 4);
    sv4_t zero = sv4_zero(32, 0);
    CHECK(llg_queue_value_get_chandle(&processes, zero) == NULL);
    void* popped = NULL;
    llg_queue_value_pop_process_to(&popped, &processes, 1);
    CHECK(popped == &a);
    CHECK(live_refs == 4); /* the reference moved into `popped` */
    count_release(popped);
    llg_queue_value_delete(&processes);
    llg_queue_value_delete(&processes);
    CHECK(live_refs == 2);
    llg_queue_value_destroy(&processes);
    llg_queue_value_destroy(&copy);
    CHECK(live_refs == 0);

    /* Associative writes and defaults keep exactly one reference per copy
     * (SIM-015: the integral-key and default setters dropped no source). */
    llg_assoc_value_t by_key;
    llg_assoc_value_init_integral(&by_key, &process_desc, 32, 0, 0);
    sv4_t three = sv4_from_u64(3, 32, 0);
    llg_assoc_value_set_integral_chandle(&by_key, three, &a);
    CHECK(live_refs == 1);
    llg_assoc_value_set_integral_chandle(&by_key, three, &b);
    CHECK(live_refs == 1);
    llg_assoc_value_set_default_chandle(&by_key, &a);
    CHECK(live_refs == 2);
    llg_assoc_value_destroy(&by_key);
    CHECK(live_refs == 0);
    sv4_destroy(&three);

    /* New event elements refer to new events; copies share them. */
    llg_dyn_value_array_t events, events_copy;
    llg_dyn_value_init(&events, &event_desc);
    llg_dyn_value_init(&events_copy, &event_desc);
    sv4_t two = sv4_from_u64(2, 32, 0);
    llg_dyn_value_new(&events, two, NULL);
    CHECK(created_events == 2);
    llg_dyn_value_copy(&events_copy, &events);
    CHECK(created_events == 2);
    sv4_t one = sv4_from_u64(1, 32, 0);
    CHECK(llg_dyn_value_get_chandle(&events_copy, one) == &event_objects[1]);
    llg_dyn_value_destroy(&events);
    llg_dyn_value_destroy(&events_copy);
    sv4_destroy(&zero);
    sv4_destroy(&one);
    sv4_destroy(&two);
    CHECK(value_test_live() == 0);
}

/* Released record leaves leave the scheduler's address-keyed state (change
 * records, clocking history) through the forget hooks before their items
 * array is freed: popped, deleted and overwritten records. */
static const void* forgotten[16];
static int forgotten_count;
static void note_forgotten(void* leaf) {
    CHECK(forgotten_count < 16);
    forgotten[forgotten_count++] = leaf;
}
static int was_forgotten(const void* leaf) {
    for (int i = 0; i < forgotten_count; ++i)
        if (forgotten[i] == leaf) return 1;
    return 0;
}

static void check_released_leaves(void) {
    const llg_value_handle_hooks_t forgetting = {
        fresh_event, count_retain, count_release, NULL, NULL, note_forgotten};
    llg_value_set_handle_hooks(&forgetting);
    llg_queue_value_array_t queue;
    llg_queue_value_init(&queue, &record_desc, UINT64_MAX);
    llg_value_t record = {0}, read = {0};
    fill_record(&record, "kept", 3, 0.5);
    llg_native_value_init(&read, &record_desc);
    llg_queue_value_push_value(&queue, 1, &record);
    llg_queue_value_push_value(&queue, 1, &record);
    sv4_t zero = sv4_zero(32, 0);
    llg_value_t* element = llg_queue_value_element(&queue, &zero, 1);
    CHECK(element);
    const void* packed = &element->value.items[1].value.packed;
    const void* real = &element->value.items[2].value.real;
    const void* text = &element->value.items[0].value.string;
    forgotten_count = 0;
    llg_queue_value_pop_value(&queue, 0, &read);
    CHECK(was_forgotten(packed) && was_forgotten(real) && !was_forgotten(text));
    CHECK(forgotten_count % 2 == 0); /* two leaves per freed record */
    element = llg_queue_value_element(&queue, &zero, 1);
    packed = &element->value.items[1].value.packed;
    forgotten_count = 0;
    llg_queue_value_delete(&queue);
    CHECK(forgotten_count == 2 && was_forgotten(packed));
    packed = &record.value.items[1].value.packed;
    llg_value_t other = {0};
    fill_record(&other, "new", 4, 1.0);
    forgotten_count = 0;
    llg_native_value_copy(&record, &other);
    CHECK(forgotten_count == 2 && was_forgotten(packed));
    llg_queue_value_destroy(&queue);
    llg_native_value_destroy(&other);
    llg_native_value_destroy(&record);
    llg_native_value_destroy(&read);
    sv4_destroy(&zero);
    llg_value_set_handle_hooks(&hooks);
    CHECK(value_test_live() == 0);
}

/* SIM-007: a record's queue/dynamic-array member moves between its nested
 * slot in a value and a standalone container, in both directions. */
static const llg_value_desc_t int_desc = {LLG_VALUE_PACKED, 0, 32, 1, 0, 0, 0, NULL, NULL, 0};
static const llg_value_desc_t ints_desc = {LLG_VALUE_CONTAINER, 11, 0, 0, 0, 0, 0, &int_desc, NULL, 0};
static const llg_value_desc_t texts_desc = {LLG_VALUE_CONTAINER, 12, 0, 0, 0, 0, 0, &text_desc, NULL, 0};
static const llg_value_member_desc_t holder_members[] = {{&text_desc}, {&ints_desc}, {&texts_desc}};
static const llg_value_desc_t holder_desc = {
    LLG_VALUE_AGGREGATE, 10, 0, 0, 0, 0, 3, NULL, holder_members, 3};

/* `ints_desc` is a dynamic array of packed elements: variable storage. */
static int64_t packed_item(const llg_nested_seq_t* nested, size_t index) {
    int64_t value = 0;
    CHECK(nested->kind == LLG_NESTED_SEQ_DYN);
    CHECK(sv4_to_index_i64(nested->array.dyn.data[index], &value));
    return value;
}

static void check_record_container_members(void) {
    llg_value_t holder = {0};
    llg_native_value_init(&holder, &holder_desc);
    llg_value_t* ints = &holder.value.items[1];
    llg_value_t* texts = &holder.value.items[2];
    CHECK(ints->value.container == NULL && llg_value_container_size(ints) == 0);

    llg_queue_t queue;
    llg_queue_init(&queue, 32, 1, 0, UINT64_MAX);
    for (uint64_t i = 1; i <= 3; ++i) {
        sv4_t value = sv4_from_u64(i * 10, 32, 1);
        llg_queue_push_back(&queue, value);
        sv4_destroy(&value);
    }
    llg_value_item_from_queue(ints, &queue);
    CHECK(llg_value_container_size(ints) == 3);
    CHECK(packed_item(ints->value.container, 0) == 10);
    CHECK(packed_item(ints->value.container, 2) == 30);

    llg_dyn_array_t dyn;
    llg_dyn_init(&dyn, 32, 1, 0);
    llg_value_item_to_dyn(&dyn, ints);
    CHECK(llg_dyn_size(&dyn) == 3);
    llg_queue_t bounded;
    llg_queue_init(&bounded, 32, 1, 0, 2);
    llg_value_item_to_queue(&bounded, ints);
    CHECK(llg_queue_size(&bounded) == 2);

    /* A dynamic array source replaces the slot; an empty one leaves null. */
    sv4_t zero = sv4_from_u64(0, 32, 0);
    sv4_t seven = sv4_from_u64(7, 32, 1);
    CHECK(llg_dyn_set(&dyn, zero, seven));
    llg_value_item_from_dyn(ints, &dyn);
    CHECK(packed_item(ints->value.container, 0) == 7);
    llg_queue_delete(&queue);
    llg_value_item_from_queue(ints, &queue);
    CHECK(ints->value.container == NULL);
    llg_value_item_to_dyn(&dyn, ints);
    CHECK(llg_dyn_size(&dyn) == 0);

    llg_queue_value_array_t words, words_copy;
    llg_queue_value_init(&words, &text_desc, UINT64_MAX);
    llg_queue_value_init(&words_copy, &text_desc, 1);
    llg_value_t word = {0};
    llg_native_value_init(&word, &text_desc);
    word.value.string = llg_string_bytes("ab", 2);
    llg_queue_value_push_value(&words, 1, &word);
    llg_string_destroy(&word.value.string);
    word.value.string = llg_string_bytes("cde", 3);
    llg_queue_value_push_value(&words, 1, &word);
    llg_native_value_destroy(&word);
    llg_value_item_from_queue_value(texts, &words);
    CHECK(llg_value_container_size(texts) == 2);
    CHECK(texts->value.container->kind == LLG_NESTED_SEQ_DYN_VALUES);
    CHECK(texts->value.container->array.dyn_values.data[1].value.string.len == 3);
    llg_dyn_value_array_t words_dyn;
    llg_dyn_value_init(&words_dyn, &text_desc);
    llg_value_item_to_dyn_value(&words_dyn, texts);
    CHECK(llg_dyn_value_size(&words_dyn) == 2);
    llg_value_item_to_queue_value(&words_copy, texts);
    CHECK(llg_queue_value_size(&words_copy) == 1);
    llg_value_item_from_dyn_value(texts, &words_dyn);
    CHECK(llg_value_container_size(texts) == 2);

    /* Copies of the holder own their nested members. */
    llg_value_t copy = {0};
    llg_native_value_init(&copy, &holder_desc);
    llg_native_value_copy(&copy, &holder);
    llg_queue_value_delete(&words);
    llg_value_item_from_queue_value(texts, &words);
    CHECK(texts->value.container == NULL);
    CHECK(llg_value_container_size(&copy.value.items[2]) == 2);

    llg_native_value_destroy(&copy);
    llg_native_value_destroy(&holder);
    llg_queue_destroy(&queue);
    llg_queue_destroy(&bounded);
    llg_dyn_destroy(&dyn);
    llg_queue_value_destroy(&words);
    llg_queue_value_destroy(&words_copy);
    llg_dyn_value_destroy(&words_dyn);
    sv4_destroy(&zero);
    sv4_destroy(&seven);
    CHECK(value_test_live() == 0);
}

/* A queue or dynamic array nested in a value keeps the storage a variable
 * has, in one pinned allocation: an alias changes the element in place,
 * outlives its deletion, and a bounded queue keeps its bound. */
static const llg_value_desc_t int_queue_desc = {
    LLG_VALUE_CONTAINER, 11, 0, 0, 0, 0, LLG_VALUE_CONTAINER_QUEUE, &int_desc, NULL, 0};
static const llg_value_desc_t int_queue2_desc = {
    LLG_VALUE_CONTAINER, 11, 0, 0, 0, 0, LLG_VALUE_CONTAINER_QUEUE + 2, &int_desc, NULL, 0};
static const llg_value_desc_t text_queue_desc = {
    LLG_VALUE_CONTAINER, 12, 0, 0, 0, 0, LLG_VALUE_CONTAINER_QUEUE, &text_desc, NULL, 0};

/* `int [int]` nested in a value: 32-bit signed integral keys. */
static const llg_value_desc_t int_assoc_desc = {
    LLG_VALUE_ASSOC, 13, 32, 1, 0, 0, 0, &int_desc, NULL, 0};

/* A live alias of a nested associative array forwards each change to the
 * owner's dependency while any live alias holds it, as a nested sequence's
 * does; its count shares the word of the pins. */
static void check_nested_assoc_live(void) {
    CHECK(llg_value_desc_valid(&int_assoc_desc));
    CHECK(sizeof(((llg_nested_assoc_t*)0)->pins) == sizeof(uint32_t));
    llg_value_t element = {0};
    llg_native_value_init(&element, &int_assoc_desc);
    sv4_t key = sv4_from_u64(5, 32, 1);
    sv4_t value = sv4_from_u64(7, 32, 1);
    sv4_t owner_marker = SV4_EMPTY;
    llg_nested_assoc_t* live_a = NULL;
    llg_nested_assoc_t* live_b = NULL;
    llg_assoc_t* la =
        llg_nested_assoc_bind_live(&element, &live_a, &owner_marker, count_change);
    llg_assoc_t* lb =
        llg_nested_assoc_bind_live(&element, &live_b, &owner_marker, count_change);
    CHECK(la == lb && live_a == live_b && live_a->publishers == 2 && live_a->pins == 3);
    CHECK(la->notify == count_change && la->contents_dependency == &owner_marker &&
          la->shape_dependency == &owner_marker);
    live_changes = 0;
    CHECK(llg_assoc_set_integral(la, key, value));
    CHECK(live_changes != 0);
    llg_nested_assoc_unpin_live(&live_a);
    CHECK(la->notify == count_change && live_b->publishers == 1);
    live_changes = 0;
    CHECK(llg_assoc_delete_integral(lb, key));
    CHECK(live_changes != 0);
    llg_nested_assoc_t* nested = live_b;
    llg_nested_assoc_unpin_live(&live_b);
    CHECK(live_b == NULL && nested->publishers == 0 && nested->pins == 1);
    CHECK(la->notify == NULL && la->contents_dependency == NULL);
    /* A plain alias after the last live one publishes nothing. */
    llg_nested_assoc_t* pin = NULL;
    llg_assoc_t* plain = llg_nested_assoc_bind(&element, &pin);
    live_changes = 0;
    CHECK(llg_assoc_set_integral(plain, key, value));
    CHECK(live_changes == 0);
    llg_nested_assoc_unpin(&pin);
    sv4_destroy(&key);
    sv4_destroy(&value);
    llg_native_value_destroy(&element);
}

static int64_t queue_item(const llg_queue_t* queue, uint64_t index) {
    sv4_t position = sv4_from_u64(index, 32, 0);
    sv4_t item = llg_queue_get(queue, position);
    int64_t value = 0;
    CHECK(sv4_to_index_i64(item, &value));
    sv4_destroy(&item);
    sv4_destroy(&position);
    return value;
}

static void check_nested_sequences(void) {
    CHECK(llg_value_desc_valid(&int_queue_desc));
    CHECK(llg_value_desc_valid(&int_queue2_desc));
    sv4_t zero = sv4_from_u64(0, 32, 0);
    sv4_t one = sv4_from_u64(1, 32, 0);
    sv4_t two = sv4_from_u64(2, 32, 0);
    sv4_t three = sv4_from_u64(3, 32, 0);
    sv4_t five = sv4_from_u64(5, 32, 1);
    sv4_t nine = sv4_from_u64(9, 32, 1);

    /* `int qq[$][$]` with two empty elements. */
    llg_queue_value_array_t outer;
    llg_queue_value_init(&outer, &int_queue_desc, UINT64_MAX);
    llg_value_t empty = {0};
    llg_native_value_init(&empty, &int_queue_desc);
    llg_queue_value_push_value(&outer, 1, &empty);
    llg_queue_value_push_value(&outer, 1, &empty);
    llg_value_t* first = llg_queue_value_element(&outer, &zero, 1);
    CHECK(first && first->value.container == NULL);

    /* Two aliases of one element share its storage: no change is lost. */
    llg_nested_seq_t* pin_a = NULL;
    llg_nested_seq_t* pin_b = NULL;
    llg_queue_t* a = llg_nested_seq_bind(first, &pin_a);
    llg_queue_t* b = llg_nested_seq_bind(first, &pin_b);
    CHECK(a == b && pin_a == pin_b && pin_a->pins == 3);
    CHECK(pin_a->kind == LLG_NESTED_SEQ_QUEUE);
    llg_queue_push_back(a, five);
    llg_queue_push_back(b, nine);
    CHECK(llg_value_container_size(first) == 2);
    CHECK(queue_item(a, 0) == 5 && queue_item(a, 1) == 9);

    /* A live alias forwards each change to the owner's dependency while any
     * live alias holds the element; after the last, it publishes nothing. */
    sv4_t owner_marker = SV4_EMPTY;
    llg_nested_seq_t* live_a = NULL;
    llg_nested_seq_t* live_b = NULL;
    llg_queue_t* la = llg_nested_seq_bind_live(first, &live_a, &owner_marker, count_change);
    llg_queue_t* lb = llg_nested_seq_bind_live(first, &live_b, &owner_marker, count_change);
    CHECK(la == a && lb == a && live_a->publishers == 2);
    CHECK(la->notify == count_change && la->contents_dependency == &owner_marker &&
          la->shape_dependency == &owner_marker);
    live_changes = 0;
    llg_queue_push_back(la, one);
    CHECK(live_changes != 0);
    llg_nested_seq_unpin_live(&live_a);
    CHECK(a->notify == count_change && pin_a->publishers == 1);
    live_changes = 0;
    sv4_t popped = llg_queue_pop_back(lb);
    CHECK(live_changes != 0 && sv4_same(popped, one));
    sv4_destroy(&popped);
    llg_nested_seq_unpin_live(&live_b);
    CHECK(a->notify == NULL && a->contents_dependency == NULL && pin_a->publishers == 0);
    CHECK(pin_a->pins == 3 && llg_value_container_size(first) == 2);

    /* A write at the size appends; one further is ignored with a warning. */
    sv4_t path[2];
    path[0] = zero;
    path[1] = two;
    CHECK(llg_queue_value_set_nested(&outer, path, 2, five));
    CHECK(llg_value_container_size(first) == 3 && queue_item(a, 2) == 5);
    path[1] = sv4_from_u64(4, 32, 0);
    CHECK(!llg_queue_value_set_nested(&outer, path, 2, five));
    CHECK(llg_value_container_size(first) == 3);
    sv4_destroy(&path[1]);
    /* The null default of an empty element takes position 0 the same way. */
    path[0] = one;
    path[1] = zero;
    CHECK(llg_queue_value_set_nested(&outer, path, 2, nine));
    sv4_t read = llg_queue_value_get_nested(&outer, path, 2);
    CHECK(sv4_same(read, nine));
    sv4_destroy(&read);
    /* An invalid position reads the element default (x: four-state). */
    path[1] = three;
    read = llg_queue_value_get_nested(&outer, path, 2);
    CHECK(sv4_is_unknown(read));
    sv4_destroy(&read);

    /* A whole store while an alias is bound assigns in place: the alias
     * still names the element, through a nested store and through a value
     * copy over the slot. */
    llg_dyn_array_t replacement;
    llg_dyn_init(&replacement, 32, 1, 0);
    llg_dyn_assign_values(&replacement, &nine, 1);
    CHECK(llg_queue_value_set_nested_container_from_packed(&outer, &zero, 1,
                                                          &replacement));
    CHECK(first->value.container == pin_a && llg_queue_size(a) == 1);
    CHECK(queue_item(a, 0) == 9);
    llg_value_t other = {0};
    llg_native_value_init(&other, &int_queue_desc);
    llg_nested_seq_t* other_pin = NULL;
    llg_queue_t* other_queue = llg_nested_seq_bind(&other, &other_pin);
    llg_queue_push_back(other_queue, five);
    llg_queue_push_back(other_queue, five);
    llg_nested_seq_unpin(&other_pin);
    CHECK(llg_queue_value_set_element(&outer, &zero, 1, &other));
    CHECK(first->value.container == pin_a && llg_queue_size(a) == 2);
    CHECK(queue_item(a, 1) == 5);
    llg_native_value_destroy(&other);
    llg_dyn_destroy(&replacement);

    /* A deleted element stays valid for its aliases until they unpin. */
    llg_queue_value_delete(&outer);
    CHECK(pin_a->pins == 2 && llg_queue_size(a) == 2);
    llg_nested_seq_unpin(&pin_a);
    CHECK(pin_a == NULL && pin_b->pins == 1);
    llg_nested_seq_unpin(&pin_b);
    llg_nested_seq_unpin(&pin_b);

    /* A bounded queue keeps its bound through its alias and through a
     * converted copy from an unbounded one. */
    llg_value_t bounded = {0};
    llg_native_value_init(&bounded, &int_queue2_desc);
    llg_nested_seq_t* pin = NULL;
    llg_queue_t* limited = llg_nested_seq_bind(&bounded, &pin);
    llg_queue_push_back(limited, five);
    llg_queue_push_back(limited, nine);
    llg_queue_push_back(limited, five);
    CHECK(llg_queue_size(limited) == 2);
    llg_nested_seq_unpin(&pin);
    llg_value_t source = {0};
    llg_native_value_init(&source, &int_queue_desc);
    llg_queue_t* unlimited = llg_nested_seq_bind(&source, &pin);
    for (int i = 0; i < 4; ++i) llg_queue_push_back(unlimited, nine);
    llg_nested_seq_unpin(&pin);
    llg_native_value_copy(&bounded, &source);
    CHECK(llg_value_container_size(&bounded) == 2);
    CHECK(bounded.value.container->array.queue.limit == 2);

    /* Queue and dynamic array of one element type convert on a copy, and an
     * emptied sequence equals the null default. */
    llg_value_t dynamic = {0};
    llg_native_value_init(&dynamic, &ints_desc);
    llg_native_value_copy(&dynamic, &source);
    CHECK(dynamic.value.container->kind == LLG_NESTED_SEQ_DYN);
    CHECK(llg_value_container_size(&dynamic) == 4);
    CHECK(llg_value_equality(&dynamic, &source, 0) == LLG_VALUE_EQUAL);
    CHECK(llg_value_equality(&dynamic, &bounded, 0) == LLG_VALUE_UNEQUAL);
    unlimited = llg_nested_seq_bind(&source, &pin);
    llg_queue_delete(unlimited);
    llg_nested_seq_unpin(&pin);
    CHECK(source.value.container != NULL);
    CHECK(llg_value_equality(&source, &empty, 1) == LLG_VALUE_EQUAL);
    CHECK(llg_nested_seq_equal(source.value.container, NULL));

    /* Elements that are values keep value storage. */
    llg_value_t texts = {0};
    llg_native_value_init(&texts, &text_queue_desc);
    llg_queue_value_array_t* words = llg_nested_seq_bind(&texts, &pin);
    CHECK(pin->kind == LLG_NESTED_SEQ_QUEUE_VALUES);
    llg_value_t word = {0};
    llg_native_value_init(&word, &text_desc);
    word.value.string = llg_string_bytes("ab", 2);
    llg_queue_value_push_value(words, 1, &word);
    llg_nested_seq_unpin(&pin);
    CHECK(llg_value_container_size(&texts) == 1);
    llg_value_t* stored = llg_nested_seq_value_at(&texts, zero);
    CHECK(stored && stored->value.string.len == 2);
    CHECK(llg_nested_seq_value_at(&texts, one) == NULL);

    /* Whole writes at a queue's size append, for value elements one level
     * down and for a nested queue at the outer queue's own size, also both
     * in one write (SV 7.10.1); a write further out stores nothing. */
    llg_queue_value_array_t lines;
    llg_queue_value_init(&lines, &text_queue_desc, UINT64_MAX);
    path[0] = zero;
    path[1] = zero;
    CHECK(llg_queue_value_set_nested_string(&lines, path, 2, llg_string_bytes("x", 1)));
    stored = llg_queue_value_element(&lines, &zero, 1);
    CHECK(llg_queue_value_size(&lines) == 1 && stored && llg_value_container_size(stored) == 1);
    llg_dyn_value_array_t no_words;
    llg_dyn_value_init(&no_words, &text_desc);
    CHECK(llg_queue_value_set_nested_container(&lines, &zero, 1, &no_words));
    CHECK(llg_queue_value_size(&lines) == 1);
    CHECK(!llg_queue_value_set_nested_container(&lines, &two, 1, &no_words));
    CHECK(llg_queue_value_size(&lines) == 1);
    CHECK(llg_queue_value_set_nested_string(&lines, path, 2, llg_string_bytes("x", 1)));
    path[1] = one;
    CHECK(llg_queue_value_set_nested_string(&lines, path, 2, llg_string_bytes("yz", 2)));
    path[1] = three;
    CHECK(!llg_queue_value_set_nested_string(&lines, path, 2, llg_string_bytes("w", 1)));
    stored = llg_queue_value_element(&lines, &zero, 1);
    CHECK(stored && llg_value_container_size(stored) == 2);
    stored = llg_nested_seq_value_at(stored, one);
    CHECK(stored && stored->value.string.len == 2);
    llg_dyn_value_destroy(&no_words);
    llg_queue_value_destroy(&lines);

    llg_native_value_destroy(&word);
    llg_native_value_destroy(&texts);
    llg_native_value_destroy(&dynamic);
    llg_native_value_destroy(&source);
    llg_native_value_destroy(&bounded);
    llg_native_value_destroy(&empty);
    llg_queue_value_destroy(&outer);
    sv4_destroy(&zero);
    sv4_destroy(&one);
    sv4_destroy(&two);
    sv4_destroy(&three);
    sv4_destroy(&five);
    sv4_destroy(&nine);
    CHECK(value_test_live() == 0);
}

int main(void) {
    check_record_queue();
    check_assoc_records();
    check_identity_handles();
    check_record_container_members();
    check_nested_sequences();
    check_nested_assoc_live();
    check_released_leaves();
    puts("container value probe passed");
    return 0;
}
