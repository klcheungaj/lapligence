//! Profile-guided model builds (`llg --model-pgo`, [`super::build_model_cmake_pgo`]).
//!
//! The compiler lays out and inlines the runtime's general paths better when it knows which
//! of their tests are rare; the prebuilt runtime archive has no profile, so a profile-guided
//! model compiles the runtime from its sources in the model's own tree, `<out_dir>/pgo/build`:
//!
//! 1. Without a profile for the model's key: configure with `LLG_MODEL_PGO=GENERATE`, build
//!    model and runtime instrumented, run the model once through the caller's training
//!    command (standard input empty, standard output and error in `pgo/training.log`), mark
//!    `pgo/profile-<key>/ready`.
//! 2. Configure with `LLG_MODEL_PGO=USE`, build with the profile, record the key in
//!    `pgo/built` and return `pgo/build/bin/sim`.
//!
//! A later build whose key matches `pgo/built` returns that executable without configuring
//! or building; one whose key has a ready profile skips step 1. The key hashes everything the
//! executable is built from: the runtime cache key (runtime sources, compiler identity and
//! target, flags, CMake program, generator, launcher, platform, waveform support, value
//! configuration, optimization level), the value identity, the LTO switch, every generated
//! model file, `CMakeLists.txt` and the bytes of every `--dpi-lib` library. A profile is
//! never applied to another model: a new key removes every older `profile-*` directory
//! before it trains. Run-time arguments are not part of the key, so later runs with other
//! plusargs reuse the profile of the first one; removing `pgo/` trains again.
//!
//! The training run's exit status is the model's own and does not stop the build; a run
//! that ends without one (a signal) or leaves no profile is [`BuildError::ModelPgo`].
//! Toolchains ([`CMAKE`]): GCC (`-fprofile-generate=<dir>`, `-fprofile-use=<dir>`) and Clang
//! or AppleClang (IR instrumentation, merged by `llvm-profdata`); any other compiler, a
//! missing `llvm-profdata` or an instrumented test program that does not link fails configure
//! with the ways to turn the option off. Nothing falls back to a build without the profile.
//! Configured-tree templates are not used for this tree: it is configured twice per training.
//! Nor is the compiler launcher (`--launcher`, `$LLG_C_LAUNCHER`), the reason is at its use;
//! each profile compiles once, so a compiler cache would rarely hit there anyway.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use super::{timings, BuildError, KeyHash, ModelBuild};

/// The directory under the model's output directory that holds the
/// profile-guided tree, profiles and markers.
pub(super) const DIR: &str = "pgo";

/// The generated project's profile switch: `LLG_MODEL_PGO` is `OFF` (the
/// default), `GENERATE` or `USE`, and `LLG_PGO_DIR` the absolute profile
/// directory. Both modes compile the runtime from its sources. GCC counts
/// without atomics (`-fprofile-update=single`): a model's threads (waveform
/// writer, DPI contexts) touch few counters, and `-fprofile-correction`
/// absorbs their races. A mismatched GCC profile stays an error (GCC's
/// default), so a stale profile cannot pass unnoticed.
pub(super) const CMAKE: &str = r#"if(NOT DEFINED LLG_MODEL_PGO)
  set(LLG_MODEL_PGO OFF)
