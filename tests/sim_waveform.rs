//! End-to-end VCD/FST waveform tests.
//!
//! These cases exercise the complete Slang -> semantic IR -> execution IR -> CMake
//! pipeline.  The runtime's lower-level self-test separately validates queue
//! wraparound and reopens FST output with GTKWave's official reader.

use crate::sim_harness;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::{Barrier, Mutex};
use std::time::Duration;

use llg::core::compile;
use llg::sim;

static CWD_LOCK: Mutex<()> = Mutex::new(());
/// The `llg` option that runs the design's `$dump*` tasks, which do nothing
/// by default (decision S47-D16).
const DUMP_TASKS: &str = "--wave-tasks";

fn run_waveform(
    sv: &str,
    tag: &str,
) -> Result<(sim_harness::TempDir, String, Vec<String>), String> {
    run_waveform_with_opts(sv, tag, &sim::opt::OptConfig::default())
}

fn run_waveform_with_opts(
    sv: &str,
    tag: &str,
    opts: &sim::opt::OptConfig,
) -> Result<(sim_harness::TempDir, String, Vec<String>), String> {
    let dir = sim_harness::TempDir::new(tag)?;
    let src = dir.path().join("tb.sv");
    std::fs::write(&src, sv).map_err(|error| format!("write source: {error}"))?;

    let (stderr, warnings) = sim_harness::with_cwd(dir.path(), || {
        let output = compile::compile_checked(&compile::CompileOpts {
            files: vec![src.to_string_lossy().into_owned()],
            top: Some("tb".to_string()),
            ..Default::default()
        })
        .map_err(|error| format!("compile: {error}"))?;
        let db = llg::core::db::Db::from_slang(&output.snapshot)
            .map_err(|error| format!("db: {error}"))?;
        let value_config = sim::value_backend::ValueConfig::from_env()?;
        let generated = sim::codegen::generate_from_db_with_codegen_options(
            &db,
            &sim::codegen::CodegenOptions {
                optimization: *opts,
                value_config,
                wave_tasks: true,
                ..Default::default()
            },
        )
        .map_err(|error| format!("codegen: {error}"))?;
        if !generated.model_c.contains("#define LLG_WAVEFORM 1") {
            return Err("waveform controls did not enable generated runtime support".to_string());
        }
        let exe = sim::build::build_model_cmake_with_opts(
            dir.path(),
            &[("model.c", generated.model_c.as_str())],
            &sim::build::CmakeBuildOpts {
                value_config,
                ..Default::default()
            },
        )
        .map_err(|error| format!("cmake: {error}"))?;
        let process = sim_harness::run_command(
            Command::new(&exe).current_dir(dir.path()),
            Duration::from_secs(60),
        )?;
        if !process.status.success() {
            return Err(format!(
                "simulator exited with {:?}: {}",
                process.status,
                String::from_utf8_lossy(&process.stderr)
            ));
        }
        Ok((
            String::from_utf8_lossy(&process.stderr).into_owned(),
            sim_harness::warning_texts(&generated.warnings),
        ))
    })?;
    Ok((dir, stderr, warnings))
}

fn run_checked_in_fixture(
    fixture: &str,
    optimized: bool,
) -> Result<(sim_harness::TempDir, std::process::Output), String> {
    run_checked_in_fixture_with_files(fixture, optimized, &[])
}

/// Like [`run_checked_in_fixture`], after writing `files` into the run's CWD.
fn run_checked_in_fixture_with_files(
    fixture: &str,
    optimized: bool,
    files: &[(&str, &str)],
) -> Result<(sim_harness::TempDir, std::process::Output), String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/waveform")
        .join(format!("{fixture}.sv"));
    if !source.is_file() {
        return Err(format!("missing waveform fixture {}", source.display()));
    }
    let dir = sim_harness::TempDir::new(&format!("waveform-{fixture}"))?;
    for (name, contents) in files {
        std::fs::write(dir.path().join(name), contents)
            .map_err(|error| format!("write {name}: {error}"))?;
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .current_dir(dir.path())
        .args(["--top", "tb", DUMP_TASKS]);
    if !optimized {
        command.arg("--no-opt");
    }
    command.arg(source);
    let output = sim_harness::run_command(&mut command, Duration::from_secs(180))
        .map_err(|error| format!("run {fixture}: {error}"))?;
    Ok((dir, output))
}

fn read_fixture_vcd(fixture: &str, optimized: bool) -> (sim_harness::TempDir, String) {
    let (dir, output) = run_checked_in_fixture(fixture, optimized)
        .unwrap_or_else(|error| panic!("{fixture}, optimized={optimized}: {error}"));
    assert!(
        output.status.success(),
        "{fixture}, optimized={optimized}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "{fixture}, optimized={optimized} wrote stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    let runtime_diagnostics = diagnostics
        .lines()
        .filter(|line| !crate::sim_harness::is_compile_report_line(line))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        runtime_diagnostics.is_empty(),
        "{fixture}, optimized={optimized} wrote runtime diagnostics: {runtime_diagnostics}"
    );
    let path = dir.path().join("trace.vcd");
    let vcd = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    if let Err(error) = crate::vcd::parse(&vcd) {
        panic!("{fixture}, optimized={optimized}: malformed VCD: {error}\n{vcd}");
    }
    (dir, vcd)
}

fn vcd_declarations(vcd: &str) -> BTreeMap<String, (String, String, String)> {
    let mut scopes: Vec<&str> = Vec::new();
    let mut declarations = BTreeMap::new();
    for line in vcd.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["$scope", "module", name, "$end"] => scopes.push(name),
            ["$upscope", "$end"] => {
                scopes.pop().expect("VCD upscope without matching scope");
            }
            ["$var", kind, width, id, name, "$end"] => {
                let path = if scopes.is_empty() {
                    (*name).to_owned()
                } else {
                    format!("{}.{}", scopes.join("."), name)
                };
                declarations.insert(
                    path,
                    ((*kind).to_owned(), (*width).to_owned(), (*id).to_owned()),
                );
            }
            _ => {}
        }
    }
    assert!(scopes.is_empty(), "VCD hierarchy was not balanced");
    declarations
}

fn assert_vcd_names(vcd: &str, expected: &[&str]) -> BTreeMap<String, (String, String, String)> {
    let declarations = vcd_declarations(vcd);
    let actual: Vec<&str> = declarations.keys().map(String::as_str).collect();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected, "unexpected VCD catalog: {vcd}");
    declarations
}

#[test]
fn vcd_records_controls_four_state_real_and_final_changes() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"`timescale 1ns/1ps
module wave_child;
    reg \a.b ;
    initial \a.b = 1'b0;
endmodule

module tb;
    reg [3:0] value;
    real analog;
    reg \a@b ;
    wave_child u();

    initial begin
        $dumpfile("trace.vcd");
        value = 4'bxxxx;
        analog = 1.25;
        \a@b = 1'b1;
        $dumpvars(0, tb);
        $dumpvars(0, tb);
        $dumplimit(1000000);
        #1 value = 4'b10z1;
        analog = 2.5;
        #1 $dumpoff;
        value = 4'b0110;
        #1 $dumpon;
        value = 4'b1100;
        #1 $dumpall;
        $dumpflush;
        #1 $finish(0);
    end

    final begin
        value = 4'b0011;
    end
