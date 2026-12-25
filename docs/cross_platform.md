# Cross-platform handling

Platform behaviour observed in CI and native builds that lapligence code, tests
and workflows must stay portable across. Each entry names the pitfall and the
code that handles it; the code comments hold the details.

Release targets: static-musl Linux x86_64/arm64, MSVC Windows x86_64/arm64 and
macOS arm64. Windows on ARM ships `llg_ls` only (see [arm64](#arm64)). A
configured matrix leg is not validated support.

## Platform layers

Platform conditionals (`cfg(windows|unix)`, `target_os`, `_WIN32`, `_MSC_VER`,
`__GLIBC__` and similar) live only in these layers; other code calls their
neutral interface:

| Code | Layer |
| --- | --- |
| Rust library | `src/ffi/platform.rs` (path spellings, file-name rules), `src/ffi/secure_fs.rs` (handle-based admission), `src/ffi/process_memory.rs` (process limits) |
| Build scripts | `build_support/host_platform.rs` (build scripts cannot use the crate) |
| Generated-model C runtime | `src/sim/rt/llg_compiler.h`, `llg_platform.h`, `llg_platform_native.h` |
| C++ wrapper | `src/wrapper/slang_platform.hpp/.cpp` |

- Tests branch on the platform only where they assert platform-specific
  behaviour (symlinks, permissions).
- Add a layer function instead of a new conditional elsewhere.

## Link-time optimization

The Cargo `release` profile, which builds the shipped executables and the CI
test archive, uses thin LTO for Rust (`Cargo.toml`) and compiles Slang, fmt and
the C++ wrapper for LTO (`build_support/native_lto.rs`,
`src/wrapper/slang/CMakeLists.txt`); `dev`, `test` and `quick` use none.
CMake's IPO support chooses the compile flags. rustc's linker performs the
final link, so build.rs adds what that link needs:

| C++ compiler | Compile and archive | Final link |
| --- | --- | --- |
| GCC (Linux musl CI container, glibc hosts) | `-flto=auto -fno-fat-lto-objects`, `gcc-ar` | `cc` passes GCC's LTO plugin to GNU ld or mold; build.rs adds `-flto=auto`, and `-fuse-ld=bfd` on Linux GNU targets |
| AppleClang (macOS) | `-flto=thin` | ld64 reads the bitcode through libLTO; nothing added |
| Clang (Linux, not shipped) | `-flto=thin`, `llvm-ar` | a linker that reads LLVM bitcode; nothing added |
| MSVC (Windows x64 and arm64) | `/GL`, `lib /LTCG` | build.rs adds `/LTCG` |

- GCC has no ThinLTO. `-flto=auto` is its partitioned (WHOPR) mode, whose
  link-time code generation runs in parallel: the nearest equivalent. MSVC has
  no thin mode; `/LTCG:INCREMENTAL` only speeds relinks after small edits and
  is not used.
- The archives hold IR only (GCC slim objects, LLVM bitcode, `/GL` objects), so
  a final link that does not run LTO fails with undefined Slang symbols instead
  of silently shipping unoptimized code.
- The `#[link]` attributes in `src/ffi/slang.rs` use `-bundle`: rustc's rlib
  archive index cannot list GIMPLE or `/GL` members, so the final link reads
  the archives CMake wrote with the compiler's archiver.
- The static musl link adds libstdc++, libsupc++, libgcc_eh and libgcc with
  `-bundle` too (`native_lto::static_cxx_runtime_link_libs`). rustc puts a
  crate's unbundled libraries right after its rlib, the `#[link]` ones first,
  so the C++ runtime follows `-lsvlang -lfmt`. Bundled, the runtime sat inside
  the rlib before them and GNU ld, which does not rescan passed archives, left
  libstdc++ symbols undefined (`basic_string::_M_mutate`, `system_error`).
- On x86_64 Linux GNU, rustc links through its bundled lld by default, which
  ignores GCC's plugin; build.rs therefore selects GNU ld for GCC LTO archives.
  A later `-fuse-ld` (the `LLG_MOLD=1` wrapper's) still wins; mold runs the
  plugin too. That bundled lld does read Clang bitcode (LLVM 23 reads older
  bitcode). CMake's IPO check needs `llvm-ar` beside a Linux Clang.
- `LLG_SLANG_LTO`: unset or `auto` uses LTO in release builds and falls back to
  ordinary objects with a build warning when CMake's IPO check fails; `1`
  requires it in every profile (CI release builds set it); `0` disables it.
  LTO archives live in their own `target/slang/<triple>/<profile>/<key>-lto`
  tree, so changing the setting never mixes LTO and ordinary archives.
- On musl the GCC LTO frontend is compiled with
  `-U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=0`
  (`native_lto::gnu_lto_compile_options`, applied by the CMake project only
  when GCC IPO is on). Alpine's GCC fortifies every optimized compile, and its
  fortify-headers wrap libc functions in same-named `always_inline` functions
  that GCC cannot inline in LTRANS units once the static libc definition
  prevails (CI run 112001470354: "inlining failed in call to 'always_inline'
  'vsnprintf': function body can be overwritten at link time", from
  `std::to_string`). Trade-off: the musl frontend calls libc without fortify
  bounds checks; the Rust code, the `cc`-built C (mimalloc shim, compiled
  without LTO and still fortified) and the glibc, macOS and Windows frontends
  are unchanged. glibc's fortify wrappers link under GCC LTO.
- No cross-language LTO (`-Clinker-plugin-lto`): it needs a Clang whose LLVM
  matches rustc's (LLVM 23 for Rust 1.100; hosts carry other Clang versions,
  Apple Clang and MSVC differ) and GCC cannot take part. Rust and C++ are each
  optimized as a whole; calls across the C ABI stay ordinary calls.
- Every release link of a binary that uses the library (each test group and
  both executables) repeats the frontend's link-time code generation.
- The generated-model C runtime never links into Rust binaries and is
  unaffected.

### Generated models

`llg` links a model that is split into units with LTO by default
(`--[no-]model-lto`, `$LLG_MODEL_LTO`, `build.model_lto`; the reasons and measurements are in
[performance trade-offs](sim_performance_tradeoffs.md#link-time-optimization-of-split-models)).
While it is on, the configure of every model, split or not, runs CMake's
`check_ipo_supported` and stops with the missing tool and the ways to turn LTO
off (`MODEL_LTO_CMAKE` in `src/sim/build.rs`); nothing falls back to a build
without it. The runtime archive is never built for LTO.

| C compiler | Model compile | Model link | The check also needs |
| --- | --- | --- | --- |
| GCC | `-flto=auto -fno-fat-lto-objects` | `-flto=<jobs>` with llg's job count; `collect2` passes GCC's LTO plugin to GNU ld, gold or mold (lld cannot link GCC LTO objects) | `gcc-ar` and `gcc-ranlib` |
| Clang (Linux) | `-flto=thin` | lld, or GNU ld or gold with `LLVMgold.so` (Debian/Ubuntu `llvm-<N>-linker-tools`); the backends use one thread per physical core of the affinity mask | `llvm-ar` and `llvm-ranlib` (Debian/Ubuntu `llvm`) |
| AppleClang (macOS) | `-flto=thin` | ld64 through the toolchain's libLTO | the Xcode command line tools |
| MSVC (Windows) | `/GL` | `/LTCG /INCREMENTAL:NO`; code generation runs inside `link.exe` (`/CGTHREADS`, default 4 threads) | one Visual Studio toolset |

- The check builds a static library, so it fails without the compiler's
  archiver even though the model is an executable: Clang without `llvm-ar`
  links a model through `LLVMgold.so` but fails the check. CMake looks for
  the archiver beside the compiler and on `PATH` under the compiler's prefix:
  a compiler or wrapper named `<prefix>-cc` or `<prefix>-gcc` needs
  `<prefix>-gcc-ar`.
- GCC's `-flto=auto` uses a make jobserver when one is passed and otherwise
  every online CPU, ignoring the affinity mask (GCC 14 started 26-32 LTRANS
  processes under a 14-CPU mask). llg passes its job count as `LLG_LTO_JOBS`;
  a later `-flto=<jobs>` wins and leaves the executable byte-identical. A
  source-only project configured without `-DLLG_LTO_JOBS` keeps `-flto=auto`.
- GCC partitions a program by size, not by unit, and placed the model's
  objects partition by partition; every object a unit defines is therefore
  `LLG_ORDERED` (`no_reorder`, `src/sim/rt/llg_compiler.h`).
  `-fno-toplevel-reorder` would also keep the order, but GCC then makes one
  partition and the link loses its parallelism. Clang and MSVC have no such
  attribute; ThinLTO keeps each unit's objects together.
- The check's scratch project is deleted after it runs, and tree templates
  leave out CMake's configure logs, which record its two compiles in the order
  they finished, so configured trees stay byte-comparable. A tree written
  from a template skips configure and the check with it; the template came
  from a tree that passed.
- What CI checks beyond Linux GCC: the Windows (MSVC, with tree templates) and
  macOS (AppleClang) test jobs build and run a split model with LTO
  (`sim_cmake::a_split_model_links_with_link_time_optimization`) and every
  model of the suite with the check; the Linux Clang rows install `llvm` for
  `llvm-ar`. A Windows LTO link of a model with DPI-C exports passes `/DEF`
  through `/LTCG`, which only Windows CI exercises.

### Profile-guided models

`--model-pgo` (`$LLG_MODEL_PGO`, `build.model_pgo`, off by default; the flow is in
[configuration](config.md#build--model-build-llg-only) and the `src/sim/build/pgo.rs`
module docs) compiles the runtime from its sources inside the model's tree, so model
and runtime both carry the profile; it combines with LTO and split models.

| C compiler | Instrumented build | Build with the profile | Also needs |
| --- | --- | --- | --- |
| GCC | `-fprofile-generate=<dir> -fprofile-update=single` | `-fprofile-use=<dir> -fprofile-correction` | libgcov |
| Clang, AppleClang | `-fprofile-generate=<dir>` (IR instrumentation) | `-fprofile-use=<dir>/llg.profdata`, merged by `llvm-profdata` | `llvm-profdata` (beside the compiler, `llvm-profdata-<major>` on `PATH`, or `xcrun --find` on macOS) and compiler-rt's profile runtime |
| MSVC and others | - | - | not supported: configure fails |

- The instrumented configure builds a test program with the instrumentation and
  stops with its log (`llg-pgo-check.log`) when that fails, before anything of
  the model is compiled; a missing `llvm-profdata` stops it too. Each error names
  the ways to turn the option off. A Debian host with only the `clang`
  package has neither (they come with `llvm-<N>` and `libclang-rt-<N>-dev`).
- A configure with `LLG_MODEL_PGO=USE` and no profile in `LLG_PGO_DIR` fails;
  a GCC profile that does not match its source stays an error (GCC's default).
- Only Linux GCC runs it locally; the other rows are not exercised by CI.

## Paths and text

- Resolve and compare paths the way `ffi/secure_fs.rs` does, never by string.
  Compare resolved with resolved: resolve user roots (include directories, dump
  targets) once at entry with `secure_fs::open_path(..).actual_path()`.
- Never send resolved paths back to LSP clients in place of their URI spelling;
  symlinked LSP workspace roots still miss feature lookups.
- Diagnostics and runtime reports name a source by its resolved native spelling.
  Tests build expected text with `sim_harness::source_display`, not
  `join("tests/fixtures/...")`, which keeps a literal `/` on Windows.
- Compare `Path` components, never strings containing `/`; configured relative
  parts get native separators (`out\w\dump.vcd`).
- Text read back from disk or a child process can hold CRLF on Windows, whatever
  the test wrote. Sources: text-mode C runtime writes (console and `stdout` of
  models and companions, `$fopen` with `"w"`, `$fwrite`/`$fdisplay`, `printf`),
  Git writing a working tree (`checkout`, `restore`, `clone`, `stash`: Windows
  images set `core.autocrlf=true` system-wide, and the repository's
  `.gitattributes` `eol=lf` covers only this checkout, never a repository a test
  creates), patch tools and generated or configured files. Compare such text with
  an LF oracle only after `ffi::platform::native_text_to_lf`
  (`sim_harness::host_text_to_lf`), or make the bytes fixed at the source:
  binary-mode opens (`"rb"`/`"wb"`) or `core.autocrlf=false` in a repository the
  test creates (`build_support/vendor_patches.rs` tests). Code that rewrites a
  file keeps that file's newline convention (`vendor_patches` preserves a CRLF
  checkout). [Linux guards](../tests/readme.md#msvc-and-windows-guards-on-linux).
- Match diagnostic fields (message, severity, position), never a whole `Debug`
  dump: Windows test temporary directories drop the test label (`llg-<pid>-<n>`).

## Windows (MSVC)

Most Windows-only failures are MSVC `/W4 /WX` diagnostics, path forms (drive
letters, separators, verbatim prefixes) and DLL linkage. Each new one gets a
bullet here and, where possible, a Linux-side guard test.

Paths and files:

- `canonicalize` returns verbatim `\\?\D:\...` paths, which `Path::starts_with`
  treats as different from `D:`; handle paths strip the prefix. Canonicalize test
  temporary paths on Unix only.
- `Url::path` is `/C:/...`; compare `Url::to_file_path`/`from_file_path` results.
- `MAX_PATH` (260) breaks deep CMake `try_compile` object paths (`cl` C1083/C1041,
  surfacing as unrelated errors such as a failed type-size check). Keep scratch
  names short ([test storage](../tests/readme.md#test-build-storage)).
- Share mode 0 blocks other opens of the file, even from this process (os error
  32). `FlushFileBuffers` needs a writable handle, so directory sync through
  cap-std's read-only directory handles is skipped.
- `std::os::windows::fs::MetadataExt::number_of_links`/`file_index` are unstable;
  use cap-std `MetadataExt` on an open handle. Gate `std::os::unix` users,
  including symlink tests, with `#[cfg(unix)]`.
- A CLI operand of the form `prefix:path` (`--sdf [min:|typ:|max:]file`) must not
  read a drive letter `D:` or a UNC/`\\?\` path as the prefix: prefix words have
  two or more letters (`sdf_operand_*` unit tests in
  `src/sim/codegen/lowering/collection/sdf_annotations.rs`).
- Expected diagnostics in tests name the source as llg prints it, with native
  separators (`sim_harness::source_display`); a `/`-joined fixture path matches
  on Linux and macOS and cannot fail there.
- `$fopen` passes its mode to C `fopen` unchanged, so text-mode (CRLF, see
  [paths and text](#paths-and-text)) `$ftell`/`$fseek`/`$rewind` positions
  differ; fixtures and `lrm_decisions` cases that depend on byte positions or
  unformatted data open files with `"rb"`/`"wb"` (IEEE 1800-2009 21.3.1).

Processes:

- `abort()` ends a process with an NTSTATUS such as 0xC0000409 that an `ExitCode`
  byte would truncate; `llg` maps it to 1 with one status line (`model_exit` in
  `src/bin/llg/main.rs`).
- Process CPU time (`GetProcessTimes`) advances in 15.625 ms ticks and the UCRT
  `clock()` returns wall time. Use `llg_process_cpu_seconds`
  (`llg_platform_native.h`) and make CPU-time comparisons span many ticks.
- `cmd.exe`'s `copy` prints `1 file(s) copied.` on the model's stdout from
  `$system`; redirect it (`>NUL`) where output is compared.

MSVC compiler:

- `/W4 /WX` rejects what GCC/Clang accept by default: shadowed locals,
  parameters and globals (C4456/C4457/C4459; the runtime storage probes enable
  `-Wshadow` elsewhere), a variable assigned only inside a `while` loop at `/O2`
  (C4701; use `do`), a statement after a noreturn call or an inlined `abort()`
  helper (C4702; declare it `_Noreturn`; `llg_co.h` documents its
  `LLG_CO_BAD_STATE_NORETURN` case), `memset` on an array of pointers to const
  (C4090; assign elements) and a completed tentative definition
  `static const T x;` (C4132; define the object first). A local set only by an
  out-parameter call that a short-circuit can skip is C4701 even when a flag
  guards its use; initialize it. Clang
  `-Wconditional-uninitialized`/`-Wunreachable-code` approximate C4701/C4702.
  They track scalars only: a struct read after an out-parameter call that a
  condition can skip is C4701 too, even with a member assigned first and the
  read under the same condition (`if (h) vpi_get_value(h, &value);` then
  `h ? value.value.integer : -1`; CI: `A19-D73_fixed_handle_array_elements.c`),
  and neither Clang, GCC `-Wmaybe-uninitialized` at any level nor
  `-fanalyzer` reports it. Initialize such structs at their declaration
  (`s_vpi_value value = {0};`).
  A cast that truncates a constant is C4310 (GCC and Clang never warn on an
  explicit cast): a complemented constant, `(uint8_t)~FLAG` (mask first,
  `(uint8_t)(x & ~FLAG)`), or a literal the type cannot hold, `(PLI_BYTE8)0xff`
  (plain `char` is signed; `memset` an all-ones byte)
  (`runtime_strict_sources::runtime_sources_have_no_truncating_constant_casts`).
- Implicit narrowing is C4244 (`int` to `int8_t`, `double` to `float` or an
  integer) and C4267 (`size_t` to a 32-bit type), errors under `/WX`; convert
  explicitly after checking the range, e.g. a 0/1 flag as `(int8_t)(flag != 0)`
  (`runtime_strict_sources::runtime_and_companion_c_has_no_narrowing_or_uninitialized_use`,
  which also checks C4701).
- The UCRT deprecates portable C11 routines (`sprintf`, `fopen`, `getenv`,
  `strcpy`, ...) in favour of `_s` variants (C4996). Every strict harness build
  (`tests/support/c_compiler.rs`, `runtime_value_storage` CMake) defines
  `_CRT_SECURE_NO_WARNINGS`; a new `/W4 /WX` build site needs it too. Fixtures
  still prefer bounded calls (`snprintf`).
- The UCRT's (and musl's) `qsort` is not stable; glibc's is a merge sort that
  keeps ties in input order, so a comparator that ties distinct elements gives
  Linux-only results (CI: VPI ports came out in another order on Windows). The
  runtime sorts only through `llg_sort` (`src/sim/rt/llg_msg.h`) with total-order
  comparators; under `-DLLG_CO_DEBUG` it reverses its input first, which makes
  a tie-dependent result change on Linux too
  (`runtime_strict_sources::runtime_sorts_go_through_llg_sort`).
- `%p` prints `0x`-prefixed lowercase hex with glibc and macOS and 16 uppercase
  digits without a prefix with the UCRT; runtime diagnostics that print a
  pointer (`svSetScope`, invalid coroutine state) differ in that text only.
- Third-party headers (`gmp.h`) enter strict targets through `SYSTEM` include
  directories: CMake maps them to `/external:I` with `/external:W0` for MSVC
  19.29.30036.3 or newer, and the target's own sources keep `/W4 /WX`.
- C mode lacks `max_align_t` (use `llg_co_max_align_t`). Unnamed enums have an
  `int` underlying type, so brace-initializing a `uint32_t` from an enum ternary
  narrows (C2397); cast.
- C++ needs `/EHsc`, which neither `cl` nor clang-cl enables by default and the
  `cmake` crate's `CMAKE_CXX_FLAGS` (the `cc` crate's flags) drops from CMake's
  defaults. Without it Slang builds without exceptions: a source nested past
  its limit aborted `llg` and `llg_ls` with "internal compiler error:
  'language constructs are too deeply nested'" (0xC0000409), and the wrapper's
  exceptions unwound no destructors. Warning C4530 in a C++ unit is that
  defect. build.rs adds `/EHsc /GR` (`build_support/native_cxx.rs`), and
  `slang_platform.hpp` stops a build without exceptions on every compiler
  (`native_cxx::component_the_wrapper_stops_a_build_without_exceptions`).
- C11 5.2.4.1 guarantees 63 levels of nested structure or union definitions,
  and MSVC refuses the 65th (C1046 "struct nested too deeply"; GCC and Clang
  accept more). A coroutine frame nests a `union` and a `struct` per level of
  sibling blocks, so the emitter names the overlaid structs past
  `emit_c::MAX_NESTED_DEFINITIONS` (`fin_002e` counts them in
  `deep_frame_overlays`).
- Unsequenced operands (`f() | g()`, C11 6.5p3) run in another order than under
  GCC/Clang; sequence calls with side effects as separate statements.
- `cl` writes diagnostics to stdout: print both streams on failure. Ninja stops
  at the first failing source, so one CI run can hide further MSVC-only errors.
- Renaming `malloc`/`free` with `-D` also renames the UCRT's `dllimport`
  declarations (LNK2019 on `__imp_<name>`); rename in a forced include after
  `<stdlib.h>`.
- ccache refuses `/Zi`; cached Debug projects embed debug information (`/Z7`,
  `CMAKE_MSVC_DEBUG_INFORMATION_FORMAT=Embedded`, CMP0141).
- Debug (`/Od /RTC1`) runs call-heavy probes 6-14x slower than GCC `-O0`; keep
  per-bit reference work in plain arrays, not calls into the runtime under test.
- MSVC 19.52.37029 (runner image 20261116; 19.51.36260 built the same source
  correctly) at `/O2` compiled the compact backend's small `<<` stream loop,
  inlined into `llg_stream_unpack_source` and the fixed-array stream copy, as
  if each block's destination `width - bit - count` read `width - bit`, so
  every block landed one slice too high; the same loop inlined into
  `sv4_stream_to` stayed right (master a8fe1963, 11 failures). The loop now
  steps whole blocks by a constant and places the short block after it
  (`value_gmp/selection_inline.h`), and
  `sim_syn015_stream_contexts::reverse_slices_keep_block_boundaries_in_runtime_unpack_and_array_copy`
  reaches both callers. No GCC or Clang build shows such a code generation
  defect; only the Windows lane, which builds models with MSVC, can.

CMake:

- The Windows-MSVC platform file makes single-config generators default to Debug
  (`/Od` keeps dead calls, `/Zi` writes PDBs): pass `CMAKE_BUILD_TYPE` and
  `CMAKE_TRY_COMPILE_CONFIGURATION` (`src/sim/build/toolchain_seed.rs`).
- Textual comparisons of configured trees allow `build.ninja` escapes, CRLF
  configured headers, `CMakeFiles/ShowIncludes/` scratch, an install prefix that
  depends on `CMAKE_SIZEOF_VOID_P`, and a `CMakeCache.txt` header naming the
  build directory with a lower-case drive and `/` (`toolchain_seed.rs`,
  `tree_template.rs`, `sim_cmake::cmake_path_spellings`).
- Git for Windows' MSYS `make`/`sh` rewrites `/option` arguments into paths; use
  the NMake or Ninja generator with MSVC, never `Unix Makefiles`.

DPI-C and VPI DLLs:

- A DLL resolves every import at link time, so companions reach `svdpi.h`, `vpi_*`
  and DPI-C exports through `sim.exe`'s import library (`--dpi-import-lib`); the
  design and naming rules are in the `src/sim/build/import_library.rs` module
  docs. Static archives remain the route that needs no import library
  (`sim_041::static_archive_companion_reaches_exports_and_scopes`).
- User C stays Annex H/I code: mark every import definition `DPI_DLLESPEC` (or use
  a `.def`), and its prototype too, or MSVC reports C2375 "redefinition; different
  linkage". A DLL that exports nothing gets no import library, and `--dpi-lib
  x_dll.lib` then fails as "not a regular file"
  (`sim_040::dll_companions_export_every_import_definition`). `vpi_user.h`
  exports `vlog_startup_routines` (`PLI_DLLESPEC`, Annex K).
- Foreign call contexts of suspendable DPI-C chains (ADV-018,
  `src/sim/rt/foreign_contexts/readme.md`) are platform-layer threads with an
  explicit stack (`llg_thread_start_sized`): `CreateThread` reserves
  `LLG_DPI_CONTEXT_STACK_BYTES` with `STACK_SIZE_PARAM_IS_A_RESERVATION`;
  POSIX sets it with `pthread_attr_setstacksize`, because new threads get
  only 128 KiB on musl and 512 KiB on macOS. Only models with such chains
  link `Threads::Threads` (glibc before 2.34 needs `-lpthread`).
- `cl /LD` implies the static CRT, whose `stdout` buffer the model cannot flush;
  test DLLs build with `/MD` (`tests/support/c_compiler.rs`), and
  [known issues](known_issues.md) tells users the same.

## macOS

- `/var`, `/tmp` and `/etc` are symlinks into `/private`, and `temp_dir()` is
  `/var/folders/...`; handle-derived paths are resolved (see
  [paths](#paths-and-text)). Linux hits the same mismatch for symlinked project
  directories; reproduce by pointing `TMPDIR` at a symlinked directory.
  In-memory sources (the language server's admitted buffers) keep their
  caller's spelling, so `core::compile::compile` hands Slang both spellings of
  each include directory (`slang_include_dirs`); with the resolved one alone,
  every `` `include`` under a `/var/...` or Windows `RUNNER~1` short-name root
  failed to open in `llg_ls`.
- `/bin/bash` is 3.2: under `set -u`, `"${empty[@]}"` is an unbound-variable
  error (bash 4.4+ accepts it), so a CI script tested only on Linux can stop
  on macOS; expand optional arrays as `${a[@]+"${a[@]}"}`
  (`scripts/llg-co-compile-gate.sh`).
- `/dev/fd/N` entries are fdesc device nodes, not symlinks; `secure_fs.rs`
  documents the `F_GETPATH`/`fdopendir` handling. Linux `/proc/self/fd/N` is a
  real link whose reopen creates a new description.
- The Annex I sample `svdpi.h` falls back to `<sys/types.h>`, which lacks the
  fixed-width types on macOS; llg writes its own `rt/svdpi.h` with
  `<inttypes.h>`. `-U__linux` on Linux reproduces the failure.
- Apple Clang builds the C fixtures (DPI-C/VPI companions) at `-Wall -Wextra
  -Werror`, and Clang's `-Wall` has warnings GCC's lacks, such as
  `-Wunused-but-set-variable` for a counter that is only incremented
  (`adv_019/threads.c`); `runtime_strict_sources::companion_c_builds_under_clang_wall_wextra`
  runs Linux Clang over every fixture with those flags.
- Apple ld64 does not check a dylib's undefined symbols; llg reads Mach-O symbol
  tables before the build (`src/sim/build/dpi_link.rs` module docs).
  `clang --target=arm64-apple-macos11 -c` makes Mach-O objects on Linux for
  testing that reader.

## Linux musl and glibc

- Linux CI builds only in static-musl Alpine; glibc Ubuntu/Rocky containers run
  those binaries. Minimal images lack clang, which `generated_c_frame_lint`
  needs beside gcc; install test tools explicitly.
- The Ubuntu/Rocky test containers are minimal: no zlib or other `-dev`
  headers. A test that compiles C including `fstapi.h` passes `vendor/zlib`
  and `-DZ_PREFIX` as model builds do; a host with `/usr/include/zlib.h`
  hides the omission.
- zlib is bundled, never a system package. Without its configure step
  `Z_HAVE_UNISTD_H` is unset and GCC 14/Clang reject its `gz*` code; the bundled
  build defines it outside Windows.
- The build container runs as root and Cargo extracts crates with their archive
  modes (some owner-only), so the workflow hands the registry back to the runner
  user before the cache save.
- On musl, root `build.rs` and `mimalloc_shim.c` wrap C `malloc`/`free` for every
  binary ([executables](../src/bin/readme.md)).
- mimalloc (musl builds, and `llg_ls`'s Rust allocations everywhere) reserves
  a 1 GiB arena at its first allocation. Counted against an address-space
  limit (`LLG_MEMORY_ADDRESS_SPACE_LIMIT`), that untouched range left no room
  for the watchdog's thread in the shipped `llg` (CI: HOST-003 "watchdog
  thread unavailable", `mode=native-only`) and none for further mappings, so
  on Linux the limit now comes on top of every range the process holds when
  it installs it (`ffi::process_memory::install_native_limit`). glibc's
  `GLIBC_TUNABLES=glibc.malloc.top_pad=1073741824` reproduces such a reserve
  (`sim_memory_guard::llg_address_space_limit_does_not_count_an_allocator_reserve`).
- On glibc, `llg` keeps its pipeline thread on the process's first heap
  (`ffi::process_memory::share_one_heap`). What a second thread still costs
  there is glibc's locking of slow-path allocations, about 0.5 % of a compile's
  instructions; mimalloc has no such path.
- Compiler versions: GCC 11 (Rocky Linux 9, Ubuntu 22.04 lint job) reports
  `-Wmaybe-uninitialized` at `-O2`/`-O3` for a local filled through an inlined
  out-parameter that the callee writes only on success, even when the caller
  reads it only after success; GCC 13+ jump threading removes that path and
  stays silent (CI: `llg_vpi_dynamic.c:2061 'ai'`). Initialize such locals at
  their declaration, and let helpers write their out-parameter on every path
  (`decode_handle`). `-O3 -fno-thread-jumps`
  (`c_compiler::GCC11_MAYBE_UNINITIALIZED_FLAGS`, used by
  `runtime_strict_sources::runtime_units_have_no_gcc11_maybe_uninitialized_use`
  and `runtime_value_storage::release_runtime_units_build_under_strict_warnings`)
  brings those findings back on newer GCC, but not equally: under it GCC 13
  (Ubuntu 24.04 CI) reported two dozen sites that GCC 14 accepts. A GCC 14
  host does not reproduce CI; check runtime C that adds such locals with
  GCC 13 (`LLG_CC=gcc-13`) when available. GCC 13 on AArch64 (Ubuntu 24.04
  arm64) inlines differently and rejected `coverage/database.c:999 'types'`,
  which x86_64 GCC 13 and 14 accept. Under GCC 14,
  `runtime_strict_sources::runtime_units_have_no_maybe_uninitialized_use_under_heavy_inlining`
  brings out such sites with more inlining and without dominator optimization
  and VRP; a host whose GCC is older skips it unless
  `LLG_TEST_HEAVY_INLINING_GCC` names one, as one CI job does
  ([CI compilers](../tests/ci.md#triggers-and-pipelines)).

## arm64

AArch64 (Linux arm64, macOS arm64, Windows on ARM) and x86_64 differ in ways C
and Rust code can observe. The sanitizer job runs on Linux x86_64 only, so
arm64-only undefined or unspecified behaviour reaches CI as a plain output
mismatch; items name an x86_64 reproduction where one exists.

### Lanes and runners

- Windows on ARM (`aarch64-pc-windows-msvc`): `llg_ls` only. `llg`, generated
  models, DPI/VPI and the C runtime are unsupported;
  `ffi::platform::simulator_unsupported_reason` makes `llg` exit 2. The library,
  frontend, Db and lint code used by `llg_ls` must stay portable there. CI lane:
  [Windows on ARM](../tests/ci.md#windows-on-arm).
- `linux-arm64` builds `aarch64-unknown-linux-musl` on `ubuntu-24.04-arm` and
  runs the suite on Ubuntu 24.04 and Rocky Linux 9 with GCC-built models;
  `macos-arm64` runs on `macos-15` with Apple Clang models
  ([triggers and pipelines](../tests/ci.md#triggers-and-pipelines)). Runner
  speed varies between runs (Rocky arm64 has been the slowest Linux lane; in run
  110367163025 it was the fastest at 2944 s against 4157-4480 s on x86_64), so
  no test may depend on timing.
- tower-lsp 0.20 runs notifications concurrently, and slower runners interleave
  handlers; state written after an `await` must not let an older result replace
  a newer one (`DiscoveryOrder` in `src/bin/llg_ls/lsp/handlers/state.rs`).
- Release executables are native: `scripts/verify-macos-release.sh` rejects any
  binary that is not a Mach-O arm64 executable, so an x86_64 build running under
  Rosetta 2 (with x86_64 semantics for everything below) cannot ship.
- GitHub Windows arm64 runners: use the native `arm64` MSVC tools, not
  `amd64_arm64` (emulated x64 cross tools). Git Bash and Git's `link` are
  emulated x64 and Git's `usr/bin` precedes the MSVC tools on `PATH`; CMake still
  finds the native `link.exe` beside `cl`, and Cargo needs the pinned linker
  (`.github/actions/msvc-linker`).
- Kept for a possible return of the simulator to Windows on ARM: that image
  ships Defender real-time protection on, with tamper protection (the x64 image
  ships it off). A fresh seeded model configure took 3.0 s median there against
  0.35 s on x64 and 19 ms on Linux, and model-building tests ran a median 4.5x
  longer than on x64 (cause unknown) while compile-only tests ran at x64 speed.
  `scripts/ci_windows_runner.py` measures it; opt-in `LLG_CMAKE_TREE_TEMPLATES`
  reduces per-tree work.

### C language and ABI

- Plain C `char` is unsigned on AArch64 Linux (also PowerPC, RISC-V, MSVC `/J`)
  and signed on x86, Apple arm64 and Windows. SV `byte` is C `char` (Table H.1):
  DPI thunks keep `char` prototypes and sign-extend each foreign byte, and C code
  (companions included) reads a `byte` through an explicit sign extension, never
  `%d` of a plain `char`. `-funsigned-char` reproduces AArch64 on x86_64.
- The order in which a call's arguments (or an operator's operands) are
  evaluated is unspecified, and it splits by target: GCC on x86_64 evaluates
  arguments right to left, GCC on AArch64 and Clang on every target left to
  right. Never put two calls whose side effects interact in one argument list.
  VPI is the usual case: every VPI call but `vpi_chk_error` resets the error
  status (IEEE 1800-2009 38.2), so `vpi_printf("%s %d", vpi_get_str(...),
  vpi_chk_error(NULL))` printed level 3 on x86_64 and 0 on every arm64 lane
  (A19-D7, A19-D8); read the status into a variable first.
  `tests/vpi_application_sources.rs` rejects that shape in test C sources, and
  `LLG_CC=clang` reproduces the arm64 order on x86_64.
- `long double` is the 80-bit x87 format on x86_64 Linux, software IEEE
  binary128 on Linux arm64 (slow) and plain `double` on Apple arm64 and every
  MSVC target. Never rely on its extra precision for an expected output: the VPI
  time conversions in `src/sim/rt/llg_vpi.c` that widen through it agree across
  targets only while the product stays within 2^53.
- Apple's arm64 ABI passes every variadic argument on the stack in its own
  8-byte slot, while AAPCS64 (Linux) and x86_64 pass them in registers like named
  arguments. Call a variadic runtime entry (`llg_display`/`llg_write`, the
  `svGet*ArrElem*` index lists, `vpi_printf`, `vpi_control`) only through its
  prototype, never through a non-variadic function pointer or an undeclared
  name, and pass each argument with the exact type `va_arg` reads (an `int`
  where a 64-bit value is read leaves the slot's upper half unspecified).
- Read words out of byte buffers with `memcpy`, as `llg_dpi.c` and
  `value_gmp/consumer_bridge.c` do. A misaligned dereference is undefined on
  every target; it happens to work for ordinary loads on x86_64 and AArch64, but
  AArch64 faults on misaligned atomic and exclusive accesses. The x86_64 UBSan
  job (`-fsanitize=undefined`) reports misaligned dereferences.
- `__int128` exists in GCC and Clang on both ISAs, never in MSVC; the runtime
  does without it (`value/operations.c` divides with `uint64_t` estimates). The
  runtime uses no x86 or NEON intrinsics beyond `llg_compiler.h`'s 16-byte
  store, which is a vector type under GCC and Clang and SSE2
  `_mm_storeu_si128` under MSVC on x64 (two plain stores elsewhere); the
  bundled GMP subset is generic C,
  with `longlong.h` inline assembly per ISA under GCC/Clang. Put any new
  compiler-specific code behind `llg_compiler.h`.

### Memory, floating point and pages

- x86_64 keeps loads and stores in program order except a store followed by a
  load; AArch64 may reorder all four combinations. Threads (`llg_dpi_context`
  call contexts, the `llg_wave.c` writer thread) share state only through a mutex or the
  `llg_platform.h` atomics (acquire loads, release stores,
  `llg_atomic_store_load_fence` for a store-then-load handshake), never through
  plain or `volatile` variables: a missing barrier that x86_64 forgives is a
  lost wake-up or a stale read on arm64. MSVC's ARM64 default `/volatile:iso`
  gives `volatile` no ordering; the MSVC branch uses full-barrier `Interlocked`
  intrinsics. Safe Rust is unaffected; review any `Ordering::Relaxed` that
  publishes data.
- Floating-point contraction is off (user decision 2026-10-29): models and the
  runtime build with `-ffp-contract=off` on GCC, Clang and AppleClang, so each
  `real` operator rounds on its own and results are bit-identical on every
  platform and compiler. IEEE 1800 defines `real` as an IEEE 754 double with
  separate operators. Clang otherwise contracts `a * b + c` within one
  expression into a fused multiply-add (`-ffp-contract=on`), which every
  AArch64 has and baseline x86_64 lacks, and GCC contracts in GNU C mode; `real`
  math is rarely a simulation hot spot. The generated project appends the flag
  after `LLG_CFLAGS`, so a user flag cannot re-enable it, and the runtime cache
  key covers it. MSVC needs none from Visual Studio 2022 on: its default
  `/fp:precise` generates no contractions there (Microsoft's `/fp` reference; older
  versions could contract under `/fp:precise`, so build models with 2022 or newer).
  User DPI/VPI C libraries are built by the user and keep the user's flags.
  Never enable contraction or `-ffast-math` for model or runtime sources.
- A NaN made by an invalid operation (`0.0/0.0`, `inf - inf`) has the sign bit
  set on x86_64 (SSE default NaN) and clear on AArch64: glibc prints `-nan`
  against `nan`, and `$realtobits` differs. Fixtures print NaN properties
  (`sim_005/real_numeric_extremes`), never a computed NaN's text or bits.
  Subnormals are kept on both (no flush-to-zero) unless `-ffast-math` is used,
  which model flags never add.
- Page size is 4 KiB on x86_64, 16 KiB on Apple arm64 and 4 KiB or 64 KiB on
  Linux arm64 kernels: never hard-code 4096; `src/ffi/process_memory.rs` asks
  `sysconf(_SC_PAGESIZE)`. Thread stack defaults depend on the C library, not
  the ISA (musl 128 KiB, macOS 512 KiB); threads that run HDL code reserve their
  stack explicitly (`LLG_DPI_CONTEXT_STACK_BYTES`), and so do threads that
  compile it (`src/stack.rs`). Rust's thread builder reserves that stack without
  committing it: a Windows reservation (`STACK_SIZE_PARAM_IS_A_RESERVATION`), a
  lazily backed mapping elsewhere. Linux strict overcommit
  (`vm.overcommit_memory=2`) counts the whole mapping.

## CI shell and Python

- GitHub Actions runs `shell: bash` steps as `bash -eo pipefail`, and `ls` exits
  2 for a missing operand, so `x=$(ls a b 2>/dev/null | head -n 1)` ends the step
  silently; test each candidate with `[ -f ]` in a loop.
- `scripts/` helpers and their unit tests run on the lint job's Ubuntu 22.04
  Python 3.10 and on Rocky Linux 9's Python 3.9: no `tomllib` (3.11, fall back
  to `tomli`), `match` (3.10) or `int.bit_count` (3.10), and no
  `Path.write_text(newline=)` (3.10). Run
  `python3 -m unittest discover -s scripts -p 'test_*.py'` under a 3.9
  interpreter when a script changes.
