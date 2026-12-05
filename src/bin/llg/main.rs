//! llg — Lapligence Verilog/SystemVerilog → C11 simulator driver.
//!
//! Usage:
//!
//! ```text
//! llg [generate options] [lint options] [wave options] [build options] [<file.sv>...] [-- <plusargs>...]
//! generate: --config <file>  --top <module>  --edition <v2001|sv2009>  --compilation-units <separate|merged>  --delay-select <min|typ|max>  --timescale <unit>/<precision>  --include-dir <path>  --define <NAME[=VALUE]>  --param-override <NAME=VALUE>  --define-system-task <prototype>  --libmap <file>  --libfile [<library>=]<file>  --library-order <library>[,<library>...]  --default-library <library>  --gen-only  --no-gen-only  --no-opt  --opt  --vpi  --vpi-port-delays  --stop-policy <resume|exit>  --pulse-reject <0-100>  --pulse-error <0-100>  --pulse-style <onevent|ondetect>  --show-cancelled  --no-show-cancelled  --no-timing-checks  --timing-checks  --no-notifiers  --notifiers  --no-timing-check-messages  --timing-check-messages  --neg-timing-checks  --no-neg-timing-checks  --index-checks  --no-index-checks  --code-coverage[=statement,toggle]  --no-code-coverage  --sdf [min:|typ:|max:][<scope>=]<file.sdf>
//! lint:     --lint-only  --no-lint-only  --lint-json [<path>]  -Werror  -Wno-error
//! wave:     --wave-tasks  --no-wave-tasks  --wave <file.vcd|file.fst>  --wave-depth <N>  --no-wave  --wave-deltas  --no-wave-deltas
//! build:    --generator <backend>  --launcher <program>  --dpi-lib <path>...  --dpi-import-lib <path>  --cc <program>  --cflags <flags>  --model-opt-level <O0|O1|O2|O3|Os>  --cmake <program>  --build-jobs <N>
//! output:   --out-dir <dir>  --runtime-cache <dir>
//! append:   --append-<list> <value>  (source, include-dir, define, param-override, define-system-task, libmap, libfile, library-order, dpi-lib, plusarg)
//! ```
//!
//! Configuration: the file named by `--config` (which must exist) supplies
//! defaults for the options above and the lint rule settings (`[lint]`);
//! `llg` never discovers `llg.toml` on its own. See `docs/config.md` and
//! `settings.rs` for the key list and the precedence (command line >
//! environment > config file > built-in default). A list option on the command
//! line (`-I`, `-D`, source files, `--`, ...) replaces the file's list; its
//! `--append-<list>` twin adds to the list instead, after any replacing values.
//! With no arguments the driver prints usage and exits 2.
//! On Windows on ARM (`llg_ls` only) the driver is unsupported: it prints an
//! "unsupported platform" error and exits 2 before parsing any argument.
//!
//! Every message goes to stderr in the layout of `core::report` (catalog:
//! `docs/messages.md`), counted per tool; before the model starts (or at an
//! earlier exit) each tool that reported a warning or worse prints its
//! `TOOL-000` summary.
//!
//! Every run lints the elaborated design (`core::lint`) before codegen: each
//! finding prints as message `LINT-NNN` with the rule name as its hint. Lint
//! errors exit 1 before codegen; warnings do not stop the run unless
//! `-Werror` reports them as errors. `--lint-only` stops after lint (exit 0
//! clean or warnings only, 1 on errors) and always prints the lint summary.
//!
//! `--lint-json` is a report-only mode (it implies `--lint-only`): it emits one
//! machine-readable JSON object (see `core::lint::diags_to_json`) instead of
//! the human-readable lines. The JSON goes to stdout, or to the file given as
//! `--lint-json <path>` (the token after the flag is the output path when it
//! does not start with `-`). Frontend diagnostics remain on stderr. Exit
//! codes: 0 clean, 1 on lint errors, 2 usage errors.
//!
//! `--code-coverage[=statement,toggle]` (`simulator.code_coverage`) compiles
//! statement and toggle coverage (both without a list) into the model and
//! starts it at time 0, as a `$coverage_control` START at time 0 would, so a
//! design needs no `$coverage_*` call; `--no-code-coverage` cancels the
//! configured kinds.
//!
//! Waveform dumping is off by default (decision S47-D16): the design's
//! `$dump*` tasks do nothing, the model is built without waveform support,
//! and the first such task a run executes prints one `SIM-024` note.
//! `--wave-tasks` (`waveform.tasks`) runs the design's tasks.
//! `--wave <file>` makes the model dump every signal (or `--wave-depth N`
//! levels below each top) into a `.vcd` or `.fst` file from time 0, without
//! `$dumpfile`/`$dumpvars` in the design; the file replaces any `$dumpfile`
//! name, the design's `$dumpvars` selections are ignored and its other
//! `$dump*` tasks run. `--no-wave` cancels a configured file and
//! `--no-wave-tasks` a configured `waveform.tasks`.
//! `--wave-deltas` (`waveform.deltas`) records every value change of a dumped
//! variable in execution order instead of its end-of-step value, for `--wave`
//! and `$dumpvars` dumps alike; it is compiled into the model and its runtime.
//!
//! The frontend export is not budgeted: a simulator compile may use all
//! available memory (`LLG_MEMORY_LIMIT_MB` remains an optional process guard).
//!
//! Model build (CMake is the only supported model builder):
//!
//! - After C emission the driver writes the model plus stackless runtime sources
//!   into `<out-dir>/sim/<design>` (`--out-dir`, default `build`) and
//!   automatically configures + builds them with CMake
//!   (`sim::build::build_model_cmake_with_opts`). Each tool option wins over
//!   its environment fallback, which wins over the config file:
//!   `--cmake` > `$LLG_CMAKE` > `build.cmake` > `cmake`;
//!   `--cc` > `$LLG_CC` > `$CC` > `build.cc` > `cl` on Windows, `cc` elsewhere
//!   (`sim::build::DEFAULT_C_COMPILER`);
//!   `--cflags` > `$LLG_CFLAGS` > `build.cflags`.
//! - `--model-opt-level <O0|O1|O2|O3|Os>` selects model and runtime C
//!   optimization. Extra flags follow it and can override it. Release adds
//!   only NDEBUG. Source-only projects retain the selected level.
//! - The runtime archive cache is `--runtime-cache` >
//!   `$LLG_RUNTIME_CACHE_DIR` > `output.runtime_cache` >
//!   `<out-dir>/llg-runtime-cache`.
//! - `--build-jobs <N>` sets the `cmake --build --parallel` job count for the
//!   runtime archive and the model: `--build-jobs` >
//!   `$CMAKE_BUILD_PARALLEL_LEVEL` (positive integer) > `build.jobs` >
//!   available parallelism.
//! - `--generator <backend>` selects cmake's generator backend (`-G`,
//!   e.g. `Ninja`, `"Unix Makefiles"`); it overrides `$CMAKE_GENERATOR`,
//!   which overrides `build.generator`; without any, the library selects
//!   `Ninja` on every host.
//! - `--launcher <program>` selects `CMAKE_C_COMPILER_LAUNCHER` (for example,
//!   `ccache` or `sccache`): `--launcher` > `$LLG_C_LAUNCHER` >
//!   `build.launcher` > none.
//!   Tool invocation options are ignored with a warning under `--gen-only`.
//! - `--gen-only` stops after emitting the model + runtime +
//!   `CMakeLists.txt` into `<out-dir>/sim/<design>` (prints the directory,
//!   exits 0) without configuring/building/running.
//!
//! Flow: compile + elaborate with Slang (via `core::compile`), lower the
//! owned semantic database to C11 (`sim::codegen::generate`), write the model plus the
//! runtime into `<out-dir>/sim/<design>`, build through CMake
//! (unless `--gen-only`), and run the resulting simulator (stdout inherits;
//! the exit code is the simulator's).

