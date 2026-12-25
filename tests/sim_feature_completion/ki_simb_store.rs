//! simb-store: runtime store and publication fast paths keep what every
//! process observes and when. The fixture readme says what each source
//! exercises and how its `.out` was checked.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_store";

/// Shadowed nonblocking updates whose first update in a time step leaves
/// the target as it is take no place: a later change commits where it is
/// issued (T1-D18).
#[test]
fn nba_unchanged_first_update_takes_no_place() {
    sim_cli::run_case(
        SUITE,
        "nba_unchanged_first",
        include_str!("../fixtures/sim/feature_completion/ki_simb_store/nba_unchanged_first.out"),
        "INFO: nba_unchanged_first.sv:64:5: [SIM-001] (tb @ 80 ns) $finish called\n",
        &[],
    );
}
