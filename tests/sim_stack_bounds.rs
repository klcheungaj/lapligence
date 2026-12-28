//! Native stack bounds of generated models. Generated code passes packed results and operands
//! through pointers, so a generated function's native frame does not grow with its body. The
//! frame-size probe compiles the model with each GCC/Clang that supports `-fstack-usage` and reads
//! the frame sizes; it skips only when no such compiler exists. The CLI runs execute the same
//! fixtures against independent Python-derived values. Recursive subprograms run as stackless
//! coroutines whose recursive calls use the chain arena, so recursion depth does not use native
//! stack; the deep-recursion fixture is also rerun under a small POSIX stack limit.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
#[cfg(unix)]
use std::time::Duration;

use llg::core::compile::{self, CompileOpts};
use llg::core::db::Db;
use llg::sim;

use crate::sim_cli;
use crate::sim_harness;

const SUITE: &str = "stack_bounds";

/// Fixed bound for a generated function with two packed locals and two
/// packed formals, independent of its body length. Measured frames are about
/// 0.7-1 KiB on x86-64 for GCC 14/Clang 19 at -O0/-O3 (persistence evidence);
/// the bound leaves room for other compilers and targets.
const LONG_BODY_FRAME_BOUND: u64 = 2048;
/// Allowed difference between the 128-statement and one-statement bodies.
/// Before destination passing the difference was about 160 bytes per statement.
const BODY_LENGTH_SLACK: u64 = 96;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/stack_bounds")
        .join(name)
}

fn generate(path: &Path, options: &sim::opt::OptConfig) -> String {
    let compiled = compile::compile_checked(&CompileOpts {
        files: vec![path.to_string_lossy().into_owned()],
        ..Default::default()
    })
    .unwrap_or_else(|error| panic!("compile {}: {error:?}", path.display()));
    let database = Db::from_slang(&compiled.snapshot)
        .unwrap_or_else(|error| panic!("import {}: {error:?}", path.display()));
    sim::codegen::generate_from_db_with_opts(&database, options)
        .unwrap_or_else(|error| panic!("generate {}: {error:?}", path.display()))
        .model_c
}

/// Whether `compiler` exists and accepts `-fstack-usage`.
fn stack_usage_compiler(compiler: &str, scratch: &Path) -> bool {
    let probe = scratch.join(format!("{compiler}-probe.c"));
    if std::fs::write(&probe, "int llg_probe(int x) { return x + 1; }\n").is_err() {
        return false;
    }
    Command::new(compiler)
        .current_dir(scratch)
        .args(["-c", "-fstack-usage", "-o"])
        .arg(scratch.join(format!("{compiler}-probe.o")))
        .arg(&probe)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Compile `model` and return `(function, frame bytes)` rows from `.su`. A
/// Clang selects instructions as generated projects tell it to
/// (`sim::build::CLANG_MODEL_ISEL`).
fn frame_sizes(compiler: &str, level: &str, model: &str, scratch: &Path) -> Vec<(String, u64)> {
    let source = scratch.join("model.c");
    std::fs::write(&source, model).expect("write generated model");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let clang = matches!(
        crate::c_compiler::cmake_compiler_id(compiler),
        Some("Clang" | "AppleClang")
    );
    let output = Command::new(compiler)
        .current_dir(scratch)
        .args(clang.then_some(sim::build::CLANG_MODEL_ISEL))
        // Inlining would fold the measured functions into their caller.
        .args([
            "-std=c11",
            level,
            "-DNDEBUG",
            "-fno-inline",
            "-fstack-usage",
            "-w",
            "-c",
        ])
        .arg(format!("-I{}", root.join("src/sim/rt").display()))
        // Generated with the default value configuration (compact/GMP).
        .arg(format!(
            "-DLLG_SV4_USE_GMP={}",
            llg::sim::value_backend::ValueConfig::default()
                .backend
                .selector()
        ))
        .arg(format!(
            "-DLLG_SV4_GMP_KERNELS={}",
            llg::sim::value_backend::ValueConfig::default()
                .kernel
                .selector()
        ))
        .arg(format!("-I{}", root.join("src/sim/rt").display()))
        .arg("-o")
        .arg(scratch.join("model.o"))
        .arg(&source)
        .output()
        .unwrap_or_else(|error| panic!("start {compiler}: {error}"));
    assert!(
        output.status.success(),
        "{compiler} {level} failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let usage = std::fs::read_to_string(scratch.join("model.su")).expect("read stack usage");
    usage
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let location = fields.next()?;
            let bytes = fields.next()?.parse().ok()?;
            Some((location.rsplit(':').next()?.to_owned(), bytes))
        })
        .collect()
}