use std::process::Command;

use llg::core::compile;
use llg::core::lint::{LintDiag, LintSeverity};
use llg::core::report::{self, catalog, Message, Severity};
use llg::sim;

mod cli;
mod settings;

use settings::{DriverOptions, SettingsError};

fn main() -> std::process::ExitCode {
    if let Some(reason) = llg::ffi::platform::simulator_unsupported_reason() {
        say(Message::new(&catalog::CLI_UNSUPPORTED_PLATFORM, reason));
        return std::process::ExitCode::from(2);
    }
    let Some(arguments) = command_line() else {
        return std::process::ExitCode::from(2);
    };
    let code = match start(arguments) {
        Ok(options) => {
            llg::ffi::process_memory::share_one_heap();
            llg::stack::run_pipeline(move || {
                // Inside the pipeline: an address-space limit then finds its
                // stack reserved, and no other thread can take that space
                // first.
                let memory_report = llg::memory_limit::install(1);
                let _memory_guard = memory_report.guard;
                run(options)
            })
            .unwrap_or_else(|error| {
                say(Message::new(
                    &catalog::HOST_PIPELINE_START,
                    error.to_string(),
                ));
                1
            })
        }
        Err(code) => code,
    };
    std::process::ExitCode::from(code as u8)
}

/// The arguments after the program name, or `None` after a usage error for
/// one that is not valid UTF-8 (`std::env::args` would panic on it). Options,
/// source paths and plusargs are all text to the driver and the model.
fn command_line() -> Option<Vec<String>> {
    let mut arguments = Vec::new();
    for (index, argument) in std::env::args_os().skip(1).enumerate() {
        match argument.into_string() {
            Ok(argument) => arguments.push(argument),
            Err(raw) => {
                say(Message::new(
                    &catalog::CLI_OPTION_VALUE,
                    format!(
                        "argument {} is not valid UTF-8: `{}`",
                        index + 1,
                        raw.to_string_lossy()
                    ),
                ));
                return None;
            }
        }
    }
    Some(arguments)
}