endmodule
"#;

    let (dir, stderr, warnings) =
        run_waveform(sv, "vcd_controls").expect("VCD simulation should run");
    assert!(stderr.is_empty(), "unexpected simulator stderr: {stderr}");
    assert!(
        warnings.is_empty(),
        "explicit dump selection should not emit a filtering warning: {warnings:?}"
    );
    let vcd = std::fs::read_to_string(dir.path().join("trace.vcd")).expect("read generated VCD");

    assert!(vcd.contains("$timescale 1ps $end"));
    assert!(vcd.contains("$date\n  reproducible build\n$end"));
    assert_eq!(vcd.matches("$scope module tb $end").count(), 1);
    assert!(vcd.contains(" analog $end"));
    assert!(vcd.contains(" value $end"));
    assert!(vcd.contains("a$2Eb $end"));
    assert!(vcd.contains("a$40b $end"));
    assert!(
        !vcd.contains("$scope module a $end"),
        "a dot inside an escaped identifier must not create a false scope"
    );
    assert!(vcd.contains("$dumpvars\n"));
    assert!(vcd.contains("$dumpoff\n"));
    assert!(vcd.contains("$dumpon\n"));
    assert!(vcd.contains("$dumpall\n"));
    assert!(vcd.contains("#1000\n"));
    assert!(
        vcd.contains("#5000\n"),
        "final change must retain the scheduler end time"
    );
    assert!(vcd.contains("b10z1 "));
    assert!(vcd.contains("b0011 "), "final-block value must be dumped");
    assert!(vcd.contains("r2.5 "));
}

#[test]
fn vcd_dumpvars_selection_uses_depth_names_and_declared_indices_in_both_modes() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"`timescale 1ns/1ps
module child;
    reg child_value;
    initial child_value = 1'b1;
endmodule

module tb;
    reg [3:0] selected;
    reg [3:0] omitted;
    reg [7:0] memory [3:2];
    child u();

    initial begin
        $dumpfile("trace.vcd");
        selected = 4'h1;
        omitted = 4'h2;
        memory[3] = 8'ha3;
        memory[2] = 8'ha2;
        $dumpvars(1, tb);
        #1 selected = 4'hf;
        #1 $dumpflush;
        #1 $finish(0);
    end
endmodule
"#;

    for (optimized, opts) in [
        (true, sim::opt::OptConfig::default()),
        (false, sim::opt::OptConfig::none()),
    ] {
        let tag = if optimized {
            "vcd_dumpvars_depth_opt"
        } else {
            "vcd_dumpvars_depth_no_opt"
        };
        let (dir, stderr, warnings) =
            run_waveform_with_opts(sv, tag, &opts).expect("selected VCD simulation should run");
        assert!(stderr.is_empty(), "unexpected simulator stderr: {stderr}");
        assert!(
            warnings.is_empty(),
            "unexpected lowering warnings: {warnings:?}"
        );
        let vcd = std::fs::read_to_string(dir.path().join("trace.vcd")).expect("read selected VCD");
        assert!(
            vcd.contains(" selected $end"),
            "selected signal missing: {vcd}"
        );
        assert!(
            vcd.contains(" omitted $end"),
            "direct signal missing: {vcd}"
        );
        assert!(
            vcd.contains("memory$5B3$5D $end"),
            "declared index 3 missing: {vcd}"
        );
        assert!(
            vcd.contains("memory$5B2$5D $end"),
            "declared index 2 missing: {vcd}"
        );
        assert!(
            !vcd.contains("$scope module u $end") && !vcd.contains(" child_value $end"),
            "finite depth must exclude the child hierarchy: {vcd}"
        );
    }
}

#[test]
fn vcd_dumpvars_named_storage_excludes_unselected_catalog_entries() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();
    let sv = r#"`timescale 1ns/1ps
module tb;
    reg [3:0] selected;
    reg [3:0] omitted;
    initial begin
        $dumpfile("trace.vcd");
        selected = 4'h1;
        omitted = 4'h2;
        $dumpvars(0, tb.selected);
        #1 selected = 4'he;
        #1 $dumpflush;
        #1 $finish(0);
    end
endmodule
"#;

    for (optimized, opts) in [
        (true, sim::opt::OptConfig::default()),
        (false, sim::opt::OptConfig::none()),
    ] {
        let tag = if optimized {
            "vcd_dumpvars_named_opt"
        } else {
            "vcd_dumpvars_named_no_opt"
        };
        let (dir, stderr, warnings) =
            run_waveform_with_opts(sv, tag, &opts).expect("named VCD simulation should run");
        assert!(stderr.is_empty(), "unexpected simulator stderr: {stderr}");
        assert!(
            warnings.is_empty(),
            "unexpected lowering warnings: {warnings:?}"
        );
        let vcd = std::fs::read_to_string(dir.path().join("trace.vcd")).expect("read named VCD");
        assert!(
            vcd.contains(" selected $end"),
            "named signal missing: {vcd}"
        );
        assert!(
            !vcd.contains(" omitted $end"),
            "unselected signal was dumped: {vcd}"
        );
    }
}

#[test]
fn checked_in_vcd_dumpvars_finite_depth_has_an_exact_catalog() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let (_dir, vcd) = read_fixture_vcd("depth", optimized);
        let declarations = assert_vcd_names(
            &vcd,
            &[
                "tb.memory$5B2$5D",
                "tb.memory$5B3$5D",
                "tb.omitted",
                "tb.selected",
            ],
        );
        assert_eq!(declarations["tb.selected"].0, "wire");
        assert_eq!(declarations["tb.selected"].1, "4");
        assert!(
            !vcd.contains("child_value $end") && !vcd.contains("leaf_value $end"),
            "finite depth leaked a descendant: {vcd}"
        );
        assert!(
            !vcd.contains("$scope module child $end"),
            "finite depth leaked a child scope: {vcd}"
        );
        assert!(
            vcd.contains("b10100011 "),
            "memory[3] initial value missing"
        );
        assert!(
            vcd.contains("b10100010 "),
            "memory[2] initial value missing"
        );
    }
}

#[test]
fn checked_in_vcd_dumpvars_unlimited_preserves_identities_and_types() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let (_dir, vcd) = read_fixture_vcd("unlimited", optimized);
        let declarations = assert_vcd_names(
            &vcd,
            &[
                "tb.a$24b",
                "tb.a$2Db",
                "tb.a$2Eb",
                "tb.a_b",
                "tb.analog",
                "tb.memory$5B2$5D",
                "tb.memory$5B3$5D",
                "tb.sampled",
                "tb.u.child_value",
                "tb.hier$2Edot.child_value",
            ],
        );
        assert_eq!(declarations["tb.analog"].0, "real");
        assert_eq!(declarations["tb.sampled"].0, "real");
        assert_eq!(declarations["tb.analog"].1, "64");
        assert_eq!(declarations["tb.sampled"].1, "64");
        assert!(vcd.contains("$scope module hier$2Edot $end"));
        assert_eq!(vcd.matches("$scope module hier$2Edot $end").count(), 1);
        assert!(vcd.contains("r2.5 "), "real value change missing: {vcd}");
        assert!(vcd.contains("b10100011 "), "array[3] value missing: {vcd}");
        assert!(vcd.contains("b10100010 "), "array[2] value missing: {vcd}");
    }
}

