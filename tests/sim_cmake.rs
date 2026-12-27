//! Integration tests for the CMake-based model builder (`sim::build`, the only supported build
//! path) and the `llg` driver's build-time generator, output-directory and toolchain options.
//! Library cases run with the CWD in a fresh harness temp dir; driver cases spawn `llg` with its
//! own. One shared mutex serializes CWD changes and the process-global `$LLG_CMAKE` mutation in
//! `missing_cmake_error`. cmake is probed once (`sim::build::cmake_available`); when absent, cases
//! print `SKIP: cmake not available` and return early. The explicit-generator case also skips when
//! cmake lacks that generator. `missing_cmake_error` needs no cmake and always runs.

use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use llg::core::compile;
use llg::sim;

#[path = "support/c_compiler.rs"]
mod c_compiler;
#[path = "support/sim.rs"]
mod sim_harness;

static TEST_LOCK: Mutex<()> = Mutex::new(());

/// The counter design from `tests/sim_counter.rs` (`sim_counter_end_to_end`).
const COUNTER_SV: &str = r#"module counter #(parameter WIDTH = 8, parameter [3:0] INIT = 4'h5) (
    input  logic clk, input logic rst_n,
    output logic [WIDTH-1:0] count, output logic done
);
    always @(posedge clk or negedge rst_n) begin
        if (!rst_n) count <= INIT;
        else count <= count + 1;
    end
    assign done = (count == 8'hff);
endmodule

module tb;
    reg clk; reg rst_n; wire [7:0] count; wire done;
    counter #(.WIDTH(8), .INIT(4'h5)) u(.clk(clk), .rst_n(rst_n), .count(count), .done(done));
    always #5 clk = ~clk;
    initial begin
        clk = 0;
        rst_n = 1;
        #1 rst_n = 0;
        #3 rst_n = 1;
        #30 $display("count=%0d done=%b", count, done);
        #10 $display("count=%0d done=%b", count, done);
        $finish;
    end
endmodule
"#;

const EXPECTED_STDOUT: &str = "count=8 done=0\ncount=9 done=0\n";

/// Generator for the explicit-`-G` case, distinct from the default Ninja.
/// Windows uses NMake: "Unix Makefiles" there runs recipes through an MSYS
/// `sh` (Git's `gmake`), which rewrites MSVC options such as `/nologo` into
/// paths (`C:/Program Files/Git/nologo`), so `link` fails with LNK1181.
#[cfg(windows)]
const GENERATOR: &str = "NMake Makefiles";
#[cfg(not(windows))]
const GENERATOR: &str = "Unix Makefiles";

/// Minimal stand-in model source; only used where cmake must fail *before*
/// compiling anything.
const STUB_MODEL_C: &str = "#define LLG_MODEL_VALUE_ABI 5\n#define LLG_MODEL_VALUE_BACKEND 1\n#define LLG_MODEL_COMPACT_KERNELS 1\nint main(void) { return 0; }\n";

fn fresh_dir(tag: &str) -> sim_harness::TempDir {
    sim_harness::TempDir::new(&format!("sim-cmake-{tag}")).expect("create temp dir")
}

#[test]
fn generated_release_has_one_explicit_optimization_level() {
    use sim::build::{CmakeBuildOpts, ModelOptLevel};
    let dir = fresh_dir("optimization");
    for level in [
        ModelOptLevel::O0,
        ModelOptLevel::O1,
        ModelOptLevel::O2,
        ModelOptLevel::O3,
        ModelOptLevel::Os,
    ] {
        let opts = CmakeBuildOpts {
            model_opt_level: level,
            ..Default::default()
        };
        sim::build::generate_model_sources_with_opts(
            dir.path(),
            &[("model.c", STUB_MODEL_C)],
            &opts,
        )
        .unwrap();
        let cmake = std::fs::read_to_string(dir.path().join("CMakeLists.txt")).unwrap();
        assert!(cmake.contains("set(CMAKE_C_FLAGS_RELEASE \"-DNDEBUG\")"));
        assert!(cmake.contains("set(CMAKE_C_FLAGS_RELEASE \"/DNDEBUG\")"));
        assert_eq!(cmake.matches(level.gnu_flag()).count(), 1);
        assert_eq!(cmake.matches(level.msvc_flag()).count(), 1);
        if level != ModelOptLevel::O3 {
            assert!(!cmake.contains("-O3"));
        }
    }
}

#[test]
#[cfg(unix)]
fn configured_release_preserves_flag_order_without_accumulating_levels() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("optimization-configure");
    let opts = sim::build::CmakeBuildOpts {
        model_opt_level: sim::build::ModelOptLevel::O1,
        ..Default::default()
    };
    sim::build::generate_model_sources_with_opts(dir.path(), &[("model.c", STUB_MODEL_C)], &opts)
        .unwrap();
    for extra in ["", "", "-O0"] {
        let output = Command::new("cmake")
            .arg("-S")
            .arg(dir.path())
            .arg("-B")
            .arg(dir.path().join("build"))
            .arg("-DCMAKE_EXPORT_COMPILE_COMMANDS=ON")
            .arg(format!("-DCMAKE_C_FLAGS:STRING={extra}"))
            .output()
            .expect("configure generated project");
        assert!(output.status.success(), "{output:?}");
        let commands: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("build/compile_commands.json")).unwrap(),
        )
        .unwrap();
        for entry in commands.as_array().unwrap() {
            let command = entry["command"].as_str().unwrap();
            let flags: Vec<_> = command.split_whitespace().collect();
            assert_eq!(
                flags.iter().filter(|flag| **flag == "-O1").count(),
                1,
                "{command}"
            );
            assert!(!flags.contains(&"-O3"), "{command}");
            assert!(flags.contains(&"-DNDEBUG"), "{command}");
            if !extra.is_empty() {
                let base = flags.iter().position(|flag| *flag == "-O1").unwrap();
                let user = flags.iter().position(|flag| *flag == "-O0").unwrap();
                assert!(base < user, "{command}");
            } else {
                assert_eq!(
                    flags.iter().filter(|flag| flag.starts_with("-O")).count(),
                    1,
                    "{command}"
                );
            }
        }
    }
}

#[test]
fn generated_sources_keep_value_runtime_as_a_separate_translation_unit() {
    let dir = fresh_dir("value-sources");
    let extra = [("model.c", STUB_MODEL_C)];
    sim::build::generate_model_sources(dir.path(), &extra).expect("generate model sources");
    std::fs::write(dir.path().join("stale.c"), "stale").expect("write stale source");
    for stale in ["aco.h", "aco.c", "acosw.S", "aco_assert_override.h"] {
        std::fs::write(dir.path().join(stale), "stale").expect("write stale coroutine source");
    }
    sim::build::generate_model_sources(dir.path(), &extra).expect("regenerate model sources");

    let (header, source) =
        sim::rt::value_sources_for(sim::value_backend::ValueConfig::default().backend);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("llg_value.h")).unwrap(),
        header
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("llg_value.c")).unwrap(),
        source
    );
    let (rng_header, rng_source) = sim::rt::rng_sources();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("llg_rng.h")).unwrap(),
        rng_header
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("llg_rng.c")).unwrap(),
        rng_source
    );
    let (coroutine_header, coroutine_source) = sim::rt::coroutine_sources();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("llg_co.h")).unwrap(),
        coroutine_header
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("llg_co.c")).unwrap(),
        coroutine_source
    );
    assert!(!dir.path().join("stale.c").exists());
    for stale in ["aco.h", "aco.c", "acosw.S", "aco_assert_override.h"] {
        assert!(
            !dir.path().join(stale).exists(),
            "regeneration retained stale {stale}"
        );
    }
    let cmake = std::fs::read_to_string(dir.path().join("CMakeLists.txt")).unwrap();
    // The value units follow llg_value.c, ahead of the scheduler unit
    // (code placement, src/sim/rt/readme.md).
    assert!(
        cmake.contains("add_library(llg_runtime STATIC llg_value.c value_gmp/")
            && cmake
                .contains(" llg_rng.c llg_constraint.c llg_co.c llg_rt.c llg_random.c llg_vpi.c")
            && cmake.contains("add_executable(sim model.c)")
    );
    assert!(cmake.contains("project(llg_sim_model C)"));
    assert!(!cmake.contains("project(llg_sim_model C ASM)"));
    // The CMake estimate must match the runtime header's 640 KiB default.
    assert!(cmake.contains("set(LLG_HOST_STACK_ESTIMATE_BYTES 655360 CACHE STRING"));
    let (runtime_header, _) = sim::rt::runtime_sources();
    assert!(
        runtime_header.contains("#define LLG_HOST_STACK_MEASURED_BYTES (367u * 1024u)")
            && runtime_header
                .contains("#define LLG_HOST_STACK_FOREIGN_HEADROOM_BYTES (256u * 1024u)")
    );
    assert!(cmake.contains("set(LLG_HOST_STACK_RESERVE_BYTES 1048576)"));
    assert!(
        cmake.contains("target_link_options(sim PRIVATE /STACK:${LLG_HOST_STACK_RESERVE_BYTES})")
    );
    assert!(cmake.contains(
        "set_source_files_properties(llg_co.c PROPERTIES COMPILE_DEFINITIONS LLG_CO_HOST_ALLOC=1)"
    ));
    assert!(cmake.contains(
        "set_source_files_properties(model.c PROPERTIES COMPILE_OPTIONS \"-Wno-misleading-indentation;$<$<C_COMPILER_ID:GNU>:-fno-devirtualize>;$<$<C_COMPILER_ID:Clang,AppleClang>:-fbracket-depth=32768>;$<$<C_COMPILER_ID:Clang,AppleClang>:-fno-global-isel>;$<$<AND:$<C_COMPILER_ID:GNU>,$<STREQUAL:${LLG_MODEL_PGO},USE>>:-Werror=missing-profile>\")"
    ));
    assert!(cmake.contains("if(LLG_RUNTIME_LIBRARY)"));
    // Profile-guided builds are off unless the configure asks for them.
    assert!(cmake.contains("if(NOT DEFINED LLG_MODEL_PGO)\n  set(LLG_MODEL_PGO OFF)\nendif()"));
    assert!(!cmake.contains("target_compile_definitions(sim PRIVATE LLG_MODEL_STACK_VALUES"));
    let (runtime_header, runtime_source) = sim::rt::runtime_sources();
    assert!(runtime_header.contains("#include \"llg_value.h\""));
    assert!(!runtime_source.contains("#include \"llg_value.c\""));
}

#[test]
fn mixed_process_and_coroutine_abis_fail_to_build_or_link() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("mixed-abi");
    let stale_model = r#"#define LLG_MODEL_VALUE_ABI 5
