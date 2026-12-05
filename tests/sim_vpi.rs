//! End-to-end coverage for the bounded generated-model VPI bridge.
//!
//! The plugins are intentionally compiled against the generated `vpi_user.h`,
//! so the test exercises the public ABI rather than an internal Rust helper.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use llg::core::compile;
use llg::sim;

use crate::sim_harness;

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sim/vpi")
        .join(name);
    fs::read_to_string(path).expect("VPI fixture should be readable")
}

fn compile_plugin(dir: &Path, source_name: &str) -> PathBuf {
    let source_path = dir.join(source_name);
    fs::write(&source_path, fixture(source_name)).expect("write VPI plugin source");
    let output_path = dir.join("libllg_vpi_test.so");
    let compiler = std::env::var("CC").unwrap_or_else(|_| "cc".to_owned());
    let mut command = Command::new(compiler);
    command.args([
        "-std=c11", "-Wall", "-Wextra", "-Werror", "-fPIC", "-shared",
    ]);
    // Mach-O shared libraries must resolve every symbol at link time unless
    // told otherwise; the vpi_* routines come from the loading model.
    if cfg!(target_os = "macos") {
        command.args(["-undefined", "dynamic_lookup"]);
    }
    let output = command
        .args(["-I", dir.to_str().expect("temporary path is UTF-8")])
        .args([
            source_path.to_str().expect("plugin path is UTF-8"),
            "-o",
            output_path.to_str().expect("plugin output path is UTF-8"),
        ])
        .output()
        .expect("compile VPI plugin");
    assert!(
        output.status.success(),
        "VPI plugin compiler failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output_path
}

fn build_model(
    dir: &Path,
    source_name: &str,
    source: &str,
    system_subroutines: &[&str],
) -> PathBuf {
    build_model_with_opts(
        dir,
        source_name,
        source,
        system_subroutines,
        &sim::opt::OptConfig::default(),
    )
}

fn build_model_with_opts(
    dir: &Path,
    source_name: &str,
    source: &str,
    system_subroutines: &[&str],
    optimization: &sim::opt::OptConfig,
) -> PathBuf {
    build_model_with_port_delays(
        dir,
        source_name,
        source,
        system_subroutines,
        optimization,
        false,
    )
}

/// [`build_model_with_opts`], keeping every port separate for VPI port
/// delays when `vpi_port_delays` (`--vpi-port-delays`).
fn build_model_with_port_delays(
    dir: &Path,
    source_name: &str,
    source: &str,
    system_subroutines: &[&str],
    optimization: &sim::opt::OptConfig,
    vpi_port_delays: bool,
) -> PathBuf {
    let source_path = dir.join(source_name);
    fs::write(&source_path, source).expect("write VPI HDL fixture");
    let compiled = compile::compile_checked(&compile::CompileOpts {
        files: vec![source_path.to_string_lossy().into_owned()],
        top: Some("tb".to_owned()),
        system_subroutines: system_subroutines
            .iter()
            .map(|prototype| (*prototype).to_owned())
            .collect(),
        ..Default::default()
    })
    .expect("VPI HDL should compile");
    let database = llg::core::db::Db::from_slang(&compiled.snapshot)
        .expect("VPI HDL should import into the owned database");
    let value_config = sim::value_backend::ValueConfig::from_env().expect("value selection");
    let generated = sim::codegen::generate_from_db_with_codegen_options(
        &database,
        &sim::codegen::CodegenOptions {
            optimization: *optimization,
            value_config,
            // The plugins reach design objects through the catalog.
            vpi: true,
            vpi_port_delays,
            ..Default::default()
        },
    )
    .expect("VPI model should lower");
    sim::build::build_model_cmake_with_opts(
        dir,
        &[("model.c", generated.model_c.as_str())],
        &sim::build::CmakeBuildOpts {
            value_config,
            ..Default::default()
        },
    )
    .expect("VPI model should build")
}

fn run_plugin(_dir: &Path, executable: &Path, plugin: &Path) -> std::process::Output {
    let mut command = Command::new(executable);
    command.env("LLG_VPI_PLUGIN", plugin);
    sim_harness::run_command(&mut command, Duration::from_secs(60))
        .expect("generated model should run")
}

#[test]
fn vpi_plugin_registers_tasks_functions_and_walks_hierarchy() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimization in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
        sim_harness::with_frontend_temp_cwd("vpi-positive", |dir| {
            let executable = build_model_with_opts(
                dir,
                "vpi_basic.sv",
                &fixture("vpi_basic.sv"),
                &[
                    "task $vpi_probe(input logic value)",
                    "function logic [4:0] $vpi_sized(input logic value)",
                    "function real $vpi_real()",
                ],
                &optimization,
            );
            let plugin = compile_plugin(dir, "vpi_plugin.c");
            let output = run_plugin(dir, &executable, &plugin);
            assert!(output.status.success(), "VPI simulation failed: {output:?}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "compile-arg=3\ncompile-args=1\nsized-compile-arg=3\nsized-compile-args=1\nreal-compile-args=0\nvpi-start=0:0\nlookup=1/1 parent=tb vars=3\nmetadata=1\nnegative=LLG_VPI_UNSUPPORTED\nstale=LLG_VPI_HANDLE\nhdl=1/17/2.5\nvpi-end\n"
            );
            assert!(
                output.stderr.is_empty(),
                "unexpected VPI stderr: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(())
        })
        .expect("VPI positive fixture should complete");
    }
}