/// Parse the command line, apply `llg.toml` and return the effective options,
/// or the exit code when the driver should stop (help, usage or config error).
fn start(args: Vec<String>) -> Result<DriverOptions, i32> {
    let no_arguments = args.is_empty();
    let cli = cli::parse_args(args)?;
    if no_arguments {
        eprintln!("{}", cli::USAGE);
        return Err(2);
    }
    let config = settings::load_config(cli.config_path.as_deref()).map_err(config_failure)?;
    let options = settings::resolve(cli, &settings::Env::from_process(), config.as_ref())
        .map_err(config_failure)?;
    if options.files.is_empty() {
        let mut text = "no source files given (name them on the command line or in a --config \
                        file's `sources.files`/`sources.directories`)"
            .to_owned();
        if let Some(config) = config
            .as_ref()
            .filter(|config| config.sources.directories_configured)
        {
            text = format!("{text}; {}", llg::config::no_sources_message(config));
        }
        say(Message::new(&catalog::CLI_NO_SOURCES, text));
        return Err(2);
    }
    Ok(options)
}

fn config_failure(error: SettingsError) -> i32 {
    for line in error.0.lines() {
        let def = if line.starts_with("cannot read config") || line.ends_with("does not exist") {
            &catalog::CONFIG_MISSING
        } else {
            &catalog::CONFIG_INVALID
        };
        say(Message::new(def, line));
    }
    1
}

/// Print one message on stderr.
fn say(message: Message) {
    eprintln!("{}", message.render());
}

/// Prints host messages and counts them per tool for the end-of-run summary.
#[derive(Default)]
struct Reporter {
    tally: report::Tally,
}

impl Reporter {
    fn emit(&mut self, message: Message) {
        self.tally.count(&message);
        say(message);
    }

