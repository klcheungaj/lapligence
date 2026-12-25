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

/// Parts of 1 to 64 bits that child instances and generate blocks store at
/// their own positions (indexed part selects both ways, bit selects) and
/// constant parts, inside a word or across two, in nets of 8 to 300 bits,
/// with x and z entering and leaving; read through slice views of 5 and 64
/// bits and waiting processes. Every group is plain.
#[test]
fn parts_at_instance_positions_store_their_bits() {
    sim_cli::run_case(
        SUITE,
        "part_drivers",
        "1 w65=xxxxxxxxxxxxxxxxx w8=xxxxxxxx w33=xxxxxxxxx sum8=xx edge65=xxxxx\n\
         1 w300=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx mid=xxxxxxxxxxxxxxxx\n\
         1 w99=xxxxxxxxxxxxxxxxxxxxxxxxx w70=xxxxxxxxxxxxxxxxxx\n\
         2 w65=1ae80664b1f2ae37e w8=10100101 w33=123556789 sum8=23 edge65=11010\n\
         2 w300=78dde6e40f0f1237edcba987654255992d4f0f0edc9c3910c8df0f0edca61c88646f0f0edcb mid=6f87876e530e4432\n\
         2 w99=5f6b72587b95769d3b9345605 w70=335ba115d2f4864703\n\
         3 w65=0Xe80664b1f2ae37e w8=1010x101 w33=xxxx56789 sum8=xx edge65=0x1x0\n\
         3 w300=xxxx00001234zzzzedcba987654255992d4f0f0edc9X3910c8df0f0edca61c88646f0f0edcb mid=6f87876e530e4432\n\
         3 w99=5f6b725X5b95769d3b9345605 w70=zzZba115d2f4864703\n\
         4 w65=0ae80664b1f2ae37e w8=10101101 w33=123656789 sum8=2b edge65=01010\n\
         4 w300=0123456789abcdefedcba987654255992d4f0f0edc9c3910c8df0f0edca61c88646f0f0edcb mid=6f87876e530e4432\n\
         4 w99=5f6b725d1395769d3b9345605 w70=2adba115d2f4864703\n\
         5 w65=0ae80664b1f2ae37e w8=10101101 w33=123656789 sum8=2b edge65=01010\n\
         5 w300=0123456789abcdefedcba987654255992d4f0f0edc9c3910c8df0f0edca61c88646f0f0edcb mid=6f87876e530e4432\n\
         5 w99=5f6b725d1395769d3b9345605 w70=2adba115d2f4864703\n\
         6 w65=1517f99b4e0d51c81 w8=00000000 w33=000100000 sum8=81 edge65=10101\n\
         6 w300=0123456789abcdefxxxxxxxxxxxxxxxxxxxxxxxxxxxc3910c8df0f0edca0000000000000000 mid=6f87876e50000000\n\
         6 w99=20948da2ec6a8962c46cba9fa w70=2adba115d2f48647Xx\n\
         changes w65=4 w300=4\n",
        &finish("part_drivers", 123, 5, 6),
        &[],
    );
    assert_eq!(
        plain_groups("part_drivers", &CodegenOptions::default()),
        (21, 21)
    );
}

/// Nets of 1 to 300 bits that instances and generate blocks drive in parts
/// of 1 to 129 bits: indexed parts that tile the net with the last one
/// leaving it at the top, constant parts whose bounds are instance
/// parameters, `-:` parts from the top and one instance per bit, with known
/// values, x and z entering and leaving, and all ones. A `-:` part that
/// leaves the net at the bottom keeps the net's driver slots.
#[test]
fn parts_of_every_width_store_their_bits() {
    sim_cli::run_case(
        SUITE,
        "part_widths",
        include_str!("fixtures/sim/plain_groups/part_widths.out"),
        &finish("part_widths", 567, 5, 4),
        &[],
    );
    assert_eq!(
        plain_groups("part_widths", &CodegenOptions::default()),
        (87, 104)
    );
}

/// Ascending, offset and negative ranges; constant indices with x or z bits,
/// which write no bit; constant parts, narrow and wide, that leave the net
/// at either end; two-state sources and a two-state output port; the cells
/// of a net array driven in parts, narrow and wide. An indexed part that
/// leaves an instance's net keeps that net's slots.
#[test]
fn parts_of_any_range_store_the_bits_inside_the_net() {
    sim_cli::run_case(
        SUITE,
        "part_ranges",
        "1 a=xxxxxxxxxxxxxxxxxx b=xxxxxxxxxxxxxxxxxxxxxxxxx c=xxxxxxxxx e=xxxxxxxxxx f=xxxxxxxxxx\n\
         1 lo=xxxxxxxx wl=xxxxxxxxxxxxxxxxxxxxxxxxx wh=xxxxxxxxxxxxxxxxxx tw=0000000000000000 tp=00000000\n\
         1 na=xx xx wa=xxxxxxxxxxxxxxxxxx xxxxxxxxxxxxxxxxxx ai=xxxx ad=xxxx xi=xxxxxxxx xp=xxxxxxxx\n\
         2 a=3c25555aaaa1234565 b=0123456785555aaaa12345678 c=000111100 e=9e157b72ea f=ae11365778\n\
         2 lo=11001111 wl=9e2a5555aaaa12345678a9555 wh=2a848d159e2a5555aa tw=0100000011000011 tp=01111000\n\
         2 na=78 56 wa=2a5555aaaa12345678 278a95556aaa848d15 ai=7857 ad=dc5e xi=01111000 xp=01010110\n\
         3 a=ZXZ5555aXaa1234X65 b=01234X6ZX5555aXaa1234X6ZX c=000x11z00 e=ZX157b72eX f=ae1136X7XX\n\
         3 lo=1100z11x wl=ZX2Z5555aXaa1234X6ZXZ9555 wh=2a848d1XZX2Z5555aX tw=0x00000011000011 tp=00110000\n\
         3 na=ZX X6 wa=2Z5555aXaa1234X6ZX 2ZXZ95556aXa848d1X ai=xxxx ad=dc5e xi=0z11x000 xp=01x10110\n\
         4 a=XXXaaaa5X55edcbX9a b=1edcbX9XXaaaa5X55edcbX9XX c=111x00x11 e=XXea848d1X f=51eec9X8XX\n\
         4 lo=0011x00x wl=XXdXaaaa5X55edcbX9XXX6aaa wh=157b72eXXXdXaaaa5X tw=0000x10000111100 tp=10000111\n\
         4 na=XX X9 wa=1Xaaaa5X55edcbX9XX 1XXX6aaa95X57b72eX ai=xxxx ad=23a1 xi=1x00x111 xp=10x01001\n\
         5 a=3fffffffffffffffff b=1ffffffffffffffffffffffff c=111111111 e=ffc0000000 f=fbfcfdfeff\n\
         5 lo=11111111 wl=fffffffffffffffffffffffff wh=3fffffffffffffffff tw=0000000000000000 tp=11111111\n\
         5 na=ff ff wa=3fffffffffffffffff 3fffffffffffffffff ai=ff00 ad=0000 xi=11111111 xp=11111111\n",
        &finish("part_ranges", 95, 5, 5),
        &[],
    );
    assert_eq!(
        plain_groups("part_ranges", &CodegenOptions::default()),
        (18, 20)
    );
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