#define LLG_MODEL_VALUE_BACKEND 1
#define LLG_MODEL_COMPACT_KERNELS 1
#define LLG_MODEL_PROCESS_ABI 1
#include "llg_rt.h"
int main(void) { return 0; }
"#;
    let error = sim::build::build_model_cmake(dir.path(), &[("model.c", stale_model)])
        .expect_err("a stale generated-model process ABI must not compile");
    assert!(matches!(&error, sim::build::BuildError::Compile { .. }));
    assert!(
        error.contains("generated model process ABI does not match llg_rt.h"),
        "unexpected stale-model failure: {error}"
    );

    let compiler = c_compiler::host_c_compiler();
    let msvc = c_compiler::is_msvc(&compiler);
    if !c_compiler::c_compiler_available(&compiler) {
        eprintln!("SKIP: C compiler `{compiler}` not available for mixed-link ABI probe");
        return;
    }

    let link_dir = dir.path().join("link");
    let stale_dir = link_dir.join("stale");
    std::fs::create_dir_all(&stale_dir).expect("create stale runtime directory");
    let (header, implementation) = sim::rt::coroutine_sources();
    std::fs::write(link_dir.join("llg_co.h"), header).expect("write current coroutine header");
    std::fs::write(
        stale_dir.join("llg_co.h"),
        header.replace(
            "#define LLG_CO_ABI_VERSION 1",
            "#define LLG_CO_ABI_VERSION 0",
        ),
    )
    .expect("write stale coroutine header");
    std::fs::write(stale_dir.join("llg_co.c"), implementation)
        .expect("write stale coroutine runtime");
    std::fs::write(
        link_dir.join("model.c"),
        "#include \"llg_co.h\"\nint main(void) { llg_co_arena_t arena = {0}; llg_co_arena_release(&arena); return 0; }\n",
    )
    .expect("write current coroutine model");

    let object = if msvc { "obj" } else { "o" };
    let stale_object = link_dir.join(format!("stale.{object}"));
    let model_object = link_dir.join(format!("model.{object}"));
    for (directory, source, output) in [
        (&stale_dir, "llg_co.c", &stale_object),
        (&link_dir, "model.c", &model_object),
    ] {
        let mut command = Command::new(&compiler);
        command.current_dir(directory);
        if msvc {
            command
                .args(["/nologo", "/std:c11", "/I.", "/c", source])
                .arg(format!("/Fo{}", output.display()));
        } else {
            command
                .args(["-std=c11", "-I.", "-c", source, "-o"])
                .arg(output);
        }
        let result = command
            .output()
            .expect("run C compiler for mixed-link ABI probe");
        assert!(
            result.status.success(),
            "compile {source} failed:\n{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let executable = link_dir.join(format!("mixed-abi{}", std::env::consts::EXE_SUFFIX));
    let mut link = Command::new(&compiler);
    link.args([model_object.as_os_str(), stale_object.as_os_str()]);
    if msvc {
        // link.exe reports the unresolved symbol on stdout (LNK2019).
        link.arg("/nologo")
            .arg(format!("/Fe{}", executable.display()));
    } else {
        link.arg("-o").arg(&executable);
    }
    let link = link.output().expect("link mixed coroutine ABI probe");
    assert!(
        !link.status.success(),
        "a model requesting _abi1 unexpectedly linked to an _abi0 runtime"
    );
    let diagnostic = format!(
        "{}\n{}",
        String::from_utf8_lossy(&link.stdout),
        String::from_utf8_lossy(&link.stderr)
    );
    assert!(
        diagnostic.contains("llg_co_arena_release_abi1"),
        "mixed-link failure did not name the versioned symbol: {diagnostic}"
    );
}

/// Whether the host cmake lists `generator` as an available `-G` backend
/// (`cmake --help` prints the generator table on stdout).
fn generator_supported(generator: &str) -> bool {
    let mut command = Command::new(std::env::var("LLG_CMAKE").unwrap_or_else(|_| "cmake".into()));
    command.arg("--help");
    sim_harness::run_command(&mut command, Duration::from_secs(30))
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains(generator))
        .unwrap_or(false)
}

/// Compile + codegen the counter design in an isolated CWD.
fn compile_counter(dir: &std::path::Path) -> Result<sim::codegen::GeneratedModel, String> {
    let src = dir.join("counter.sv");
    std::fs::write(&src, COUNTER_SV).expect("write source");
    let out = compile::compile(&compile::CompileOpts {
        files: vec![src.to_string_lossy().into_owned()],
        top: Some("tb".to_string()),
        ..Default::default()
    })
    .map_err(|e| format!("compile: {e}"))?;
    if !out.ok() {
        return Err(format!("compile diagnostics: {:?}", out.diagnostics));
    }
    let db =
        llg::core::db::Db::from_slang(&out.snapshot).map_err(|error| format!("db: {error}"))?;
    sim::codegen::generate(&db).map_err(|e| format!("codegen: {e}"))
}

/// Run a built simulator executable and return its captured stdout.
fn run_sim(exe: &std::path::Path) -> Result<String, String> {
    sim_harness::run_executable(exe)
}

/// Library level: compile → codegen → `build_model_cmake` → run, asserting the
/// exact counter trace.
#[test]
fn end_to_end_cmake() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("end-to-end");
    let result = sim_harness::with_cwd(dir.path(), || {
        let gen = compile_counter(dir.path())?;
        let exe = sim::build::build_model_cmake(dir.path(), &[("model.c", gen.model_c.as_str())])
            .map_err(|e| format!("cmake build: {e}"))?;
        run_sim(&exe)
    });

    let stdout = result.expect("cmake-built simulation should run");
    assert_eq!(stdout, EXPECTED_STDOUT);
}

/// The sections and function symbols of a little-endian ELF64 image: name,
/// address and size. Compiler clones keep their suffix (`.isra.0`, `.cold`).
#[cfg(target_os = "linux")]
#[allow(clippy::type_complexity)]
fn elf_layout(image: &[u8]) -> (Vec<(String, u64, u64)>, Vec<(String, u64, u64)>) {
    let word = |at: usize, bytes: usize| {
        image[at..at + bytes]
            .iter()
            .rev()
            .fold(0u64, |value, &byte| value << 8 | u64::from(byte))
    };
    let text = |at: usize| {
        let name = &image[at..];
        let end = name
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(name.len());
        String::from_utf8_lossy(&name[..end]).into_owned()
    };
    assert_eq!(
        &image[..6],
        b"\x7fELF\x02\x01",
        "a little-endian ELF64 image"
    );
    let (table, entry, count) = (word(0x28, 8), word(0x3a, 2), word(0x3c, 2));
    let header = |index: u64| (table + index * entry) as usize;
    let section_names = word(header(word(0x3e, 2)) + 0x18, 8) as usize;
    let mut sections = Vec::new();
    let mut functions = Vec::new();
    for index in 0..count {
        let section = header(index);
        sections.push((
            text(section_names + word(section, 4) as usize),
            word(section + 0x10, 8),
            word(section + 0x20, 8),
        ));
        // SHT_SYMTAB
        if word(section + 4, 4) != 2 {
            continue;
        }
        let names = word(header(word(section + 0x28, 4)) + 0x18, 8) as usize;
        let (start, size, step) = (
            word(section + 0x18, 8),
            word(section + 0x20, 8),
            word(section + 0x38, 8),
        );
        for symbol in (start..start + size)
            .step_by(step as usize)
            .map(|at| at as usize)
        {
            // STT_FUNC
            if image[symbol + 4] & 0xf == 2 && word(symbol + 8, 8) != 0 {
                functions.push((
                    text(names + word(symbol, 4) as usize),
                    word(symbol + 8, 8),
                    word(symbol + 16, 8),
                ));
            }
        }
    }
    (sections, functions)
}

/// Code placement (`src/sim/rt/readme.md#code-placement`): a model built with
/// GCC or Clang and GNU ld follows its `llg_placement.ld`. The functions the
/// scheduler unit marks come first, from a page boundary, in the script's
/// order, each on a 64-byte line, and nothing else lies among them; the
/// runtime units follow from the next page, the model's code from the page
/// after them, and the runtime's cold parts lie behind the model.
#[cfg(target_os = "linux")]
#[test]
fn built_model_places_the_runtime_by_its_placement_script() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("placement");
    let exe = sim_harness::with_cwd(dir.path(), || {
        let gen = compile_counter(dir.path())?;
        sim::build::build_model_cmake(dir.path(), &[("model.c", gen.model_c.as_str())])
            .map_err(|e| format!("cmake build: {e}"))
    })
    .expect("cmake-built model");
    let path = dir.path().join("llg_placement.ld");
    let script = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}; model at {}", path.display(), exe.display()));
    let order: Vec<&str> = script
        .lines()
        .filter_map(|line| line.trim().strip_prefix("*(.text."))
        .filter_map(|rest| rest.split_once(' ').map(|(name, _)| name))
        .collect();
    assert!(order.contains(&"llg_rt_run") && order.contains(&"domain_turn"));
    let rank = |name: &str| {
        let base = name.split('.').next().unwrap_or(name);
        order.iter().position(|placed| *placed == base)
    };
    let image = std::fs::read(&exe).expect("read the model executable");
    let (sections, functions) = elf_layout(&image);
    let section = |name: &str| {
        sections
            .iter()
            .find(|(section, _, _)| section == name)
            .map(|(_, address, size)| (*address, address + size))
            .unwrap_or_else(|| panic!("{name} in {sections:?}"))
    };
    let (hot, runtime, model, cold) = (
        section(".text.llg_hot"),
        section(".text.llg_rt"),
        section(".text"),
        section(".text.llg_cold"),
    );
    assert_eq!(hot.0 % 4096, 0, "the marked functions start a page");
    assert_eq!(runtime.0, hot.1, "the runtime units follow them");
    assert_eq!(runtime.0 % 4096, 0, "from a page boundary");
    assert_eq!(model.0, runtime.1, "the model's code follows the runtime");
    assert_eq!(model.0 % 4096, 0, "from a page boundary");
    assert!(
        cold.0 >= model.1,
        "the runtime's cold parts lie behind the model"
    );
    let within = |address: u64, (start, end): (u64, u64)| start <= address && address < end;
    let mut placed: Vec<&(String, u64, u64)> = functions
        .iter()
        .filter(|(_, address, _)| within(*address, hot))
        .collect();
    placed.sort_by_key(|(_, address, _)| *address);
    assert!(placed.len() > 1, "{placed:?}");
    for (name, address, _) in &placed {
        assert!(rank(name).is_some(), "{name} at {address:#x} is not marked");
        assert_eq!(address % 64, 0, "{name} starts a cache line");
    }
    for pair in placed.windows(2) {
        assert!(
            rank(&pair[0].0) <= rank(&pair[1].0),
            "script order: {pair:?}"
        );
    }
    for (name, address, _) in &functions {
        if rank(name).is_some() {
            if name.ends_with(".cold") {
                assert!(
                    within(*address, cold),
                    "{name} at {address:#x} lies behind the model"
                );
            } else {
                assert!(
                    within(*address, hot),
                    "{name} at {address:#x} is outside the block"
                );
            }
        }
    }
    assert!(
        functions
            .iter()
            .any(|(name, address, _)| name == "main" && within(*address, model)),
        "the model's main lies in .text"
    );
}

/// Ceiling for the from-scratch build in the test below: several times its `--parallel` duration,
/// as headroom for a loaded runner (a serial build took 77-125 s on a 4-CPU CI job).
const SELF_CONTAINED_BUILD_TIMEOUT: Duration = Duration::from_secs(300);

