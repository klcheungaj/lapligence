# CI and release

[ci.yml](../.github/workflows/ci.yml) and the reusable
[native-platform.yml](../.github/workflows/native-platform.yml) (Windows/macOS)
and [linux-platform.yml](../.github/workflows/linux-platform.yml) (Linux) own
job selection; [release.yml](../.github/workflows/release.yml) drafts releases
from their packages. Their header and step comments explain each job. This page
lists the rules a change must keep. Platform pitfalls are in
[cross-platform handling](../docs/cross_platform.md).

## Triggers and pipelines

- Ubuntu gates and five-platform builds run on master pushes and manual
  dispatch only. A pushed version tag (`v<major>.<minor>.<patch>...`) runs
  `release.yml`, which builds and tests nothing
  ([release packages](#release-packages)).
- Each platform (`windows-x86_64`, `windows-arm64`, `macos-arm64`,
  `linux-x86_64`, `linux-arm64`) is an independent caller job. Its `build` job
  builds once: `cargo nextest archive --cargo-profile release` compiles the
  test binaries and the executables, then the job audits and packages those
  executables ([release packages](#release-packages)); its `test` job needs
  only that `build`, downloads the archive and runs the full suite
  (`--no-fail-fast`). A run passes only when all five callers, lint,
  sanitizers, audit and (on master) the package cleanup pass.
- The release profile uses thin LTO for Rust and LTO for the native frontend
  ([LTO](../docs/cross_platform.md#link-time-optimization)); build jobs set
  `LLG_SLANG_LTO=1` so a toolchain without it fails instead of shipping
  without it. Every release link that uses the library (each test group and
  both executables) repeats the frontend's link-time code generation, which
  lengthens `build` jobs; lint and sanitizer jobs use the dev/test profiles
  without LTO. The static-musl Alpine build compiles that frontend without
  `_FORTIFY_SOURCE`, which its fortify-headers would otherwise break at the
  LTO link ([LTO](../docs/cross_platform.md#link-time-optimization)); no
  local job reproduces the Alpine toolchain, so only the Linux `build` jobs
  confirm that link.
- Every `cargo nextest`/`cargo test` step passes `--no-fail-fast`, and a later
  test step of the same job runs under `if: ${{ !cancelled() }}`, so one failure
  hides no other (run 111325565657 cancelled 4117 of 5951 lint-job tests); a
  failed step still fails the job.
- Reusable workflows do not inherit the caller's top-level `env`; each sets
  `NEXTEST_PROFILE`. Artifact names are unique per platform
  (`nextest-archive-<target>`, `lapligence-<os>-<arch>`); test archives are kept
  one day, packages 7 days ([release packages](#release-packages)).
- CI selects the `ci` nextest profile (one test per logical CPU). Tests that
  build C with CMake also use every CPU each, so on a 4-CPU runner one compiler
  process can get a small CPU share: a per-command timeout needs headroom over
  the locally measured cost (run 110830171169: a 6.6 s Clang `-O2` compile of
  `llg_rt.c` exceeded 60 s beside three CMake probe builds; the test now compiles
  at `-O0`).
- C compile time grows superlinearly with function size. The emitter outlines
  statement runs of long bodies into helper functions, but not statements that
  use the body's own locals or formals (and other cases in
  [known issues](../docs/known_issues.md#long-bodies-that-cannot-be-outlined-compile-superlinearly)):
  keep such a straight-line fixture body under about 10,000 generated lines,
  split by case (run 111325565657: `rtl_006/arith_constants`, before
  outlining, timed out at 180 s on Windows x86_64). MSVC is the most
  sensitive: on master `56becdf2` the optimized `arith_constants_w{1,32,64}`
  models, one 4,600-line helper each because the run weight undercounted
  folded `$display` arguments, timed out there again while a 2,900-line one
  passed. `sim_outline_bodies` now bounds those helpers to 2,000 lines.
- Linux builds only in the static-musl Alpine container; its `test` jobs run the
  archive on Ubuntu 24.04 and Rocky Linux 9, which build generated models with
  their default `cc` (GCC). On x86_64 a third row, `ubuntu-24.04-clang`, runs
  the same archive with `LLG_CC=CC=clang`, so models and the C runtime are also
  compiled by Clang on Linux. Windows/macOS `test` jobs run on the
  build job's runner kind with the checkout at the same path, so compile-time
  paths (`CARGO_MANIFEST_DIR`, `CARGO_BIN_EXE_*`) resolve; they need no Rust
  toolchain but apply the libfst patch to the fresh checkout.
- A caller may split its test job with `test_shards`; no platform does now.
- One job has GCC 14: the Linux x86_64 `ubuntu-24.04` `test` row installs `gcc-14`
  and passes it as `LLG_TEST_HEAVY_INLINING_GCC`, which only the heavier-inlining
  pass of `runtime_strict_sources` reads; models and every other check keep the
  image's `cc` (GCC 13). A package that cannot be installed fails the row, and a
  named compiler that cannot run the pass fails the test instead of skipping it.
  The other lanes have GCC 11 (Rocky Linux 9, the Ubuntu 22.04 lint and GCC
  sanitizer jobs) or GCC 13 and skip the pass; the Alpine container's newer GCC
  only builds.
- Windows-only diagnostics (`scripts/ci_windows_runner.py measure`,
  `scripts/ci_resource_sampler.py`, `report` steps, the uploaded resource samples
  and per-build timings, each line naming its nextest test) are read-only and
  never fail a job.
- The Windows `test` job sets `LLG_CMAKE_TREE_TEMPLATES=1` (configure is its
  largest model-build phase); the build job's `measure` still compares builds
  with and without templates, and other platforms keep the default.
- Models link split units with LTO by default and every model configure checks
  the toolchain for it, so each lane's model compiler needs its LTO tools: the
  Linux Clang rows (`ubuntu-24.04-clang`, the Clang sanitizer job) install
  `llvm` for `llvm-ar`. The Windows and macOS `test` jobs are the only MSVC
  (`/GL`, `/LTCG`) and AppleClang runs of a split model
  ([generated models](../docs/cross_platform.md#generated-models)).

## Windows on ARM

`llg_ls` only; `llg` unsupported.

- The `windows-arm64` caller passes `lsp_only: true`: `build` runs only
  `cargo build --bin llg_ls`, skips the C11 runtime gate, model builds and cost
  probe, audits and smoke-tests `llg_ls.exe`, and packages `llg_ls.exe`,
  `readme.md` and `LICENSE`.
- Its archive covers `--lib --bin llg_ls --test general` (Cargo still compiles
  `llg` for `CARGO_BIN_EXE_llg`; it is never run, audited or packaged). One
  `test` job runs nextest profile `ci-lsp`, whose `default-filter` in
  `.config/nextest.toml` is the language-server test set.
- A new LSP/frontend-only `general` suite joins that filter; `test_layout` rejects
  stale names and simulator-using suites. Never add simulator-only tests to it.
  Local run: [prerequisites](readme.md#prerequisites).

## Value backends and other jobs

- Every test lane runs models with compact values and GMP kernels (the only user
  configuration), compiling the bundled `vendor/gmp` subset; no GMP is installed.
  Legacy and portable backends are development references for the parity lanes
  (`LLG_DEV_VALUE_BACKEND`/`LLG_DEV_COMPACT_KERNELS`). The whole-corpus
  backend x optimizer-mode qualification is a local run, not a CI job
  ([value/optimizer matrix](readme.md#valueoptimizer-matrix)).
- The lint job runs `scripts/gmp_tables.py --check` and the `scripts/test_*.py`
  unit tests it lists on Ubuntu 22.04's Python 3.10; scripts stay importable
  there and on Rocky Linux 9's 3.9
  ([Python](../docs/cross_platform.md#ci-shell-and-python)).
- A Windows-only failure class (MSVC `/W4 /WX`, CRLF) gets a Linux guard in the
  default suite where one is practical
  ([guards](readme.md#msvc-and-windows-guards-on-linux)).
- Lint/sanitizer jobs disable Rust debug info and incremental compilation and
  strip native frontend debug sections, keeping debug assertions and overflow
  checks. Keep nextest's bounded heavyweight group, compatible shared runtime
  caches and failure-time disk/memory telemetry. Generated-C sanitizer flags stay
  separate.
- The generated-runtime-sanitizers job (180 min) runs the suites listed in
  `ci.yml` with ASan/UBSan, once with GCC on `ubuntu-22.04` and once with Clang
  on `ubuntu-24.04`, which needs the `libclang-rt` package of that image's
  Clang; it is not LSP admission coverage. The
  dependency audit (15 min) runs `cargo audit` on the same triggers and Mondays
  04:17 UTC; reports stay in workflow logs.
- `dependency-audit.yml` (Mondays 05:23 UTC and manual) is the upgrade reminder:
  `scripts/ci_dependency_report.py` reports RustSec vulnerabilities and
  warnings, outdated direct crates, the toolchain pin, submodules behind their
  newest upstream tag and outdated action majors without building the crate.
  Vulnerabilities and failed checks fail it; upgrades only remind. Only its
  `issue` job gets `issues:write`, and only on master it opens, updates or
  closes the one `dependency-audit` issue.

## Caching (binding user rule)

- Cache only compiled third-party Cargo dependencies, the third-party GMP prefix
  of the GMP lanes and the C of generated test models; never anything built from
  this repository.
- No sccache/ccache wraps llg or the native Slang/fmt/wrapper build: leave
  `LLG_CCACHE` and `CMAKE_C_COMPILER_LAUNCHER` unset. No llg, `target/slang`, test
  executable, nextest archive or runtime cache is saved.
- Every Rust job ends with `scripts/ci_prune_cargo_cache.py` before the save. The
  musl `build` job uses `actions/cache/{restore,save}` instead of
  `Swatinem/rust-cache`.
- Generated-model ccache: `.github/actions/ccache-setup` and `ccache-finish`
  (pinned, checksum-verified, self-checked; a failed self-check leaves the
  launcher unset). Only master saves entries.
- The repository's 10 GB cache budget holds about nine Cargo entries (~0.3 GB)
  plus the ccache entries; GitHub evicts superseded entries first.

## Release packages

- Ship exactly what the `test` jobs ran: the packaged executables are the ones
  the test archive's build produced, never a separate `cargo build` (feature
  unification with dev-dependencies or other flags could relink them). The
  `build` job extracts the archive (`cargo nextest list --list-type
  binaries-only`) and `scripts/ci_same_binaries.py` fails it unless the audited
  files in `target/<triple>/release/` and the packaged copies have the archive
  copies' SHA-256.
- Audit architecture, static Linux/static Windows CRT linkage, system-only
  Windows/macOS imports and startup before packaging. Alpine also lists
  `cli_info` from a small release test binary to catch allocator/libc startup
  failures.
- Every CI run uploads the five packages with their checksums as artifacts
  `lapligence-<os>-<arch>` (kept 7 days). Each master run deletes the package
  artifacts that earlier runs have already uploaded, whether or not it passes,
  because the account-wide 500 MB artifact allowance is shared. The job runs
  beside the others, so an overlapping earlier run's later uploads survive
  until the next master run; an artifact another run deleted first counts as
  deleted, and any other API error fails the run. Test archives and
  diagnostics keep their own retention.
- `release.yml` runs on a pushed version tag and never rebuilds or retests. It
  passes only when the tag points at a master commit and names the
  `Cargo.toml` version, that commit's latest CI run (push or dispatch, by
  creation time; scheduled runs only audit and are not candidates) completed
  successfully, all five package artifacts of that run are available,
  `verify` accepts their checksums and exact file lists, and every upload's
  response shows the file with its size (and digest when GitHub reports one).
  It creates a draft release without notes, targeting the tagged commit, or
  fills that tag's earlier draft, replacing its package assets; it refuses a
  published release and a draft made for another commit. Notes and
  publishing are manual.
- Push the tag after the commit's CI passed; if CI was still running, rerun
  the release when it passes. Expired or deleted packages: run CI on the tag
  by dispatch, then rerun the release. Push one release tag at a time: GitHub
  creates no tag event when more than three tags are pushed at once.
- `scripts/ci_release_packages.py` owns the platform list, package and
  artifact names, version and expected contents, and every release decision
  (CI run, release to fill, assets to replace, artifacts to delete, upload
  check) as subcommands reading the API's JSON on stdin, unit-tested in
  `test_ci_release_packages.py`; the workflows only call the API. It reads
  only `[package] version` with a line parser and fails on any other form, so
  it needs neither `tomllib` nor `tomli` on Python 3.9/3.10. Naming:
  `lapligence-<version>-<os>-<arch>.<ext>` with the `Cargo.toml` version; os
  `linux`/`windows`/`macos`, arch `x86_64`/`arm64`; `tar.gz` on Unix, `zip` on
  Windows. Contents: both executables (Windows arm64: `llg_ls.exe` only),
  `readme.md` and `LICENSE`; each archive has a `.sha256` file.
- Configuration is not validated platform support; keep platform evidence in
  ignored `persistence/platforms.md`.
