//! Reduced cases of simb-defects-5, one group per item. The fixture readme
//! says what each exercises and quotes the clauses; every `.out` is the output
//! of an industry-standard simulator.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_5";

/// Constant indices through every mix of fixed, dynamic, associative and
/// queue dimensions; `-Werror` turns any `out-of-range-select` finding into
/// an error that stops the run.
#[test]
fn select_indices_reach_their_own_dimensions() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_5/container_select_lint.out"
    );
    sim_cli::run_case_with_args(
        SUITE,
        "container_select_lint",
        expected,
        "INFO: container_select_lint.sv:57:5: [SIM-001] (tb @ 0 ns) $finish called\n",
        &[],
        &["-Werror"],
    );
}

/// Stores and commits after a force released at time 0, and later forces
/// and releases of a register, a combinational output, a net and a real
/// variable, with and without the VPI catalog.
#[test]
fn stores_after_released_forces() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_5/force_released_gate.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "force_released_gate",
            expected,
            "INFO: force_released_gate.sv:55:5: [SIM-001] (tb @ 104 ns) $finish called\n",
            &[],
            args,
        );
    }
}

/// Element reads through missing integral and string keys of associative
/// arrays of queues read the default with the warning a one-level read of a
/// nonexistent entry gives, with and without the VPI catalog.
#[test]
fn element_reads_through_missing_keys_read_the_default() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_5/missing_key_nested_reads.out"
    );
    let warning =
        "WARNING: [SIM-012] associative-array read of a nonexistent entry returns the default\n";
    let stderr = format!(
        "{}INFO: missing_key_nested_reads.sv:37:5: [SIM-001] (tb @ 0 ns) $finish called\n\
         INFO: [SIM-000] 0 error(s), 5 warning(s), 1 info(s)\n",
        warning.repeat(5)
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "missing_key_nested_reads",
            expected,
            &stderr,
            &[],
            args,
        );
    }
}
