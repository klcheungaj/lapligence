//! Reduced cases of simb-big-arrays-3: records of the column form as queue,
//! dynamic and associative elements whose member arrays have more than
//! 4,096 cells (`LLG_DENSE_FIXED_ARRAY_CELLS`). The fixture readme says what
//! each source exercises and quotes the clauses; the outputs are those of a
//! trusted commercial simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_big_arrays_3";

fn finish(fixture: &str, at: &str, time: u32) -> String {
    format!("INFO: {fixture}.sv:{at}: [SIM-001] (tb @ {time} ns) $finish called\n")
}

/// Column-form records with member arrays of 5000 cells as container
/// elements, each member array one item stored on use, and the same source
/// with 20 cells, one leaf per cell: copies to and from module, static block
/// and automatic records, comparison, `%p`, locator, ordering and queue
/// methods, and copies of the containers.
#[test]
fn column_records_are_container_elements_at_any_member_size() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_big_arrays_3/column_elements.out");
    let stderr = finish("column_elements", "129:5", 0);
    sim_cli::run_case(SUITE, "column_elements", expected, &stderr, &[]);
    sim_cli::run_case_with_args(
        SUITE,
        "column_elements",
        expected,
        &stderr,
        &[],
        &["-G", "N=20"],
    );
}
