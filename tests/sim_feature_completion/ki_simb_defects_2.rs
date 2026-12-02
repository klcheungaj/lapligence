//! simb-defects-2: reduced cases of defects found while running a user
//! design, one group per defect. The fixture readme derives each expected
//! output and quotes the clauses; every `.out` is the output of an
//! industry-standard simulator.
use super::sim_cli;
use super::sim_harness;

const SUITE: &str = "feature_completion/ki_simb_defects_2";

/// The step-limit variables a host could pass on to the run.
const STEP_LIMITS: [&str; 3] = [
    "LLG_PROCESS_STEP_LIMIT",
    "LLG_ZERO_LOOP_LIMIT",
    "LLG_NONCONVERGENCE_LIMIT",
];

#[test]
fn long_zero_time_computations_run_to_completion() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_2/long_zero_time_computation.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        for &optimized in sim_harness::optimizer_modes() {
            let output = sim_cli::invoke_with_env(
                SUITE,
                "long_zero_time_computation",
                optimized,
                args,
                &[],
                &STEP_LIMITS,
            );
            let seen = sim_cli::observed_output(&output);
            assert_eq!(
                output.status.code(),
                Some(0),
                "{args:?} {optimized}: {seen}"
            );
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                expected,
                "{args:?} {optimized}: {seen}"
            );
        }
    }
    // Nearest variant: a process step limit that the run sets still stops
    // the computation that exceeds it.
    sim_cli::reject_case_with_env(
        SUITE,
        "long_zero_time_computation",
        "u_t.build` at time 3 (process step limit 1000000)",
        &[("LLG_PROCESS_STEP_LIMIT", "1000000")],
        &["LLG_ZERO_LOOP_LIMIT", "LLG_NONCONVERGENCE_LIMIT"],
    );
}

#[test]
fn drivers_released_together_leave_no_intermediate_value() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_2/released_drivers.out");
    let finish = "INFO: released_drivers.sv:61:9: [SIM-001] (tb @ 83 ns) $finish called\n";
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(SUITE, "released_drivers", expected, finish, &[], args);
    }
}
