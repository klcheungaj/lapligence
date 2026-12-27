use super::*;

/// A model text in the emitter's shape: leading markers, header text, a
/// copied constant, objects, a small single-caller helper, two large bodies,
/// a table no other unit can declare, the start function and `main`.
fn model(padding: usize) -> String {
    let pad = |name: &str| {
        (0..padding)
            .map(|line| format!("    {name}_sink += {line};\n"))
            .collect::<String>()
    };
    format!(
        "// llg-generated C11 model for design `t`
#define LLG_MODEL_VALUE_ABI 5
#define LLG_MODEL_PROCESS_ABI 3
#include \"llg_rt.h\"
#if UINTPTR_MAX == UINT64_MAX
_Static_assert(sizeof(int) == 4, \"int\");
#endif
typedef struct {{ int a; }} frame_t;
LLG_CO_ROOT_FRAME_OK(frame_t);
static const uint64_t llg_constant_1_bits[] = {{ 1, 2 }};
static const sv4_t llg_constant_1 = SV4_LITERAL(llg_constant_1_bits, NULL, 65, 0);
static int shared_counter, big_a_sink, big_b_sink;
static int private_state;
int storage;
static void helper(int x);
static void big_a(void);
static void big_b(void);
/* the helper of big_a */
static void helper(int x) {{ shared_counter += x; }}
static void big_a(void) {{
    helper(1);
    private_state += (int)sizeof(llg_constant_1);
    storage += 1;
{}}}
static LLG_MODEL_SHARED void big_b(void) {{
    shared_counter += (int)sizeof(llg_constant_1);
    storage += 2;
{}}}
static const struct {{ void (*fn)(void); }} table[] = {{ {{ big_a }}, {{ big_b }} }};
int llg_model_start(int argc, char** argv) {{
    (void)argc; (void)argv;
    for (size_t n = 0; n < sizeof(table) / sizeof(table[0]); ++n) table[n].fn();
    return shared_counter;
}}
#ifndef LLG_MODEL_NO_MAIN
int main(int argc, char** argv) {{ return llg_model_start(argc, argv); }}
#endif
",
        pad("big_a"),
        pad("big_b")
    )
}

fn files_of(text: &str, unit_bytes: usize) -> Vec<(String, String)> {
    split(text, unit_bytes)
        .unwrap()
        .unwrap_or_else(|| vec![("model.c".to_owned(), text.to_owned())])
}

fn file<'a>(files: &'a [(String, String)], name: &str) -> &'a str {
    files
        .iter()
        .find(|(file, _)| file == name)
        .map(|(_, text)| text.as_str())
        .unwrap_or_else(|| panic!("no {name} in {files:?}"))
}

fn defining<'a>(files: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    let definition = format!(" {name}(");
    files
        .iter()
        .filter(|(_, text)| {
            text.lines().any(|line| {
                !line.starts_with(' ')
                    && line.contains(&definition)
                    && line.contains('{')
                    && !line.trim_end().ends_with(';')
            })
        })
        .map(|(file, _)| file.as_str())
        .collect()
}

#[test]
fn a_model_within_one_unit_stays_one_file_byte_for_byte() {
    let text = model(4);
    assert_eq!(split(&text, text.len()).unwrap(), None);
    assert_eq!(split(&text, usize::MAX).unwrap(), None);
}

#[test]
fn model_header_is_the_leading_comment_and_define_lines() {
    let text = model(1);
    assert_eq!(
        model_header(&text),
        "// llg-generated C11 model for design `t`\n#define LLG_MODEL_VALUE_ABI 5\n#define LLG_MODEL_PROCESS_ABI 3\n"
    );
    assert_eq!(model_header("int x;\n"), "");
}