/// Runs a waveform fixture with `--define` arguments and returns its VCD text.
fn read_fixture_vcd_with_defines(
    fixture: &str,
    optimized: bool,
    defines: &[&str],
) -> (sim_harness::TempDir, String) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/waveform")
        .join(format!("{fixture}.sv"));
    let dir = sim_harness::TempDir::new(&format!("waveform-{fixture}"))
        .unwrap_or_else(|error| panic!("{fixture}: {error}"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .current_dir(dir.path())
        .args(["--top", "tb", DUMP_TASKS]);
    for define in defines {
        command.args(["--define", define]);
    }
    if !optimized {
        command.arg("--no-opt");
    }
    command.arg(source);
    let output = sim_harness::run_command(&mut command, Duration::from_secs(180))
        .unwrap_or_else(|error| panic!("run {fixture}: {error}"));
    assert!(
        output.status.success(),
        "{fixture}, optimized={optimized}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    assert!(
        diagnostics
            .lines()
            .all(crate::sim_harness::is_compile_report_line),
        "{fixture}, optimized={optimized} wrote runtime diagnostics: {diagnostics}"
    );
    let vcd = std::fs::read_to_string(dir.path().join("trace.vcd")).expect("read generated VCD");
    if let Err(error) = crate::vcd::parse(&vcd) {
        panic!("{fixture}, optimized={optimized}: malformed VCD: {error}");
    }
    (dir, vcd)
}

#[test]
fn checked_in_vcd_wide_vectors_dump_full_width_value_changes() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let widths = [4095usize, 4096, 4097, 65536];
    for optimized in [true, false] {
        let (_dir, vcd) = read_fixture_vcd_with_defines("wide", optimized, &[]);
        let declarations = vcd_declarations(&vcd);
        // The record is `b<bits> <id>`; the oracle builds the bit text by hand.
        let zeros = |width: usize| "0".repeat(width);
        let ones = |width: usize| "1".repeat(width);
        let mixed = |width: usize| format!("z{}x", "1".repeat(width - 2));
        let mut records = Vec::new();
        for line in vcd.lines() {
            if let Some(rest) = line.strip_prefix('b') {
                let (bits, id) = rest.split_once(' ').expect("vector record has an id");
                records.push((id.to_owned(), bits.to_owned()));
            }
        }
        for width in widths {
            let name = format!("tb.w{width}");
            let (kind, declared_width, id) = declarations
                .get(&name)
                .unwrap_or_else(|| panic!("{name} missing from catalog"));
            assert_eq!(
                (kind.as_str(), declared_width.as_str()),
                ("wire", width.to_string().as_str())
            );
            let expected = [zeros(width), ones(width), mixed(width)];
            let actual: Vec<&String> = records
                .iter()
                .filter(|(record_id, _)| record_id == id)
                .map(|(_, bits)| bits)
                .collect();
            assert_eq!(
                actual.len(),
                expected.len(),
                "{name}, optimized={optimized}: wrong number of value changes"
            );
            for (index, (got, want)) in actual.iter().zip(&expected).enumerate() {
                assert!(
                    got.as_str() == want.as_str(),
                    "{name}, optimized={optimized}: value change {index} differs \
                     (got {} bits, want {} bits)",
                    got.len(),
                    want.len()
                );
            }
        }
        assert!(vcd.contains("#1000\n") && vcd.contains("#2000\n"));
        assert!(vcd.ends_with('\n'));
    }
}

#[test]
fn checked_in_vcd_byte_limit_applies_to_whole_wide_records() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let (_dir, full) = read_fixture_vcd_with_defines("wide_limit", optimized, &[]);
        // Offsets of the three 65536-bit records in the unlimited output.
        let mut record_ends = Vec::new();
        let mut record_starts = Vec::new();
        let mut offset = 0usize;
        for line in full.split_inclusive('\n') {
            if line.starts_with('b') && line.len() > 65536 {
                record_starts.push(offset);
                record_ends.push(offset + line.len());
            }
            offset += line.len();
        }
        assert_eq!(
            record_ends.len(),
            3,
            "unlimited output: {} bytes",
            full.len()
        );

        // When a record no longer fits, the dump stops and a comment says
        // so (IEEE 1364-2001 18.1.5); the comment may pass the limit.
        const STOPPED: &str = "$comment\n  dump limit reached\n$end\n";

        // A limit exactly at the end of the second record keeps it whole and
        // drops everything after it.
        let exact = record_ends[1];
        let define = format!("LIMIT={exact}");
        let (_dir, limited) = read_fixture_vcd_with_defines("wide_limit", optimized, &[&define]);
        assert_eq!(
            limited,
            format!("{}{STOPPED}", &full[..exact]),
            "exact-fit limit"
        );
        crate::vcd::parse(&limited).expect("limited VCD stays well-formed");

        // One byte less rejects the whole second record, not a prefix of it.
        let define = format!("LIMIT={}", exact - 1);
        let (_dir, limited) = read_fixture_vcd_with_defines("wide_limit", optimized, &[&define]);
        assert_eq!(
            limited,
            format!("{}{STOPPED}", &full[..record_starts[1]]),
            "partial record kept"
        );
        crate::vcd::parse(&limited).expect("limited VCD stays well-formed");
    }
}

#[test]
fn checked_in_vcd_dumpvars_named_selection_is_lossless() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let (_dir, vcd) = read_fixture_vcd("named", optimized);
        let declarations = assert_vcd_names(
            &vcd,
            &["tb.memory$5B2$5D", "tb.memory$5B3$5D", "tb.selected"],
        );
        assert_eq!(declarations["tb.selected"].1, "4");
        assert_eq!(declarations["tb.memory$5B3$5D"].1, "8");
        assert!(
            !vcd.contains(" omitted $end"),
            "unselected scalar leaked: {vcd}"
        );
        assert!(
            vcd.contains("b10100011 "),
            "selected array element missing: {vcd}"
        );
    }
}

#[test]
fn checked_in_vcd_dumpvars_aliases_share_a_value_identity() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let (_dir, vcd) = read_fixture_vcd("aliases", optimized);
        let declarations = assert_vcd_names(&vcd, &["tb.child.value", "tb.value"]);
        assert_eq!(
            declarations["tb.child.value"].2, declarations["tb.value"].2,
            "reference aliases must use one VCD identifier: {vcd}"
        );
        assert!(vcd.contains("b0011 "), "initial alias value missing: {vcd}");
        assert!(vcd.contains("b1100 "), "child alias value missing: {vcd}");
    }
}

