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

/// `%p` of fixed arrays of records holding a string, queue or handle and of
/// fixed arrays of queues at every place in records, objects and queues.
#[test]
fn member_arrays_print_spaced_by_place() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_10/pattern_member_arrays.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "pattern_member_arrays", expected, &[], &[]);
}

/// A queue member of a record a call returns, selected on the call result,
/// rejects at that member.
#[test]
fn call_result_record_array_member_rejects_located() {
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_call_result_member_array",
        "CODEGEN-001",
        Some("13:23"),
        "member `q` of the record that `get` returns in `tb` is an unpacked array, which is not supported in a call result",
    );
}
