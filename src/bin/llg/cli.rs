//! Command-line parsing for the `llg` driver.
//!
//! The parser records only what the command line said (`None`/empty means
//! "not given"), so `settings` can apply the documented precedence: command
//! line, then environment, then `llg.toml`, then built-in defaults.

use std::path::{Path, PathBuf};

use llg::config::{PulseStyle, StopPolicy};
use llg::core::compile;
use llg::sim;

/// Print a command-line error as catalog message `$def` (exit status is the
/// caller's).
macro_rules! usage_error {
    ($def:ident, $($arg:tt)*) => {
        eprintln!(
            "{}",
            llg::core::report::Message::new(
                &llg::core::report::catalog::$def,
                format!($($arg)*)
            )
            .render()
        )
    };
}

/// Usage printed when `llg` is run without arguments. `llg` never discovers
/// `llg.toml`, so there is nothing else to run from.
pub(crate) const USAGE: &str = "usage: llg [generate options] [build options] <file.sv>... [-- <plusargs>...]
generate: --config <file>  --top <module>  --edition <v2001|sv2009>  --compilation-units <separate|merged>  --delay-select <min|typ|max>  --timescale <unit>/<precision>  --include-dir <path>  --define <NAME[=VALUE]>  --param-override <NAME=VALUE>  --define-system-task <prototype>  --libmap <file>  --libfile [<library>=]<file>  --library-order <library>[,<library>...]  --default-library <library>  --gen-only  --no-gen-only  --no-opt  --opt  --[no-]skip-idle  --vpi  --vpi-port-delays
lint:     --lint-only  --no-lint-only  --lint-json [<path>]  -Werror  -Wno-error  # lint always runs
wave:     --wave-tasks  --no-wave-tasks  --wave <file.vcd|file.fst>  --wave-depth <N>  --no-wave  --wave-deltas  --no-wave-deltas  # off by default
build:    --generator <backend>  --launcher <program>  --dpi-lib <path>...  --dpi-import-lib <path>  --cc <program>  --cflags <flags>  --model-opt-level <O0|O1|O2|O3|Os>  --[no-]model-lto  --[no-]model-pgo  --cmake <program>  --build-jobs <N>
output:   --out-dir <dir>  --runtime-cache <dir>
append:   --append-<list> <value>  # adds to the list instead of replacing it; see --help
stop:     --stop-policy <resume|exit>  # `$stop` handling (default: resume)
index:    --[no-]index-checks  # stop on an invalid index, key or new[] size (default: on)
pulse:    --pulse-reject <0-100>  --pulse-error <0-100>  --pulse-style <onevent|ondetect>  --show-cancelled  --no-show-cancelled
timing:   --no-timing-checks  --timing-checks  --no-notifiers  --notifiers  --no-timing-check-messages  --timing-check-messages  --[no-]neg-timing-checks
sdf:      --sdf [min:|typ:|max:][<scope>=]<file.sdf>...  # annotate before simulation starts
config:   llg.toml is read only when named with --config (see docs/config.md)";

/// Values of the `--append-<list>` options. They extend the list that the
/// llg.toml (or, for the replace option, the command line) supplies instead of
/// replacing it.
#[derive(Debug, Default)]
pub(crate) struct Appends {
    pub files: Vec<String>,
    pub include_dirs: Vec<String>,
    pub defines: Vec<String>,
    pub param_overrides: Vec<String>,
    pub system_subroutines: Vec<String>,
    pub library_map_files: Vec<String>,
    pub library_files: Vec<String>,
    pub library_order: Vec<String>,
    pub dpi_libraries: Vec<PathBuf>,
    pub runtime_args: Vec<String>,
}

