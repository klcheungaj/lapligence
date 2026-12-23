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

/// Record elements with associative members (also in a member array) of
/// queue, associative, dynamic and fixed arrays, copied whole both ways.
#[test]
fn record_elements_with_associative_members_copy() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_record_members.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "xfa_record_members", expected, &[], &[]);
}

/// Traversal methods and `foreach` over associative cells of container
/// elements.
#[test]
fn associative_cells_take_methods_and_foreach() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_containers_3/xfa_methods.out");
    sim_cli::run_case_backend_parity(SUITE, "xfa_methods", expected, &[], &[]);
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