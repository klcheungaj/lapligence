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
