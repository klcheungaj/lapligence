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

