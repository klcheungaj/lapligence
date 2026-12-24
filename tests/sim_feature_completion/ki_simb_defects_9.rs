//! Reduced cases of simb-defects-9: nested container elements and the
//! remaining container forms. The fixture readme says what each exercises
//! and quotes the clauses; every `.out` is the output of an
//! industry-standard simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_9";

/// Container results and `ref` actuals of typedef'd types bound to
/// separately declared containers of equivalent types (SV 6.22.2).
#[test]
fn equivalent_container_types_take_results_and_refs() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_9/equivalent_container_results.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "equivalent_container_results", expected, &[], &[]);
}

/// A `ref` actual whose nested queue bound differs from the formal's still
/// rejects, located.
#[test]
fn ref_actual_of_another_nested_queue_bound_rejects() {
    sim_cli::reject_case(
        SUITE,
        "neg_ref_nested_queue_bound",
        "ref actual of container formal `a` in `tb` must be a container variable of the same type",
    );
}

/// `%p` of queue slices, top level and nested, and of call results, in
/// display and string-formatting tasks; a nested element printed into a
/// string.
#[test]
fn container_values_print_as_patterns() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_9/container_value_patterns.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "container_value_patterns", expected, &[], &[]);
}
