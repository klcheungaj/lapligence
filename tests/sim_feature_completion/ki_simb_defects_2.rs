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

const ENDED_AT_1: &str =
    "INFO: [SIM-022] simulation ended without $finish (no processes remain) at time 1\n";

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
fn constant_system_functions_select_continuous_targets_and_operands() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_2/constant_selects.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "constant_selects",
            expected,
            "INFO: constant_selects.sv:43:9: [SIM-001] (tb @ 1 ns) $finish called\n",
            &[],
            args,
        );
        sim_cli::run_case_with_args(
            SUITE,
            "constant_select_pattern",
            expected,
            "INFO: constant_select_pattern.sv:45:9: [SIM-001] (tb @ 1 ns) $finish called\n",
            &[],
            args,
        );
    }
    assert_eq!(multi_driver_lines("constant_selects"), Vec::<String>::new());
    // Nearest variants: folded selects of one variable that overlap are two
    // continuous assignments to bit 3; a net select whose constant index has
    // unknown bits is rejected as unsupported, naming the cause.
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_overlapping_variable_selects",
        "CODEGEN-002",
        Some("10:12"),
        "semantic error: multiple continuous assignments to variable storage `tb.v[0 +: 4]`",
    );
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_unknown_constant_net_select",
        "CODEGEN-001",
        Some("13:12"),
        "continuous assignment to a resolved net in `tb` selects through a constant index or \
         bound with unknown bits or wider than 128 bits, which is not supported",
    );
}

#[test]
fn disjoint_constant_selects_are_one_driver_each() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_2/disjoint_selects.out");
    sim_cli::run_case(SUITE, "disjoint_selects", expected, ENDED_AT_1, &[]);
    assert_eq!(multi_driver_lines("disjoint_selects"), Vec::<String>::new());
    // Nearest variant: parameter selects of one net that overlap in bit 3
    // keep the warning, and the net resolves both drivers there.
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_2/overlapping_net_selects.out"
    );
    sim_cli::run_case(SUITE, "overlapping_net_selects", expected, ENDED_AT_1, &[]);
    assert_eq!(
        multi_driver_lines("overlapping_net_selects"),
        [
            "overlapping_net_selects.sv:7:16: [LINT-005] signal `n` in `tb` has 3 drivers \
          (multi-driver)"
        ]
    );
}