    /// One summary per phase that reported a warning or worse, plus the lint
    /// summary under `--lint-only` (the report the run was asked for).
    fn finish(&self, lint_only: bool) {
        let mut summaries = self.tally.summaries();
        if lint_only && !summaries.iter().any(|m| m.id == catalog::LINT_SUMMARY.id()) {
            summaries.push(report::summary(
                catalog::Tool::Lint.name(),
                &self.tally.counts(catalog::Tool::Lint.name()),
            ));
        }
        for message in summaries {
            say(message);
        }
    }
}

/// A frontend diagnostic (Slang, or a check llg adds to the checked compile)
/// as a message.
fn diag_message(d: &compile::Diag) -> Message {
    let severity = match d.severity {
        compile::Severity::Fatal => Severity::Fatal,
        compile::Severity::Syntax | compile::Severity::Error => Severity::Error,
        compile::Severity::Warning => Severity::Warning,
        compile::Severity::Note | compile::Severity::Info => Severity::Info,
    };
    let text = llg::core::diagnostics::user_message(d);
    // A by-design rejection says "not supported" itself.
    let text = text
        .strip_prefix("unsupported: ")
        .unwrap_or(&text)
        .to_owned();
    Message {
        severity,
        location: d.file.is_some().then(|| d.location()),
        id: d
            .id
            .clone()
            .unwrap_or_else(|| report::named_id(catalog::Tool::Slang.name(), "Diagnostic")),
        context: None,
        text,
        hint: d.option.clone(),
    }
}

/// A by-design rejection line (`sim::legacy_unsupported::diagnostic`) as a
/// message with its family id.
fn legacy_message(line: &str) -> Message {
    let (location, rest) = line.split_once(": unsupported: ").unwrap_or(("", line));
    let family = rest
        .strip_suffix(") is not supported by llg")
        .and_then(|head| head.rsplit_once(" ("))
        .map_or("", |(_, family)| family);
    Message {
        severity: Severity::Error,
        location: (!location.is_empty()).then(|| location.to_owned()),
        id: catalog::legacy_family_id(family),
        context: None,
        text: rest.to_owned(),
        hint: None,
    }
}

fn run(options: DriverOptions) -> i32 {
    // `--lint-json` replaces the human lint report, summary included.
    let lint_only = options.lint_only && !options.lint_json_mode;
    let mut reporter = Reporter::default();
    let next = generate_and_build(options, &mut reporter);
    reporter.finish(lint_only);
    match next {
        Next::Exit(code) => code,
        Next::Run(command, exe) => run_model(*command, &exe),
    }
}

/// What the driver does after its own phases.
enum Next {
    Exit(i32),
    /// Run the built model.
    Run(Box<Command>, std::path::PathBuf),
}

