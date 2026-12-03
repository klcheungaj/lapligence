//! SIM-030: `dist`, `solve...before`, `randc`, random divisors, select
//! indices and `**`, random arrays, array methods, `foreach` and random
//! object members (IEEE 1800-2009 18.4, 18.5.4, 18.5.7-18.5.9, 18.6.2). Positive
//! fixtures print relations every legal solution satisfies and frequencies
//! checked inside the simulation against bounds fixed in advance (five
//! standard deviations), so the expected output does not depend on the
//! values drawn; the readme quotes the clauses each line checks.
use super::sim_cli;
use std::process::Output;

const SUITE: &str = "feature_completion/sim_030";

#[test]
fn dist_weights_partition_by_density() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "dist_weights",
        include_str!("../fixtures/sim/feature_completion/sim_030/dist_weights.out"),
        &[],
        &[],
    );
}

#[test]
fn dist_items_that_read_random_variables_solve_them_first() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "dist_random_items",
        include_str!("../fixtures/sim/feature_completion/sim_030/dist_random_items.out"),
        &[],
        &[],
    );
}

#[test]
fn rand_mode_of_a_handle_variable_leaves_its_object() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "rand_mode_variables",
        include_str!("../fixtures/sim/feature_completion/sim_030/rand_mode_variables.out"),
        &[],
        &[],
    );
}

#[test]
fn rand_mode_function_reads_the_handle_variable() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "rand_mode_function",
        include_str!("../fixtures/sim/feature_completion/sim_030/rand_mode_function.out"),
        &[],
        &[],
    );
}

#[test]
fn rand_mode_function_needs_a_random_variable() {
    sim_cli::reject_case(
        SUITE,
        "neg_mode_function_handle",
        "too few arguments for 'rand_mode'",
    );
    names_source_position("neg_mode_function_handle");
    sim_cli::reject_case(
        SUITE,
        "neg_mode_function_not_rand",
        "too few arguments for 'rand_mode'",
    );
    names_source_position("neg_mode_function_not_rand");
    sim_cli::reject_case(
        SUITE,
        "neg_element_mode_queue_function",
        "`rand_mode` of an element of a dynamic array or queue of class handles is not supported",
    );
    names_source_position("neg_element_mode_queue_function");
}

/// S30-D20: the entries an associative array holds are its random
/// elements; a loop index is a key and a select names one.
#[test]
fn associative_arrays_randomize_their_entries() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "rand_assoc",
        include_str!("../fixtures/sim/feature_completion/sim_030/rand_assoc.out"),
        &[],
        &[],
    );
    sim_cli::run_case_checked_matrix(
        SUITE,
        "rt_assoc_missing_key",
        &[],
        &runtime_failure(
            "ok=0 entries=1\nok=1 entries=2 aa[4]=9\n",
            "ERROR: [SIM-010] randomize() at tb:12:10: select index out of range in a constraint",
        ),
    );
}

#[test]
fn associative_array_forms_outside_the_entries_are_located_errors() {
    sim_cli::reject_case(
        SUITE,
        "neg_assoc_size",
        "the size of a random associative array is not supported in a constraint",
    );
    names_source_position("neg_assoc_size");
    sim_cli::reject_case(
        SUITE,
        "neg_assoc_string_key",
        "array `sa` is not supported in constraints: an associative array needs an integral index type of at most 64 bits",
    );
    names_source_position("neg_assoc_string_key");
    sim_cli::reject_case(
        SUITE,
        "neg_assoc_random_key",
        "an element of an associative array in a constraint needs a key the solution does not change",
    );
    names_source_position("neg_assoc_random_key");
    sim_cli::reject_case(
        SUITE,
        "neg_assoc_solve_element",
        "a `solve...before` order naming one element of an associative array is not supported",
    );
    names_source_position("neg_assoc_solve_element");
}