#[test]
fn vpi_registration_and_callback_errors_are_reported() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-negative", |dir| {
        let executable = build_model(dir, "vpi_negative.sv", &fixture("vpi_negative.sv"), &[]);
        let plugin = compile_plugin(dir, "vpi_bad_registration.c");
        let output = run_plugin(dir, &executable, &plugin);
        assert!(
            output.status.success(),
            "negative VPI probe failed: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "bad-registration=LLG_VPI_REGISTRATION\nbad-callback=LLG_VPI_CALLBACK\nbad-handle=LLG_VPI_HANDLE\nnegative-hdl\n"
        );
        assert!(
            output.stderr.is_empty(),
            "unexpected VPI stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    })
    .expect("VPI negative fixture should complete");
}

#[test]
fn vpi_vectors_are_simulator_owned_even_with_unspecified_request_storage() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-vector-ownership", |dir| {
        let executable = build_model(
            dir,
            "vpi_vector_ownership.sv",
            &fixture("vpi_vector_ownership.sv"),
            &["task $vpi_vector_probe(input logic [69:0] value)"],
        );
        let plugin = compile_plugin(dir, "vpi_vector_ownership.c");
        let output = run_plugin(dir, &executable, &plugin);
        assert!(
            output.status.success(),
            "VPI vector probe failed: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "vpi vector ownership ok\n"
        );
        assert!(
            output.stderr.is_empty(),
            "unexpected VPI stderr: {output:?}"
        );
        Ok(())
    })
    .expect("VPI vector ownership fixture should complete");
}

#[test]
fn vpi_borrowed_handles_expire_at_compile_size_and_call_callback_exit() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-call-lifetime", |dir| {
        let executable = build_model(
            dir,
            "vpi_call_lifetime.sv",
            &fixture("vpi_call_lifetime.sv"),
            &["function logic [7:0] $vpi_lifetime(input logic [7:0] value)"],
        );
        let plugin = compile_plugin(dir, "vpi_call_lifetime.c");
        let output = run_plugin(dir, &executable, &plugin);
        assert!(
            output.status.success(),
            "VPI lifetime probe failed: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "vpi borrowed handles ok 1\nresult=17\nvpi borrowed handles ok 2\nresult=17\n"
        );
        assert!(
            output.stderr.is_empty(),
            "unexpected VPI stderr: {output:?}"
        );
        Ok(())
    })
    .expect("VPI callback lifetime fixture should complete");
}

#[test]
fn vpi_time_query_honors_requested_format_and_scope() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-time-formats", |dir| {
        let executable = build_model(
            dir,
            "vpi_time_formats.sv",
            &fixture("vpi_time_formats.sv"),
            &["task $vpi_time_formats()"],
        );
        let plugin = compile_plugin(dir, "vpi_time_formats.c");
        let output = run_plugin(dir, &executable, &plugin);
        assert!(
            output.status.success(),
            "VPI time fixture failed: {output:?}"
        );
        assert_eq!(output.stdout, b"vpi time formats ok\n");
        assert!(
            output.stderr.is_empty(),
            "unexpected VPI stderr: {output:?}"
        );
        Ok(())
    })
    .expect("VPI time format fixture");
}

