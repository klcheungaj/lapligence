//! Shared model and expression context for C rendering.

use crate::sim::execution::EffectSummaries;
use crate::sim::ir::{IrFunc, IrModel};

// ── Expression rendering ──────────────────────────────────────────────────────

/// A rendered expression: C code plus its self-determined width/signedness.
/// `width == 0` marks a real (double) value; `fill` mirrors the IR node's
/// unsized-fill marker for assignment/call/return conversions.
pub struct RenderedExpr {
    pub code: String,
    pub width: u32,
    pub signed: bool,
    pub fill: Option<u8>,
}

/// The signals generated code reads through the runtime's Preponed snapshot,
/// recorded where each read is rendered. This is the single source of the
/// value-only sampled registrations (`owned/assertions/registration.rs`), so each
/// step's snapshot copies exactly the storage some sampled context reads. The
/// registrations are rendered after every body, so the set is complete when they
/// read it. A read goes through the model-level pointer its registration sets
/// ([`SampledReads::image`]), not through an address lookup per read.
#[derive(Debug, Default)]
pub struct SampledReads {
    signals: std::cell::RefCell<std::collections::BTreeSet<usize>>,
}

impl SampledReads {
    /// Record that rendered code reads signal `index` through the snapshot.
    pub(in crate::sim) fn record(&self, index: usize) {
        self.signals.borrow_mut().insert(index);
    }

    /// The recorded signals in ascending index order.
    pub(in crate::sim) fn signals(&self) -> Vec<usize> {
        self.signals.borrow().iter().copied().collect()
    }

    /// Record a sampled read of signal `index` and return the C name of the
    /// pointer to its Preponed image (`const sv4_t*`, or `const double*` for a
    /// real variable).
    pub(in crate::sim) fn image(&self, index: usize) -> String {
        self.record(index);
        image_name(index)
    }

    /// The model-scope declarations of the recorded image pointers.
    pub(in crate::sim) fn declarations(&self, model: &IrModel) -> String {
        self.signals
            .borrow()
            .iter()
            .map(|&index| {
                let real = matches!(model.signal(index).ty, crate::sim::ir::IrType::Real { .. });
                format!(
                    "static const {}* {};\n",
                    if real { "double" } else { "sv4_t" },
                    image_name(index)
                )
            })
            .collect()
    }
}

/// The C name of signal `index`'s sampled image pointer.
pub(in crate::sim) fn image_name(index: usize) -> String {
    format!("llg_sampled_{index}")
}

/// Render context: the model tables plus the enclosing C function when
/// rendering a function body (formal reads resolve through it).
pub struct RCtx<'m> {
    /// Selected packed descriptor for coroutine layout estimates.
    pub value_backend: crate::sim::value_backend::ValueBackend,
    /// Per-model immutable packed constants, registered during typed emission.
    pub constants: Option<&'m super::constants::PackedConstants>,
    /// The signals rendered code reads through the Preponed snapshot; every
    /// context reaches it, so no sampled read goes unrecorded.
    pub sampled_reads: &'m SampledReads,
    pub model: &'m IrModel,
    /// Effects of `model`'s subprograms.
    pub(in crate::sim) effects: &'m EffectSummaries,
    pub func: Option<&'m IrFunc>,
    /// Resolve signal reads through the runtime's Preponed snapshot. This is
    /// used only by concurrent assertion predicates; ordinary design code
    /// continues to read live storage.
    pub sampled: bool,
    /// C label used to leave the innermost active named scope when the
    /// runtime cancels its activation. Nested scopes replace this value while
    /// rendering their body; the enclosing renderer checks again afterwards.
    pub activation_label: Option<String>,
}