fn frame_of(rows: &[(String, u64)], function: &str) -> u64 {
    rows.iter()
        .filter(|(name, _)| name == function || name.starts_with(&format!("{function}.")))
        .map(|(_, bytes)| *bytes)
        .max()
        .unwrap_or_else(|| panic!("no stack usage for {function}: {rows:?}"))
}

#[test]
fn long_function_body_runs() {
    sim_cli::run_case(
        SUITE,
        "long_function_body",
        "short=fffffff8fffffff8fffffff900000009\n\
         long=0000001f0000000b0000000700000079\n",
        "",
        &[],
    );
}

/// `body_long` of `fixture` stays within the fixed bound and no larger than
/// its `body_short`, for each GCC/Clang with `-fstack-usage` at -O0 and -O3,
/// with and without the optimization passes.
fn assert_long_body_frames_bounded(fixture_name: &str) {
    let scratch = sim_harness::TempDir::new("stack-frames").expect("create scratch directory");
    let compilers = ["gcc", "clang"]
        .into_iter()
        .filter(|compiler| stack_usage_compiler(compiler, scratch.path()))
        .collect::<Vec<_>>();
    if compilers.is_empty() {
        eprintln!("SKIP: no GCC/Clang with -fstack-usage available");
        return;
    }
    let path = fixture(fixture_name);
    for (mode, options) in [
        ("default", sim::opt::OptConfig::default()),
        ("no-opt", sim::opt::OptConfig::none()),
    ] {
        let model = generate(&path, &options);
        for compiler in &compilers {
            for level in ["-O0", "-O3"] {
                let rows = frame_sizes(compiler, level, &model, scratch.path());
                let short = frame_of(&rows, "fn_tb_body_short");
                let long = frame_of(&rows, "fn_tb_body_long");
                eprintln!("{compiler} {level} ({mode}): body_short {short} B, body_long {long} B");
                assert!(
                    long <= LONG_BODY_FRAME_BOUND,
                    "{compiler} {level} ({mode}): body_long frame {long} B exceeds {LONG_BODY_FRAME_BOUND} B"
                );
                assert!(
                    long <= short + BODY_LENGTH_SLACK,
                    "{compiler} {level} ({mode}): body_long frame {long} B grows over body_short {short} B"
                );
            }
        }
    }
}

#[test]
fn long_function_body_frame_is_bounded() {
    assert_long_body_frames_bounded("long_function_body.sv");
}

/// Wide values computed on their words: one statement per word operator,
/// comparison and reduction, so no value is live across a call (Clang -O0
/// keeps each such value in a stack slot of its own, per site).
#[test]
fn long_wide_tree_body_frame_is_bounded() {
    assert_long_body_frames_bounded("long_wide_body.sv");
}

/// Narrow values computed natively: a tree's test ORs plain words and makes
/// each test that calls a disjunct of its own, native conditionals, slices
/// and reductions have no call or branch, and the exact path passes a bit
/// select's index as an operand (Clang -O0 keeps every value live across a
/// call or branch in a stack slot of its own, per site).
#[test]
fn long_narrow_tree_body_frame_is_bounded() {
    assert_long_body_frames_bounded("long_narrow_body.sv");
}

/// Values of the narrow fixture from the reference simulator (and an
/// independent model of the known values); the X input runs the exact paths.
#[test]
fn long_narrow_body_runs() {
    sim_cli::run_case(
        SUITE,
        "long_narrow_body",
        "short=73ff4b7a\nlong=4236630f\nshort_xz=xxxxxxxx\n",
        "",
        &[],
    );
}

/// Reference simulator values of the statement-kinds fixture.
#[test]
fn statement_kinds_run() {
    sim_cli::run_case(
        SUITE,
        "statement_kinds",
        "body=435c3570\nbody_xz=xxxxxxxx\ntask=97017adc\ntask_xz=xxxxxxxx\n",
        "",
        &[],
    );
}