/// The command line as given. Options absent from it stay `None`/empty.
#[derive(Debug, Default)]
pub(crate) struct Cli {
    pub config_path: Option<PathBuf>,
    pub top: Option<String>,
    pub edition: Option<compile::LanguageEdition>,
    pub compilation_unit_mode: Option<compile::CompilationUnitMode>,
    pub delay_selection: Option<compile::DelaySelection>,
    /// `--timescale <unit>/<precision>`: the time scale of design elements
    /// that declare none.
    pub default_time_scale: Option<compile::SemanticTimeScale>,
    pub include_dirs: Vec<String>,
    pub defines: Vec<String>,
    pub param_overrides: Vec<String>,
    pub system_subroutines: Vec<String>,
    pub library_map_files: Vec<String>,
    pub library_files: Vec<String>,
    pub library_order: Vec<String>,
    pub default_library: Option<String>,
    pub files: Vec<String>,
    /// `Some` once `--` appeared, even with no arguments after it.
    /// Arguments after `--`; `Some` (even empty) replaces the configured
    /// plusargs.
    pub runtime_args: Option<Vec<String>>,
    pub append: Appends,
    pub lint_only: Option<bool>,
    pub warnings_as_errors: Option<bool>,
    pub lint_json_mode: Option<bool>,
    pub lint_json_path: Option<PathBuf>,
    /// `Some(None)` after `--no-wave`, which cancels a configured waveform.
    pub wave_file: Option<Option<PathBuf>>,
    pub wave_depth: Option<u32>,
    /// `--wave-tasks` / `--no-wave-tasks`.
    pub wave_tasks: Option<bool>,
    /// `--wave-deltas` / `--no-wave-deltas`.
    pub wave_deltas: Option<bool>,
    pub generator: Option<String>,
    pub dpi_libraries: Vec<PathBuf>,
    /// `--dpi-import-lib <path>`: write the model executable's import
    /// library there instead of building and running the model.
    pub dpi_import_lib: Option<PathBuf>,
    pub launcher: Option<String>,
    pub cc: Option<String>,
    pub cflags: Option<String>,
    pub model_opt_level: Option<sim::build::ModelOptLevel>,
    pub model_lto: Option<sim::build::ModelLto>,
    pub model_pgo: Option<sim::build::ModelPgo>,
    pub cmake: Option<String>,
    pub build_jobs: Option<usize>,
    pub out_dir: Option<PathBuf>,
    pub runtime_cache: Option<PathBuf>,
    pub gen_only: Option<bool>,
    pub optimize: Option<bool>,
    /// `--[no-]skip-idle`: clock domain members skip the turns that provably
    /// change nothing (default: on with optimization).
    pub skip_idle: Option<bool>,
    /// `--vpi`: emit the VPI object catalog for run-time applications.
    pub vpi: bool,
    /// `--vpi-port-delays`: keep every port separate so a VPI application
    /// can give it delays (implies `--vpi`).
    pub vpi_port_delays: bool,
    pub stop_policy: Option<StopPolicy>,
    /// `--pulse-reject`/`--pulse-error`: module path pulse limits in percent
    /// of each path delay.
    pub pulse_reject: Option<u8>,
    pub pulse_error: Option<u8>,
    /// `--pulse-style`/`--show-cancelled`: replace every specify-block
    /// pulse style or showcancelled declaration.
    pub pulse_style: Option<PulseStyle>,
    pub show_cancelled: Option<bool>,
    /// `--[no-]timing-checks`, `--[no-]notifiers`,
    /// `--[no-]timing-check-messages`: simulate system timing checks, toggle
    /// their notifiers and report their violations (all default on).
    pub timing_checks: Option<bool>,
    pub notifiers: Option<bool>,
    pub timing_check_messages: Option<bool>,
    /// `--[no-]neg-timing-checks`: simulate negative `$setuphold`/`$recrem`
    /// limits and `$nochange` offsets through delayed signals (default off:
    /// they count as 0).
    pub neg_timing_checks: Option<bool>,
    /// `--[no-]index-checks`: stop the run on an invalid index, key or `new[]`
    /// size where some simulators stop it (default on); off applies the
    /// text's result, or an empty array for a `new[]` size.
    pub index_checks: Option<bool>,
    /// `--code-coverage[=statement,toggle]` / `--no-code-coverage`: collect
    /// statement and toggle coverage from time 0 without a `$coverage_*`
    /// call (no list: both; the negation: neither).
    pub code_coverage: Option<sim::codegen::CodeCoverageKinds>,
    /// `--sdf [min:|typ:|max:][scope=]file`, repeatable: SDF files annotated
    /// before simulation starts, in order (IEEE 1800-2009 32).
    pub sdf: Vec<sim::codegen::SdfCommand>,
}

