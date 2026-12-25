//! Reduced cases of simb-defects-14: the record forms left open by
//! simb-defects-13. The fixture readme says what each exercises and quotes
//! the clauses; every `.out` is the output of an industry-standard simulator
//! unless the readme says it follows the clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_14";

/// Nonblocking writes below a member-array cell of a record element whose
/// type has queue members: a whole queue, integral, string and real members,
/// a 20-cell and a two-dimensional member array, a delayed write and an
/// element replaced before the NBA region.
#[test]
fn member_cell_nonblocking_writes() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_14/member_cell_nbas.out");
    sim_cli::run_case_backend_parity(SUITE, "member_cell_nbas", expected, &[], &[]);
}

/// A whole queue member below a cell of a member array the element holds in
/// one item keeps its located rejection.
#[test]
fn slot_cell_queue_nonblocking_write_rejects() {
    sim_cli::reject_case(
        SUITE,
        "neg_slot_cell_queue_nba",
        "neg_slot_cell_queue_nba.sv:10:5: [CODEGEN-001] nonblocking assignment to a queue or dynamic-array member of a container record element in `tb` is not supported",
    );
}