endif()
if(LLG_MODEL_PGO STREQUAL "GENERATE" OR LLG_MODEL_PGO STREQUAL "USE")
  set(llg_pgo_off "build without it: llg --no-model-pgo, LLG_MODEL_PGO=0 in the environment, model_pgo = false under [build] in llg.toml, or -DLLG_MODEL_PGO=OFF when configuring this project")
  if(NOT IS_ABSOLUTE "${LLG_PGO_DIR}")
    message(FATAL_ERROR "llg: LLG_MODEL_PGO=${LLG_MODEL_PGO} needs LLG_PGO_DIR, the absolute path of the profile directory")
  endif()
  if(LLG_RUNTIME_LIBRARY)
    message(FATAL_ERROR "llg: a profile-guided build compiles the runtime from its sources; configure it without LLG_RUNTIME_LIBRARY")
  endif()
  set(llg_pgo_compiler "${CMAKE_C_COMPILER_ID} ${CMAKE_C_COMPILER_VERSION} (${CMAKE_C_COMPILER})")
  if(CMAKE_C_COMPILER_ID STREQUAL "GNU")
    set(llg_pgo_generate "-fprofile-generate=${LLG_PGO_DIR}" -fprofile-update=single)
    set(llg_pgo_use "-fprofile-use=${LLG_PGO_DIR}" -fprofile-correction -Wno-missing-profile)
    set(llg_pgo_runtime "libgcov of this GCC")
  elseif(CMAKE_C_COMPILER_ID STREQUAL "Clang" OR CMAKE_C_COMPILER_ID STREQUAL "AppleClang")
    if(NOT LLG_LLVM_PROFDATA)
      string(REGEX MATCH "^[0-9]+" llg_pgo_major "${CMAKE_C_COMPILER_VERSION}")
      get_filename_component(llg_pgo_bin "${CMAKE_C_COMPILER}" DIRECTORY)
      find_program(LLG_LLVM_PROFDATA NAMES llvm-profdata-${llg_pgo_major} llvm-profdata HINTS "${llg_pgo_bin}")
      if(NOT LLG_LLVM_PROFDATA AND APPLE)
        execute_process(COMMAND xcrun --find llvm-profdata OUTPUT_VARIABLE llg_pgo_xcrun OUTPUT_STRIP_TRAILING_WHITESPACE RESULT_VARIABLE llg_pgo_xcrun_result ERROR_QUIET)
        if(llg_pgo_xcrun_result EQUAL 0 AND EXISTS "${llg_pgo_xcrun}")
          set(LLG_LLVM_PROFDATA "${llg_pgo_xcrun}" CACHE FILEPATH "llvm-profdata of the C compiler" FORCE)
        endif()
      endif()
    endif()
    if(NOT LLG_LLVM_PROFDATA)
      message(FATAL_ERROR "llg: profile-guided optimization is on, but ${llg_pgo_compiler} cannot build with it: llvm-profdata not found. It needs llvm-profdata of this Clang and its profile runtime (compiler-rt). Install them, or ${llg_pgo_off}.")
    endif()
    set(llg_pgo_profdata "${LLG_PGO_DIR}/llg.profdata")
    set(llg_pgo_generate "-fprofile-generate=${LLG_PGO_DIR}")
    set(llg_pgo_use "-fprofile-use=${llg_pgo_profdata}")
    set(llg_pgo_runtime "the profile runtime of this Clang (compiler-rt)")
  else()
    message(FATAL_ERROR "llg: profile-guided optimization is on, but ${llg_pgo_compiler} cannot build with it: llg trains profiles with GCC or Clang only. Use one of them, or ${llg_pgo_off}.")
  endif()
  if(LLG_MODEL_PGO STREQUAL "GENERATE")
    set(llg_pgo_check "${CMAKE_CURRENT_BINARY_DIR}/CMakeFiles/llg-pgo-check")
    file(WRITE "${llg_pgo_check}/check.c" "int main(void) { return 0; }\n")
    unset(llg_pgo_links CACHE)
    try_compile(llg_pgo_links "${llg_pgo_check}/build" SOURCES "${llg_pgo_check}/check.c"
      COMPILE_DEFINITIONS ${llg_pgo_generate}
      LINK_OPTIONS ${llg_pgo_generate}
      OUTPUT_VARIABLE llg_pgo_output)
    file(REMOVE_RECURSE "${llg_pgo_check}")
    if(NOT llg_pgo_links)
      set(llg_pgo_log "${CMAKE_CURRENT_BINARY_DIR}/llg-pgo-check.log")
      file(WRITE "${llg_pgo_log}" "${llg_pgo_output}\n")
      message(FATAL_ERROR "llg: profile-guided optimization is on, but ${llg_pgo_compiler} cannot build with it: an instrumented test program did not build (its output is in ${llg_pgo_log}). It needs ${llg_pgo_runtime}. Install it, or ${llg_pgo_off}.")
    endif()
    set(llg_pgo_flags ${llg_pgo_generate})
  else()
    if(llg_pgo_profdata)
      if(NOT EXISTS "${llg_pgo_profdata}")
        file(GLOB llg_pgo_raw "${LLG_PGO_DIR}/*.profraw")
        if(llg_pgo_raw)
          execute_process(COMMAND "${LLG_LLVM_PROFDATA}" merge "--output=${llg_pgo_profdata}" ${llg_pgo_raw}
            RESULT_VARIABLE llg_pgo_merge OUTPUT_VARIABLE llg_pgo_output ERROR_VARIABLE llg_pgo_output)
          if(NOT llg_pgo_merge EQUAL 0)
            message(FATAL_ERROR "llg: ${LLG_LLVM_PROFDATA} could not merge the profile in ${LLG_PGO_DIR}: ${llg_pgo_output}")
          endif()
        endif()
      endif()
      set(llg_pgo_data "")
      if(EXISTS "${llg_pgo_profdata}")
        set(llg_pgo_data "${llg_pgo_profdata}")
      endif()
    else()
      file(GLOB_RECURSE llg_pgo_data "${LLG_PGO_DIR}/*.gcda")
    endif()
    if(NOT llg_pgo_data)
      message(FATAL_ERROR "llg: LLG_MODEL_PGO=USE, but ${LLG_PGO_DIR} holds no profile; run a build with LLG_MODEL_PGO=GENERATE first, or ${llg_pgo_off}")
    endif()
    set(llg_pgo_flags ${llg_pgo_use})
  endif()
  add_compile_options(${llg_pgo_flags})
  add_link_options(${llg_pgo_flags})
