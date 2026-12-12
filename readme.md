# Lapligence (`llg`)

Lapligence shares a Slang frontend and owned Rust analysis between two programs:

- **`llg`** compiles/elaborates HDL, runs 24 configurable lint rules, and emits
  optimized C11 that CMake builds and executes. It supports source-only output,
  readable/JSON lint reports and VCD/FST waveform tasks.
- **`llg_ls`** is a stdio language server with compiler/lint diagnostics, semantic
  highlighting, hover, completion, definitions/references, symbols, rename and a
  read-only hierarchy explorer. It tracks unsaved buffers and configuration for
  independent workspace roots.

## Simplified simulator workflow

```text
Verilog/SystemVerilog
        |
        v
 Parse and elaborate (using Slang)
        |
        v
       IR
        |
        +----> lint and editor analysis ----> llg_ls
        |
        +----> optimize ----> emit C11 ----> build ----> run ----> llg
```
The language implementation is incomplete. See
[simulator feature status](docs/sim_features.md) for supported forms/limits and
[lint rules](src/core/lint/readme.md) for linting. Semantic choices where the
standard needed interpretation are listed, with portable test cases, in the
[LRM decision register](docs/lrm_decisions.md); what a design sees at time 0
is explained in [time-zero initialization](docs/time_zero_initialization.md).
The first native frontend build can take
several minutes and use several gigabytes.

## Platform support

The release workflow is configured to build `llg` and `llg_ls` for these
targets (Windows on ARM: `llg_ls` only; `llg` unsupported):

| Platform | Target | `llg_ls`, lint, and C generation | Generated simulator |
| --- | --- | --- | --- |
| Linux x86_64 | `x86_64-unknown-linux-musl` | Release target; validation pending | Musl validation pending |
| Linux arm64 | `aarch64-unknown-linux-musl` | Release target | Not yet supported |
| Windows x86_64 | `x86_64-pc-windows-msvc` | Release target | CI build/run configured; native validation pending |
| Windows arm64 | `aarch64-pc-windows-msvc` | `llg_ls` only; native validation pending | Unsupported (`llg` is not built or packaged) |
| macOS arm64 | `aarch64-apple-darwin` | Release target | Not yet supported |

These are configured targets, not equivalent validation claims. Recorded native
Slang-only evidence is Linux x86_64/glibc; local musl execution remains pending.

CI tests and builds all targets above on pushes to `master`, or when you select
a branch or tag under **Actions → CI → Run workflow**, and keeps that run's
packages for 7 days (the next `master` run deletes them). Pushing a tag such as
`v1.2.3` on a `master` commit creates a draft release holding the packages of
that commit's latest CI run, without building or testing again. That run must
have passed and the tag must match the `Cargo.toml` version, so push the tag
after the commit's CI passes (or rerun the Release workflow once it has). Push
one release tag at a time, then add the notes and publish the draft by hand.
For a tag such as `v1.2.3`, download packages use
`lapligence-1.2.3-<os>-<arch>.<ext>`: `os` is `linux`, `windows`, or `macos`,
and `arch` is `x86_64` or `arm64` for the targets above. Windows packages are ZIP
files; Linux and macOS packages are `.tar.gz` files. Each includes `llg`,
`llg_ls` (with `.exe` on Windows), `readme.md`, and `LICENSE`; the Windows arm64
package holds `llg_ls.exe`, `readme.md` and `LICENSE` only. Running a locally built
`llg` on Windows on ARM exits 2 with an "unsupported platform" message. SHA-256 checksum
files accompany the packages.

The generated simulator uses a bundled pure-C11 stackless coroutine runtime.
CI's Windows x86_64 build job configures generated-model build/run checks for
MSVC x64 only; Windows on ARM has no simulator lane. Configured lanes remain unvalidated until
native results are recorded.
Other table entries likewise remain configuration, not support claims.

## Build prerequisites

All platforms require:

