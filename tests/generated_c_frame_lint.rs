use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use llg::core::compile::{self, CompileOpts};
use llg::core::db::Db;
use llg::sim;

use crate::c_compiler;
use crate::generated_c_lint;

const SHARDS: usize = 6;

fn compiler_available(compiler: &str) -> bool {
    Command::new(compiler)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// `compiler` set up for a generated model in `mode`: C11 from stdin, the
/// value configuration the model was generated with, `LLG_CO_DEBUG` for a
/// debug mode and the runtime headers.
fn model_compiler(compiler: &str, mode: &str) -> Command {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut command = Command::new(compiler);
    command.args(["-x", "c", "-std=c11"]);
    // Explicit compact lanes name their kernels; every other mode generated
    // with the default value configuration (compact/GMP).
    let config = if mode == "compact-portable" {
        sim::value_backend::ValueConfig::COMPACT_PORTABLE
    } else {
        sim::value_backend::ValueConfig::default()
    };
    command.arg(format!("-DLLG_SV4_USE_GMP={}", config.backend.selector()));
    command.arg(format!(
        "-DLLG_SV4_GMP_KERNELS={}",
        config.kernel.selector()
    ));
    if mode.contains("debug") {
        command.arg("-DLLG_CO_DEBUG");
    }
    command.arg(format!("-I{}", root.join("src/sim/rt").display()));
    command
}

/// Run `command` with `input` on its stdin; `what` names the run in a panic.
fn run_with_input(mut command: Command, input: &[u8], what: &str) -> std::process::Output {
    use std::io::Write;

    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("start {what}: {error}"));
    child
        .stdin
        .take()
        .expect("compiler stdin")
        .write_all(input)
        .unwrap_or_else(|error| panic!("write to {what}: {error}"));
    child
        .wait_with_output()
        .unwrap_or_else(|error| panic!("wait for {what}: {error}"))
}

fn syntax_check(compiler: &str, model: &str, fixture: &Path, mode: &str) {
    let mut command = model_compiler(compiler, mode);
    command.args([
        "-O2",
        "-Wall",
        "-Wno-unused-function",
        "-Wno-misleading-indentation",
    ]);
    if c_compiler::is_gnu_gcc(compiler) {
        command.arg("-Werror=jump-misses-init");
    }
    command.args(["-fsyntax-only", "-"]);
    let output = run_with_input(
        command,
        model.as_bytes(),
        &format!("{compiler} on {} ({mode})", fixture.display()),
    );
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{} ({mode}) failed or warned in {compiler} syntax check:\n{}",
        fixture.display(),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn fixture_paths(root: &Path) -> Vec<PathBuf> {
    fn visit(path: &Path, paths: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit(&path, paths);
            } else if matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("sv" | "v")
            ) {
                paths.push(path);
            }
        }
    }

    let mut paths = Vec::new();
    visit(root, &mut paths);
    paths.sort();
    paths
}

fn lint_fixture_shard(shard: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sim");
    let compilers = ["gcc", "clang"]
        .into_iter()
        .filter(|compiler| compiler_available(compiler))
        .collect::<Vec<_>>();
    let mut generated = 0usize;
    for (index, path) in fixture_paths(&root).into_iter().enumerate() {
        if index % SHARDS != shard {
            continue;
        }
        let Ok(compiled) = compile::compile(&CompileOpts {
            files: vec![path.to_string_lossy().into_owned()],
            ..Default::default()
        }) else {
            continue;
        };
        if !compiled.ok() {
            continue;
        }
        let Ok(database) = Db::from_slang(&compiled.snapshot) else {
            continue;
        };
        for (mode, options) in [
            ("default", sim::opt::OptConfig::default()),
            ("no-opt", sim::opt::OptConfig::none()),
        ] {
            let Ok(model) = sim::codegen::generate_from_db_with_opts(&database, &options) else {
                continue;
            };
            generated += 1;
            if let Err(errors) = generated_c_lint::lint_generated_coroutine_c(&model.model_c) {
                panic!(
                    "{} ({mode}) failed generated coroutine C lint:\n{}",
                    path.display(),
                    errors.join("\n")
                );
            }
            if let Err(errors) = generated_c_lint::lint_standard_identifiers(&model.model_c) {
                panic!(
                    "{} ({mode}) emitted a non-standard C identifier:\n{}",
                    path.display(),
                    errors.join("\n")
                );
            }
            if let Err(errors) = generated_c_lint::lint_fixed_width_integers(&model.model_c) {
                panic!(
                    "{} ({mode}) emitted a platform-width integer type:\n{}",
                    path.display(),
                    errors.join("\n")
                );
            }
            for compiler in &compilers {
                syntax_check(compiler, &model.model_c, &path, mode);
            }
        }
    }
    assert!(generated > 0, "fixture shard {shard} generated no C models");
}

