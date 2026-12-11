//! simb-netarrays: a plain group that is exactly one cell of an array of nets
//! keeps its value in that cell, so its driver stores into the cell and its
//! port readers read it like a variable. Every reader still sees every change
//! of every cell. Every `.out` is the output of an industry-standard simulator
//! on the same source; the fixture readme says what each source exercises.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_netarrays";

/// A chain of instances connected through an array of nets, read at
/// constant and run-time indices and through hierarchical names of the
/// formals.
#[test]
fn a_chain_through_an_array_of_nets() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_netarrays/cell_chain.out");
    let stderr = "INFO: cell_chain.sv:38:5: [SIM-001] (tb @ 47 ns) $finish called\n";
    sim_cli::run_case(SUITE, "cell_chain", expected, stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "cell_chain", expected, stderr, &[], &["--vpi"]);
}

/// Cells stored in the array next to cells that keep their group: part
/// drivers, net and variable output ports, a signed input port, a force,
/// a strength reader and an undriven cell.
#[test]
fn stored_cells_next_to_cells_with_groups() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_netarrays/cell_kinds.out");
    let stderr = "INFO: cell_kinds.sv:46:5: [SIM-001] (tb @ 4 ns) $finish called\n";
    sim_cli::run_case(SUITE, "cell_kinds", expected, stderr, &[]);
}
