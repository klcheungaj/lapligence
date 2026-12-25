//! Reduced cases of simb-defects-15: record forms left open by
//! simb-defects-14. The fixture readme says what each exercises and quotes
//! the clauses; every `.out` is the output of an industry-standard simulator
//! unless the readme says it follows the clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_15";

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