fn run_shard(shard: usize) {
    std::thread::Builder::new()
        .name(format!("generated-c-lint-{shard}"))
        .stack_size(32 * 1024 * 1024)
        .spawn(move || lint_fixture_shard(shard))
        .expect("spawn generated-C lint worker")
        .join()
        .expect("generated-C lint worker panicked");
}

#[test]
fn fixture_sweep_0() {
    run_shard(0);
}

#[test]
fn fixture_sweep_1() {
    run_shard(1);
}

#[test]
fn fixture_sweep_2() {
    run_shard(2);
}

#[test]
fn fixture_sweep_3() {
    run_shard(3);
}

#[test]
fn fixture_sweep_4() {
    run_shard(4);
}

#[test]
fn fixture_sweep_5() {
    run_shard(5);
}

#[test]
fn debug_frame_overlay_fixtures() {
    std::thread::Builder::new()
        .name("debug-frame-overlays".to_owned())
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            for fixture in [
                "nested_control_flow",
                "nested_timing_calls",
                "copyback_once_cancel",
                "deep_cancellation",
            ] {
                let path = root
                    .join("tests/fixtures/sim/coroutine_semantics")
                    .join(format!("{fixture}.sv"));
                let compiled = compile::compile_checked(&CompileOpts {
                    files: vec![path.to_string_lossy().into_owned()],
                    ..Default::default()
                })
                .expect("compile overlay fixture");
                let database = Db::from_slang(&compiled.snapshot).unwrap();
                for options in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
                    let model =
                        sim::codegen::generate_from_db_with_opts(&database, &options).unwrap();
                    generated_c_lint::lint_generated_coroutine_c(&model.model_c).unwrap();
                    for compiler in ["gcc", "clang"] {
                        assert!(compiler_available(compiler), "missing {compiler}");
                        syntax_check(compiler, &model.model_c, &path, "release");
                        syntax_check(compiler, &model.model_c, &path, "debug");
                    }
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Clang warns at `&` or `|` of two comparisons that both call
/// (`-Wbitwise-instead-of-logical`), but from Clang 19 on not where the
/// operator comes from a macro, so the syntax checks above pass with it while
/// older Clangs reject the narrow forms (`value/narrow.h`). The debug models
/// of the narrow-value fixtures, whose leaves all call, are checked again
/// after preprocessing, for that warning only.
#[test]
fn narrow_forms_combine_no_comparisons_bitwise() {
    if !compiler_available("clang") {
        eprintln!("SKIP: clang is not installed");
        return;
    }
    std::thread::Builder::new()
        .name("narrow-form-operators".to_owned())
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let paths = fixture_paths(&root.join("tests/fixtures/sim/narrow_values"));
            assert!(!paths.is_empty(), "no narrow-value fixtures");
            for path in paths {
                let compiled = compile::compile_checked(&CompileOpts {
                    files: vec![path.to_string_lossy().into_owned()],
                    ..Default::default()
                })
                .expect("compile narrow-value fixture");
                let database = Db::from_slang(&compiled.snapshot).unwrap();
                for (mode, options) in [
                    ("debug", sim::opt::OptConfig::default()),
                    ("debug no-opt", sim::opt::OptConfig::none()),
                ] {
                    let model =
                        sim::codegen::generate_from_db_with_opts(&database, &options).unwrap();
                    let what = format!("clang on {} ({mode})", path.display());
                    let mut preprocess = model_compiler("clang", mode);
                    preprocess.args(["-E", "-"]);
                    let expanded = run_with_input(preprocess, model.model_c.as_bytes(), &what);
                    assert!(
                        expanded.status.success(),
                        "{what}:\n{}",
                        String::from_utf8_lossy(&expanded.stderr)
                    );
                    let mut check = Command::new("clang");
                    check.args([
                        "-x",
                        "c",
                        "-std=c11",
                        "-fsyntax-only",
                        "-Wno-everything",
                        "-Wbitwise-instead-of-logical",
                        "-",
                    ]);
                    let output = run_with_input(check, &expanded.stdout, &what);
                    assert!(
                        output.status.success() && output.stderr.is_empty(),
                        "{what} after preprocessing:\n{}",
                        String::from_utf8_lossy(&output.stderr)
                    );
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn compact_selected_frame_lint() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for path in [
        "tests/fixtures/sim/value_backends/implemented.sv",
        "tests/fixtures/sim/instance_sharing/identities.sv",
        "tests/fixtures/sim/net_resolution/mixed_biased_structural.sv",
        "tests/fixtures/sim/net_partition/ranges.sv",
        "tests/fixtures/sim/net_partition/runtime.sv",
    ] {
        let fixture = root.join(path);
        let compiled = compile::compile_checked(&CompileOpts {
            files: vec![fixture.to_string_lossy().into_owned()],
            top: Some("tb".into()),
            ..Default::default()
        })
        .unwrap();
        let database = Db::from_slang(&compiled.snapshot).unwrap();
        for (kernel, mode) in [
            (
                sim::value_backend::CompactKernel::Portable,
                "compact-portable",
            ),
            (sim::value_backend::CompactKernel::Gmp, "compact-gmp"),
        ] {
            for optimization in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
                let model = sim::codegen::generate_from_db_with_codegen_options(
                    &database,
                    &sim::codegen::CodegenOptions {
                        value_config: sim::value_backend::ValueConfig {
                            backend: sim::value_backend::ValueBackend::Compact,
                            kernel,
                        },
                        optimization,
                        ..Default::default()
                    },
                )
                .unwrap();
                generated_c_lint::lint_generated_coroutine_c(&model.model_c).unwrap();
                for compiler in ["gcc", "clang"]
                    .into_iter()
                    .filter(|compiler| compiler_available(compiler))
                {
                    syntax_check(compiler, &model.model_c, &fixture, mode);
                }
            }
        }
    }
}

#[test]
fn electrical_net_partition_fixtures() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sim");
    let compilers = ["gcc", "clang"]
        .into_iter()
        .filter(|compiler| compiler_available(compiler))
        .collect::<Vec<_>>();
    assert!(
        !compilers.is_empty(),
        "electrical frame lint requires a C compiler"
    );
    for fixture in [
        "net_partition/ranges.sv",
        "net_partition/runtime.sv",
        "waveform/partitioned_nets.sv",
        "continuation_20_23/continuous_contexts.sv",
    ] {
        let path = root.join(fixture);
        let compiled = compile::compile_checked(&CompileOpts {
            files: vec![path.to_string_lossy().into_owned()],
            top: Some("tb".to_owned()),
            ..Default::default()
        })
        .unwrap();
        let database = Db::from_slang(&compiled.snapshot).unwrap();
        for (mode, options) in [
            ("default", sim::opt::OptConfig::default()),
            ("no-opt", sim::opt::OptConfig::none()),
        ] {
            // The design's `$dump*` tasks run, so their emission is linted
            // too (they do nothing by default, decision S47-D16).
            let model = sim::codegen::generate_from_db_with_codegen_options(
                &database,
                &sim::codegen::CodegenOptions {
                    optimization: options,
                    wave_tasks: true,
                    ..Default::default()
                },
            )
            .unwrap();
            generated_c_lint::lint_generated_coroutine_c(&model.model_c).unwrap();
            generated_c_lint::lint_standard_identifiers(&model.model_c).unwrap();
            generated_c_lint::lint_fixed_width_integers(&model.model_c).unwrap();
            for compiler in &compilers {
                syntax_check(compiler, &model.model_c, &path, mode);
            }
        }
    }
}

/// The object catalog of a VPI model (UDP tables, class objects) is emitted
/// only with `--vpi`, which the fixture sweep does not generate.
#[test]
fn vpi_catalog_models_use_fixed_width_integers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sim");
    for (fixture, marker) in [
        ("review_bundle/r12_udp_ansi.sv", "llg_vpi_udp_directions_"),
        ("semaphore/null.sv", "llg_class_vpi_object("),
    ] {
        let path = root.join(fixture);
        let compiled = compile::compile_checked(&CompileOpts {
            files: vec![path.to_string_lossy().into_owned()],
            top: Some("tb".to_owned()),
            ..Default::default()
        })
        .unwrap();
        let database = Db::from_slang(&compiled.snapshot).unwrap();
        let model = sim::codegen::generate_from_db_with_codegen_options(
            &database,
            &sim::codegen::CodegenOptions {
                vpi: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(model.model_c.contains(marker), "{fixture}: no {marker}");
        if let Err(errors) = generated_c_lint::lint_fixed_width_integers(&model.model_c) {
            panic!("{fixture} (--vpi):\n{}", errors.join("\n"));
        }
    }
}

#[test]
fn fixed_width_integer_lint_rejects_platform_width_types() {
    for rejected in [
        "static int x;",
        "static void f(int32_t a, unsigned b) {}",
        "uint8_t* p = (unsigned char*)q;",
        "long long v = 0;",
    ] {
        assert!(
            generated_c_lint::lint_fixed_width_integers(rejected).is_err(),
            "{rejected}"
        );
    }
    generated_c_lint::lint_fixed_width_integers(
        "int main(int argc, char** argv) {\n    int32_t status = llg_model_start(argc, argv);\n    \
         llg_msg(\"an int\"); /* int */\n    return status;\n}\n",
    )
    .unwrap();
}
