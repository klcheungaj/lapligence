//! Checked-in simulator fixtures for repeated wait-free processes and
//! controlled zero-time nonconvergence.

use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use crate::sim_harness;

fn invoke(fixture: &str, optimized: bool, env: &[(&str, &str)]) -> Output {
    let directory = sim_harness::TempDir::new(fixture).expect("CLI test directory");
    invoke_in(directory.path(), fixture, optimized, env)
}

/// [`invoke`] with `directory` as the working directory, which keeps the
/// model `llg` builds below it.
fn invoke_in(directory: &Path, fixture: &str, optimized: bool, env: &[(&str, &str)]) -> Output {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/nonconvergence")
        .join(format!("{fixture}.sv"));
    assert!(source.is_file(), "missing fixture: {}", source.display());
    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command.current_dir(directory).args(["--top", "tb"]);
    if !optimized {
        command.arg("--no-opt");
    }
    for name in [
        "LLG_ZERO_LOOP_LIMIT",
        "LLG_PROCESS_STEP_LIMIT",
        "LLG_NONCONVERGENCE_LIMIT",
    ] {
        command.env_remove(name);
    }
    command.envs(env.iter().copied());
    command.arg(source);
    sim_harness::run_command(&mut command, Duration::from_secs(180))
        .unwrap_or_else(|error| panic!("nonconvergence/{fixture}, optimized={optimized}: {error}"))
}

fn assert_success(fixture: &str, expected: &[u8]) {
    assert!(
        llg::sim::build::cmake_available(),
        "CLI tests require CMake"
    );
    for optimized in [false, true] {
        let output = invoke(fixture, optimized, &[]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "{fixture}, optimized={optimized}: {stderr}"
        );
        assert_eq!(
            output.stdout, expected,
            "{fixture}, optimized={optimized}: {stderr}"
        );
        assert!(
            stderr
                .lines()
                .all(crate::sim_harness::is_compile_report_line),
            "{stderr}"
        );
    }
}

#[test]
fn finite_zero_time_loop_completes_in_both_modes() {
    assert_success("finite_zero_time_loop", b"finite=200000\n");
}

