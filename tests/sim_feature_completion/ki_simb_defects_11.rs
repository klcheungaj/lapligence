//! Reduced cases of simb-defects-11: arrays nested in cells of member arrays
//! that a record holds in one item, and the last `%p` forms. The fixture
//! readme says what each exercises and quotes the clauses; every `.out` is
//! the output of an industry-standard simulator unless the readme says it
//! follows the clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_11";

/// A queue member below a cell of a 20-cell member array of a class record
/// property, used in place in statements, conditions, loop headers, calls
/// and reports.
#[test]
fn class_property_slot_members_are_used_in_place() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_11/slot_member_uses.out");
    sim_cli::run_case_backend_parity(SUITE, "slot_member_uses", expected, &[], &[]);
}

/// Queue, dynamic and associative members below cells of member arrays of
/// subroutine records and record formals, of 20 and of 100,000 cells.
#[test]
fn record_slot_members_of_every_kind_are_used_in_place() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_11/slot_member_records.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "slot_member_records", expected, &[], &[]);
}

/// A change through the alias wakes waits on the record, reaches `ref`
/// formals bound to the cell or the record, and an invalid cell index drops
/// the write.
#[test]
fn slot_member_changes_reach_every_observer() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_11/slot_member_observers.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "slot_member_observers", expected, &[], &[]);
}

/// The forms no statement alias serves reject at the member.
#[test]
fn slot_members_outside_a_statement_alias_reject_located() {
    let message = |use_of: &str| {
        format!(
            "a queue or dynamic-array member below an element of a record member array of 16 or more cells in `tb` {use_of} is not supported (SIM-008)"
        )
    };
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_slot_member_timed_target",
        "CODEGEN-001",
        Some("15:5"),
        &message("as the target of a timing-controlled assignment"),
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_slot_member_returned",
        "CODEGEN-001",
        Some("8:12"),
        &message("as a returned value"),
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_slot_member_task_ref",
        "CODEGEN-001",
        Some("19:10"),
        &message("as the `ref` actual of a task"),
    );
}

/// `%p` of a conditional operator of queue, dynamic or associative type
/// prints the selected arm, or both merged for an ambiguous condition.
#[test]
fn conditional_container_values_print_as_patterns() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_11/pattern_conditional_containers.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "pattern_conditional_containers", expected, &[], &[]);
}

/// `$strobe` and `$monitor` read a conditional container argument when they
/// print.
#[test]
fn deferred_reports_read_conditional_container_values_when_printing() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_11/pattern_conditional_deferred.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "pattern_conditional_deferred", expected, &[], &[]);
}

/// Fixed arrays of integral records space each innermost row in a bit-like
/// printed value, and elsewhere only as an element of a queue, dynamic or
/// associative array.
#[test]
fn integral_record_arrays_space_by_printed_value() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_11/pattern_record_arrays.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "pattern_record_arrays", expected, &[], &[]);
}

/// Each non-empty inner row of a fixed array of containers ends with a
/// space; the printed array's outermost brace has none.
#[test]
fn container_array_rows_are_spaced() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_11/pattern_container_rows.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "pattern_container_rows", expected, &[], &[]);
}
