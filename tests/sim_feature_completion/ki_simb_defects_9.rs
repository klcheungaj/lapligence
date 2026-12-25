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

/// `foreach` over a container selected inside a container that a fixed level
/// of an element holds, four levels deep.
#[test]
fn foreach_walks_four_level_selects() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_9/foreach_four_levels.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "foreach_four_levels", expected, &[], &[]);
}

/// Such a `foreach` whose selection calls a function rejects, located.
#[test]
fn foreach_four_levels_with_a_called_selection_rejects() {
    sim_cli::reject_case(
        SUITE,
        "neg_foreach_called_four_levels",
        "`foreach` over a container selected by a call inside a container level of an element in `tb` is not supported",
    );
}

/// Class properties of record types with queue, dynamic and associative
/// members, through handles, `this` and methods, copies and `%p`.
#[test]
fn class_record_properties_hold_container_members() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_9/class_record_containers.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "class_record_containers", expected, &[], &[]);
}

/// `$cast` into an element of an array nested in a container element is
/// located before a call of its source; `$swrite` reads a nested element
/// before it writes its destination.
#[test]
fn cast_destinations_in_nested_elements_precede_the_source() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_9/cast_nested_destination.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "cast_nested_destination", expected, &[], &[]);
}
