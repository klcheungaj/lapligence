//! Reduced cases of simb-defects-12: defects noticed by simb-defects-11 in
//! records that hold a member array of 16 or more cells in one item. The
//! fixture readme says what each exercises and quotes the clauses; every
//! `.out` is the output of an industry-standard simulator unless the readme
//! says it follows the clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_12";

/// A whole-record nonblocking assignment to a static subroutine record
/// commits its 20-cell member array with the other members: same-step
/// blocking writes are undone and waits on a cell wake at the commit.
#[test]
fn static_record_nba_commits_member_array_items() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_12/static_record_nba_slots.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "static_record_nba_slots", expected, &[], &[]);
}

/// The same with queue and string members in the cells and with an
/// intra-assignment delay: the cells take the values captured at issue.
#[test]
fn static_record_nba_commits_member_array_containers() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_12/static_record_nba_slot_containers.out"
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "static_record_nba_slot_containers",
        expected,
        &[],
        &[],
    );
}

/// A module fixed array of integral records moves whole into and out of
/// queue, dynamic and associative arrays of such arrays, cell by cell from
/// the records' packed images.
#[test]
fn integral_record_arrays_move_into_and_out_of_containers() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_12/record_array_rows.out");
    sim_cli::run_case_backend_parity(SUITE, "record_array_rows", expected, &[], &[]);
}

/// The same arrays as items of an unpacked array concatenation, and a
/// two-dimensional one.
#[test]
fn integral_record_arrays_concatenate_into_queues() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_12/record_array_rows_concat.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "record_array_rows_concat", expected, &[], &[]);
}

/// Any other source of such an array as a whole value rejects at the source.
#[test]
fn integral_record_array_values_other_than_variables_reject_located() {
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_record_array_row_conditional",
        "CODEGEN-001",
        Some("11:18"),
        "an unpacked array of integral records from `c ? fa : fb` as a whole value in `tb` is not supported; assign it to an array variable first",
    );
}
