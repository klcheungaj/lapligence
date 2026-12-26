//! Reduced cases of simb-defects-14: the record forms left open by
//! simb-defects-13. The fixture readme says what each exercises and quotes
//! the clauses; every `.out` is the output of an industry-standard simulator
//! unless the readme says it follows the clauses.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_14";

/// Nonblocking writes below a member-array cell of a record element whose
/// type has queue members: a whole queue, integral, string and real members,
/// a 20-cell and a two-dimensional member array, a delayed write and an
/// element replaced before the NBA region.
#[test]
fn member_cell_nonblocking_writes() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_14/member_cell_nbas.out");
    sim_cli::run_case_backend_parity(SUITE, "member_cell_nbas", expected, &[], &[]);
}

/// A whole queue member below a cell of a member array the element holds in
/// one item keeps its located rejection.
#[test]
fn slot_cell_queue_nonblocking_write_rejects() {
    sim_cli::reject_case(
        SUITE,
        "neg_slot_cell_queue_nba",
        "neg_slot_cell_queue_nba.sv:10:5: [CODEGEN-001] nonblocking assignment to a queue or dynamic-array member of a container record element in `tb` is not supported",
    );
}

/// A fixed array of records takes a dynamic array or queue of its element
/// type element for element: records of integral members (held as packed
/// cells) and records with a queue member (a fixed view), as module
/// variables, class properties and automatic variables; a record element
/// compares with such a cell.
#[test]
fn fixed_record_arrays_from_containers() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_14/record_array_from_container.out"
    );
    sim_cli::run_case_backend_parity(SUITE, "record_array_from_container", expected, &[], &[]);
}

/// A queue of another size stops the run instead of resizing the fixed array.
#[test]
fn fixed_record_array_size_mismatch_stops() {
    sim_cli::run_case_failing_at_runtime(
        SUITE,
        "fixed_record_size_mismatch",
        &[],
        "before 5\n",
        "fixed unpacked-array assignment size mismatch",
    );
}

/// The reverse element copy from a subroutine's fixed array of records is
/// rejected as such, not as a bit-stream cast.
#[test]
fn dynamic_record_array_from_fixed_rejects() {
    sim_cli::reject_case(
        SUITE,
        "neg_dynamic_from_record_array",
        "neg_dynamic_from_record_array.sv:13:9: [CODEGEN-001] element copy of this unpacked array into a dynamic array or queue in `tb` is not supported",
    );
}