#[test]
fn vcd_records_true_net_alias_values_in_both_optimizer_modes() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let (_dir, vcd) = read_fixture_vcd("true_net_alias", optimized);
        let declarations = assert_vcd_names(&vcd, &["tb.a", "tb.b"]);
        assert_eq!(declarations["tb.a"].1, "1");
        assert_eq!(declarations["tb.b"].1, "1");
        for name in ["tb.a", "tb.b"] {
            let id = &declarations[name].2;
            assert!(
                vcd.contains(&format!("1{id}")),
                "true-net alias value for {name} missing: {vcd}"
            );
        }
    }
}

#[test]
fn checked_in_vcd_controls_are_identical_in_both_optimizer_modes() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let (_dir, vcd) = read_fixture_vcd("controls", optimized);
        assert!(vcd.contains("$timescale 1ps $end"));
        assert!(vcd.contains("$date\n  reproducible build\n$end"));
        assert_eq!(vcd.matches("$scope module tb $end").count(), 1);
        assert!(vcd.contains("$dumpvars\n"));
        assert!(vcd.contains("$dumpoff\n"));
        assert!(vcd.contains("$dumpon\n"));
        assert!(vcd.contains("$dumpall\n"));
        assert!(vcd.contains("#1000\n"));
        assert!(vcd.contains("#5000\n"));
        assert!(vcd.contains("b10z1 "));
        assert!(vcd.contains("b0011 "));
        assert!(vcd.contains("r2.5 "));
    }
}

#[test]
fn fst_is_written_by_the_generated_model() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let _guard = CWD_LOCK.lock().unwrap();

    for optimized in [true, false] {
        let (dir, output) = run_checked_in_fixture("fst", optimized)
            .unwrap_or_else(|error| panic!("fst, optimized={optimized}: {error}"));
        assert!(
            output.status.success(),
            "fst, optimized={optimized}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.stdout.is_empty(),
            "fst, optimized={optimized} wrote stdout: {}",
            String::from_utf8_lossy(&output.stdout),
        );
        let diagnostics = String::from_utf8_lossy(&output.stderr);
        let runtime_diagnostics = diagnostics
            .lines()
            .filter(|line| !crate::sim_harness::is_compile_report_line(line))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            runtime_diagnostics.is_empty(),
            "fst, optimized={optimized} wrote runtime diagnostics: {runtime_diagnostics}"
        );
        let metadata =
            std::fs::metadata(dir.path().join("trace.fst")).expect("generated FST metadata");
        assert!(
            metadata.len() > 64,
            "generated FST should contain hierarchy and values"
        );

        for (name, source) in llg::sim::rt::waveform_sources() {
            let path = dir.path().join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .unwrap_or_else(|error| panic!("create FST reader source directory: {error}"));
            }
            std::fs::write(&path, source)
                .unwrap_or_else(|error| panic!("write FST reader source {name}: {error}"));
        }

        validate_generated_fst(dir.path())
            .expect("official FST reader should validate generated contents");
    }
}