#[test]
fn vpi_array_metadata_validates_packed_and_real_element_shapes() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-array-metadata", |dir| {
        let source = include_str!("fixtures/sim/vpi/vpi_array_metadata.c");
        let executable = sim::build::build_model_cmake(dir, &[("vpi_array_metadata.c", source)])
            .map_err(|error| error.to_string())?;
        let output = sim_harness::run_executable_output(&executable)?;
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"vpi array metadata ok\n");
        assert!(output.stderr.is_empty(), "{output:?}");
        Ok(())
    })
    .expect("VPI array metadata validation");
}

#[test]
fn vpi_packed_catalog_decodes_on_first_use_and_rejects_corrupt_blobs() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-packed-catalog", |dir| {
        let source = include_str!("fixtures/sim/vpi/vpi_packed_catalog.c");
        let executable = sim::build::build_model_cmake(dir, &[("vpi_packed_catalog.c", source)])
            .map_err(|error| error.to_string())?;
        let output = sim_harness::run_executable_output(&executable)?;
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, b"vpi packed catalog ok\n");
        assert!(output.stderr.is_empty(), "{output:?}");
        Ok(())
    })
    .expect("VPI packed catalog decoding");
}

#[test]
fn vpi_partitioned_net_arrays_keep_declared_shapes_and_values() {
    sim_harness::with_frontend_temp_cwd("vpi-partitioned-nets", |dir| {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/sim/waveform/partitioned_nets.sv");
        let compiled = compile::compile_checked(&compile::CompileOpts {
            files: vec![source.to_string_lossy().into_owned()],
            top: Some("tb".to_owned()),
            ..Default::default()
        })
        .map_err(|error| error.to_string())?;
        let database =
            llg::core::db::Db::from_slang(&compiled.snapshot).map_err(|error| error.to_string())?;
        for options in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
            let value_config = sim::value_backend::ValueConfig::from_env()?;
            let generated = sim::codegen::generate_from_db_with_codegen_options(
                &database,
                &sim::codegen::CodegenOptions {
                    optimization: options,
                    value_config,
                    vpi: true,
                    // The fixture's own dump runs too (decision S47-D16).
                    wave_tasks: true,
                    ..Default::default()
                },
            )
            .map_err(|error| error.to_string())?;
            let executable = sim::build::build_model_cmake_with_opts(
                dir,
                &[("model.c", generated.model_c.as_str())],
                &sim::build::CmakeBuildOpts {
                    value_config,
                    ..Default::default()
                },
            )
            .map_err(|error| error.to_string())?;
            let plugin = compile_plugin(dir, "vpi_partitioned_nets.c");
            let output = run_plugin(dir, &executable, &plugin);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"vpi partitioned net shapes ok\n");
            assert!(output.stderr.is_empty(), "{output:?}");
        }
        Ok(())
    })
    .expect("VPI electrical range shapes");
}

/// Plain selected ports merge with their formal (A21-D5); both names of a
/// merged bit stay catalog nets with the merged value.
#[test]
fn vpi_merged_selected_formals_answer_both_names() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimization in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
        sim_harness::with_frontend_temp_cwd("vpi-merged-formals", |dir| {
            let executable = build_model_with_opts(
                dir,
                "vpi_merged_formals.sv",
                &fixture("vpi_merged_formals.sv"),
                &[],
                &optimization,
            );
            let plugin = compile_plugin(dir, "vpi_merged_formals.c");
            let output = run_plugin(dir, &executable, &plugin);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(output.stdout, b"vpi merged formals ok\n");
            Ok(())
        })
        .expect("VPI merged formals");
    }
}

/// Delayed gates driving the bits of one vector through merged output ports
/// commit as one batch when they mature together: a value-change callback on
/// the vector sees one change per batch with every new bit, and a formal still
/// changes once per batch for its own bit.
#[test]
fn vpi_vector_of_delayed_bit_drivers_changes_once_per_batch() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimization in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
        sim_harness::with_frontend_temp_cwd("vpi-batched-bits", |dir| {
            let executable = build_model_with_opts(
                dir,
                "vpi_batched_bits.sv",
                &fixture("vpi_batched_bits.sv"),
                &[],
                &optimization,
            );
            let plugin = compile_plugin(dir, "vpi_batched_bits.c");
            let output = run_plugin(dir, &executable, &plugin);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "2 q=00000000\n7 q=11111111\n12 q=00000000\nchanges of tb.g[3].s.q: 3\n"
            );
            Ok(())
        })
        .expect("VPI batched bits");
    }
}

