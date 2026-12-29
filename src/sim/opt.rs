//! Public façade for conservative simulator-IR optimization passes.

mod passes;
#[cfg(test)]
pub(in crate::sim) use passes::walk_model_exprs_mut;
pub(in crate::sim) use passes::{
    folded, walk_expr_mut, walk_stmts_mut, walk_storage_names_mut, walk_storage_references,
    SignalNames, StorageRefs,
};

pub use passes::OptConfig;

use crate::sim::execution::ExecutionModel;
use crate::sim::ir::IrValidationError;

/// Optimize executable operations, then rebuild and validate their scheduling
/// effect summaries before the backend sees the model.
pub fn run(model: &mut ExecutionModel, cfg: &OptConfig) -> Result<(), IrValidationError> {
    passes::run_execution(model, cfg);
    model.refresh_effects()?;
    model.prune_member_dependencies();
    if cfg.skip_idle {
        model.mark_skippable_members();
    }
    Ok(())
}

#[cfg(test)]
pub(crate) use passes::run_ir;