/// Allowed frame difference between bodies of 10 and of more sites of
/// `statement_kinds.sv`: register allocation moves optimized frames by a few
/// slots, while one stack slot per site grows them by at least 8 bytes a site.
const SITE_SLACK: u64 = 64;

/// [`SITE_SLACK`] of GCC and Clang at -O3: global CSE keeps more values of
/// a longer body live, which moved GCC's frame of the function by 10 slots
/// (512, 592, 576 and 512 bytes at 10, 100, 300 and 1000 sites with the
/// in-line exact forms of narrow trees; Clang 14's block-local task frame
/// is 120 and 200 bytes at 10 and 100 sites), while one slot per site adds
/// at least 720 bytes between 10 and 100 sites.
const OPTIMIZED_SITE_SLACK: u64 = 128;

/// The subroutine `name_10` of `source`, from `head` (its keywords) to its
/// `tail` line, as `name_<sites>` with its sites repeated cyclically to
/// `sites` lines.
fn repeated_subroutine(source: &str, head: &str, name: &str, tail: &str, sites: usize) -> String {
    let start = source
        .find(&format!("{head}{name}_10("))
        .expect("subroutine head");
    let end = start + source[start..].find(tail).expect("subroutine tail") + tail.len();
    let (prefix, rest) = source[start..end]
        .split_once("        // sites begin\n")
        .expect("sites begin marker");
    let (sites_block, suffix) = rest
        .split_once("        // sites end\n")
        .expect("sites end marker");
    let lines = sites_block.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 10, "{name}_10 has 10 sites");
    let mut subroutine = prefix.replacen(&format!("{name}_10("), &format!("{name}_{sites}("), 1);
    for index in 0..sites {
        subroutine.push_str(lines[index % lines.len()]);
        subroutine.push('\n');
    }
    subroutine.push_str(suffix);
    subroutine
}

/// A design of `statement_kinds.sv`'s function and task at each of
/// `lengths` sites, every one called.
fn statement_kinds_design(lengths: &[usize]) -> String {
    let source = std::fs::read_to_string(fixture("statement_kinds.sv")).expect("read fixture");
    let helper = source
        .find("    function automatic logic [31:0] helper(")
        .expect("helper");
    let helper_end = helper + source[helper..].find("endfunction\n").expect("helper end") + 12;
    let mut design = format!("module tb;\n{}\n", &source[helper..helper_end]);
    let mut calls = String::new();
    for &sites in lengths {
        for (head, name, tail) in [
            ("function automatic logic [31:0] ", "body", "endfunction\n"),
            ("task automatic ", "task", "endtask\n"),
        ] {
            design.push_str("    ");
            design.push_str(&repeated_subroutine(&source, head, name, tail, sites));
        }
        calls.push_str(&format!(
            "        $display(\"%h\", body_{sites}(32'd12345, 32'd7));\n\
             \x20       task_{sites}(32'd54321, 32'd2, o);\n\
             \x20       $display(\"%h\", o);\n"
        ));
    }
    format!("{design}    logic [31:0] o;\n    initial begin\n{calls}    end\nendmodule\n")
}

/// The coroutine frame size the generator estimates for `function`, through
/// the frame type its descriptor names (bodies of one layout share a type).
fn coroutine_frame_estimate(model: &str, function: &str) -> u64 {
    let descriptor = format!("{function}_desc LLG_MAYBE_UNUSED = {{ {function}, ");
    let start = model
        .find(&descriptor)
        .unwrap_or_else(|| panic!("no descriptor for {function}"));
    let frame_type = model[start..]
        .split_once("sizeof(")
        .and_then(|(_, rest)| rest.split_once(')'))
        .expect("descriptor frame size")
        .0;
    let marker = format!("_Static_assert(sizeof({frame_type}) <= ");
    let start = model
        .find(&marker)
        .unwrap_or_else(|| panic!("no frame estimate for {frame_type}"))
        + marker.len();
    let digits = model[start..]
        .bytes()
        .take_while(u8::is_ascii_digit)
        .count();
    model[start..start + digits]
        .parse()
        .expect("frame estimate")
}