#[cfg(not(windows))]
fn validate_generated_fst(dir: &std::path::Path) -> Result<(), String> {
    let probe = r#"#include "fstapi.h"
#include <stdint.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    void* reader = fstReaderOpen("trace.fst");
    if (!reader) return 2;
    int saw_tb = 0;
    int saw_value = 0;
    fstHandle value_handle = 0;
    struct fstHier* item;
    while ((item = fstReaderIterateHier(reader)) != NULL) {
        if (item->htyp == FST_HT_SCOPE && strcmp(item->u.scope.name, "tb") == 0)
            saw_tb = 1;
        if (item->htyp == FST_HT_VAR && strcmp(item->u.var.name, "value") == 0) {
            saw_value = 1;
            value_handle = item->u.var.handle;
        }
    }
    char at_10[32];
    char at_20[32];
    if (!value_handle ||
        !fstReaderGetValueFromHandleAtTime(reader, 10, value_handle, at_10) ||
        !fstReaderGetValueFromHandleAtTime(reader, 20, value_handle, at_20)) {
        fstReaderClose(reader);
        return 3;
    }
    int valid = saw_tb && saw_value && fstReaderGetVarCount(reader) == 1 &&
                fstReaderGetEndTime(reader) == 30 &&
                strcmp(fstReaderGetDateString(reader), "reproducible build") == 0 &&
                strcmp(at_10, "10100101") == 0 &&
                strcmp(at_20, "01011010") == 0;
    fstReaderClose(reader);
    return valid ? 0 : 4;
}
"#;
    let probe_path = dir.join("fst_probe.c");
    std::fs::write(&probe_path, probe).map_err(|error| format!("write FST probe: {error}"))?;
    let compiler = std::env::var("LLG_CC")
        .or_else(|_| std::env::var("CC"))
        .unwrap_or_else(|_| "cc".to_string());
    let executable = dir.join("fst_probe");
    // Link the bundled zlib exactly as generated waveform runtimes do.
    let zlib_sources = llg::sim::rt::waveform_sources()
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| name.starts_with("zlib/") && name.ends_with(".c"));
    let compile = sim_harness::run_command(
        Command::new(&compiler)
            .current_dir(dir)
            .args([
                "-std=c11",
                "-DFST_CONFIG_INCLUDE=\"fst_config.h\"",
                "-DZ_PREFIX",
                "-DZ_HAVE_UNISTD_H",
                "-I.",
                "-Izlib",
                "fst_probe.c",
                "fstapi.c",
                "fastlz.c",
                "lz4.c",
            ])
            .args(zlib_sources)
            .args(["-lm", "-o"])
            .arg(&executable),
        Duration::from_secs(60),
    )
    .map_err(|error| format!("run FST reader compiler `{compiler}`: {error}"))?;
    if !compile.status.success() {
        return Err(format!(
            "compile FST reader probe: {}",
            String::from_utf8_lossy(&compile.stderr)
        ));
    }
    let output = sim_harness::run_command(
        Command::new(&executable).current_dir(dir),
        Duration::from_secs(60),
    )
    .map_err(|error| format!("run FST reader probe: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "FST reader rejected hierarchy/timed values with {:?}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn validate_generated_fst(_dir: &std::path::Path) -> Result<(), String> {
    // The broader generated-model toolchain is not yet validated under native
    // Windows. The portable runtime self-test exercises the reader there once
    // that CI lane is enabled.
    Ok(())
}

/// The header of the file `tests/fixtures/sim/waveform/fst.sv` writes, at the
/// fixed offsets of GTKWave's format: tag, section length and endian-test
/// double, then the scope and variable counts the writer fills in at close.
fn assert_closed_fst_header(path: &Path) {
    let label = path.display();
    let fst = std::fs::read(path).unwrap_or_else(|error| panic!("read {label}: {error}"));
    assert!(fst.len() > 330, "{label}: only {} bytes", fst.len());
    assert_eq!(fst[0], 0, "{label}: FST_BL_HDR tag");
    assert_eq!(
        fst[1..9],
        329u64.to_be_bytes(),
        "{label}: header section length"
    );
    assert_eq!(
        fst[25..33],
        std::f64::consts::E.to_ne_bytes(),
        "{label}: endian test"
    );
    assert_eq!(fst[41..49], 1u64.to_be_bytes(), "{label}: scope tb");
    assert_eq!(
        fst[49..57],
        1u64.to_be_bytes(),
        "{label}: variable tb.value"
    );
}

/// The model `run_checked_in_fixture` built in `dir`.
fn built_fixture_model(dir: &sim_harness::TempDir) -> std::path::PathBuf {
    dir.path()
        .join("build/sim/tb/build/bin")
        .join(if cfg!(windows) { "sim.exe" } else { "sim" })
}

/// FST writers in private output directories share only the system temporary
/// directory, where libfst keeps its working files. Passes trivially where
/// libfst uses `tmpfile()`; its purpose is Windows, where every writer draws
/// time-seeded `GetTempFileName` names from one directory.
#[test]
fn fst_writers_sharing_the_temporary_directory_run_concurrently() {
    const WRITERS: usize = 8;
    const ROUNDS: usize = 6;
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let (dir, output) =
        run_checked_in_fixture("fst", true).unwrap_or_else(|error| panic!("build fst: {error}"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let exe = built_fixture_model(&dir);

    for round in 0..ROUNDS {
        let start = Barrier::new(WRITERS);
        std::thread::scope(|scope| {
            let runs: Vec<_> = (0..WRITERS)
                .map(|writer| {
                    let (dir, exe, start) = (&dir, &exe, &start);
                    scope.spawn(move || {
                        let out_dir = format!("runs/{round}-{writer}");
                        let mut command = Command::new(exe);
                        command
                            .current_dir(dir.path())
                            .env("LLG_SIM_OUT_DIR", &out_dir);
                        start.wait();
                        let output =
                            sim_harness::run_command(&mut command, Duration::from_secs(60))
                                .unwrap_or_else(|error| panic!("{out_dir}: {error}"));
                        assert!(
                            output.status.success() && output.stderr.is_empty(),
                            "{out_dir}: {:?}: {}",
                            output.status,
                            String::from_utf8_lossy(&output.stderr)
                        );
                        assert_closed_fst_header(&dir.path().join(out_dir).join("trace.fst"));
                    })
                })
                .collect();
            for run in runs {
                run.join().expect("FST writer run");
            }
        });
    }
}

/// A failed `fstWriterCreate` names the step and its path on stderr, each
/// open's own OS error, above the runtime's generic line.
#[test]
fn fst_writer_creation_failures_name_the_failed_step() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let (dir, output) =
        run_checked_in_fixture("fst", true).unwrap_or_else(|error| panic!("build fst: {error}"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let exe = built_fixture_model(&dir);
    let run = |out_dir: &str| {
        let mut command = Command::new(&exe);
        command
            .current_dir(dir.path())
            .env("LLG_SIM_OUT_DIR", out_dir)
            .env("LLG_SIM_WAVE_FILE", "sub/wave.fst");
        let output = sim_harness::run_command(&mut command, Duration::from_secs(60))
            .unwrap_or_else(|error| panic!("{out_dir}: {error}"));
        assert!(!output.status.success(), "{out_dir}: creation must fail");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };

    // LLG_SIM_OUT_DIR is created, its `sub` is not: ENOENT on every platform.
    let stderr = run("missing");
    assert!(
        stderr.contains("fstWriterCreate: cannot open output file `missing/sub/wave.fst`")
            && stderr.contains("(errno 2"),
        "{stderr}"
    );
    assert!(
        stderr.contains("cannot create FST file `missing/sub/wave.fst`"),
        "{stderr}"
    );

    // A directory in the place of `.hier` fails only the second open; which
    // errno that is depends on the platform.
    std::fs::create_dir_all(dir.path().join("blocked/sub/wave.fst.hier"))
        .expect("create the blocking directory");
    let stderr = run("blocked");
    assert!(
        stderr.contains("fstWriterCreate: cannot open hierarchy file `blocked/sub/wave.fst.hier`"),
        "{stderr}"
    );
    assert!(!stderr.contains("cannot open output file"), "{stderr}");
    assert!(
        stderr.contains("cannot create FST file `blocked/sub/wave.fst`"),
        "{stderr}"
    );
}

/// One built model reruns with different run-time output settings: writes
/// follow `LLG_SIM_OUT_DIR`, `LLG_SIM_WAVE_FILE` replaces `$dumpfile`,
/// `LLG_SIM_LOG_FILE` copies the console, and reads stay CWD-relative.
#[test]
fn run_time_output_settings_redirect_one_built_model() {
    const INPUT: &str = "a5\n00\n";
    for optimized in [false, true] {
        let label = format!("optimized={optimized}");
        let (dir, output) = run_checked_in_fixture_with_files(
            "output_redirect",
            optimized,
            &[("input.hex", INPUT)],
        )
        .unwrap_or_else(|error| panic!("{label}: {error}"));
        assert!(
            output.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), "console a5\n");
        for name in ["trace.vcd", "note.txt", "mem.hex"] {
            assert!(dir.path().join(name).is_file(), "{label}: default {name}");
        }

        let exe = built_fixture_model(&dir);
        let run = |envs: &[(&str, &str)]| {
            let mut command = Command::new(&exe);
            command.current_dir(dir.path()).envs(envs.iter().copied());
            let output = sim_harness::run_command(&mut command, Duration::from_secs(60))
                .unwrap_or_else(|error| panic!("{label}: {error}"));
            assert!(
                output.status.success(),
                "{label}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(String::from_utf8_lossy(&output.stdout), "console a5\n");
        };

        let log = cfg!(unix).then_some(("LLG_SIM_LOG_FILE", "console.log"));
        let mut first = vec![("LLG_SIM_OUT_DIR", "runs/one")];
        first.extend(log);
        run(&first);
        let one = dir.path().join("runs/one");
        assert_eq!(
            sim_harness::read_text_output(&one.join("note.txt")).unwrap(),
            "note a5\n"
        );
        let mem = std::fs::read_to_string(one.join("mem.hex")).unwrap();
        assert!(
            mem.contains("a5") && mem.contains("a6"),
            "{label}: $writememh follows the out dir and $readmemh read the CWD: {mem}"
        );
        assert!(std::fs::read_to_string(one.join("trace.vcd"))
            .unwrap()
            .contains("$enddefinitions"));
        if log.is_some() {
            assert_eq!(
                std::fs::read_to_string(one.join("console.log")).unwrap(),
                "console a5\n"
            );
            // A log the model cannot open stops it before time zero with
            // an error, not a free-form line or a warning.
            let mut command = Command::new(&exe);
            command
                .current_dir(dir.path())
                .env("LLG_SIM_LOG_FILE", "missing/console.log");
            let output = sim_harness::run_command(&mut command, Duration::from_secs(60))
                .unwrap_or_else(|error| panic!("{label}: {error}"));
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{label}: {stderr}");
            assert!(output.stdout.is_empty(), "{label}: {stderr}");
            assert!(
                sim_harness::has_message(
                    &stderr,
                    "SIM-010",
                    "",
                    "cannot open LLG_SIM_LOG_FILE `missing/console.log`: "
                ),
                "{label}: {stderr}"
            );
        }

        // An unusable stop or index-check setting stops the run before time
        // zero; a message that ends the run is an error, never a warning.
        for (name, value, text) in [
            (
                "LLG_STOP_POLICY",
                "bogus",
                "invalid LLG_STOP_POLICY `bogus` (expected resume or exit)",
            ),
            (
                "LLG_INDEX_CHECKS",
                "maybe",
                "invalid LLG_INDEX_CHECKS `maybe` (expected on or off)",
            ),
        ] {
            let mut command = Command::new(&exe);
            command.current_dir(dir.path()).env(name, value);
            let output = sim_harness::run_command(&mut command, Duration::from_secs(60))
                .unwrap_or_else(|error| panic!("{label}: {error}"));
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(!output.status.success(), "{label} {name}: {stderr}");
            assert!(output.stdout.is_empty(), "{label} {name}: {stderr}");
            assert!(
                sim_harness::has_message(&stderr, "SIM-010", "", text),
                "{label} {name}: {stderr}"
            );
            assert!(!stderr.contains("WARNING:"), "{label} {name}: {stderr}");
        }

        run(&[
            ("LLG_SIM_OUT_DIR", "runs/two"),
            ("LLG_SIM_WAVE_FILE", "wave.fst"),
        ]);
        let two = dir.path().join("runs/two");
        assert!(
            two.join("wave.fst").is_file(),
            "{label}: overridden waveform"
        );
        assert!(
            !two.join("trace.vcd").exists(),
            "{label}: $dumpfile replaced"
        );
        assert!(two.join("note.txt").is_file() && two.join("mem.hex").is_file());
    }
}

#[test]
fn vcd_partitioned_nets_preserve_declared_shapes_and_values() {
    for optimized in [true, false] {
        let (_dir, vcd) = read_fixture_vcd("partitioned_nets", optimized);
        let declarations = assert_vcd_names(
            &vcd,
            &["tb.a", "tb.b", "tb.peer", "tb.r$5B$2D1$5D", "tb.r$5B0$5D"],
        );
        for name in ["tb.peer", "tb.r$5B$2D1$5D", "tb.r$5B0$5D"] {
            assert_eq!(declarations[name].1, "129");
        }
        for name in ["tb.peer", "tb.r$5B$2D1$5D"] {
            let id = &declarations[name].2;
            for value in [
                "x".repeat(129),
                "1".repeat(129),
                (0..129)
                    .rev()
                    .map(|bit| if bit == 64 { '1' } else { 'x' })
                    .collect(),
            ] {
                assert!(
                    vcd.contains(&format!("b{value} {id}")),
                    "missing value for {name}: {vcd}"
                );
            }
        }
        assert!(vcd.contains(&format!(
            "b{} {}",
            "0".repeat(129),
            declarations["tb.r$5B0$5D"].2
        )));
    }
}

/// Runs `llg --top tb <args> <fixture>` in a fresh directory, requiring
/// success, and returns the directory.
fn run_fixture_with_args(fixture: &str, optimized: bool, args: &[&str]) -> sim_harness::TempDir {
    run_fixture_output(fixture, optimized, args).0
}

/// [`run_fixture_with_args`] that also returns the run's output.
fn run_fixture_output(
    fixture: &str,
    optimized: bool,
    args: &[&str],
) -> (sim_harness::TempDir, std::process::Output) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/waveform")
        .join(format!("{fixture}.sv"));
    let dir = sim_harness::TempDir::new(&format!("waveform-cli-{fixture}"))
        .unwrap_or_else(|error| panic!("{fixture}: {error}"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .current_dir(dir.path())
        .args(["--top", "tb"])
        .args(args);
    if !optimized {
        command.arg("--no-opt");
    }
    command.arg(source);
    let output = sim_harness::run_command(&mut command, Duration::from_secs(180))
        .unwrap_or_else(|error| panic!("run {fixture}: {error}"));
    assert!(
        output.status.success(),
        "{fixture} {args:?}, optimized={optimized}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (dir, output)
}

fn read_text(path: &Path) -> String {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    if path.extension().is_some_and(|extension| extension == "vcd") {
        if let Err(error) = crate::vcd::parse(&text) {
            panic!("{}: malformed VCD: {error}\n{text}", path.display());
        }
    }
    text
}

/// The value-change records of the VCD variable `id`, as `(time, value)`.
fn vcd_changes(vcd: &str, id: &str) -> Vec<(u64, String)> {
    let mut time = 0;
    let mut changes = Vec::new();
    for line in vcd.lines() {
        if let Some(stamp) = line.strip_prefix('#') {
            time = stamp.parse().expect("VCD timestamp");
        } else if let Some((value, record)) = line
            .strip_prefix('b')
            .and_then(|vector| vector.split_once(' '))
        {
            if record == id {
                changes.push((time, value.to_owned()));
            }
        } else if line.len() > 1 && line[1..] == *id && "01xz".contains(&line[..1]) {
            changes.push((time, line[..1].to_owned()));
        }
    }
    changes
}

#[test]
fn cli_wave_dumps_every_level_of_a_design_without_dump_tasks() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let dir = run_fixture_with_args("cli_wave", optimized, &["--wave", "out.vcd"]);
        let vcd = read_text(&dir.path().join("out.vcd"));
        let declarations = assert_vcd_names(
            &vcd,
            &[
                "tb.child.child_value",
                "tb.child.leaf.leaf_value",
                "tb.top_value",
            ],
        );
        // Times are in 1ps precision ticks. The driver's selection starts the
        // dump at the end of time step 0, so the $dumpvars checkpoint holds
        // the values the initial blocks assigned (SIM-047, S47-D1).
        assert_eq!(
            vcd_changes(&vcd, &declarations["tb.top_value"].2),
            [(0, "0011".to_owned()), (3000, "1010".to_owned())],
            "optimized={optimized}: {vcd}"
        );
        assert_eq!(
            vcd_changes(&vcd, &declarations["tb.child.child_value"].2),
            [(0, "0".to_owned()), (1000, "1".to_owned())],
            "optimized={optimized}: {vcd}"
        );
        assert_eq!(
            vcd_changes(&vcd, &declarations["tb.child.leaf.leaf_value"].2),
            [(0, "01".to_owned()), (2000, "10".to_owned())],
            "optimized={optimized}: {vcd}"
        );
    }
}

/// Combinational members store without publishing when nothing but members
/// reads the target; the dump still records each settled value. The values
/// are those a trusted simulator dumps at the end of each time step.
#[test]
fn cli_wave_records_the_stores_of_combinational_members() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let dir = run_fixture_with_args("members", optimized, &["--wave", "out.vcd"]);
        let vcd = read_text(&dir.path().join("out.vcd"));
        let declarations = assert_vcd_names(
            &vcd,
            &[
                "tb.bus",
                "tb.chained",
                "tb.src",
                "tb.stage.a",
                "tb.stage.y",
                "tb.whole",
            ],
        );
        let changes = |name: &str| vcd_changes(&vcd, &declarations[name].2);
        let at = |rows: &[(u64, &str)]| {
            rows.iter()
                .map(|(time, value)| (*time, (*value).to_owned()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            changes("tb.bus"),
            at(&[
                (0, "00010000"),
                (1000, "01000101"),
                (2000, "x01xx01x"),
                (3000, "01000101"),
            ]),
            "optimized={optimized}: {vcd}"
        );
        assert_eq!(
            changes("tb.chained"),
            at(&[(0, "0001"), (1000, "0110"), (2000, "xxxx"), (3000, "0110")]),
            "optimized={optimized}: {vcd}"
        );
        assert_eq!(
            changes("tb.whole"),
            at(&[
                (0, "00010001"),
                (1000, "01100100"),
                (2000, "xxxxx01x"),
                (3000, "01100100"),
            ]),
            "optimized={optimized}: {vcd}"
        );
    }
}

#[test]
fn cli_wave_depth_limits_levels_below_each_top() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for (depth, expected) in [
        ("1", &["tb.top_value"][..]),
        ("2", &["tb.child.child_value", "tb.top_value"][..]),
    ] {
        let dir = run_fixture_with_args(
            "cli_wave",
            true,
            &["--wave", "out.vcd", "--wave-depth", depth],
        );
        assert_vcd_names(&read_text(&dir.path().join("out.vcd")), expected);
    }
}

/// A million memory cells and 4,096 port aliases of one clock are registered at
/// model start in about a second: the start stays linear in the number of
/// registrations (a quadratic name check once stalled such designs for hours,
/// so the run's time bound fails it). The display lines are a trusted
/// simulator's.
#[test]
fn cli_wave_starts_a_design_with_a_million_registrations() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let (dir, output) = run_fixture_output(
            "many_registrations",
            optimized,
            &["--wave", "out.vcd", "--wave-depth", "1"],
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let lines: Vec<&str> = stdout
            .lines()
            .filter(|line| line.starts_with("t="))
            .collect();
        assert_eq!(
            lines,
            [
                "t=2000 addr=0 q=1",
                "t=4000 addr=349525 q=38",
                "t=6000 addr=699050 q=75",
                "t=8000 addr=1048575 q=112",
            ],
            "optimized={optimized}: {stdout}"
        );
        let vcd = read_text(&dir.path().join("out.vcd"));
        let declarations = assert_vcd_names(&vcd, &["tb.addr", "tb.clk", "tb.data", "tb.q"]);
        let clock: Vec<(u64, String)> = (0..=8u64)
            .map(|step| (step * 1000, (step % 2).to_string()))
            .collect();
        assert_eq!(
            vcd_changes(&vcd, &declarations["tb.clk"].2),
            clock,
            "optimized={optimized}: {vcd}"
        );
    }
}

/// The option's file replaces the design's `$dumpfile`, and its selection
/// replaces the design's `$dumpvars(1, tb)`.
#[test]
fn cli_wave_overrides_design_dump_file_and_selection() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        let dir = run_fixture_with_args("depth", optimized, &["--wave", "cli.vcd"]);
        assert!(
            !dir.path().join("trace.vcd").exists(),
            "the design's $dumpfile was replaced"
        );
        assert_vcd_names(
            &read_text(&dir.path().join("cli.vcd")),
            &[
                "tb.child.child_value",
                "tb.child.leaf.leaf_value",
                "tb.memory$5B2$5D",
                "tb.memory$5B3$5D",
                "tb.omitted",
                "tb.selected",
            ],
        );
    }
}

#[test]
fn cli_wave_writes_fst_and_follows_the_config_file() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = run_fixture_with_args("cli_wave", true, &["--wave", "out.fst"]);
    let fst = std::fs::read(dir.path().join("out.fst")).expect("FST written");
    // An FST file starts with its header block (type 0, FST_BL_HDR).
    assert_eq!(fst.first(), Some(&0), "FST header block");
    assert!(!dir.path().join("dump.vcd").exists());

    let config = dir.path().join("llg.toml");
    std::fs::write(
        &config,
        "schema_version = 1\n[waveform]\nfile = \"cfg.vcd\"\ndepth = 1\n",
    )
    .expect("write config");
    let config = config.to_string_lossy().into_owned();
    let configured = run_fixture_with_args("cli_wave", true, &["--config", &config]);
    // A relative configured file resolves from the config directory.
    assert_vcd_names(&read_text(&dir.path().join("cfg.vcd")), &["tb.top_value"]);
    assert!(!configured.path().join("cfg.vcd").exists());

    std::fs::remove_file(dir.path().join("cfg.vcd")).expect("remove configured waveform");
    let cancelled = run_fixture_with_args("cli_wave", true, &["--config", &config, "--no-wave"]);
    assert!(!dir.path().join("cfg.vcd").exists() && !cancelled.path().join("cfg.vcd").exists());
}

