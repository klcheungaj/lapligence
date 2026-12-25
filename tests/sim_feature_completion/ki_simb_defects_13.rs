//! Reduced cases of simb-defects-13: the record and container forms left
//! open by simb-defects-12. The fixture readme says what each exercises and
//! quotes the clauses; every `.out` is the output of an industry-standard
//! simulator unless the readme says it follows the clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_13";

/// A member array of 20 cells that a subroutine or class record holds in
/// one item moves whole, and so do its cells holding queue, dynamic,
/// associative and string members, to and from records, fixed, dynamic and
/// queue arrays of every storage kind.
#[test]
fn slot_member_arrays_assign_whole_and_by_cell() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/slot_member_arrays.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "slot_member_arrays", expected, &[], &[]);
}

/// The same member arrays and cells written nonblocking: the source is
/// taken at issue, the target written at the commit.
#[test]
fn slot_member_arrays_assign_nonblocking() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/slot_member_array_nbas.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "slot_member_array_nbas", expected, &[], &[]);
}

/// Elements of queue, dynamic and associative arrays of fixed arrays of
/// integral records compare with array variables, pop into them, and their
/// cells read whole at constant and run-time indices.
#[test]
fn record_array_elements_compare_pop_and_select_cells() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/record_array_elements.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "record_array_elements", expected, &[], &[]);
}

/// A constant index outside a member array of a class property record
/// selected through a handle, or of a subroutine record, reads the default
/// and drops a write (SV 7.4.6), with the frontend's warning at the select.
#[test]
fn constant_out_of_range_member_selects_of_native_values() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/constant_index_oob.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "constant_index_oob", expected, &[], &[]);
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/constant_index_oob_dyn.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "constant_index_oob", expected, &["-D", "DYN"], &[]);
    let output = sim_cli::invoke_with_env(SUITE, "constant_index_oob", false, &[], &[], &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    for warning in [
        "constant_index_oob.sv:54:13: [SLANG-IndexOOB] cannot refer to element 25 of 'f_t$[20]'",
        "constant_index_oob.sv:60:16: [SLANG-IndexOOB] cannot refer to element 9 of 'f_t$[5]'",
    ] {
        assert!(stderr.contains(warning), "missing `{warning}`: {stderr}");
    }
}

/// A whole queue, dynamic or associative array as the target of a blocking
/// assignment with an intra-assignment delay or event control, and of an
/// event-controlled nonblocking one: the value is taken at issue and
/// replaces the array when the control has passed.
#[test]
fn timing_controlled_whole_array_targets() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/timed_container_targets.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "timed_container_targets", expected, &[], &[]);
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/timed_container_targets_nba.out"
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "timed_container_targets",
        expected,
        &["-D", "NBA"],
        &[],
    );
}

/// A timing-controlled target that is a queue member of a record element of
/// an array rejects with a located message naming the form.
#[test]
fn timing_controlled_element_member_targets_reject_located() {
    let blocking = "a queue or dynamic-array member of a record element of an array, or an element of one, as the target of a blocking timing-controlled assignment in `tb` is not supported";
    sim_cli::reject_case(
        SUITE,
        "neg_timed_element_member",
        &format!("neg_timed_element_member.sv:17:5: [CODEGEN-001] {blocking}"),
    );
    sim_cli::reject_case_with_args(
        SUITE,
        "neg_timed_element_member",
        &format!("neg_timed_element_member.sv:15:5: [CODEGEN-001] {blocking}"),
        &["-D", "CELL"],
    );
    sim_cli::reject_case_with_args(
        SUITE,
        "neg_timed_element_member",
        "neg_timed_element_member.sv:13:5: [CODEGEN-001] nonblocking assignment to a queue or dynamic-array member of a member-array cell of a record element of an array in `tb` is not supported",
        &["-D", "NBA"],
    );
}

/// A queue, dynamic or associative member of a member-array cell selected at
/// run time below 16 cells, of subroutine, module and class property
/// records: the statement lowers once per cell, and an index selecting no
/// cell reads an empty array and writes nowhere.
#[test]
fn run_time_member_cell_containers() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/member_cell_containers.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "member_cell_containers", expected, &[], &[]);
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/member_cell_containers_clauses.out"
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "member_cell_containers",
        expected,
        &["-D", "CLAUSES"],
        &[],
    );
}

/// Such a member in a condition or a `wait` rejects at the member.
#[test]
fn run_time_member_cell_containers_in_conditions_reject_located() {
    let message = "[CODEGEN-009] a queue, dynamic or associative member of a member-array cell selected at run time in `tb` is supported in assignments without timing control, calls, system tasks and `return` statements, not in a condition, loop header, wait or timed assignment; copy it to a variable first";
    sim_cli::reject_case(
        SUITE,
        "neg_member_cell_condition",
        &format!("neg_member_cell_condition.sv:14:9: {message}"),
    );
    sim_cli::reject_case_with_args(
        SUITE,
        "neg_member_cell_condition",
        &format!("neg_member_cell_condition.sv:12:11: {message}"),
        &["-D", "WAIT"],
    );
}

/// Elements of queue, dynamic and associative arrays that are fixed arrays
/// of 2049 to 4096 two-member records are held as one item, as larger ones
/// are, instead of passing the native leaf limit.
#[test]
fn record_array_elements_past_the_leaf_limit() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_13/record_array_leaf_limit.out"
    );
    for size in ["N=2049", "N=4096"] {
        sim_cli::run_case_backend_parity(
            SUITE,
            "record_array_leaf_limit",
            expected,
            &["-D", size],
            &[],
        );
    }
}