/// A source-only export must compile without injecting the cached runtime
/// archive, so every packaged runtime translation unit is exercised. The
/// commands are the plain `cmake` ones a user would type, plus `--parallel`.
#[test]
fn generated_sources_build_as_a_self_contained_cmake_project() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("self-contained");
    let gen = compile_counter(dir.path()).expect("compile counter");
    let project = dir.path().join("project");
    sim::build::generate_model_sources(&project, &gen.sources())
        .expect("generate self-contained model sources");
    assert_eq!(
        std::fs::read_to_string(project.join("model.symbols.tsv")).unwrap(),
        gen.symbols_tsv
    );

    let cmake = std::env::var("LLG_CMAKE").unwrap_or_else(|_| "cmake".to_owned());
    let build = project.join("build");
    let mut configure = Command::new(&cmake);
    configure
        .args(["-S"])
        .arg(&project)
        .args(["-B"])
        .arg(&build)
        .arg("-DCMAKE_BUILD_TYPE=Release");
    let output = sim_harness::run_command(&mut configure, Duration::from_secs(60))
        .expect("configure self-contained model");
    assert!(
        output.status.success(),
        "self-contained configure failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let mut compile = Command::new(&cmake);
    compile
        .arg("--build")
        .arg(&build)
        .args(["--config", "Release", "--parallel"])
        .arg(sim_harness::cmake_build_jobs());
    let output = sim_harness::run_command(&mut compile, SELF_CONTAINED_BUILD_TIMEOUT)
        .expect("build self-contained model");
    assert!(
        output.status.success(),
        "self-contained build failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let executable_name = format!("sim{}", std::env::consts::EXE_SUFFIX);
    let candidates = [
        build.join("bin").join(&executable_name),
        build.join("bin/Release").join(&executable_name),
    ];
    let executable = candidates
        .iter()
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| {
            panic!(
                "self-contained simulator not found under {}",
                build.display()
            )
        });
    assert_eq!(run_sim(executable).unwrap(), EXPECTED_STDOUT);
}

#[test]
fn generated_symbol_maps_are_replaced_and_pruned_with_the_source_set() {
    let dir = fresh_dir("symbol-map");
    let sources = [
        ("model.c", STUB_MODEL_C),
        ("model.symbols.tsv", "short\toriginal_long_name\n"),
    ];
    sim::build::generate_model_sources(dir.path(), &sources).unwrap();
    let map = dir.path().join("model.symbols.tsv");
    assert_eq!(std::fs::read_to_string(&map).unwrap(), sources[1].1);
    let cmake = std::fs::read_to_string(dir.path().join("CMakeLists.txt")).unwrap();
    assert!(!cmake.contains("model.symbols.tsv"));
    sim::build::generate_model_sources(
        dir.path(),
        &[("model.c", STUB_MODEL_C), ("model.symbols.tsv", "")],
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&map).unwrap(), "");
    sim::build::generate_model_sources(dir.path(), &[("model.c", STUB_MODEL_C)]).unwrap();
    assert!(!map.exists());
}

/// Library level with an explicit generator backend:
/// `CmakeBuildOpts { generator: Some(...) }` must reach cmake as `-G` and
/// still produce a working executable.
#[test]
fn explicit_generator_build_and_run() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    if !generator_supported(GENERATOR) {
        eprintln!("SKIP: generator {GENERATOR:?} not supported by host cmake");
        return;
    }
    let dir = fresh_dir("explicit-generator");
    let result = sim_harness::with_cwd(dir.path(), || {
        let gen = compile_counter(dir.path())?;
        let opts = sim::build::CmakeBuildOpts {
            generator: Some(GENERATOR.to_string()),
            ..Default::default()
        };
        let exe = sim::build::build_model_cmake_with_opts(
            dir.path(),
            &[("model.c", gen.model_c.as_str())],
            &opts,
        )
        .map_err(|e| format!("cmake build: {e}"))?;
        run_sim(&exe)
    });

    let stdout = result.expect("explicit-generator simulation should run");
    assert_eq!(stdout, EXPECTED_STDOUT);
}

/// A caller-provided compiler launcher reaches both the cached runtime build
/// and the per-model compile. POSIX `env` is a transparent executable launcher
/// and avoids requiring an optional compiler-cache package on test hosts.
#[cfg(unix)]
#[test]
fn explicit_launcher_build_and_run() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("explicit-launcher");
    let result = sim_harness::with_cwd(dir.path(), || {
        let generated = compile_counter(dir.path())?;
        let opts = sim::build::CmakeBuildOpts {
            launcher: Some("env".to_owned()),
            ..Default::default()
        };
        let executable = sim::build::build_model_cmake_with_opts(
            dir.path(),
            &[("model.c", generated.model_c.as_str())],
            &opts,
        )
        .map_err(|error| format!("cmake build: {error}"))?;
        run_sim(&executable)
    });

    assert_eq!(
        result.expect("launcher-built simulation should run"),
        EXPECTED_STDOUT
    );
}

/// `$LLG_C_LAUNCHER` selects the compiler launcher when the option is unset,
/// reaching the runtime archive and the model compile; an explicit option wins
/// and an explicit empty option suppresses the variable. Recording shell
/// scripts stand in for `ccache` and forward to the real compiler.
#[cfg(unix)]
#[test]
fn launcher_environment_variable_and_option_precedence() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("launcher-env");
    let recorder = |name: &str| {
        let log = dir.path().join(format!("{name}.log"));
        let script = dir.path().join(format!("{name}.sh"));
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec \"$@\"\n",
                log.display()
            ),
        )
        .expect("write launcher");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("mark launcher executable");
        (script.to_string_lossy().into_owned(), log)
    };
    let (from_env, env_log) = recorder("from-env");
    let (from_option, option_log) = recorder("from-option");
    let build = |name: &str, launcher: Option<String>| {
        let model_dir = dir.path().join(name);
        std::fs::create_dir(&model_dir).expect("create model directory");
        sim_harness::with_cwd(dir.path(), || {
            let generated = compile_counter(&model_dir)?;
            let opts = sim::build::CmakeBuildOpts {
                launcher,
                runtime_cache_dir: Some(dir.path().join(format!("{name}-runtime-cache"))),
                ..Default::default()
            };
            sim::build::build_model_cmake_with_opts(
                &model_dir,
                &[("model.c", generated.model_c.as_str())],
                &opts,
            )
            .map_err(|error| format!("cmake build: {error}"))
        })
        .expect("launcher build should succeed")
    };
    let logged = |log: &std::path::Path| std::fs::read_to_string(log).unwrap_or_default();

    let _env = EnvVarGuard::set("LLG_C_LAUNCHER", &from_env);
    let executable = build("env-only", None);
    assert_eq!(run_sim(&executable).unwrap(), EXPECTED_STDOUT);
    let env_calls = logged(&env_log);
    assert!(env_calls.contains("model.c"), "model compile: {env_calls}");
    assert!(
        env_calls.contains("llg_runtime") || env_calls.contains("llg_rt"),
        "runtime archive compile: {env_calls}"
    );

    let calls_before = env_calls.lines().count();
    build("option-wins", Some(from_option));
    assert!(logged(&option_log).contains("model.c"));
    assert_eq!(logged(&env_log).lines().count(), calls_before);

    build("empty-option", Some(String::new()));
    assert_eq!(logged(&env_log).lines().count(), calls_before);
}

/// The driver ranks the launcher as `--launcher` > `$LLG_C_LAUNCHER` >
/// `build.launcher` (the shared command line > environment > config rule).
/// Each case uses a fresh out directory and runtime cache so its compiles run.
#[cfg(unix)]
#[test]
fn driver_launcher_precedence_is_cli_then_environment_then_config() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("driver-launcher");
    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");
    let recorder = |name: &str| {
        let log = dir.path().join(format!("{name}.log"));
        let script = dir.path().join(format!("{name}.sh"));
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec \"$@\"\n",
                log.display()
            ),
        )
        .expect("write launcher");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .expect("mark launcher executable");
        (script.to_string_lossy().into_owned(), log)
    };
    let (from_config, config_log) = recorder("from-config");
    let (from_env, env_log) = recorder("from-env");
    let (from_cli, cli_log) = recorder("from-cli");
    std::fs::write(
        dir.path().join("llg.toml"),
        format!("schema_version = 1\n[build]\nlauncher = \"{from_config}\"\n"),
    )
    .expect("write config");
    let run = |name: &str, environment: Option<&str>, cli_launcher: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
        command
            .args(["--config", "llg.toml", "--top", "tb", "--out-dir", name])
            .arg("--runtime-cache")
            .arg(dir.path().join(format!("{name}-runtime-cache")));
        if let Some(launcher) = cli_launcher {
            command.args(["--launcher", launcher]);
        }
        command
            .arg("counter.sv")
            .env_remove(sim::build::C_LAUNCHER_ENV)
            .current_dir(dir.path());
        if let Some(launcher) = environment {
            command.env(sim::build::C_LAUNCHER_ENV, launcher);
        }
        let output = sim_harness::run_command(&mut command, Duration::from_secs(120))
            .expect("llg should start");
        assert!(
            output.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), EXPECTED_STDOUT);
    };
    let used = |log: &std::path::Path| log.is_file();

    run("config-only", None, None);
    assert!(used(&config_log) && !used(&env_log) && !used(&cli_log));
    std::fs::remove_file(&config_log).unwrap();

    run("env-over-config", Some(&from_env), None);
    assert!(used(&env_log) && !used(&config_log) && !used(&cli_log));
    std::fs::remove_file(&env_log).unwrap();

    run("cli-over-env", Some(&from_env), Some(&from_cli));
    assert!(used(&cli_log) && !used(&env_log) && !used(&config_log));
    std::fs::remove_file(&cli_log).unwrap();

    run("empty-env-is-unset", Some(""), None);
    assert!(used(&config_log) && !used(&env_log) && !used(&cli_log));
}

/// Both `cmake --build` invocations (runtime archive and model) must carry
/// `--parallel <N>`. A recording wrapper stands in for the cmake program and
/// forwards to the real one.
#[cfg(unix)]
#[test]
fn model_and_runtime_builds_pass_parallel_jobs() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("parallel-jobs");
    let log = dir.path().join("cmake-args.log");
    let wrapper = dir.path().join("cmake-wrapper.sh");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec cmake \"$@\"\n",
            log.display()
        ),
    )
    .expect("write wrapper");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755))
        .expect("mark wrapper executable");
    let model_dir = dir.path().join("model");
    std::fs::create_dir(&model_dir).expect("create model directory");
    let result = sim_harness::with_cwd(dir.path(), || {
        let generated = compile_counter(&model_dir)?;
        let opts = sim::build::CmakeBuildOpts {
            cmake: Some(wrapper.to_string_lossy().into_owned()),
            runtime_cache_dir: Some(dir.path().join("runtime-cache")),
            build_jobs: Some(3),
            ..Default::default()
        };
        sim::build::build_model_cmake_with_opts(
            &model_dir,
            &[("model.c", generated.model_c.as_str())],
            &opts,
        )
        .map_err(|error| format!("cmake build: {error}"))
    });
    result.expect("wrapped build should succeed");

    let log = std::fs::read_to_string(&log).expect("wrapper log");
    let builds: Vec<&str> = log
        .lines()
        .filter(|line| line.starts_with("--build "))
        .collect();
    assert_eq!(builds.len(), 2, "runtime and model builds: {log}");
    assert!(
        builds
            .iter()
            .all(|line| line.contains("--config Release --parallel 3")),
        "{log}"
    );
    assert!(
        builds
            .iter()
            .any(|line| line.ends_with("--target llg_runtime")),
        "{log}"
    );
}

