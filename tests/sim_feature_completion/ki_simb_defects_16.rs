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

