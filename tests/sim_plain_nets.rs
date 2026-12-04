//! Single-driver nets as plain storage (F8) and selected readers that a
//! publication outside their bits does not wake. A net whose only driver is
//! one strong, undelayed continuous assignment to the whole net keeps no
//! resolved group (`src/sim/codegen/lowering/collection/nets/plain_nets.rs`);
//! the runtime skips the selected dependencies outside the bits a
//! publication changed (`publish_span_t`,
//! `src/sim/rt/scheduler/dependencies.c`). Every output is that of resolved
//! nets and of comparing every selection. The fixtures and their expected
//! results: `tests/fixtures/sim/plain_nets/readme.md`; each runs in both
//! optimizer modes.

use llg::core::compile::{compile_checked, CompileOpts};
use llg::core::db::Db;
use llg::sim::{
    codegen::{generate_from_db_with_codegen_options, CodegenOptions},
    opt::OptConfig,
};

use crate::{c_compiler, sim_cli, sim_harness, vcd};

const SUITE: &str = "plain_nets";

/// The resolved net groups (`llg_net_t` records) of the model of `stem`
/// generated with `options`, in both optimizer modes (they must agree).
fn net_groups(stem: &str, options: &CodegenOptions) -> usize {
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
        model
            .lines()
            .filter_map(|line| line.strip_prefix("static llg_net_t "))
            .map(|names| names.split(',').count())
            .sum::<usize>()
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

fn default_groups(stem: &str) -> usize {
    net_groups(stem, &CodegenOptions::default())
}

/// A single driver gives the net its value, z included; the merged input
/// port and the child's output show it, and `===` sees the z. The net, the
/// vector net declaration assignment and the child's output are plain.
#[test]
fn single_driver_gives_the_net_its_value_including_z() {
    sim_cli::run_case(
        SUITE,
        "z_driver",
        "1 w=z o=z u.i=z v=zz10 z=1\n\
         1 change w=1\n\
         2 w=1 o=1 u.i=1 v=1101 z=0\n\
         2 change w=x\n\
         3 w=x o=x u.i=x v=xx01 z=0\n\
         3 change w=z\n\
         4 w=z o=z u.i=z v=zz10 z=1\n\
         5 w=z o=z u.i=z v=zz01 z=1\n",
        &finish("z_driver", 28, 5, 5),
        &[],
    );
    assert_eq!(default_groups("z_driver"), 0);
}

/// A model that keeps the VPI catalog, and one generated with
/// `--wave-deltas`, keeps every net resolved: the net, the vector net and
/// the child's output.
#[test]
fn vpi_catalog_and_wave_deltas_keep_resolved_nets() {
    let vpi = CodegenOptions {
        vpi: true,
        ..CodegenOptions::default()
    };
    assert_eq!(net_groups("z_driver", &vpi), 3);
    let deltas = CodegenOptions {
        waveform: Some(llg::sim::codegen::WaveformOptions {
            file: "w.vcd".to_owned(),
            depth: 0,
        }),
        wave_deltas: true,
        ..CodegenOptions::default()
    };
    assert_eq!(net_groups("z_driver", &deltas), 3);
}

/// A plain net is dumped as the net it is declared as, with each value its
/// driver gives it.
#[test]
fn waveforms_dump_plain_nets_as_nets() {
    for &optimized in sim_harness::optimizer_modes() {
        let (directory, output) =
            sim_cli::run_case_keeping_dir(SUITE, "z_driver", optimized, &["--wave", "w.vcd"], &[]);
        let label = format!("z_driver, optimized={optimized}");
        assert!(output.status.success(), "{label}: {output:?}");
        let text = std::fs::read_to_string(directory.path().join("w.vcd"))
            .unwrap_or_else(|error| panic!("{label}: w.vcd: {error}"));
        let dump = vcd::parse(&text).unwrap_or_else(|error| panic!("{label}: {error}"));
        assert_eq!(dump.var("tb.w").kind, "wire", "{label}");
        assert_eq!(dump.var("tb.v").kind, "wire", "{label}");
        let unit = |values: &[(u64, &str)]| {
            values
                .iter()
                .map(|(time, value)| (time * 1000, (*value).to_owned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            dump.step_values("tb.w"),
            unit(&[(0, "z"), (1, "1"), (2, "x"), (3, "z")]),
            "{label}"
        );
        assert_eq!(
            dump.step_values("tb.v"),
            unit(&[
                (0, "zz10"),
                (1, "1101"),
                (2, "xx01"),
                (3, "zz10"),
                (4, "zz01")
            ]),
            "{label}"
        );
    }
}

/// A forced net (`f`), and a net whose merged input port is forced (`s`),
/// keep their groups; released, each takes its driver's value at once
/// (10.6.2). `p` and the child's output are plain.
#[test]
fn forced_nets_keep_their_groups() {
    sim_cli::run_case(
        SUITE,
        "forced",
        "forced f=1 p=0 u.i=1 so=0\n\
         driven f=1 p=1 u.i=1 so=0\n\
         held f=1 p=0 u.i=1 so=0\n\
         released f=0 p=0 u.i=0\n\
         after f=0 p=0 u.i=0 so=1\n",
        &finish("forced", 30, 5, 5),
        &[],
    );
    assert_eq!(default_groups("forced"), 2);
}

/// Nets read with `%v` (`s`, `c`) keep their groups and show their driver's
/// strength; `plain` is plain.
#[test]
fn strength_readers_keep_resolved_nets() {
    sim_cli::run_case(
        SUITE,
        "strength_reader",
        "St0 HiZ 0\nSt1 St1 1\nStX StX x\n",
        &finish("strength_reader", 20, 5, 3),
        &[],
    );
    assert_eq!(default_groups("strength_reader"), 2);
}

/// A second driver anywhere keeps the net resolved: a child's output port
/// (`w`), an assignment in another instance (`h`), a gate (`g`) and a switch
/// (`t1`, `t2`); `single` and the child's output are plain.
#[test]
fn second_drivers_keep_resolved_nets() {
    sim_cli::run_case(
        SUITE,
        "other_drivers",
        "1 w=0 h=0 g=0 t1=0 t2=0 single=0\n\
         3 w=x h=0 g=x t1=0 t2=0 single=0\n\
         4 w=1 h=x g=1 t1=1 t2=1 single=1\n",
        &finish("other_drivers", 39, 5, 4),
        &[],
    );
    assert_eq!(default_groups("other_drivers"), 5);
}

/// A constant driver with z bits (`w`, `v`) keeps the group, whose z bits
/// start z (T0-D4), so the process waiting on the z net never wakes; `k`
/// is plain.
#[test]
fn constant_z_drivers_keep_resolved_nets() {
    sim_cli::run_case(
        SUITE,
        "constant_z",
        "w=z v=10zz k=0\n",
        &finish("constant_z", 14, 5, 1),
        &[],
    );
    assert_eq!(default_groups("constant_z"), 2);
}

/// Delays, strengths, partial drivers and other net kinds keep their groups
/// (ten nets, `hi` and `lo` each its own); the `tri` net `u` is plain.
#[test]
fn delays_strengths_selects_and_kinds_keep_resolved_nets() {
    sim_cli::run_case(
        SUITE,
        "kinds",
        "2 d1=0 d2=0 wk=We0 part=zz01 hi=00 lo=z0 p0=0 p1=0 s0=0 wa=0 u=0\n\
         2+ d1=0 d2=0\n\
         4 d1=1 d2=1 wk=We1 part=zz10 hi=11 lo=z1 p0=1 p1=1 s0=0 wa=1 u=1\n\
         5 p0=0 p1=1 wa=z\n",
        &finish("kinds", 37, 5, 5),
        &[],
    );
    assert_eq!(default_groups("kinds"), 10);
}

/// With a VPI application the net stays a `vpiNet` (`vpiWire`) with its
/// continuous assignment as driver and load, and a put holds until the
/// driver changes (38.34): generated with `--vpi`, and without it, where
/// the call of a user system task keeps the catalog.
#[test]
fn vpi_sees_single_driver_nets_as_nets() {
    let directory = sim_harness::TempDir::new("plain-nets-vpi").expect("temporary directory");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim")
        .join(SUITE)
        .join("vpi_net.c");
    let archive = c_compiler::static_archive(&source, directory.path(), "vpi_net", &[])
        .unwrap_or_else(|error| panic!("vpi_net: {error}"));
    let archive = archive.to_string_lossy().into_owned();
    let expected = "tb.w vpiNet nettype=1 size=1\n  \
                    vpiDriver level=0: vpiContAssign@6\n  \
                    vpiLoad level=0: vpiContAssign@8\n  \
                    value=1 level=0\n  \
                    put value=0 level=0\n\
                    1 w=0\n\
                    2 w=0 y=1\n\
                    3 w=x y=x\n";
    for vpi in [false, true] {
        let mut args = vec![
            "--define-system-task",
            "task $plain_check()",
            "--dpi-lib",
            archive.as_str(),
        ];
        if vpi {
            args.push("--vpi");
        }
        sim_cli::run_case_with_args(
            SUITE,
            "vpi_net",
            expected,
            &finish("vpi_net", 16, 5, 3),
            &[],
            &args,
        );
    }
}

/// Bits stored without notification (A20-D7) differ from those a process
/// last read: a later ordinary write of other bits of the element (a sparse
/// memory cell, which waits name directly) still runs the process.
#[test]
fn selected_readers_see_bits_stored_without_notification() {
    let directory = sim_harness::TempDir::new("plain-nets-quiet").expect("temporary directory");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim")
        .join(SUITE)
        .join("quiet_element.c");
    let archive = c_compiler::static_archive(&source, directory.path(), "quiet_element", &[])
        .unwrap_or_else(|error| panic!("quiet_element: {error}"));
    let archive = archive.to_string_lossy().into_owned();
    sim_cli::run_case_with_args(
        SUITE,
        "quiet_element",
        "put level=0
2 mem[5]=30
2 comb mem[5][7:4]=3
3 mem[5]=31
",
        &finish("quiet_element", 17, 5, 3),
        &[],
        &[
            "--define-system-task",
            "task $quiet_put()",
            "--dpi-lib",
            archive.as_str(),
        ],
    );
}

/// A process sensitive to some bits of a vector runs when one of them
/// changes and stays asleep when only other bits change: at 1 (bit 4), 7
/// (bits 3:0 of `r`), 9 (bit 100), 10 (bits 63:0) and 12 (bit 66) no
/// process runs.
#[test]
fn selected_readers_wake_only_for_their_bits() {
    sim_cli::run_case(
        SUITE,
        "selected_readers",
        "2 comb v[3:0]=0011\n\
         3 event v[7:6]=01\n\
         4 comb v[3:0]=0z11\n\
         5 comb v[3:0]=0x11\n\
         6 event v[7:6]=x1\n\
         8 comb r[65:64]=01 r[129]=0\n\
         11 comb r[65:64]=01 r[129]=x\n",
        &finish("selected_readers", 28, 8, 13),
        &[],
    );
    assert_eq!(default_groups("selected_readers"), 0);
}