elseif(LLG_MODEL_PGO)
  message(FATAL_ERROR "llg: LLG_MODEL_PGO takes OFF, GENERATE or USE, not ${LLG_MODEL_PGO}")
endif()"#;

/// The profile-guided build of `build` (module docs).
pub(super) fn build(
    build: &ModelBuild<'_>,
    training: &dyn Fn(&Path) -> Command,
    timings: &mut timings::BuildTimings,
) -> Result<PathBuf, BuildError> {
    let key = key(build)?;
    // Without the compiler launcher: ccache 4.11 with `base_dir` rewrites the
    // paths of an instrumented compile into relative ones but not those of a
    // compile with the profile, so GCC finds the profile under another name
    // or with other source locations (coverage-mismatch errors in header
    // functions).
    let build = &ModelBuild {
        toolchain: super::toolchain_seed::Toolchain {
            launcher: "",
            ..build.toolchain
        },
        ..*build
    };
    let root = std::path::absolute(build.out_dir.join(DIR)).map_err(|source| BuildError::Io {
        action: "resolve the profile-guided build directory",
        path: build.out_dir.join(DIR),
        source,
    })?;
    let build_dir = root.join("build");
    let bin_dir = build_dir.join("bin");
    let profile = root.join(format!("profile-{key}"));
    let ready = profile.join("ready");
    let built = root.join("built");
    if marker(&ready).as_deref() == Some(key.as_str()) {
        if marker(&built).as_deref() == Some(key.as_str()) {
            if let Ok(exe) = super::find_sim_exe(&bin_dir) {
                timings.note("pgo", "reused");
                return Ok(exe);
            }
        }
        timings.note("pgo", "rebuilt");
        remove_file(&built)?;
    } else {
        timings.note("pgo", "trained");
        remove_file(&built)?;
        remove_other_profiles(&root, &profile)?;
        if profile.exists() {
            std::fs::remove_dir_all(&profile).map_err(|source| BuildError::Io {
                action: "remove the incomplete profile",
                path: profile.clone(),
                source,
            })?;
        }
        std::fs::create_dir_all(&profile).map_err(|source| BuildError::Io {
            action: "create the profile directory",
            path: profile.clone(),
            source,
        })?;
        super::remove_incompatible_build_dir(&build_dir, build.toolchain.generator);
        let generate = configure_args(build, "GENERATE", &profile)?;
        build.configure_and_build(&build_dir, &generate, false, None, timings)?;
        let instrumented = super::find_sim_exe(&bin_dir)?;
        let phase = Instant::now();
        train(
            &instrumented,
            training,
            &root.join("training.log"),
            &profile,
        )?;
        timings.record("pgo_train", phase);
        std::fs::write(&ready, &key).map_err(|source| BuildError::Io {
            action: "mark the profile ready",
            path: ready.clone(),
            source,
        })?;
    }
    super::remove_incompatible_build_dir(&build_dir, build.toolchain.generator);
    let using = configure_args(build, "USE", &profile)?;
    build.configure_and_build(&build_dir, &using, false, None, timings)?;
    let exe = super::find_sim_exe(&bin_dir)?;
    std::fs::write(&built, &key).map_err(|source| BuildError::Io {
        action: "record the profile-guided build",
        path: built,
        source,
    })?;
    Ok(exe)
}

