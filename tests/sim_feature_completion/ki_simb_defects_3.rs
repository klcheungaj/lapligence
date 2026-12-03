//! simb-defects-3: reduced cases of defects left open by the previous
//! batches, one group per defect. The fixture readme derives each expected
//! output and quotes the clauses; every `.out` is the output of an
//! industry-standard simulator except `signed_column_bindings.out`, which is
//! derived from the text (the readme says why).
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_3";

/// The `LINT-005` (multi-driver) lines of a run of `fixture`.
fn multi_driver_lines(fixture: &str) -> Vec<String> {
    let output = sim_cli::invoke_with_env(SUITE, fixture, false, &[], &[], &[]);
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| line.contains("[LINT-005]"))
        .map(|line| line.rsplit('/').next().unwrap_or(line).to_owned())
        .collect()
}

#[test]
fn constant_selects_with_unknown_bits_drive_nothing() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_3/unknown_constant_net_select.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "unknown_constant_net_select",
            expected,
            "INFO: unknown_constant_net_select.sv:57:9: [SIM-001] (tb @ 2 ns) $finish called\n",
            &[],
            args,
        );
    }
    // Nearest variant: a part-select bound with unknown bits leaves the
    // width undetermined and is rejected at the bound.
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_unknown_part_select_bound",
        "SLANG-ValueMustNotBeUnknown",
        Some("8:14"),
        "value must not have any unknown bits",
    );
}

#[test]
fn constraint_loops_over_empty_arrays_constrain_nothing() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_3/constraint_loop_over_empty_array.out"
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "constraint_loop_over_empty_array",
        expected,
        &[],
        &[],
    );
}

#[test]
fn constant_functions_fold_in_replication_counts_and_delays() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_3/constant_functions_in_counts_and_delays.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "constant_functions_in_counts_and_delays",
            expected,
            "INFO: constant_functions_in_counts_and_delays.sv:52:9: [SIM-001] (tb @ 49 ns) \
             $finish called\n",
            &[],
            args,
        );
    }
    // Nearest variant: a Verilog-2001 continuous assignment and gate delay of
    // a constant function call.
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_3/constant_function_delay_v2001.out"
    );
    sim_cli::run_case_with_args(
        SUITE,
        "constant_function_delay_v2001.v",
        expected,
        "INFO: constant_function_delay_v2001.v:21:9: [SIM-001] (tb @ 15 ns) $finish called\n",
        &[],
        &["--edition", "v2001"],
    );
}

#[test]
fn processes_writing_disjoint_elements_are_one_driver_each() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_3/per_genvar_process_drivers.out"
    );
    sim_cli::run_case_with_args(
        SUITE,
        "per_genvar_process_drivers",
        expected,
        "INFO: per_genvar_process_drivers.sv:33:9: [SIM-001] (tb @ 3 ns) $finish called\n",
        &[],
        &[],
    );
    assert_eq!(
        multi_driver_lines("per_genvar_process_drivers"),
        Vec::<String>::new()
    );
    // Nearest variant: processes whose static prefixes share bits stay two
    // drivers each.
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_3/overlapping_process_drivers.out"
    );
    sim_cli::run_case_with_args(
        SUITE,
        "overlapping_process_drivers",
        expected,
        "INFO: overlapping_process_drivers.sv:23:9: [SIM-001] (tb @ 3 ns) $finish called\n",
        &[],
        &[],
    );
    assert_eq!(
        multi_driver_lines("overlapping_process_drivers"),
        [
            "overlapping_process_drivers.sv:9:17: [LINT-005] signal `s` in `tb` has 2 drivers \
             (multi-driver)",
            "overlapping_process_drivers.sv:10:17: [LINT-005] signal `t` in `tb` has 2 drivers \
             (multi-driver)",
            "overlapping_process_drivers.sv:11:17: [LINT-005] signal `u` in `tb` has 2 drivers \
             (multi-driver)",
        ]
    );
}

#[test]
fn signed_pattern_bindings_of_column_aggregates_stay_signed() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_3/signed_column_bindings.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "signed_column_bindings",
            expected,
            "INFO: signed_column_bindings.sv:72:5: [SIM-001] (tb @ 0 ns) $finish called\n",
            &[],
            args,
        );
    }
}
