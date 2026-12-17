//! simb-commit: the nonblocking commit of a shadowed register that nothing
//! observes outside its wait-source row is a plain store (`nba_shadow_plain`
//! in `src/sim/rt/scheduler/nonblocking.c`, the plain-store rule of
//! `combinational.c`): the compare, the copy and the consumers of every
//! write, without a change record, row lookup or publication. Every consumer
//! still sees every change. The commit of a register only combinational
//! members read marks them, as a member's plain store does, while no record
//! of the batch whose check marks members is open (`comb_commit_store` and
//! `commit_nbas`). The `.out` files are the output of an industry-standard
//! simulator on the same sources; the fixture readme says what they exercise.
use super::{sim_cli, sim_harness, vcd};

const SUITE: &str = "feature_completion/ki_simb_commit";
const FINISH: &str = "INFO: consumers.sv:86:5: [SIM-001] (tb @ 213 ns) $finish called\n";
const READERS_FINISH: &str = "INFO: readers.sv:73:5: [SIM-001] (tb @ 163 ns) $finish called\n";

/// Waiters arming and leaving, a level wait, an edge of a bit, a cell
/// waiter, a cover clocked by a register, a whole-array reader, a
/// continuous assignment, a late `$monitor`, an event-controlled update and
/// a `force`, with and without the VPI catalog (which keeps every record).
#[test]
fn every_consumer_sees_the_commits_of_shadowed_registers() {
    let expected = include_str!("../fixtures/sim/feature_completion/ki_simb_commit/consumers.out");
    sim_cli::run_case(SUITE, "consumers", expected, FINISH, &[]);
    sim_cli::run_case_with_args(SUITE, "consumers", expected, FINISH, &[], &["--vpi"]);
}

/// Combinational readers of shadowed registers, marked at the commit while
/// the registers have no other subscriber and by the check while a waiter, a
/// `$monitor`, an event-controlled update or a force is there, with and
/// without the VPI catalog.
#[test]
fn combinational_readers_see_the_commits_of_shadowed_registers() {
    let expected = include_str!("../fixtures/sim/feature_completion/ki_simb_commit/readers.out");
    sim_cli::run_case(SUITE, "readers", expected, READERS_FINISH, &[]);
    sim_cli::run_case_with_args(SUITE, "readers", expected, READERS_FINISH, &[], &["--vpi"]);
}

/// The default dump records each committed value of `div`, a register only
/// the final `$display` reads, at the edge that commits it: (k + 1) mod 16
/// at 5 + 10k ns.
#[test]
fn waveforms_record_the_plain_commits() {
    let mut expected = vec![(0, "0000".to_owned())];
    expected.extend((0..21u64).map(|k| (5 + 10 * k, format!("{:04b}", (k + 1) % 16))));
    for &optimized in sim_harness::optimizer_modes() {
        let label = format!("consumers, optimized={optimized}");
        let (directory, output) =
            sim_cli::run_case_keeping_dir(SUITE, "consumers", optimized, &["--wave", "w.vcd"], &[]);
        assert!(output.status.success(), "{label}: {output:?}");
        let text = std::fs::read_to_string(directory.path().join("w.vcd"))
            .unwrap_or_else(|error| panic!("{label}: w.vcd: {error}"));
        let dump = vcd::parse(&text).unwrap_or_else(|error| panic!("{label}: {error}"));
        assert_eq!(dump.step_values("tb.div"), expected, "{label}");
    }
}