/// Combinational members (decision T1-D15) under VPI (`vpi_members.c`): a
/// value-change callback on a member's net, reads of what members store, a
/// put into a member's input and a force and release of a variable a
/// continuous assignment drives, which the release re-establishes through
/// the member's redrive row. The lines are a trusted simulator's.
#[test]
fn vpi_reads_callbacks_puts_and_releases_reach_combinational_members() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimization in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
        sim_harness::with_frontend_temp_cwd("vpi-members", |dir| {
            let executable = build_model_with_opts(
                dir,
                "vpi_members.sv",
                &fixture("vpi_members.sv"),
                &[],
                &optimization,
            );
            let model = fs::read_to_string(dir.join("model.c")).expect("generated model");
            assert!(model.contains("LLG_REDRIVE_MEMBER"), "{model}");
            let plugin = compile_plugin(dir, "vpi_members.c");
            let output = run_plugin(dir, &executable, &plugin);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "0 change out=1\n1 read bus=10 out=1 v=1\n5 change out=4\n\
                 6 read bus=23 out=4 v=0\n10 change out=x\n11 read bus=XX out=x v=X\n\
                 15 change out=7\n16 read bus=76 out=7 v=7\n17 put src=9\n\
                 17 change out=a\n18 read bus=89 out=a v=8\n19 force v=f\n\
                 20 read bus=89 out=a v=f\n21 release v\n22 read bus=89 out=a v=8\n"
            );
            Ok(())
        })
        .expect("VPI members");
    }
}

/// Procedures of a model with the VPI catalog stay threads beside
/// combinational members (decision T1-D15, 37.40, 38.36.1): `always_comb`,
/// `always @*` and the initial procedure each start one; the continuous
/// assignment is a member function and starts none.
#[test]
fn vpi_procedures_stay_threads_beside_combinational_members() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-member-threads", |dir| {
        let executable = build_model(
            dir,
            "vpi_member_threads.sv",
            &fixture("vpi_member_threads.sv"),
            &[],
        );
        let model = fs::read_to_string(dir.join("model.c")).expect("generated model");
        assert!(model.contains("llg_comb_register(llg_comb_members, 1u, 1u);"));
        let plugin = compile_plugin(dir, "vpi_member_threads.c");
        let output = run_plugin(dir, &executable, &plugin);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "a=1 b=0 c=1 d=0\nthread starts: 3\n"
        );
        Ok(())
    })
    .expect("VPI member threads");
}

/// Net ports merge in a VPI model (decision A21-D6): a put, force or
/// release through the sink reaches the source, a callback on the sink sees
/// the source's driver change, and a merged port refuses port delays. A
/// port from a variable keeps its link; `--vpi-port-delays` keeps every
/// port separate, so the port takes delays.
#[test]
fn vpi_net_ports_merge_unless_port_delays_keep_them_separate() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let merged = "put on: on=1 u.o=1\n\
                  put u.c: clk=0 u.c=1\n\
                  changes of u.w: 1\n\
                  put u.w: wn=0 u.w=0\n\
                  force u.w: wn=0 u.w=0\n\
                  release u.w: wn=1 u.w=1\n\
                  port w delays: put error 3, get error 3, rise 0\n";
    let separate = "put on: on=1 u.o=0\n\
                    put u.c: clk=0 u.c=1\n\
                    changes of u.w: 1\n\
                    put u.w: wn=1 u.w=0\n\
                    force u.w: wn=1 u.w=0\n\
                    release u.w: wn=1 u.w=1\n\
                    port w delays: put error 0, get error 0, rise 3\n";
    for optimization in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
        for (port_delays, expected) in [(false, merged), (true, separate)] {
            sim_harness::with_frontend_temp_cwd("vpi-merged-ports", |dir| {
                let executable = build_model_with_port_delays(
                    dir,
                    "vpi_merged_ports.sv",
                    &fixture("vpi_merged_ports.sv"),
                    &["task $ports_check"],
                    &optimization,
                    port_delays,
                );
                let plugin = compile_plugin(dir, "vpi_merged_ports.c");
                let output = run_plugin(dir, &executable, &plugin);
                assert!(output.status.success(), "{output:?}");
                assert_eq!(
                    String::from_utf8_lossy(&output.stdout),
                    expected,
                    "--vpi-port-delays {port_delays}"
                );
                Ok(())
            })
            .expect("VPI merged ports");
        }
    }
}