/// The frames of `statement_kinds.sv`'s function and task at 10, 100 and
/// 1000 sites in `mode`: the native frame of each GCC/Clang with
/// `-fstack-usage` at -O0, at -O3 for 10 and 100 sites (a 1000-site body
/// takes the optimizers about a minute; the persistence evidence measures
/// it), and the coroutine frame the generator lays out.
fn assert_site_frames_flat(mode: &str, options: &sim::opt::OptConfig) {
    let scratch = sim_harness::TempDir::new("stack-sites").expect("create scratch directory");
    let compilers = ["gcc", "clang"]
        .into_iter()
        .filter(|compiler| stack_usage_compiler(compiler, scratch.path()))
        .collect::<Vec<_>>();
    for (lengths, levels) in [
        (&[10, 100, 1000][..], &["-O0"][..]),
        (&[10, 100][..], &["-O3"][..]),
    ] {
        let path = scratch.path().join("sites.sv");
        std::fs::write(&path, statement_kinds_design(lengths)).expect("write design");
        let model = generate(&path, options);
        let estimate =
            |sites: usize| coroutine_frame_estimate(&model, &format!("fn_tb_task_{sites}"));
        for &sites in &lengths[1..] {
            assert!(
                estimate(sites) <= estimate(10) + SITE_SLACK,
                "{mode}: task_{sites} coroutine frame {} B grows over task_10 {} B",
                estimate(sites),
                estimate(10)
            );
        }
        for compiler in &compilers {
            for level in levels {
                let rows = frame_sizes(compiler, level, &model, scratch.path());
                for function in ["fn_tb_body", "fn_tb_task"] {
                    let frame = |sites: usize| frame_of(&rows, &format!("{function}_{sites}"));
                    let short = frame(10);
                    let slack = if *level == "-O0" {
                        SITE_SLACK
                    } else {
                        OPTIMIZED_SITE_SLACK
                    };
                    for &sites in &lengths[1..] {
                        let long = frame(sites);
                        eprintln!("{compiler} {level} ({mode}): {function} 10 sites {short} B, {sites} sites {long} B");
                        assert!(
                            long <= LONG_BODY_FRAME_BOUND && long <= short + slack,
                            "{compiler} {level} ({mode}): {function}_{sites} frame {long} B grows over {short} B at 10 sites"
                        );
                    }
                }
            }
        }
    }
    if compilers.is_empty() {
        eprintln!("SKIP: no GCC/Clang with -fstack-usage available for native frames");
    }
}

#[test]
fn statement_site_frames_are_flat() {
    assert_site_frames_flat("default", &sim::opt::OptConfig::default());
}

#[test]
fn statement_site_frames_are_flat_without_optimization() {
    assert_site_frames_flat("no-opt", &sim::opt::OptConfig::none());
}

/// Reference simulator values of the block-locals fixture.
#[test]
fn block_locals_run() {
    sim_cli::run_case(
        SUITE,
        "block_locals",
        "task=d4cc9e08 t=2\ntask_xz=xxxxxxxx t=4\n",
        "",
        &[],
    );
}

/// Reference simulator values of the function block-locals fixture.
#[test]
fn function_block_locals_run() {
    sim_cli::run_case(
        SUITE,
        "function_block_locals",
        "func=4c910da4\nfunc_xz=002e0007\ntrace=2\n",
        "",
        &[],
    );
}

/// A block-locals fixture's subroutine whose sites the frame test repeats.
struct BlockLocals {
    fixture: &'static str,
    /// The module items the subroutine uses, before it.
    items: &'static str,
    head: &'static str,
    name: &'static str,
    tail: &'static str,
    /// A coroutine, whose generated frame layout is checked too.
    coroutine: bool,
}

/// `block_locals.sv`'s task: its locals are coroutine frame cells.
const TASK_BLOCK_LOCALS: BlockLocals = BlockLocals {
    fixture: "block_locals.sv",
    items: "",
    head: "task automatic ",
    name: "task",
    tail: "endtask\n",
    coroutine: true,
};

