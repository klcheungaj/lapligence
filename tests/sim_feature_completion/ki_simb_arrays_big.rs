//! Reduced cases of simb-arrays-big: fixed arrays above 2^24 cells and the
//! named limits on what such arrays support (C28), and container dimensions
//! followed by fixed ones (C47). The fixture readme says what each exercises
//! and quotes the clauses; every `.out` but `index64.out` and
//! `automatic_huge.out` is the output of an industry-standard simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_arrays_big";

fn finish(fixture: &str, at: &str, time: u32) -> String {
    format!("INFO: {fixture}.sv:{at}: [SIM-001] (tb @ {time} ns) $finish called\n")
}

/// Arrays above 2^27 cells (hashed cells): reads, defaults, copies,
/// comparisons, `inside` and reductions over runs of unwritten cells, also
/// with the VPI catalog.
#[test]
fn hashed_arrays_keep_cells_and_fold_unwritten_runs() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_arrays_big/hashed_huge.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "hashed_huge",
            expected,
            &finish("hashed_huge", "29:9", 0),
            &[],
            args,
        );
    }
}

/// Cells at linear positions 2^32 and 2^33 - 1 of a 2^33-cell array.
#[test]
fn cell_positions_past_32_bits_stay_distinct() {
    sim_cli::run_case(
        SUITE,
        "index64",
        include_str!("../fixtures/sim/feature_completion/ki_simb_arrays_big/index64.out"),
        &finish("index64", "15:9", 0),
        &[],
    );
}

/// Automatic arrays of more than 2^31 - 1 elements run without a VPI
/// application; with the VPI catalog, whose frame rows number elements in 32
/// bits, they reject at the first one, and one of 2^31 - 1 elements runs.
#[test]
fn automatic_arrays_past_32_bits_and_the_vpi_frame_limit() {
    sim_cli::run_case(
        SUITE,
        "automatic_huge",
        include_str!("../fixtures/sim/feature_completion/ki_simb_arrays_big/automatic_huge.out"),
        &finish("automatic_huge", "23:9", 0),
        &[],
    );
    sim_cli::reject_case_with_args(
        SUITE,
        "automatic_huge",
        "automatic_huge.sv:9:46 automatic array `a` has more than 2147483647 elements, the limit \
         of an automatic fixed-size array a VPI application reaches (its vpiSize is a PLI_INT32)",
        &["--vpi"],
    );
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_arrays_big/automatic_vpi_size.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "automatic_vpi_size",
            expected,
            &finish("automatic_vpi_size", "12:9", 0),
            &[],
            args,
        );
    }
}

/// Patterns into rows of descriptor arrays, blocking and nonblocking, and
/// folds of a row with and without the index and through a missing row.
#[test]
fn row_patterns_and_row_folds_of_huge_arrays() {
    sim_cli::run_case(
        SUITE,
        "huge_rows",
        include_str!("../fixtures/sim/feature_completion/ki_simb_arrays_big/huge_rows.out"),
        &finish("huge_rows", "31:9", 2),
        &[],
    );
}

/// A dumped scope leaves out an array above the waveform bound with a
/// warning and dumps the other variables.
#[test]
fn dumped_scope_leaves_out_huge_arrays() {
    let warning = "huge_dump_scope.sv:5:15 array `tb.big` has 16777217 cells, more than the \
                   16777216 cells waveforms dump of one array (LLG_MAX_WAVE_ARRAY_CELLS): it is \
                   left out of waveform dumps";
    sim_cli::run_case_with_args(
        SUITE,
        "huge_dump_scope",
        include_str!("../fixtures/sim/feature_completion/ki_simb_arrays_big/huge_dump_scope.out"),
        &finish("huge_dump_scope", "15:9", 2),
        &[warning],
        &["--wave-tasks"],
    );
    for &optimized in crate::sim_harness::optimizer_modes() {
        let (directory, output) = sim_cli::run_case_keeping_dir(
            SUITE,
            "huge_dump_scope",
            optimized,
            &["--wave-tasks"],
            &[],
        );
        assert!(output.status.success(), "huge_dump_scope: {output:?}");
        let dump = std::fs::read_to_string(directory.path().join("huge_dump_scope.vcd"))
            .unwrap_or_else(|error| panic!("huge_dump_scope: {error}"));
        assert!(dump.contains(" few$5B2$5D $end"), "huge_dump_scope: {dump}");
        assert!(dump.contains(" count $end"), "huge_dump_scope: {dump}");
        assert!(!dump.contains(" big"), "huge_dump_scope: {dump}");
    }
}

const METHOD_LIMIT: &str = "takes 16777217 elements of a fixed array, above the limit of \
                            16777216 elements of an array manipulation method other than a \
                            reduction (LLG_MAX_ARRAY_METHOD_CELLS)";

/// Each named limit stops generation with its error, in the limit family.
#[test]
fn named_limits_reject_with_their_errors() {
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_eager_real",
        "CODEGEN-005",
        Some("5:10"),
        "fixed-array storage has 16777217 cells, above the limit of 16777216 cells of an array \
         allocated whole when the model starts (LLG_MAX_EAGER_ARRAY_CELLS)",
    );
    sim_cli::reject_case_with_args(
        SUITE,
        "vpi_event_array_limit",
        "vpi_event_array_limit.sv:7:11: [CODEGEN-005] named event array `e` in `tb` has 16777217 \
         elements, above the limit of 16777216 (LLG_MAX_EVENT_ARRAY_ELEMENTS) of a model that \
         keeps the VPI catalog: the catalog lists each element of a fixed event array",
        &["--vpi"],
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_array_method",
        "CODEGEN-005",
        Some("6:13"),
        METHOD_LIMIT,
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_array_locator",
        "CODEGEN-005",
        Some("7:17"),
        METHOD_LIMIT,
    );
    sim_cli::reject_case_with_args(
        SUITE,
        "neg_dumpvars_huge",
        "[CODEGEN-005] `$dumpvars` argument `tb.big` in `tb` names an array of 16777217 cells, \
         above the limit of 16777216 cells of an array in a waveform dump \
         (LLG_MAX_WAVE_ARRAY_CELLS)",
        &["--wave-tasks"],
    );
}

/// A `default:` key for queue and dynamic-array elements of associative
/// arrays: reads of missing keys and a method on a missing entry, also with
/// the VPI catalog.
#[test]
fn nested_container_defaults_read_and_seed_missing_entries() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_arrays_big/nested_assoc_default.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "nested_assoc_default",
            expected,
            &finish("nested_assoc_default", "28:9", 0),
            &[],
            args,
        );
    }
}

/// Cells and bits of fixed-array elements of queues and dynamic arrays, and
/// elements and bits of queues in fixed-array elements of an associative
/// array, read and written.
#[test]
fn selects_past_fixed_dimensions_of_container_elements() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_arrays_big/container_fixed_selects.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "container_fixed_selects",
            expected,
            &finish("container_fixed_selects", "37:9", 0),
            &[],
            args,
        );
    }
}