#[test]
fn wait_free_always_reports_source_bearing_nonconvergence() {
    assert!(
        llg::sim::build::cmake_available(),
        "CLI tests require CMake"
    );
    for optimized in [false, true] {
        let output = invoke(
            "wait_free_always",
            optimized,
            &[("LLG_PROCESS_STEP_LIMIT", "8")],
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(output.stdout.is_empty(), "unexpected stdout: {output:?}");
        assert!(
            stderr.contains("nonconvergent zero-time execution"),
            "missing nonconvergence diagnostic: {stderr}"
        );
        assert!(
            stderr.contains("wait_free_always.sv"),
            "diagnostic lacks source location: {stderr}"
        );
    }
}

#[test]
fn always_comb_and_latch_keep_time_zero_behavior() {
    assert_success(
        "always_kinds_time_zero",
        b"initial comb=1 latch=0\nupdated comb=0 latch=0\n",
    );
}

#[test]
fn budget_limit_boundary_and_configuration_are_checked() {
    assert!(
        llg::sim::build::cmake_available(),
        "CLI tests require CMake"
    );
    for optimized in [false, true] {
        let exact = invoke(
            "finite_zero_time_loop",
            optimized,
            &[("LLG_PROCESS_STEP_LIMIT", "200000")],
        );
        assert!(exact.status.success(), "exact boundary failed: {exact:?}");
        assert_eq!(exact.stdout, b"finite=200000\n");

        let below = invoke(
            "finite_zero_time_loop",
            optimized,
            &[("LLG_PROCESS_STEP_LIMIT", "199999")],
        );
        let below_stderr = String::from_utf8_lossy(&below.stderr);
        assert_eq!(below.status.code(), Some(1), "{below_stderr}");
        assert!(
            below_stderr.contains("nonconvergent zero-time execution"),
            "missing boundary diagnostic: {below_stderr}"
        );

        let above = invoke(
            "finite_zero_time_loop",
            optimized,
            &[("LLG_PROCESS_STEP_LIMIT", "200001")],
        );
        assert!(above.status.success(), "above boundary failed: {above:?}");
        assert_eq!(above.stdout, b"finite=200000\n");

        for (name, value) in [
            ("LLG_PROCESS_STEP_LIMIT", "0"),
            ("LLG_PROCESS_STEP_LIMIT", "18446744073709551616"),
            ("LLG_PROCESS_STEP_LIMIT", "not-a-number"),
            ("LLG_ZERO_LOOP_LIMIT", "0"),
            ("LLG_ZERO_LOOP_LIMIT", "18446744073709551616"),
            ("LLG_ZERO_LOOP_LIMIT", "not-a-number"),
        ] {
            let invalid = invoke("finite_zero_time_loop", optimized, &[(name, value)]);
            let invalid_stderr = String::from_utf8_lossy(&invalid.stderr);
            assert_eq!(
                invalid.status.code(),
                Some(1),
                "{name}={value}: {invalid_stderr}"
            );
            assert!(
                invalid_stderr.contains(&format!("invalid {name}")),
                "{name}={value}: missing config diagnostic: {invalid_stderr}"
            );
        }

        let shared = invoke(
            "finite_zero_time_loop",
            optimized,
            &[("LLG_ZERO_LOOP_LIMIT", "200000")],
        );
        assert!(
            shared.status.success(),
            "shared scheduler/process limit failed: {:?}",
            String::from_utf8_lossy(&shared.stderr)
        );

        let alias = invoke(
            "finite_zero_time_loop",
            optimized,
            &[("LLG_NONCONVERGENCE_LIMIT", "200000")],
        );
        assert!(alias.status.success(), "limit alias failed: {alias:?}");
        assert_eq!(alias.stdout, b"finite=200000\n");

        let invalid_alias = invoke(
            "finite_zero_time_loop",
            optimized,
            &[("LLG_NONCONVERGENCE_LIMIT", "0")],
        );
        let invalid_alias_stderr = String::from_utf8_lossy(&invalid_alias.stderr);
        assert_eq!(
            invalid_alias.status.code(),
            Some(1),
            "{invalid_alias_stderr}"
        );
        assert!(
            invalid_alias_stderr.contains("invalid LLG_NONCONVERGENCE_LIMIT"),
            "missing alias config diagnostic: {invalid_alias_stderr}"
        );
    }
}

#[test]
fn region_pass_budget_has_below_at_and_above_boundaries() {
    assert!(
        llg::sim::build::cmake_available(),
        "CLI tests require CMake"
    );
    for optimized in [false, true] {
        for (limit, success) in [("1", false), ("2", true), ("3", true)] {
            let output = invoke(
                "region_pass_boundary",
                optimized,
                &[
                    ("LLG_ZERO_LOOP_LIMIT", limit),
                    ("LLG_PROCESS_STEP_LIMIT", "100"),
                ],
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            if success {
                assert!(output.status.success(), "limit {limit}: {stderr}");
                assert_eq!(output.stdout, b"PASS region passes\n");
                assert!(
                    sim_harness::strip_lint_reports(&output.stderr).is_empty(),
                    "limit {limit}: {stderr}"
                );
            } else {
                assert_eq!(output.status.code(), Some(1), "limit {limit}: {stderr}");
                assert!(output.stdout.is_empty(), "limit {limit}: {output:?}");
                assert!(stderr.contains("scheduler pass limit 1"), "{stderr}");
            }
        }
    }
}

/// Where `step_limit_sources` stops under a process step limit: the limit,
/// the lines it printed before, the process the diagnostic names and the
/// time. A member turn charges eight loop steps and one for its end (six
/// turns at 10 ns), an iteration of `spin` eight loop steps and one for its
/// back-edge (eight at 20 ns), and the loops of `sum_to` and of the process
/// 150 steps each at 30 ns. So 26 stops at the end of the third turn, 62 at
/// the back-edge of the seventh iteration, 130 in `sum_to` and 200 in the
/// process loop.
const STEP_LIMIT_STOPS: [(&str, usize, &str, u32); 4] = [
    ("26", 6, "tb.always", 10),
    ("62", 26, "tb.always", 20),
    ("130", 28, "tb.sum_to", 30),
    ("200", 29, "tb", 30),
];

/// A limit far above every count of `step_limit_sources`.
const UNREACHED_LIMIT: &str = "1000000";

/// Each source of the process step limit, set to `limit`: the variable, its
/// alias, the scheduler limit alone, and each pair where one of them wins.
fn step_limit_sources(limit: &str) -> [Vec<(&'static str, &str)>; 6] {
    [
        vec![("LLG_PROCESS_STEP_LIMIT", limit)],
        vec![("LLG_NONCONVERGENCE_LIMIT", limit)],
        vec![("LLG_ZERO_LOOP_LIMIT", limit)],
        vec![
            ("LLG_PROCESS_STEP_LIMIT", limit),
            ("LLG_ZERO_LOOP_LIMIT", UNREACHED_LIMIT),
        ],
        vec![
            ("LLG_PROCESS_STEP_LIMIT", limit),
            ("LLG_NONCONVERGENCE_LIMIT", UNREACHED_LIMIT),
        ],
        vec![
            ("LLG_NONCONVERGENCE_LIMIT", limit),
            ("LLG_ZERO_LOOP_LIMIT", UNREACHED_LIMIT),
        ],
    ]
}

#[test]
fn every_step_limit_source_stops_the_same_process_at_the_same_step() {
    assert!(
        llg::sim::build::cmake_available(),
        "CLI tests require CMake"
    );
    let expected = include_str!("fixtures/sim/nonconvergence/step_limit_sources.out");
    let lines: Vec<&str> = expected.split_inclusive('\n').collect();
    for &optimized in sim_harness::optimizer_modes() {
        let directory =
            sim_harness::TempDir::new("step_limit_sources").expect("CLI test directory");
        let built = invoke_in(directory.path(), "step_limit_sources", optimized, &[]);
        let label = format!("step_limit_sources, optimized={optimized}");
        assert!(
            built.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&built.stdout), expected, "{label}");
        let model = directory.path().join("build/sim/tb");
        let source = std::fs::read_to_string(model.join("model.c")).expect("generated model");
        assert!(
            source.contains("llg_domain_join_"),
            "{label}: the clocked process must be a clock domain member"
        );
        let executable = model
            .join("build/bin")
            .join(format!("sim{}", std::env::consts::EXE_SUFFIX));
        let run = |env: &[(&str, &str)]| {
            let mut command = Command::new(&executable);
            command.current_dir(directory.path());
            for name in [
                "LLG_ZERO_LOOP_LIMIT",
                "LLG_PROCESS_STEP_LIMIT",
                "LLG_NONCONVERGENCE_LIMIT",
            ] {
                command.env_remove(name);
            }
            command.envs(env.iter().copied());
            sim_harness::run_command(&mut command, Duration::from_secs(60))
                .unwrap_or_else(|error| panic!("{label}, {env:?}: {error}"))
        };
        for (limit, printed, process, time) in STEP_LIMIT_STOPS {
            for env in step_limit_sources(limit) {
                let output = run(&env);
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert_eq!(output.status.code(), Some(1), "{label}, {env:?}: {stderr}");
                assert_eq!(
                    String::from_utf8_lossy(&output.stdout),
                    lines[..printed].concat(),
                    "{label}, {env:?}: {stderr}"
                );
                let diagnostic = format!(
                    "nonconvergent zero-time execution in process `{process}` at time {time} (process step limit {limit})"
                );
                assert!(
                    stderr.contains(&diagnostic),
                    "{label}, {env:?}: missing `{diagnostic}`: {stderr}"
                );
            }
            // The process variable wins over the scheduler limit, which then
            // bounds only region passes.
            let env = [
                ("LLG_PROCESS_STEP_LIMIT", UNREACHED_LIMIT),
                ("LLG_ZERO_LOOP_LIMIT", limit),
            ];
            let output = run(&env);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(output.status.success(), "{label}, {env:?}: {stderr}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                expected,
                "{label}, {env:?}"
            );
        }
    }
}
