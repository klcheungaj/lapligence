//! Nets driven in parts. The fixtures and their expected results:
//! `tests/fixtures/sim/plain_groups/readme.md`; each runs in both optimizer
//! modes.

use crate::{c_compiler, sim_cli, sim_harness};

const SUITE: &str = "plain_groups";

/// The report of the `$finish` at `line`:`column` of fixture `stem`, at
/// `ns` nanoseconds.
fn finish(stem: &str, line: u32, column: u32, ns: u64) -> String {
    format!("INFO: {stem}.sv:{line}:{column}: [SIM-001] (tb @ {ns} ns) $finish called\n")
}

/// In a model that keeps the VPI catalog (`--vpi`, or a call of a user
/// system task) a net driven in parts is a `vpiNet` with one driver per
/// part, and a value put on it holds until a driver changes, which resolves
/// every bit again (38.34).
#[test]
fn vpi_models_keep_parts_resolved() {
    let directory = sim_harness::TempDir::new("plain-groups-vpi").expect("temporary directory");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim")
        .join(SUITE)
        .join("vpi_values.c");
    let archive = c_compiler::static_archive(&source, directory.path(), "vpi_values", &[])
        .unwrap_or_else(|error| panic!("vpi_values: {error}"));
    let archive = archive.to_string_lossy().into_owned();
    let expected = "tb.bus vpiNet size=8\n  \
                    drivers=2 level=0\n  \
                    value=21 level=0\n  \
                    change at 1: 10100101\n\
                    2 bus=a5 y=5a\n  \
                    change at 2: 00100011\n\
                    3 bus=23 y=dc\n  \
                    change at 3: x01z0011\n\
                    4 bus=x01z0011 y=x10x1100\n";
    for vpi in [false, true] {
        let mut args = vec![
            "--define-system-task",
            "task $slice_check()",
            "--dpi-lib",
            archive.as_str(),
        ];
        if vpi {
            args.push("--vpi");
        }
        sim_cli::run_case_with_args(
            SUITE,
            "vpi_values",
            expected,
            &finish("vpi_values", 22, 5, 4),
            &[],
            &args,
        );
    }
}
