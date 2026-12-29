//! simb-fanout: member readers marked from rank rings and fanouts that carry
//! their first reader, and plain net parts stored without a window, give
//! readers, waiters and value-change callbacks what they saw before. Every
//! `.out` is the output of an industry-standard simulator on the same source;
//! the fixture readme says what each source exercises.
use super::sim_cli;

const SUITE: &str = "feature_completion/ki_simb_fanout";

fn finish(stem: &str, finish_line: u32, finish_time: u32) -> String {
    format!("INFO: {stem}.sv:{finish_line}:5: [SIM-001] (tb @ {finish_time} ns) $finish called\n")
}

/// The default run names its fixture literally (the fixture integrity check
/// reads it); this adds the unoptimized and VPI catalog modes.
fn other_modes(stem: &str, expected: &str, stderr: &str) {
    sim_cli::run_case_with_args(SUITE, stem, expected, stderr, &[], &["--no-opt"]);
    sim_cli::run_case_with_args(SUITE, stem, expected, stderr, &[], &["--vpi"]);
}

/// A net driven in two constant parts by one continuous assignment each,
/// read whole, in part and across both parts.
#[test]
fn net_driven_in_two_constant_parts() {
    let expected = include_str!("../fixtures/sim/feature_completion/ki_simb_fanout/net_parts.out");
    let stderr = finish("net_parts", 30, 8);
    sim_cli::run_case(SUITE, "net_parts", expected, &stderr, &[]);
    other_modes("net_parts", expected, &stderr);
}

/// Parts and bits of nets driven by loop generate iterations at the
/// positions their genvar fixes.
#[test]
fn net_parts_driven_by_generate_iterations() {
    let expected = include_str!("../fixtures/sim/feature_completion/ki_simb_fanout/net_slices.out");
    let stderr = finish("net_slices", 28, 7);
    sim_cli::run_case(SUITE, "net_slices", expected, &stderr, &[]);
    other_modes("net_slices", expected, &stderr);
}

/// Nets with several drivers on some bits keep their resolution beside the
/// bits driven once.
#[test]
fn nets_with_several_drivers_keep_resolution() {
    let expected =
        include_str!("../fixtures/sim/feature_completion/ki_simb_fanout/net_resolved.out");
    let stderr = finish("net_resolved", 30, 6);
    sim_cli::run_case(SUITE, "net_resolved", expected, &stderr, &[]);
    other_modes("net_resolved", expected, &stderr);
}

/// A value-change callback registered between two writes of a turn on a
/// signal that continuous assignments read whole and in part.
#[test]
fn value_change_callback_beside_static_readers() {
    let directory =
        super::sim_harness::TempDir::new("simb-fanout-vpi").expect("temporary directory");
    let vpi = super::sim_041::static_archive(SUITE, &directory, "reader_vpi", &[]);
    sim_cli::run_case_with_args(
        SUITE,
        "reader_vpi",
        include_str!("../fixtures/sim/feature_completion/ki_simb_fanout/reader_vpi.out"),
        "INFO: reader_vpi.sv:23:5: [SIM-001] (tb @ 7 ns) $finish called\n",
        &[],
        &[
            "--vpi",
            "--dpi-lib",
            &vpi,
            "--define-system-task",
            "task $watch_s()",
        ],
    );
}