/// The portable decision case of S47-D16: every `$dump*` task, no file
/// option, stdout independent of dumping.
const TASKS_CASE: &str = "S47-D16_dump_tasks_need_switch";

/// One `llg` run of [`TASKS_CASE`] in a fresh directory with `args`.
fn run_tasks_case(
    tag: &str,
    optimized: bool,
    args: &[&str],
) -> (sim_harness::TempDir, std::process::Output) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/lrm_decisions")
        .join(format!("{TASKS_CASE}.sv"));
    let dir = sim_harness::TempDir::new(&format!("waveform-tasks-{tag}"))
        .unwrap_or_else(|error| panic!("{tag}: {error}"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .current_dir(dir.path())
        .args(["--top", "tb"])
        .args(args);
    if !optimized {
        command.arg("--no-opt");
    }
    command.arg(source);
    let output = sim_harness::run_command(&mut command, Duration::from_secs(180))
        .unwrap_or_else(|error| panic!("run {tag}: {error}"));
    assert!(
        output.status.success(),
        "{tag} {args:?}, optimized={optimized}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        include_str!("fixtures/sim/lrm_decisions/S47-D16_dump_tasks_need_switch.out"),
        "{tag} {args:?}, optimized={optimized}: the design's output never depends on dumping"
    );
    (dir, output)
}

/// The SIM-024 notes a run printed.
fn ignored_task_notes(output: &std::process::Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| line.contains("[SIM-024]"))
        .map(str::to_owned)
        .collect()
}

