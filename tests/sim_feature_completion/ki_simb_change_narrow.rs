//! simb-change-narrow: the change record of a narrow storage kept by its
//! row gives waiters, members and value-change callbacks what a full record
//! does. Every `.out` is the output of an industry-standard simulator on the
//! same source; the fixture readme says what each source exercises.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_change_narrow";

/// Edge, change and member readers of narrow signals that change twice in a
/// time step, across turns and within one turn, or change back within a
/// turn; in both optimizer modes and with the VPI catalog.
#[test]
fn narrow_signals_changed_twice_in_a_step() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_change_narrow/narrow_edges.out");
    let stderr = "INFO: narrow_edges.sv:48:5: [SIM-001] (tb @ 36 ns) $finish called\n";
    sim_cli::run_case(SUITE, "narrow_edges", expected, stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "narrow_edges", expected, stderr, &[], &["--no-opt"]);
    sim_cli::run_case_with_args(SUITE, "narrow_edges", expected, stderr, &[], &["--vpi"]);
}

/// A value-change callback registered between two writes of a turn on a
/// narrow signal read by a member, and in later turns.
#[test]
fn value_change_callback_added_while_a_narrow_record_is_open() {
    let directory =
        super::sim_harness::TempDir::new("simb-change-narrow-vpi").expect("temporary directory");
    let vpi = super::sim_041::static_archive(SUITE, &directory, "narrow_vpi", &[]);
    sim_cli::run_case_with_args(
        SUITE,
        "narrow_vpi",
        include_str!("../fixtures/sim/feature_completion/ki_simb_change_narrow/narrow_vpi.out"),
        "INFO: narrow_vpi.sv:17:5: [SIM-001] (tb @ 5 ns) $finish called\n",
        &[],
        &[
            "--vpi",
            "--dpi-lib",
            &vpi,
            "--define-system-task",
            "task $watch_s()",
        ],
    );
}