/// `function_block_locals.sv`'s function: its locals are C-stack cells.
const FUNCTION_BLOCK_LOCALS: BlockLocals = BlockLocals {
    fixture: "function_block_locals.sv",
    items: "    int trace[$];\n",
    head: "function automatic logic [31:0] ",
    name: "func",
    tail: "endfunction\n",
    coroutine: false,
};

/// A design of `subroutine` at each of `lengths` sites, every one called.
fn block_locals_design(subroutine: &BlockLocals, lengths: &[usize]) -> String {
    let source = std::fs::read_to_string(fixture(subroutine.fixture)).expect("read fixture");
    let mut design = format!("`timescale 1ns / 1ns\nmodule tb;\n{}", subroutine.items);
    let mut calls = String::new();
    for &sites in lengths {
        design.push_str("    ");
        design.push_str(&repeated_subroutine(
            &source,
            subroutine.head,
            subroutine.name,
            subroutine.tail,
            sites,
        ));
        let name = format!("{}_{sites}", subroutine.name);
        calls.push_str(&if subroutine.coroutine {
            format!("        {name}(32'd54321, o);\n        $display(\"%h\", o);\n")
        } else {
            format!("        $display(\"%h\", {name}(32'd54321));\n")
        });
    }
    format!("{design}    logic [31:0] o;\n    initial begin\n{calls}    end\nendmodule\n")
}

/// The frames of `subroutine` at 10 and 100 sites in `mode`: the coroutine
/// frame the generator lays out and the native frame of each GCC/Clang with
/// `-fstack-usage` at -O0 and -O3. Neither grows with the number of blocks
/// that declare locals: their cells are pooled.
fn assert_block_local_frames_flat(
    subroutine: &BlockLocals,
    mode: &str,
    options: &sim::opt::OptConfig,
) {
    let scratch = sim_harness::TempDir::new("stack-blocks").expect("create scratch directory");
    let compilers = ["gcc", "clang"]
        .into_iter()
        .filter(|compiler| stack_usage_compiler(compiler, scratch.path()))
        .collect::<Vec<_>>();
    let lengths = [10, 100];
    let path = scratch.path().join("blocks.sv");
    std::fs::write(&path, block_locals_design(subroutine, &lengths)).expect("write design");
    let model = generate(&path, options);
    let function = |sites: usize| format!("fn_tb_{}_{sites}", subroutine.name);
    if subroutine.coroutine {
        let estimate = |sites: usize| coroutine_frame_estimate(&model, &function(sites));
        assert!(
            estimate(100) <= estimate(10) + SITE_SLACK,
            "{mode}: {} coroutine frame {} B grows over {} {} B",
            function(100),
            estimate(100),
            function(10),
            estimate(10)
        );
    }
    for compiler in &compilers {
        for level in ["-O0", "-O3"] {
            let rows = frame_sizes(compiler, level, &model, scratch.path());
            let (short, long) = (
                frame_of(&rows, &function(10)),
                frame_of(&rows, &function(100)),
            );
            eprintln!(
                "{compiler} {level} ({mode}): {} 10 sites {short} B, 100 sites {long} B",
                subroutine.name
            );
            let slack = if level == "-O0" {
                SITE_SLACK
            } else {
                OPTIMIZED_SITE_SLACK
            };
            assert!(
                long <= LONG_BODY_FRAME_BOUND && long <= short + slack,
                "{compiler} {level} ({mode}): {} frame {long} B grows over {short} B at 10 sites",
                function(100)
            );
        }
    }
    if compilers.is_empty() {
        eprintln!("SKIP: no GCC/Clang with -fstack-usage available for native frames");
    }
}

#[test]
fn block_local_frames_are_flat() {
    assert_block_local_frames_flat(
        &TASK_BLOCK_LOCALS,
        "default",
        &sim::opt::OptConfig::default(),
    );
}

#[test]
fn block_local_frames_are_flat_without_optimization() {
    assert_block_local_frames_flat(&TASK_BLOCK_LOCALS, "no-opt", &sim::opt::OptConfig::none());
}

/// A function's block automatics beside a form the cell proof does not
/// cover are frame cells pooled across sibling blocks, wide ones with their
/// scope nodes, so its native frame does not grow with its blocks.
#[test]
fn function_block_local_frames_are_flat() {
    assert_block_local_frames_flat(
        &FUNCTION_BLOCK_LOCALS,
        "default",
        &sim::opt::OptConfig::default(),
    );
}

