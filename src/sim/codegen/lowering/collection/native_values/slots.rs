//! Member arrays a native value holds in one slot of its own (at least
//! [`crate::sim::ir::LLG_RECORD_COLUMN_MIN_CELLS`] cells), assigned whole.
//!
//! Such a member array is one fixed-array item of the value, not a set of
//! leaves, so it moves as one container of its cells: from another slot
//! through a temporary, from an unpacked array container directly, and from
//! any other source the container lowering accepts through a temporary.
use super::*;

impl Codegen<'_> {
    /// The member array that native value `value` holds in its own slot and
    /// `node` names whole (`r.big`).
    pub(in crate::sim::codegen) fn native_slot_of(
        &self,
        node: NodeId,
    ) -> Result<Option<(usize, NativeFixedLeaf)>, String> {
        let Some((value, path)) = self.native_path_of(self.p30_unwrap_cast(node))? else {
            return Ok(None);
        };
        let layout = self.native_layout_of_value(value)?;
        Ok(layout
            .fixed
            .iter()
            .find(|leaf| leaf.path == path)
            .map(|leaf| (value, leaf.clone())))
    }

    /// A lexical container holding a copy of the member array that `node`
    /// names whole in the slot of a native value (`%p s.big`), with the
    /// statements that declare and fill it; `None` for other nodes.
    pub(in crate::sim::codegen) fn native_slot_copy(
        &mut self,
        node: NodeId,
    ) -> Result<Option<(usize, Vec<IrStmt>)>, String> {
        let Some((value, slot)) = self.native_slot_of(node)? else {
            return Ok(None);
        };
        let temporary = self.fixed_leaf_temporary(&slot);
        Ok(Some((
            temporary,
            vec![
                IrStmt::Container(Box::new(IrContainerStmt::Declare(temporary))),
                IrStmt::Container(Box::new(IrContainerStmt::ValueItemToContainer {
                    root: IrValueItemRoot::Value(value),
                    items: slot.items,
                    container: temporary,
                })),
            ],
        )))
    }

    /// `r.big = source` (or `<=`) where `lhs` names a member array a native
    /// value holds in its own slot; `None` for other targets.
    pub(super) fn lower_native_slot_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
        op: Operation,
    ) -> Result<Option<IrStmt>, String> {
        let Some((value, slot)) = self.native_slot_of(lhs)? else {
            return Ok(None);
        };
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment of an unpacked array in `{path}` is illegal"
            ));
        }
        let target = NativeEndpointLeaf::Slot(value, Box::new(slot.clone()));
        let cells = super::super::fixed_values::fixed_array_cell_count(&slot.dimensions)?;
        let source = self.p30_unwrap_cast(rhs);
        if let Some((other, leaf)) = self.native_slot_of(source).ok().flatten() {
            if leaf.element.compatible_with(&slot.element)
                && super::super::fixed_values::fixed_array_cell_count(&leaf.dimensions)? == cells
            {
                return self
                    .endpoint_leaf_write(path, &target, LeafValue::Slot(other, leaf), nba)
                    .map(Some);
            }
        }
        if let Some(container) = self.container_of(source).map(|container| container.ir) {
            let storage = &self.model.containers[container];
            if self.is_fixed_view(container)
                && storage.initial_size == Some(cells)
                && storage.element.compatible_with(&slot.element)
            {
                return self
                    .endpoint_leaf_write(path, &target, LeafValue::Container(container), nba)
                    .map(Some);
            }
        }
        // Patterns, conditionals, results and other arrays fill a temporary
        // of the member's shape first.
        let temporary = self.fixed_leaf_temporary(&slot);
        let fill = self.lower_container_into(path, lhs, temporary, rhs)?;
        let write =
            self.endpoint_leaf_write(path, &target, LeafValue::Container(temporary), nba)?;
        Ok(Some(IrStmt::Block(vec![
            IrStmt::Container(Box::new(IrContainerStmt::Declare(temporary))),
            fill,
            write,
        ])))
    }

    /// Store into unpacked array container `dst` the member array a native
    /// value holds in its own slot that `rhs` names whole; `None` for other
    /// sources.
    pub(in crate::sim::codegen) fn native_slot_into_container(
        &mut self,
        path: &str,
        dst: usize,
        rhs: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        let Some((value, slot)) = self.native_slot_of(rhs).ok().flatten() else {
            return Ok(None);
        };
        let storage = &self.model.containers[dst];
        let cells = super::super::fixed_values::fixed_array_cell_count(&slot.dimensions)?;
        if !storage.element.compatible_with(&slot.element)
            || (self.is_fixed_view(dst) && storage.initial_size != Some(cells))
        {
            return Ok(None);
        }
        self.endpoint_leaf_write(
            path,
            &NativeEndpointLeaf::Container(dst),
            LeafValue::Slot(value, slot),
            false,
        )
        .map(Some)
    }
}