/// An unsupported generator name must surface as a clear error from the
/// cmake configure step.
#[test]
fn invalid_generator_error() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    if generator_supported("No Such Generator") {
        eprintln!("SKIP: host cmake unexpectedly accepts the probe generator name");
        return;
    }
    let dir = fresh_dir("invalid_gen");

    let opts = sim::build::CmakeBuildOpts {
        generator: Some("No Such Generator".to_string()),
        ..Default::default()
    };
    let result =
        sim::build::build_model_cmake_with_opts(dir.path(), &[("model.c", STUB_MODEL_C)], &opts);

    let err = result.expect_err("unsupported generator must fail the configure step");
    assert!(matches!(&err, sim::build::BuildError::Configure { .. }));
    assert!(err.contains("cmake configure failed"), "error: {err}");
}

/// The `CMakeFiles/<version>` platform directory of a configured tree.
fn platform_dir(build: &std::path::Path) -> std::path::PathBuf {
    std::fs::read_dir(build.join("CMakeFiles"))
        .expect("configured tree has CMakeFiles")
        .map(|entry| entry.expect("read CMakeFiles").path())
        .find(|path| path.join("CMakeSystem.cmake").is_file())
        .expect("configured tree has a platform directory")
}

/// Whether CMake identified the compiler in this tree instead of reusing a
/// seed: detection leaves its `CompilerIdC` scratch project behind.
fn ran_compiler_detection(build: &std::path::Path) -> bool {
    platform_dir(build).join("CompilerIdC").exists()
}

/// Whether `path` is one of the runtime cache root's auxiliary children.
fn is_aux_dir(path: &std::path::Path) -> bool {
    path.file_name().is_some_and(|name| {
        sim::build::RUNTIME_CACHE_AUX_DIRS
            .iter()
            .any(|aux| name == std::ffi::OsStr::new(aux))
    })
}

/// Published toolchain seeds (entries with a `ready` marker) under a runtime
/// cache root.
fn published_seeds(cache: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut seeds: Vec<_> = std::fs::read_dir(cache.join(sim::build::TOOLCHAIN_SEED_DIR))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir() && path.join("ready").is_file())
                .collect()
        })
        .unwrap_or_default();
    seeds.sort();
    seeds
}

/// Build the counter in `model_dir` with `opts` and return its output.
fn build_counter(
    dir: &std::path::Path,
    model_dir: &std::path::Path,
    opts: &sim::build::CmakeBuildOpts,
) -> Result<String, String> {
    sim_harness::with_cwd(dir, || {
        // Inside `dir`, so a relative `model_dir` lands there.
        std::fs::create_dir_all(model_dir).map_err(|error| error.to_string())?;
        let generated = compile_counter(model_dir)?;
        let exe = sim::build::build_model_cmake_with_opts(
            model_dir,
            &[("model.c", generated.model_c.as_str())],
            opts,
        )
        .map_err(|error| format!("cmake build: {error}"))?;
        run_sim(&exe)
    })
}

/// Fresh model trees reuse one published toolchain detection: the runtime
/// archive and both models build and run correctly, and none of their trees
/// identifies the compiler again (the probe that published the seed did).
#[test]
fn fresh_model_trees_reuse_the_toolchain_detection_seed() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("toolchain-seed");
    let cache = dir.path().join("runtime-cache");
    let opts = sim::build::CmakeBuildOpts {
        runtime_cache_dir: Some(cache.clone()),
        ..Default::default()
    };
    for model in ["first", "second"] {
        let model_dir = dir.path().join(model);
        let stdout = build_counter(dir.path(), &model_dir, &opts).expect("seeded model runs");
        assert_eq!(stdout, EXPECTED_STDOUT, "{model}");
        assert!(
            !ran_compiler_detection(&model_dir.join("build")),
            "{model} model tree identified the compiler again"
        );
    }
    let seeds = published_seeds(&cache);
    assert_eq!(seeds.len(), 1, "one toolchain, one seed: {seeds:?}");
    assert!(!seeds[0].join("rejected").exists());
    assert!(!seeds[0].join("probe").exists(), "probe trees are removed");
    // Consumers enumerate runtime archives as the root's children with a
    // `ready` marker; seeds and probe memos must stay out of that set (they
    // live under the auxiliary children without a marker).
    let ready: Vec<_> = std::fs::read_dir(&cache)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|entry| entry.join("ready").is_file())
        .collect();
    assert_eq!(
        ready.len(),
        1,
        "only the runtime archive is ready: {ready:?}"
    );
    assert!(
        ready[0].join("build").join("CMakeCache.txt").is_file(),
        "{ready:?}"
    );
    let directories: Vec<_> = std::fs::read_dir(&cache)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    assert!(
        directories
            .iter()
            .all(|path| path == &ready[0] || is_aux_dir(path)),
        "unexpected cache root children: {directories:?}"
    );
    assert!(!ran_compiler_detection(&ready[0].join("build")));

    // An existing compatible tree is reconfigured incrementally as before.
    let stdout = build_counter(dir.path(), &dir.path().join("first"), &opts)
        .expect("incremental rebuild runs");
    assert_eq!(stdout, EXPECTED_STDOUT);
}

/// A different compiler is a different key: its fresh tree never reuses the first compiler's
/// detection, and records its own compiler.
///
/// The seed key holds the compiler spelling as well as its probed identity (`--version` text and
/// target), because a seed's `CMakeCCompiler.cmake` records the compiler path: two spellings of
/// one compiler must not share a seed (macOS installs Apple Clang as both `/usr/bin/gcc` and
/// `/usr/bin/clang`). The compiler ID a tree records is whatever its compiler reports (`GNU`,
/// `Clang` or `AppleClang`), so it is compared with a macro probe, not with the name the
/// compiler was started under.
#[cfg(unix)]
#[test]
fn a_changed_compiler_does_not_reuse_another_toolchain_seed() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let (Some(gcc), Some(clang)) = (find_on_path("gcc"), find_on_path("clang")) else {
        eprintln!("SKIP: gcc and clang are both required");
        return;
    };
    let dir = fresh_dir("toolchain-seed-compilers");
    let cache = dir.path().join("runtime-cache");
    for (name, compiler) in [("gcc", &gcc), ("clang", &clang)] {
        let compiler = compiler.to_string_lossy().into_owned();
        let Some(id) = c_compiler::cmake_compiler_id(&compiler) else {
            eprintln!("SKIP: cannot identify the family of {compiler}");
            return;
        };
        // Seeds belong to the compiler whatever the LTO setting; LTO would
        // also need each compiler's archiver, which this test does not ask for.
        let opts = sim::build::CmakeBuildOpts {
            runtime_cache_dir: Some(cache.clone()),
            cc: Some(compiler.clone()),
            model_lto: Some(sim::build::ModelLto::Off),
            ..Default::default()
        };
        let model_dir = dir.path().join(name);
        let stdout = build_counter(dir.path(), &model_dir, &opts).expect("model runs");
        assert_eq!(stdout, EXPECTED_STDOUT, "{name}");
        let build = model_dir.join("build");
        assert!(!ran_compiler_detection(&build), "{name}");
        let compiler_file =
            std::fs::read_to_string(platform_dir(&build).join("CMakeCCompiler.cmake")).unwrap();
        assert!(
            compiler_file.contains(&format!("set(CMAKE_C_COMPILER \"{compiler}\")")),
            "{name} tree must record the compiler it was given ({compiler}): {compiler_file}"
        );
        assert!(
            compiler_file.contains(&format!("set(CMAKE_C_COMPILER_ID \"{id}\")")),
            "{name} tree must record its compiler's own ID ({id}): {compiler_file}"
        );
    }
    assert_eq!(published_seeds(&cache).len(), 2, "one seed per compiler");
}

/// `$LLG_BUILD_TIMINGS` receives one record per model build naming its
/// phases and what the runtime cache and toolchain seed did, so CI logs show
/// where model-build time goes.
#[test]
fn build_timings_record_phases_and_cache_outcomes() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("build-timings");
    let record = dir.path().join("timings.tsv");
    let _timings = EnvVarGuard::set(
        sim::build::BUILD_TIMINGS_ENV,
        record.to_str().expect("UTF-8 temp path"),
    );
    let opts = sim::build::CmakeBuildOpts {
        runtime_cache_dir: Some(dir.path().join("runtime-cache")),
        ..Default::default()
    };
    for model in ["first", "second", "first"] {
        let stdout = build_counter(dir.path(), &dir.path().join(model), &opts).expect("model runs");
        assert_eq!(stdout, EXPECTED_STDOUT, "{model}");
    }
    let text = std::fs::read_to_string(&record).expect("timings written");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "{text}");
    let field = |line: &str, name: &str| -> Option<String> {
        line.split('\t')
            .find_map(|field| field.strip_prefix(&format!("{name}=")).map(str::to_owned))
    };
    for line in &lines {
        assert!(line.starts_with("llg-build\t"), "{line}");
        assert_eq!(field(line, "result").as_deref(), Some("ok"), "{line}");
        for phase in [
            "generate",
            "probe",
            "runtime",
            "seed",
            "configure",
            "build",
            "total",
        ] {
            let value = field(line, &format!("{phase}_ms")).unwrap_or_default();
            assert!(value.parse::<u64>().is_ok(), "{phase} in {line}");
        }
        assert_eq!(
            field(line, "configure_retry").as_deref(),
            Some("0"),
            "{line}"
        );
    }
    let outcomes: Vec<_> = lines
        .iter()
        .map(|line| {
            (
                field(line, "runtime").unwrap(),
                field(line, "seed").unwrap(),
            )
        })
        .collect();
    // Fresh trees reuse the seed (as in the test above); a rebuild of an
    // existing tree reconfigures it in place.
    assert_eq!(
        outcomes,
        [
            ("built".to_owned(), "applied".to_owned()),
            ("hit".to_owned(), "applied".to_owned()),
            ("hit".to_owned(), "existing-tree".to_owned()),
        ]
    );
}

/// `path` as CMake may write it into a configured tree: native, and on
/// Windows also with `/` separators and either drive-letter case
/// (`CMakeCache.txt` names the build directory `c:/Users/...`).
fn cmake_path_spellings(path: &std::path::Path) -> Vec<String> {
    path_spellings(path.to_str().expect("UTF-8 temp path"), cfg!(windows))
}

fn path_spellings(native: &str, windows: bool) -> Vec<String> {
    let mut spellings = vec![native.to_owned()];
    if windows {
        for spelling in [native.to_owned(), native.replace('\\', "/")] {
            if let Some(rest) = spelling.get(1..).filter(|rest| rest.starts_with(':')) {
                let drive = spelling.chars().next().unwrap_or_default();
                spellings.push(format!("{}{rest}", drive.to_ascii_lowercase()));
                spellings.push(format!("{}{rest}", drive.to_ascii_uppercase()));
            }
            spellings.push(spelling);
        }
    }
    spellings.sort();
    spellings.dedup();
    spellings
}