- A recursive Git checkout: `git submodule update --init --recursive`.
- Rust and Cargo 1.100.0 from [rustup](https://rustup.rs/), as pinned in
  [`rust-toolchain.toml`](rust-toolchain.toml).
- CMake 3.20 or newer.
- [Ninja](https://ninja-build.org/) on `PATH` to build simulation models:
  `llg` configures generated models with `-G Ninja` unless `--generator`,
  `CMAKE_GENERATOR` or `build.generator` selects another CMake generator.
- A C and C++ compiler with the platform's standard build tools.
- Python 3 for Slang's syntax and diagnostic generators.
- `patch`, or Git with `git apply` support.

Waveform support needs no system zlib. `llg` embeds the zlib sources it needs
from the `vendor/zlib` submodule (v1.3.2) and compiles them, with prefixed
symbols, only into generated models that dump waveforms. Likewise, models'
packed values use GMP kernels without an installed GMP: `llg` writes the
generic-C GMP subset they use from the `vendor/gmp` submodule (6.3.0) beside
every model and compiles it with CMake; `GMP_ROOT` may name an installation
instead. Generated models therefore require a 64-bit little-endian target.

`Cargo.lock` pins the Rust dependency graph. Use Cargo's `--locked` option for
reproducible builds and tests; the root commit's gitlink pins `vendor/slang`.
The serialized U05 baseline and per-patch workflow is
documented in [`tests/readme.md`](tests/readme.md).

### Linux

On Ubuntu or Debian, install the native prerequisites:

```sh
sudo apt-get update
sudo apt-get install build-essential cmake ninja-build patch python3
```

Build both programs:

```sh
cargo build --locked --release --bin llg --bin llg_ls
```

For a fully static Linux x86_64 build, the included Docker image provides the
musl toolchain and native dependencies:

```sh
docker build --platform linux/amd64 --build-arg UID=$(id -u) \
  --build-arg GID=$(id -g) -t llg-dev .
mkdir -p target
docker run --rm --platform linux/amd64 -v "$(pwd)":/workspace \
  llg-dev cargo build --locked --release --bin llg --bin llg_ls \
  --target x86_64-unknown-linux-musl
```

The image uses the supplied non-root UID/GID. Create the mounted `target` as your
host user; repair root-owned output with
`sudo chown -R "$(id -u):$(id -g)" target`. Rebuild the image when its user differs.

### macOS arm64

- Install Xcode Command Line Tools: `xcode-select --install`.
- Install CMake, Ninja and Python 3 with your package manager (for example
  `brew install cmake ninja python`).
- Add and build the Rust target:

```sh
rustup target add aarch64-apple-darwin
cargo build --locked --release --bin llg --bin llg_ls \
  --target aarch64-apple-darwin
```

### Windows

- Install Visual Studio Build Tools with the **Desktop development with C++**
  workload and the Windows SDK. Its **C++ CMake tools for Windows** component
  puts Ninja on the Developer PowerShell's `PATH`; a standalone Ninja works too.
- Install CMake, Python 3, Git, and Rust 1.100.0.
- Run the build from a matching MSVC Developer PowerShell.

Build for x86_64:

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --locked --release --bin llg --bin llg_ls `
  --target x86_64-pc-windows-msvc
```

For Windows arm64 (language server only; `llg` is unsupported there), install the
MSVC arm64 tools and build just the server:

```powershell
rustup target add aarch64-pc-windows-msvc
cargo build --locked --release --bin llg_ls --target aarch64-pc-windows-msvc
```

## Optional development accelerators

Sccache for Rust compilation and mold for linking are **off by default**. Install
the tools you want on `PATH`; mold requires a Linux GNU Rust host and a C compiler.
From the repository root, enable either or both for plain Cargo in Bash:

```bash
export LLG_SCCACHE=1 LLG_MOLD=1; source scripts/dev-env.sh
cargo build --locked --profile quick --bin llg -v
```

Omit either environment variable to enable only the other tool. For the test
runner, use `scripts/run-tests.sh --cargo-profile quick --test sim_function
--sccache --mold` (omit either flag as needed). Requested tools must be installed;
missing tools produce an error. An existing `RUSTC_WRAPPER` is preserved.

In verbose compiler commands, check for `scripts/sccache.sh` and
`-C linker=.../scripts/mold-linker.sh`; `sccache --show-stats` reports cache usage.
On Linux, `readelf --string-dump .comment target/quick/llg` should identify mold.
See [development accelerators](tests/readme.md#optional-development-accelerators)
for native C/C++ caching, platform limits, and thread controls.

## Using `llg`

```text
llg [options] [<file.sv>...] [-- <plusargs>...]
```

Options can also come from an `llg.toml`, read only when named with
`--config <file>` (which must exist); `llg` never discovers one. The same file
configures `llg_ls`. Precedence is command line, then environment, then the
file, then built-in defaults. A list option on the command line (`-I`, `-D`,
source files, `--`, ...) replaces the file's list, and its `--append-<list>` twin
adds to it instead; see [configuration](docs/config.md) for every key, the list
table and the precedence. Config errors
name the file and key and exit 1.

Common options:

- `--config <file>`: read this `llg.toml` (must exist; there is no discovery).
- `--append-<list> <value>`: add to the config file's list instead of replacing
  it (`--append-source`, `--append-include-dir`, `--append-define`,
  `--append-param-override`, `--append-define-system-task`, `--append-libmap`,
  `--append-libfile`, `--append-library-order`, `--append-dpi-lib`,
  `--append-plusarg`).
- `--param-override <NAME=VALUE>` / `-G`: override a top-level parameter.
- `--no-lint-only`, `-Wno-error`, `--no-wave`, `--no-wave-tasks`,
  `--no-gen-only`, `--opt`: undo `lint.only`, `lint.warnings_as_errors`,
  `waveform.file`, `waveform.tasks`, `build.gen_only` and
  `simulator.optimize = false` from the config file.

- `--top <module>`: select the top-level module by name (no library prefix or
  `:config` suffix; a configuration is selected by its plain name).
- `--edition <v2001|sv2009>`: select the compilation language edition (default `sv2009`).
- `--compilation-units <separate|merged>`: select per-file or shared
  preprocessing and `$unit` scope (default `separate`).
- `--delay-select <min|typ|max>`: select which value of every `min:typ:max`
  expression is used (gate, net, continuous-assignment, procedural and
  specify-path delays, specparams and parameters; default `typ`). The choice
  is made at compile time.
- `--timescale <unit>/<precision>`: the time scale of the design elements
  that have no `` `timescale ``, `timeunit` or `timeprecision` (for example
  `10us/1ns`; integers 1, 10 or 100 and s, ms, us, ns, ps or fs). Without it
  they use 1ns/1ps and the `missing-timescale` lint warning names them; a
  design in which only some elements have a time scale is then an error.
- `--include-dir <path>` / `-I <path>`: add a search directory for both
  `` `include `` files and module definitions. Pass only the top-level source:
  a module, interface, program or package the given sources use but do not
  define is loaded from the `.v`/`.sv` file in these directories that declares
  it (files directly inside each directory, not subdirectories). Two files
  declaring the same needed name is an error.
- `--define <NAME[=VALUE]>` / `-D <NAME[=VALUE]>`: seed preprocessing macros.
- Lint always runs before code generation, with the rule settings of the
  `--config` file's `[lint]` table. Lint errors stop the run; warnings are
  printed and the run continues.
- `--lint-only`: lint and exit without generating, building or running.
- `--lint-json [<path>]`: write a JSON lint report and exit (implies `--lint-only`).
- `-Werror`: treat lint warnings as errors.
- Waveform dumping is off by default: the design's `$dumpfile`, `$dumpvars`,
  `$dumpon`, `$dumpoff`, `$dumpall`, `$dumpflush` and `$dumplimit` do nothing
  and the model is built without waveform support; the first such task a run
  executes prints one `SIM-024` note naming the switch.
- `--wave-tasks`: run the design's own `$dump*` tasks (`waveform.tasks`).
- `--wave <file>`: dump waveforms from time 0 into a `.vcd` or `.fst` file
  (the extension picks the format) without `$dumpfile`/`$dumpvars` in the
  design. It replaces the design's `$dumpfile` name and `$dumpvars` selection;
  `$dumpon`/`$dumpoff`/`$dumpall`/`$dumpflush`/`$dumplimit` still apply.
- `--wave-depth <N>`: dump only N hierarchy levels below each top (default 0,
  every level); requires `--wave` or a configured `[waveform]` file.
- `--wave-deltas`: record every value change of a dumped variable in
  execution order (several records per time step), for `--wave` and
  `$dumpvars` dumps; by default a dump records each variable's end-of-step
  value once, and not at all when it equals the last record. Dumps are larger
  and slower in this mode; `--no-wave-deltas` undoes `waveform.deltas`.
- `--gen-only`: generate C11 sources and `CMakeLists.txt` without building.
  The frontend has no export budget: elaboration may use all available memory
  (`LLG_MEMORY_LIMIT_MB` is the optional process-wide guard).
- `--out-dir <dir>`: output root (default `build`). The model is written to
  `<dir>/sim/<design>`; its executable is `<dir>/sim/<design>/build/bin/sim`.
- `--runtime-cache <dir>`: runtime archive cache (default
  `<out-dir>/llg-runtime-cache`).
- `--cc <program>`: C compiler for the model (default `$LLG_CC`, `$CC`, `build.cc`, then `cc`).
- `--model-opt-level <O0|O1|O2|O3|Os>`: model and runtime C optimization
  (default O3, retained with `--gen-only`). MSVC maps O0 to `/Od`, O1/Os to
  `/O1`, and O2/O3 to `/O2`.
- `--model-lto`, `--no-model-lto`: link-time optimization of the model
  (default on, retained with `--gen-only`). While it is on, every model build
  checks that the C toolchain supports it and fails with what is missing
  (for example `llvm-ar` beside Clang); a model large enough to be split
  into units then links with it ([toolchains](docs/cross_platform.md#generated-models)).
- `--model-pgo`, `--no-model-pgo`: build model and runtime with a profile of
  the model's own run (default off; `$LLG_MODEL_PGO`, `build.model_pgo`). The
  first run of a model adds an instrumented build, one training run and a
  second build; later runs of the same model reuse the result. GCC, or Clang
  with `llvm-profdata`; other toolchains fail with an error
  ([details](docs/config.md#build--model-build-llg-only)).
- `--cflags <flags>`: extra C compiler flags, appended after the selected
  optimization level so user optimization flags override it. The option
  replaces `LLG_CFLAGS`; an empty string suppresses the environment flags.
- `--build-jobs <N>`: parallel model/runtime compile jobs (positive integer;
  otherwise `CMAKE_BUILD_PARALLEL_LEVEL`, then available CPUs).
- `--cmake <program>`: CMake program (default `cmake`).
- `--generator <name>`: choose a CMake generator, such as `"Unix Makefiles"`
  (default `CMAKE_GENERATOR`, then `build.generator`, then `Ninja`; a missing
  `ninja` fails the build with an install hint).
- `--launcher <program>`: optionally set CMake's C compiler launcher, such as
  `ccache` or `sccache` (default `$LLG_C_LAUNCHER`, then `build.launcher`; none when all are unset).
- `--dpi-lib <path>` (repeatable): link a DPI-C library into the model; it is
  validated before CMake and kept in `--gen-only` output. A library naming
  `veriusertfs` or a PLI 1.0 `tf_*`/`acc_*` routine is refused. On Windows the
  model run puts each `--dpi-lib` directory first on `PATH`.
- `--dpi-import-lib <path>` (command line only, MSVC): configure the model, build
  only `sim.exe`'s import library for DPI-C/VPI DLLs, copy it to `<path>` and
  stop; refused with `--gen-only` and on other toolchains.
- `--vpi` (command line only): keep the VPI object catalog for an application
  loaded at run time with `LLG_VPI_PLUGIN`; any `--dpi-lib` or user system task
  call implies it.
- `--sdf [min:|typ:|max:][<scope>=]<file>` (repeatable, command line only):
  annotate SDF before simulation starts. Only a word of two or more letters
  before the first `:` is a selector, so drive-letter, extended and UNC Windows
  paths are files on every host. Files are read relative to the working
  directory when the model is generated; `$sdf_annotate` logs are written before
  the model runs.
- `--pulse-reject`/`--pulse-error <0-100>`, `--pulse-style <onevent|ondetect>`,
  `--[no-]show-cancelled`: path pulse limits and style; an error limit below the
  reject limit is a settings error.
- `--[no-]timing-checks`, `--[no-]notifiers`, `--[no-]timing-check-messages`:
  timing-check evaluation, notifier updates and messages (all on by default).
- `--code-coverage[=statement,toggle]`: collect statement and toggle coverage
  (both without a list) from time 0 without any `$coverage_*` call in the
  design; `--no-code-coverage` cancels `simulator.code_coverage`.
- `--stop-policy <resume|exit>`: `$stop` resumes in the same time step (default);
  `exit` returns without draining work or running final blocks.
- `--`: pass the remaining arguments to the generated simulator for
  `$test$plusargs`/`$value$plusargs` (for example, `llg tb.sv -- +mode=fast`).

Relative paths resolve from the current directory. The runtime cache holds
compiled runtime archives shared by compatible models, so only model-specific C
is compiled per design. `--gen-only` output is self-contained and does not use
the cache. Release contributes only NDEBUG; it does not add another
optimization level. Compiler flags and the selected level identify compatible
runtime archives.

Exit status is `0` on success, `1` on compile/lint/build errors, and `2` for
invalid command-line usage. A completed simulator's exit status is propagated.
A model ended by a signal, or by a status outside 0-255 (a Windows crash
status), makes `llg` exit `1` after one stderr line such as
`ERROR: [RUN-002] the model was terminated by signal 6 (SIGABRT)` or
`ERROR: [RUN-003] the model exited with status 0xC0000005`.

Every message `llg` and a model print has one layout,
`SEVERITY: file:line:col: [TOOL-NNN] (scope @ time) text`, with a stable id;
the [message catalog](docs/messages.md) lists every id, its meaning and how to
disable it.

The simulator itself exits `1` when a `$fatal` ran (IEEE 1800-2009 20.9: the
run ends "with an error code"; any finish number, in any process or final
block, even if a later `$finish` follows), when a run-time error ended the run
(a null handle access, a failed `$cast`, a `ref` actual that selects no element
for a waiting task, an illegal bin, a budget or scheduler limit) and when a
VPI application reported a failure. It exits `0` for `$finish`, `$stop`
(`--stop-policy exit` included), an `$error` or `$warning`, a failing assertion
whose action is the default `$error`, and the end of the event queue: those
report on stderr and the run goes on or ends normally. `--gen-only` and lint
exit codes are above.

### Simulation example

Create `hello.sv`:

```systemverilog
module hello;
  initial begin
    $display("Hello from Lapligence");
    $finish;
  end
endmodule
```

Build and run it:

```sh
target/release/llg --top hello hello.sv
```

The generated sources and executable are written under `build/sim/hello/`.

Other useful invocations:

```sh
# Lint only, treating warnings as errors.
target/release/llg --lint-only -Werror --top hello hello.sv

# Simulate and dump every signal into an FST waveform.
target/release/llg --wave hello.fst --top hello hello.sv

# Produce a machine-readable lint report without simulating.
target/release/llg --lint-json lint-results.json hello.sv

# Generate model sources without building or running them.
target/release/llg --gen-only --top hello hello.sv
```

To generate waveforms, pass `--wave trace.vcd` (or `.fst`), or use
`$dumpfile("trace.vcd")` with `$dumpvars` in the HDL source and pass
`--wave-tasks`; without either, nothing is dumped.

### Rerunning a built model

The simulator executable can be run again without `llg`. Run-time environment
variables choose where each run writes its files:

```sh
target/release/llg --top tb tb.sv      # build build/sim/tb and run once
LLG_SIM_OUT_DIR=runs/a LLG_SIM_LOG_FILE=sim.log build/sim/tb/build/bin/sim +seed=1
LLG_SIM_OUT_DIR=runs/b LLG_SIM_WAVE_FILE=wave.fst build/sim/tb/build/bin/sim +seed=2
```

### Environment variables

Command-line options take precedence over the matching variable.

Model build (`llg`):

| Variable | Effect |
| --- | --- |
| `LLG_RUNTIME_CACHE_DIR` | Runtime cache when `--runtime-cache` is not given. It also keeps CMake toolchain-detection results so fresh model directories skip compiler detection. |
| `LLG_CMAKE_TOOLCHAIN_SEED` | `0` (or `off`) makes every fresh model configure detect the toolchain itself instead of reusing a cached detection. |
| `LLG_BUILD_TIMINGS` | File to which every model build appends one line of per-phase timings (configure, build, ...) and cache outcomes; unset records nothing. |
| `LLG_CC`, then `CC` | C compiler when `--cc` is not given. |
| `LLG_CFLAGS` | Extra C flags when `--cflags` is not given. |
| `LLG_C_LAUNCHER` | C compiler launcher (for example `ccache`) when `--launcher` is not given (it beats `build.launcher`); `LLG_CC` must stay a single program. Empty means unset. |
| `LLG_CMAKE` | CMake program when `--cmake` is not given. |
| `CMAKE_GENERATOR` | CMake generator when `--generator` is not given (default `Ninja`). |

Simulation run time (read by the simulator executable; `llg` passes its
environment through):

| Variable | Effect |
| --- | --- |
| `LLG_SIM_OUT_DIR` | Directory for relative files the simulation writes: the waveform, `$fopen` in write/append mode, `$writememh`/`$writememb` and `LLG_SIM_LOG_FILE`. Created if missing. Files the simulation reads stay relative to the current directory. |
| `LLG_SIM_WAVE_FILE` | Waveform file (`.vcd` or `.fst`) of a model built with waveform support (`--wave` or `--wave-tasks`). Replaces the `$dumpfile` name and the default `dump.vcd`. |
| `LLG_SIM_LOG_FILE` | Copy of stdout and stderr (Linux and macOS). |
| `LLG_STOP_POLICY` | `$stop` handling, `resume` (default) or `exit`. `llg` sets it from `--stop-policy`. |
| `LLG_ZERO_LOOP_LIMIT` | Maximum region passes at one time step (default 10000000). |
| `LLG_PROCESS_STEP_LIMIT` | Maximum loop steps one process may run at one time step (default: no limit; `LLG_ZERO_LOOP_LIMIT` sets it too when this variable is unset). |
| `LLG_ALLOW_SYSTEM` | `1`, `true`, `yes` or `on` enables `$system`. |
| `LLG_VPI_PLUGIN` | VPI plugin libraries to load, separated by `:` (`;` on Windows). Plugins resolve `vpi_*` from the model at load time; on macOS link them with `-undefined dynamic_lookup`. |

Both `llg` and `llg_ls`:

| Variable | Effect |
| --- | --- |
| `LLG_MEMORY_LIMIT_MB` | Memory budget in MiB for the frontend process; unset disables it. |
| `LLG_MEMORY_WARNING_PERCENT` | Warn at this percentage of the budget (default 80). |
| `LLG_MEMORY_POLL_MS` | Memory sampling interval in milliseconds (default 1000). |
| `LLG_MEMORY_ADDRESS_SPACE_LIMIT` | `true` (or `yes`/`on`/`1`; default `false`) also applies the budget as a Linux/macOS address-space limit. |

The budget covers Rust and in-process Slang/C++ allocations of the frontend
(Linux RSS, macOS physical footprint, Windows working set; Windows also uses a
Job Object limit). Exhausting it prints a fixed message to stderr and ends the
process at once. Size it for startup and peak parsing, not idle use. It does not
measure the generated simulator or other children: Unix children inherit an
enabled address-space limit, which bounds virtual rather than physical memory
and can fail allocations before the watchdog, and Windows descendants left in
the job may inherit its limit. Guard child memory separately.

Each running compile reserves 1 GiB of address space for its stack, of which an
ordinary design touches under 1 MiB; the address-space limit is the budget plus
these reservations (one in `llg`, two in `llg_ls`). On Linux it also comes on
top of the address space the process holds untouched when it installs the
limit, such as the 1 GiB arena its allocator reserves at startup (Linux
release builds and `llg_ls`). Under a smaller limit set elsewhere (`ulimit -v`, strict overcommit)
`llg` reports `HOST-005`.

## Using `llg_ls`

`llg_ls` is a stdio LSP server. An editor or LSP client should launch it as a
child process; it is not an interactive terminal program.

Use the release binary as the editor's server command:

```text
/absolute/path/to/lapligence/target/release/llg_ls
```

Each workspace can contain an `llg.toml`:

```toml
schema_version = 1

[sources]
directories = ["rtl", "tb"]
include = ["**/*.v", "**/*.sv"]

[compile]
top = "tb"
include_dirs = ["include"]
defines = ["SIMULATION"]

[lint.rules.width-mismatch]
severity = "error"
```

- Missing configuration uses the workspace root and discovers `.v`/`.sv`
  files recursively.
- Configuration changes are reloaded without restarting the server.
- Logs go to stderr and never corrupt the stdio protocol.
- Set `LLG_LOG=debug` for diagnostic logging or `LLG_LOG_FILE=<path>` to write
  logs to a file.
- Unsaved editor buffers are staged under `--staging-dir <dir>`, or the OS temp
  directory (`TMPDIR`) by default. Each server uses its own subdirectory and
  removes it on exit. Keep the staging directory outside workspace roots.

Options: `--stdio` (default mode), `--staging-dir <dir>`, `--dump-tokens <path>`
(print token bindings for a file or directory and exit).

See [configuration](docs/config.md) for all source, compile, analysis, and
lint settings. The file is shared with `llg`; keys only the simulator driver
uses (`[build]`, `[simulator]`, `[output]`, `[libraries]`, ...) are accepted and
ignored by the server.

## Running tests

```sh
cargo install cargo-nextest --locked
scripts/run-tests.sh                         # complete suite
scripts/run-tests.sh --test sim_counter      # one integration suite
scripts/run-tests.sh --test-work-dir /build      # opt-in tmpfs for test scratch/cache
cargo nextest run --locked --all-features    # direct invocation
```

Nextest defaults to 8 concurrent tests; a large host can opt into
`cargo nextest run --locked --profile max-threads --all-features` for 32.
Before submitting, run the full [repository gate](tests/readme.md#repository-gate),
including checks with/without LSP, clippy, tests and doctests.

## Build cleanup

Native frontend and generated-model builds can consume significant disk space:

```sh
scripts/clean.sh --dry-run  # show removable build data
scripts/clean.sh            # remove old frontend and simulator outputs
scripts/clean.sh --all      # also remove the active frontend build
```

## Source organization

See [the source layout](docs/source_layout.md) for the Rust facade/domain map,
private C runtime fragments, and test ownership. Use
[Coding Practices](docs/coding_practices.md) when extending these boundaries.


## Dynamic ownership validation

See [dynamic ownership validation](tests/readme.md#dynamic-ownership-validation)
for component, generated-model and HDL checks. Component success does not establish
full simulator or platform acceptance.
