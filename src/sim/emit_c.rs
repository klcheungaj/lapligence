//! Public façade for rendering validated simulator IR as C11.

mod constants;
mod containers;
mod context;
mod destinations;
mod error;
mod frame_layout;
mod model;
mod names;
mod owned;
mod units;

/// Exclusive packed-width safeguard of the C runtime, not an IR restriction.
/// Keep aligned with `LLG_SUPPORTED_WIDTH_LIMIT` in `rt/llg_value.h`.
pub const LLG_WIDTH_LIMIT: u32 = 1 << 20;
/// Ownership ABI of the legacy development backend
/// ([`crate::sim::value_backend::ValueBackend::abi`]). Keep aligned with
/// llg_value.h.
pub const VALUE_ABI_VERSION: u32 = 4;
/// Largest width supported by this C backend.
pub const LLG_MAX_WIDTH: u32 = LLG_WIDTH_LIMIT - 1;
/// Structure and union definitions that generated C nests in one another,
/// counting the outermost. C11 5.2.4.1 guarantees "63 levels of nested
/// structure or union definitions in a single struct-declaration-list";
/// counted with the outermost definition, the C stays within that however a
/// compiler counts. MSVC refuses the 65th level (C1046). Only coroutine
/// frames nest definitions as deep as the source nests blocks: each overlay of
/// sibling blocks takes a `union` and a `struct`, and a frame names the
/// overlaid structs that would go deeper (`frame_layout.rs`).
pub const MAX_NESTED_DEFINITIONS: usize = 63;

/// The cooperative step check at a loop back-edge (`llg_budget_check`,
/// `llg_rt.h`) for the C expression `location`; nonzero when the process
/// step limit stopped the process.
fn budget_check(location: &str) -> String {
    format!("llg_budget_check({location})")
}

fn check_capacity(width: u128) -> Result<(), EmitError> {
    if width >= u128::from(LLG_WIDTH_LIMIT) {
        Err(EmitError::new(format!(
            "packed width {width} reaches the C runtime exclusive limit {LLG_WIDTH_LIMIT}"
        )))
    } else {
        Ok(())
    }
}

pub use context::{RCtx, RenderedExpr, SampledReads};
pub use error::EmitError;
pub use model::render;
#[cfg(test)]
pub(crate) use model::render_with_symbols;
pub(crate) use model::render_with_value_config;
pub(crate) use units::{
    is_model_source, model_header, split as split_units, unit_bytes, HEADER_NAME as MODEL_HEADER,
};

pub(crate) use names::{
    display_ident, event_global_name, function_ident, global_name, ident, path_ident,
    real_global_name, scoped_name, strip_lib,
};

/// Models whose in-line narrow forms are checked against the exact routines
/// (`owned/narrow/xforms.rs`), for tests only.
#[cfg(test)]
pub(crate) use owned::narrow_audit;
#[cfg(test)]
mod tests;
