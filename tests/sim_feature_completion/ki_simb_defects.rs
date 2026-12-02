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

#[test]
fn conflicts_name_unnamed_writers_by_kind_and_scope() {
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_site_name_continuous",
        "CODEGEN-002",
        Some("7:10"),
        "multiple continuous assignments to variable storage `tb.u.v[0 +: 4]` (also written by \
         continuous assignment in `tb.u` at ",
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_site_name_gate",
        "CODEGEN-002",
        Some("10:3"),
        "process `tb.always_comb` has multiple writers for `tb.g` (also written by gate in `tb` \
         at ",
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_site_name_port",
        "CODEGEN-002",
        Some("4:32"),
        "multiple continuous assignments to variable storage `tb.v[0 +: 4]` (also written by \
         port `tb.d2.y` at ",
    );
}

#[test]
fn disable_conditions_read_current_values_when_attempts_are_evaluated() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects/disable_condition_current_values.out"
    );
    let finish =
        "INFO: disable_condition_current_values.sv:66:5: [SIM-001] (tb @ 110 ns) $finish called\n";
    sim_cli::run_case_with_args(
        SUITE,
        "disable_condition_current_values",
        expected,
        finish,
        &[],
        &[],
    );
    sim_cli::run_case_with_args(
        SUITE,
        "disable_condition_current_values",
        expected,
        finish,
        &[],
        &["--vpi"],
    );
}

#[test]
fn sequence_instances_with_arguments_are_implication_operands() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects/sequence_instance_operands.out"
    );
    let finish =
        "INFO: sequence_instance_operands.sv:68:5: [SIM-001] (tb @ 110 ns) $finish called\n";
    sim_cli::run_case_with_args(
        SUITE,
        "sequence_instance_operands",
        expected,
        finish,
        &[],
        &[],
    );
    sim_cli::run_case_with_args(
        SUITE,
        "sequence_instance_operands",
        expected,
        finish,
        &[],
        &["--vpi"],
    );
}

#[test]
fn continuous_assignments_to_variables_take_constant_selects() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects/constant_select_continuous.out"
    );
    let finish = "INFO: constant_select_continuous.sv:35:5: [SIM-001] (tb @ 2 ns) $finish called\n";
    sim_cli::run_case_with_args(
        SUITE,
        "constant_select_continuous",
        expected,
        finish,
        &[],
        &[],
    );
    sim_cli::run_case_with_args(
        SUITE,
        "constant_select_continuous",
        expected,
        finish,
        &[],
        &["--vpi"],
    );
}

#[test]
fn continuous_assignments_to_variables_reject_runtime_selects() {
    const TEXT: &str = "a continuous assignment drives a variable only as a whole or through \
                        constant bit-selects and part-selects (IEEE 1800-2009 10.2, Table 10-1)";
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_runtime_select_continuous_bit",
        "CODEGEN-002",
        Some("10:10"),
        TEXT,
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_runtime_select_continuous_concat",
        "CODEGEN-002",
        Some("10:14"),
        TEXT,
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_runtime_select_continuous_member",
        "CODEGEN-002",
        Some("12:10"),
        TEXT,
    );
}