#[test]
fn every_function_is_defined_once_and_named_symbols_are_declared() {
    let text = model(200);
    let files = files_of(&text, 4096);
    let names = files
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names[0], HEADER_NAME, "{names:?}");
    assert!(
        names.contains(&"model.c") && names.contains(&"model_1.c"),
        "{names:?}"
    );
    for function in ["helper", "big_a", "big_b", "llg_model_start", "main"] {
        assert_eq!(
            defining(&files, function).len(),
            1,
            "{function}: {files:#?}"
        );
    }
    // What only big_a uses moves with it and stays `static`.
    let big_a = defining(&files, "big_a")[0];
    assert_eq!(defining(&files, "helper"), vec![big_a]);
    assert!(file(&files, big_a).contains("static int private_state;"));
    assert!(file(&files, big_a).contains("static void helper(int x) {"));
    // Bodies the table in `model.c` names are exported and declared there.
    let big_b = defining(&files, "big_b")[0];
    assert_ne!(big_a, big_b);
    assert!(file(&files, big_b).contains("LLG_INTERNAL LLG_MODEL_SHARED void big_b(void) {"));
    let model_c = file(&files, "model.c");
    assert!(
        model_c.contains("LLG_INTERNAL void big_a(void);"),
        "{model_c}"
    );
    assert!(
        model_c.contains("LLG_INTERNAL LLG_MODEL_SHARED void big_b(void);"),
        "{model_c}"
    );
    assert!(model_c.contains("LLG_INTERNAL int shared_counter, big_a_sink, big_b_sink;"));
    assert!(file(&files, big_b).contains("extern LLG_INTERNAL int shared_counter;"));
    // An object without `static` that both units name is hidden as well, so
    // neither reaches it through the GOT.
    assert!(
        model_c.contains("LLG_ORDERED LLG_INTERNAL int storage;"),
        "{model_c}"
    );
    assert!(file(&files, big_a).contains("extern LLG_INTERNAL int storage;"));
    assert!(file(&files, big_b).contains("extern LLG_INTERNAL int storage;"));
    // The table without a complete type stays with its only user.
    assert_eq!(defining(&files, "llg_model_start"), vec!["model.c"]);
    assert!(model_c.contains("static const struct { void (*fn)(void); } table[]"));
}

/// GCC's link-time partitioning would otherwise place the objects partition
/// by partition: every object definition of a unit is `LLG_ORDERED`.
#[test]
fn unit_objects_are_ordered_and_declarations_are_not() {
    let text = model(200);
    let files = files_of(&text, 4096);
    let model_c = file(&files, "model.c");
    assert!(
        model_c.contains("LLG_ORDERED LLG_INTERNAL int shared_counter, big_a_sink, big_b_sink;"),
        "{model_c}"
    );
    assert!(model_c.contains("LLG_ORDERED static const struct { void (*fn)(void); } table[]"));
    let big_a = defining(&files, "big_a")[0];
    assert!(file(&files, big_a).contains("LLG_ORDERED static int private_state;"));
    let big_b = defining(&files, "big_b")[0];
    assert!(file(&files, big_b).contains("\nextern LLG_INTERNAL int shared_counter;"));
    assert!(!file(&files, HEADER_NAME).contains("LLG_ORDERED"));
    for (name, source) in &files {
        assert!(
            !source.contains("LLG_ORDERED static void")
                && !source.contains("LLG_ORDERED int llg_model_start"),
            "{name} marks a function"
        );
    }
}

#[test]
fn header_holds_types_and_copied_constants_and_units_repeat_the_markers() {
    let text = model(200);
    let files = files_of(&text, 4096);
    let header = file(&files, HEADER_NAME);
    assert!(header.starts_with("#include \"llg_rt.h\"\n"), "{header}");
    assert!(!header.contains("#define LLG_MODEL_VALUE_ABI"));
    for expected in [
        "_Static_assert(sizeof(int) == 4, \"int\");",
        "typedef struct { int a; } frame_t;",
        "LLG_CO_ROOT_FRAME_OK(frame_t);",
        "static const uint64_t llg_constant_1_bits[] = { 1, 2 };",
        "static const sv4_t llg_constant_1 = SV4_LITERAL(llg_constant_1_bits, NULL, 65, 0);",
    ] {
        assert!(header.contains(expected), "{expected}: {header}");
    }
    for (name, unit) in files.iter().skip(1) {
        assert!(unit.starts_with(model_header(&text)), "{name}: {unit}");
        assert!(unit.contains("#include \"model.h\"\n"), "{name}");
        assert!(
            !unit.contains("llg_constant_1 ="),
            "{name}: constants live in the header"
        );
    }
    assert!(!header.contains("static void big_a(void);"));
    assert!(file(&files, "model.c").contains("#ifndef LLG_MODEL_NO_MAIN\nint main("));
}