fn generate_and_build(options: DriverOptions, reporter: &mut Reporter) -> Next {
    let DriverOptions {
        top,
        edition,
        compilation_unit_mode,
        delay_selection,
        default_time_scale,
        include_dirs,
        defines,
        param_overrides,
        system_subroutines,
        library_map_files,
        library_files,
        library_order,
        default_library,
        files,
        runtime_args,
        lint_only,
        warnings_as_errors,
        lint_json_mode,
        lint_json_path,
        lint_config,
        wave,
        wave_tasks,
        wave_deltas,
        generator,
        dpi_libraries,
        dpi_import_lib,
        launcher,
        cc,
        cflags,
        model_opt_level,
        cmake,
        build_jobs,
        out_dir: out_root,
        runtime_cache,
        gen_only,
        no_opt,
        vpi,
        vpi_port_delays,
        stop_policy,
        index_checks,
        code_coverage,
        path_pulse,
        timing_checks,
        sdf,
        cli_build_options,
    } = options;
    let _generation_stage = llg::profile::Stage::new("generation");
    let user_system_functions: Vec<String> = system_subroutines
        .iter()
        .filter_map(|prototype| sim::codegen::user_system_function_name(prototype))
        .map(str::to_owned)
        .collect();
    let frontend_stage = llg::profile::Stage::new("frontend");
    // 1. Slang parse, compile and elaborate into an owned snapshot.
    let out = match compile::compile_checked(&compile::CompileOpts {
        files,
        top,
        edition,
        compilation_unit_mode,
        delay_selection,
        default_time_scale,
        include_dirs,
        defines,
        param_overrides,
        system_subroutines,
        library_map_files,
        library_files,
        library_order,
        default_library,
        limits: llg::ffi::slang::Limits::simulator(),
        ..Default::default()
    }) {
        Ok(out) => out,
        Err(compile::CompileError::Startup(e)) => {
            reporter.emit(Message::new(
                &catalog::ELAB_FRONTEND_START,
                format!("compile failed to start: {e}"),
            ));
            return Next::Exit(1);
        }
        Err(compile::CompileError::FrontendDiagnostics(diagnostics)) => {
            for d in &diagnostics {
                reporter.emit(diag_message(d));
            }
            return Next::Exit(1);
        }
    };
    drop(frontend_stage);
    let db_stage = llg::profile::Stage::new("db.import");
    let codegen_db = llg::core::db::Db::from_slang(&out.snapshot);
    drop(db_stage);
    let mut out = out;
    // The frontend's unused-parameter warning for a parameter an FSM pragma
    // names as a state is wrong: the pragma uses it (IEEE 1800-2009 40.4.1).
    if let Ok(db) = &codegen_db {
        let quiet = db.fsm_state_parameter_warnings(&out.snapshot);
        if !quiet.is_empty() {
            out.retain_frontend_diagnostics(|index, _, _| quiet.binary_search(&index).is_err());
        }
    }
    let promoted = warnings_as_errors && out.promote_werror_frontend_warnings();
    for d in &out.diagnostics {
        reporter.emit(diag_message(d));
    }
    if promoted {
        return Next::Exit(1);
    }

    // 2. Lint gate: every run lints the owned db before codegen. Errors
    //    (and warnings under -Werror) stop the run.
    let codegen_db = match codegen_db {
        Ok(db) => db,
        Err(e) => {
            reporter.emit(Message::new(
                &catalog::ELAB_DB_BUILD,
                format!("db build failed: {e}"),
            ));
            return Next::Exit(1);
        }
    };
    drop(out);
    // A design that mixes elements with and without a time scale stops before
    // lint (IEEE 1800-2009 3.14.2.3, decision F2-D4).
    if let Some(error) = llg::core::design_checks::mixed_time_scale(
        &codegen_db,
        llg::core::design_checks::Reporter::Driver,
    ) {
        reporter.emit(error.message());
        return Next::Exit(1);
    }
    let lint_stage = llg::profile::Stage::new("lint");
    let model = llg::core::model::DesignModel::from_db(&codegen_db);
    let mut findings = llg::core::lint::lint_with_config(&codegen_db, &model, &lint_config);
    drop(model);
    drop(lint_stage);
    if warnings_as_errors {
        for finding in &mut findings {
            if finding.severity == LintSeverity::Warning {
                finding.severity = LintSeverity::Error;
            }
        }
    }
    let lint_errors = findings
        .iter()
        .filter(|d| d.severity == LintSeverity::Error)
        .count();
    if lint_json_mode {
        // Machine-readable report mode: one JSON object on stdout (or in a
        // file), no human-readable lint lines, and no codegen/simulation
        // afterwards — the report is the entire stdout output.
        let json = llg::core::lint::diags_to_json(&findings);
        match &lint_json_path {
            Some(path) => {
                if let Err(e) = std::fs::write(path, format!("{json}\n")) {
                    reporter.emit(Message::new(
                        &catalog::HOST_WRITE_FAILED,
                        format!("cannot write lint JSON {}: {e}", path.display()),
                    ));
                    return Next::Exit(1);
                }
            }
            None => println!("{json}"),
        }
        return Next::Exit(i32::from(lint_errors > 0));
    }
    for finding in &findings {
        reporter.emit(lint_message(finding));
    }
    if lint_errors > 0 {
        return Next::Exit(1);
    }
    if lint_only {
        return Next::Exit(0);
    }
    // `restrict property` "is not verified in simulation" (IEEE 1800-2009
    // 16.15.4): code generation creates nothing for it, which each
    // statement reports once.
    for statement in codegen_db.restrict_property_statements() {
        let node = codegen_db.node(statement);
        let mut location = format!(
            "{}:{}:{}",
            node.file.as_deref().unwrap_or("<unknown>"),
            node.line,
            node.col
        );
        if let Some(logical) = codegen_db.logical_position(statement) {
            location.push_str(&format!(" (`line {}:{})", logical.file, logical.line));
        }
        reporter.emit(
            Message::new(
                &catalog::ELAB_RESTRICT,
                "`restrict property` is not verified in simulation and creates no assertion (IEEE 1800-2009 16.15.4)",
            )
            .location(location),
        );
    }

    // 3. Reuse the validated owned semantic database.
    let optimization = if no_opt {
        sim::opt::OptConfig::none()
    } else {
        sim::opt::OptConfig::default()
    };
    let value_config = match sim::value_backend::ValueConfig::from_env() {
        Ok(config) => config,
        Err(error) => {
            reporter.emit(Message::new(
                &catalog::CONFIG_ENVIRONMENT,
                error.to_string(),
            ));
            return Next::Exit(1);
        }
    };
    let generated = sim::codegen::generate_from_owned_db_with_codegen_options(
        codegen_db,
        &sim::codegen::CodegenOptions {
            optimization,
            value_config,
            waveform: wave,
            wave_tasks,
            wave_deltas,
            vpi,
            vpi_port_delays,
            path_pulse,
            timing_checks,
            sdf,
            user_system_functions,
            code_coverage,
            ..Default::default()
        },
    );
    let gen = match generated {
        Ok(g) => g,
        Err(e) if e.is_legacy_unsupported() => {
            for line in e.detail().lines() {
                reporter.emit(legacy_message(line));
            }
            return Next::Exit(1);
        }
        Err(e) => {
            let mut message = Message::new(catalog::codegen_family(e.detail()), e.detail());
            if let Some(location) = e.location() {
                message = message.location(location);
            }
            reporter.emit(message);
            return Next::Exit(1);
        }
    };
    for w in &gen.warnings {
        let mut message = Message::new(&catalog::CODEGEN_WARNING, w.text());
        if let Some(location) = w.location() {
            message = message.location(location);
        }
        reporter.emit(message);
    }
    // `$sdf_annotate` log files describe the annotation read when the model
    // was generated.
    for (path, text) in &gen.sdf_logs {
        if let Err(error) = std::fs::write(path, text) {
            reporter.emit(Message::new(
                &catalog::HOST_WRITE_WARNING,
                format!("cannot write the SDF log file `{path}`: {error}"),
            ));
        }
    }

    // 4. Write sources (+ CMakeLists.txt).  With --gen-only, stop here: the
    //    emitted directory is the output, nothing is configured or run.
    let out_dir = out_root.join("sim").join(gen_name(&gen));
    let model = gen.sources();
    if gen_only {
        if cli_build_options {
            reporter.emit(Message::new(
                &catalog::CLI_IGNORED_OPTION,
                "build options ignored with --gen-only",
            ));
        }
        let opts = sim::build::CmakeBuildOpts {
            dpi_libraries,
            model_opt_level,
            value_config,
            gmp_root: None,
            ..Default::default()
        };
        if let Err(e) = sim::build::generate_model_sources_with_opts(&out_dir, &model, &opts) {
            reporter.emit(Message::new(e.message(), e.to_string()));
            return Next::Exit(1);
        }
        println!("{}", out_dir.display());
        return Next::Exit(0);
    }

    // 5. Build the model with CMake (the only supported builder).
    // The cache follows --out-dir unless the flag, the environment or the
    // config file (resolved in `settings`) moves it.
    let runtime_cache_dir = runtime_cache.unwrap_or_else(|| out_root.join("llg-runtime-cache"));
    // Windows finds the DLL behind a `--dpi-lib` import library through PATH.
    let dll_search_path = if cfg!(windows) {
        sim::build::dll_search_path(&dpi_libraries, std::env::var_os("PATH").as_deref())
    } else {
        None
    };
    let opts = sim::build::CmakeBuildOpts {
        generator,
        dpi_libraries,
        launcher,
        runtime_cache_dir: Some(runtime_cache_dir),
        cc,
        cflags,
        model_opt_level,
        cmake,
        build_jobs,
        value_config,
        gmp_root: None,
    };
    if let Some(destination) = dpi_import_lib {
        return Next::Exit(write_import_library(
            &out_dir,
            &model,
            &opts,
            &destination,
            reporter,
        ));
    }
    let exe = match sim::build::build_model_cmake_with_opts(&out_dir, &model, &opts) {
        Ok(e) => e,
        Err(e) => {
            reporter.emit(Message::new(e.message(), e.to_string()));
            return Next::Exit(1);
        }
    };

    // 6. Run the simulator; propagate its exit code. The generated model
    // reads this explicit policy without inheriting an ambient setting from
    // the driver's parent process.
    let mut command = Command::new(&exe);
    command
        .args(&runtime_args)
        .env("LLG_STOP_POLICY", stop_policy.env_value())
        .env("LLG_INDEX_CHECKS", if index_checks { "on" } else { "off" });
    if let Some(path) = dll_search_path {
        command.env("PATH", path);
    }
    Next::Run(Box::new(command), exe)
}

