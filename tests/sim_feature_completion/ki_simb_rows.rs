//! simb-rows: a write of static storage finds the wait-source row of its
//! target without a lookup when nothing created or freed a row since its
//! last write, and filters answer most writes of unobserved storage; every
//! observer still sees every change. Every `.out` is the output of an
//! industry-standard simulator on the same source; the fixture readme says
//! what each source exercises.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_rows";

/// Nonblocking stores of scalars and array cells whose waiters arm and
/// leave between commits, and a waiter of another signal arming after them.
#[test]
fn shadow_commits_wake_current_waiters_only() {
    sim_cli::run_case(
        SUITE,
        "shadow_rows",
        include_str!("../fixtures/sim/feature_completion/ki_simb_rows/shadow_rows.out"),
        "INFO: shadow_rows.sv:46:5: [SIM-001] (tb @ 91 ns) $finish called\n",
        &[],
    );
}

/// Writes reach waiters, an assertion clock, a clocking block and its input
/// while 64 other signals gain and lose waiters, with and without the VPI
/// catalog.
#[test]
fn observers_see_every_write_among_row_churn() {
    let expected = include_str!("../fixtures/sim/feature_completion/ki_simb_rows/observers.out");
    let stderr = "INFO: observers.sv:48:15: [SIM-001] (tb @ 40 ns) $finish called\n";
    sim_cli::run_case(SUITE, "observers", expected, stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "observers", expected, stderr, &[], &["--vpi"]);
}
