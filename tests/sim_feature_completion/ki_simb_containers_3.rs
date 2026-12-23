//! Reduced cases of simb-containers-3: associative arrays in fixed levels of
//! container elements, fixed-array variables to and from elements, `$` of a
//! nested queue and queue methods as statements. The fixture readme says
//! what each exercises and quotes the clauses; every `.out` is the output of
//! an industry-standard simulator, for a fixture it rejects that of the
//! equivalent form the readme names.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_containers_3";

/// The AFA, DFA and QFA level mixes (an associative array in a fixed level of
/// a container element) for packed and string elements: whole reads and
/// writes, selects, updates and sizes.
#[test]
fn level_mixes_hold_associative_arrays_in_fixed_levels() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_level_mixes.out");
    sim_cli::run_case_backend_parity(SUITE, "xfa_level_mixes", expected, &[], &[]);
}

/// Whole elements of AFA, DFA and QFA containers copied, pushed, inserted,
/// popped, compared and deleted, with packed and string-keyed cells.
#[test]
fn whole_elements_with_associative_cells_copy() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_whole_elements.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "xfa_whole_elements", expected, &[], &[]);
}

/// Record elements with associative members (also in a member array) of
/// queue, associative, dynamic and fixed arrays, copied whole both ways.
#[test]
fn record_elements_with_associative_members_copy() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_record_members.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "xfa_record_members", expected, &[], &[]);
}

/// Associative cells three levels deep, function results and inputs of a
/// fixed array of associative arrays, and a cell as a task's `ref` actual.
#[test]
fn associative_cells_cross_calls_and_ref_formals() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_deep_calls.out");
    sim_cli::run_case_backend_parity(SUITE, "xfa_deep_calls", expected, &[], &[]);
}

/// Traversal methods and `foreach` over associative cells of container
/// elements.
#[test]
fn associative_cells_take_methods_and_foreach() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_methods.out");
    sim_cli::run_case_backend_parity(SUITE, "xfa_methods", expected, &[], &[]);
}

/// A `default:` of an associative cell survives whole-element copies,
/// pushes, pops and copies to and from fixed-array variables (SV 7.9.11).
#[test]
fn copies_keep_associative_defaults() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_defaults.out");
    sim_cli::run_case_backend_parity(SUITE, "xfa_defaults", expected, &[], &[]);
}

/// A nonblocking write of a whole associative member of a record cell
/// selected at run time replaces the member at commit (S07-D5).
#[test]
fn located_nonblocking_writes_replace_associative_members() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_member_nba.out");
    sim_cli::run_case_backend_parity(SUITE, "xfa_member_nba", expected, &[], &[]);
}

/// A record `ref` formal bound to a record element mirrors its associative
/// members: changes through either name are seen at once (SV 13.5.2).
#[test]
fn record_ref_formals_mirror_associative_members() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_member_refs.out");
    sim_cli::run_case_backend_parity(SUITE, "xfa_member_refs", expected, &[], &[]);
}

/// Fixed-array variables of queues, associative arrays, strings, records
/// and handles copied to and from whole elements, pushed, inserted and
/// popped, and `%p` of a whole element that is a fixed array of queues.
#[test]
fn fixed_array_variables_copy_to_and_from_elements() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_3/fixed_view_elements.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "fixed_view_elements", expected, &[], &[]);
}

/// `$` in the index of a queue nested in a container element, read and
/// written, at several levels and below integral and string keys.
#[test]
fn dollar_names_the_last_index_of_a_nested_queue() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_3/nested_queue_end.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "nested_queue_end", expected, &[], &[]);
}

/// `pop_front`, `pop_back` and query methods called as statements on queues
/// of queues, associative arrays, records and fixed arrays, also empty.
#[test]
fn queue_methods_run_as_statements_on_nested_queues() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_3/nested_pop_statements.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "nested_pop_statements", expected, &[], &[]);
}

/// `$` of a queue nested in an element selected with side effects would
/// evaluate the selection twice, so it rejects with its location.
#[test]
fn nested_queue_end_rejects_selections_with_effects() {
    sim_cli::reject_case(
        SUITE,
        "neg_nested_end_effects",
        "neg_nested_end_effects.sv:14:28: [CODEGEN-001] `$` of a queue nested in an element selected with side effects in `tb` is not supported; select the element with a variable first",
    );
}