/// Objects of the randomized class reached through handles, and the
/// randomized object reached again, evaluate their own constraint functions.
#[test]
fn linked_objects_of_one_class_call_their_own_functions() {
    // One call site per case keeps each model small enough to build within
    // the run timeout under sanitizers.
    sim_cli::run_case_backend_parity(
        SUITE,
        "linked_function_receivers",
        include_str!("../fixtures/sim/feature_completion/sim_030/linked_function_receivers.out"),
        &[],
        &[],
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "linked_function_receivers_children",
        include_str!(
            "../fixtures/sim/feature_completion/sim_030/linked_function_receivers_children.out"
        ),
        &[],
        &[],
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "linked_function_receivers_derived",
        include_str!(
            "../fixtures/sim/feature_completion/sim_030/linked_function_receivers_derived.out"
        ),
        &[],
        &[],
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "linked_function_receivers_inline",
        include_str!(
            "../fixtures/sim/feature_completion/sim_030/linked_function_receivers_inline.out"
        ),
        &[],
        &[],
    );
    sim_cli::reject_case(
        SUITE,
        "neg_call_receiver_element",
        "a random array may be used in a constraint only through element selects",
    );
    names_source_position("neg_call_receiver_element");
}

/// S30-D19: a variable ordered before an array size is drawn before the
/// sizes and keeps that value.
#[test]
fn solve_before_an_array_size_draws_the_variable_first() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "solve_before_size",
        include_str!("../fixtures/sim/feature_completion/sim_030/solve_before_size.out"),
        &[],
        &[],
    );
}

#[test]
fn solve_before_orders_the_draws() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "solve_before",
        include_str!("../fixtures/sim/feature_completion/sim_030/solve_before.out"),
        &[],
        &[],
    );
}

#[test]
fn randc_cycles_per_object_and_restarts_on_constraint_changes() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "randc",
        include_str!("../fixtures/sim/feature_completion/sim_030/randc.out"),
        &[],
        &[],
    );
}

/// S30-D18: 17 to 32 bits walk a permutation of the range. The whole 17-bit
/// range and the 65536 legal values of the walked variable are each returned
/// once per pass.
#[test]
fn wide_randc_never_repeats_inside_a_pass() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "randc_wide",
        include_str!("../fixtures/sim/feature_completion/sim_030/randc_wide.out"),
        &[],
        &[],
    );
}

#[test]
fn wide_randc_walk_budget_is_a_resource_error() {
    sim_cli::run_case_checked_matrix_with_env(
        SUITE,
        "rt_randc_walk_budget",
        &[],
        &[("LLG_RAND_CYCLIC_WALK", "0")],
        &runtime_failure(
            "ok=0 legal=0\n",
            "ERROR: [SIM-010] randomize() at tb:13:10: solver budget LLG_RAND_CYCLIC_WALK exhausted before a solution or proof of unsatisfiability was found; randomize returns 0 (raise LLG_RAND_CYCLIC_WALK)",
        ),
    );
    sim_cli::run_case_checked_matrix(SUITE, "rt_randc_walk_budget", &[], &|label, output| {
        assert_eq!(output.status.code(), Some(0), "{label}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "ok=1 legal=1\n",
            "{label}"
        );
    });
}

#[test]
fn random_divisors_indices_and_power_exclude_erroneous_assignments() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "random_ops",
        include_str!("../fixtures/sim/feature_completion/sim_030/random_ops.out"),
        &[],
        &[],
    );
}

#[test]
fn inheritance_and_inline_shadowing_select_the_right_fields() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "shadowing",
        include_str!("../fixtures/sim/feature_completion/sim_030/shadowing.out"),
        &[],
        &[],
    );
}

#[test]
fn random_arrays_size_first_and_keep_unconstrained_sizes() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "rand_arrays",
        include_str!("../fixtures/sim/feature_completion/sim_030/rand_arrays.out"),
        &[],
        &[],
    );
}

#[test]
fn array_reductions_inside_and_random_indices() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "array_methods",
        include_str!("../fixtures/sim/feature_completion/sim_030/array_methods.out"),
        &[],
        &[],
    );
}

#[test]
fn random_object_members_are_solved_with_their_parent() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "rand_objects",
        include_str!("../fixtures/sim/feature_completion/sim_030/rand_objects.out"),
        &[],
        &[],
    );
}

#[test]
fn std_randomize_solves_scope_arrays() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "scope_arrays",
        include_str!("../fixtures/sim/feature_completion/sim_030/scope_arrays.out"),
        &[],
        &[],
    );
}

