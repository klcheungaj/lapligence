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
