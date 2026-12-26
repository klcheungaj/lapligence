# llg.toml — Configuration for `llg` and `llg_ls`

One TOML file (schema `1`) drives both tools: the `llg` simulator driver and
the `llg_ls` language server. Its keys follow `llg`'s command-line options,
written as snake_case keys grouped in tables, with arrays for repeatable
options. A key only one tool uses is still accepted, validated and ignored by
the other (the tables below say which tool uses each key), so a single file
can serve a project's editor and its simulation runs. The schema is implemented
once, in the library (`llg::config`), and both binaries use it.

## Discovery and paths

- **`llg`**: reads a config file **only** when `--config <path>` names it
  (relative to the current directory); a missing explicit file is an error.
  `llg` never discovers `llg.toml`: a file in the current directory (or any
  parent) is ignored unless passed explicitly, so a run never depends on an
  invisible file. With no arguments, `llg` prints usage and exits 2.
- **`llg_ls`**: every workspace root is an independent analysis root with its
  own effective `llg.toml`, loaded from the root directory unless the client
  overrides the path via `initializationOptions`
  (`{ "llg": { "protocolVersion": 1, "configFiles": [{ "workspaceUri": …,
  "path": … }] } }`). `llg_ls --dump-tokens <PATH>` uses the same loader: the
  `llg.toml` of the directory (or of the nearest ancestor of the file) given.
  A missing file uses safe defaults (root as the sole source directory,
  recursive `.v`/`.sv`, built-in excludes), so a package declared in any
  discovered file resolves in every other one, open or not. The server watches the file and any
  parsed-config change hot-reloads the root, with no restart.
- Relative paths inside the file resolve from the directory containing it;
  absolute paths are accepted. Program names (`build.cc`, `build.cmake`,
  `build.launcher`, `build.generator`) and flag strings are not paths.
  Defaults that the file does not set keep their command-line meaning (for
  example the output directory `build` is relative to the current directory).

## Precedence in `llg`

Highest first: **command line, environment, `llg.toml`, built-in default.**
The merge code expresses the order in one place (`settings::layered`). Every
option that has an environment variable follows it:

| Option | Command line | Environment | Config key | Default |
|---|---|---|---|---|
| C compiler | `--cc` | `$LLG_CC`, then `$CC` | `build.cc` | `cl` (MSVC) on Windows, `cc` elsewhere |
| C flags | `--cflags` | `$LLG_CFLAGS` | `build.cflags` | none |
| Model link-time optimization | `--model-lto`, `--no-model-lto` | `$LLG_MODEL_LTO` | `build.model_lto` | on |
| Profile-guided model build | `--model-pgo`, `--no-model-pgo` | `$LLG_MODEL_PGO` | `build.model_pgo` | off |
| CMake program | `--cmake` | `$LLG_CMAKE` | `build.cmake` | `cmake` |
| CMake generator | `--generator` | `$CMAKE_GENERATOR` | `build.generator` | `Ninja` (must be installed) |
| C compiler launcher | `--launcher` | `$LLG_C_LAUNCHER` | `build.launcher` | none |
| Build jobs | `--build-jobs` | `$CMAKE_BUILD_PARALLEL_LEVEL` | `build.jobs` | available CPUs |
| Runtime cache | `--runtime-cache` | `$LLG_RUNTIME_CACHE_DIR` | `output.runtime_cache` | `<out-dir>/llg-runtime-cache` |

An empty `$LLG_CC`, `$CC`, `$LLG_CMAKE`, `$CMAKE_GENERATOR`, `$LLG_C_LAUNCHER`,
`$LLG_MODEL_LTO`, `$LLG_MODEL_PGO` or `$LLG_RUNTIME_CACHE_DIR` counts as unset,
and so does a `$CMAKE_BUILD_PARALLEL_LEVEL` that is not a positive integer.
`$LLG_MODEL_LTO` and `$LLG_MODEL_PGO` take `1`, `on`, `true` or `yes` and `0`,
`off`, `false` or `no` (any case); any other value is an error, never the
default. An empty
`$LLG_CFLAGS` is a value (no extra flags) and beats `build.cflags`; the same
holds for `--cflags ""`. All other options (`--model-opt-level`,
`--stop-policy`, ...) have no environment variable: command line, config,
default. `LLG_MEMORY_LIMIT_MB` is an environment-only process guard with no
option or key, so no precedence applies to it; so is `LLG_MODEL_UNIT_BYTES`,
the function text per model translation unit (default 512 KiB, `unlimited`
for one `model.c`; [model units](../src/sim/emit_c/readme.md)).

- A scalar from a higher layer replaces the lower one.
- **List options replace; `--append-<list>` options add.** A list option
  given on the command line replaces the whole config list (several
  occurrences accumulate among themselves, as before the config file existed).
  Its `--append-<list>` twin keeps the config list and adds its values after it.
  Given together for one list, the replacing values are the base (the config
  list is dropped) and the appended values follow them; the order of the two
  kinds on the command line does not matter. Without a config file the
  appended values are the whole list. No list has an environment variable, so
  only the config supplies the lower layer.

| List | Config key | Replace | Append |
|---|---|---|---|
| Source files | `sources.files` and `sources.directories` discovery | `<file.sv>...` | `--append-source <file>` |
| Include directories | `compile.include_dirs` | `-I`, `--include-dir` | `--append-include-dir <path>` |
| Defines | `compile.defines` | `-D`, `--define` | `--append-define <NAME[=VALUE]>` |
| Parameter overrides | `compile.param_overrides` | `-G`, `--param-override` | `--append-param-override <NAME=VALUE>` |
| System tasks | `compile.system_tasks` | `--define-system-task` | `--append-define-system-task <prototype>` |
| Library maps | `libraries.map_files` | `--libmap` | `--append-libmap <file>` |
| Library files | `libraries.files` | `-v`, `--libfile` | `--append-libfile <[library=]file>` |
| Library order | `libraries.order` | `-L`, `--library-order` | `--append-library-order <library>[,<library>...]` |
| DPI libraries | `build.dpi_libs` | `--dpi-lib` | `--append-dpi-lib <path>` |
| Plusargs | `simulator.plusargs` | `--` followed by the arguments | `--append-plusarg <arg>` |

