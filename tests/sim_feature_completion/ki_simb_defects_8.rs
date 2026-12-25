//! Reduced cases of simb-defects-8: container forms at nesting boundaries.
//! The fixture readme says what each exercises and quotes the clauses;
//! every `.out` is the output of an industry-standard simulator, for a
//! fixture it rejects that of the equivalent form the readme names.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_8";

/// `==` and its siblings between a whole fixed-array element of container
/// storage and a fixed-array variable, either order, for every kind of cell.
#[test]
fn whole_elements_compare_with_array_variables() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_8/whole_element_equality.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "whole_element_equality", expected, &[], &[]);
}

/// Slices of queues nested in container elements (`qq[0][1:2]`) as the
/// source of queue, dynamic-array and nested whole-element assignments.
#[test]
fn nested_queue_slices_assign() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_8/nested_queue_slices.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "nested_queue_slices", expected, &[], &[]);
}

/// Selects inside the containers of a record variable's fixed member arrays
/// (`r.m[0][k]`, `r.q[1][0]`): reads, writes and `$`.
#[test]
fn record_member_cells_take_selects() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_8/record_member_cells.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "record_member_cells", expected, &[], &[]);
}

/// An ambiguous `?:` of records merges their queue, dynamic and associative
/// members element by element (decision R05-D1).
#[test]
fn record_container_members_merge_by_element() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_8/record_container_merge.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "record_container_merge", expected, &[], &[]);
}

/// Selects four levels deep through a fixed level of an element holding
/// containers of containers, and through a fixed level below a nested
/// associative level.
#[test]
fn four_level_selects_bind_every_level() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_8/four_level_selects.out");
    sim_cli::run_case_backend_parity(SUITE, "four_level_selects", expected, &[], &[]);
}

/// `foreach` below a called selection evaluates it again at each key step
/// and bound test of every level (decision S12-D1).
#[test]
fn foreach_levels_reevaluate_called_selections() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_8/foreach_called_levels.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "foreach_called_levels", expected, &[], &[]);
}

/// Containers nested three levels deep copy and compare between variables
/// whose inner element types are declared apart.
#[test]
fn nested_containers_copy_between_declarations() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_8/nested_container_copies.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "nested_container_copies", expected, &[], &[]);
}

/// `%p` spaces nested fixed arrays of containers and records as the
/// trusted commercial simulator does (decision S24-D2).
#[test]
fn nested_fixed_arrays_print_spaced() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_8/pattern_spacing.out");
    sim_cli::run_case_backend_parity(SUITE, "pattern_spacing", expected, &[], &[]);
}
