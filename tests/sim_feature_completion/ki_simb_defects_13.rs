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
