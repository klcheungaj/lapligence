//! Reduced cases of simb-defects-6, one group per item. The fixture readme
//! says what each exercises and quotes the clauses; every `.out` but
//! `null_pass_statement.out` (readme section 7) is the output of an
//! industry-standard simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_6";

/// `foreach` over an element of a nested container walks that element's
/// dimensions, through every mix of outer levels, with and without the VPI
/// catalog. A loop over the element of a missing key reads that key as a
/// read of a nonexistent entry does, with its warning (seven in all).
#[test]
fn foreach_walks_the_selected_nested_element() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_6/foreach_nested_elements.out"
    );
    let warning =
        "WARNING: [SIM-012] associative-array read of a nonexistent entry returns the default\n";
    let stderr = format!(
        "{}INFO: foreach_nested_elements.sv:110:5: [SIM-001] (tb @ 0 ns) $finish called\n\
         INFO: [SIM-000] 0 error(s), 7 warning(s), 1 info(s)\n",
        warning.repeat(7)
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "foreach_nested_elements",
            expected,
            &stderr,
            &[],
            args,
        );
    }
}

/// The element forms llg does not iterate stop with a located error.
#[test]
fn foreach_element_forms_without_support_reject() {
    sim_cli::reject_case_with_id(
        SUITE,
        "foreach_element_fixed_level",
        "CODEGEN-001",
        Some("8:5"),
        "`foreach` over an element of `af` in `tb` is not supported for this element",
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "foreach_element_call_index",
        "CODEGEN-009",
        Some("13:5"),
        "`foreach` over an element of `aq` in `tb` calls a subroutine in its index",
    );
}

/// An untyped assignment pattern as a `default` value stops at the value; a
/// typed one fills every element it covers.
#[test]
fn default_values_need_a_typed_pattern() {
    sim_cli::reject_case_with_id(
        SUITE,
        "untyped_default_pattern",
        "SLANG-PatternUntypedDefault",
        Some("8:20"),
        "the value of a default key is not an assignment-like context",
    );
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_6/typed_default_patterns.out"
    );
    sim_cli::run_case(
        SUITE,
        "typed_default_patterns",
        expected,
        "INFO: typed_default_patterns.sv:22:5: [SIM-001] (tb @ 0 ns) $finish called\n",
        &[],
    );
}

/// A whole-array pattern without `default:` keeps an associative array's
/// default, for packed, wide, real, string and nested elements, nested
/// elements, class properties and record members; `delete()` keeps it too.
#[test]
fn associative_patterns_keep_the_default() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_6/assoc_pattern_keeps_default.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "assoc_pattern_keeps_default",
            expected,
            "WARNING: [SIM-012] associative-array read of a nonexistent entry returns the default\n\
             INFO: assoc_pattern_keeps_default.sv:61:5: [SIM-001] (tb @ 0 ns) $finish called\n\
             INFO: [SIM-000] 0 error(s), 1 warning(s), 1 info(s)\n",
            &[],
            args,
        );
    }
}

/// A write through a missing key creates the entry from the array's default,
/// and a write through a queue level at its size appends the element it
/// passes through, for whole, member and nested writes.
#[test]
fn nested_writes_create_the_levels_they_pass() {
    let warning = "WARNING: [SIM-012] invalid queue write index\n";
    let stderr = |finish: &str, warnings: usize| {
        format!(
            "{}INFO: {finish}: [SIM-001] (tb @ 0 ns) $finish called\n\
             INFO: [SIM-000] 0 error(s), {warnings} warning(s), 1 info(s)\n",
            warning.repeat(warnings)
        )
    };
    let nested = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_6/nested_write_creates.out"
    );
    let queue = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_6/queue_write_creates.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "nested_write_creates",
            nested,
            &stderr("nested_write_creates.sv:62:5", 1),
            &[],
            args,
        );
        sim_cli::run_case_with_args(
            SUITE,
            "queue_write_creates",
            queue,
            &stderr("queue_write_creates.sv:41:5", 2),
            &[],
            args,
        );
    }
}

/// `$asserton` after a tick and before the Observed region of that time step
/// lets the tick begin an attempt, also after `$assertkill`, for compiled
/// batches (optimized), the generic evaluator (`--no-opt`) and sequence
/// engines; a later step or the Reactive region does not.
#[test]
fn asserton_after_a_tick_checks_that_tick() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_6/asserton_after_tick.out"
    );
    for args in [&[][..], &["--no-opt"][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "asserton_after_tick",
            expected,
            "INFO: asserton_after_tick.sv:41:9: [SIM-001] (tb @ 105 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// A null pass statement is no action: the assertions that have one are
/// evaluated by a compiled batch and register no pass action, and the
/// action controls act on the explicit pass action alone.
#[test]
fn null_pass_statement_is_no_action() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_6/null_pass_statement.out"
    );
    let finish = "INFO: null_pass_statement.sv:25:9: [SIM-001] (tb @ 75 ns) $finish called\n";
    sim_cli::run_case(SUITE, "null_pass_statement", expected, finish, &[]);
    let (directory, output) =
        sim_cli::run_case_keeping_dir(SUITE, "null_pass_statement", true, &[], &[]);
    assert!(output.status.success(), "{output:?}");
    let model = std::fs::read_to_string(directory.path().join("build/sim/tb/model.c"))
        .expect("generated model");
    assert_eq!(
        model.matches(".form = LLG_ASSERTION_FORM_BATCHED").count(),
        2
    );
    let cover = model
        .lines()
        .find(|line| {
            line.contains(".form = LLG_ASSERTION_FORM_PREDICATE")
                && line.contains(".kind = LLG_ASSERTION_COVER")
        })
        .expect("cover registration");
    assert!(!cover.contains("_desc = "), "{cover}");
}

/// `%p` of a whole descriptor array, or of a row or sub-array of one, too
/// wide for a packed value prints from its cells: signed and enum elements,
/// packed structures, a descending range, a runtime row index.
#[test]
fn pattern_of_a_wide_array_row_reads_its_cells() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_6/pattern_cells.out");
    for args in [&[][..], &["--no-opt"][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "pattern_cells",
            expected,
            "INFO: pattern_cells.sv:31:8: [SIM-001] (tb @ 1 ns) $finish called\n",
            &[],
            args,
        );
    }
}
