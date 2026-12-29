//! simb-fanout: member readers marked from rank rings and fanouts that carry
//! their first reader give readers, waiters and value-change callbacks what
//! they saw before. Every `.out` is the output of an industry-standard
//! simulator on the same source; the fixture readme says what each source
//! exercises.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_fanout";

/// A value-change callback registered between two writes of a turn on a
/// signal that continuous assignments read whole and in part.
#[test]
fn value_change_callback_beside_static_readers() {
    let directory =
        super::sim_harness::TempDir::new("simb-fanout-vpi").expect("temporary directory");
    let vpi = super::sim_041::static_archive(SUITE, &directory, "reader_vpi", &[]);
    sim_cli::run_case_with_args(
        SUITE,
        "reader_vpi",
        include_str!("../fixtures/sim/feature_completion/ki_simb_fanout/reader_vpi.out"),
        "INFO: reader_vpi.sv:23:5: [SIM-001] (tb @ 7 ns) $finish called\n",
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