/// Storage of randomize-only targets and constraint-only state survives the
/// optimizer's unused-storage pass.
#[test]
fn randomize_only_targets_keep_storage() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "randomize_only_targets",
        include_str!("../fixtures/sim/feature_completion/sim_030/randomize_only_targets.out"),
        &[],
        &[],
    );
}

/// A03: every 2009 constraint production executes.
#[test]
fn every_2009_constraint_production_has_a_witness() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "productions",
        include_str!("../fixtures/sim/feature_completion/sim_030/productions.out"),
        &[],
        &[],
    );
}

/// A03: later-edition constraint syntax stays rejected under sv2009.
#[test]
fn later_edition_constraints_are_rejected() {
    sim_cli::reject_case(SUITE, "neg_soft", "expected ';'");
    names_source_position("neg_soft");
    sim_cli::reject_case(
        SUITE,
        "neg_unique",
        "`uniqueness constraint` is not available in IEEE 2009",
    );
    names_source_position("neg_unique");
}

#[test]
fn unsupported_array_and_object_forms_are_located_errors() {
    sim_cli::reject_case(
        SUITE,
        "neg_array_compare",
        "a random array may be used in a constraint only through element selects",
    );
    names_source_position("neg_array_compare");
    sim_cli::reject_case(
        SUITE,
        "neg_element_mode_queue",
        "`rand_mode` of an element of a dynamic array or queue of class handles is not supported",
    );
    names_source_position("neg_element_mode_queue");
    sim_cli::reject_case(
        SUITE,
        "neg_randc_array",
        "`randc` array `a` is not supported",
    );
    names_source_position("neg_randc_array");
    sim_cli::reject_case(
        SUITE,
        "neg_handle_index",
        "a handle array element in a constraint needs a constant, state or loop index",
    );
    names_source_position("neg_handle_index");
    sim_cli::reject_case(
        SUITE,
        "neg_foreach_2d",
        "array `m` is not supported in constraints: its elements are not packed integral values",
    );
    names_source_position("neg_foreach_2d");
    sim_cli::reject_case(
        SUITE,
        "neg_solve_size_sum",
        "a variable solved before an array size is constrained together with elements of an array whose size is random: the order is circular",
    );
    names_source_position("neg_solve_size_sum");
    sim_cli::reject_case(
        SUITE,
        "neg_solve_size_foreach",
        "a variable solved before an array size is constrained together with elements of an array whose size is random: the order is circular",
    );
    names_source_position("neg_solve_size_foreach");
    sim_cli::reject_case(
        SUITE,
        "neg_solve_elements_before_size",
        "a `solve...before` order that solves array elements before an array size is not supported",
    );
    names_source_position("neg_solve_elements_before_size");
    sim_cli::reject_case(
        SUITE,
        "neg_solve_size_other_object",
        "a `solve...before` order that solves a variable before the array size of another object is not supported",
    );
    names_source_position("neg_solve_size_other_object");
}

/// A located rejection names the fixture's source position.
fn names_source_position(fixture: &str) {
    let source = format!("{fixture}.sv:");
    let output = sim_cli::invoke_with_env(SUITE, fixture, false, &[], &[], &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&source),
        "{fixture}: the diagnostic names the source position: {stderr}"
    );
}

#[test]
fn unsupported_and_later_edition_forms_are_located_errors() {
    sim_cli::reject_case(
        SUITE,
        "neg_randc_wide",
        "`randc` property `r` of class `c_c` must be a packed integral value of at most 32 bits",
    );
    names_source_position("neg_randc_wide");
    sim_cli::reject_case(
        SUITE,
        "neg_dist_default",
        "language feature is not supported",
    );
    names_source_position("neg_dist_default");
}

/// A run-time failure: exact stdout, exit status 1 and `diagnostic` on
/// stderr.
fn runtime_failure<'a>(stdout: &'a str, diagnostic: &'a str) -> impl Fn(&str, &Output) + 'a {
    move |label: &str, output: &Output| {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{label}: {stderr}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), stdout, "{label}");
        assert!(
            crate::sim_harness::mentions(&stderr, diagnostic),
            "{label}: {stderr}"
        );
    }
}

#[test]
fn negative_dist_weight_is_unsigned() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "negative_weight",
        include_str!("../fixtures/sim/feature_completion/sim_030/negative_weight.out"),
        &[],
        &[],
    );
}

