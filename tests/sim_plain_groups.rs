//! Nets driven in parts whose every bit has one strong, undelayed driver
//! (plain groups): the net keeps its `llg_net_t`, views and readers, but
//! has no driver slot, and each driver stores its bits into the resolved
//! value (`src/sim/codegen/lowering/plain_groups.rs`). Every output is that
//! of resolved nets. The fixtures and their expected results:
//! `tests/fixtures/sim/plain_groups/readme.md`; each runs in both optimizer
//! modes.

use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::{
    codegen::{generate_from_db_with_codegen_options, CodegenOptions},
    opt::OptConfig,
};

use crate::{c_compiler, sim_cli, sim_harness, vcd};

const SUITE: &str = "plain_groups";

/// The nets of the model of `stem` generated with `options` that have no
/// driver slot (plain groups), and all its nets, in both optimizer modes
/// (they must agree). A net's driver count is the eighth field of its
/// `llg_net_shapes` row.
fn plain_groups(stem: &str, options: &CodegenOptions) -> (usize, usize) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim")
        .join(SUITE)
        .join(format!("{stem}.sv"));
    let compiled = compile_checked(&CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        ..Default::default()
    })
    .unwrap_or_else(|error| panic!("{stem}: {error:?}"));
    let db = Db::from_slang(&compiled.snapshot).expect("owned database");
    let counts = [OptConfig::default(), OptConfig::none()].map(|optimization| {
        let model = generate_from_db_with_codegen_options(
            &db,
            &CodegenOptions {
                optimization,
                ..options.clone()
            },
        )
        .unwrap_or_else(|error| panic!("{stem}: {error}"))
        .model_c;
        let table = |start: &str| -> Vec<String> {
            model
                .split_once(start)
                .and_then(|(_, rest)| rest.split_once("\n};"))
                .map(|(rows, _)| {
                    rows.lines()
                        .map(str::trim)
                        .filter(|row| row.starts_with('{'))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        let drivers = table("llg_net_shapes[")
            .iter()
            .map(|row| {
                row.trim_matches(|c| c == '{' || c == '}' || c == ',')
                    .split(',')
                    .nth(7)
                    .and_then(|field| field.trim().parse::<u32>().ok())
                    .unwrap_or_else(|| panic!("{stem}: shape row {row}"))
            })
            .collect::<Vec<_>>();
        let nets = table("llg_net_storage[] = {")
            .iter()
            .map(|row| {
                let shape = row
                    .rsplit_once(", ")
                    .and_then(|(_, shape)| shape.trim_end_matches(" },").strip_suffix('u'))
                    .and_then(|shape| shape.parse::<usize>().ok())
                    .unwrap_or_else(|| panic!("{stem}: storage row {row}"));
                drivers[shape]
            })
            .collect::<Vec<_>>();
        (
            nets.iter().filter(|drivers| **drivers == 0).count(),
            nets.len(),
        )
    });
    assert_eq!(
        counts[0], counts[1],
        "{stem}: groups differ by optimizer mode"
    );
    counts[0]
}

/// The report of the `$finish` at `line`:`column` of fixture `stem`, at
/// `ns` nanoseconds.
fn finish(stem: &str, line: u32, column: u32, ns: u64) -> String {
    format!("INFO: {stem}.sv:{line}:{column}: [SIM-001] (tb @ {ns} ns) $finish called\n")
}

/// Disjoint parts from assignments, child outputs, a generate loop and
/// gates, a part turned off, and readers through views and waits: the
/// values of resolved nets, and every group of the design is plain.
#[test]
fn parts_give_their_net_the_values_of_resolved_nets() {
    sim_cli::run_case(
        SUITE,
        "slices",
        "1 slices=xxxxxxxx ported=xxxxxxxx reversed=xxxxxxxx gated=xx released=xxxx sum=xx passed=xx\n\
         2 slices=01010000 ported=11111111 reversed=00000000 gated=00 released=0000 sum=4f passed=01\n\
         3 slices=00001100 ported=10100011 reversed=00111010 gated=00 released=1100 sum=af passed=00\n\
         4 slices=1x0x01x1 ported=0x1x10x0 reversed=1x10z0x1 gated=1x released=01x1 sum=xx passed=0x\n\
         5 slices=1x0x01x1 ported=0x1x10x0 reversed=1x10z0x1 gated=1x released=01zz sum=xx passed=0x\n\
         6 slices=10101111 ported=00000000 reversed=11111111 gated=01 released=11xx sum=af passed=10\n\
         7 slices=01011111 ported=11110000 reversed=11110000 gated=01 released=1111 sum=4f passed=01\n\
         changes slices=5 released=6\n",
        &finish("slices", 71, 5, 7),
        &[],
    );
    assert_eq!(plain_groups("slices", &CodegenOptions::default()), (7, 7));
}

/// Two drivers of the same bits, a strength reader, a forced and released
/// part and a weak driver keep their resolution; the net beside them is
/// plain.
#[test]
fn shared_bits_strengths_and_forces_keep_resolution() {
    sim_cli::run_case(
        SUITE,
        "kept",
        "1 a drives bus=0011 shown=HiZ/HiZ/St1/St1 forced=0111 soft=0111 plain=0111\n\
         2 b drives bus=0101 shown=St0/St1/St1/St1 forced=0111 soft=0111 plain=0111\n\
         3 both bus=0xx1 shown=St0/St1/St1/St1 forced=0111 soft=0111 plain=0111\n\
         4 forced bus=0xx1 shown=St0/St1/St1/St1 forced=00z1 soft=0111 plain=0111\n\
         5 inputs while forced bus=1xx0 shown=St1/St0/St0/St0 forced=10z1 soft=1000 plain=1000\n\
         6 one bit released bus=1xx0 shown=St1/St0/St0/St0 forced=10z1 soft=1000 plain=1000\n\
         7 released bus=1xx0 shown=St1/St0/St0/St0 forced=1000 soft=1000 plain=1000\n\
         8 unknown enable bus=xxxx shown=StX/StX/St0/St0 forced=1000 soft=1000 plain=1000\n",
        &finish("kept", 57, 5, 8),
        &[],
    );
    assert_eq!(plain_groups("kept", &CodegenOptions::default()), (1, 5));
}

/// A model that keeps the VPI catalog (`--vpi`, or a call of a user system
/// task) keeps every net resolved: a net driven in parts is a `vpiNet` with
/// one driver per part, and a value put on it holds until a driver changes,
/// which resolves every bit again (38.34).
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
    let vpi = CodegenOptions {
        vpi: true,
        ..CodegenOptions::default()
    };
    // The catalog keeps the ports apart too, so the model has more nets.
    let (plain, nets) = plain_groups("slices", &vpi);
    assert_eq!(plain, 0, "{nets} nets");
}

/// A plain group and the child port that reads part of it are dumped as the
/// nets they are declared as, with each value their drivers give them, and
/// `$monitor` reports every change.
#[test]
fn waveforms_and_monitors_show_plain_groups() {
    let monitor = "0 bus=00000000 u.i=0000 inv=1111\n\
                   1 bus=00000101 u.i=0001 inv=1110\n\
                   2 bus=zzzz0101 u.i=zz01 inv=xx10\n\
                   3 bus=zzzzxxxx u.i=zzxx inv=xxxx\n\
                   4 bus=0011xxxx u.i=11xx inv=00xx\n";
    for &optimized in sim_harness::optimizer_modes() {
        let (directory, output) =
            sim_cli::run_case_keeping_dir(SUITE, "waves", optimized, &["--wave-tasks"], &[]);
        let label = format!("waves, optimized={optimized}");
        assert!(output.status.success(), "{label}: {output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), monitor, "{label}");
        let text = std::fs::read_to_string(directory.path().join("w.vcd"))
            .unwrap_or_else(|error| panic!("{label}: w.vcd: {error}"));
        let dump = vcd::parse(&text).unwrap_or_else(|error| panic!("{label}: {error}"));
        assert_eq!(dump.var("tb.bus").kind, "wire", "{label}");
        // The dump's unit is the design's 1 ns.
        let unit = |values: &[(u64, &str)]| {
            values
                .iter()
                .map(|(time, value)| (*time, (*value).to_owned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            dump.step_values("tb.bus"),
            unit(&[
                (0, "00000000"),
                (1, "00000101"),
                (2, "zzzz0101"),
                (3, "zzzzxxxx"),
                (4, "0011xxxx"),
            ]),
            "{label}"
        );
        assert_eq!(
            dump.step_values("tb.u.i"),
            unit(&[
                (0, "0000"),
                (1, "0001"),
                (2, "zz01"),
                (3, "zzxx"),
                (4, "11xx")
            ]),
            "{label}"
        );
    }
    assert_eq!(plain_groups("waves", &CodegenOptions::default()), (2, 2));
}
