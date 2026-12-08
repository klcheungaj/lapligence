//! Lapligence — SystemVerilog simulation and language tooling built on Slang.
//!
//! - [`ffi`]: the checked C ABI and platform memory primitives.
//! - [`core`]: compilation, semantic capture, source analysis, values and lint.
//! - [`sim`]: lowering to executable IR, optimization, C11 emission and model builds.
//! - [`config`]: the `llg.toml` schema; [`memory_limit`]: the process-memory safeguard;
//!   [`cancel`]: analysis cancellation.
//!
//! LSP and async dependencies stay in the `llg_ls` binary.

pub mod cancel;
pub mod config;
pub mod core;
pub mod ffi;
mod id_map;
pub mod memory_limit;
#[doc(hidden)]
pub mod profile;
pub mod sim;
pub mod stack;
pub(crate) use id_map::{Id, IdMap, IdSet};
pub(crate) mod work;

/// Seeded input generation shared with the integration-test groups
/// (`tests/support/fuzz.rs` is its one definition).
#[cfg(test)]
#[path = "../tests/support/fuzz.rs"]
mod fuzz;
