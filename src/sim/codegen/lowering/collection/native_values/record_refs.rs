//! Native record `ref` formals bound to declaration-owned records (SIM-008).
//!
//! A record without a value address binds a `ref` formal by calling a
//! specialization of the subroutine that names its leaves directly
//! ([`IrCallArg::NativeRefBound`]); there is one per subroutine, instance and set
//! of bound records (SV 13.5.2). Array elements and subroutine-record members
//! have no stable address and lower through [`IrElementRef`]. A run-time-selected
//! element lowers once per element under a decision tree, bounded by
//! `NATIVE_RECORD_SELECT_LIMIT`. A formal that no index selects stops the run
//! ([`IrElementRef::stop_unselected`]).

use super::*;
use crate::sim::ir::{
    IrElementRef, IrElementRefKind, IrElementRoot, IrElementStep, IrRefStop, IrValueSlot,
};

/// How a call selects its implementation, which decides how record `ref`
/// actuals can reach it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::sim::codegen::lowering) enum RecordRefDispatch {
    /// The callee itself: a subroutine, or a method called non-virtually.
    Direct,
    /// A class method's virtual slot.
    Virtual,
    /// A virtual-interface method.
    Interface,
}

/// Whether two record types are the same nominal type, as the frontend
/// already requires of a `ref` actual (SV 6.22.1); a mismatch here means the
/// selection resolved to other storage than the actual names.
fn same_record_type(left: &TypeDescriptor, right: &TypeDescriptor) -> bool {
    let (TypeShape::Aggregate(left_layout), TypeShape::Aggregate(right_layout)) =
        (&left.shape, &right.shape)
    else {
        return false;
    };
    let same_identity = match (&left_layout.type_identity, &right_layout.type_identity) {
        (Some(left), Some(right)) => left == right,
        (None, None) => left.id == right.id,
        _ => false,
    };
    same_identity
        && left_layout.kind == right_layout.kind
        && left_layout.members.len() == right_layout.members.len()
        && left_layout
            .members
            .iter()
            .zip(&right_layout.members)
            .all(|(left, right)| left.name == right.name)
}

/// Native storage selected for a `ref` actual: its root, the selections
/// below it and the type there.
struct NativePlace {
    root: IrElementRoot,
    steps: Vec<IrElementStep>,
    descriptor: TypeDescriptor,
}

impl NativePlace {
    /// Step down one record member.
    fn member(mut self, name: &str) -> Option<Self> {
        let TypeShape::Aggregate(layout) = &self.descriptor.shape else {
            return None;
        };
        if layout.kind == AggregateKind::TaggedUnion {
            return None;
        }
        let index = layout
            .members
            .iter()
            .position(|member| member.name == name)?;
        let descriptor = layout.members[index].descriptor.clone();
        self.steps
            .push(IrElementStep::Item(u32::try_from(index).ok()?));
        self.descriptor = descriptor;
        Some(self)
    }
}