- **Sources and plusargs.** Source files named on the command line replace
  `sources.files` and the discovery under `sources.directories` (and those
  directories stop being include directories); `--append-source` adds files
  after whatever sources apply. `--` replaces the configured plusargs even
  when nothing follows it (it then empties them); `--append-plusarg` adds one
  plusarg after the configured ones, or after the replacing ones when both are
  given. Everything after `--` is a plusarg, so put `--append-plusarg` before
  it.
- **Duplicates.** A define (`NAME` or `NAME=VALUE`) or parameter override
  given later replaces an earlier one with the same `NAME`, so an appended
  `--append-define LEVEL=2` overrides the file's `LEVEL=1`, and the last of
  repeated values wins. Every other list keeps the first occurrence of an
  identical entry (include directories and library names compare as text,
  source files by canonical path). Plusargs are never deduplicated.
- Sources: the config contributes `sources.files` plus every `.v`/`.sv`
  found under `sources.directories` (only when the file names directories
  explicitly; the language server's implicit `["."]` default does not make
  `llg` scan the directory) with `sources.include`/`exclude`. Source
  directories are include-search directories, as in the language server; `-I`
  replaces only `compile.include_dirs`, not the source directories.
- Booleans have explicit opposites so the command line can override either
  value: `--gen-only`/`--no-gen-only`, `--no-opt`/`--opt`,
  `--lint-only`/`--no-lint-only`, `-Werror`/`-Wno-error`,
  `--wave-tasks`/`--no-wave-tasks`, `--wave-deltas`/`--no-wave-deltas`.
  `--no-lint-only` also
  cancels `lint.json`. `--lint-json [<path>]` chooses its own destination
  (stdout without a path) instead of the file's `lint.json_file`.
- `--code-coverage[=<kinds>]` replaces `simulator.code_coverage` and
  `--no-code-coverage` cancels it.
- `--wave <file>` replaces `waveform.file` and `--no-wave` cancels it;
  `--wave-depth` replaces `waveform.depth` and needs a file from either layer.
  `--no-wave` cancels only the file: `waveform.tasks` and `waveform.deltas`
  stay in effect for the design's own `$dump*` tasks (`--no-wave-tasks`
  turns those off).
- Every `llg` run lints. The `[lint]` rule settings (`enabled`, `rules.<id>`)
  of the `--config` file apply to it; without `--config` every rule runs with
  its default severity.
- `--help` and `--version` act before any file is read. `--config` is
  command-line only.

## Errors

A config problem stops `llg` with exit code 1 and a message naming the file
and key, for example
`ERROR: [CONFIG-002] invalid config /proj/llg.toml: invalid llg.toml at line 3, key
`compile.topp`: unknown field `topp`, expected one of …`. Unknown keys, an
unknown `schema_version`, wrong types and out-of-range values reject the whole
file atomically in both tools; a misspelled key cannot silently change a run
or an analysis. Entry-level problems (a malformed `defines` entry, an invalid
`param_overrides` name) are dropped with a warning (`llg` prints
`WARNING: [CONFIG-003] <file>: …` to stderr; the server publishes them against the TOML
URI). A configured directory that is missing also warns, once, and so does a
source directory that is a file or a symbolic link; both tools then use the
other directories. The file read is bounded to 1 MiB.

In the language server a rejected file produces one diagnostic per error on
the TOML URI whose message is `invalid <path>: <error>` (key and line
included); the previous valid configuration stays in effect on reload, and safe
defaults apply until a valid file exists.

## Key reference

Tool column: **both** = used by `llg` and `llg_ls`; **llg** = used by the
driver, accepted and ignored by `llg_ls`; **ls** = used by the language
server, accepted and ignored by `llg`.

