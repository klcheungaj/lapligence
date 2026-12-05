//! simb-hybrid: cycle logic inside the event-driven kernel. Every `.out` is
//! the output of an industry-standard simulator on the same source; the
//! fixture readme says what each source exercises.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_hybrid";

/// Front pops leave a gap before the elements instead of moving them; every
/// queue operation after such pops sees the same elements in the same order.
#[test]
fn queue_operations_after_front_pops() {
    sim_cli::run_case(
        SUITE,
        "queue_front_pops",
        include_str!("../fixtures/sim/feature_completion/ki_simb_hybrid/queue_front_pops.out"),
        "WARNING: [SIM-012] bounded queue push_back discarded new element\n\
         INFO: [SIM-000] 0 error(s), 1 warning(s)\n",
        &[],
    );
}

/// A case whose items are known constants of its selector's width picks its
/// item through a C `switch` on a known selector and through the compares on
/// an X or Z one; item order, wildcards, loops and waits in items keep their
/// meaning.
#[test]
fn constant_case_items_dispatch_by_value() {
    sim_cli::run_case(
        SUITE,
        "case_dispatch",
        include_str!("../fixtures/sim/feature_completion/ki_simb_hybrid/case_dispatch.out"),
        "",
        &[],
    );
}

/// Items of a case picked by value that suspend, the default included: their
/// statements are emitted in the order their suspension sites are numbered,
/// in a task and in a process, with and without the VPI catalog.
#[test]
fn constant_case_items_suspend_in_item_order() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_hybrid/case_suspensions.out");
    sim_cli::run_case(SUITE, "case_suspensions", expected, "", &[]);
    sim_cli::run_case_with_args(SUITE, "case_suspensions", expected, "", &[], &["--vpi"]);
}