/// The definitions of a configure in `mode` with the profile in `profile`.
fn configure_args(
    build: &ModelBuild<'_>,
    mode: &str,
    profile: &Path,
) -> Result<Vec<String>, BuildError> {
    let directory = super::cmake_path(profile).ok_or_else(|| BuildError::ModelPgo {
        reason: format!(
            "the profile directory {} cannot be passed to CMake; choose an output directory without `\"`, `;`, `$` or line breaks",
            profile.display()
        ),
    })?;
    let mut args = vec!["-DLLG_RUNTIME_LIBRARY=".to_owned()];
    args.extend(build.lto_args()?);
    args.push(format!("-DLLG_MODEL_PGO={mode}"));
    args.push(format!("-DLLG_PGO_DIR={directory}"));
    Ok(args)
}

/// Run `training(exe)` once, its output in `log`, and check that it wrote a
/// profile into `profile`.
fn train(
    exe: &Path,
    training: &dyn Fn(&Path) -> Command,
    log: &Path,
    profile: &Path,
) -> Result<(), BuildError> {
    let io_error = |action, source| BuildError::Io {
        action,
        path: log.to_path_buf(),
        source,
    };
    let stdout = File::create(log).map_err(|source| io_error("create the training log", source))?;
    let stderr = stdout
        .try_clone()
        .map_err(|source| io_error("open the training log", source))?;
    let status = training(exe)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .status()
        .map_err(|source| BuildError::Io {
            action: "start the training run",
            path: exe.to_path_buf(),
            source,
        })?;
    if status.code().is_none() {
        return Err(BuildError::ModelPgo {
            reason: format!(
                "the training run of {} ended without an exit status ({status}); its output is in {}",
                exe.display(),
                log.display()
            ),
        });
    }
    let wrote = std::fs::read_dir(profile)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false);
    if !wrote {
        return Err(BuildError::ModelPgo {
            reason: format!(
                "the training run of {} left no profile in {}; its output is in {}",
                exe.display(),
                profile.display(),
                log.display()
            ),
        });
    }
    Ok(())
}

/// The model's profile key (module docs), 16 hex digits.
fn key(build: &ModelBuild<'_>) -> Result<String, BuildError> {
    let toolchain = &build.toolchain;
    let mut hash = KeyHash::new();
    item(
        &mut hash,
        super::runtime_cache_key_with_compiler(
            build.wave,
            toolchain.cc,
            toolchain.flags,
            toolchain.cmake,
            build.opts,
            toolchain.compiler_identity,
            toolchain.compiler_target,
        )
        .as_bytes(),
    );
    item(&mut hash, super::value::identity(build.opts)?.as_bytes());
    item(
        &mut hash,
        super::resolve_model_lto(build.opts)?
            .cmake_value()
            .as_bytes(),
    );
    for (name, text) in build.extra {
        item(&mut hash, name.as_bytes());
        item(&mut hash, text.as_bytes());
    }
    let cmakelists = build.out_dir.join("CMakeLists.txt");
    item(
        &mut hash,
        &std::fs::read(&cmakelists).map_err(|source| BuildError::Io {
            action: "read",
            path: cmakelists,
            source,
        })?,
    );
    for library in &build.opts.dpi_libraries {
        item(&mut hash, library.to_string_lossy().as_bytes());
        hash_file(&mut hash, library)?;
    }
    Ok(format!("{:016x}", hash.0))
}

/// Add `bytes` to `hash` behind their length, so items cannot run together.
fn item(hash: &mut KeyHash, bytes: &[u8]) {
    hash.bytes(&(bytes.len() as u64).to_le_bytes());
    hash.bytes(bytes);
}

/// Add the bytes of `path` and their count to `hash`, read in bounded chunks:
/// a DPI-C archive may be large.
fn hash_file(hash: &mut KeyHash, path: &Path) -> Result<(), BuildError> {
    let read_error = |source| BuildError::Io {
        action: "read",
        path: path.to_path_buf(),
        source,
    };
    let mut file = File::open(path).map_err(read_error)?;
    let mut chunk = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        match file.read(&mut chunk) {
            Ok(0) => {
                hash.bytes(&total.to_le_bytes());
                return Ok(());
            }
            Ok(count) => {
                hash.bytes(&chunk[..count]);
                total += count as u64;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(read_error(error)),
        }
    }
}