/// Run the built model and return the driver's exit status.
fn run_model(mut command: Command, exe: &std::path::Path) -> i32 {
    let status = match command.status() {
        Ok(s) => s,
        Err(e) => {
            say(Message::new(
                &catalog::RUN_START,
                format!("failed to run {}: {e}", exe.display()),
            ));
            return 1;
        }
    };
    let signal = exit_signal(&status);
    let (code, report) = model_exit(status.code(), signal);
    if let Some(text) = report {
        let def = if signal.is_some() {
            &catalog::RUN_SIGNAL
        } else if status.code().is_some() {
            &catalog::RUN_STATUS
        } else {
            &catalog::RUN_NO_STATUS
        };
        say(Message::new(def, text));
    }
    code
}

/// Build the model executable's import library (`--dpi-import-lib`) and copy
/// it to `destination`, whose path is printed; the model is not linked or run.
fn write_import_library(
    out_dir: &std::path::Path,
    model: &[(&str, &str)],
    opts: &sim::build::CmakeBuildOpts,
    destination: &std::path::Path,
    reporter: &mut Reporter,
) -> i32 {
    let library = match sim::build::build_model_import_library(out_dir, model, opts) {
        Ok(library) => library,
        Err(e) => {
            reporter.emit(Message::new(e.message(), e.to_string()));
            return 1;
        }
    };
    if let Err(e) = std::fs::copy(&library, destination) {
        reporter.emit(Message::new(
            &catalog::HOST_WRITE_FAILED,
            format!(
                "cannot write the import library {}: {e}",
                destination.display()
            ),
        ));
        return 1;
    }
    println!("{}", destination.display());
    0
}

