//! The time step visits only regions with work (`src/sim/rt/scheduler/scheduler.c`):
//! work queued in each region by its own printer, a Reactive write that
//! returns the step to Active, and a tran pair and a two-driver net settling
//! at time 0. Expected output and clauses:
//! `tests/fixtures/sim/time_step/readme.md`.
use crate::sim_cli;

const SUITE: &str = "time_step";

#[test]
fn every_region_runs_in_order_with_sixteen_registers() {
    sim_cli::run_case(
        SUITE,
        "every_region",
        include_str!("fixtures/sim/time_step/every_region.out"),
        "INFO: every_region.sv:64:9: [SIM-001] (tb @ 20001 ns) $finish called\n",
        &[],
    );
}

/// Delayed nonblocking updates that mature beside an edge's own updates of
/// the same variable (the matured one commits first) or alone between edges,
/// pending inertial updates of a delayed net (one pulse shorter than the
/// delay), switch work of a tran pair driven at some steps only, and a
/// clocking block: work that comes and goes between time steps.
#[test]
fn rare_work_comes_and_goes_between_steps() {
    sim_cli::run_case(
        SUITE,
        "rare_work",
        include_str!("fixtures/sim/time_step/rare_work.out"),
        "INFO: rare_work.sv:69:9: [SIM-001] (tb @ 62 ns) $finish called\n",
        &[],
    );
}