#[test]
fn vpi_checker_instances_are_hierarchy_scopes() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    for optimization in [sim::opt::OptConfig::default(), sim::opt::OptConfig::none()] {
        sim_harness::with_frontend_temp_cwd("vpi-checker", |dir| {
            let executable = build_model_with_opts(
                dir,
                "vpi_checker.sv",
                &fixture("vpi_checker.sv"),
                &["task $vpi_checker"],
                &optimization,
            );
            let plugin = compile_plugin(dir, "vpi_checker.c");
            let output = run_plugin(dir, &executable, &plugin);
            assert!(output.status.success(), "VPI simulation failed: {output:?}");
            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "tb.u_chk def=outer_chk parent=tb vars=1\n\
                 tb.u_chk.u_inner def=inner_chk parent=tb.u_chk vars=1\n\
                 tb.u_chk.count=2\ntb.u_chk.u_inner.hits=2\n"
            );
            Ok(())
        })
        .expect("VPI checker fixture should complete");
    }
}

/// With stdout and stderr in one file (both fully buffered or not), a
/// vpi_printf line keeps its place before a later runtime note on stderr,
/// as `$display` lines do.
#[test]
fn vpi_printf_stays_ordered_with_runtime_notes_in_a_file() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-printf-order", |dir| {
        let executable = build_model(
            dir,
            "vpi_printf_order.sv",
            &fixture("vpi_printf_order.sv"),
            &["task $vpi_say(input int value)"],
        );
        let plugin = compile_plugin(dir, "vpi_printf_order.c");
        let log_path = dir.join("combined.log");
        let log = fs::File::create(&log_path).expect("create combined log");
        let status = Command::new(&executable)
            .env("LLG_VPI_PLUGIN", &plugin)
            .stdout(log.try_clone().expect("clone log handle"))
            .stderr(log)
            .status()
            .expect("generated model should run");
        assert!(status.success(), "VPI simulation failed: {status:?}");
        let combined = fs::read_to_string(&log_path).expect("read combined log");
        let lines: Vec<&str> = combined.lines().collect();
        let position = |text: &str| {
            lines
                .iter()
                .position(|line| line.starts_with(text))
                .unwrap_or_else(|| panic!("`{text}` missing from:\n{combined}"))
        };
        assert!(
            position("vpi_printf 1") < position("display 1"),
            "{combined}"
        );
        assert!(
            position("display 1") < position("vpi_printf 2"),
            "{combined}"
        );
        assert!(
            position("vpi_printf 2")
                < lines
                    .iter()
                    .position(|line| line.contains("[SIM-001]"))
                    .unwrap_or_else(|| panic!("`$finish` report missing from:\n{combined}")),
            "{combined}"
        );
        Ok(())
    })
    .expect("VPI printf order fixture should complete");
}

#[test]
fn vpi_registration_alone_leaves_the_catalog_for_first_use() {
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    sim_harness::with_frontend_temp_cwd("vpi-lazy-catalog", |dir| {
        let executable = build_model(
            dir,
            "vpi_lazy_catalog.sv",
            &fixture("vpi_lazy_catalog.sv"),
            &["task $lazy_probe()"],
        );
        // A catalog model links position-dependent on Linux, so its rows
        // need no load-time relocation; the plugin still finds the vpi_*
        // routines in the executable's exported symbols.
        if cfg!(target_os = "linux") {
            let header = fs::read(&executable).expect("read the model executable");
            assert_eq!(&header[..4], b"\x7fELF");
            assert_eq!(
                u16::from_le_bytes([header[16], header[17]]),
                2,
                "a catalog model is an ET_EXEC executable"
            );
        }
        let plugin = compile_plugin(dir, "vpi_lazy_catalog.c");
        let output = run_plugin(dir, &executable, &plugin);
        assert!(
            output.status.success(),
            "VPI lazy catalog fixture failed: {output:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "registered $lazy_probe systf=1\n\
             unindexed-handle=LLG_VPI_HANDLE\n\
             probe $lazy_probe\n\
             handles=1 callback=1 same-task=1\n\
             change w=5 at 1\n\
             t=2 a=5 w=5\n\
             change w=9 at 2\n\
             t=3 a=9 w=9\n"
        );
        assert!(
            output.stderr.is_empty(),
            "unexpected VPI stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    })
    .expect("VPI lazy catalog fixture should complete");
}