/// The signal that ended the model, where the platform has signals.
#[cfg(unix)]
fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    use std::os::unix::process::ExitStatusExt;
    status.signal()
}

#[cfg(not(unix))]
fn exit_signal(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

/// A lint finding as a message: the rule's id, its name as the hint.
fn lint_message(d: &LintDiag) -> Message {
    let severity = match d.severity {
        LintSeverity::Error => Severity::Error,
        LintSeverity::Warning => Severity::Warning,
        LintSeverity::Info => Severity::Info,
    };
    let mut location = String::new();
    if let Some(f) = &d.file {
        location.push_str(f);
        if d.line > 0 {
            location.push_str(&format!(":{}", d.line));
            if d.col > 0 {
                location.push_str(&format!(":{}", d.col));
            }
        }
        if let Some(logical) = &d.logical {
            location.push_str(&format!(" (`line {}:{})", logical.file, logical.line));
        }
    }
    Message {
        severity,
        location: (!location.is_empty()).then_some(location),
        id: catalog::lint_id(&d.rule),
        context: None,
        text: d.message.clone(),
        hint: Some(d.rule.clone()),
    }
}

/// The driver status and the one-line report for a finished model run. A
/// model that exits normally with a status in the portable 0-255 range reports
/// it unchanged and `llg` says nothing. Termination by a signal (`None` code
/// on Unix) or any status outside that range becomes 1 with a line naming it:
/// a Windows crash status such as 0xC0000409, which `abort()` produces through
/// the C runtime's fast-fail, would otherwise be truncated to an unrelated
/// low byte (9) by `ExitCode`, and a signal would leave no trace at all.
fn model_exit(code: Option<i32>, signal: Option<i32>) -> (i32, Option<String>) {
    if let Some(signal) = signal {
        return (
            1,
            Some(match signal_name(signal) {
                Some(name) => format!("the model was terminated by signal {signal} ({name})"),
                None => format!("the model was terminated by signal {signal}"),
            }),
        );
    }
    match code {
        Some(code) if u8::try_from(code).is_ok() => (code, None),
        // The status is a 32-bit value on Windows; show it unsigned in hex,
        // the way NTSTATUS codes are written.
        Some(code) => (
            1,
            Some(format!(
                "the model exited with status {:#010X}",
                code as u32
            )),
        ),
        None => (
            1,
            Some("the model ended without an exit status".to_string()),
        ),
    }
}

/// The names that are the same on Linux and macOS, plus the two that differ.
fn signal_name(signal: i32) -> Option<&'static str> {
    Some(match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 if cfg!(target_os = "linux") => "SIGBUS",
        10 if cfg!(target_os = "macos") => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return None,
    })
}