/// How the model `llg` built in `dir` supports waveforms: whether its
/// sources define `LLG_WAVEFORM` and carry the writer, and the waveform key
/// of the runtime archive it links (`-wave0-` none, `-wave1-` end-of-step,
/// `-wave2-` per delta; `sim::build::runtime_cache_key`).
fn model_wave_support(dir: &sim_harness::TempDir) -> (bool, bool, String) {
    let project = dir.path().join("build/sim/tb");
    let model = std::fs::read_to_string(project.join("model.c")).expect("generated model.c");
    let cache = std::fs::read_to_string(project.join("build/CMakeCache.txt"))
        .expect("the model's CMake cache");
    let archive = cache
        .lines()
        .find_map(|line| line.strip_prefix("LLG_RUNTIME_LIBRARY:"))
        .and_then(|rest| rest.split_once('='))
        .map(|(_, path)| path.to_owned())
        .expect("the model links a runtime archive");
    let key = ["-wave0-", "-wave1-", "-wave2-"]
        .into_iter()
        .find(|key| archive.contains(key))
        .unwrap_or_else(|| panic!("runtime archive without a waveform key: {archive}"));
    (
        model.contains("#define LLG_WAVEFORM 1"),
        project.join("llg_wave.c").exists(),
        key.to_owned(),
    )
}

