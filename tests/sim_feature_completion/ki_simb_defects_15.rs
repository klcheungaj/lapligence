//! Reduced cases of simb-defects-15: record forms left open by
//! simb-defects-14. The fixture readme says what each exercises and quotes
//! the clauses; every `.out` is the output of an industry-standard simulator
//! unless the readme says it follows the clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_15";

/// Elements and whole member arrays of 16 or more cells, held in one slot of
/// subroutine records and class record properties, with queue, dynamic and
/// associative members: `%p` of an element, element equality, and whole
/// member arrays compared with each other, with a module record's member
/// array and with fixed-array variables, in static and automatic tasks.
#[test]
fn task_record_member_arrays() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_15/task_record_member_arrays.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "task_record_member_arrays", expected, &[], &[]);
}

/// Whole member arrays of records with integral members held in one slot,
/// compared in conditions, assignments and displays with each other, with a
/// module record's member array and with a fixed-array variable.
#[test]
fn task_record_slot_comparisons() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_15/task_record_slot_comparisons.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "task_record_slot_comparisons", expected, &[], &[]);
}

/// A dynamic array or queue from a whole fixed array of records of integral
/// members or of reals: module, class and task destinations, a bounded
/// queue, a declaration initializer, a formal, nested containers, a
/// thousand cells and a copy back.
#[test]
fn record_array_to_container() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_15/record_array_to_container.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "record_array_to_container", expected, &[], &[]);
}

/// A nonblocking write of a whole fixed array of records or reals to a
/// dynamic array or queue (decision S07-D5).
#[test]
fn record_array_to_container_nba() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_15/record_array_to_container_nba.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "record_array_to_container_nba", expected, &[], &[]);
}
