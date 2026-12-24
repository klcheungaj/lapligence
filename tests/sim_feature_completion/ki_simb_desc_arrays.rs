//! Reduced cases of simb-desc-arrays: fixed arrays of strings, handles,
//! events, records, queues, dynamic and associative arrays store their
//! elements on use above the runtime's dense limit (`LLG_VALUE_DENSE_CELLS`,
//! `rt/container/value_cells.c`). The fixture readme says what each source
//! exercises and quotes the clauses; `small_kinds.out`, `large_kinds.out` and
//! `vpi_cells.out` are the output of an industry-standard simulator, the
//! others follow from the clauses.
use super::sim_cli;
use super::sim_harness;

const SUITE: &str = "feature_completion/ki_simb_desc_arrays";

fn finish(fixture: &str, at: &str, time: u32) -> String {
    format!("INFO: {fixture}.sv:{at}: [SIM-001] (tb @ {time} ns) $finish called\n")
}

/// The runtime built with every fixed array of values stored on use, after
/// any flags the run already sets.
fn lazy_flags() -> String {
    let inherited = std::env::var("LLG_CFLAGS").unwrap_or_default();
    format!("{inherited} -DLLG_VALUE_DENSE_CELLS=0")
        .trim()
        .to_owned()
}

/// Small arrays of every element kind through every consumer of a cell or of
/// a whole array, with dense elements and with every element stored on use.
#[test]
fn small_arrays_of_every_kind_dense_and_stored_on_use() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays/small_kinds.out");
    let stderr = finish("small_kinds", "130:9", 2);
    sim_cli::run_case(SUITE, "small_kinds", expected, &stderr, &[]);
    let flags = lazy_flags();
    sim_cli::run_case_with_env(
        SUITE,
        "small_kinds",
        expected,
        &stderr,
        &[],
        &[("LLG_CFLAGS", flags.as_str())],
    );
}

/// Row copies and row patterns through an invalid row index of a
/// multidimensional array select no element (SV 7.4.6) when the elements are
/// stored on use: `sim_007/native_multidim_invalid.sv`, whose rows of three
/// took a negative start as a partial row before.
#[test]
fn invalid_rows_select_no_element_when_stored_on_use() {
    let flags = lazy_flags();
    sim_cli::run_case_with_env(
        "feature_completion/sim_007",
        "native_multidim_invalid",
        include_str!("../fixtures/sim/feature_completion/sim_007/native_multidim_invalid.out"),
        "",
        &[],
        &[("LLG_CFLAGS", flags.as_str())],
    );
}

/// Arrays of 5000 elements, stored on use in the default runtime, as module
/// variables, class properties and automatic variables, with every consumer
/// that visits each element (`foreach`, ordering and locator methods).
#[test]
fn arrays_above_the_dense_limit_keep_every_consumer() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays/large_kinds.out");
    let stderr = finish("large_kinds", "135:9", 3);
    sim_cli::run_case(SUITE, "large_kinds", expected, &stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "large_kinds", expected, &stderr, &[], &["--vpi"]);
}

/// An ambiguous condition merges two whole arrays element by element, dense
/// and stored on use.
#[test]
fn ambiguous_conditions_merge_arrays_stored_on_use() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays/merge_kinds.out");
    let stderr = finish("merge_kinds", "28:9", 0);
    sim_cli::run_case(SUITE, "merge_kinds", expected, &stderr, &[]);
    let flags = lazy_flags();
    sim_cli::run_case_with_env(
        SUITE,
        "merge_kinds",
        expected,
        &stderr,
        &[],
        &[("LLG_CFLAGS", flags.as_str())],
    );
}

/// Arrays of 2^32 elements (2^28 handles, 2^31 - 1 for a class property and
/// an automatic array) with a few cells written: the model stores only those
/// cells, where storage allocated whole would need 160 GiB.
#[test]
fn arrays_of_two_to_the_32_elements_store_only_written_cells() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays/huge_kinds.out");
    let stderr = finish("huge_kinds", "77:9", 2);
    sim_cli::run_case(SUITE, "huge_kinds", expected, &stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "huge_kinds", expected, &stderr, &[], &["--vpi"]);
}

/// A VPI application reads the size, reads and writes elements by index and
/// iterates every element of an array stored on use and of a dense one.
#[test]
fn vpi_reads_writes_and_iterates_elements_stored_on_use() {
    let directory = sim_harness::TempDir::new("simb-desc-arrays-vpi").expect("temporary directory");
    let vpi = super::sim_041::static_archive(SUITE, &directory, "vpi_cells", &[]);
    sim_cli::run_case_with_args(
        SUITE,
        "vpi_cells",
        include_str!("../fixtures/sim/feature_completion/ki_simb_desc_arrays/vpi_cells.out"),
        &finish("vpi_cells", "14:9", 0),
        &[],
        &[
            "--define-system-task",
            "task $walk()",
            "--dpi-lib",
            vpi.as_str(),
        ],
    );
}

/// An ordering method on an array stored on use takes the array method
/// limit of fixed arrays.
#[test]
fn arrays_stored_on_use_keep_the_array_method_limit() {
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_lazy_method",
        "CODEGEN-005",
        Some("8:9"),
        "takes 33554432 elements of a fixed array, above the limit of 16777216 elements of an \
         array manipulation method other than a reduction (LLG_MAX_ARRAY_METHOD_CELLS)",
    );
}
