//! randfeed: randomize call sites share the feed function of their problem
//! (IEEE 1800-2009 18.6.1). The fixture readme quotes the clauses; every
//! `.out` is the output of an industry-standard simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_rand_feed";

/// About thirty call sites of four classes in processes, module instances
/// and class methods, through base and derived handles, with variable
/// lists, `null` and mode changes.
#[test]
fn many_call_sites_of_several_classes() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "many_sites",
        include_str!("../fixtures/sim/feature_completion/ki_rand_feed/many_sites.out"),
        &[],
        &[],
    );
}

/// A `post_randomize` that randomizes another object of the same class: the
/// class's feed function reaches itself through the hook, so it runs in its
/// recursive form, called from a process and from a class method.
#[test]
fn feed_reached_again_through_its_hook() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "recursive_hook",
        include_str!("../fixtures/sim/feature_completion/ki_rand_feed/recursive_hook.out"),
        &[],
        &[],
    );
}