| Key | Type | Tool | Notes |
|---|---|---|---|
| `schema_version` | integer | both | required, must be `1` |
| `sources.directories` | strings | both | source directories; `llg` discovers only when set |
| `sources.include` / `sources.exclude` | globs | both | discovery filters |
| `sources.files` | strings | llg | explicit source files (`<file.sv>...`) |
| `compile.top` | module name | both | `--top`; no `library.` prefix or `:config` suffix |
| `compile.edition` | `"v2001"` \| `"sv2009"` | llg | `--edition`; the server compiles sv2009 |
| `compile.compilation_units` | `"separate"` \| `"merged"` | llg | `--compilation-units`; the server always separates |
| `compile.delay_select` | `"min"` \| `"typ"` \| `"max"` | llg | `--delay-select`; the server uses `typ` |
| `compile.timescale` | `"<unit>/<precision>"` | both | `--timescale`; default time scale of elements without one |
| `compile.include_dirs` | strings | both | `-I` |
| `compile.defines` | `NAME[=VALUE]` strings | both | `-D` |
| `compile.param_overrides` | table | both | `--param-override`/`-G`; string, integer, float or boolean values |
| `compile.system_tasks` | strings | llg | `--define-system-task` prototypes |
| `libraries.map_files` | strings | llg | `--libmap` |
| `libraries.files` | `[lib=]path` strings | llg | `--libfile`; only the path is resolved |
| `libraries.order` | strings | llg | `--library-order` |
| `libraries.default` | string | llg | `--default-library` |
| `lint.enabled`, `lint.rules.<id>` | | both | rule switches/severities (applied to every `llg` lint pass) |
| `lint.only` | bool | llg | `--lint-only` |
| `lint.warnings_as_errors` | bool | llg | `-Werror` |
| `lint.json` | bool | llg | `--lint-json` (stdout); implies `only` |
| `lint.json_file` | string | llg | `--lint-json <path>`; implies `json` |
| `analysis.max_file_bytes`, `analysis.max_total_input_bytes` | integers | ls | input budgets |
| `analysis.max_semantic_nodes` | integer | ls | size of a full analysis; default `1000000` |
| `simulator.stop_policy` | `"resume"` \| `"exit"` | llg | `--stop-policy` |
| `simulator.optimize` | bool | llg | `--no-opt` is `optimize = false` |
| `simulator.skip_idle` | bool | llg | `--[no-]skip-idle`; default: `optimize` |
| `simulator.pulse_reject`, `simulator.pulse_error` | integers 0 to 100 | llg | `--pulse-reject`, `--pulse-error` |
| `simulator.pulse_style` | `"onevent"` \| `"ondetect"` | llg | `--pulse-style` |
| `simulator.show_cancelled` | bool | llg | `--show-cancelled` / `--no-show-cancelled` |
| `simulator.timing_checks`, `simulator.notifiers`, `simulator.timing_check_messages` | bools | llg | `--[no-]timing-checks`, `--[no-]notifiers`, `--[no-]timing-check-messages` |
| `simulator.neg_timing_checks` | bool | llg | `--[no-]neg-timing-checks` |
| `simulator.index_checks` | bool | llg | `--[no-]index-checks` |
| `simulator.code_coverage` | strings `"statement"`, `"toggle"` | llg | `--code-coverage[=statement,toggle]`, `--no-code-coverage` |
| `simulator.plusargs` | strings | llg | arguments after `--` (they replace; `--append-plusarg` adds) |
| `waveform.file` | `.vcd`/`.fst` path | llg | `--wave` |
| `waveform.depth` | integer 0 to 4294967295 | llg | `--wave-depth`; requires `file` |
| `waveform.tasks` | bool | llg | `--wave-tasks` / `--no-wave-tasks` |
| `waveform.deltas` | bool | llg | `--wave-deltas` / `--no-wave-deltas` |
| `build.gen_only` | bool | llg | `--gen-only` |
| `build.generator`, `build.launcher`, `build.cc`, `build.cmake` | strings | llg | `--generator`, `--launcher`, `--cc`, `--cmake` |
| `build.cflags` | string | llg | `--cflags` (an empty value means no flags) |
| `build.model_opt_level` | `O0` `O1` `O2` `O3` `Os` | llg | `--model-opt-level` |
| `build.model_lto` | bool | llg | `--model-lto` / `--no-model-lto` |
| `build.model_pgo` | bool | llg | `--model-pgo` / `--no-model-pgo` |
| `build.jobs` | positive integer | llg | `--build-jobs` |
| `build.dpi_libs` | strings | llg | `--dpi-lib` |
| `output.out_dir` | string | llg | `--out-dir` |
| `output.runtime_cache` | string | llg | `--runtime-cache` |

Command-line-only: `--config`, `--help`, `--version`, `--vpi`,
`--vpi-port-delays`, `--dpi-import-lib`, and the negations
`--no-gen-only`, `--opt`, `--no-lint-only`, `-Wno-error`, `--no-wave`,
`--no-wave-tasks`, `--no-wave-deltas`, `--no-code-coverage`.

```toml
schema_version = 1

[sources]
directories = ["rtl", "tb"]      # llg runs every .v/.sv found here
exclude = ["**/generated/**"]

[compile]
top = "tb"
include_dirs = ["../common/includes"]
defines = ["WIDTH=8", "ENABLE_SIM"]

[compile.param_overrides]
W = 16

[lint]
warnings_as_errors = true

[simulator]
stop_policy = "exit"

[waveform]
file = "build/waves/tb.fst"

[build]
model_opt_level = "O2"
jobs = 8

[output]
out_dir = "build/sim_out"
```

## `schema_version`

Required integer; must be `1`.

## `[sources]` — source discovery

- `directories` (array of strings) — source directories; each is also an
  include-search directory. Default `["."]` for `llg_ls`; may point outside the
  workspace. `llg` discovers sources here only when the key is set.
- `files` (array of strings, `llg` only) — explicit source files, the
  equivalent of the command-line `<file.sv>...`. Ignored by `llg_ls`, which
  discovers sources from `directories`.
- `include` (array of globs) — include globs relative to each source directory,
  not to the config file: with `directories = ["src"]`, every file below `src`
  is `**/*.sv`, and `src/**/*.sv` would need a `src/src`. `llg_ls` warns on the
  config file, and `llg` reports, when the directories and patterns select no
  file. Only `.v`/`.sv` files become compilation units
  (`.vh`/`.svh` and other extensions enter analysis only through include
  resolution). Default `["**/*.v", "**/*.sv"]`.
- `exclude` (array of globs) — relative to each source directory too; excludes
  win over includes. Built-in defaults:
  `slpp_all/**`, `.git/**`, `target/**`.

## `[compile]` — compilation inputs

- `top` (string) — elaboration top module name (auto-detected when omitted).
  A `library.` prefix or `:config` suffix is rejected; a configuration is
  selected by its plain name when no module has that name.
- `edition` (`"v2001"` or `"sv2009"`, `llg` only) — language edition
  (`--edition`, default `sv2009`). `llg_ls` always compiles SystemVerilog-2009.
- `compilation_units` (`"separate"` or `"merged"`, `llg` only) — compilation-unit
  grouping (`--compilation-units`, default `separate`). `merged` preserves each
  source buffer's identity while sharing preprocessing and `$unit` scope;
  library sources group per library, in admission order, separately from work
  sources. `llg_ls` always uses `separate`.
