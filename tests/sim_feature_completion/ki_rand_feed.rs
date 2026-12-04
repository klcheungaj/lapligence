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

/// Inline constraints read the caller's variables of every kind (packed
/// locals, by-value and `ref` formals, `this` properties, foreach indices,
/// fork-captured automatics, queues, dynamic, fixed and associative arrays,
/// records and strings) from a process, a function, a task, a class method,
/// fork branches, nested foreach loops and a nested `ref` formal; each such
/// call has a feed of its own that borrows the caller's storage (18.7).
#[test]
fn inline_constraints_read_every_caller_variable_kind() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "inline_kinds",
        include_str!("../fixtures/sim/feature_completion/ki_rand_feed/inline_kinds.out"),
        &[],
        &[],
    );
}

/// Inline constraints in a constructor, a static method and fork branches
/// of a task and a class method (a `ref` formal, branch-local and fork-local
/// automatics, the method's object property).
#[test]
fn inline_constraints_in_constructors_static_methods_and_fork_branches() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "inline_contexts",
        include_str!("../fixtures/sim/feature_completion/ki_rand_feed/inline_contexts.out"),
        &[],
        &[],
    );
}

/// Inline constraints read a record with a string member, a large fixed
/// array, class handles and a string formal; a `ref` formal is read after
/// `pre_randomize()` changed its variable; an inline call reached again
/// through `post_randomize()` runs its feed recursively.
#[test]
fn inline_constraints_read_borrowed_values_in_place() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "inline_values",
        include_str!("../fixtures/sim/feature_completion/ki_rand_feed/inline_values.out"),
        &[],
        &[],
    );
}

/// Inline constraints read the caller's real variables through casts:
/// locals, formals, a class property, real arrays and a fork-captured real.
#[test]
fn inline_constraints_read_caller_reals() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "inline_real",
        include_str!("../fixtures/sim/feature_completion/ki_rand_feed/inline_real.out"),
        &[],
        &[],
    );
}