#[test]
fn windows_tree_paths_match_cmakes_spellings() {
    assert_eq!(
        path_spellings(r"C:\Users\a\Temp\llg-1-0\third", true),
        [
            "C:/Users/a/Temp/llg-1-0/third",
            r"C:\Users\a\Temp\llg-1-0\third",
            "c:/Users/a/Temp/llg-1-0/third",
            r"c:\Users\a\Temp\llg-1-0\third",
        ]
    );
    assert_eq!(
        path_spellings("/tmp/llg-1-0/third", false),
        ["/tmp/llg-1-0/third"]
    );
}

/// Opt-in configured-tree templates (`LLG_CMAKE_TREE_TEMPLATES`): the first
/// fresh tree is captured, a second tree in another directory checks the
/// template against its own real configure, and later fresh trees are written
/// from the template without a configure. Every tree builds and runs. A
/// template whose tree fails to build is rejected once a configured rebuild
/// of that tree succeeds, and later trees configure normally.
#[test]
fn opt_in_tree_templates_replace_checked_fresh_configures() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("tree-template");
    let record = dir.path().join("timings.tsv");
    let _timings = EnvVarGuard::set(
        sim::build::BUILD_TIMINGS_ENV,
        record.to_str().expect("UTF-8 temp path"),
    );
    let _templates = EnvVarGuard::set(sim::build::TREE_TEMPLATE_ENV, "1");
    let cache = dir.path().join("runtime-cache");
    let opts = sim::build::CmakeBuildOpts {
        runtime_cache_dir: Some(cache.clone()),
        ..Default::default()
    };
    let field = |line: &str, name: &str| -> Option<String> {
        line.split('\t')
            .find_map(|field| field.strip_prefix(&format!("{name}=")).map(str::to_owned))
    };
    let models = ["first", "second", "third", "fourth"];
    for model in models {
        let stdout = build_counter(dir.path(), &dir.path().join(model), &opts).expect("model runs");
        assert_eq!(stdout, EXPECTED_STDOUT, "{model}");
    }
    let text = std::fs::read_to_string(&record).expect("timings written");
    let lines: Vec<&str> = text.lines().collect();
    let templates: Vec<_> = lines.iter().map(|line| field(line, "template")).collect();
    let expected =
        ["captured", "verified", "applied", "applied"].map(|value| Some(value.to_owned()));
    if templates[0].is_none() {
        // The scratch path uses characters a template does not substitute.
        eprintln!("SKIP: temporary directory not eligible for templates: {text}");
        return;
    }
    // A rejection names its first differing files and lines (template_reason).
    assert_eq!(templates, expected, "{text}");
    for line in &lines[2..] {
        assert_eq!(
            field(line, "configure_ms"),
            None,
            "no configure ran: {line}"
        );
    }
    // The written tree names its own directories only, in any of CMake's
    // spellings (on Windows `c:/...` beside the native `C:\...`).
    let cache_text = std::fs::read_to_string(dir.path().join("third/build/CMakeCache.txt"))
        .expect("written cache");
    let names = |model: &str| {
        cmake_path_spellings(&dir.path().join(model))
            .iter()
            .any(|spelling| cache_text.contains(spelling.as_str()))
    };
    assert!(names("third"), "{cache_text}");
    for other in ["first", "second", "fourth"] {
        assert!(!names(other), "{other}: {cache_text}");
    }
    // An existing templated tree reconfigures and rebuilds in place.
    let stdout = build_counter(dir.path(), &dir.path().join("third"), &opts)
        .expect("templated tree rebuilds");
    assert_eq!(stdout, EXPECTED_STDOUT);

    // Break the published template without changing its record lengths: its
    // trees then name a missing source.
    let entries: Vec<_> = std::fs::read_dir(cache.join(sim::build::TREE_TEMPLATE_DIR))
        .expect("template root")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("ready").is_file())
        .collect();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let template = entries[0].join("template");
    let stored = std::fs::read_to_string(&template).expect("template text");
    std::fs::write(&template, stored.replace("model.c", "modelXc")).expect("break template");
    let stdout = build_counter(dir.path(), &dir.path().join("fifth"), &opts)
        .expect("a configured rebuild replaces the failed template build");
    assert_eq!(stdout, EXPECTED_STDOUT);
    assert!(entries[0].join("rejected").is_file(), "template rejected");
    let stdout = build_counter(dir.path(), &dir.path().join("sixth"), &opts).expect("model runs");
    assert_eq!(stdout, EXPECTED_STDOUT);
    let text = std::fs::read_to_string(&record).expect("timings written");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        field(lines[5], "template").as_deref(),
        Some("failed-build"),
        "{text}"
    );
    // The record says why the key stopped using templates.
    assert_eq!(
        field(lines[5], "template_reason").as_deref(),
        Some("a build from the template failed where a configured tree built"),
        "{text}"
    );
    assert_eq!(field(lines[6], "template"), None, "{text}");
    assert!(field(lines[6], "configure_ms").is_some(), "{text}");
}

/// Relative output directories (`llg --out-dir build`, most CLI builds) use
/// templates too: the trees configure from absolute paths, as CMake makes
/// them anyway, so a third relative tree is written from the template.
#[test]
fn relative_model_directories_use_tree_templates() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("tree-template-relative");
    let record = dir.path().join("timings.tsv");
    let _timings = EnvVarGuard::set(
        sim::build::BUILD_TIMINGS_ENV,
        record.to_str().expect("UTF-8 temp path"),
    );
    let _templates = EnvVarGuard::set(sim::build::TREE_TEMPLATE_ENV, "1");
    let opts = sim::build::CmakeBuildOpts {
        runtime_cache_dir: Some(dir.path().join("runtime-cache")),
        ..Default::default()
    };
    for model in ["first", "second", "third"] {
        let stdout =
            build_counter(dir.path(), std::path::Path::new(model), &opts).expect("model runs");
        assert_eq!(stdout, EXPECTED_STDOUT, "{model}");
    }
    let text = std::fs::read_to_string(&record).expect("timings written");
    let templates: Vec<_> = text
        .lines()
        .map(|line| {
            line.split('\t')
                .find_map(|field| field.strip_prefix("template="))
                .map(str::to_owned)
        })
        .collect();
    // The character set templates substitute (tree_template.rs `plain_absolute`).
    let eligible = dir.path().to_str().is_some_and(|text| {
        text.char_indices().all(|(index, character)| {
            character.is_ascii_alphanumeric()
                || matches!(character, '_' | '-' | '.' | '/' | '~' | '+')
                || (cfg!(windows) && (character == '\\' || (character == ':' && index == 1)))
        })
    });
    if !eligible {
        eprintln!("SKIP: temporary directory not eligible for templates: {text}");
        return;
    }
    let expected = ["captured", "verified", "applied"].map(|value| Some(value.to_owned()));
    assert_eq!(templates, expected, "{text}");
}

/// A seed that breaks configuration is not trusted again: the build retries
/// from scratch without it, succeeds, and the key is marked rejected so later
/// fresh trees configure unseeded.
#[test]
fn a_failing_seed_falls_back_to_a_clean_configure_and_is_rejected() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("toolchain-seed-stale");
    let cache = dir.path().join("runtime-cache");
    let opts = sim::build::CmakeBuildOpts {
        runtime_cache_dir: Some(cache.clone()),
        ..Default::default()
    };
    let stdout = build_counter(dir.path(), &dir.path().join("first"), &opts).expect("first model");
    assert_eq!(stdout, EXPECTED_STDOUT);
    let seeds = published_seeds(&cache);
    assert_eq!(seeds.len(), 1, "{seeds:?}");
    let platform = std::fs::read_dir(seeds[0].join("platform"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .next()
        .expect("published platform directory");
    std::fs::write(
        platform.join("CMakeCCompiler.cmake"),
        "message(FATAL_ERROR \"corrupt llg toolchain seed\")\n",
    )
    .unwrap();

    let second = dir.path().join("second");
    let stdout = build_counter(dir.path(), &second, &opts).expect("clean retry builds");
    assert_eq!(stdout, EXPECTED_STDOUT);
    assert!(
        ran_compiler_detection(&second.join("build")),
        "the retry configures from scratch"
    );
    let rejected = std::fs::read_to_string(seeds[0].join("rejected")).expect("seed rejected");
    assert!(
        rejected.starts_with("a seeded configure failed"),
        "{rejected}"
    );

    let third = dir.path().join("third");
    let stdout = build_counter(dir.path(), &third, &opts).expect("unseeded model");
    assert_eq!(stdout, EXPECTED_STDOUT);
    assert!(ran_compiler_detection(&third.join("build")));
}

/// Compiler self-reports are probed once per toolchain and process: a second
/// model build spawns no `--version`/`-dumpmachine` probe, and a replaced
/// compiler file is probed again. The compiler is a counting wrapper script
/// around the host `cc`; CMake's own compiler calls never pass one lone
/// probe argument, so the log holds only llg's probes.
#[cfg(unix)]
#[test]
fn compiler_probes_run_once_per_toolchain_and_process() {
    use std::os::unix::fs::PermissionsExt;
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let Some(host_cc) = find_on_path("cc") else {
        eprintln!("SKIP: cc is required");
        return;
    };
    let dir = fresh_dir("compiler-probe-memo");
    let log = dir.path().join("probes.log");
    let wrapper = compiler_wrapper_path(dir.path(), "counting");
    let write_wrapper = |revision: &str| {
        std::fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\n# revision {revision}\nif [ $# -eq 1 ]; then case \"$1\" in --version|-dumpmachine|/Bv) echo \"$1\" >> '{}';; esac; fi\nexec '{}' \"$@\"\n",
                log.display(),
                host_cc.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let probes = || {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    write_wrapper("1");
    let opts = sim::build::CmakeBuildOpts {
        runtime_cache_dir: Some(dir.path().join("runtime-cache")),
        cc: Some(wrapper.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let stdout =
        build_counter(dir.path(), &dir.path().join("first"), &opts).expect("first model runs");
    assert_eq!(stdout, EXPECTED_STDOUT);
    assert_eq!(probes(), ["--version", "-dumpmachine"], "one probe set");

    let stdout =
        build_counter(dir.path(), &dir.path().join("second"), &opts).expect("second model runs");
    assert_eq!(stdout, EXPECTED_STDOUT);
    assert_eq!(probes().len(), 2, "the second build reuses the probe");

    // A replaced compiler file (other size and modification time) is probed
    // again; its self-report is unchanged, so the runtime archive is reused.
    std::thread::sleep(Duration::from_millis(20));
    write_wrapper("2, upgraded");
    let stdout =
        build_counter(dir.path(), &dir.path().join("third"), &opts).expect("third model runs");
    assert_eq!(stdout, EXPECTED_STDOUT);
    assert_eq!(
        probes(),
        ["--version", "-dumpmachine", "--version", "-dumpmachine"],
        "a changed compiler is re-probed"
    );
}

/// Where a test writes a compiler wrapper script: a file named `cc` in its
/// own directory `name` under `dir`. CMake splits a GNU compiler's file name
/// into a toolchain prefix and suffix (`counting-cc`, `cc-counting`) and looks
/// for `<prefix>gcc-ar<suffix>` or a version-numbered `gcc-ar-<N>`, so on a
/// host with only a plain `gcc-ar` (Rocky Linux) a named wrapper finds no
/// archiver and the LTO check of every model fails.
#[cfg(unix)]
fn compiler_wrapper_path(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let directory = dir.join(name);
    std::fs::create_dir_all(&directory).expect("compiler wrapper directory");
    directory.join("cc")
}

/// Program `name` on the current `PATH`, if any.
#[cfg(unix)]
fn find_on_path(name: &str) -> Option<std::path::PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// The default generator is Ninja. Without a `ninja` program the driver must
/// fail at the first configure with an actionable message (install Ninja or
/// select another generator) instead of retrying and reporting a generic
/// configure failure. `PATH` holds only a recording cmake wrapper, so CMake
/// cannot find `ninja`.
#[cfg(unix)]
#[test]
fn missing_ninja_reports_an_actionable_error_without_a_retry() {
    use std::os::unix::fs::PermissionsExt;

    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let (Some(cmake), Some(cc)) = (find_on_path("cmake"), find_on_path("cc")) else {
        eprintln!("SKIP: cmake or cc is not on PATH");
        return;
    };
    let dir = fresh_dir("missing-ninja");
    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");
    let tools = dir.path().join("tools");
    std::fs::create_dir(&tools).expect("create tool directory");
    let log = dir.path().join("cmake-args.log");
    let wrapper = tools.join("cmake");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            cmake.display()
        ),
    )
    .expect("write wrapper");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755))
        .expect("mark wrapper executable");

    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .args(["--top", "tb", "--cc"])
        .arg(&cc)
        .arg("--runtime-cache")
        .arg(dir.path().join("runtime-cache"))
        .arg("counter.sv")
        .env("PATH", &tools)
        .env_remove("CMAKE_GENERATOR")
        .env_remove("LLG_CMAKE")
        .current_dir(dir.path());
    let output =
        sim_harness::run_command(&mut command, Duration::from_secs(60)).expect("llg should start");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "build without ninja must fail");
    assert!(
        stderr.contains("no build program for generator `Ninja`"),
        "{stderr}"
    );
    assert!(stderr.contains("install Ninja"), "{stderr}");
    assert!(stderr.contains("CMAKE_GENERATOR"), "{stderr}");
    let log = std::fs::read_to_string(&log).expect("wrapper log");
    // The toolchain-seed probe may try first; the runtime project itself is
    // configured exactly once.
    let configures: Vec<&str> = log
        .lines()
        .filter(|line| line.starts_with("-S ") && !line.contains("/cmake-toolchain/"))
        .collect();
    assert_eq!(configures.len(), 1, "no from-scratch retry: {log}");
    assert!(configures[0].contains("-G Ninja"), "{log}");
}