- `delay_select` (`"min"`, `"typ"` or `"max"`, `llg` only) — which value of
  every `min:typ:max` expression the design uses (`--delay-select`, default
  `typ`; IEEE 1800-2009 11.12 and 28.16.1 leave the choice to the tool). It
  applies everywhere such an expression appears: gate, UDP, net,
  continuous-assignment and procedural delays, specify paths, specparams,
  parameters and other constant or run-time expressions. It is fixed when the
  design is compiled, so the model has no run-time cost. `llg_ls` uses `typ`.
- `timescale` (string `"<unit>/<precision>"`, e.g. `"10us/1ns"`) — the time
  scale of every module, interface, program and package that has no
  `` `timescale `` directive, `timeunit` or `timeprecision`, and the time unit
  of `$unit` (`--timescale`; IEEE 1800-2009 3.14.2.3 leaves the default to
  the tool). Each part is 1, 10 or 100 followed by `s`, `ms`, `us`, `ns`,
  `ps` or `fs`, blanks allowed as in a `` `timescale `` directive; a
  precision coarser than the unit is an error. Without it the default is
  1ns/1ps and the `missing-timescale` lint rule warns once, at the first
  element that uses it; with it (even `"1ns/1ps"`) the choice is explicit and
  the rule is quiet. A design in which only some elements have a time scale
  needs it: without it `llg` stops with an error (`ELAB-006`, IEEE 1800-2009
  3.14.2.3). `llg_ls` applies it too, and without it publishes the same
  error (code `ELAB-006`, source `llg`) on the first element that has no time
  scale, with the first element that has one as related information; the
  server has no `--timescale`, so this key is its only way to give the
  default. Navigation and lint stay available; `missing-timescale` still
  warns on that element.
- `include_dirs` (array of strings) — additional include-search directories
  (may be external); source directories are already include dirs. In `llg`
  they are also searched for module definitions: a module, interface, program
  or package that the sources use but do not define is loaded from the
  `.v`/`.sv` file directly inside one of these directories that declares it,
  and two files declaring the same needed name is an error.
- `defines` (array of `NAME` or `NAME=VALUE`) — preprocessor defines applied
  to every analyzed source (`-D`); they drive `` `ifdef ``/`` `elsif ``
  selection and macro expansion.
