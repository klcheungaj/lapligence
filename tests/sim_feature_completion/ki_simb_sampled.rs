//! simb-sampled: the Preponed snapshot of exactly the storage sampled contexts
//! read, qualified cases picked by value, and value queues that pop their
//! front in place. Every `.out` is the output of an industry-standard
//! simulator on the same source; the fixture readme says what each source
//! exercises.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_sampled";

/// Assertion operands, sequences, history functions, a real, function bodies
/// reading signals no assertion names and procedural sampled value functions
/// read the Preponed values of exactly the signals the model registers.
#[test]
fn assertions_and_procedural_code_read_registered_snapshots() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_sampled/sampled_reads.out");
    let stderr = "INFO: sampled_reads.sv:78:5: [SIM-001] (tb @ 245 ns) $finish called\n";
    sim_cli::run_case(SUITE, "sampled_reads", expected, stderr, &[]);
    sim_cli::run_case_with_args(SUITE, "sampled_reads", expected, stderr, &[], &["--vpi"]);
}

/// Default clocking, global clocking past and future functions and a
/// procedural history function on the default clock.
#[test]
fn default_and_global_clocking_read_registered_snapshots() {
    sim_cli::run_case(
        SUITE,
        "sampled_clocking",
        include_str!("../fixtures/sim/feature_completion/ki_simb_sampled/sampled_clocking.out"),
        "INFO: sampled_clocking.sv:43:5: [SIM-001] (tb @ 203 ns) $finish called\n",
        &[],
    );
}

/// Array cells under sampled value functions, at a run-time index and in the
/// bodies of functions that reduce, search or loop over a whole array (each
/// failed before: a reduction read its cells through the signal snapshot
/// lookup, and a loop in an inlined body jumped to a missing label).
#[test]
fn sampled_cell_reads_take_the_preponed_images() {
    sim_cli::run_case(
        SUITE,
        "sampled_cells",
        include_str!("../fixtures/sim/feature_completion/ki_simb_sampled/sampled_cells.out"),
        "INFO: sampled_cells.sv:52:5: [SIM-001] (tb @ 235 ns) $finish called\n",
        &[],
    );
}

/// `unique`, `unique0` and `priority` cases with known constant items pick
/// their item by value and report the same violations as the compares.
#[test]
fn qualified_cases_dispatch_and_report_violations() {
    let no_match = "qualified_cases.sv:11:5 unique violation: no matching item";
    sim_cli::run_case(
        SUITE,
        "qualified_cases",
        include_str!("../fixtures/sim/feature_completion/ki_simb_sampled/qualified_cases.out"),
        "INFO: qualified_cases.sv:48:5: [SIM-001] (tb @ 68 ns) $finish called\n\
         INFO: [SIM-000] 0 error(s), 10 warning(s), 1 info(s)\n",
        &[
            no_match,
            no_match,
            "qualified_cases.sv:11:5 unique violation: multiple matching items",
            "qualified_cases.sv:52:5 priority violation: no matching item",
            no_match,
            no_match,
            no_match,
            no_match,
            no_match,
            "qualified_cases.sv:21:5 unique0 violation: multiple matching items",
        ],
    );
}

/// Queues of strings, class handles and unpacked structs under FIFO use and
/// every other queue operation after front pops.
#[test]
fn value_queues_after_front_pops() {
    sim_cli::run_case(
        SUITE,
        "value_queues",
        include_str!("../fixtures/sim/feature_completion/ki_simb_sampled/value_queues.out"),
        "WARNING: [SIM-012] bounded queue push_back discarded new element\n\
         INFO: [SIM-022] simulation ended without $finish (no processes remain) at time 0\n\
         INFO: [SIM-000] 0 error(s), 1 warning(s), 1 info(s)\n",
        &[],
    );
}