fn marker(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn remove_file(path: &Path) -> Result<(), BuildError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(BuildError::Io {
            action: "remove",
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Remove every `profile-*` directory under `root` except `keep`.
fn remove_other_profiles(root: &Path, keep: &Path) -> Result<(), BuildError> {
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => {
            return Err(BuildError::Io {
                action: "list",
                path: root.to_path_buf(),
                source,
            })
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let stale = path != keep
            && entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("profile-"));
        if stale {
            std::fs::remove_dir_all(&path).map_err(|source| BuildError::Io {
                action: "remove the profile of an older model",
                path: path.clone(),
                source,
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::build::{toolchain_seed, CmakeBuildOpts, ModelLto, WaveSupport};

    /// The key follows every model file, the project file and the bytes of
    /// each DPI-C library, and nothing else changes it.
    #[test]
    fn the_profile_key_follows_the_model_and_its_inputs() {
        let dir = std::env::temp_dir().join(format!("llg-pgo-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("CMakeLists.txt"), "project(x)\n").unwrap();
        let library = dir.join("libdpi.a");
        std::fs::write(&library, "archive").unwrap();
        let key_of = |extra: &[(&str, &str)], opts: &CmakeBuildOpts| {
            let build = ModelBuild {
                out_dir: &dir,
                extra,
                opts,
                toolchain: toolchain_seed::Toolchain {
                    cmake: "cmake",
                    generator: "Ninja",
                    cc: "cc",
                    flags: "",
                    launcher: "",
                    compiler_identity: "gcc 14",
                    compiler_target: "x86_64-linux-gnu",
                },
                cache_root: &dir,
                wave: WaveSupport::None,
                jobs: 2,
            };
            key(&build).unwrap()
        };
        let opts = CmakeBuildOpts {
            model_lto: Some(ModelLto::On),
            ..Default::default()
        };
        let base = key_of(&[("model.c", "int a;")], &opts);
        assert_eq!(base.len(), 16);
        assert_eq!(base, key_of(&[("model.c", "int a;")], &opts));
        assert_ne!(base, key_of(&[("model.c", "int b;")], &opts));
        assert_ne!(base, key_of(&[("model_1.c", "int a;")], &opts));
        assert_ne!(
            base,
            key_of(&[("model.c", "int a;"), ("model_1.c", "")], &opts)
        );
        let off = CmakeBuildOpts {
            model_lto: Some(ModelLto::Off),
            ..Default::default()
        };
        assert_ne!(base, key_of(&[("model.c", "int a;")], &off));
        let linked = CmakeBuildOpts {
            dpi_libraries: vec![library.clone()],
            ..opts.clone()
        };
        let with_library = key_of(&[("model.c", "int a;")], &linked);
        assert_ne!(base, with_library);
        std::fs::write(&library, "archive2").unwrap();
        assert_ne!(with_library, key_of(&[("model.c", "int a;")], &linked));
        std::fs::write(dir.join("CMakeLists.txt"), "project(y)\n").unwrap();
        assert_ne!(base, key_of(&[("model.c", "int a;")], &opts));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A profile directory CMake would read as syntax is an error, not a
    /// build without the profile.
    #[test]
    fn an_unrepresentable_profile_directory_is_an_error() {
        let opts = CmakeBuildOpts::default();
        let build = ModelBuild {
            out_dir: Path::new("out"),
            extra: &[],
            opts: &opts,
            toolchain: toolchain_seed::Toolchain {
                cmake: "cmake",
                generator: "Ninja",
                cc: "cc",
                flags: "",
                launcher: "",
                compiler_identity: "",
                compiler_target: "",
            },
            cache_root: Path::new("cache"),
            wave: WaveSupport::None,
            jobs: 3,
        };
        let args = configure_args(&build, "USE", Path::new("/out/pgo/profile-1")).unwrap();
        assert_eq!(args[0], "-DLLG_RUNTIME_LIBRARY=");
        assert!(args.contains(&"-DLLG_LTO_JOBS=3".to_owned()), "{args:?}");
        assert_eq!(
            &args[args.len() - 2..],
            ["-DLLG_MODEL_PGO=USE", "-DLLG_PGO_DIR=/out/pgo/profile-1"]
        );
        let error = configure_args(&build, "USE", Path::new("/out;x/pgo")).unwrap_err();
        assert!(matches!(error, BuildError::ModelPgo { .. }), "{error}");
    }
}
