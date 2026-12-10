//! simb-cells: a reader of an array cell at a constant index waits on the
//! cell, and only arrays read as a whole keep a contents marker; every
//! reader still sees every change of a cell. Every `.out` is the output of
//! an industry-standard simulator on the same source; the fixture readme
//! says what each source exercises.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_cells";

/// Constant-index readers (continuous assignment, `always_comb`, event
/// controls, `wait`, assertions, a sampled value function, `$monitor`) and
/// run-time-index readers of arrays written by nonblocking, element-shadowed,
/// blocking, `ref` and forced stores, with and without the VPI catalog.
#[test]
fn cell_readers_see_every_write() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_cells/cell_readers.out");
    let stderr = "INFO: cell_readers.sv:93:9: [SIM-001] (tb @ 112 ns) $finish called\n";
    sim_cli::run_case(SUITE, "cell_readers", expected, stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "cell_readers", expected, stderr, &[], &["--vpi"]);
}

/// A VPI value-change callback on a cell and `vpiNoDelay` puts into cells
/// read at a constant and at a run-time index.
#[test]
fn vpi_callbacks_and_puts_on_cells() {
    let directory =
        super::sim_harness::TempDir::new("simb-cells-vpi").expect("temporary directory");
    let vpi = super::sim_041::static_archive(SUITE, &directory, "cell_vpi", &[]);
    sim_cli::run_case_with_args(
        SUITE,
        "cell_vpi",
        include_str!("../fixtures/sim/feature_completion/ki_simb_cells/cell_vpi.out"),
        "INFO: cell_vpi.sv:25:9: [SIM-001] (tb @ 58 ns) $finish called\n",
        &[],
        &["--vpi", "--dpi-lib", &vpi],
    );
}

/// A run-time-index reader wakes when the cell it selects changes in a turn
/// in which a cell written earlier ends at its old value: the late cells'
/// records fire the contents marker before the marker's record settles.
#[test]
fn contents_reader_sees_a_cell_written_after_an_unchanged_cell() {
    sim_cli::run_case(
        SUITE,
        "late_marker",
        include_str!("../fixtures/sim/feature_completion/ki_simb_cells/late_marker.out"),
        "INFO: late_marker.sv:21:5: [SIM-001] (tb @ 3 ns) $finish called\n",
        &[],
    );
}