/// Driver default path: `llg` without flags must build through CMake and
/// produce the exact simulation output with exit 0.
#[test]
fn driver_default_uses_cmake() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("driver_default");
    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");

    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .args(["--top", "tb", "counter.sv"])
        .current_dir(dir.path());
    let output =
        sim_harness::run_command(&mut command, Duration::from_secs(60)).expect("llg should start");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();

    assert!(
        output.status.success(),
        "exit {:?}, stderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(stdout, EXPECTED_STDOUT);
    assert!(
        dir.path().join("build/sim/tb/model.c").is_file(),
        "default model output is build/sim/<design>"
    );
    assert!(
        !dir.path().join("target").exists(),
        "the driver must not write the legacy target/ tree"
    );
}

/// Driver output and tool flags win over their environment fallbacks: every
/// fallback below is unusable, so the run succeeds only through the flags.
/// `--runtime-cache` names the suite's shared cache to avoid a runtime rebuild.
#[test]
fn driver_output_and_tool_flags_override_environment() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("driver_flags");
    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");
    let blocked = dir.path().join("not-a-directory");
    std::fs::write(&blocked, "").expect("write blocking file");
    let cache = sim::build::runtime_cache_dir_from_env()
        .unwrap_or_else(|| dir.path().join("runtime-cache"));

    let mut generate = Command::new(env!("CARGO_BIN_EXE_llg"));
    generate
        .args([
            "--top",
            "tb",
            "--gen-only",
            "--out-dir",
            "gen",
            "--model-opt-level",
            "Os",
            "counter.sv",
        ])
        .current_dir(dir.path());
    let output =
        sim_harness::run_command(&mut generate, Duration::from_secs(60)).expect("llg should start");
    assert!(output.status.success(), "{output:?}");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        std::path::Path::new(printed.trim()),
        std::path::Path::new("gen/sim/tb")
    );
    assert!(dir.path().join("gen/sim/tb/CMakeLists.txt").is_file());
    let generated = std::fs::read_to_string(dir.path().join("gen/sim/tb/CMakeLists.txt")).unwrap();
    assert!(generated.contains("-Os -Wall"));
    assert!(!generated.contains("-O3"));

    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .args(["--top", "tb", "--out-dir", "out/run1", "--cmake", "cmake"])
        .args([
            "--cc",
            sim::build::DEFAULT_C_COMPILER,
            "--cflags",
            "",
            "--model-opt-level",
            "O1",
            "--build-jobs",
            "2",
        ])
        .arg("--runtime-cache")
        .arg(&cache)
        .arg("counter.sv")
        .env(sim::build::RUNTIME_CACHE_DIR_ENV, &blocked)
        .env("LLG_CMAKE", dir.path().join("missing-cmake"))
        .env("LLG_CC", dir.path().join("missing-cc"))
        .env("LLG_CFLAGS", "-DX=\"quoted\"")
        .current_dir(dir.path());
    let output =
        sim_harness::run_command(&mut command, Duration::from_secs(120)).expect("llg should start");
    assert!(
        output.status.success(),
        "exit {:?}, stderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), EXPECTED_STDOUT);
    assert!(dir.path().join("out/run1/sim/tb/model.c").is_file());
    assert!(
        !dir.path().join("out/run1/llg-runtime-cache").exists(),
        "--runtime-cache must replace the <out-dir> default"
    );
}

/// Panic-safe `$LLG_CMAKE` scope: remembers the previous value and restores
/// (or removes) it on drop, so a panic in the guarded region cannot leak the
/// override to another test in this process.
struct EnvVarGuard {
    name: &'static str,
    saved: Option<String>,
}

impl EnvVarGuard {
    fn set(name: &'static str, value: &str) -> Self {
        let saved = std::env::var(name).ok();
        std::env::set_var(name, value);
        Self { name, saved }
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        match &self.saved {
            Some(v) => std::env::set_var(self.name, v),
            None => std::env::remove_var(self.name),
        }
    }
}

/// An unresolvable `$LLG_CMAKE` override must surface as an actionable error
/// naming the program and telling the user to install cmake.  The failure is
/// identical with or without a usable host cmake, so the case runs
/// unconditionally.  The env var mutation is process-global, hence serialized
/// under TEST_LOCK, and the guard restores it even if the build call panics.
#[test]
fn missing_cmake_error() {
    let _guard = TEST_LOCK.lock().unwrap();
    let dir = fresh_dir("missing_cmake");

    let _env = EnvVarGuard::set("LLG_CMAKE", "/nonexistent/llg-no-such-cmake");
    let result = sim::build::build_model_cmake(dir.path(), &[("model.c", STUB_MODEL_C)]);
    drop(_env);

    let err = result.expect_err("unresolvable LLG_CMAKE must fail the build");
    assert!(matches!(&err, sim::build::BuildError::CmakeLaunch { .. }));
    assert!(err.contains("not runnable"), "error: {err}");
    assert!(err.contains("install cmake"), "error: {err}");
    assert!(!err.contains("--direct-cc"), "error: {err}");
    assert!(
        err.contains("/nonexistent/llg-no-such-cmake"),
        "error: {err}"
    );
}

/// Compiler caches key on the generated text, so generation must not depend
/// on map iteration order, the output directory or the run. Each checked-in
/// design is generated twice (fresh hash-map seeds every time) into two
/// different directories, and both trees must match byte for byte.
#[test]
fn generated_sources_are_identical_across_runs_and_directories() {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(&directory).expect("list generated tree") {
                let path = entry.expect("generated entry").path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let relative = path.strip_prefix(root).unwrap().to_path_buf();
                    files.insert(relative, std::fs::read(&path).expect("read generated file"));
                }
            }
        }
        files
    }

    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sim");
    for fixture in [
        "classes/inheritance.sv",
        "mailboxes/basic.sv",
        "concurrent_assertions/assertion_control.sv",
        "feature_completion/sim_023/lifetime.sv",
    ] {
        let source = fixtures.join(fixture);
        let mut trees = Vec::new();
        for tag in ["a", "b"] {
            let compiled = compile::compile_checked(&compile::CompileOpts {
                files: vec![source.to_string_lossy().into_owned()],
                top: Some("tb".to_owned()),
                ..Default::default()
            })
            .unwrap_or_else(|error| panic!("{fixture}: compile: {error}"));
            let database = llg::core::db::Db::from_slang(&compiled.snapshot)
                .unwrap_or_else(|error| panic!("{fixture}: database: {error}"));
            let generated = sim::codegen::generate(&database)
                .unwrap_or_else(|error| panic!("{fixture}: codegen: {error}"));
            let dir = fresh_dir(&format!("deterministic-{tag}"));
            let out = dir.path().join(format!("nested-{tag}")).join("model");
            sim::build::generate_model_sources(&out, &generated.sources())
                .unwrap_or_else(|error| panic!("{fixture}: generate: {error}"));
            trees.push((dir, tree(&out)));
        }
        let (first, second) = (&trees[0].1, &trees[1].1);
        assert_eq!(
            first.keys().collect::<Vec<_>>(),
            second.keys().collect::<Vec<_>>(),
            "{fixture}: file sets differ"
        );
        for (name, contents) in first {
            assert!(
                contents == &second[name],
                "{fixture}: {} differs between two generations",
                name.display()
            );
        }
    }
}

/// The build rules CMake wrote for `sim` in `build`: `build.ninja`, or the
/// Makefile generators' flag and link files.
fn sim_build_rules(build: &std::path::Path) -> String {
    let mut rules = std::fs::read_to_string(build.join("build.ninja")).unwrap_or_default();
    for file in ["flags.make", "link.txt"] {
        rules.push_str(
            &std::fs::read_to_string(build.join("CMakeFiles/sim.dir").join(file))
                .unwrap_or_default(),
        );
    }
    rules
}

/// The compiler ID `build` recorded, from its platform directory.
fn recorded_compiler_id(build: &std::path::Path) -> String {
    let compiler = std::fs::read_to_string(platform_dir(build).join("CMakeCCompiler.cmake"))
        .expect("configured tree records its compiler");
    compiler
        .lines()
        .find_map(|line| line.strip_prefix("set(CMAKE_C_COMPILER_ID \""))
        .and_then(|rest| rest.strip_suffix("\")"))
        .expect("compiler ID")
        .to_owned()
}

