//! simb-defects-1: reduced cases of defects found while fixing a user
//! design, one group per defect. The fixture readme derives each expected
//! output and quotes the clauses; every `.out` is the output of an
//! industry-standard simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects";

#[test]
fn constant_member_selects_in_unpacked_cells_wake_only_their_readers() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects/member_select_in_cell_reads.out"
    );
    let finish =
        "INFO: member_select_in_cell_reads.sv:67:5: [SIM-001] (tb @ 11 ns) $finish called\n";
    sim_cli::run_case_with_args(
        SUITE,
        "member_select_in_cell_reads",
        expected,
        finish,
        &[],
        &[],
    );
    sim_cli::run_case_with_args(
        SUITE,
        "member_select_in_cell_reads",
        expected,
        finish,
        &[],
        &["--vpi"],
    );
}

#[test]
fn disjoint_member_selects_in_one_cell_have_separate_writers() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects/member_select_in_cell_writers.out"
    );
    let finish =
        "INFO: member_select_in_cell_writers.sv:28:5: [SIM-001] (tb @ 2 ns) $finish called\n";
    sim_cli::run_case_with_args(
        SUITE,
        "member_select_in_cell_writers",
        expected,
        finish,
        &[],
        &[],
    );
    sim_cli::run_case_with_args(
        SUITE,
        "member_select_in_cell_writers",
        expected,
        finish,
        &[],
        &["--vpi"],
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_member_select_in_cell_writers",
        "CODEGEN-002",
        Some("12:10"),
        "multiple continuous assignments to variable storage `tb.s.in__i1[8 +: 4]`",
    );
}

#[test]
fn member_writes_through_element_selects_drive_their_record() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects/record_member_writes_drive_record.out"
    );
    let finish =
        "INFO: record_member_writes_drive_record.sv:26:5: [SIM-001] (tb @ 1 ns) $finish called\n";
    sim_cli::run_case_with_args(
        SUITE,
        "record_member_writes_drive_record",
        expected,
        finish,
        &[],
        &["-Werror"],
    );
    sim_cli::run_case_with_args(
        SUITE,
        "record_member_writes_drive_record",
        expected,
        finish,
        &[],
        &["-Werror", "--vpi"],
    );
}

#[test]
fn port_actual_selectors_and_operands_are_read() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects/port_actual_selectors_used.out"
    );
    let finish = "INFO: port_actual_selectors_used.sv:26:5: [SIM-001] (tb @ 1 ns) $finish called\n";
    sim_cli::run_case_with_args(
        SUITE,
        "port_actual_selectors_used",
        expected,
        finish,
        &[],
        &["-Werror"],
    );
    sim_cli::run_case_with_args(
        SUITE,
        "port_actual_selectors_used",
        expected,
        finish,
        &[],
        &["-Werror", "--vpi"],
    );
}
