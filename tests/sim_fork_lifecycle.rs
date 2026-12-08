//! P19 fork lifecycle coverage. Each fixture is run in optimized and
//! unoptimized modes by the shared simulator CLI harness.

use crate::sim_cli;

#[test]
fn join_variants_start_and_complete_at_their_boundaries() {
    sim_cli::run_case(
        "fork_lifecycle",
        "join_lifecycle",
        "none parent before block=5 t=0\nnone child sees=5 t=0\nnone complete=2 t=2000\nterminate parent t=2000\nterminate child t=2000\nany first=1 t=4000\nany complete=2 t=5000\n",
        "",
        &[],
    );
}

#[test]
fn disable_fork_cancels_nested_pending_descendants() {
    sim_cli::run_case(
        "fork_lifecycle",
        "nested_disable",
        "nested disable value=0 t=2000\n",
        "",
        &[],
    );
}

#[test]
fn detached_captures_and_persistent_delayed_nba_survive_creator_exit() {
    sim_cli::run_case(
        "fork_lifecycle",
        "detached_storage",
        "capture=9 t=1000\ncapture parent=9 t=1000\nqueued target=5a t=3000\n",
        "",
        &[],
    );
}

#[test]
fn detached_branches_of_constructors_and_functions_keep_their_receiver() {
    // A function or constructor branch runs with no subroutine context; it
    // Keeps `this` (otherwise: "class method call has no receiver").
    sim_cli::run_case(
        "fork_lifecycle",
        "method_receivers",
        include_str!("fixtures/sim/fork_lifecycle/method_receivers.out"),
        "INFO: method_receivers.sv:66:9: [SIM-001] (tb @ 20 ns) $finish called\n",
        &[],
    );
}