/// Link-time optimization is on by default: a model split into units (here
/// forced by a tiny `LLG_MODEL_UNIT_BYTES`) compiles and links with the
/// toolchain's LTO option, GCC with the build's job count instead of
/// `-flto=auto`, and every object of its units is `LLG_ORDERED`. A single unit
/// runs the same toolchain check but links as before, and `--no-model-lto`
/// or `LLG_MODEL_LTO=0` leaves a split model without LTO, while the option
/// beats the variable. All run correctly. The run's own `LLG_MODEL_LTO` is
/// removed so the default is what is checked.
#[test]
fn a_split_model_links_with_link_time_optimization() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("split-lto");
    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");
    let cache = sim::build::runtime_cache_dir_from_env()
        .unwrap_or_else(|| dir.path().join("runtime-cache"));
    let run_with = |out: &str, unit_bytes: Option<&str>, options: &[&str], lto: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
        command
            .args(["--top", "tb", "--out-dir", out, "--build-jobs", "2"])
            .args(options)
            .arg("--runtime-cache")
            .arg(&cache)
            .arg("counter.sv")
            .env_remove("LLG_MODEL_UNIT_BYTES")
            .env_remove(sim::build::MODEL_LTO_ENV)
            .current_dir(dir.path());
        if let Some(bytes) = unit_bytes {
            command.env("LLG_MODEL_UNIT_BYTES", bytes);
        }
        if let Some(value) = lto {
            command.env(sim::build::MODEL_LTO_ENV, value);
        }
        let output = sim_harness::run_command(&mut command, Duration::from_secs(180))
            .expect("llg should start");
        assert!(
            output.status.success(),
            "{out}: exit {:?}, stderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            EXPECTED_STDOUT,
            "{out}"
        );
        dir.path().join(out).join("sim/tb")
    };
    let run = |out: &str, unit_bytes: Option<&str>, options: &[&str]| {
        run_with(out, unit_bytes, options, None)
    };
    let lto_option = |build: &std::path::Path| match recorded_compiler_id(build).as_str() {
        "GNU" => Some("-flto=auto"),
        "Clang" | "AppleClang" => Some("-flto=thin"),
        "MSVC" => Some("/GL"),
        _ => None,
    };

    let split = run("split", Some("256"), &[]);
    assert!(split.join("model.h").is_file() && split.join("model_1.c").is_file());
    let units = sim_harness::generated_model_c(&split);
    assert!(units.contains("LLG_ORDERED "), "{units}");
    let build = split.join("build");
    let rules = sim_build_rules(&build);
    let Some(option) = lto_option(&build) else {
        eprintln!(
            "SKIP: no known LTO option for {}",
            recorded_compiler_id(&build)
        );
        return;
    };
    assert!(
        rules.contains(option),
        "{option} missing from the split model's rules"
    );
    if recorded_compiler_id(&build) == "GNU" {
        assert!(rules.contains("-flto=2"), "GCC links with the job count");
    }

    let single = run("single", None, &[]);
    assert!(!single.join("model.h").exists());
    let cmake = std::fs::read_to_string(single.join("CMakeLists.txt")).unwrap();
    assert!(cmake.contains("check_ipo_supported("), "{cmake}");
    assert!(!sim_build_rules(&single.join("build")).contains(option));

    let off = run("off", Some("256"), &["--no-model-lto"]);
    assert!(off.join("model.h").is_file());
    assert!(!sim_build_rules(&off.join("build")).contains(option));

    let env_off = run_with("env-off", Some("256"), &[], Some("0"));
    assert!(env_off.join("model.h").is_file());
    let cmake = std::fs::read_to_string(env_off.join("CMakeLists.txt")).unwrap();
    assert!(cmake.contains("set(LLG_MODEL_LTO OFF)"), "{cmake}");
    assert!(!sim_build_rules(&env_off.join("build")).contains(option));
    let cli_on = run_with("cli-on", Some("256"), &["--model-lto"], Some("0"));
    assert!(sim_build_rules(&cli_on.join("build")).contains(option));
}

/// With link-time optimization on, a toolchain without its archiver fails at
/// configure with an error that names the missing tool and the ways to turn
/// LTO off; `-DLLG_MODEL_LTO=OFF` then configures. The source-only project of
/// `--gen-only` is configured directly, with the archiver CMake would have
/// found replaced by its not-found value.
#[test]
fn link_time_optimization_without_its_archiver_fails_configure() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let archiver = match c_compiler::cmake_compiler_id(&c_compiler::host_c_compiler()) {
        Some("GNU") => "gcc-ar",
        Some("Clang") => "llvm-ar",
        _ => {
            eprintln!("SKIP: the archiver check covers GCC and Clang");
            return;
        }
    };
    let dir = fresh_dir("lto-archiver");
    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");
    let mut generate = Command::new(env!("CARGO_BIN_EXE_llg"));
    generate
        .args([
            "--top",
            "tb",
            "--gen-only",
            "--out-dir",
            "gen",
            "counter.sv",
        ])
        .env_remove(sim::build::MODEL_LTO_ENV)
        .current_dir(dir.path());
    let output =
        sim_harness::run_command(&mut generate, Duration::from_secs(60)).expect("llg should start");
    assert!(output.status.success(), "{output:?}");
    let configure = |build: &str, options: &[&str]| {
        let mut command = Command::new("cmake");
        command
            .args([
                "-S",
                "gen/sim/tb",
                "-B",
                build,
                "-DCMAKE_BUILD_TYPE=Release",
            ])
            .arg(format!(
                "-DCMAKE_C_COMPILER={}",
                c_compiler::host_c_compiler()
            ))
            .arg("-DCMAKE_C_COMPILER_AR=CMAKE_C_COMPILER_AR-NOTFOUND")
            .args(options)
            .current_dir(dir.path());
        sim_harness::run_command(&mut command, Duration::from_secs(120)).expect("cmake starts")
    };
    let failed = configure("on", &[]);
    assert!(!failed.status.success(), "{failed:?}");
    // CMake wraps the message at word boundaries.
    let error = String::from_utf8_lossy(&failed.stderr)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for expected in [
        "llg: link-time optimization is on",
        &format!("{archiver} not found"),
        "llg --no-model-lto",
        "LLG_MODEL_LTO=0 in the environment",
        "model_lto = false",
        "-DLLG_MODEL_LTO=OFF",
    ] {
        assert!(
            error.contains(expected),
            "{expected:?} missing from: {error}"
        );
    }
    let off = configure("off", &["-DLLG_MODEL_LTO=OFF"]);
    assert!(off.status.success(), "{off:?}");
}

/// A compiler that cannot do link-time optimization fails even the smallest
/// model's build while LTO is on, so the outcome never depends on the
/// design's size, and the same build succeeds with LTO off. The compiler is a
/// wrapper around the host `cc` that rejects every `-flto` option.
#[cfg(unix)]
#[test]
fn a_compiler_without_lto_fails_the_build_until_lto_is_off() {
    use std::os::unix::fs::PermissionsExt;
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let Some(host_cc) = find_on_path("cc") else {
        eprintln!("SKIP: cc is required");
        return;
    };
    let dir = fresh_dir("compiler-without-lto");
    let wrapper = compiler_wrapper_path(dir.path(), "without-lto");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nfor arg in \"$@\"; do case \"$arg\" in -flto*) echo 'cc-without-lto: no link-time optimization' >&2; exit 1;; esac; done\nexec '{}' \"$@\"\n",
            host_cc.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Explicit, so the run's `LLG_MODEL_LTO` does not change what is checked.
    let mut opts = sim::build::CmakeBuildOpts {
        runtime_cache_dir: Some(dir.path().join("runtime-cache")),
        cc: Some(wrapper.to_string_lossy().into_owned()),
        build_jobs: Some(4),
        model_lto: Some(sim::build::ModelLto::On),
        ..Default::default()
    };
    let model = dir.path().join("on");
    let error = build_counter(dir.path(), &model, &opts)
        .expect_err("LTO is on")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for expected in [
        "llg: link-time optimization is on",
        "CMake's LTO test build failed",
        "llg --no-model-lto",
    ] {
        assert!(
            error.contains(expected),
            "{expected:?} missing from: {error}"
        );
    }
    let log = std::fs::read_to_string(model.join("build/llg-lto-check.log")).expect("check log");
    assert!(
        log.contains("cc-without-lto: no link-time optimization"),
        "{log}"
    );

    opts.model_lto = Some(sim::build::ModelLto::Off);
    let stdout = build_counter(dir.path(), &dir.path().join("off"), &opts).expect("LTO off");
    assert_eq!(stdout, EXPECTED_STDOUT);
}

/// Many instances, each with its own process storage: the model's bulk is
/// data no single function names.
const WORKERS_SV: &str = "module tb;
    logic clk = 0;
    logic [63:0] seen = '0;
    genvar i;
    for (i = 0; i < 64; i = i + 1) begin : workers
        always @(posedge clk) begin
            static logic q;
            q <= i[0];
            seen[i] <= q;
        end
    end
    initial begin
        #1 clk = 1;
        #1 clk = 0;
        #1 clk = 1;
        #1 clk = 0;
        #1;
        $display(\"ones=%0d\", $countones(seen));
        $finish(0);
    end
endmodule
";

/// A model whose bulk is per-instance data no single function names spreads
/// that data over its units instead of leaving it in `model.c`, and runs as
/// one unit does.
#[test]
fn a_data_heavy_model_spreads_its_objects_over_units() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    let dir = fresh_dir("data-units");
    std::fs::write(dir.path().join("workers.sv"), WORKERS_SV).expect("write source");
    let cache = sim::build::runtime_cache_dir_from_env()
        .unwrap_or_else(|| dir.path().join("runtime-cache"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
    command
        .args(["--top", "tb", "--out-dir", "out", "--build-jobs", "2"])
        .arg("--runtime-cache")
        .arg(&cache)
        .arg("workers.sv")
        .env("LLG_MODEL_UNIT_BYTES", "2048")
        .current_dir(dir.path());
    let output =
        sim_harness::run_command(&mut command, Duration::from_secs(180)).expect("llg should start");
    assert!(
        output.status.success(),
        "exit {:?}, stderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "ones=32\n");
    let model = dir.path().join("out/sim/tb");
    let mut units = std::fs::read_dir(&model)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("model") && name.ends_with(".c"))
        .collect::<Vec<_>>();
    units.sort();
    let holding_data = units
        .iter()
        .filter(|name| {
            std::fs::read_to_string(model.join(name))
                .unwrap()
                .lines()
                .filter(|line| line.starts_with("LLG_ORDERED "))
                .count()
                >= 16
        })
        .count();
    assert!(
        holding_data >= 2,
        "units holding data: {holding_data} of {units:?}"
    );
}

/// The `pgo=` outcome of each `LLG_BUILD_TIMINGS` line in `record`.
fn pgo_outcomes(record: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            line.split('\t')
                .find_map(|field| field.strip_prefix("pgo=").map(str::to_owned))
        })
        .collect()
}

