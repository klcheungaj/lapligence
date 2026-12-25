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
