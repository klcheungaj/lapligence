//! Reduced cases of simb-defects-8: container forms at nesting boundaries.
//! The fixture readme says what each exercises and quotes the clauses;
//! every `.out` is the output of an industry-standard simulator, for a
//! fixture it rejects that of the equivalent form the readme names.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_8";

/// `==` and its siblings between a whole fixed-array element of container
/// storage and a fixed-array variable, either order, for every kind of cell.
#[test]
fn whole_elements_compare_with_array_variables() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_8/whole_element_equality.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "whole_element_equality", expected, &[], &[]);
}
