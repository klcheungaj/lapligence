//! C++ options that build.rs gives the native frontend beyond those of the `cc` crate.
//!
//! The `cmake` crate passes `cc`'s arguments as `CMAKE_CXX_FLAGS`, which replaces
//! CMake's MSVC and clang-cl defaults (`/EHsc` among them). Without `/EHsc` Slang
//! builds without exceptions, so a too-deep source aborts instead of throwing the
//! `RecursionException` the wrapper catches. `src/wrapper/slang_platform.hpp` stops
//! a build without exceptions on every compiler.

/// The options added to the frontend's `CMAKE_CXX_FLAGS` for Cargo target
/// environment `target_env`: exception handling (`/EHsc`) and RTTI (`/GR`,
/// already the compilers' default) for MSVC and clang-cl, which restores
/// CMake's defaults (Slang defines `WIN32` and `_WINDOWS` itself); nothing
/// elsewhere.
pub fn cxx_flags(target_env: &str) -> &'static [&'static str] {
    match target_env {
        "msvc" => &["/EHsc", "/GR"],
        _ => &[],
    }
}