#[test]
fn constants_one_unit_names_are_defined_in_it_alone() {
    let text = model(200)
        .replace(
            "static int shared_counter,",
            "static const uint64_t llg_constant_2_bits[] = { 3, 4 };\n\
             static const sv4_t llg_constant_2 = SV4_LITERAL(llg_constant_2_bits, NULL, 65, 0);\n\
             static int shared_counter,",
        )
        .replace(
            "    shared_counter += (int)sizeof(llg_constant_1);\n",
            "    shared_counter += (int)sizeof(llg_constant_1) + (int)sizeof(llg_constant_2);\n",
        );
    let files = files_of(&text, 4096);
    let big_b = defining(&files, "big_b")[0];
    assert_ne!(big_b, defining(&files, "big_a")[0]);
    for (name, source) in &files {
        for constant in [
            "static const uint64_t llg_constant_2_bits[] = { 3, 4 };\n",
            "static const sv4_t llg_constant_2 = SV4_LITERAL(",
        ] {
            let defined = source
                .lines()
                .any(|line| line.starts_with(constant.trim_end()));
            assert_eq!(defined, name == big_b, "{name}: {constant}\n{source}");
        }
        assert!(!source.contains("LLG_ORDERED static const sv4_t"), "{name}");
    }
    assert!(file(&files, HEADER_NAME).contains("static const sv4_t llg_constant_1 ="));
}

#[test]
fn partition_is_deterministic_and_balances_bodies() {
    let text = model(400);
    let first = files_of(&text, 8192);
    assert_eq!(first, files_of(&text, 8192));
    // Never more units than groups of work.
    assert!(
        first.len() <= 4,
        "{:?}",
        first.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
}

#[test]
fn text_outside_the_grammar_stays_one_unit() {
    for text in [
        // An unbalanced body.
        format!("{}static void f(void) {{\n", model(200)),
        // A conditional group that never closes.
        format!("#if A\n{}", model(200)),
        // Header text that names a model object.
        format!("{}typedef char check[sizeof(private_state)];\n", model(200)),
    ] {
        assert_eq!(
            files_of(&text, 4096),
            vec![("model.c".to_owned(), text.clone())]
        );
    }
}

#[test]
fn declarator_names_skip_pointers_attributes_and_parentheses() {
    let text = "static const llg_co_desc_t a_desc LLG_MAYBE_UNUSED;\n\
                static llg_nba_shadow_t* const b[3] = { 0 };\n\
                static void (*const c[2])(void) = { 0, 0 };\n\
                static llg_co_status_t d(llg_co_frame_t* co, llg_co_chain_t* ch);\n\
                static LLG_MODEL_SHARED void e(void* context) { (void)context; }\n\
                sv4_t f = SV4_EMPTY, g[4];\n";
    let tokens = lex(text.as_bytes());
    let mut interner = HashMap::new();
    let items = Parser {
        text,
        tokens: &tokens,
        interner: &mut interner,
    }
    .items()
    .unwrap();
    let mut by_sym = interner
        .iter()
        .map(|(name, sym)| (*sym, *name))
        .collect::<Vec<_>>();
    by_sym.sort_unstable();
    let name = |sym: Sym| by_sym[sym as usize].1;
    let names = items
        .iter()
        .map(|item| item.names().into_iter().map(name).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        vec![
            vec!["a_desc"],
            vec!["b"],
            vec!["c"],
            vec!["d"],
            vec!["e"],
            vec!["f", "g"]
        ]
    );
    assert!(matches!(items[3].kind, ItemKind::Prototype { .. }));
    assert!(matches!(items[4].kind, ItemKind::Function { .. }));
}

/// The declarator scan must never take a runtime attribute macro for a name.
#[test]
fn attribute_macros_cover_the_compiler_header() {
    let (_, header) = crate::sim::rt::platform_headers()
        .iter()
        .find(|(name, _)| *name == "llg_compiler.h")
        .expect("llg_compiler.h");
    let mut defined = header
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("#define "))
        .filter(|rest| rest.contains("__attribute__") || rest.contains("__declspec"))
        .filter_map(|rest| rest.split_whitespace().next())
        .filter(|name| !name.contains('('))
        .collect::<Vec<_>>();
    defined.sort_unstable();
    defined.dedup();
    for name in &defined {
        assert!(
            ATTRIBUTE_MACROS.contains(name),
            "{name} is missing from ATTRIBUTE_MACROS"
        );
    }
}