#[test]
fn function_block_local_frames_are_flat_without_optimization() {
    assert_block_local_frames_flat(
        &FUNCTION_BLOCK_LOCALS,
        "no-opt",
        &sim::opt::OptConfig::none(),
    );
}

/// Independent model of `mix` in `deep_recursion.sv`: 64-bit wrapping
/// arithmetic over `n + 1` activations.
fn mix(n: u32, a: u64) -> u64 {
    // (addend or the input `a`, multiplier, shift of `a`) per statement pair.
    const STEPS: [(Option<u64>, u64, u32); 8] = [
        (None, 3, 1),
        (Some(5), 7, 2),
        (None, 11, 3),
        (Some(13), 17, 4),
        (None, 19, 5),
        (Some(23), 29, 6),
        (None, 31, 7),
        (Some(37), 41, 8),
    ];
    let mut b = a;
    for (addend, multiplier, shift) in STEPS {
        b = b.wrapping_add(addend.unwrap_or(a)) ^ b.wrapping_mul(multiplier);
        b = b.wrapping_sub(a >> shift);
    }
    if n == 0 {
        b
    } else {
        mix(n - 1, b).wrapping_add(1)
    }
}

fn deep_recursion_expected() -> String {
    format!(
        "mix={:016x}\neven=1 odd=1\ncalls=250 total={}\nlen=250 half=250.5\nlist={} doubled={}\nvif={}\n",
        mix(250, 0x0123_4567_89ab_cdef),
        (1..=250u32).sum::<u32>(),
        (0..=200u32).sum::<u32>(),
        2 * 200 + (0..200u32).sum::<u32>(),
        7 + 240,
    )
}

#[test]
fn deep_recursion_runs() {
    sim_cli::run_case(SUITE, "deep_recursion", &deep_recursion_expected(), "", &[]);
}

/// Recursion on the chain arena and pointer-passed packed results with the
/// compact backend (portable and GMP kernels),
/// against legacy and the independent expected output.
#[test]
fn stack_bounds_fixtures_match_on_compact_backends() {
    sim_cli::run_case_backend_parity(
        SUITE,
        "deep_recursion",
        &deep_recursion_expected(),
        &[],
        &[],
    );
    sim_cli::run_case_backend_parity(
        SUITE,
        "long_function_body",
        "short=fffffff8fffffff8fffffff900000009\n\
         long=0000001f0000000b0000000700000079\n",
        &[],
        &[],
    );
}

/// Stack limit for rerunning the deep-recursion model. With native C
/// recursion this fixture crashed at `ulimit -s 256`; with arena recursion
/// it runs in 64 KiB (see the stack-bounding evidence).
#[cfg(unix)]
const SMALL_STACK_KIB: &str = "256";

#[cfg(unix)]
#[test]
fn deep_recursion_runs_under_a_small_stack_limit() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let expected = deep_recursion_expected();
    for optimized in [true, false] {
        let directory =
            sim_harness::TempDir::new("stack-recursion").expect("create recursion directory");
        let mut build = Command::new(env!("CARGO_BIN_EXE_llg"));
        build
            .current_dir(directory.path())
            .args(["--top", "tb", "--out-dir", "out"]);
        if !optimized {
            build.arg("--no-opt");
        }
        build.arg(fixture("deep_recursion.sv"));
        let output = sim_harness::run_command(&mut build, Duration::from_secs(180))
            .expect("run llg on the deep-recursion fixture");
        assert!(
            output.status.success(),
            "llg failed (optimized={optimized}): {output:?}"
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);

        let executable = directory.path().join("out/sim/tb/build/bin/sim");
        let output = sim_harness::run_command(
            Command::new("sh")
                .args([
                    "-c",
                    "ulimit -s \"$1\" && exec \"$2\"",
                    "llg-small-stack",
                    SMALL_STACK_KIB,
                ])
                .arg(&executable),
            Duration::from_secs(60),
        )
        .expect("rerun the deep-recursion model");
        assert!(
            output.status.success(),
            "model failed under ulimit -s {SMALL_STACK_KIB} (optimized={optimized}): {output:?}"
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected);
    }
}
