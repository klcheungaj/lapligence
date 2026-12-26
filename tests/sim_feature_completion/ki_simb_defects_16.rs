//! Reduced cases of simb-defects-16: task-record and reverse-copy forms left
//! open by simb-defects-15. The fixture readme says what each exercises and
//! quotes the clauses; every `.out` is the output of an industry-standard
//! simulator unless the readme says it follows the clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_16";

/// Bit, part and indexed part-select writes into packed members of cells of
/// member arrays held in one slot of subroutine records and class record
/// properties, with constant and run-time selects, also out of range.
#[test]
fn slot_member_bit_writes() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_16/slot_member_bit_writes.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "slot_member_bit_writes", expected, &[], &[]);
}

/// Cells of member arrays of subroutine records and class record properties
/// selected by a run-time index: `%p` of a whole cell, member reads and
/// writes, whole-cell copies to and from native and packed records, and
/// comparisons; a module record's 4-cell member array as the boundary.
#[test]
fn task_record_runtime_index() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_16/task_record_runtime_index.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "task_record_runtime_index", expected, &[], &[]);
}

/// Record elements of nested dynamic arrays, queues and associative arrays
/// passed whole as input arguments of functions and tasks.
#[test]
fn nested_element_arguments() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_16/nested_element_arguments.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "nested_element_arguments", expected, &[], &[]);
}

/// Whole member arrays of strings, handles, ints, reals and four-state
/// vectors in subroutine records and class record properties compared with
/// each other, with a module record's member array and with fixed-array
/// variables of a module, a task and a class.
#[test]
fn task_record_member_array_equality() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_16/task_record_member_array_equality.out"
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "task_record_member_array_equality",
        expected,
        &[],
        &[],
    );
}

/// `%p` of whole subroutine records and class record properties whose
/// member arrays held in one slot have queue or dynamic-array members, and
/// of such member arrays alone.
#[test]
fn task_record_pattern_queues() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_16/task_record_pattern_queues.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "task_record_pattern_queues", expected, &[], &[]);
}

/// Dynamic arrays and queues from fixed arrays of records and reals that
/// are no whole module array: subroutine arrays, constant slices, rows, a
/// module record's member array, `new[]` initializers and concatenations.
#[test]
fn record_array_sources_to_container() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_16/record_array_sources_to_container.out"
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "record_array_sources_to_container",
        expected,
        &[],
        &[],
    );
}