/// The build reads DPI-C markers from model sources only.
#[test]
fn dpi_markers_stay_in_model_sources() {
    let text = format!(
        "{}/* llg DPI-C import: c_name=imp context=0 pure=0; external calls remain observable. */\n\
         extern int imp(int a);\n\
         /* llg DPI-C export: c_name=ex */\n\
         int ex(int a);\n\
         int ex(int a) {{ return imp(a) + shared_counter; }}\n",
        model(200)
    );
    let files = files_of(&text, 4096);
    let header = file(&files, HEADER_NAME);
    assert!(
        header.contains("/* llg DPI-C import: c_name=imp context=0"),
        "{header}"
    );
    assert!(header.contains("extern int imp(int a);"));
    let ex = defining(&files, "ex");
    assert_eq!(ex.len(), 1);
    let unit = file(&files, ex[0]);
    assert!(
        unit.contains("/* llg DPI-C export: c_name=ex */\nint ex(int a);\nint ex(int a) {"),
        "{unit}"
    );
    for (name, _) in &files {
        assert!(is_model_source(name), "{name}");
    }
    assert!(!is_model_source("model.symbols.tsv"));
}

#[test]
fn inline_functions_are_copied_or_stay_with_their_users() {
    let text = format!(
        "{}static inline size_t digit(unsigned s) {{ return llg_constant_1_bits[0] + s; }}\n\
         static inline void bump(void) {{ shared_counter++; }}\n\
         static void user_a(void) {{\n    bump();\n    (void)digit(1);\n{}}}\n\
         static void user_b(void) {{\n    (void)digit(2);\n{}}}\n",
        model(200),
        "    shared_counter += 1;\n".repeat(200),
        "    shared_counter += 2;\n".repeat(200)
    );
    let files = files_of(&text, 4096);
    let header = file(&files, HEADER_NAME);
    assert!(
        header.contains("static inline size_t digit(unsigned s) {"),
        "{header}"
    );
    assert_eq!(defining(&files, "digit"), vec![HEADER_NAME]);
    assert_eq!(defining(&files, "bump"), vec!["model.c"]);
    assert_eq!(defining(&files, "user_a"), vec!["model.c"]);
    assert_ne!(defining(&files, "user_b"), vec!["model.c"]);
    assert!(!files
        .iter()
        .any(|(_, text)| text.contains("LLG_INTERNAL inline")));
}

