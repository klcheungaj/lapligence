//! simb-defects-4: reduced cases of the defects of this batch, one group per
//! defect. The fixture readme derives each expected output and quotes the
//! clauses; every `.out` is the output of an industry-standard simulator
//! except `inline_shortreal_locals.out` and
//! `constant_functions_in_timing_flags.out`, which are derived from the text
//! (the readme says why).
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_defects_4";

#[test]
fn process_real_fixed_arrays_are_activation_storage() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/process_real_arrays.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "process_real_arrays",
            expected,
            "INFO: process_real_arrays.sv:50:5: [SIM-001] (tb @ 7 ns) $finish called\n",
            &[],
            args,
        );
    }
    // Found on the way: a function's static real array lost its initializer.
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/static_real_array_initializers.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "static_real_array_initializers",
            expected,
            "INFO: [SIM-022] simulation ended without $finish (no processes remain) at time 1000\n",
            &[],
            args,
        );
    }
    // Nearest illegal form: a pattern with too few elements.
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_real_array_pattern_count",
        "SLANG-WrongNumberAssignmentPatterns",
        Some("6:28"),
        "requires 3 elements but 2 were provided",
    );
}

#[test]
fn fork_branches_name_activation_arrays() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_4/fork_real_arrays.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "fork_real_arrays",
            expected,
            "INFO: fork_real_arrays.sv:67:5: [SIM-001] (tb @ 21 ns) $finish called\n",
            &[],
            args,
        );
    }
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/fork_descriptor_arrays.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "fork_descriptor_arrays",
            expected,
            "INFO: fork_descriptor_arrays.sv:34:5: [SIM-001] (tb @ 6 ns) $finish called\n",
            &[],
            args,
        );
    }
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_defects_4/fork_array_formals.out");
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "fork_array_formals",
            expected,
            "INFO: fork_array_formals.sv:34:8: [SIM-001] (tb @ 3 ns) $finish called\n",
            &[],
            args,
        );
    }
    // Nearest illegal form: a detached branch naming a `ref` array formal.
    sim_cli::reject_case_with_id(
        SUITE,
        "neg_ref_array_formal_join_none",
        "CODEGEN-002",
        Some("7:7"),
        "refers to `ref` formal `ra` inside a fork-join_any or fork-join_none block",
    );
}

#[test]
fn instance_copies_share_inline_randomize_feeds() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/shared_inline_feeds.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "shared_inline_feeds",
            expected,
            "INFO: shared_inline_feeds.sv:51:9: [SIM-001] (tb @ 20 ns) $finish called\n",
            &[],
            args,
        );
    }
}

#[test]
fn inline_constraints_read_two_state_and_shortreal_locals() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/inline_two_state_locals.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "inline_two_state_locals",
            expected,
            "INFO: inline_two_state_locals.sv:50:5: [SIM-001] (tb @ 1 ns) $finish called\n",
            &[],
            args,
        );
    }
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/inline_shortreal_locals.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "inline_shortreal_locals",
            expected,
            "INFO: inline_shortreal_locals.sv:48:5: [SIM-001] (tb @ 1 ns) $finish called\n",
            &[],
            args,
        );
    }
}

#[test]
fn constant_system_functions_fold_in_initializers_and_timing_flags() {
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/constant_functions_in_initializers.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "constant_functions_in_initializers",
            expected,
            "INFO: constant_functions_in_initializers.sv:43:5: [SIM-001] (tb @ 1 ns) $finish \
             called\n",
            &[],
            args,
        );
    }
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/constant_functions_in_timing_flags.out"
    );
    for args in [
        &["--no-timing-check-messages"][..],
        &["--no-timing-check-messages", "--vpi"][..],
    ] {
        sim_cli::run_case_with_args(
            SUITE,
            "constant_functions_in_timing_flags",
            expected,
            "INFO: constant_functions_in_timing_flags.sv:98:5: [SIM-001] (tb @ 400 ns) $finish \
             called\n",
            &[],
            args,
        );
    }
    // Found on the way: a call in a static real-member structure pattern.
    let expected = include_str!(
        "../fixtures/sim/feature_completion/ki_simb_defects_4/record_initializer_calls.out"
    );
    for args in [&[][..], &["--vpi"][..]] {
        sim_cli::run_case_with_args(
            SUITE,
            "record_initializer_calls",
            expected,
            "INFO: record_initializer_calls.sv:33:5: [SIM-001] (tb @ 0 ps) $finish called\n",
            &[],
            args,
        );
    }
}