pub(crate) fn parse_args(args: Vec<String>) -> Result<Cli, i32> {
    let mut top: Option<String> = None;
    let mut edition: Option<compile::LanguageEdition> = None;
    let mut compilation_unit_mode: Option<compile::CompilationUnitMode> = None;
    let mut delay_selection: Option<compile::DelaySelection> = None;
    let mut default_time_scale: Option<compile::SemanticTimeScale> = None;
    let mut include_dirs: Vec<String> = Vec::new();
    let mut defines: Vec<String> = Vec::new();
    let mut system_subroutines: Vec<String> = Vec::new();
    let mut library_map_files: Vec<String> = Vec::new();
    let mut library_files: Vec<String> = Vec::new();
    let mut library_order: Vec<String> = Vec::new();
    let mut default_library: Option<String> = None;
    let mut param_overrides: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    let mut runtime_args: Option<Vec<String>> = None;
    let mut config_path: Option<PathBuf> = None;
    let mut append = Appends::default();
    let mut lint_only: Option<bool> = None;
    let mut warnings_as_errors: Option<bool> = None;
    let mut lint_json_mode: Option<bool> = None;
    let mut lint_json_path: Option<PathBuf> = None;
    let mut wave_file: Option<Option<PathBuf>> = None;
    let mut wave_depth: Option<u32> = None;
    let mut wave_tasks: Option<bool> = None;
    let mut wave_deltas: Option<bool> = None;
    let mut generator: Option<String> = None;
    let mut dpi_libraries: Vec<PathBuf> = Vec::new();
    let mut dpi_import_lib: Option<PathBuf> = None;
    let mut launcher: Option<String> = None;
    let mut cc: Option<String> = None;
    let mut cflags: Option<String> = None;
    let mut model_opt_level: Option<sim::build::ModelOptLevel> = None;
    let mut model_lto: Option<sim::build::ModelLto> = None;
    let mut model_pgo: Option<sim::build::ModelPgo> = None;
    let mut cmake: Option<String> = None;
    let mut build_jobs: Option<usize> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut runtime_cache: Option<PathBuf> = None;
    let mut gen_only: Option<bool> = None;
    let mut optimize: Option<bool> = None;
    let mut skip_idle: Option<bool> = None;
    let mut vpi = false;
    let mut vpi_port_delays = false;
    let mut stop_policy: Option<StopPolicy> = None;
    let mut pulse_reject: Option<u8> = None;
    let mut pulse_error: Option<u8> = None;
    let mut pulse_style: Option<PulseStyle> = None;
    let mut show_cancelled: Option<bool> = None;
    let mut timing_checks: Option<bool> = None;
    let mut notifiers: Option<bool> = None;
    let mut timing_check_messages: Option<bool> = None;
    let mut neg_timing_checks: Option<bool> = None;
    let mut index_checks: Option<bool> = None;
    let mut code_coverage: Option<sim::codegen::CodeCoverageKinds> = None;
    let mut sdf: Vec<sim::codegen::SdfCommand> = Vec::new();
    let mut it = args.into_iter().peekable();
    while let Some(a) = it.next() {
        if a == "--" {
            runtime_args = Some(it.collect());
            break;
        }
        match a.as_str() {
            "--help" | "-h" => {
                println!(
                    "Lapligence Verilog/SystemVerilog simulator

Usage: llg [OPTIONS] [<file.sv>...] [-- <plusargs>...]

Every run lints the design first: lint errors stop the run, warnings do not
(unless -Werror).

Options and sources may also come from an llg.toml (docs/config.md), read only
when named with --config. Precedence: command line, then environment, then the
file, then built-in defaults. A list option (-I, -D, -G, -v, -L, --libmap,
--define-system-task, --dpi-lib, <file.sv>, plusargs after --) replaces the
file's list when given; its --append-<list> twin adds to the list instead:
--append-source, --append-include-dir, --append-define, --append-param-override,
--append-define-system-task, --append-libmap, --append-libfile,
--append-library-order, --append-dpi-lib, --append-plusarg. Given together,
the replace values come first, then the appended ones. A later NAME=VALUE
replaces an earlier one for the same NAME.

Options:
  -h, --help                 Print help and exit
  -V, --version              Print the package version and exit
      --config <file>        Read this llg.toml (a missing file is an error); its
                              [lint] rules configure the linter
      --top <module>         Select the top module by name
      --edition <v2001|sv2009>
                              Select the language edition (default: sv2009)
      --compilation-units <separate|merged>
                              Select compilation-unit grouping (default: separate)
      --delay-select <min|typ|max>
                              Use this value of every min:typ:max expression
                              (default: typ)
      --timescale <unit>/<precision>
                              Time scale of design elements without `timescale,
                              timeunit or timeprecision, e.g. 10us/1ns (default:
                              1ns/1ps, with a missing-timescale lint warning)
  -I, --include-dir <path>   Search directory for `include files and for the
                              definitions of modules the sources do not define
                              (repeatable)
  -D, --define <NAME[=VALUE]> Define a preprocessor macro (repeatable)
  -G, --param-override <NAME=VALUE>
                              Override a top-level parameter (repeatable)
      --define-system-task <prototype>
                              Define a VPI system task/function prototype
      --libmap <file>        Admit a library map file (repeatable)
      -v, --libfile <[library=]file>
                              Admit a source file into a named library (repeatable)
      -L, --library-order <library>[,<library>...]
                              Set the default configuration library search order
      --default-library <name>
                              Name the default source library (default: work)
      --lint-only            Lint without generating or running the model
      --no-lint-only         Generate and run after lint (overrides llg.toml)
      --lint-json [<path>]   Report lint as JSON and exit (implies --lint-only)
      -Werror                Treat lint warnings, a virtual-method override
                              that changes visibility, a derived-class
                              handle array assigned to a base-class array
                              and $warning elaboration tasks as errors
      -Wno-error             Keep lint warnings as warnings (overrides llg.toml)
      --wave-tasks           Run the design's $dumpfile, $dumpvars, $dumpon,
                              $dumpoff, $dumpall, $dumpflush and $dumplimit;
                              without it or --wave they do nothing (the
                              model is built without waveform support)
      --no-wave-tasks        Ignore the design's $dump tasks (overrides
                              llg.toml waveform.tasks)
      --wave <file>          Dump every signal from time 0 into this .vcd or .fst
                              file; replaces the $dumpfile name and $dumpvars
                              selection, and runs the other $dump tasks
      --wave-depth <N>       Dump N hierarchy levels below each top (default: 0, all)
      --no-wave              Cancel a configured waveform file (llg.toml
                              waveform.file)
      --wave-deltas          Record every value change of a dumped variable, in
                              execution order, instead of its end-of-step value
                              (several records per time step; larger and slower
                              dumps; also for $dumpvars)
      --no-wave-deltas       Record end-of-step values (overrides llg.toml)
      --gen-only             Emit C model sources without building
      --no-gen-only          Build and run (overrides llg.toml gen_only)
      --no-opt               Disable simulator optimization passes
      --opt                  Enable simulator optimization passes (overrides llg.toml)
      --no-skip-idle         Run every turn of a clock domain member, also one
                              that provably changes nothing (default: skipped
                              when optimization is on)
      --skip-idle            Skip those turns (overrides llg.toml and --no-opt)
      --vpi                  Keep the VPI object catalog for an application loaded
                              with LLG_VPI_PLUGIN (implied by --dpi-lib and by
                              --define-system-task call sites)
      --vpi-port-delays      Keep every input and output port a separate net so a
                              VPI application can give ports module input port
                              and intermodule path delays (implies --vpi; by
                              default ports between nets merge into one net)
      --stop-policy <resume|exit>
                              Handle `$stop` by resuming (default) or exiting
      --pulse-reject <0-100> Module path reject limit in percent of each path
                              delay (default: 100; PATHPULSE$ specparams win)
      --pulse-error <0-100>  Module path error limit in percent of each path
                              delay (default: 100; not below --pulse-reject)
      --pulse-style <onevent|ondetect>
                              Pulse style of every module path output
                              (default: the pulsestyle_* declarations, else onevent)
      --show-cancelled       Show cancelled module path pulses as x on every output
      --no-show-cancelled    Never show cancelled pulses (default: the
                              showcancelled declarations)
      --no-timing-checks     Do not simulate system timing checks: no reports,
                              no notifier changes (default: simulated)
      --timing-checks        Simulate system timing checks (overrides llg.toml)
      --no-notifiers         Report timing violations without changing their
                              notifiers (default: notifiers toggle)
      --notifiers            Toggle notifiers on timing violations (overrides
                              llg.toml)
      --no-timing-check-messages
                              Change notifiers without reporting timing
                              violations (default: reported on stderr)
      --timing-check-messages
                              Report timing violations (overrides llg.toml)
      --neg-timing-checks    Simulate negative $setuphold/$recrem limits and
                              $nochange offsets with delayed signals (default:
                              negative limits count as 0)
      --no-neg-timing-checks Count negative timing check limits as 0
                              (overrides llg.toml)
      --no-index-checks      Apply the IEEE 1800 result of an invalid queue
                              index, X/Z associative key or missing `ref`
                              element, and empty the array at a negative or
                              X/Z new[] size, instead of stopping (default:
                              stop)
      --index-checks         Stop on those accesses (overrides llg.toml)
      --code-coverage[=statement,toggle]
                              Collect statement and toggle coverage (default:
                              both) from time 0, as a $coverage_control START
                              at time 0 would, without a $coverage_* call
      --no-code-coverage     Collect only the coverage the design or the VPI
                              asks for (overrides llg.toml)
      --sdf [min:|typ:|max:][<scope>=]<file.sdf>
                              Annotate the SDF file into <scope> (default: the
                              top instance) before simulation starts, with the
                              minimum, typical or maximum values (default: as
                              --delay-select); repeatable, applied in order
      --                    Pass remaining arguments to the generated simulator
                              (replaces the llg.toml plusargs, even when empty)
      --generator <backend>  Select the CMake generator
                              (default: $CMAKE_GENERATOR, build.generator, Ninja)
      --launcher <program>   Select the CMake C compiler launcher
                              (default: $LLG_C_LAUNCHER, build.launcher, none)
      --dpi-lib <path>       Link one explicit DPI-C library (repeatable)
      --dpi-import-lib <path>
                              Write the model executable's import library (MSVC)
                              for a Windows DPI-C or VPI DLL to link against,
                              then stop without building or running the model
      --cc <program>         C compiler for the model
                              (default: $LLG_CC, $CC, {default_cc})
      --cflags <flags>       Extra C compiler flags (default: $LLG_CFLAGS)
                              Appended after the model optimization level
      --model-opt-level <O0|O1|O2|O3|Os>
                              Model/runtime C optimization (default: {model_opt_default})
                              MSVC: O0=/Od, O1/Os=/O1, O2/O3=/O2
      --model-lto, --no-model-lto
                              Link a split model with link-time optimization;
                              when on, configure fails if the toolchain lacks it
                              (default: $LLG_MODEL_LTO, build.model_lto, {model_lto_default})
      --model-pgo, --no-model-pgo
                              Build model and runtime with a profile of the model's
                              first run: an instrumented build, one training run
                              (output in <model>/pgo/training.log), a second build;
                              later runs of the same model reuse it; GCC or Clang
                              (default: $LLG_MODEL_PGO, build.model_pgo, {model_pgo_default})
      --cmake <program>      CMake program (default: $LLG_CMAKE, cmake)
      --build-jobs <N>       Parallel compile jobs (default: $CMAKE_BUILD_PARALLEL_LEVEL,
                              available CPUs)
      --out-dir <dir>        Output root; the model goes to <dir>/sim/<design>
                              (default: build)
      --runtime-cache <dir>  Runtime archive cache (default: $LLG_RUNTIME_CACHE_DIR,
                              <out-dir>/llg-runtime-cache)",
                    default_cc = sim::build::DEFAULT_C_COMPILER,
                    model_opt_default = sim::build::DEFAULT_MODEL_OPT_LEVEL
                        .gnu_flag()
                        .trim_start_matches('-'),
                    model_lto_default = match sim::build::DEFAULT_MODEL_LTO {
                        sim::build::ModelLto::On => "on",
                        sim::build::ModelLto::Off => "off",
                    },
                    model_pgo_default = match sim::build::DEFAULT_MODEL_PGO {
                        sim::build::ModelPgo::On => "on",
                        sim::build::ModelPgo::Off => "off",
                    },
                );
                return Err(0);
            }
            "--version" | "-V" => {
                println!("llg {}", env!("CARGO_PKG_VERSION"));
                return Err(0);
            }
            "--top" | "-top" => match it.next() {
                Some(name) => match llg::config::validate_top_name(&name) {
                    Ok(()) => top = Some(name),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "--top: {error}");
                        return Err(2);
                    }
                },
                None => {
                    usage_error!(CLI_OPTION_VALUE, "--top requires a module name");
                    return Err(2);
                }
            },
            "--edition" => match it.next() {
                Some(value) => match value.parse() {
                    Ok(value) => edition = Some(value),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "{error}");
                        return Err(2);
                    }
                },
                None => {
                    usage_error!(CLI_OPTION_VALUE, "--edition requires v2001 or sv2009");
                    return Err(2);
                }
            },
            "--compilation-units" | "--compilation-unit-mode" => match it.next() {
                Some(value) => match value.parse() {
                    Ok(value) => compilation_unit_mode = Some(value),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "{error}");
                        return Err(2);
                    }
                },
                None => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--compilation-units requires separate or merged"
                    );
                    return Err(2);
                }
            },
            "--delay-select" => match it.next() {
                Some(value) => match value.parse() {
                    Ok(value) => delay_selection = Some(value),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "--delay-select: {error}");
                        return Err(2);
                    }
                },
                None => {
                    usage_error!(CLI_OPTION_VALUE, "--delay-select requires min, typ or max");
                    return Err(2);
                }
            },
            "--timescale" => match it.next() {
                Some(value) => match value.parse() {
                    Ok(value) => default_time_scale = Some(value),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "--timescale: {error}");
                        return Err(2);
                    }
                },
                None => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--timescale requires <unit>/<precision>, e.g. 1ns/1ps"
                    );
                    return Err(2);
                }
            },
            "--include-dir" | "-I" => match it.next() {
                Some(path) if !path.is_empty() => include_dirs.push(path),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--include-dir requires a path");
                    return Err(2);
                }
            },
            "--define" | "-D" => match it.next() {
                Some(define) if !define.is_empty() => defines.push(define),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--define requires NAME or NAME=VALUE");
                    return Err(2);
                }
            },
            "--define-system-task" => match it.next() {
                Some(prototype) if !prototype.is_empty() => system_subroutines.push(prototype),
                _ => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--define-system-task requires a prototype"
                    );
                    return Err(2);
                }
            },
            "--libmap" | "--library-map" => match it.next() {
                Some(path) if !path.is_empty() => library_map_files.push(path),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--libmap requires a file path");
                    return Err(2);
                }
            },
            "--libfile" | "-v" => match it.next() {
                Some(path) if !path.is_empty() => library_files.push(path),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--libfile requires [library=]file");
                    return Err(2);
                }
            },
            "--library-order" | "-L" => match it.next().as_deref().map(split_library_order) {
                Some(Some(names)) => library_order.extend(names),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--library-order requires a library name");
                    return Err(2);
                }
            },
            "--default-library" | "--defaultLibName" => match it.next() {
                Some(value) if !value.is_empty() => default_library = Some(value),
                _ => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--default-library requires a library name"
                    );
                    return Err(2);
                }
            },
            "--config" => match it.next() {
                Some(path) if !path.is_empty() => config_path = Some(PathBuf::from(path)),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--config requires a file path");
                    return Err(2);
                }
            },
            "--append-source" => append_value(&mut it, "--append-source", &mut append.files)?,
            "--append-include-dir" => {
                append_value(&mut it, "--append-include-dir", &mut append.include_dirs)?
            }
            "--append-define" => append_value(&mut it, "--append-define", &mut append.defines)?,
            "--append-param-override" => match it.next() {
                Some(entry) if valid_param_override(&entry) => append.param_overrides.push(entry),
                _ => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--append-param-override requires NAME=VALUE with an identifier NAME"
                    );
                    return Err(2);
                }
            },
            "--append-define-system-task" => append_value(
                &mut it,
                "--append-define-system-task",
                &mut append.system_subroutines,
            )?,
            "--append-libmap" => {
                append_value(&mut it, "--append-libmap", &mut append.library_map_files)?
            }
            "--append-libfile" => {
                append_value(&mut it, "--append-libfile", &mut append.library_files)?
            }
            "--append-library-order" => match it.next().as_deref().map(split_library_order) {
                Some(Some(names)) => append.library_order.extend(names),
                _ => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--append-library-order requires a library name"
                    );
                    return Err(2);
                }
            },
            "--append-dpi-lib" => match it.next() {
                Some(path) if !path.is_empty() => append.dpi_libraries.push(PathBuf::from(path)),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--append-dpi-lib requires a library path");
                    return Err(2);
                }
            },
            "--append-plusarg" => {
                append_value(&mut it, "--append-plusarg", &mut append.runtime_args)?
            }
            "--param-override" | "-G" => match it.next() {
                Some(entry) if valid_param_override(&entry) => param_overrides.push(entry),
                _ => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--param-override requires NAME=VALUE with an identifier NAME"
                    );
                    return Err(2);
                }
            },
            "--generator" | "-generator" => match it.next() {
                Some(g) => generator = Some(g),
                None => {
                    usage_error!(CLI_OPTION_VALUE, "--generator requires a backend name");
                    return Err(2);
                }
            },
            "--dpi-lib" => match it.next() {
                Some(path) if !path.is_empty() => dpi_libraries.push(PathBuf::from(path)),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--dpi-lib requires a library path");
                    return Err(2);
                }
            },
            "--dpi-import-lib" => match it.next() {
                Some(path) if !path.is_empty() => dpi_import_lib = Some(PathBuf::from(path)),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--dpi-import-lib requires an output path");
                    return Err(2);
                }
            },
            "--launcher" => match it.next() {
                Some(value) if !value.is_empty() => launcher = Some(value),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--launcher requires a program name");
                    return Err(2);
                }
            },
            "--cc" => match it.next() {
                Some(value) if !value.is_empty() => cc = Some(value),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--cc requires a compiler program");
                    return Err(2);
                }
            },
            // Empty flags are meaningful: they clear an inherited $LLG_CFLAGS.
            "--cflags" => match it.next() {
                Some(value) => cflags = Some(value),
                None => {
                    usage_error!(CLI_OPTION_VALUE, "--cflags requires a flag string");
                    return Err(2);
                }
            },
            "--cmake" => match it.next() {
                Some(value) if !value.is_empty() => cmake = Some(value),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--cmake requires a program");
                    return Err(2);
                }
            },
            "--build-jobs" => match it.next().map(|value| value.parse::<usize>()) {
                Some(Ok(value)) if value > 0 => build_jobs = Some(value),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--build-jobs requires a positive integer");
                    return Err(2);
                }
            },
            "--model-opt-level" => match it.next().as_deref().map(sim::build::ModelOptLevel::parse)
            {
                Some(Ok(value)) => model_opt_level = Some(value),
                _ => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--model-opt-level requires O0, O1, O2, O3 or Os"
                    );
                    return Err(2);
                }
            },
            "--model-lto" => model_lto = Some(sim::build::ModelLto::On),
            "--no-model-lto" => model_lto = Some(sim::build::ModelLto::Off),
            "--model-pgo" => model_pgo = Some(sim::build::ModelPgo::On),
            "--no-model-pgo" => model_pgo = Some(sim::build::ModelPgo::Off),
            "--out-dir" => match it.next() {
                Some(value) if !value.is_empty() => out_dir = Some(PathBuf::from(value)),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--out-dir requires a directory");
                    return Err(2);
                }
            },
            "--runtime-cache" => match it.next() {
                Some(value) if !value.is_empty() => runtime_cache = Some(PathBuf::from(value)),
                _ => {
                    usage_error!(CLI_OPTION_VALUE, "--runtime-cache requires a directory");
                    return Err(2);
                }
            },
            "--wave" => match it.next() {
                Some(path) if llg::config::is_waveform_file(Path::new(&path)) => {
                    wave_file = Some(Some(PathBuf::from(path)));
                }
                _ => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--wave requires a file ending in .vcd or .fst"
                    );
                    return Err(2);
                }
            },
            "--wave-depth" => match it.next().map(|value| value.parse::<u32>()) {
                Some(Ok(depth)) => wave_depth = Some(depth),
                _ => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--wave-depth requires a non-negative integer (0 dumps all levels)"
                    );
                    return Err(2);
                }
            },
            "--no-wave" => wave_file = Some(None),
            "--wave-tasks" => wave_tasks = Some(true),
            "--no-wave-tasks" => wave_tasks = Some(false),
            "--wave-deltas" => wave_deltas = Some(true),
            "--no-wave-deltas" => wave_deltas = Some(false),
            "--gen-only" | "-gen-only" => gen_only = Some(true),
            "--no-gen-only" => gen_only = Some(false),
            "--no-opt" => optimize = Some(false),
            "--opt" => optimize = Some(true),
            "--skip-idle" => skip_idle = Some(true),
            "--no-skip-idle" => skip_idle = Some(false),
            "--vpi" => vpi = true,
            "--vpi-port-delays" => vpi_port_delays = true,
            "--stop-policy" => match it.next() {
                Some(value) => match StopPolicy::parse(&value) {
                    Ok(policy) => stop_policy = Some(policy),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "--stop-policy {error}");
                        return Err(2);
                    }
                },
                None => {
                    usage_error!(CLI_OPTION_VALUE, "--stop-policy requires resume or exit");
                    return Err(2);
                }
            },
            "--pulse-reject" | "--pulse-error" => {
                let Some(value) = it.next() else {
                    usage_error!(CLI_OPTION_VALUE, "{a} requires an integer from 0 to 100");
                    return Err(2);
                };
                match llg::config::parse_pulse_percent(&value) {
                    Ok(percent) if a == "--pulse-reject" => pulse_reject = Some(percent),
                    Ok(percent) => pulse_error = Some(percent),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "{a}: {error}");
                        return Err(2);
                    }
                }
            }
            "--pulse-style" => match it.next() {
                Some(value) => match PulseStyle::parse(&value) {
                    Ok(style) => pulse_style = Some(style),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "--pulse-style: {error}");
                        return Err(2);
                    }
                },
                None => {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--pulse-style requires onevent or ondetect"
                    );
                    return Err(2);
                }
            },
            "--show-cancelled" => show_cancelled = Some(true),
            "--no-show-cancelled" => show_cancelled = Some(false),
            "--timing-checks" => timing_checks = Some(true),
            "--no-timing-checks" => timing_checks = Some(false),
            "--notifiers" => notifiers = Some(true),
            "--no-notifiers" => notifiers = Some(false),
            "--timing-check-messages" => timing_check_messages = Some(true),
            "--no-timing-check-messages" => timing_check_messages = Some(false),
            "--sdf" => {
                let Some(value) = it.next() else {
                    usage_error!(
                        CLI_OPTION_VALUE,
                        "--sdf requires [min:|typ:|max:][scope=]file"
                    );
                    return Err(2);
                };
                match sim::codegen::SdfCommand::parse(&value) {
                    Ok(command) => sdf.push(command),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "{error}");
                        return Err(2);
                    }
                }
            }
            "--neg-timing-checks" => neg_timing_checks = Some(true),
            "--no-neg-timing-checks" => neg_timing_checks = Some(false),
            "--index-checks" => index_checks = Some(true),
            "--no-index-checks" => index_checks = Some(false),
            "--code-coverage" => code_coverage = Some(sim::codegen::CodeCoverageKinds::ALL),
            "--no-code-coverage" => {
                code_coverage = Some(sim::codegen::CodeCoverageKinds::default());
            }
            option if option.starts_with("--code-coverage=") => {
                let list = &option["--code-coverage=".len()..];
                match sim::codegen::CodeCoverageKinds::parse(list.split(',')) {
                    Ok(kinds) => code_coverage = Some(kinds),
                    Err(error) => {
                        usage_error!(CLI_OPTION_VALUE, "--code-coverage: {error}");
                        return Err(2);
                    }
                }
            }
            "--lint-only" => lint_only = Some(true),
            "--no-lint-only" => {
                lint_only = Some(false);
                lint_json_mode = Some(false);
            }
            "-Werror" => warnings_as_errors = Some(true),
            "-Wno-error" => warnings_as_errors = Some(false),
            "--lint-json" | "-lint-json" => {
                lint_json_mode = Some(true);
                // The optional output path is the next token when it does not
                // start with `-`; otherwise the JSON goes to stdout.
                if let Some(next) = it.peek() {
                    if !next.starts_with('-') {
                        lint_json_path = it.next().map(PathBuf::from);
                    }
                }
            }
            option if option.starts_with('-') => {
                usage_error!(
                    CLI_UNKNOWN_OPTION,
                    "unknown option `{option}` (see llg --help)"
                );
                return Err(2);
            }
            _ => files.push(a),
        }
    }
    Ok(Cli {
        config_path,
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
        append,
        lint_only,
        warnings_as_errors,
        lint_json_mode,
        lint_json_path,
        wave_file,
        wave_depth,
        wave_tasks,
        wave_deltas,
        generator,
        dpi_libraries,
        dpi_import_lib,
        launcher,
        cc,
        cflags,
        model_opt_level,
        model_lto,
        model_pgo,
        cmake,
        build_jobs,
        out_dir,
        runtime_cache,
        gen_only,
        optimize,
        skip_idle,
        vpi,
        vpi_port_delays,
        stop_policy,
        pulse_reject,
        pulse_error,
        pulse_style,
        show_cancelled,
        timing_checks,
        notifiers,
        timing_check_messages,
        neg_timing_checks,
        index_checks,
        code_coverage,
        sdf,
    })
}

/// The next token of an `--append-<list>` option, which must be non-empty.
fn append_value(
    it: &mut impl Iterator<Item = String>,
    flag: &str,
    into: &mut Vec<String>,
) -> Result<(), i32> {
    match it.next() {
        Some(value) if !value.is_empty() => {
            into.push(value);
            Ok(())
        }
        _ => {
            usage_error!(CLI_OPTION_VALUE, "{flag} requires a value");
            Err(2)
        }
    }
}

/// The names of a comma-separated library order, or `None` when it names none.
fn split_library_order(value: &str) -> Option<Vec<String>> {
    let names: Vec<String> = value
        .split(',')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    (!names.is_empty()).then_some(names)
}

/// `NAME=VALUE` with a SystemVerilog identifier name and a nonempty value.
fn valid_param_override(entry: &str) -> bool {
    let Some((name, value)) = entry.split_once('=') else {
        return false;
    };
    let mut chars = name.chars();
    let valid_name = matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    valid_name && !value.is_empty()
}