/// A model whose bulk is data, as instance-heavy designs emit: many small
/// objects no single function names, tables two functions name, a
/// forward-declared descriptor and a few small functions.
fn data_model(count: usize) -> String {
    let mut text = String::from(
        "// llg-generated C11 model for design `d`
#define LLG_MODEL_VALUE_ABI 5
#include \"llg_rt.h\"
typedef struct { int* target; } shadow_t;
typedef struct { int first; } desc_t;
static const desc_t forward_desc;
",
    );
    for k in 0..count {
        text.push_str(&format!("int cell_{k} = 0;\n"));
    }
    for k in 0..count {
        text.push_str(&format!("static shadow_t shadow_{k} = {{ &cell_{k} }};\n"));
    }
    let list = |prefix: &str| {
        (0..count)
            .map(|k| format!("&{prefix}_{k}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    text.push_str(&format!(
        "static int* const cells[{count}] = {{ {} }};
static shadow_t* const shadows[{count}] = {{ {} }};
static const desc_t forward_desc = {{ 7 }};
static void defaults(void) {{
    for (int n = 0; n < {count}; ++n) {{ *cells[n] = forward_desc.first; shadows[n]->target = cells[n]; }}
}}
static void release(void) {{
    for (int n = 0; n < {count}; ++n) {{ shadows[n]->target = 0; *cells[n] = 0; }}
}}
int llg_model_start(int argc, char** argv) {{
    (void)argc; (void)argv;
    defaults();
    release();
    return 0;
}}
#ifndef LLG_MODEL_NO_MAIN
int main(int argc, char** argv) {{ return llg_model_start(argc, argv); }}
#endif
",
        list("cell"),
        list("shadow")
    ));
    text
}

/// The names of the objects `source` defines, in order.
fn object_definitions(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.strip_prefix("LLG_ORDERED "))
        .filter_map(|rest| rest.split(" = ").next())
        .filter_map(|head| head.split_whitespace().last())
        .map(|name| name.trim_end_matches(';'))
        .map(|name| name.split('[').next().unwrap_or(name))
        .collect()
}

#[test]
fn data_no_function_owns_spreads_over_units_in_source_order() {
    let count = 200;
    let text = data_model(count);
    let files = files_of(&text, 256);
    assert_eq!(files, files_of(&text, 256), "deterministic");
    let units = files
        .iter()
        .filter(|(name, _)| name != HEADER_NAME)
        .collect::<Vec<_>>();
    assert!(
        units.len() >= 3,
        "{:?}",
        units.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
    // Units come as model.c, model_1.c, ... and link in that order.
    for (unit, (name, _)) in units.iter().enumerate() {
        let expected = if unit == 0 {
            "model.c".to_owned()
        } else {
            format!("model_{unit}.c")
        };
        assert_eq!(name, &expected);
    }
    let defined = units
        .iter()
        .map(|(_, source)| object_definitions(source))
        .collect::<Vec<_>>();
    assert!(
        defined.iter().filter(|names| !names.is_empty()).count() >= 3,
        "data spread over the units: {defined:?}"
    );
    let mut in_order = (0..count)
        .map(|k| format!("cell_{k}"))
        .chain((0..count).map(|k| format!("shadow_{k}")))
        .chain(["cells".to_owned(), "shadows".to_owned()])
        .collect::<Vec<_>>();
    in_order.insert(0, "forward_desc".to_owned());
    let linked = defined.concat();
    let data = linked
        .iter()
        .filter(|name| **name != "forward_desc")
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(data, in_order[1..], "every object once, in source order");
    // The forward-declared descriptor keeps both declarations in model.c,
    // hidden external since the functions naming it live elsewhere.
    let model_c = &units[0].1;
    assert!(
        model_c.contains("LLG_ORDERED LLG_INTERNAL const desc_t forward_desc;\n")
            && model_c.contains("LLG_ORDERED LLG_INTERNAL const desc_t forward_desc = { 7 };"),
        "{model_c}"
    );
    // A table in a later unit declares the objects it names from earlier
    // units; a static named across units becomes hidden external.
    let (table_unit, table_source) = units
        .iter()
        .find(|(_, source)| object_definitions(source).contains(&"shadows"))
        .expect("the shadow table is defined");
    assert_ne!(table_unit, "model.c");
    assert!(
        table_source.contains("\nextern LLG_INTERNAL shadow_t shadow_0;\n"),
        "{table_source}"
    );
    let shadow_0 = units
        .iter()
        .find(|(_, source)| object_definitions(source).contains(&"shadow_0"))
        .map(|(_, source)| source.as_str())
        .unwrap();
    assert!(shadow_0.contains("LLG_ORDERED LLG_INTERNAL shadow_t shadow_0 = { &cell_0 };"));
    assert!(!file(&files, HEADER_NAME).contains("cell_0"));
}