/// Decision S47-D16: without a request the design's `$dump*` tasks do
/// nothing, the model is built without waveform support (no `LLG_WAVEFORM`,
/// no writer sources, the archive without waveforms), and the first task
/// prints one note naming the switch.
#[test]
fn dump_tasks_are_off_by_default_and_say_so_once() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimized in [true, false] {
        for (tag, args) in [
            ("default", &[][..]),
            // The per-delta mode alone requests no dump.
            ("deltas", &["--wave-deltas"][..]),
        ] {
            let (dir, output) = run_tasks_case(tag, optimized, args);
            let label = format!("{tag}, optimized={optimized}");
            assert!(
                !dir.path().join("S47-D16.vcd").exists() && !dir.path().join("dump.vcd").exists(),
                "{label}: no dump file"
            );
            let notes = ignored_task_notes(&output);
            assert_eq!(notes.len(), 1, "{label}: {notes:?}");
            assert!(
                notes[0].starts_with("INFO: ")
                    && notes[0].contains("[SIM-024] (tb @ 0 ")
                    && notes[0].contains("$dumpfile and every other waveform dump task")
                    && notes[0].contains("--wave-tasks")
                    && notes[0].contains("waveform.tasks = true"),
                "{label}: {notes:?}"
            );
            assert_eq!(
                model_wave_support(&dir),
                (false, false, "-wave0-".to_owned()),
                "{label}: the model has no waveform support"
            );
        }
    }
}

/// Every request runs the design's tasks exactly as before S47-D16:
/// `--wave-tasks`, `waveform.tasks = true` (identical files), the switch's
/// negation over the config, `--wave` (whose file replaces the design's),
/// and `--no-wave`, which cancels only a configured file.
#[test]
fn each_request_runs_the_dump_tasks_and_negations_turn_them_off() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let (switch, output) = run_tasks_case("switch", true, &[DUMP_TASKS]);
    assert!(ignored_task_notes(&output).is_empty(), "{output:?}");
    assert_eq!(
        model_wave_support(&switch),
        (true, true, "-wave1-".to_owned())
    );
    let dumped = read_text(&switch.path().join("S47-D16.vcd"));
    let declarations = assert_vcd_names(&dumped, &["tb.v"]);
    assert_eq!(
        vcd_changes(&dumped, &declarations["tb.v"].2),
        [
            (0, "0001".to_owned()),
            (1, "0010".to_owned()),
            (1, "0010".to_owned()),
            (2, "0011".to_owned()),
            (2, "0011".to_owned()),
        ],
        "records and $dumpall blocks: {dumped}"
    );

    let config_dir = sim_harness::TempDir::new("waveform-tasks-config").expect("config directory");
    let write_config = |name: &str, text: &str| {
        let path = config_dir.path().join(name);
        std::fs::write(&path, text).expect("write config");
        path.to_string_lossy().into_owned()
    };
    let on = write_config("on.toml", "schema_version = 1\n[waveform]\ntasks = true\n");
    let (configured, output) = run_tasks_case("config", true, &["--config", &on]);
    assert!(ignored_task_notes(&output).is_empty(), "{output:?}");
    assert_eq!(
        read_text(&configured.path().join("S47-D16.vcd")),
        dumped,
        "the config key and the switch give the same file"
    );

    for (tag, args) in [
        ("negated", vec!["--config", on.as_str(), "--no-wave-tasks"]),
        ("last", vec![DUMP_TASKS, "--no-wave-tasks"]),
    ] {
        let (dir, output) = run_tasks_case(tag, true, &args);
        assert!(!dir.path().join("S47-D16.vcd").exists(), "{tag}");
        assert_eq!(ignored_task_notes(&output).len(), 1, "{tag}: {output:?}");
        assert_eq!(
            model_wave_support(&dir),
            (false, false, "-wave0-".to_owned()),
            "{tag}"
        );
    }

    // `--wave` runs the controls with its own file and selection.
    let (wave, output) = run_tasks_case("wave", true, &["--wave", "cli.vcd"]);
    assert!(ignored_task_notes(&output).is_empty(), "{output:?}");
    assert!(!wave.path().join("S47-D16.vcd").exists());
    assert_vcd_names(&read_text(&wave.path().join("cli.vcd")), &["tb.v"]);

    // `--no-wave` cancels the configured file, not the configured tasks.
    let both = write_config(
        "both.toml",
        "schema_version = 1\n[waveform]\nfile = \"cfg.vcd\"\ntasks = true\n",
    );
    let (cancelled, output) = run_tasks_case("no-wave", true, &["--config", &both, "--no-wave"]);
    assert!(ignored_task_notes(&output).is_empty(), "{output:?}");
    assert!(!config_dir.path().join("cfg.vcd").exists());
    assert_eq!(read_text(&cancelled.path().join("S47-D16.vcd")), dumped);

    // The per-delta mode applies to the design's tasks with the switch.
    let (deltas, output) = run_tasks_case("switch-deltas", true, &[DUMP_TASKS, "--wave-deltas"]);
    assert!(ignored_task_notes(&output).is_empty(), "{output:?}");
    assert_eq!(model_wave_support(&deltas).2, "-wave2-");
    assert!(deltas.path().join("S47-D16.vcd").exists());
}

/// The library default matches the driver's: generated without
/// `wave_tasks`, a model with `$dump*` calls has no waveform support and
/// reports the ignored tasks; with it, it dumps.
#[test]
fn the_library_default_ignores_dump_tasks() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/lrm_decisions")
        .join(format!("{TASKS_CASE}.sv"));
    let output = compile::compile_checked(&compile::CompileOpts {
        files: vec![source.to_string_lossy().into_owned()],
        top: Some("tb".to_string()),
        ..Default::default()
    })
    .expect("compile");
    let db = llg::core::db::Db::from_slang(&output.snapshot).expect("db");
    let generate = |wave_tasks| {
        sim::codegen::generate_from_db_with_codegen_options(
            &db,
            &sim::codegen::CodegenOptions {
                wave_tasks,
                ..Default::default()
            },
        )
        .expect("codegen")
        .model_c
    };
    let off = generate(false);
    assert!(!off.contains("#define LLG_WAVEFORM 1") && !off.contains("llg_wave_"));
    for task in [
        "$dumpfile",
        "$dumpvars",
        "$dumplimit",
        "$dumpoff",
        "$dumpon",
        "$dumpall",
        "$dumpflush",
    ] {
        assert!(
            off.contains(&format!("llg_rt_wave_ignored(\"{task}\", ")),
            "{task}"
        );
    }
    let on = generate(true);
    assert!(on.contains("#define LLG_WAVEFORM 1") && !on.contains("llg_rt_wave_ignored"));
}