/// Directory name for the generated model (the design name, sanitized).
fn gen_name(gen: &sim::codegen::GeneratedModel) -> String {
    // GeneratedModel.design_name carries the same string the model header
    // comment embeds; sanitize identically so directory names stay
    // byte-compatible with previous releases.
    gen.design_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_exits_keep_byte_statuses_and_report_crashes() {
        assert_eq!(model_exit(Some(0), None), (0, None));
        assert_eq!(model_exit(Some(1), None), (1, None));
        assert_eq!(model_exit(Some(255), None), (255, None));
        let (code, report) = model_exit(Some(256), None);
        assert_eq!(code, 1);
        assert_eq!(
            report.as_deref(),
            Some("the model exited with status 0x00000100")
        );
        assert_eq!(
            model_exit(Some(-1), None),
            (
                1,
                Some("the model exited with status 0xFFFFFFFF".to_string())
            )
        );
        // STATUS_STACK_BUFFER_OVERRUN from abort() on Windows.
        assert_eq!(
            model_exit(Some(0xC000_0409_u32 as i32), None),
            (
                1,
                Some("the model exited with status 0xC0000409".to_string())
            )
        );
        assert_eq!(
            model_exit(Some(0xC000_0005_u32 as i32), None).1.as_deref(),
            Some("the model exited with status 0xC0000005")
        );
    }

    #[test]
    fn model_signals_are_named() {
        assert_eq!(
            model_exit(None, Some(6)),
            (
                1,
                Some("the model was terminated by signal 6 (SIGABRT)".to_string())
            )
        );
        assert_eq!(
            model_exit(None, Some(11)).1.as_deref(),
            Some("the model was terminated by signal 11 (SIGSEGV)")
        );
        assert_eq!(
            model_exit(None, Some(40)).1.as_deref(),
            Some("the model was terminated by signal 40")
        );
        assert_eq!(
            model_exit(None, None),
            (
                1,
                Some("the model ended without an exit status".to_string())
            )
        );
    }
}