- `param_overrides` (table, `NAME = <string | integer | float | boolean>`) —
  top-level parameter overrides; they apply to the top-level instances only.
  `llg` accepts the same overrides with `--param-override NAME=VALUE` (`-G`).
  A TOML string is the `VALUE` text of `-G NAME=VALUE`; an integer is its
  decimal value, a float its exact real literal and a boolean `1'b1`/`1'b0`.
  The value is converted to the parameter's declared type as in an assignment:
  - integral parameters take sized/based literals, X/Z digits, negative values
    and assignment patterns; an unsized decimal of any size keeps its value (an
    untyped parameter gets the value's bits plus a sign bit);
  - a `string` parameter takes `VALUE` as its exact text, unless the whole
    `VALUE` is a double-quoted literal, whose escapes then apply
    (`-G MSG=hello` and `-G 'MSG="hello"'` are the same);
  - an enum parameter accepts a member name;
  - a type parameter takes a data type (`-G 'T=logic [7:0]'`), also when it has
    no default.

  Overriding a `localparam`, a name no top module declares, an unparsable value
  or one that does not convert to the type is an error naming the override.
- `system_tasks` (array of strings, `llg` only) — VPI system task/function
  prototypes (`--define-system-task`).

Include roots are canonicalized and bounded before Slang sees them; a
macro-expanded include that resolves outside the source file's parent or these
explicit roots is left to the cache-only frontend and therefore produces a
source diagnostic without reading the host path.

## `[libraries]` — library admission (`llg` only)

- `map_files` (array of strings) — library map files (`--libmap`).
- `files` (array of `[library=]path`) — explicit library sources
  (`--libfile`); only the path part is resolved against the config directory.
- `order` (array of library names) — default configuration search order
  (`--library-order`).
- `default` (string) — name of the default source library (`--default-library`,
  default `work`).

## `[lint]` — linter configuration

Every `llg` run lints the elaborated design before generating the model:
lint errors stop the run (exit 1), warnings are printed and the run continues.

- `enabled` (bool) — global switch; `false` disables every rule (a per-rule
  entry can re-enable individual rules).
- `rules.<id>` (table per rule) — `enabled` (bool) and `severity`
  (`"error"` | `"warning"` | `"info"`). Unknown rule ids are errors. `llg`
  applies `enabled` and `rules` to every lint pass.
- `only` (bool, `llg` only) — lint and exit without generating the model
  (`--lint-only`).
- `warnings_as_errors` (bool, `llg` only) — report lint warnings as errors,
  which stop the run (`-Werror`). It also reports the frontend's warnings for
  a virtual-method override that changes visibility
  (`SLANG-VirtualVisibilityMismatch`, decision S08-D1) and for an unpacked
  array of derived-class handles assigned to one of base-class handles
  (`SLANG-DerivedClassArrayAssignment`, decision UVB-D1), and `$warning`
  elaboration tasks (`SLANG-WarningTask`, 1800-2009 20.10), as errors; other
  frontend warnings stay warnings.
- `json` (bool, `llg` only) — report lint as JSON on stdout and exit
  (`--lint-json`); implies `only`.
- `json_file` (string, `llg` only) — write the JSON report to this file
  (`--lint-json <path>`); implies `json`.

Default rules (enabled; find `[lint.rules.<id>]` snippets below):

| Rule id | What it flags |
|---|---|
| `unused-signal` | signals that are never read |
| `width-mismatch` | assignments/port links whose known widths differ |
| `incomplete-case` | `case` without `default` in combinational/latch processes |
| `combinational-loop` | combinational feedback paths |
| `multi-driver` | signals driven from multiple processes |
| `casez-misuse` | `casez`/`casex` misuse of `?` as don't-care |
| `if-latch` | `if` without `else` implying a latch |
| `naming-style` | naming convention violations |
| `blocking-in-always_ff` | blocking assignment inside `always_ff` |
| `nba-in-always_comb` | non-blocking assignment inside `always_comb` |
| `unused-parameter` | parameters that are never used |
| `implicit-net` | nets auto-created from undeclared identifiers |
| `case-default-missing` | `case`/`casex`/`casez` without `default` elsewhere |
| `comparison-width-mismatch` | comparisons (`==`, `<`, …) with differing known widths |
| `unconnected-port` | instance ports left unconnected |
| `mixed-assignments` | blocking and non-blocking assignments in one process |
| `undriven-signal` | signals that are read but have no known source |
| `incomplete-sensitivity-list` | explicit level-sensitive blocks missing a body input |
| `out-of-range-select` | statically provable packed or unpacked select overflow |
| `xz-logical-equality` | `==`/`!=` used directly with an X/Z literal |
| `duplicate-case-item` | repeated literal labels in an exact `case` |
| `empty-implicit-sensitivity` | `always @*` blocks that write but have no resolved body reads |
| `assignment-in-condition` | assignment expressions used as truth predicates |
| `casex-statement` | `casex` statements, which can hide X/Z selector mistakes |
| `wide-index` | element, bit, part-select and queue/string method indices wider than 32 bits (never truncated; an out-of-range one is invalid), and constant indices no queue, dynamic array or string accepts |
| `missing-timescale` | modules, interfaces, programs and packages without `` `timescale ``, `timeunit` or `timeprecision` that take the default 1ns/1ps; one finding per design, quiet with `--timescale`/`compile.timescale` |

```toml
schema_version = 1

[sources]
directories = ["rtl", "tb"]
include = ["**/*.v", "**/*.sv"]
exclude = ["**/generated/**"]

[compile]
top = "top"
include_dirs = ["../common/includes"]
defines = ["WIDTH=8", "ENABLE_SIM"]

[compile.param_overrides]
W = 16

[analysis]
max_file_bytes = 1048576
max_total_input_bytes = 8388608
max_semantic_nodes = 1000000

[lint]
enabled = true

[lint.rules.unused-signal]
enabled = false

[lint.rules.width-mismatch]
severity = "error"
```

## `[simulator]` — simulation behavior (`llg` only)

- `stop_policy` (`"resume"` or `"exit"`) — `$stop` handling (`--stop-policy`,
  default `resume`).
- `optimize` (bool) — simulator IR optimization passes; `false` is `--no-opt`.
- `skip_idle` (bool, default: the value of `optimize`) — a clock domain member
  passes over a turn that provably changes nothing: nothing it reads or writes
  changed since a turn that queued no nonblocking update
  ([feature status](sim_features.md)). Results are the same either way;
  `false` (`--no-skip-idle`) runs every turn, for example to debug a
  statement in a member. `--skip-idle` overrides `--no-opt`.
- `pulse_reject`, `pulse_error` (integers 0 to 100, default 100) — the reject
  and error limits of module paths without a `PATHPULSE$` specparam, in percent
  of the path delay of each transition, truncated to whole time units
  (`--pulse-reject`, `--pulse-error`; IEEE 1800-2009 30.7.2). A pulse narrower
  than the reject limit is removed, one narrower than the error limit becomes
  x. The error limit must not be below the reject limit; `PATHPULSE$`
  specparams take precedence.
- `pulse_style` (`"onevent"` or `"ondetect"`) — the pulse style of every module
  path destination, replacing the `pulsestyle_onevent`/`pulsestyle_ondetect`
  declarations (`--pulse-style`; 30.7.4.1). Unset, the declarations decide and
  the default is on-event.
- `show_cancelled` (bool) — show cancelled pulses as x on every module path
  destination (`true`, `--show-cancelled`) or never (`false`,
  `--no-show-cancelled`), replacing the `showcancelled`/`noshowcancelled`
  declarations (30.7.4.2). Unset, the declarations decide. Some simulators
  turn cancelled-pulse x on together with an on-event or on-detect option;
  with llg pass both options for that behaviour.
- `timing_checks` (bool, default `true`) — simulate system timing checks
  (`$setup`, `$hold`, ..., IEEE 1800-2009 31); `false` (`--no-timing-checks`)
  removes them from the model: no reports and no notifier changes. Invalid
  checks are still diagnosed.
- `notifiers` (bool, default `true`) — a violation toggles the check's
  notifier (31.6); `false` (`--no-notifiers`) keeps the reports only.
- `timing_check_messages` (bool, default `true`) — report each violation on
  stderr; `false` (`--no-timing-check-messages`) keeps the notifier changes
  only.
- `neg_timing_checks` (bool, default `false`) — simulate negative
  `$setuphold`/`$recrem` limits with delayed signals (`true`,
  `--neg-timing-checks`; IEEE 1800-2009 31.9). Off, a negative limit counts
  as 0 with a warning and explicit delayed signals are copies of their
  signals (31.9.4). Negative `$nochange` offsets apply either way.
- `index_checks` (bool, default `true`) — stop the run with an error on the
  invalid accesses some simulators stop on although IEEE 1800 gives them a
  result: a checked `$cast` into an array element that does not exist, queue
  `insert` and `delete(index)` with an index outside the queue, an
  associative-array read or write through a key with X or Z bits, a `ref`
  actual that selects no element, and a `new[]` size that is negative or has
  X or Z bits (S07-D17). `false` (`--no-index-checks`) applies the
  text's result: no write, a warning, `$cast` returning 0, a read giving the
  default; an invalid `new[]` size empties the array with a warning. The model reads it from `LLG_INDEX_CHECKS` (`on` or `off`) at
  run time, so changing it needs no regeneration.
- `code_coverage` (array of `"statement"` and `"toggle"`, default `[]`) —
  collect statement and toggle coverage (IEEE 1800-2009 40.2.2) of the kinds
  listed from time 0 without any `$coverage_*` call in the design, as a
  `$coverage_control` START of each kind at time 0 would. The kinds are
  compiled into the model, so changing them needs a regeneration; results
  are read by the `$coverage_*` functions, the coverage database and VPI
  applications (`--vpi`). `--code-coverage` without a list gives both kinds,
  `--code-coverage=toggle` (a comma-separated list) the kinds named, and
  `--no-code-coverage` cancels the configured kinds. Without the option a
  kind is collected only when a `$coverage_*` call names it (from time 0) or,
  stopped until a START, in a model built for VPI.
- `plusargs` (array of strings) — arguments passed to the generated simulator
  (the arguments after `--`).

The frontend export of the elaborated design has no budget; a simulator
compile may use all available memory. `LLG_MEMORY_LIMIT_MB` remains the
optional process-wide guard.

## `[waveform]` — waveform dumping (`llg` only)

Dumping is off by default (decision S47-D16): without `tasks` or `file` the
design's `$dumpfile`, `$dumpvars`, `$dumpon`, `$dumpoff`, `$dumpall`,
`$dumpflush` and `$dumplimit` do nothing (their arguments are not evaluated),
the model is built without waveform support, and the first such task a run
executes prints one `SIM-024` note naming the switch.

- `tasks` (bool, default false) — run the design's own `$dump*` tasks
  (`--wave-tasks` / `--no-wave-tasks`); needs no `file`.
- `file` (string) — dump waveforms from time 0 into this `.vcd` or `.fst` file
  (`--wave`); the extension picks the format and a relative path resolves
  from the config directory. The design needs no `$dumpfile`/`$dumpvars`: the
  file replaces any `$dumpfile` name and the design's `$dumpvars` selections
  are ignored, while `$dumpon`, `$dumpoff`, `$dumpall`, `$dumpflush` and
  `$dumplimit` still apply, with or without `tasks`. `LLG_SIM_WAVE_FILE`
  replaces the name when a model built with waveform support is rerun.
- `depth` (integer, default 0) — hierarchy levels dumped below each top
  instance, as `$dumpvars(depth, top)`; 0 dumps every level (`--wave-depth`).
- `deltas` (bool, default false) — record every value change of a dumped
  variable, in execution order, instead of its end-of-step value
  (`--wave-deltas`, decision S47-D15). A time step can then hold several
  records of one variable, which shows delta-cycle activity, and lowering
  keeps every overridden nonblocking update of the model so none is hidden.
  It applies to `--wave` and to the design's `$dumpvars` dumps alike and
  needs no `file`; without `file` or `tasks` nothing is dumped and the mode
  has no effect. Dumps grow and simulation slows by the extra records; the
  mode is compiled into the model and links its own runtime archive, so a
  model without it pays nothing. By default a variable gets at most one
  record per step, none when its end-of-step value equals its last record
  (S47-D2, S47-D14). In both modes the `$dumpon`, `$dumpoff` and `$dumpall`
  checkpoints are written at the end of their time step, after its records
  (S47-D5).

## `[build]` — model build (`llg` only)

- `gen_only` (bool) — emit the model sources without building (`--gen-only`).
- `generator`, `launcher`, `cc`, `cmake` (strings) — CMake generator, C compiler
  launcher, C compiler and CMake program. Programs are looked up by name, not
  resolved against the config directory.
- `cflags` (string) — extra C compiler flags (`--cflags`); an empty string
  clears `$LLG_CFLAGS`.
- `model_opt_level` (`"O0"`, `"O1"`, `"O2"`, `"O3"`, `"Os"`) — model/runtime C
  optimization (`--model-opt-level`, default `O3`).
- `model_lto` (bool) — link-time optimization of the model (`--model-lto`,
  `--no-model-lto`, `$LLG_MODEL_LTO`, default on). While it is on, configuring any model checks
  that the C toolchain can do it and stops with the missing tool otherwise;
  only a model split into units links with it
  ([toolchains](cross_platform.md#generated-models)).
- `model_pgo` (bool) — profile-guided build of the model and its runtime
  (`--model-pgo`, `--no-model-pgo`, `$LLG_MODEL_PGO`, default off). The first
  run of a model builds model and runtime instrumented under
  `<out_dir>/sim/<design>/pgo/`, runs the simulation once with the same
  arguments, environment and working directory (standard input empty, its
  output in `pgo/training.log`, not shown), builds both again with that
  profile and runs the result. Later runs of the same model reuse the built
  executable. The profile belongs to one model: any change of the generated
  model, the runtime, the toolchain, the build options or a `--dpi-lib`
  library trains a new one and removes the old. Run-time arguments do not
  count, so later runs with other plusargs use the first run's profile; delete
  the `pgo/` directory to train again. Files the design writes are written by
  both the training run and the run itself. These builds do not use the
  compiler launcher (`build.launcher`): ccache rewrites paths differently in
  the instrumented and the profile-using compile. The option needs GCC, or Clang
  with `llvm-profdata` and its profile runtime; any other toolchain fails
  configure with an error ([toolchains](cross_platform.md#profile-guided-models)).
  It is ignored with `--gen-only`, whose project builds with
  `-DLLG_MODEL_PGO=GENERATE` or `USE` and `-DLLG_PGO_DIR=<absolute dir>`.
- `jobs` (positive integer) — parallel compile jobs (`--build-jobs`).
- `dpi_libs` (array of strings) — explicit DPI-C libraries (`--dpi-lib`).

## `[output]` — output locations (`llg` only)

- `out_dir` (string) — output root; the model goes to `<out_dir>/sim/<design>`
  (`--out-dir`, default `build`).
- `runtime_cache` (string) — runtime archive cache (`--runtime-cache`).

## `[analysis]` — size safeguards (`llg_ls` only)

- `max_file_bytes` (positive integer) — maximum UTF-8 buffer or on-disk byte
  length of one unique compilation unit or resolved include, including a
  bounded macro-expanded filename. Default
  `1048576` (1 MiB).
- `max_total_input_bytes` (positive integer) — maximum sum of the measured
  unique compilation units and resolved includes in one analysis, including
  bounded macro-expanded filenames.
  Canonicalized paths are counted once, including include cycles. Default
  `8388608` (8 MiB).
- `max_semantic_nodes` (integer, 1 to 4294967295; default in the
  [key reference](#key-reference)) — maximum semantic nodes one full analysis
  may hold: every elaborated declaration, statement and expression. A larger
  design gets the [reduced analysis](#lsp-analysis-snapshots). The limit exists
  because elaboration multiplies: one definition counts once per module
  instance, generate iteration and class specialization, so a short source can
  need millions of nodes, and the memory and time of an analysis grow with
  them. Choose a value by the memory and time one analysis may take, from the
  [measurements](#lsp-analysis-snapshots). Larger values raise the frontend's
  other record limits in proportion; the limits of exported bytes and
  diagnostics follow the value throughout.

Open UTF-8 buffer text is measured in preference to disk metadata. Discovery
is unchanged, so files over either limit remain watched; the root analysis is
rejected before Slang compilation and publishes an `input-size-limit`
diagnostic while retaining the last-good snapshot. Every discovered/root
compilation unit must also produce a bounded snapshot, in which a file that is
not UTF-8 keeps its exact bytes for the frontend (S05-D1); a missing or
unreadable root produces an `input-snapshot` diagnostic and is never passed to
Slang on its live path. Open-buffer admission applies the same positive
per-file bound before storing or scheduling the buffer, using the built-in
default until a root-specific config is available. A rejected buffer is not
used by a later compile.

Source-size rejections and native frontend capture-limit failures emit `ERROR`
logs, including when a compact navigation snapshot can be recovered. The log
and diagnostic advise excluding generated or unnecessary paths with
`[sources].exclude`. You can instead raise the relevant `[analysis]` budget if
memory permits: `max_file_bytes` or `max_total_input_bytes` for source-size
limits, `max_semantic_nodes` for frontend capture limits. The frontend log and
diagnostic name the exhausted limit and, for a full analysis that runs out of
semantic nodes, about how many the design needs. `LLG_MEMORY_LIMIT_MB` controls
a separate process-memory ceiling: raising it alone raises none of these
limits, and it still ends an analysis that a raised limit lets grow past it.

Literal includes are resolved beside the including file first, then in the
configured source directories followed by `compile.include_dirs`, in the same
order used for admission. A readable closed input is bounded-read once during
admission, and that exact text is supplied to Slang as an owned source buffer.
The frontend resolves includes only from admitted buffers. Missing or
macro-generated includes that were not admitted produce diagnostics without
reading an unmeasured file. Open buffers use their in-memory contents. The
semantic tokens of an open buffer come from that buffer, compiled with
`compile.defines` and the include directories and admitted include buffers of
the last committed analysis, so its macros match the project analysis; an
include the buffer has newly gained resolves after the next analysis commits.
The committed project files that declare the packages the buffer names
(transitively) join that compile as library units, so imported and
`pkg::name` items resolve as in the project analysis. A stream served before
a commit that changes these inputs (the first analysis, a package or header
edit, a `[compile] defines` reload) is followed by
`workspace/semanticTokens/refresh` when the client supports it, so the editor
re-requests it ([ST-50](semantic_tokens.md#serving-paths)).

Config reloads are bounded independently of the analysis budgets: at most
`MAX_CONFIG_BYTES` (1 MiB) plus one byte is read from `llg.toml`. Oversized and
invalid-UTF-8 config files are reported as bounded `io::Error` load failures
and do not replace the last valid configuration.

## LSP analysis snapshots

Large elaborated designs use a compact source-navigation snapshot when full
capture exceeds `analysis.max_semantic_nodes` or another frontend limit. Tokens are
stored per source file, module bodies and generate blocks are visited once,
and references target source definitions. Hover, definition, references,
symbols, semantic tokens, token dumps, and the module explorer remain
available. The server reports this reduced mode explicitly; custom lint and
instance-specific parameter values, widths, and elaborated hierarchy are not
available in that snapshot. A previous full snapshot remains preferred after
a failing edit. Simulator compilation retains its independent capture limits.

A full analysis peaks at about 0.6 KiB of server memory per semantic node, on
top of the memory for the sources and their tokens. Measured on x86-64 Linux:

| Design | Semantic nodes | Tokens | Peak RSS |
| --- | --- | --- | --- |
| UVM 1.2 package | 188,242 | 518,784 | 380 MiB |
| UVM 1.2 with one example testbench | 223,666 | 331,194 | 351 MiB |
| 17,800 generated register processes | 996,900 | 424 | 577 MiB |
| 60,000 generated register processes | 3,360,100 | 424 | 1,777 MiB |

The default budget therefore keeps that part of an analysis near 600 MiB. A
design above the budget fails after one budget of nodes is captured, before the
reduced analysis starts.

An analysis also takes longer the more nodes and tokens it has: about 2 s for
the UVM 1.2 package and 5 s for the 996,900 nodes of the third row (optimized
build, x86-64 Linux, single runs on one host). The server keeps answering
meanwhile. The analysis runs in the background, one per root. Navigation is
answered from the last valid analysis, at the positions of the edited text
([below](#positions-in-edited-files)). The tokens and definitions of an edited
file come from an isolated parse of its current text, or from the last valid
analysis when that parse is refused or fails.

### When an analysis starts

An analysis reads the editor's text of every open file, saved or not, and the
other files from the disk. These events start one:

- The client reports a save, an open or a close, or a watched-file event reports
  a write, a new file or a removed one, and the newest analysis (the running one,
  else the last that finished) read something else than the root has now. The
  several notifications of one save therefore start one analysis, and opening or
  closing an unchanged file starts none.
- A changed `llg.toml`, and every change of the workspace folders.

An edit starts none: its diagnostics, lint findings, symbols and hover values
appear after the save, and a rename is refused until then. Until then the last
analysis answers where the edit left its text. The one exception is
a change that brings an open file to a text which another program wrote and a
watched-file event reported before; it stands for that event.

The analysis starts 300 ms after the first of these events and takes in every
event until then. An event that comes while one runs cancels it and one more
follows; the results of a cancelled analysis are dropped and those of the one
before it stay. After three cancelled analyses in a row the next one is left to
finish, so that saving more often than an analysis takes still shows results.

A file that the client opens through a symbolic link, or by the path that a link
which the analysis reads resolves to, is the open document: results and
diagnostics name it as the client does, at the places of its current text. A
compilation unit opened through a link is compiled as the document only, not also
as the file that discovery found. Which root owns a document, and so reads its
unsaved text, still follows its path as written.

The server asks for `textDocument/didSave` notifications (without the text). An
edit made in a client that sends none is analysed when a watched-file event
reports its write to the disk. Without such events either, only opening and
closing files and changes of the workspace folders start an analysis. The log
tells when a client does not announce `textDocument.synchronization.didSave`.

### Positions in edited files

While a file has unsaved edits, the last analysis describes an older text of it.
The server compares the two texts and asks the analysis about what the user sees:

- Hover, references and the definitions in other files are the facts of the last
  analysis, for the identifier at the position that is asked about, at the places
  of the current texts of all open files. The same holds for the ranges of the
  outline, workspace symbols, the module explorer and the token dump.
- A place that an edit touched has no answer rather than a likely one: no hover,
  and lists leave it out (`event=positions.dropped` in the debug log has the
  number). Edits touch a name they change, the lines they replace other than the
  unchanged beginning and end, text that moved past other text, and lines that
  occur several times among the edited ones.
- The semantic tokens and definitions of the edited file itself are those of its
  current text. Completion offers the names of the last analysis and up to 4096 that
  the current text declares, read from its last isolated parse. The outline also
  lists up to 4096 modules, packages and classes that only the current text
  declares, from the same parse.
- A rename is refused until the save and its analysis.
- 300 ms after the last edit of a file that the last analysis read, the server
  sends `llg/moduleExplorerChanged`, so that a client reads the module explorer
  again at the new places.
- The server sends no diagnostics on an edit: the editor moves those it shows with
  the text. Diagnostics that it sends while a file has unsaved edits (an analysis
  that ended after an edit, a file that opens) are at the places of the current
  text; one on text that an edit touched stays at its place in the analysed text.

The comparison is made by the first request after an edit and kept until the next
one. It looks at 262,144 lines of both texts and above that only at their common
beginning and end. The server keeps at most 16 MiB of analysed texts for edited
files; a file that is edited beyond them, one that opens with a text that differs
from the analysed one, and one whose text exceeds `analysis.max_file_bytes` have no
answers from the last analysis until the next one.

## LSP duplicate definitions

When several project files define a module, interface or program with the
same name (variants of one design), the frontend elaborates one of them and
publishes a `DuplicateDefinition` warning on the name of the other one, with
the earlier definition as related information. Every body still navigates
within itself: a name it declares resolves, for definition, hover,
references, rename, document symbols and semantic tokens, to the declaration
in the file that holds the use, in the project stream and in an open buffer
alike. A name used before its declaration (an error) resolves in neither
body. Names of other definitions (an instantiated module type, its port and
parameter labels, `pkg::item`) refer to the definition the frontend selects.
Lint and, without `[compile] top`, the frontend's semantic checks cover the
elaborated body only
([known issues](known_issues.md#same-named-definitions-check-one-body-llg_ls)).
Duplicate packages are separate bodies already; each one navigates within
itself and `pkg::item` refers to the first one.

## LSP protected source

`llg_ls` indexes files with protected (encrypted) envelopes (IEEE 1800-2009
clause 34, and the Verilog-XL `` `protected`` form) without decrypting them;
the protected text is a black box. Each decryption envelope gets one hint
(`llg.protected-envelope`) at its opening directive instead of the frontend's
"cannot be decrypted" warnings, and the encoded blocks carry no semantic
tokens. A definition whose plaintext header (name, parameters, ports) precedes
the envelope stays a normal symbol for hover, navigation, symbols and port
checks; unused/undriven findings inside it are not reported. Errors that only
the hidden text can explain become hints: the missing end keyword of a
declaration that the envelope finishes, a hierarchical name that continues
into an instance of a protected definition, and, when an envelope lies
outside every declaration, an unknown module it may define. Other errors are
unchanged. `llg` rejects protected source
([feature status](sim_features.md#11-compiler-directives-affecting-simulation)).

## LSP diagnostic logging

Language-server logging uses stderr or `LLG_LOG_FILE`; stdout is reserved
for framed JSON-RPC messages. Slang diagnostics are captured through the
frontend bridge and published by Rust.

At `LLG_LOG=trace`, the transport wrapper also records every decoded request
or notification (`event=transport.receive`) and its completed dispatch
(`event=transport.dispatch.end`). This distinguishes time spent in JSON-RPC
transport/handler dispatch from time spent in the asynchronous root job. The
method, id, parameter-presence flag, and outcome are bounded and escaped.