impl Codegen<'_> {
    /// The native storage `node` selects: a record element of a container,
    /// a native value, or a member or member-array element below either.
    /// Selections are evaluated once, now. `None` for other actuals, and for
    /// selections that cross a container member (only its element holds it,
    /// see `native_call_argument`).
    fn native_place(&mut self, path: &str, node: NodeId) -> Result<Option<NativePlace>, String> {
        let node = self.p30_unwrap_cast(node);
        if let Some(selection) = self.record_element_of(node) {
            let Some(descriptor) =
                self.container_element_descriptor(selection.container, selection.depth())
            else {
                return Ok(None);
            };
            let IrValueSlot::Element { mut indices, key } =
                self.lower_element_slot(path, &selection)?
            else {
                unreachable!("element selections lower to element slots");
            };
            if indices.len() > 1 {
                return Ok(None);
            }
            return Ok(Some(NativePlace {
                root: IrElementRoot::Element {
                    container: selection.container,
                    index: indices.pop(),
                    key,
                },
                steps: Vec::new(),
                descriptor,
            }));
        }
        if let Ok(Some((value, prefix))) = self.native_path_of(node) {
            return Ok(self.native_value_place(value, &prefix));
        }
        match self.kind(node) {
            NodeKind::Expr(ExprKind::HierPath { parts, refs }) => {
                let Some(Some(first)) = refs.first().copied() else {
                    return Ok(None);
                };
                if !matches!(
                    self.kind(first),
                    NodeKind::Expr(ExprKind::ArraySelect { .. } | ExprKind::BitSelect { .. })
                ) {
                    return Ok(None);
                }
                let Some(mut place) = self.native_place(path, first)? else {
                    return Ok(None);
                };
                for part in parts.iter().skip(1).filter(|part| !part.is_empty()) {
                    let Some(next) = place.member(part) else {
                        return Ok(None);
                    };
                    place = next;
                }
                Ok(Some(place))
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                let place = match self.db.array_select_path(node) {
                    Some((owner, members)) => {
                        let owner_place = if let Some(value) = self.native_roots.get(&owner) {
                            self.native_value_place(*value, &[])
                        } else {
                            self.native_place(path, owner)?
                        };
                        let Some(mut place) = owner_place else {
                            return Ok(None);
                        };
                        for member in members {
                            let Some(next) = place.member(member) else {
                                return Ok(None);
                            };
                            place = next;
                        }
                        Some(place)
                    }
                    None => self.native_place(path, *base)?,
                };
                match place {
                    Some(place) => self.native_place_index(path, place, indices),
                    None => Ok(None),
                }
            }
            NodeKind::Expr(ExprKind::BitSelect { base, index }) => {
                match self.native_place(path, *base)? {
                    Some(place) => self.native_place_index(path, place, &[*index]),
                    None => Ok(None),
                }
            }
            _ => Ok(None),
        }
    }

    /// The place of a constant path below a native value root.
    fn native_value_place(
        &self,
        value: usize,
        prefix: &[AggregatePathPart],
    ) -> Option<NativePlace> {
        let descriptor = self.native_layout_of_value(value).ok()?.descriptor.clone();
        let mut place = NativePlace {
            root: IrElementRoot::Value(value),
            steps: Vec::new(),
            descriptor,
        };
        let mut parts = prefix.iter().peekable();
        while let Some(part) = parts.next() {
            place = match part {
                AggregatePathPart::Member(name) => place.member(name)?,
                AggregatePathPart::Index(index) => {
                    let TypeShape::FixedArray {
                        dimensions,
                        element,
                    } = &place.descriptor.shape
                    else {
                        return None;
                    };
                    let mut position = 0i64;
                    let mut declared = *index;
                    for (slot, (left, right)) in dimensions.iter().enumerate() {
                        let extent = i64::from(*left).abs_diff(i64::from(*right)) + 1;
                        let offset = if left <= right {
                            i64::from(declared) - i64::from(*left)
                        } else {
                            i64::from(*left) - i64::from(declared)
                        };
                        position = position * i64::try_from(extent).ok()? + offset;
                        if slot + 1 < dimensions.len() {
                            match parts.next()? {
                                AggregatePathPart::Index(next) => declared = *next,
                                AggregatePathPart::Member(_) => return None,
                            }
                        }
                    }
                    let element = element.as_ref().clone();
                    place
                        .steps
                        .push(IrElementStep::Item(u32::try_from(position).ok()?));
                    place.descriptor = element;
                    place
                }
            };
        }
        Some(place)
    }

    /// Step into a member array by its declared indices, all of them at once:
    /// a member array is one flat run of items.
    fn native_place_index(
        &mut self,
        path: &str,
        mut place: NativePlace,
        indices: &[NodeId],
    ) -> Result<Option<NativePlace>, String> {
        let TypeShape::FixedArray {
            dimensions,
            element,
        } = &place.descriptor.shape
        else {
            return Ok(None);
        };
        if dimensions.len() != indices.len() {
            return Ok(None);
        }
        let dimensions = dimensions.clone();
        let element = element.as_ref().clone();
        let position = self.lower_view_position(path, &dimensions, indices)?;
        place.steps.push(IrElementStep::Position(position));
        place.descriptor = element;
        Ok(Some(place))
    }

    /// A queue or dynamic-array member below a member array that a native
    /// value holds in one slot of its own (at least
    /// [`crate::sim::ir::LLG_RECORD_COLUMN_MIN_CELLS`] cells) is a nested
    /// slot, which a statement binds to an alias in place
    /// (`value_slot_member`). Reject, at the selection, the uses of it in the
    /// expressions of statement `statement` that no such alias serves: the
    /// target of a timing-controlled assignment (stored when the delay
    /// ends), the whole array returned, the `ref` actual of a task (which
    /// may wait while it changes the array), a selection the alias cannot
    /// locate, and an element holding such a member anywhere but as the
    /// actual of a `ref` formal (`IrRefCompanion::Mirror`), a whole
    /// assignment operand or a value read from a copy
    /// (`copied_value_read`).
    pub(in crate::sim::codegen::lowering) fn reject_slot_container_members(
        &self,
        path: &str,
        statement: NodeId,
    ) -> Result<(), String> {
        // Without native roots no expression selects a native value.
        if self.native_roots.is_empty() && self.receiver_native_values.is_empty() {
            return Ok(());
        }
        let (timed_target, returned) = match self.kind(statement) {
            NodeKind::Stmt(StmtKind::Assign { delay: Some(_), .. }) => {
                (self.node(statement).children.first().copied(), None)
            }
            NodeKind::Stmt(StmtKind::Return { value }) => (None, *value),
            _ => (None, None),
        };
        let mut pending = if matches!(self.kind(statement), NodeKind::Stmt(_)) {
            self.node(statement)
                .children
                .iter()
                .map(|child| (*child, statement, Some(*child) == timed_target))
                .collect::<Vec<_>>()
        } else {
            vec![(statement, statement, false)]
        };
        while let Some((node, parent, target)) = pending.pop() {
            // Nested statements check their own expressions.
            if matches!(self.kind(node), NodeKind::Stmt(_)) {
                continue;
            }
            let children = |node: NodeId| {
                self.node(node)
                    .children
                    .iter()
                    .map(move |child| (*child, node, target))
            };
            // A selection is checked whole: its base is no use of its own.
            let Ok(Some((value, selection))) = self.native_path_of(node) else {
                pending.extend(children(node));
                continue;
            };
            let use_of = match self.slot_container_select(value, &selection) {
                Some(SlotSelect::Container) => {
                    if target {
                        Some("as the target of a timing-controlled assignment is not supported")
                    } else if returned == Some(node) {
                        Some("as a returned value is not supported")
                    } else if self.task_ref_actual(node) {
                        Some("as the `ref` actual of a task is not supported")
                    } else if self.value_slot_member(node).is_none() {
                        Some("is not supported in this selection")
                    } else {
                        None
                    }
                }
                // The select's path child names the array.
                Some(SlotSelect::Below) => {
                    pending.extend(children(node));
                    None
                }
                Some(SlotSelect::Holder)
                    if !self.ref_actual_of(parent, node)
                        && !self.whole_assignment_operand(statement, node)
                        && !self.copied_value_read(parent, node) =>
                {
                    Some("is supported only through a `ref` formal bound to the element, as a whole operand of an assignment without a blocking timing control or of `==`, `!=`, `===` or `!==`, or as a value an immediate display or string-format task prints")
                }
                Some(SlotSelect::Holder) | None => None,
            };
            if let Some(use_of) = use_of {
                return Err(crate::sim::codegen::error::located(
                    &self.source_location(node),
                    format!(
                        "a queue or dynamic-array member below an element of a record member array of {} or more cells in `{}` {use_of} (SIM-008)",
                        crate::sim::ir::LLG_RECORD_COLUMN_MIN_CELLS,
                        self.source_path(path)
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Whether `node` is the whole target or source of `statement`, a plain
    /// assignment without timing control or a nonblocking one: the transfer
    /// moves each array nested in the element by its item path
    /// (`NativeEndpointLeaf::Nested`), a queued one when it commits.
    fn whole_assignment_operand(&self, statement: NodeId, node: NodeId) -> bool {
        matches!(
            self.kind(statement),
            NodeKind::Stmt(StmtKind::Assign {
                blocking,
                delay,
                op: Operation::Assignment,
            }) if delay.is_none() || !blocking
        ) && self.node(statement).children[..]
            .iter()
            .take(2)
            .any(|operand| self.p30_unwrap_cast(*operand) == node)
    }

    /// Whether `node` is read only as a value its expression copies first
    /// (`record_leaf_reads`): an operand of `parent`, an equality operator,
    /// or an argument of `parent`, a task that formats its arguments at
    /// once. Each array nested in the element is copied then.
    fn copied_value_read(&self, parent: NodeId, node: NodeId) -> bool {
        use crate::sim::codegen::lowering::statements::{
            immediate_output_task, string_format_task,
        };
        match self.kind(parent) {
            NodeKind::Expr(ExprKind::Operation { op, operands, .. }) => {
                matches!(
                    op,
                    Operation::Equal
                        | Operation::NotEqual
                        | Operation::CaseEqual
                        | Operation::CaseNotEqual
                ) && operands
                    .iter()
                    .any(|operand| self.p30_unwrap_cast(*operand) == node)
            }
            NodeKind::SysCall { name } => {
                (immediate_output_task(name) || string_format_task(name))
                    && self.node(parent).children.contains(&node)
            }
            _ => false,
        }
    }

    /// Whether `actual` is the actual of a `ref` formal of call `call`.
    fn ref_actual_of(&self, call: NodeId, actual: NodeId) -> bool {
        let NodeKind::FuncCall {
            callee: Some(callee),
            ..
        } = self.kind(call)
        else {
            return false;
        };
        let Some(position) = self
            .node(call)
            .children
            .iter()
            .position(|arg| *arg == actual)
        else {
            return false;
        };
        self.node(*callee)
            .children
            .iter()
            .filter(|formal| matches!(self.kind(**formal), NodeKind::FuncArg { .. }))
            .nth(position)
            .is_some_and(|formal| {
                matches!(
                    self.kind(*formal),
                    NodeKind::FuncArg {
                        direction: DbDirection::Ref,
                        ..
                    }
                )
            })
    }

    /// Whether `path` of native value `value` names an array nested in a
    /// cell of a member array the value holds in one item, or selects inside
    /// one: no record value, a staged alias (`value_slot_member`).
    pub(in crate::sim::codegen::lowering) fn selects_slot_array(
        &self,
        value: usize,
        path: &[AggregatePathPart],
    ) -> bool {
        matches!(
            self.slot_container_select(value, path),
            Some(SlotSelect::Container | SlotSelect::Below)
        )
    }

    /// What `path` of native value `value` selects below a member array the
    /// value holds in its own slot, whose element type has container
    /// members: the container member itself (or a selection below it), or a
    /// value holding one.
    fn slot_container_select(
        &self,
        value: usize,
        path: &[AggregatePathPart],
    ) -> Option<SlotSelect> {
        let layout = self.native_layout_of_value(value).ok()?;
        let leaf = layout
            .fixed
            .iter()
            .find(|leaf| path.len() > leaf.path.len() && path.starts_with(&leaf.path))?;
        if !holds_container(&leaf.element) {
            return None;
        }
        let mut prefix = leaf.path.clone();
        for part in &path[leaf.path.len()..] {
            prefix.push(part.clone());
            let descriptor = Self::descriptor_at_path(&layout.descriptor, &prefix)?;
            if matches!(descriptor.shape, TypeShape::Container { .. }) {
                return Some(if prefix.len() == path.len() {
                    SlotSelect::Container
                } else {
                    SlotSelect::Below
                });
            }
        }
        let descriptor = Self::descriptor_at_path(&layout.descriptor, path)?;
        let scalar = match &descriptor.shape {
            TypeShape::Aggregate(aggregate) => matches!(
                aggregate.kind,
                AggregateKind::PackedStruct | AggregateKind::PackedUnion
            ),
            TypeShape::FixedArray { .. } | TypeShape::Container { .. } => false,
            _ => true,
        };
        (!scalar).then_some(SlotSelect::Holder)
    }

    /// Whether `actual` of native record `ref` formal `formal` is a member or
    /// element of a subroutine record and the formal's type has queue or
    /// dynamic-array members. The formal then takes the record's companion
    /// containers, whose changes no marker of the reference follows.
    pub(in crate::sim::codegen::lowering) fn subroutine_record_container_member(
        &mut self,
        path: &str,
        formal: NodeId,
        actual: NodeId,
    ) -> Result<bool, String> {
        if !self.is_ref_formal(formal)
            || self
                .native_layouts
                .get(&formal)
                .is_none_or(|layout| layout.containers.is_empty())
            || self.record_ref_binding(formal, actual).is_some()
        {
            return Ok(false);
        }
        Ok(self.native_place(path, actual)?.is_some_and(|place| {
            matches!(place.root, IrElementRoot::Value(_)) && !place.steps.is_empty()
        }))
    }

    /// The call operand binding `node`, a native record element or a member
    /// or member-array element of a native record, to a `ref` formal of
    /// `kind`. A whole value root has an address of its own.
    pub(in crate::sim::codegen::lowering) fn member_ref(
        &mut self,
        path: &str,
        node: NodeId,
        kind: IrElementRefKind,
        const_ref: bool,
    ) -> Result<Option<IrCallArg>, String> {
        let Some(place) = self.native_place(path, node)? else {
            return self.module_leaf_ref(path, node, kind, const_ref);
        };
        if matches!(place.root, IrElementRoot::Value(_)) && place.steps.is_empty() {
            return Ok(None);
        }
        if let IrElementRoot::Value(value) = place.root {
            self.ref_rooted_values.insert(value);
        }
        let selects_kind = matches!(
            (&place.descriptor.shape, kind),
            (TypeShape::Aggregate(_), IrElementRefKind::Record)
                | (TypeShape::String, IrElementRefKind::String)
                | (TypeShape::Opaque { .. }, IrElementRefKind::Handle)
                | (
                    TypeShape::PackedAtom { .. },
                    IrElementRefKind::Packed { .. }
                )
        ) || matches!(
            (&place.descriptor.shape, kind),
            (TypeShape::Real { shortreal: leaf }, IrElementRefKind::Real { shortreal })
                if *leaf == shortreal
        );
        if !selects_kind {
            return Ok(None);
        }
        // A record element that no index selects (of a member array, a fixed
        // array, a queue or a dynamic array) has no leaf form to stop at
        // (`lower_per_record_element`); with index checks on, the call stops
        // at the reference instead, as at fewer cells.
        let unselectable = match place.root {
            IrElementRoot::Element { .. } => true,
            // A subroutine record selects no element only below a run-time
            // position in a member array.
            IrElementRoot::Value(_) => place
                .steps
                .iter()
                .any(|step| matches!(step, IrElementStep::Position(_))),
            IrElementRoot::Leaves { .. } => false,
        };
        let stop_unselected =
            (kind == IrElementRefKind::Record && unselectable).then(|| IrRefStop {
                scope: path.to_owned(),
                location: self.source_location(self.record_ref_call_site.unwrap_or(node)),
                waited: false,
            });
        Ok(Some(IrCallArg::ElementRef(Box::new(IrElementRef {
            root: place.root,
            steps: place.steps,
            kind,
            const_ref,
            companions: Vec::new(),
            stop_unselected,
            observed: false,
        }))))
    }

    /// The record a native record `ref` formal binds to when `actual` names
    /// declaration-owned record storage of the formal's type. `None` for a
    /// subroutine record (passed by address) and for actuals without static
    /// storage, such as container elements or run-time-indexed members.
    pub(in crate::sim::codegen::lowering) fn record_ref_binding(
        &self,
        formal: NodeId,
        actual: NodeId,
    ) -> Option<RecordRefBinding> {
        if !self.is_ref_formal(formal) {
            return None;
        }
        if self.record_ref_cell(formal, actual) {
            return Some(RecordRefBinding {
                formal,
                root: formal,
                prefix: Vec::new(),
                cell: true,
            });
        }
        // A column formal with native members has no native layout: its
        // columns would alias through addresses, its native value cannot.
        // Nor can a wait follow an address, so a waited formal binds too.
        let columns = self.record_formal_native(formal).is_some()
            || (self.record_declaration(formal) && self.record_ref_waited(formal));
        let descriptor = if columns {
            &self.activation_records.get(&formal)?.descriptor
        } else {
            &self.native_layouts.get(&formal)?.descriptor
        };
        let source = self.p30_unwrap_cast(actual);
        let (root, prefix) = match self.record_ref_pins.get(&source) {
            Some(RecordRefPin::Element { root, prefix }) => (*root, prefix.clone()),
            Some(RecordRefPin::Default(_)) => return None,
            None if matches!(self.native_path_of(source), Ok(None)) => {
                let selection = self.resolve_unpacked_aggregate(source)?;
                if selection.storage.columns != columns
                    || !same_record_type(descriptor, &selection.descriptor)
                {
                    return None;
                }
                (selection.root, selection.prefix)
            }
            None => return None,
        };
        // A formal that is itself bound forwards the record it names.
        let (root, prefix) = match self.record_ref_aliases.get(&root) {
            Some(alias) => (
                alias.root,
                alias.prefix.iter().cloned().chain(prefix).collect(),
            ),
            None => (root, prefix),
        };
        Some(RecordRefBinding {
            formal,
            root,
            prefix,
            cell: false,
        })
    }

    /// Whether the task owning column-form `ref` formal `formal` waits on it.
    fn record_ref_waited(&self, formal: NodeId) -> bool {
        let Some(task) = self.enclosing_func_task(formal) else {
            return false;
        };
        let inst = self.callable_environment(task).unwrap_or(task);
        let Some(position) = self
            .func_formals(task)
            .iter()
            .position(|(declared, _)| *declared == formal)
        else {
            return false;
        };
        self.call_shape(task, inst).static_refs.contains(&position)
    }

    /// Whether `actual` of a `ref` formal of the column form has no columns
    /// to hand over: one record image inside a column cell or a fixed array,
    /// or a formal already holding such an image.
    fn record_ref_cell(&self, formal: NodeId, actual: NodeId) -> bool {
        let source = self.p30_unwrap_cast(actual);
        self.activation_records.contains_key(&formal)
            && self.column_record_storage(source).is_none()
            && !self.record_ref_pins.contains_key(&source)
    }

    /// The reference to the image a [`RecordRefBinding::cell`] formal takes;
    /// `actual` is evaluated once, at the call. A record with no packed image
    /// is an element holding native members, reached by its address.
    pub(in crate::sim::codegen::lowering) fn record_ref_cell_argument(
        &mut self,
        path: &str,
        formal: NodeId,
        actual: NodeId,
    ) -> Result<IrCallArg, String> {
        let Some(width) = self.fixed_value_width(formal) else {
            let layout = self.record_ref_native(formal)?;
            if let Ok(Some((value, prefix))) = self.native_path_of(self.p30_unwrap_cast(actual)) {
                if prefix.is_empty() {
                    return Ok(IrCallArg::NativeValue(value));
                }
            }
            return self.native_ref_operand(path, formal, &layout, actual);
        };
        let descriptor = self
            .query_descriptor(formal)
            .ok_or("record `ref` formal has no type")?;
        let (signed, two_state) = (descriptor.info.signed, self.db.is_two_state_type(formal));
        let (const_ref, ref_static) = match self.kind(formal) {
            NodeKind::FuncArg {
                const_ref,
                ref_static,
                ..
            } => (*const_ref, *ref_static),
            _ => (false, false),
        };
        self.lower_ref_arg(
            path,
            &BoundArg {
                width,
                signed,
                two_state,
                real: false,
                shortreal: false,
                string: false,
                expr: actual,
                is_default: false,
                is_event: false,
            },
            const_ref,
            ref_static,
        )
    }

    /// The native layout of a column-form formal bound to an element holding
    /// native members.
    fn record_ref_native(&mut self, formal: NodeId) -> Result<NativeLayout, String> {
        if let Some(layout) = self.record_ref_native_layouts.get(&formal) {
            return Ok(layout.clone());
        }
        self.record_ref_natives.insert(formal);
        let layout = self.native_layout(formal);
        self.record_ref_natives.remove(&formal);
        self.native_layouts.remove(&formal);
        let layout = layout?.ok_or_else(|| {
            format!(
                "record `ref` formal `{}` has neither a packed image nor a native layout",
                self.node(formal).name
            )
        })?;
        self.record_ref_native_layouts
            .insert(formal, layout.clone());
        Ok(layout)
    }

    /// The activation value of a native-bound cell formal in one instance.
    pub(in crate::sim::codegen::lowering) fn record_ref_native_value(
        &mut self,
        inst: NodeId,
        formal: NodeId,
    ) -> Result<usize, String> {
        let layout = self.record_ref_native(formal)?;
        self.native_layouts.insert(formal, layout);
        self.record_ref_natives.insert(formal);
        let value = self.native_storage_for(inst, formal, true);
        self.record_ref_natives.remove(&formal);
        self.native_layouts.remove(&formal);
        let value = value?.ok_or("record `ref` formal has no native storage")?;
        self.native_value_layouts.insert(value, formal);
        Ok(value)
    }

    /// Record bindings of every native record `ref` formal of one call.
    pub(in crate::sim::codegen::lowering) fn record_ref_bindings(
        &self,
        formals: &[(NodeId, bool)],
        bound: &[BoundArg],
    ) -> Vec<RecordRefBinding> {
        formals
            .iter()
            .zip(bound)
            .filter_map(|((formal, _), argument)| self.record_ref_binding(*formal, argument.expr))
            .collect()
    }

    /// The model function a call of `function` reaches: `template`, or the
    /// specialization binding its record `ref` actuals. A specialization
    /// keeps its method's receiver; a virtual call (`dispatch`) reaches the
    /// family of `record_ref_family`. A virtual-interface call with bindings
    /// takes `record_ref_interface_method` instead.
    pub(in crate::sim::codegen::lowering) fn record_ref_callee(
        &mut self,
        function: NodeId,
        inst: NodeId,
        formals: &[(NodeId, bool)],
        bound: &[BoundArg],
        template: usize,
        dispatch: RecordRefDispatch,
    ) -> Result<usize, String> {
        let records = self.record_ref_bindings(formals, bound);
        if records.is_empty() {
            // An open-array DPI import calls the specialization for its
            // actuals; every other callee is the template itself.
            return self.dpi_open_callee(template, formals, bound);
        }
        if dispatch == RecordRefDispatch::Virtual {
            let watched = if self.any_override_waits_on_record_ref(function, inst) {
                let every = self.native_record_formals(formals);
                self.unbound_record_formals(formals, &every, &records)
            } else {
                Vec::new()
            };
            return self.record_ref_family(function, records, watched);
        }
        let shape = self.call_shape(function, inst);
        let watched = self.unbound_record_formals(formals, &shape.static_refs, &records);
        self.task_specialization_watching(function, inst, Vec::new(), records, watched)
    }

    /// How the call node `call` reaches its method.
    pub(in crate::sim::codegen::lowering) fn record_ref_dispatch(
        &self,
        call: NodeId,
        virtual_interface: bool,
    ) -> RecordRefDispatch {
        if virtual_interface {
            RecordRefDispatch::Interface
        } else if self.class_method_virtual_dispatch(call) {
            RecordRefDispatch::Virtual
        } else {
            RecordRefDispatch::Direct
        }
    }

    /// A dispatch entry of virtual-interface method `method` for one set of
    /// record bindings: a new method of the descriptor whose implementations
    /// are each instance's specialization, so the ordinary dispatchers serve
    /// the call and code grows with distinct actuals. Returns the method and
    /// its representative function. Instances name their own formals, so a
    /// binding carries over by formal position. The formals at `watched` stay
    /// native record `ref` formals and take their element's change marker
    /// (see `task_specialization_watching`).
    pub(in crate::sim::codegen::lowering) fn record_ref_interface_method(
        &mut self,
        interface: usize,
        method: usize,
        function: NodeId,
        records: &[RecordRefBinding],
        watched: Vec<usize>,
    ) -> Result<(usize, usize), String> {
        let positions = self.record_ref_positions(function, records)?;
        let key = (interface, method, positions.clone(), watched.clone());
        if let Some(entry) = self.record_ref_interface_methods.get(&key) {
            return Ok(*entry);
        }
        let entry = self.model.virtual_interfaces[interface].methods[method].clone();
        let mut implementations = Vec::with_capacity(entry.instances.len());
        let mut representative = None;
        for implementation in &entry.instances {
            let Some(implementation) = *implementation else {
                implementations.push(None);
                continue;
            };
            let (&concrete, _) = self
                .func_meta
                .iter()
                .find(|(_, meta)| meta.ir == implementation)
                .ok_or_else(|| {
                    format!(
                        "virtual interface method `{}` has no function metadata",
                        entry.name
                    )
                })?;
            let inst = self.callable_environment(concrete).ok_or_else(|| {
                format!(
                    "virtual interface method `{}` has no concrete interface environment",
                    entry.name
                )
            })?;
            let bindings = self.record_ref_rebind(concrete, &positions)?;
            let index = self.task_specialization_watching(
                concrete,
                inst,
                Vec::new(),
                bindings,
                watched.clone(),
            )?;
            if implementation == entry.function {
                representative = Some(index);
            }
            implementations.push(Some(index));
        }
        let representative = representative.ok_or_else(|| {
            format!(
                "virtual interface method `{}` has no representative implementation",
                entry.name
            )
        })?;
        let descriptor = &mut self.model.virtual_interfaces[interface];
        let bound = descriptor.methods.len();
        for (instance, implementation) in descriptor.instances.iter_mut().zip(&implementations) {
            instance.methods.push(*implementation);
        }
        descriptor
            .methods
            .push(crate::sim::ir::IrVirtualInterfaceMethod {
                name: entry.name,
                function: representative,
                instances: implementations,
            });
        self.record_ref_interface_methods
            .insert(key, (bound, representative));
        Ok((bound, representative))
    }

    /// The formal position, record and prefix of each binding of a call of
    /// `function`.
    fn record_ref_positions(
        &self,
        function: NodeId,
        records: &[RecordRefBinding],
    ) -> Result<RecordRefPositions, String> {
        let formals = self.func_formals(function);
        records
            .iter()
            .map(|binding| {
                let position = formals
                    .iter()
                    .position(|(formal, _)| *formal == binding.formal)
                    .ok_or_else(|| {
                        format!(
                            "record `ref` formal `{}` is not a formal of `{}`",
                            self.node(binding.formal).name,
                            self.node(function).name
                        )
                    })?;
                Ok((position, binding.root, binding.prefix.clone(), binding.cell))
            })
            .collect()
    }

    /// `positions` as bindings of the formals of `function`.
    fn record_ref_rebind(
        &self,
        function: NodeId,
        positions: &RecordRefPositions,
    ) -> Result<Vec<RecordRefBinding>, String> {
        let formals = self.func_formals(function);
        positions
            .iter()
            .map(|(position, root, prefix, cell)| {
                let (formal, _) = formals.get(*position).ok_or_else(|| {
                    format!(
                        "override `{}` has no formal {position}",
                        self.node(function).name
                    )
                })?;
                Ok(RecordRefBinding {
                    formal: *formal,
                    root: if *cell { *formal } else { *root },
                    prefix: prefix.clone(),
                    cell: *cell,
                })
            })
            .collect()
    }

    /// A specialization of every override of a virtual method for one set
    /// of record bindings, joined by a fresh virtual slot, so that a call
    /// dispatches on the receiver exactly as the unbound family does and
    /// code grows with distinct actuals. Overrides name their own formals,
    /// so a binding carries over by formal position, and so do the formals
    /// at `watched`, which keep their native values and take a marker.
    pub(in crate::sim::codegen::lowering) fn record_ref_family(
        &mut self,
        function: NodeId,
        records: Vec<RecordRefBinding>,
        watched: Vec<usize>,
    ) -> Result<usize, String> {
        let slot = *self
            .method_virtual_slots
            .get(&function)
            .ok_or_else(|| format!("method `{}` has no virtual slot", self.node(function).name))?;
        let positions = self.record_ref_positions(function, &records)?;
        let key = (slot, positions.clone(), watched.clone());
        if let Some(family) = self.record_ref_families.get(&key) {
            if let Some(index) = family.get(&function) {
                return Ok(*index);
            }
        }
        let family_slot = self.next_virtual_slot;
        self.next_virtual_slot += 1;
        let mut family = HashMap::new();
        for member in 0..self.virtual_family(function).len() {
            let (method, class) = self.virtual_family(function)[member];
            if !self.func_meta.contains_key(&method) {
                continue;
            }
            let bindings = self.record_ref_rebind(method, &positions)?;
            let index = self.task_specialization_watching(
                method,
                class,
                Vec::new(),
                bindings,
                watched.clone(),
            )?;
            self.model.funcs[index].virtual_slot = Some(family_slot);
            family.insert(method, index);
        }
        let index = family.get(&function).copied().ok_or_else(|| {
            format!(
                "virtual method `{}` is outside its slot's classes",
                self.node(function).name
            )
        })?;
        self.record_ref_families.insert(key, family);
        Ok(index)
    }

    /// Resolve the bound formals of the specialization being lowered to
    /// their records' leaves instead of their (unused) native values.
    pub(in crate::sim::codegen::lowering) fn bind_record_refs(
        &mut self,
        records: &[RecordRefBinding],
        inst: NodeId,
    ) -> Result<(), String> {
        for binding in records {
            if binding.cell {
                // The body sees an ordinary `ref` of the record image, or of
                // a native element.
                if let Some(value) = self.activation_records.remove(&binding.formal) {
                    self.record_ref_cells.insert(binding.formal, value);
                }
                if self.fixed_value_width(binding.formal).is_none() {
                    let value = self.record_ref_native_value(inst, binding.formal)?;
                    let layout = self.record_ref_native(binding.formal)?;
                    self.native_layouts.insert(binding.formal, layout);
                    self.native_roots.insert(binding.formal, value);
                }
                continue;
            }
            let view = self.record_ref_view(binding)?;
            self.native_roots.remove(&binding.formal);
            self.insert_aggregate(binding.formal, view);
            self.record_ref_aliases
                .insert(binding.formal, binding.clone());
        }
        Ok(())
    }

    pub(in crate::sim::codegen::lowering) fn unbind_record_refs(
        &mut self,
        records: &[RecordRefBinding],
    ) {
        for binding in records {
            if binding.cell {
                if let Some(value) = self.record_ref_cells.remove(&binding.formal) {
                    self.activation_records.insert(binding.formal, value);
                }
                self.native_layouts.remove(&binding.formal);
                continue;
            }
            self.remove_aggregate(binding.formal);
            self.record_ref_aliases.remove(&binding.formal);
        }
    }

    /// The leaf storage below a binding's prefix, with paths relative to it.
    fn record_ref_view(&self, binding: &RecordRefBinding) -> Result<UnpackedAggregateInfo, String> {
        let storage = self.unpacked_aggregates.get(&binding.root).ok_or_else(|| {
            format!(
                "record `{}` bound to `ref` formal `{}` has no leaf storage",
                self.node(binding.root).name,
                self.node(binding.formal).name
            )
        })?;
        if binding.prefix.is_empty() {
            return Ok(storage.clone());
        }
        let descriptor = self
            .query_descriptor(binding.root)
            .and_then(|descriptor| Self::descriptor_at_path(descriptor, &binding.prefix));
        let Some(TypeShape::Aggregate(layout)) = descriptor.map(|descriptor| descriptor.shape)
        else {
            return Err(format!(
                "selection bound to `ref` formal `{}` is not a record",
                self.node(binding.formal).name
            ));
        };
        let leaves: Vec<AggregateMemberInfo> = storage
            .leaves
            .iter()
            .filter_map(|leaf| {
                let relative = leaf.path.strip_prefix(binding.prefix.as_slice())?;
                let mut leaf = leaf.clone();
                leaf.path = relative.to_vec();
                Some(leaf)
            })
            .collect();
        let members = layout
            .members
            .iter()
            .map(|member| {
                let path = vec![AggregatePathPart::Member(member.name.clone())];
                leaves
                    .iter()
                    .find(|leaf| leaf.path == path)
                    .cloned()
                    .unwrap_or_else(|| AggregateMemberInfo {
                        member: member.clone(),
                        signal: None,
                        object: None,
                        array: None,
                        container: None,
                        path,
                    })
            })
            .collect();
        Ok(UnpackedAggregateInfo {
            kind: layout.kind,
            type_identity: layout.type_identity,
            columns: false,
            members,
            leaves,
        })
    }
}

/// See [`Codegen::slot_container_select`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotSelect {
    /// The array itself.
    Container,
    /// A selection below the array.
    Below,
    /// A value holding such an array.
    Holder,
}

/// Whether a value of `element` holds a queue, dynamic or associative array.
fn holds_container(element: &crate::sim::ir::IrContainerElement) -> bool {
    use crate::sim::ir::IrContainerElement;
    match element {
        IrContainerElement::Container { .. } => true,
        IrContainerElement::Aggregate { members, .. }
        | IrContainerElement::Union { members, .. } => members
            .iter()
            .any(|member| holds_container(&member.element)),
        IrContainerElement::FixedArray { element, .. } => holds_container(element),
        _ => false,
    }
}
