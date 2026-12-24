//! Reduced cases of simb-defects-10: the remaining nested-element forms.
//! The fixture readme says what each exercises and quotes the clauses;
//! every `.out` is the output of an industry-standard simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_10";

/// Alternatives of a conditional operator of queue type that name a queue
/// nested in a container element whole are evaluated only when selected.
#[test]
fn conditional_alternatives_read_nested_elements() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_10/conditional_nested_arms.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "conditional_nested_arms", expected, &[], &[]);
}