/// The `profile-<key>` directories of a model's profile-guided tree.
fn pgo_profiles(model: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(model.join("pgo"))
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| entry.file_name().into_string().ok())
                .filter(|name| name.starts_with("profile-"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// `--model-pgo` with GCC: the first run builds model and runtime
/// instrumented, trains once (the training output goes to its log, not to
/// the run's), builds again with the profile and prints what the ordinary
/// build prints. A second run of the same model reuses the build; a changed
/// source trains a new profile and removes the old one. A split model links
/// with LTO and the profile. Other host compilers skip.
#[test]
fn a_profile_guided_build_trains_once_and_matches_the_plain_build() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    if c_compiler::cmake_compiler_id(&c_compiler::host_c_compiler()) != Some("GNU") {
        eprintln!("SKIP: the profile-guided flow runs with GCC hosts only");
        return;
    }
    let dir = fresh_dir("pgo-flow");
    let record = dir.path().join("timings.tsv");
    let cache = sim::build::runtime_cache_dir_from_env()
        .unwrap_or_else(|| dir.path().join("runtime-cache"));
    let run = |out: &str, source: &str, options: &[&str], unit_bytes: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_llg"));
        command
            .args(["--top", "tb", "--out-dir", out, "--build-jobs", "4"])
            // Each training compiles the runtime twice; O1 keeps that short.
            .args(["--model-opt-level", "O1"])
            .args(options)
            .arg("--runtime-cache")
            .arg(&cache)
            .arg(source)
            .env_remove(sim::build::MODEL_PGO_ENV)
            .env_remove("LLG_MODEL_UNIT_BYTES")
            .env(sim::build::BUILD_TIMINGS_ENV, &record)
            .current_dir(dir.path());
        if let Some(bytes) = unit_bytes {
            command.env("LLG_MODEL_UNIT_BYTES", bytes);
        }
        let output = sim_harness::run_command(&mut command, Duration::from_secs(300))
            .expect("llg should start");
        assert!(
            output.status.success(),
            "{out}: exit {:?}, stderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        (
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            dir.path().join(out).join("sim/tb"),
        )
    };
    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");

    let (plain, _) = run("plain", "counter.sv", &[], None);
    assert_eq!(plain, EXPECTED_STDOUT);
    let (trained, model) = run("pgo", "counter.sv", &["--model-pgo"], None);
    assert_eq!(trained, plain, "the profile changes no output");
    let training = std::fs::read_to_string(model.join("pgo/training.log")).expect("training log");
    assert!(training.contains("count=9 done=0"), "{training}");
    let profiles = pgo_profiles(&model);
    assert_eq!(profiles.len(), 1, "{profiles:?}");
    assert!(model.join("pgo").join(&profiles[0]).join("ready").is_file());
    let rules = sim_build_rules(&model.join("pgo/build"));
    assert!(rules.contains("-fprofile-use="), "{rules}");
    assert!(!rules.contains("-fprofile-generate"), "{rules}");
    assert!(rules.contains("-Werror=missing-profile"), "{rules}");
    assert!(
        rules.contains("llg_runtime.dir/llg_rt.c"),
        "the runtime is built in the tree"
    );

    let (reused, _) = run("pgo", "counter.sv", &["--model-pgo"], None);
    assert_eq!(reused, plain);
    assert_eq!(pgo_profiles(&model), profiles);

    let changed = COUNTER_SV.replace("4'h5", "4'h6");
    std::fs::write(dir.path().join("counter.sv"), changed).expect("write source");
    let (retrained, _) = run("pgo", "counter.sv", &["--model-pgo"], None);
    assert_eq!(retrained, "count=9 done=0\ncount=10 done=0\n");
    let new_profiles = pgo_profiles(&model);
    assert_eq!(new_profiles.len(), 1, "{new_profiles:?}");
    assert_ne!(
        new_profiles, profiles,
        "a changed model never uses the old profile"
    );

    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");
    let (split, split_model) = run(
        "split",
        "counter.sv",
        &["--model-pgo", "--model-lto"],
        Some("256"),
    );
    assert_eq!(split, plain);
    assert!(split_model.join("model.h").is_file());
    let rules = sim_build_rules(&split_model.join("pgo/build"));
    assert!(rules.contains("-fprofile-use="), "{rules}");
    assert!(rules.contains("-flto"), "{rules}");

    assert_eq!(
        pgo_outcomes(&record),
        ["trained", "reused", "trained", "trained"]
    );
}

/// A compiler that cannot build the instrumentation fails the profile-guided
/// build at configure, before the model compiles, with the ways to turn the
/// option off; the same model then builds without it. A training run that
/// leaves no profile, or ends by a signal, fails too, and nothing is built
/// without the profile. The compiler is a wrapper around the host `cc` that
/// rejects GCC's and Clang's instrumentation options.
#[cfg(unix)]
#[test]
fn a_profile_guided_build_fails_without_a_profile() {
    use std::os::unix::fs::PermissionsExt;
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    if c_compiler::cmake_compiler_id(&c_compiler::host_c_compiler()) != Some("GNU") {
        eprintln!("SKIP: the profile-guided flow runs with GCC hosts only");
        return;
    }
    let Some(host_cc) = find_on_path(&c_compiler::host_c_compiler()) else {
        eprintln!("SKIP: the host compiler is not on PATH");
        return;
    };
    let dir = fresh_dir("pgo-errors");
    let wrapper = compiler_wrapper_path(dir.path(), "without-profiles");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nfor arg in \"$@\"; do case \"$arg\" in -fprofile-generate*) echo 'cc-without-profiles: no instrumentation' >&2; exit 1;; esac; done\nexec '{}' \"$@\"\n",
            host_cc.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let opts = sim::build::CmakeBuildOpts {
        runtime_cache_dir: Some(dir.path().join("runtime-cache")),
        build_jobs: Some(4),
        model_opt_level: sim::build::ModelOptLevel::O1,
        model_lto: Some(sim::build::ModelLto::Off),
        ..Default::default()
    };
    let build = |model: &str,
                 opts: &sim::build::CmakeBuildOpts,
                 training: &dyn Fn(&std::path::Path) -> Command| {
        let model_dir = dir.path().join(model);
        sim_harness::with_cwd(dir.path(), || {
            std::fs::create_dir_all(&model_dir).unwrap();
            let generated = compile_counter(&model_dir).expect("counter compiles");
            Ok(sim::build::build_model_cmake_pgo(
                &model_dir,
                &[("model.c", generated.model_c.as_str())],
                opts,
                training,
            ))
        })
        .expect("the test directory")
    };
    let model_run = |exe: &std::path::Path| Command::new(exe);

    let wrapped = sim::build::CmakeBuildOpts {
        cc: Some(wrapper.to_string_lossy().into_owned()),
        ..opts.clone()
    };
    let error = build("wrapped", &wrapped, &model_run)
        .expect_err("the compiler cannot instrument")
        .to_string()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for expected in [
        "llg: profile-guided optimization is on",
        "an instrumented test program did not build",
        "llg --no-model-pgo",
        "LLG_MODEL_PGO=0 in the environment",
        "model_pgo = false",
        "-DLLG_MODEL_PGO=OFF",
    ] {
        assert!(
            error.contains(expected),
            "{expected:?} missing from: {error}"
        );
    }
    assert!(!dir.path().join("wrapped/pgo/build/bin").exists());
    let log = std::fs::read_to_string(dir.path().join("wrapped/pgo/build/llg-pgo-check.log"))
        .expect("check log");
    assert!(log.contains("cc-without-profiles"), "{log}");
    let stdout = build_counter(dir.path(), &dir.path().join("wrapped-off"), &wrapped)
        .expect("the ordinary build needs no instrumentation");
    assert_eq!(stdout, EXPECTED_STDOUT);

    let exit_zero = wrapper_true(dir.path());
    let error = build("idle", &opts, &|_| Command::new(&exit_zero)).expect_err("no profile");
    assert!(
        matches!(error, sim::build::BuildError::ModelPgo { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("left no profile"), "{error}");
    let error = build("killed", &opts, &|exe| {
        let mut command = Command::new("sh");
        command.arg("-c").arg("\"$0\"; kill -KILL $$").arg(exe);
        command
    })
    .expect_err("killed");
    assert!(
        error.to_string().contains("ended without an exit status"),
        "{error}"
    );
    for model in ["idle", "killed"] {
        let root = dir.path().join(model).join("pgo");
        assert!(!root.join("built").exists(), "{model}");
        assert!(
            pgo_profiles(&dir.path().join(model))
                .iter()
                .all(|profile| !root.join(profile).join("ready").exists()),
            "{model}"
        );
    }
}

/// A program that exits 0 at once, written beside the test's files.
#[cfg(unix)]
fn wrapper_true(dir: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("exit-zero");
    std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// A source-only project builds with a profile only from one: `USE` without
/// a profile and an unknown mode fail configure, never a plain build.
#[test]
fn a_profile_guided_configure_needs_its_profile() {
    let _guard = TEST_LOCK.lock().unwrap();
    if !sim::build::cmake_available() {
        eprintln!("SKIP: cmake not available");
        return;
    }
    if c_compiler::cmake_compiler_id(&c_compiler::host_c_compiler()) != Some("GNU") {
        eprintln!("SKIP: the profile-guided flow runs with GCC hosts only");
        return;
    }
    let dir = fresh_dir("pgo-configure");
    std::fs::write(dir.path().join("counter.sv"), COUNTER_SV).expect("write source");
    let mut generate = Command::new(env!("CARGO_BIN_EXE_llg"));
    generate
        .args([
            "--top",
            "tb",
            "--gen-only",
            "--out-dir",
            "gen",
            "counter.sv",
        ])
        .current_dir(dir.path());
    let output =
        sim_harness::run_command(&mut generate, Duration::from_secs(60)).expect("llg should start");
    assert!(output.status.success(), "{output:?}");
    let empty = dir.path().join("empty-profile");
    std::fs::create_dir_all(&empty).unwrap();
    let configure = |build: &str, options: &[String]| {
        let mut command = Command::new("cmake");
        command
            .args([
                "-S",
                "gen/sim/tb",
                "-B",
                build,
                "-DCMAKE_BUILD_TYPE=Release",
                "-DLLG_MODEL_LTO=OFF",
            ])
            .arg(format!(
                "-DCMAKE_C_COMPILER={}",
                c_compiler::host_c_compiler()
            ))
            .args(options)
            .current_dir(dir.path());
        let output =
            sim_harness::run_command(&mut command, Duration::from_secs(120)).expect("cmake starts");
        assert!(!output.status.success(), "{build}: {output:?}");
        String::from_utf8_lossy(&output.stderr)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let error = configure(
        "use",
        &[
            "-DLLG_MODEL_PGO=USE".to_owned(),
            format!(
                "-DLLG_PGO_DIR={}",
                empty.to_string_lossy().replace('\\', "/")
            ),
        ],
    );
    assert!(error.contains("holds no profile"), "{error}");
    assert!(error.contains("-DLLG_MODEL_PGO=OFF"), "{error}");
    let error = configure("on", &["-DLLG_MODEL_PGO=ON".to_owned()]);
    assert!(
        error.contains("LLG_MODEL_PGO takes OFF, GENERATE or USE"),
        "{error}"
    );
}