#[test]
fn circular_solve_before_fails_only_while_both_blocks_are_enabled() {
    sim_cli::run_case_checked_matrix(
        SUITE,
        "rt_circular_solve_before",
        &[],
        &runtime_failure(
            "ok=0\nok=1\n",
            "ERROR: [SIM-010] randomize() at tb:11:10: circular solve-before order",
        ),
    );
}

#[test]
fn foreach_index_outside_the_array_fails_randomize() {
    sim_cli::run_case_checked_matrix(
        SUITE,
        "rt_foreach_index",
        &[],
        &runtime_failure(
            "ok=0 size=0\nok=1 size=3\n",
            "ERROR: [SIM-010] randomize() at tb:13:10: select index out of range in a constraint",
        ),
    );
}

/// S30-D9: a component that falls back past the exact engine loses its dist
/// weights and orders; the run says so once per call site, naming the budget.
/// The unweighted call site and an unconstrained budget stay silent.
#[test]
fn fallback_that_drops_weights_warns_once_per_call_site() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/sim_030/dist_fallback_warning.out");
    for (variable, budget) in [("LLG_RAND_BDD_NODES", "1"), ("LLG_RAND_BDD_BITS", "1")] {
        sim_cli::run_case_checked_matrix_with_env(
            SUITE,
            "dist_fallback_warning",
            &[],
            &[(variable, budget)],
            &|label: &str, output: &Output| {
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{label}");
                let warnings: Vec<&str> = stderr
                    .lines()
                    .filter(|line| line.contains("the fallback solvers ignore its dist weights"))
                    .collect();
                assert_eq!(warnings.len(), 2, "{label}: {stderr}");
                for (site, class) in [("tb:23:", "(Weighted)"), ("tb:29:", "(Sized)")] {
                    let text = format!("WARNING: [SIM-011] randomize() at {site}");
                    assert!(
                        warnings
                            .iter()
                            .any(|w| w.starts_with(&text) && w.contains(class)),
                        "{label}: no warning for {class}: {stderr}"
                    );
                }
                for line in &warnings {
                    assert!(
                        line.contains(&format!("exceeds the exact solver budget ({variable})"))
                            && line.contains(&format!(
                                "the constraints still hold (raise {variable} to keep them)"
                            )),
                        "{label}: {line}"
                    );
                }
            },
        );
    }
    sim_cli::run_case_backend_parity(SUITE, "dist_fallback_warning", expected, &[], &[]);
}

#[test]
fn multidimensional_arrays_are_solved_by_element() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_030/multidim_arrays.out");
    sim_cli::run_case_checked_matrix(SUITE, "multidim_arrays", &[], &|label, output| {
        assert_eq!(output.status.code(), Some(1), "{label}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{label}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("select index out of range in a constraint"),
            "{label}: {output:?}"
        );
    });
}

#[test]
fn bounded_queues_solve_within_their_bound() {
    let expected = include_str!("../fixtures/sim/feature_completion/sim_030/bounded_queue.out");
    sim_cli::run_case_checked_matrix(SUITE, "bounded_queue", &[], &|label, output| {
        assert_eq!(output.status.code(), Some(0), "{label}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{label}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("the constraints cannot be satisfied"),
            "{label}: {output:?}"
        );
    });
}

#[test]
fn constraint_functions_expand_per_occurrence() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "call_forms",
        include_str!("../fixtures/sim/feature_completion/sim_030/call_forms.out"),
        &[],
        &[],
    );
}

#[test]
fn solve_before_orders_array_primaries() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "solve_array_primaries",
        include_str!("../fixtures/sim/feature_completion/sim_030/solve_array_primaries.out"),
        &[],
        &[],
    );
}

#[test]
fn static_random_properties_are_one_variable() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "static_random",
        include_str!("../fixtures/sim/feature_completion/sim_030/static_random.out"),
        &[],
        &[],
    );
}

#[test]
fn handle_arrays_link_their_elements() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "handle_arrays",
        include_str!("../fixtures/sim/feature_completion/sim_030/handle_arrays.out"),
        &[],
        &[],
    );
}

#[test]
fn handle_arrays_resize_without_allocating() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "handle_array_resize",
        include_str!("../fixtures/sim/feature_completion/sim_030/handle_array_resize.out"),
        &[],
        &[],
    );
}
