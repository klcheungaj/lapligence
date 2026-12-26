//! Record and fixed-array elements of descriptor-backed containers (SIM-006).
//!
//! A record element stays one runtime value inside its container. Members are
//! read and written in place through element-item accesses whose locator is
//! re-evaluated at every use; whole elements move between a container and any
//! record endpoint through a lexical native temporary of the element type, so
//! module records, native roots, patterns and calls share the SIM-003
//! transfers. Copies are deep except for handles (SV 7.5-7.10, 8.4).
use super::member_select::{SelectRoot, SelectStep};
use super::*;
use crate::sim::ir::{
    IrElementItem, IrElementItemValue, IrInsideArray, IrValueItemRoot, IrValueSlot,
};

/// How one whole element of a container is selected.
#[derive(Clone)]
enum ElementSelector {
    /// Integral indices through nested containers, outermost first.
    Indices(Vec<NodeId>),
    /// Key of a string-indexed associative array.
    Key(NodeId),
}

/// One record or fixed-array element of container storage.
#[derive(Clone)]
pub(in crate::sim::codegen) struct ElementSelection {
    pub(in crate::sim::codegen) container: usize,
    selector: ElementSelector,
}

/// The item positions of `path` below a value of type `element`, which
/// becomes the type reached; `None` when the path crosses a union, selects a
/// row of a multidimensional array or an index outside one.
fn member_items(
    element: &mut IrContainerElement,
    mut path: &[AggregatePathPart],
) -> Option<Vec<u32>> {
    let mut items = Vec::new();
    while !path.is_empty() {
        let mut reached = std::mem::replace(element, IrContainerElement::String);
        let next = match &mut reached {
            // A member of a tagged union needs a check of its tag.
            IrContainerElement::Aggregate { members, .. }
                if members
                    .first()
                    .is_some_and(|member| member.name != NATIVE_TAG_MEMBER) =>
            {
                let AggregatePathPart::Member(name) = &path[0] else {
                    return None;
                };
                let position = members.iter().position(|member| member.name == *name)?;
                items.push(u32::try_from(position).ok()?);
                path = &path[1..];
                &mut members[position].element
            }
            IrContainerElement::FixedArray {
                dimensions,
                element,
            } => {
                let mut flat = 0u64;
                for (slot, (left, right)) in dimensions.iter().enumerate() {
                    let Some(AggregatePathPart::Index(index)) = path.get(slot) else {
                        return None;
                    };
                    let (low, high) = (*left.min(right), *left.max(right));
                    if *index < low || *index > high {
                        return None;
                    }
                    let extent = u64::from(left.abs_diff(*right)) + 1;
                    flat = flat.checked_mul(extent)? + u64::from(index.abs_diff(*left));
                }
                items.push(u32::try_from(flat).ok()?);
                path = &path[dimensions.len()..];
                element
            }
            _ => return None,
        };
        *element = std::mem::replace(next, IrContainerElement::String);
    }
    Some(items)
}

impl ElementSelection {
    /// Whether evaluating the selection changes nothing.
    pub(super) fn side_effect_free(&self, codegen: &Codegen<'_>) -> bool {
        match &self.selector {
            ElementSelector::Indices(indices) => {
                indices.iter().all(|index| codegen.side_effect_free(*index))
            }
            ElementSelector::Key(key) => codegen.side_effect_free(*key),
        }
    }

    pub(super) fn depth(&self) -> usize {
        match &self.selector {
            ElementSelector::Indices(indices) => indices.len(),
            ElementSelector::Key(_) => 1,
        }
    }
}

/// Queue and dynamic-array methods that change their receiver
/// (SV 7.5.1, 7.10.2, 7.12.2).
const MUTATING_CONTAINER_METHODS: &[&str] = &[
    "push_front",
    "push_back",
    "pop_front",
    "pop_back",
    "insert",
    "delete",
    "sort",
    "rsort",
    "reverse",
    "shuffle",
];

/// The statements around staged uses: before and after.
type StagingStatements = (Vec<IrStmt>, Vec<IrStmt>);

/// A value evaluated before its statement's nested array is bound.
#[derive(Clone)]
pub(in crate::sim::codegen) enum HoistedValue {
    Packed(String, u32, bool),
    String(String),
    Handle(String),
    /// A lexical native value of the element's record type.
    Record(usize),
    /// A nested assignment to an unpacked value that already ran: reads of
    /// it read its target (`Codegen::assigned_target`, decision EO-D1).
    Target,
}

/// What a staging walks again once a bound associative array exposes the
/// level below it.
#[derive(Clone, Copy)]
enum StageRoot {
    Statement(NodeId),
    Expression(NodeId),
    Initializer(NodeId),
    /// An element written outside a statement's staging: the copy-out of an
    /// output or inout actual (`stage_copied_element`).
    Target(NodeId),
}

/// One queue or dynamic-array member of a container record element that a
/// statement names, and whether the statement can change it.
struct StagedMember {
    element: NodeId,
    path: Vec<AggregatePathPart>,
    mutated: bool,
    /// The first node naming the member.
    node: NodeId,
    /// A member a run-time index selects, or one nested in a member-array
    /// cell the element holds in one item (`element_member_run_select`), is
    /// its select's own: `path` holds the lowest index of each run-time
    /// dimension.
    run_time: bool,
    /// An array nested in a member-array cell of a native value
    /// (`value_slot_member`), named by `node` (also `element`); `path` is
    /// empty. Its alias is the node's own.
    slot: bool,
}

/// The key suffix of the member a run-time select stages (keyed by the
/// select node, never by an item path).
const RUN_TIME_MEMBER: &str = "#";

/// One queue, dynamic or associative array nested in a container element
/// (`qq[i]`, `sq[k]`) that a statement names whole, and whether the statement
/// can change it.
struct StagedNested {
    nodes: Vec<NodeId>,
    selection: ElementSelection,
    mutated: bool,
    /// The node whose lowering binds it, when an effect of the statement
    /// precedes its use.
    start: Option<NodeId>,
}

fn unstaged_member_error(path: &[AggregatePathPart]) -> String {
    format!(
        "queue or dynamic-array member `{}` of a container record element is only supported in assignment, call and system-task statements and whole-element copies",
        aggregate_path_suffix(path)
    )
}

/// The value of a fresh element-leaf access named `name`.
pub(super) fn element_leaf_value(name: String, ty: IrClassFieldType) -> LeafValue {
    match ty {
        IrClassFieldType::String => LeafValue::String(IrStringExpr::LocalRead(name)),
        IrClassFieldType::Chandle => LeafValue::Chandle(IrChandleExpr::LocalRead(name)),
        IrClassFieldType::Packed { width, signed, .. } => LeafValue::Packed(IrExpr::new(
            IrExprKind::LocalRead(name),
            width,
            signed,
            None,
        )),
        IrClassFieldType::Real { .. } => {
            LeafValue::Real(IrExpr::new(IrExprKind::LocalRead(name), 0, false, None))
        }
    }
}

/// Whether each scalar leaf of a record stands alone: no union shares storage
/// or carries a tag above it.
fn leaf_record(descriptor: &TypeDescriptor) -> bool {
    let TypeShape::Aggregate(layout) = &descriptor.shape else {
        return true;
    };
    match layout.kind {
        AggregateKind::UnpackedStruct => layout
            .members
            .iter()
            .all(|member| leaf_record(&member.descriptor)),
        AggregateKind::PackedStruct | AggregateKind::PackedUnion => true,
        AggregateKind::UnpackedUnion | AggregateKind::TaggedUnion => false,
    }
}

fn record_element(element: &IrContainerElement) -> bool {
    matches!(
        element,
        IrContainerElement::Aggregate { .. } | IrContainerElement::FixedArray { .. }
    )
}

/// The width of the packed image an array cell holds for one row cell of
/// type `cell`: an integral value, or a record or fixed array whose every
/// leaf is integral and has bits of its own (no union), stored with its first
/// item in the leading bits. `None` for any other cell.
fn image_cell_width(cell: &IrContainerElement) -> Option<u32> {
    match cell {
        IrContainerElement::Packed { width, .. } => Some(*width),
        IrContainerElement::Aggregate { .. } | IrContainerElement::FixedArray { .. }
            if cell.is_bit_stream() =>
        {
            cell.fixed_packed_width()
        }
        _ => None,
    }
}

/// Whether a row of `cell` cells moves cell by cell between a fixed-array
/// item and an array variable.
fn row_cell(cell: &IrContainerElement) -> bool {
    matches!(cell, IrContainerElement::Real { .. }) || image_cell_width(cell).is_some()
}

impl Codegen<'_> {
    /// `q[i]`, `q[i][j]` or `a["k"]` naming a whole record element.
    pub(super) fn record_element_of(&self, node: NodeId) -> Option<ElementSelection> {
        if self.model.containers.is_empty() {
            return None;
        }
        let node = self.p30_unwrap_cast(node);
        if let Some((container, key)) = self.associative_string_element(node) {
            return record_element(&self.model.containers[container].element).then_some(
                ElementSelection {
                    container,
                    selector: ElementSelector::Key(key),
                },
            );
        }
        let (container, indices) = self.container_element_path(node)?;
        let element = self.container_element_type(container, indices.len())?;
        record_element(&element).then_some(ElementSelection {
            container,
            selector: ElementSelector::Indices(indices),
        })
    }

    /// Whether `node` names a whole record element of container storage or
    /// removes one from a queue of records.
    pub(in crate::sim::codegen) fn is_container_record(&self, node: NodeId) -> bool {
        self.record_element_of(node).is_some() || self.record_queue_pop(node).is_some()
    }

    /// `da[k][j]`, `aa[s][j]`, `q[k].a[j]` flattened: the frontend imports a
    /// select below a whole record or fixed-array element of container
    /// storage as one select of every index, and keeps the select of the
    /// element itself as a child. Returns that child, its selection and the
    /// indices left below it, outermost first.
    pub(in crate::sim::codegen) fn element_cell_select(
        &self,
        node: NodeId,
    ) -> Option<(NodeId, ElementSelection, Vec<NodeId>)> {
        let NodeKind::Expr(ExprKind::ArraySelect { base, indices }) = self.kind(node) else {
            return None;
        };
        let mut current = node;
        loop {
            let NodeKind::Expr(ExprKind::ArraySelect { indices: inner, .. }) = self.kind(current)
            else {
                return None;
            };
            // Of the indices only the last is a child: the others belong to
            // the selects below.
            let index = inner.last();
            crate::work::count(crate::work::Work::SelectIndices, 1);
            // The element select shares the flattened select's base; a
            // member array below a record element (`q[i].a[j]`) does not.
            let (child, consumed) =
                self.node(current)
                    .children
                    .iter()
                    .find_map(|child| match self.kind(*child) {
                        NodeKind::Expr(ExprKind::ArraySelect {
                            base: child_base,
                            indices,
                        }) if child_base == base && index != Some(child) => {
                            Some((*child, indices.len()))
                        }
                        NodeKind::Expr(ExprKind::BitSelect {
                            base: child_base, ..
                        }) if child_base == base && index != Some(child) => Some((*child, 1)),
                        _ => None,
                    })?;
            if let Some(selection) = self.record_element_of(child) {
                let trailing = indices.get(consumed..)?.to_vec();
                return (!trailing.is_empty()).then_some((child, selection, trailing));
            }
            current = child;
        }
    }

    /// A `pop_front()`/`pop_back()` of a queue of records.
    fn record_queue_pop(&self, node: NodeId) -> Option<(usize, bool)> {
        self.queue_pop_call(self.p30_unwrap_cast(node))
            .filter(|(container, _)| record_element(&self.model.containers[*container].element))
    }

    /// The record type descriptor of a container's element `depth` levels
    /// deep, from the container declaration.
    pub(in crate::sim::codegen::lowering) fn container_element_descriptor(
        &self,
        container: usize,
        depth: usize,
    ) -> Option<TypeDescriptor> {
        let mut typed = container;
        while let Some(like) = self.container_types_like.get(&typed) {
            typed = *like;
        }
        let staged = self.staged_container_types.get(&typed).cloned();
        let declaration = self
            .container_globals
            .unordered()
            .filter(|(_, info)| info.ir == typed)
            .map(|(node, _)| *node)
            .min_by_key(|node| node.index())
            .or_else(|| {
                self.subroutine_containers
                    .unordered()
                    .filter(|(_, ir)| **ir == typed)
                    .map(|((_, node), _)| *node)
                    .min_by_key(|node| node.index())
            });
        let mut descriptor = match staged {
            Some(descriptor) => descriptor,
            None => self.db.type_descriptor(declaration?)?.clone(),
        };
        for level in 0..depth {
            descriptor = match descriptor.shape {
                TypeShape::Container { element, .. } => *element,
                // A one-dimensional fixed array of native elements is a
                // container view of its declaration (SIM-007).
                TypeShape::FixedArray { element, .. } if level == 0 => *element,
                _ => return None,
            };
        }
        Some(descriptor)
    }

    /// Element shape, type descriptor and declaration-order leaves of a
    /// container's record element; container members are listed apart.
    pub(super) fn element_leaves(
        &self,
        container: usize,
        depth: usize,
    ) -> Result<(IrContainerElement, TypeDescriptor, NativeLeaves), String> {
        let name = &self.model.containers[container].c_name;
        let element = self
            .container_element_type(container, depth)
            .ok_or_else(|| format!("container `{name}` has no element at depth {depth}"))?;
        let descriptor = self
            .container_element_descriptor(container, depth)
            .ok_or_else(|| format!("container `{name}` element has no type descriptor"))?;
        validate_native_type(&element, format_args!("container element")).map_err(|error| {
            format!(
                "record elements of container `{}` are not supported: {error}",
                descriptor.name
            )
        })?;
        let leaves = self
            .type_leaves(&element, &descriptor)
            .map_err(|error| format!("{error} (container element `{}`)", descriptor.name))?;
        Ok((element, descriptor, leaves))
    }

    /// The leaves of a native value of type `element` (`descriptor`).
    fn type_leaves(
        &self,
        element: &IrContainerElement,
        descriptor: &TypeDescriptor,
    ) -> Result<NativeLeaves, String> {
        let mut leaves = NativeLeaves {
            columns: self.record_column_layout(descriptor),
            ..NativeLeaves::default()
        };
        collect_native_root_leaves(descriptor, element, &mut leaves)?;
        Ok(leaves)
    }

    /// Scalar leaves of a container's record element.
    fn element_scalar_leaves(
        &self,
        container: usize,
        depth: usize,
    ) -> Result<Vec<NativeLeaf>, String> {
        Ok(self.element_leaves(container, depth)?.2.scalars)
    }

    /// Move every queue or dynamic-array member of `value`, just read from
    /// container storage, from its nested slot into its companion.
    pub(super) fn element_items_to_companions(&self, value: usize) -> Result<Vec<IrStmt>, String> {
        let layout = self.native_layout_of_value(value)?;
        Ok(layout
            .containers
            .iter()
            .zip(&self.model.native_values[value].companions)
            .map(|(leaf, companion)| {
                IrStmt::Container(Box::new(IrContainerStmt::ValueItemToContainer {
                    root: IrValueItemRoot::Value(value),
                    items: leaf.items.clone(),
                    container: *companion,
                }))
            })
            .collect())
    }

    /// Copy every companion container of `value` into its nested slot
    /// before the value is stored into container storage.
    pub(super) fn companions_to_element_items(&self, value: usize) -> Result<Vec<IrStmt>, String> {
        let layout = self.native_layout_of_value(value)?;
        Ok(layout
            .containers
            .iter()
            .zip(&self.model.native_values[value].companions)
            .map(|(leaf, companion)| {
                IrStmt::Container(Box::new(IrContainerStmt::ContainerToValueItem {
                    container: *companion,
                    root: IrValueItemRoot::Value(value),
                    items: leaf.items.clone(),
                }))
            })
            .collect())
    }

    /// A lexical native value of a container's element type for one
    /// transfer at `site`. The caller declares it with `NativeValueDeclare`.
    fn element_temporary(
        &mut self,
        container: usize,
        depth: usize,
        site: NodeId,
    ) -> Result<usize, String> {
        let (element, descriptor, leaves) = self.element_leaves(container, depth)?;
        Ok(self.leaves_temporary(element, descriptor, leaves, site))
    }

    /// A lexical native value of the type of `node`, an unpacked structure
    /// of integral members (which has no native layout of its own: its
    /// variables hold one packed image), for one transfer of a record a
    /// run-time index selects. `None` for other types. The caller declares
    /// it with `NativeValueDeclare`.
    pub(super) fn integral_record_temporary(
        &mut self,
        node: NodeId,
    ) -> Result<Option<usize>, String> {
        let Some(descriptor) = self.query_descriptor(node).cloned() else {
            return Ok(None);
        };
        if !matches!(&descriptor.shape, TypeShape::Aggregate(layout) if layout.kind == AggregateKind::UnpackedStruct)
            || Self::fixed_descriptor_width_bits(&descriptor).is_none()
        {
            return Ok(None);
        }
        let element = lower_container_element(&descriptor)?;
        let leaves = self.type_leaves(&element, &descriptor)?;
        Ok(Some(
            self.leaves_temporary(element, descriptor, leaves, node),
        ))
    }

    /// A lexical native value of type `element` (`descriptor`) with the
    /// leaves `leaves`, for one transfer at `site`. The caller declares it
    /// with `NativeValueDeclare`.
    fn leaves_temporary(
        &mut self,
        element: IrContainerElement,
        descriptor: TypeDescriptor,
        leaves: NativeLeaves,
        site: NodeId,
    ) -> usize {
        let ty = self.native_type_index(element);
        // `site` is an expression, never a declaration that native storage
        // collection could mistake for a record variable.
        // Queue and dynamic-array members travel in companion containers,
        // like a native record's (`element_items_to_companions`).
        let layout = NativeLayout {
            ty,
            descriptor,
            leaves: leaves.scalars,
            containers: leaves.containers,
            fixed: leaves.fixed,
        };
        let companions = self.native_companions(&layout, true);
        self.native_layouts.insert(site, layout);
        let index = self.model.native_values.len();
        self.model.native_values.push(IrNativeValue {
            c_name: format!("S_llg_native_{index}"),
            ty,
            activation: true,
            companions,
            class_field: None,
            receiver: None,
            marker: false,
            ref_rooted: false,
        });
        self.native_value_layouts.insert(index, site);
        index
    }

    pub(super) fn lower_element_slot(
        &mut self,
        path: &str,
        selection: &ElementSelection,
    ) -> Result<IrValueSlot, String> {
        if let Some(slot) = &self.element_nba_target {
            return Ok(slot.clone());
        }
        Ok(match &selection.selector {
            ElementSelector::Key(key) => IrValueSlot::Element {
                indices: Vec::new(),
                key: Some(self.lower_string(path, *key)?),
            },
            ElementSelector::Indices(indices) => IrValueSlot::Element {
                indices: self.lower_container_path_indices(
                    path,
                    selection.container,
                    indices.clone(),
                )?,
                key: None,
            },
        })
    }

    /// The array that `node` names as an element of container storage, or as
    /// a member below one: a nested queue, dynamic or associative array or a
    /// fixed-size array. An invalid index locates an empty or default array
    /// (SV 7.4.6).
    pub(in crate::sim::codegen) fn lower_element_array(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrInsideArray>, String> {
        let whole = self
            .nested_element_selection(node)
            .or_else(|| self.record_element_of(node));
        let (selection, member) = match whole {
            Some(selection) => (selection, Vec::new()),
            None => match self.element_member_parts(node) {
                Some((_, selection, member)) => (selection, member),
                None => return Ok(None),
            },
        };
        let Some(mut array) = self.container_element_type(selection.container, selection.depth())
        else {
            return Ok(None);
        };
        let Some(items) = member_items(&mut array, &member) else {
            return Ok(None);
        };
        if !matches!(
            array,
            IrContainerElement::Container { .. } | IrContainerElement::FixedArray { .. }
        ) {
            return Ok(None);
        }
        let IrValueSlot::Element { indices, key } = self.lower_element_slot(path, &selection)?
        else {
            unreachable!("element selections lower to element slots");
        };
        Ok(Some(IrInsideArray::Value {
            element: IrChandleExpr::ContainerElement {
                container: selection.container,
                indices,
                key: key.map(Box::new),
                write: false,
            },
            items,
        }))
    }

    /// Store any record source into a container slot: the source fills a
    /// lexical temporary of the element type, which is then copied in.
    fn record_into_slot(
        &mut self,
        path: &str,
        container: usize,
        depth: usize,
        slot: IrValueSlot,
        site: NodeId,
        rhs: NodeId,
    ) -> Result<IrStmt, String> {
        if let Some(HoistedValue::Record(temporary)) = self.hoisted_value(rhs) {
            return Ok(IrStmt::Container(Box::new(IrContainerStmt::SetValue {
                container,
                slot,
                value: *temporary,
            })));
        }
        if let Some((value, mut statements)) =
            self.view_element_value(path, container, depth, rhs)?
        {
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::SetValue {
                container,
                slot,
                value,
            })));
            return Ok(IrStmt::Block(statements));
        }
        let temporary = self.element_temporary(container, depth, site)?;
        let descriptor = self.native_layout_of_value(temporary)?.descriptor.clone();
        let endpoint = NativeEndpoint::Value {
            value: temporary,
            prefix: Vec::new(),
        };
        let fill = self.native_assign_into(path, &endpoint, &descriptor, rhs, false)?;
        let mut statements = vec![IrStmt::NativeValueDeclare(temporary), fill];
        statements.extend(self.companions_to_element_items(temporary)?);
        statements.push(IrStmt::Container(Box::new(IrContainerStmt::SetValue {
            container,
            slot,
            value: temporary,
        })));
        Ok(IrStmt::Block(statements))
    }

    /// Replace a container of record elements with `values` in order (an
    /// assignment pattern or unpacked concatenation). Every value is built
    /// into a fresh container first, so sources that read the destination
    /// see its old elements and the copy is independent (SV 10.9, 10.10).
    pub(in crate::sim::codegen) fn lower_container_record_values(
        &mut self,
        path: &str,
        container: usize,
        values: Vec<NodeId>,
    ) -> Result<IrStmt, String> {
        let count = u64::try_from(values.len()).map_err(|_| "pattern is too large")?;
        let temporary = self.container_temporary_like(container);
        let mut statements = vec![IrStmt::Container(Box::new(IrContainerStmt::Declare(
            temporary,
        )))];
        let queue = matches!(
            self.model.containers[container].kind,
            IrContainerKind::Queue { .. }
        );
        if !queue && self.model.containers[temporary].initial_size != Some(count) {
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::DynamicNew {
                container: temporary,
                size: crate::sim::codegen::lowering::containers::pattern_key_expr(
                    i128::from(count),
                    64,
                    false,
                    true,
                ),
                initializer: None,
            })));
        }
        for (position, value) in values.into_iter().enumerate() {
            let slot = if queue {
                IrValueSlot::PushBack
            } else {
                IrValueSlot::Element {
                    indices: vec![crate::sim::codegen::lowering::containers::pattern_key_expr(
                        position as i128,
                        64,
                        false,
                        true,
                    )],
                    key: None,
                }
            };
            statements.push(self.record_into_slot(path, temporary, 1, slot, value, value)?);
        }
        statements.push(IrStmt::Container(Box::new(IrContainerStmt::Copy {
            dst: container,
            src: temporary,
        })));
        Ok(IrStmt::Block(statements))
    }

    /// Copy-out of a record output/inout formal into a container element
    /// actual (`f(q[i])`): the element's indices are evaluated before the
    /// call, and the value is stored after it returns.
    pub(in crate::sim::codegen) fn container_record_writeback(
        &mut self,
        path: &str,
        actual: NodeId,
        value: usize,
        before: &mut Vec<IrStmt>,
    ) -> Result<Option<IrStmt>, String> {
        let Some(selection) = self.record_element_of(actual) else {
            return Ok(None);
        };
        let slot = match self.lower_element_slot(path, &selection)? {
            IrValueSlot::Element { indices, key } => {
                let indices = indices
                    .into_iter()
                    .enumerate()
                    .map(|(position, index)| {
                        let name = format!("_llg_out_index_{}_{position}", actual.index());
                        let (width, signed) = (index.width, index.signed);
                        before.push(IrStmt::DeclLocal {
                            name: name.clone(),
                            width,
                            signed,
                            two_state: false,
                            init: Some(Box::new(index)),
                        });
                        IrExpr::new(IrExprKind::LocalRead(name), width, signed, None)
                    })
                    .collect();
                IrValueSlot::Element { indices, key }
            }
            slot => slot,
        };
        let mut statements = self.companions_to_element_items(value)?;
        statements.push(IrStmt::Container(Box::new(IrContainerStmt::SetValue {
            container: selection.container,
            slot,
            value,
        })));
        Ok(Some(IrStmt::Block(statements)))
    }

    /// `q[i] = rhs` for a record element (SV 7.5-7.10 value semantics).
    pub(in crate::sim::codegen) fn lower_container_record_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        let Some(selection) = self.record_element_of(lhs) else {
            return Ok(None);
        };
        if let Some(statement) = self.lower_element_from_row(path, &selection, rhs)? {
            return Ok(Some(statement));
        }
        if let Some(statement) = self.element_items_assignment(path, &selection, rhs)? {
            return Ok(Some(statement));
        }
        let slot = self.lower_element_slot(path, &selection)?;
        self.record_into_slot(path, selection.container, selection.depth(), slot, lhs, rhs)
            .map(Some)
    }

    /// `a[i] = v` from a record variable of the element's own type, leaf by
    /// leaf in place: no temporary and no string copy. `None` when a leaf
    /// needs more than a store: a dynamic array is the one kind whose element
    /// write creates nothing (`q[$+1]` appends, a missing key inserts), and
    /// members that are containers, fixed arrays or unions move as a whole.
    fn element_items_assignment(
        &mut self,
        path: &str,
        selection: &ElementSelection,
        rhs: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        let container = selection.container;
        if self.element_nba_target.is_some()
            || self.model.containers[container].kind != IrContainerKind::Dynamic
            || !selection.side_effect_free(self)
        {
            return Ok(None);
        }
        let (_, descriptor, leaves) = self.element_leaves(container, selection.depth())?;
        if leaves.columns
            || !leaves.containers.is_empty()
            || !leaves.fixed.is_empty()
            || !leaf_record(&descriptor)
        {
            return Ok(None);
        }
        let Ok(Some((source, source_type))) = self.native_endpoint(rhs) else {
            return Ok(None);
        };
        if source_type != descriptor {
            return Ok(None);
        }
        let sources = self.endpoint_leaves(&source)?;
        let paired = leaves
            .scalars
            .iter()
            .map(|leaf| sources.iter().find(|(path, _)| *path == leaf.path))
            .collect::<Option<Vec<_>>>();
        let Some(paired) = paired.filter(|paired| paired.len() == sources.len()) else {
            return Ok(None);
        };
        let slot = self.lower_element_slot(path, selection)?;
        let mut items = Vec::with_capacity(paired.len());
        for (leaf, (_, source)) in leaves.scalars.iter().zip(paired) {
            let value = match self.endpoint_leaf_read(source)? {
                LeafValue::Packed(value) => IrElementItemValue::Packed(value),
                LeafValue::Real(value) => IrElementItemValue::Real(value),
                LeafValue::String(value) => IrElementItemValue::String(value),
                LeafValue::Chandle(value) => IrElementItemValue::Chandle(value),
                _ => {
                    return Err(format!(
                        "record element leaf has no scalar source in `{path}`"
                    ))
                }
            };
            items.push(IrElementItem {
                path: leaf.items.clone(),
                value,
            });
        }
        Ok(Some(IrStmt::Container(Box::new(
            IrContainerStmt::SetElementItems {
                container,
                slot,
                items,
            },
        ))))
    }

    /// The cell count and leaf of a fixed-array element of container
    /// storage whose cells are integral, real or integral records; `None`
    /// for other elements.
    fn fixed_element_row(&self, selection: &ElementSelection) -> Option<(u64, IrContainerElement)> {
        self.fixed_container_row(selection.container, selection.depth())
    }

    /// [`Self::fixed_element_row`] of the element of `container` at `depth`.
    fn fixed_container_row(
        &self,
        container: usize,
        depth: usize,
    ) -> Option<(u64, IrContainerElement)> {
        let IrContainerElement::FixedArray {
            dimensions,
            element,
        } = self.container_element_type(container, depth)?
        else {
            return None;
        };
        if !row_cell(&element) {
            return None;
        }
        let total = dimensions
            .iter()
            .map(|(left, right)| i64::from(*left).abs_diff(i64::from(*right)) + 1)
            .product();
        Some((total, *element))
    }

    /// A whole unpacked-array element of string, handle or record cells
    /// copied to or from an array variable (`sr = sd[k]`, `sd[k] = sr`):
    /// the rows move only between arrays of integral or real cells.
    pub(in crate::sim::codegen) fn reject_native_row_copy(
        &self,
        path: &str,
        element: NodeId,
    ) -> Result<(), String> {
        let native = self.record_element_of(element).is_some_and(|selection| {
            matches!(
                self.container_element_type(selection.container, selection.depth()),
                Some(IrContainerElement::FixedArray { .. })
            ) && self.fixed_element_row(&selection).is_none()
        });
        if native {
            return Err(crate::sim::codegen::error::located(
                &self.source_location(element),
                format!(
                    "copying an unpacked-array element of strings, handles or records of a queue, dynamic or associative array to or from an array variable in `{path}` is not supported; copy it cell by cell"
                ),
            ));
        }
        Ok(())
    }

    /// The whole fixed-array variable `node` names, when its cells have the
    /// shape of a row of `total` cells of `leaf` (SV 7.6 requires
    /// equivalent element types and equal counts).
    fn row_variable(
        &mut self,
        path: &str,
        node: NodeId,
        total: u64,
        leaf: &IrContainerElement,
    ) -> Result<Option<usize>, String> {
        let Ok(view) = self.fixed_memory_view(path, node) else {
            return Ok(None);
        };
        let storage = &self.model.arrays[view.array];
        if view.origin != 0
            || !view.selectors.is_empty()
            || view.sliced
            || view.total != storage.total
        {
            return Err(crate::sim::codegen::error::located(
                &self.source_location(node),
                format!(
                    "copying a row or slice of a fixed-size array to or from an unpacked-array element of a queue, dynamic or associative array in `{path}` is not supported; copy a whole array variable"
                ),
            ));
        }
        let matches = match leaf {
            IrContainerElement::Real { .. } => storage.real,
            _ => {
                !storage.real
                    && !storage.is_net()
                    && image_cell_width(leaf) == Some(storage.elem_width)
            }
        };
        if !matches || storage.total != total {
            return Err(crate::sim::codegen::error::located(
                &self.source_location(node),
                format!("array and unpacked-array element in `{path}` have different shapes"),
            ));
        }
        Ok(Some(view.array))
    }

    /// `row = da[k]` or `row = q.pop_back()`: every cell of an
    /// unpacked-array element of container storage, copied into the whole
    /// fixed-array variable `lhs` in one statement (SV 7.6). A missing
    /// element reads the Table 7-1 default; a pop moves the element into a
    /// lexical value first.
    pub(in crate::sim::codegen) fn lower_row_from_element(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        let source = self.p30_unwrap_cast(rhs);
        let (container, depth, selection) = match self.record_element_of(source) {
            Some(selection) => (selection.container, selection.depth(), Some(selection)),
            None => match self.record_queue_pop(source) {
                Some((container, _)) => (container, 1, None),
                None => return Ok(None),
            },
        };
        let Some((total, leaf)) = self.fixed_container_row(container, depth) else {
            return Ok(None);
        };
        let Some(array) = self.row_variable(path, lhs, total, &leaf)? else {
            return Ok(None);
        };
        let mut setup = Vec::new();
        let root = match selection {
            Some(selection) => self.element_row_root(path, &selection, false)?,
            None => {
                let Some((container, _, slot)) = self.element_source(path, source)? else {
                    return Ok(None);
                };
                let element = self
                    .container_element_type(container, 1)
                    .ok_or("queue element has no type")?;
                let value = self.element_value_temporary(element);
                setup.push(IrStmt::NativeValueDeclare(value));
                setup.push(IrStmt::Container(Box::new(IrContainerStmt::GetValue {
                    container,
                    slot,
                    value,
                })));
                IrValueItemRoot::Value(value)
            }
        };
        let copy = if self.model.arrays[array].real {
            IrStmt::Container(Box::new(IrContainerStmt::RealColumnAssign {
                array,
                source: None,
                root: Some(root),
                items: Vec::new(),
                nba,
            }))
        } else {
            IrStmt::FixedValueAssign {
                dst: self.fixed_view_at(array, &[]),
                src: Box::new(crate::sim::ir::IrFixedValue::ValueItems {
                    root,
                    items: Vec::new(),
                    array,
                }),
                nba,
            }
        };
        if setup.is_empty() {
            return Ok(Some(copy));
        }
        setup.push(copy);
        Ok(Some(IrStmt::Block(setup)))
    }

    /// `da[k] = row`: the whole fixed-array variable `rhs` stored into the
    /// unpacked-array element `selection` selects, cell for cell in one
    /// statement (SV 7.6).
    fn lower_element_from_row(
        &mut self,
        path: &str,
        selection: &ElementSelection,
        rhs: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        if self.element_nba_target.is_some() {
            return Ok(None);
        }
        let source = self.p30_unwrap_cast(rhs);
        let Some((total, leaf)) = self.fixed_element_row(selection) else {
            let element = self.container_element_type(selection.container, selection.depth());
            if matches!(element, Some(IrContainerElement::FixedArray { .. }))
                && self.container_of(source).is_some()
                && !self
                    .whole_fixed_view(source)
                    .zip(element)
                    .is_some_and(|(view, element)| self.view_holds(view, &element))
            {
                return Err(crate::sim::codegen::error::located(
                    &self.source_location(source),
                    format!(
                        "copying an unpacked-array element of strings, handles or records of a queue, dynamic or associative array to or from an array variable in `{path}` is not supported; copy it cell by cell"
                    ),
                ));
            }
            return Ok(None);
        };
        let Some(array) = self.row_variable(path, source, total, &leaf)? else {
            return Ok(None);
        };
        let root = self.element_row_root(path, selection, true)?;
        Ok(Some(IrStmt::Container(Box::new(
            IrContainerStmt::FixedToValueItem {
                array,
                origin: 0,
                root,
                items: Vec::new(),
            },
        ))))
    }

    /// The whole fixed-array variable `source` into native value `value`
    /// of an unpacked-array type with integral, real or integral record
    /// cells.
    pub(in crate::sim::codegen) fn native_row_from_array(
        &mut self,
        path: &str,
        value: usize,
        source: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        let ty = self.model.native_values[value].ty;
        let IrContainerElement::FixedArray {
            dimensions,
            element,
        } = self.model.native_types[ty].clone()
        else {
            return Ok(None);
        };
        if !row_cell(&element) {
            return Ok(None);
        }
        let total = dimensions
            .iter()
            .map(|(left, right)| i64::from(*left).abs_diff(i64::from(*right)) + 1)
            .product();
        let Some(array) = self.row_variable(path, source, total, &element)? else {
            return Ok(None);
        };
        Ok(Some(IrStmt::Container(Box::new(
            IrContainerStmt::FixedToValueItem {
                array,
                origin: 0,
                root: IrValueItemRoot::Value(value),
                items: Vec::new(),
            },
        ))))
    }

    /// `row = {q, 0}`, `row = q` and the other sources of a fixed array of
    /// packed or real cells that no array variable holds, for a native row value:
    /// assigned to a lexical array of the row's shape as to a fixed-array
    /// variable (with its run-time size check, SV 7.6), then stored whole.
    /// `None` for another row type or a source no fixed-array lowering
    /// takes.
    pub(in crate::sim::codegen) fn native_row_from_value(
        &mut self,
        path: &str,
        value: usize,
        source: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        let ty = self.model.native_values[value].ty;
        let IrContainerElement::FixedArray {
            dimensions,
            element,
        } = self.model.native_types[ty].clone()
        else {
            return Ok(None);
        };
        if !matches!(
            *element,
            IrContainerElement::Packed { .. } | IrContainerElement::Real { .. }
        ) {
            if image_cell_width(&element).is_some() {
                // Only a whole array variable holds the records' images.
                return Err(crate::sim::codegen::error::located(
                    &self.source_location(source),
                    format!(
                        "an unpacked array of integral records from `{}` as a whole value in `{path}` is not supported; assign it to an array variable first",
                        self.message_text(source, "this source")
                    ),
                ));
            }
            return Ok(None);
        }
        let array = self.row_activation_array(&dimensions, &element)?;
        let ir = array.ir;
        let Some(fill) = self.lower_fixed_into_lexical(path, array, source)? else {
            return Ok(None);
        };
        Ok(Some(IrStmt::Block(vec![
            IrStmt::FixedArrayDeclare(ir),
            fill,
            IrStmt::Container(Box::new(IrContainerStmt::FixedToValueItem {
                array: ir,
                origin: 0,
                root: IrValueItemRoot::Value(value),
                items: Vec::new(),
            })),
        ])))
    }

    /// The locator of a whole element as a transfer root; a `write` locator
    /// creates a missing associative entry and publishes the store.
    fn element_row_root(
        &mut self,
        path: &str,
        selection: &ElementSelection,
        write: bool,
    ) -> Result<IrValueItemRoot, String> {
        let IrValueSlot::Element { indices, key } = self.lower_element_slot(path, selection)?
        else {
            unreachable!("element selections lower to element slots");
        };
        Ok(IrValueItemRoot::Element(IrChandleExpr::ContainerElement {
            container: selection.container,
            indices,
            key: key.map(Box::new),
            write,
        }))
    }

    /// `push_front`, `push_back` or `insert` of a record into a queue.
    pub(in crate::sim::codegen) fn lower_container_record_push(
        &mut self,
        path: &str,
        container: usize,
        slot: IrValueSlot,
        value: NodeId,
    ) -> Result<IrStmt, String> {
        self.record_into_slot(path, container, 1, slot, value, value)
    }

    /// Copy a whole record element, or the record removed by a pop, into
    /// `target` (a native root or module record); `None` for other sources.
    pub(super) fn container_record_into(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        source: NodeId,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        let (element, prefix) = match self.element_subrecord(source) {
            Some((element, _, prefix, _)) => (element, prefix),
            None => (source, Vec::new()),
        };
        let Some((temporary, mut statements)) = self.element_copy(path, element)? else {
            return Ok(None);
        };
        let endpoint = NativeEndpoint::Value {
            value: temporary,
            prefix,
        };
        statements.push(self.native_transfer(path, target, &endpoint, nba)?);
        Ok(Some(IrStmt::Block(statements)))
    }

    /// Copy a whole record element, a sub-record of one or the record removed
    /// by a pop into the columns of `value`; `None` for other sources.
    pub(in crate::sim::codegen::lowering) fn element_into_record_value(
        &mut self,
        path: &str,
        value: &RecordValue,
        source: NodeId,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        let (element, prefix) = match self.element_subrecord(source) {
            Some((element, _, prefix, _)) => (element, prefix),
            None => (source, Vec::new()),
        };
        let Some((temporary, mut statements)) = self.element_copy(path, element)? else {
            return Ok(None);
        };
        let endpoint = NativeEndpoint::Value {
            value: temporary,
            prefix,
        };
        statements.push(self.endpoint_to_record_value(path, value, &endpoint, nba)?);
        Ok(Some(IrStmt::Block(statements)))
    }

    /// The element, selection and member path of `node` when it names a whole
    /// sub-record or member array inside a record element.
    fn element_subrecord(
        &self,
        node: NodeId,
    ) -> Option<(
        NodeId,
        ElementSelection,
        Vec<AggregatePathPart>,
        TypeDescriptor,
    )> {
        let (element, selection, member) = self.element_member_parts(node)?;
        let descriptor = self.query_descriptor(node)?.clone();
        matches!(
            &descriptor.shape,
            TypeShape::FixedArray { .. }
                | TypeShape::Aggregate(AggregateLayout {
                    kind: AggregateKind::UnpackedStruct,
                    ..
                })
        )
        .then_some((element, selection, member, descriptor))
    }

    /// `q[i].m = v` and `v = q[i].m` for a sub-record: the element moves
    /// through a temporary, whose member is an ordinary record endpoint. The
    /// indices of a written element are evaluated once.
    pub(super) fn element_subrecord_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        if let Some((element, selection, prefix, descriptor)) = self.element_subrecord(lhs) {
            if nba {
                return self
                    .lower_element_member_nba(path, lhs, rhs, None)
                    .map(Some);
            }
            let mut statements = Vec::new();
            let slot = self.element_nba_slot(path, &selection, &mut statements)?;
            let (container, depth) = (selection.container, selection.depth());
            let temporary = self.element_temporary(container, depth, element)?;
            statements.push(IrStmt::NativeValueDeclare(temporary));
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::GetValue {
                container,
                slot: slot.clone(),
                value: temporary,
            })));
            statements.extend(self.element_items_to_companions(temporary)?);
            let target = NativeEndpoint::Value {
                value: temporary,
                prefix,
            };
            statements.push(self.native_assign_into(path, &target, &descriptor, rhs, false)?);
            statements.extend(self.companions_to_element_items(temporary)?);
            statements.push(IrStmt::Container(Box::new(IrContainerStmt::SetValue {
                container,
                slot,
                value: temporary,
            })));
            return Ok(Some(IrStmt::Block(statements)));
        }
        let source = self.p30_unwrap_cast(rhs);
        if self.element_subrecord(source).is_none() {
            return Ok(None);
        }
        let Some((target, _)) = self.native_endpoint(lhs)? else {
            return Ok(None);
        };
        self.container_record_into(path, &target, source, nba)
    }

    /// Copy a whole record element, or the record removed by a pop, into
    /// `destination`, a whole fixed record held as one packed value (a
    /// procedural-block local): the element is copied once into a temporary
    /// and its leaves are concatenated in the record's packed layout. `None`
    /// for other sources or destinations.
    pub(super) fn container_record_to_fixed(
        &mut self,
        path: &str,
        destination: NodeId,
        source: NodeId,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        let source = self.p30_unwrap_cast(source);
        if !self.is_container_record(source)
            || !matches!(
                self.kind(destination),
                NodeKind::Expr(ExprKind::Ref { .. }) | NodeKind::Var { .. }
            )
        {
            return Ok(None);
        }
        let Some(descriptor) = self.query_descriptor(destination).cloned() else {
            return Ok(None);
        };
        let Some(width) = Self::fixed_descriptor_width(&descriptor) else {
            return Ok(None);
        };
        if self.fixed_value_width(destination) != Some(width) {
            return Ok(None);
        }
        let Some((temporary, mut statements)) = self.element_copy(path, source)? else {
            return Ok(None);
        };
        let Some(mut write) =
            self.native_fixed_destination(path, destination, &descriptor, temporary)?
        else {
            return Err(format!(
                "record element read into `{}` in `{path}` needs integral record members",
                self.node(destination).name
            ));
        };
        if let IrStmt::Assign { nba: write_nba, .. } = &mut write {
            *write_nba = nba;
        }
        statements.push(write);
        Ok(Some(IrStmt::Block(statements)))
    }

    /// Statements that copy a whole record element, or the record removed by
    /// a pop, into a fresh lexical temporary of the element type, with its
    /// queue and dynamic-array members in the temporary's companions;
    /// `None` for other sources.
    fn element_copy(
        &mut self,
        path: &str,
        source: NodeId,
    ) -> Result<Option<(usize, Vec<IrStmt>)>, String> {
        let Some((container, depth, slot)) = self.element_source(path, source)? else {
            return Ok(None);
        };
        let temporary = self.element_temporary(container, depth, source)?;
        let mut statements = vec![
            IrStmt::NativeValueDeclare(temporary),
            IrStmt::Container(Box::new(IrContainerStmt::GetValue {
                container,
                slot,
                value: temporary,
            })),
        ];
        statements.extend(self.element_items_to_companions(temporary)?);
        Ok(Some((temporary, statements)))
    }

    /// The container, element depth and slot of a whole record element
    /// `source` names, or of the record a queue pop removes.
    fn element_source(
        &mut self,
        path: &str,
        source: NodeId,
    ) -> Result<Option<(usize, usize, IrValueSlot)>, String> {
        if let Some(selection) = self.record_element_of(source) {
            let slot = self.lower_element_slot(path, &selection)?;
            return Ok(Some((selection.container, selection.depth(), slot)));
        }
        Ok(self.record_queue_pop(source).map(|(container, back)| {
            let slot = if back {
                IrValueSlot::PopBack
            } else {
                IrValueSlot::PopFront
            };
            (container, 1, slot)
        }))
    }

    /// The fixed-view container `node` names whole: a fixed-array variable
    /// kept as container storage (`t` of `int t[2][$]` or `string t[2]`).
    fn whole_fixed_view(&self, node: NodeId) -> Option<usize> {
        let node = self.p30_unwrap_cast(node);
        if self.is_fixed_view_slice(node) {
            return None;
        }
        self.container_of(node)
            .map(|container| container.ir)
            .filter(|container| self.is_fixed_view(*container))
    }

    /// Whether fixed view `view` holds the cells of a value of fixed-array
    /// type `element`: equal extents per dimension and equivalent cells (SV
    /// 7.6), the cells one level, as both keep them.
    fn view_holds(&self, view: usize, element: &IrContainerElement) -> bool {
        let IrContainerElement::FixedArray {
            dimensions,
            element: cell,
        } = element
        else {
            return false;
        };
        let view_dimensions = match (
            self.fixed_view_dims.get(&view),
            self.fixed_view_ranges.get(&view),
        ) {
            (Some(dimensions), _) => dimensions.clone(),
            (None, Some(range)) => vec![*range],
            (None, None) => return false,
        };
        let extents = |dimensions: &[(i32, i32)]| {
            dimensions
                .iter()
                .map(|(left, right)| i64::from(*left).abs_diff(i64::from(*right)))
                .collect::<Vec<_>>()
        };
        let storage = &self.model.containers[view].element;
        !matches!(**cell, IrContainerElement::FixedArray { .. })
            && extents(&view_dimensions) == extents(dimensions)
            && storage.compatible_with(cell)
            && cell.compatible_with(storage)
    }

    /// A lexical native value of container element type `element` that keeps
    /// its members and cells in its own items, with no companions: a whole
    /// transfer to or from a fixed view moves them in one statement for any
    /// size, and a discarded pop drops them. The caller declares it.
    pub(in crate::sim::codegen) fn element_value_temporary(
        &mut self,
        element: IrContainerElement,
    ) -> usize {
        let ty = self.native_type_index(element);
        let index = self.model.native_values.len();
        self.model.native_values.push(IrNativeValue {
            c_name: format!("S_llg_native_{index}"),
            ty,
            activation: true,
            companions: Vec::new(),
            class_field: None,
            receiver: None,
            marker: false,
            ref_rooted: false,
        });
        index
    }

    /// The whole fixed view `rhs` names, or the fixed-view result of the
    /// call `rhs` is, as a fixed-array element of `container` at `depth`
    /// (`q.push_back(t)`, `v[k] = f()`): its cells move into a value that the
    /// caller stores.
    fn view_element_value(
        &mut self,
        path: &str,
        container: usize,
        depth: usize,
        rhs: NodeId,
    ) -> Result<Option<(usize, Vec<IrStmt>)>, String> {
        let Some(element) = self.container_element_type(container, depth) else {
            return Ok(None);
        };
        let mut statements = Vec::new();
        let view = match self.whole_fixed_view(rhs) {
            Some(view) => view,
            None => {
                let Some(result) = self.container_result_view(rhs)? else {
                    return Ok(None);
                };
                if !self.view_holds(result, &element) {
                    return Ok(None);
                }
                let view = self.container_temporary_like(result);
                statements.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(view))));
                statements.push(
                    self.lower_container_result_into(path, rhs, view)?
                        .ok_or("container result call has no lowering")?,
                );
                view
            }
        };
        if !self.view_holds(view, &element) {
            return Ok(None);
        }
        let value = self.element_value_temporary(element);
        statements.push(IrStmt::NativeValueDeclare(value));
        statements.push(IrStmt::Container(Box::new(
            IrContainerStmt::ContainerToValueItem {
                container: view,
                root: IrValueItemRoot::Value(value),
                items: Vec::new(),
            },
        )));
        Ok(Some((value, statements)))
    }

    /// The container and depth of the whole element of container storage
    /// that `source` names (`v[k]`, `q.pop_back()`).
    fn whole_element_of(&self, source: NodeId) -> Option<(usize, usize)> {
        let source = self.p30_unwrap_cast(source);
        self.record_element_of(source)
            .map(|selection| (selection.container, selection.depth()))
            .or_else(|| {
                self.record_queue_pop(source)
                    .map(|(container, _)| (container, 1))
            })
    }

    /// The type of the whole fixed-array element of container storage that
    /// `source` names, when fixed view `view` holds its cells.
    fn element_held_by_view(&self, view: usize, source: NodeId) -> Option<IrContainerElement> {
        if !self.is_fixed_view(view) {
            return None;
        }
        self.whole_element_of(source)
            .and_then(|(container, depth)| self.container_element_type(container, depth))
            .filter(|element| self.view_holds(view, element))
    }

    /// The whole fixed-array variable `row` (a fixed view, or an array of
    /// packed or real cells) copied in `setup` into a lexical value of the
    /// type of the whole element `element` names, with the layout of that
    /// element's copies, so the two compare leaf by leaf (`v[k] == t`, SV
    /// 7.4.3); `None` when `row` is no such variable or `element` no
    /// fixed-array element.
    pub(super) fn row_as_element_value(
        &mut self,
        path: &str,
        element: NodeId,
        row: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<usize>, String> {
        enum Row {
            View(usize),
            Array(usize),
        }
        let Some((container, depth)) = self.whole_element_of(element) else {
            return Ok(None);
        };
        let Some(ty) = self.container_element_type(container, depth) else {
            return Ok(None);
        };
        let IrContainerElement::FixedArray {
            dimensions,
            element: cell,
        } = &ty
        else {
            return Ok(None);
        };
        let source = match self.whole_fixed_view(row) {
            Some(view) if self.view_holds(view, &ty) => Row::View(view),
            Some(_) => return Ok(None),
            None if row_cell(cell) => {
                let total = dimensions
                    .iter()
                    .map(|(left, right)| i64::from(*left).abs_diff(i64::from(*right)) + 1)
                    .product();
                match self.row_variable(path, row, total, cell)? {
                    Some(array) => Row::Array(array),
                    None => return Ok(None),
                }
            }
            None => return Ok(None),
        };
        let value = self.element_temporary(container, depth, element)?;
        let root = IrValueItemRoot::Value(value);
        let items = Vec::new();
        setup.push(IrStmt::NativeValueDeclare(value));
        setup.push(IrStmt::Container(Box::new(match source {
            Row::View(container) => IrContainerStmt::ContainerToValueItem {
                container,
                root,
                items,
            },
            Row::Array(array) => IrContainerStmt::FixedToValueItem {
                array,
                origin: 0,
                root,
                items,
            },
        })));
        setup.extend(self.element_items_to_companions(value)?);
        Ok(Some(value))
    }

    /// `d = arr` or `q = r2`: the whole fixed-array variable that implicit
    /// conversion `rhs` converts, whose cells are records of integral members
    /// held as packed images or reals, copied into dynamic array or queue
    /// `dst` of its cell type element for element (SV 7.6). The cells fill a
    /// lexical value of the array's type that then replaces `dst`: three
    /// statements for any size. `None` for other sources.
    pub(in crate::sim::codegen) fn fixed_array_into_container(
        &mut self,
        path: &str,
        dst: usize,
        rhs: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        // An implicit conversion (`d = arr`), or a fixed array standing for
        // its elements (a concatenation item, a `new[]` initializer).
        let converted = match self.kind(rhs) {
            NodeKind::Expr(ExprKind::Cast { .. }) => self.db.is_implicit_conversion(rhs),
            _ => self
                .query_descriptor(rhs)
                .is_some_and(|descriptor| matches!(descriptor.shape, TypeShape::FixedArray { .. })),
        };
        if !converted {
            return Ok(None);
        }
        let storage = &self.model.containers[dst];
        let cell = storage.element.clone();
        if !matches!(
            storage.kind,
            IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
        ) || self.is_fixed_view(dst)
        {
            return Ok(None);
        }
        let source = self.p30_unwrap_cast(rhs);
        let copied = match self.fixed_array_value(path, source, &cell, rhs)? {
            Some((value, _, statements)) => Some((value, statements)),
            None => self.fixed_source_value(path, source, &cell, rhs)?,
        };
        let Some((value, mut statements)) = copied else {
            return Ok(None);
        };
        statements.push(IrStmt::Container(Box::new(
            IrContainerStmt::ValueItemToContainer {
                root: IrValueItemRoot::Value(value),
                items: Vec::new(),
                container: dst,
            },
        )));
        Ok(Some(IrStmt::Block(statements)))
    }

    /// [`Self::fixed_array_value`] for any other one-dimensional fixed-array
    /// source of such cells: a row or slice (`arr[1:2]`, `a2[1]`), an array
    /// of a subroutine, a member array of a module record or a
    /// concatenation. The source is assigned to a lexical array of its shape,
    /// as to a fixed-array variable, which then fills the value; `None` for
    /// a source that fixed-array assignment does not take.
    fn fixed_source_value(
        &mut self,
        path: &str,
        source: NodeId,
        cell: &IrContainerElement,
        site: NodeId,
    ) -> Result<Option<(usize, Vec<IrStmt>)>, String> {
        if cell.is_packed() || !row_cell(cell) {
            return Ok(None);
        }
        let Some(descriptor) = self.query_descriptor(source).cloned() else {
            return Ok(None);
        };
        if !matches!(&descriptor.shape, TypeShape::FixedArray { dimensions, .. } if dimensions.len() == 1)
        {
            return Ok(None);
        }
        let element = lower_container_element(&descriptor)?;
        let IrContainerElement::FixedArray {
            dimensions,
            element: source_cell,
        } = &element
        else {
            return Ok(None);
        };
        if !cell.compatible_with(source_cell) {
            return Ok(None);
        }
        // A member array of a module record moves leaf by leaf.
        if let Some((endpoint @ NativeEndpoint::Module(_), _)) = self.native_endpoint(source)? {
            let leaves = self.type_leaves(&element, &descriptor)?;
            let value = self.leaves_temporary(element, descriptor, leaves, site);
            let target = NativeEndpoint::Value {
                value,
                prefix: Vec::new(),
            };
            let copy = self.native_transfer(path, &target, &endpoint, false)?;
            return Ok(Some((value, vec![IrStmt::NativeValueDeclare(value), copy])));
        }
        let cells: u64 = dimensions
            .iter()
            .map(|(left, right)| i64::from(*left).abs_diff(i64::from(*right)) + 1)
            .product();
        // A constant row or slice of array storage of the cells' own image
        // stores from its first storage cell, as a whole array does.
        if let Ok(view) = self.fixed_memory_view(path, source) {
            let storage = &self.model.arrays[view.array];
            let matches = match source_cell.as_ref() {
                IrContainerElement::Real { .. } => storage.real,
                record => {
                    !storage.real
                        && !storage.is_net()
                        && image_cell_width(record) == Some(storage.elem_width)
                }
            };
            if matches && view.selectors.is_empty() && view.total == cells {
                let leaves = self.type_leaves(&element, &descriptor)?;
                let value = self.leaves_temporary(element, descriptor, leaves, site);
                return Ok(Some((
                    value,
                    vec![
                        IrStmt::NativeValueDeclare(value),
                        IrStmt::Container(Box::new(IrContainerStmt::FixedToValueItem {
                            array: view.array,
                            origin: view.origin,
                            root: IrValueItemRoot::Value(value),
                            items: Vec::new(),
                        })),
                    ],
                )));
            }
        }
        // A record of integral members is one packed image per cell.
        let image = match source_cell.as_ref() {
            IrContainerElement::Real { shortreal } => IrContainerElement::Real {
                shortreal: *shortreal,
            },
            record => match image_cell_width(record) {
                Some(width) => IrContainerElement::Packed {
                    width,
                    signed: false,
                    two_state: false,
                },
                None => return Ok(None),
            },
        };
        let array = self.row_activation_array(dimensions, &image)?;
        let ir = array.ir;
        // A source fixed-array assignment rejects stays the element copy
        // the caller reports.
        let Ok(Some(fill)) = self.lower_fixed_into_lexical(path, array, source) else {
            return Ok(None);
        };
        let leaves = self.type_leaves(&element, &descriptor)?;
        let value = self.leaves_temporary(element, descriptor, leaves, site);
        Ok(Some((
            value,
            vec![
                IrStmt::FixedArrayDeclare(ir),
                fill,
                IrStmt::NativeValueDeclare(value),
                IrStmt::Container(Box::new(IrContainerStmt::FixedToValueItem {
                    array: ir,
                    origin: 0,
                    root: IrValueItemRoot::Value(value),
                    items: Vec::new(),
                })),
            ],
        )))
    }

    /// A lexical value of the type of whole one-dimensional fixed-array
    /// variable `source`, whose cells of type `cell` are records of integral
    /// members held as packed images or reals, with the statements that
    /// declare it and copy the cells into it, and the cell count. `None` for
    /// other sources.
    pub(super) fn fixed_array_value(
        &mut self,
        path: &str,
        source: NodeId,
        cell: &IrContainerElement,
        site: NodeId,
    ) -> Result<Option<(usize, u64, Vec<IrStmt>)>, String> {
        if cell.is_packed() {
            return Ok(None);
        }
        self.fixed_cells_value(path, source, cell, site)
    }

    /// [`Self::fixed_array_value`] for cells of any type a row moves cell
    /// by cell, packed cells included.
    pub(super) fn fixed_cells_value(
        &mut self,
        path: &str,
        source: NodeId,
        cell: &IrContainerElement,
        site: NodeId,
    ) -> Result<Option<(usize, u64, Vec<IrStmt>)>, String> {
        if !row_cell(cell) {
            return Ok(None);
        }
        let Some(descriptor) = self.query_descriptor(source).cloned() else {
            return Ok(None);
        };
        let element = match &descriptor.shape {
            TypeShape::FixedArray { dimensions, .. } if dimensions.len() == 1 => {
                lower_container_element(&descriptor)?
            }
            _ => return Ok(None),
        };
        let IrContainerElement::FixedArray {
            element: source_cell,
            ..
        } = &element
        else {
            return Ok(None);
        };
        if !cell.compatible_with(source_cell) {
            return Ok(None);
        }
        let Ok(view) = self.fixed_memory_view(path, source) else {
            return Ok(None);
        };
        let array = &self.model.arrays[view.array];
        let whole = view.origin == 0
            && view.selectors.is_empty()
            && !view.sliced
            && view.total == array.total;
        let cells_match = match cell {
            IrContainerElement::Real { .. } => array.real,
            _ => !array.real && !array.is_net() && image_cell_width(cell) == Some(array.elem_width),
        };
        if !whole || !cells_match {
            return Ok(None);
        }
        let (array, total) = (view.array, view.total);
        let leaves = self.type_leaves(&element, &descriptor)?;
        let value = self.leaves_temporary(element, descriptor, leaves, site);
        Ok(Some((
            value,
            total,
            vec![
                IrStmt::NativeValueDeclare(value),
                IrStmt::Container(Box::new(IrContainerStmt::FixedToValueItem {
                    array,
                    origin: 0,
                    root: IrValueItemRoot::Value(value),
                    items: Vec::new(),
                })),
            ],
        )))
    }

    /// A lexical value of the type of `source`, a whole one-dimensional
    /// fixed-array variable: a fixed view (a class property, an array of
    /// strings or handles) or an array of packed or real cells, with the
    /// statements that declare it and copy the cells into it. `None` for
    /// other sources.
    pub(super) fn fixed_variable_value(
        &mut self,
        path: &str,
        source: NodeId,
    ) -> Result<Option<(usize, Vec<IrStmt>)>, String> {
        let Some(descriptor) = self.query_descriptor(source).cloned() else {
            return Ok(None);
        };
        let element = match &descriptor.shape {
            TypeShape::FixedArray { dimensions, .. } if dimensions.len() == 1 => {
                lower_container_element(&descriptor)?
            }
            _ => return Ok(None),
        };
        let IrContainerElement::FixedArray { element: cell, .. } = &element else {
            return Ok(None);
        };
        let Some(view) = self.whole_fixed_view(source) else {
            let cell = (**cell).clone();
            return Ok(self
                .fixed_cells_value(path, source, &cell, source)?
                .map(|(value, _, statements)| (value, statements)));
        };
        if !self.view_holds(view, &element) {
            return Ok(None);
        }
        let leaves = self.type_leaves(&element, &descriptor)?;
        let value = self.leaves_temporary(element, descriptor, leaves, source);
        let mut statements = vec![
            IrStmt::NativeValueDeclare(value),
            IrStmt::Container(Box::new(IrContainerStmt::ContainerToValueItem {
                container: view,
                root: IrValueItemRoot::Value(value),
                items: Vec::new(),
            })),
        ];
        statements.extend(self.element_items_to_companions(value)?);
        Ok(Some((value, statements)))
    }

    /// `t = v[k]` or `t = q.pop_back()`: a whole fixed-array element of
    /// container storage (the Table 7-1 default for a missing one) copied
    /// into the whole fixed view `view` (SV 7.6); `None` for other sources.
    pub(in crate::sim::codegen) fn view_from_element(
        &mut self,
        path: &str,
        view: usize,
        rhs: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        let Some(element) = self.element_held_by_view(view, rhs) else {
            return Ok(None);
        };
        let source = self.p30_unwrap_cast(rhs);
        let Some((container, _, slot)) = self.element_source(path, source)? else {
            return Ok(None);
        };
        let value = self.element_value_temporary(element);
        Ok(Some(IrStmt::Block(vec![
            IrStmt::NativeValueDeclare(value),
            IrStmt::Container(Box::new(IrContainerStmt::GetValue {
                container,
                slot,
                value,
            })),
            IrStmt::Container(Box::new(IrContainerStmt::ValueItemToContainer {
                root: IrValueItemRoot::Value(value),
                items: Vec::new(),
                container: view,
            })),
        ])))
    }

    /// `%p` of a whole fixed-array element of container storage whose cells
    /// are queues, dynamic or associative arrays (`afq[k]` of
    /// `int afq[int][2][$]`): copied before the statement into a fixed view
    /// shaped like it, which the pattern prints. `None` where no statement
    /// prelude runs or the operand has effects of its own.
    pub(in crate::sim::codegen) fn element_pattern_view(
        &mut self,
        path: &str,
        node: NodeId,
        descriptor: &TypeDescriptor,
    ) -> Result<Option<usize>, String> {
        if self.container_call_prelude.is_none()
            || self.deferred_display_args
            || !self.side_effect_free(node)
        {
            return Ok(None);
        }
        let Some(selection) = self.record_element_of(node) else {
            return Ok(None);
        };
        let Some(IrContainerElement::FixedArray {
            dimensions,
            element,
        }) = self.container_element_type(selection.container, selection.depth())
        else {
            return Ok(None);
        };
        if !matches!(*element, IrContainerElement::Container { .. }) {
            return Ok(None);
        }
        let view = self.fixed_leaf_temporary(&NativeFixedLeaf {
            path: Vec::new(),
            items: Vec::new(),
            element: *element,
            descriptor: descriptor.clone(),
            dimensions,
        });
        let copy = self
            .view_from_element(path, view, node)?
            .ok_or("fixed-array element has no copy into its view")?;
        let prelude = self
            .container_call_prelude
            .as_mut()
            .ok_or("container call prelude closed while lowering its operand")?;
        prelude.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(view))));
        prelude.push(copy);
        Ok(Some(view))
    }

    /// The member/index path from a record element to `node`, for constant
    /// member and member-array selections (`q[i].m`, `q[i].a[2].s`).
    fn element_member_path(
        &self,
        node: NodeId,
    ) -> Option<(ElementSelection, Vec<AggregatePathPart>)> {
        self.element_member_parts(node)
            .map(|(_, selection, path)| (selection, path))
    }

    /// Whether `node` names a member of a record element of container
    /// storage, or a select inside one, with constant or run-time indices.
    pub(in crate::sim::codegen) fn names_element_member(&self, node: NodeId) -> bool {
        match self.kind(node) {
            // The path may start at a member-array cell of the element
            // (`a[1].e[2].m`).
            NodeKind::Expr(ExprKind::HierPath { parts, refs }) => {
                parts.iter().skip(1).any(|part| !part.is_empty())
                    && refs.first().copied().flatten().is_some_and(|first| {
                        self.record_element_of(first).is_some()
                            || (matches!(self.kind(first), NodeKind::Expr(_))
                                && self.names_element_member(first))
                    })
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, .. }) => {
                self.db.array_select_path(node).is_some_and(|(owner, _)| {
                    self.record_element_of(owner).is_some() || self.names_element_member(owner)
                }) || self.element_cell_select(node).is_some()
                    || self.names_element_member(*base)
            }
            NodeKind::Expr(
                ExprKind::BitSelect { base, .. }
                | ExprKind::PartSelect { base, .. }
                | ExprKind::IndexedPartSelect { base, .. },
            ) => self.names_element_member(*base),
            _ => false,
        }
    }

    /// A queue, dynamic or associative array member of a record element of
    /// container or fixed-array storage (`q[i].m`, `a[1].e[2].q`), or an
    /// element of one (`a[1].m[0]`): only a statement without timing control
    /// binds it (`stage_element_members`). `Some(true)` when the member lies
    /// below a member-array cell of the element; `None` for other nodes.
    pub(in crate::sim::codegen) fn element_container_target(&self, node: NodeId) -> Option<bool> {
        let container_typed = |node: NodeId| {
            matches!(
                self.query_descriptor(node)
                    .map(|descriptor| &descriptor.shape),
                Some(TypeShape::Container { .. })
            )
        };
        let member = |array: NodeId| {
            if !container_typed(array) {
                return None;
            }
            match self.element_member_parts(array) {
                Some((_, _, path)) => Some(
                    path.iter()
                        .any(|part| matches!(part, AggregatePathPart::Index(_))),
                ),
                None => self.names_element_member(array).then_some(false),
            }
        };
        let node = self.p30_unwrap_cast(node);
        match self.kind(node) {
            // The frontend base of an element select may name only the
            // member's declaration; its path child names the member.
            NodeKind::Expr(
                ExprKind::ArraySelect { base, .. } | ExprKind::BitSelect { base, .. },
            ) => member(*base).or_else(|| member(*self.node(node).children.first()?)),
            _ => member(node),
        }
    }

    /// Whether `node` is a member path rooted at a selected array element
    /// (`recs[i].n`), which names no signal of its own.
    pub(in crate::sim::codegen) fn selected_member_path(&self, node: NodeId) -> bool {
        let NodeKind::Expr(ExprKind::HierPath { refs, .. }) = self.kind(node) else {
            return false;
        };
        refs.first().copied().flatten().is_some_and(|first| {
            matches!(
                self.kind(first),
                NodeKind::Expr(ExprKind::ArraySelect { .. } | ExprKind::BitSelect { .. })
            )
        })
    }

    /// `element_member_path` with the node naming the whole element.
    pub(super) fn element_member_parts(
        &self,
        node: NodeId,
    ) -> Option<(NodeId, ElementSelection, Vec<AggregatePathPart>)> {
        match self.kind(node) {
            NodeKind::Expr(ExprKind::HierPath { parts, refs }) => {
                let first = (*refs.first()?)?;
                let members = parts
                    .iter()
                    .skip(1)
                    .filter(|part| !part.is_empty())
                    .map(|part| AggregatePathPart::Member(part.clone()));
                // The first step may itself be an element of a member array
                // of a record element (`q[i].a[1].n`).
                if let Some(selection) = self.record_element_of(first) {
                    let path = members.collect::<Vec<_>>();
                    return (!path.is_empty()).then_some((first, selection, path));
                }
                let (element, selection, mut path) = self.element_member_parts(first)?;
                path.extend(members);
                Some((element, selection, path))
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                if let Some((element, selection, trailing)) = self.element_cell_select(node) {
                    let path = trailing
                        .iter()
                        .map(|index| {
                            Some(AggregatePathPart::Index(
                                i32::try_from(self.eval_bound_i128(*index).ok()?).ok()?,
                            ))
                        })
                        .collect::<Option<Vec<_>>>()?;
                    return Some((element, selection, path));
                }
                // A member array is named by a detached array node; the
                // captured select path gives its owner: the record element,
                // or an element of a member array of it (`q[0].e[1].a[2]`).
                let (element, selection, mut path) = match self.db.array_select_path(node) {
                    Some((owner, members)) => {
                        let (element, selection, mut path) = match self.record_element_of(owner) {
                            Some(selection) => (owner, selection, Vec::new()),
                            None => self.element_member_parts(owner)?,
                        };
                        path.extend(members.iter().cloned().map(AggregatePathPart::Member));
                        (element, selection, path)
                    }
                    None => self.element_member_parts(*base)?,
                };
                for index in indices {
                    path.push(AggregatePathPart::Index(
                        i32::try_from(self.eval_bound_i128(*index).ok()?).ok()?,
                    ));
                }
                Some((element, selection, path))
            }
            NodeKind::Expr(ExprKind::BitSelect { base, index }) => {
                let (element, selection, mut path) = self.element_member_parts(*base)?;
                path.push(AggregatePathPart::Index(
                    i32::try_from(self.eval_bound_i128(*index).ok()?).ok()?,
                ));
                Some((element, selection, path))
            }
            _ => None,
        }
    }

    /// A fresh read of the leaf at `path` of the whole record element
    /// `element`; `None` when the element has no such leaf.
    pub(super) fn element_path_read(
        &mut self,
        path: &str,
        element: NodeId,
        leaf_path: &[AggregatePathPart],
    ) -> Result<Option<LeafValue>, String> {
        let Some(selection) = self.record_element_of(element) else {
            return Ok(None);
        };
        let leaves = self.element_scalar_leaves(selection.container, selection.depth())?;
        let Some(leaf) = leaves.into_iter().find(|leaf| leaf.path == leaf_path) else {
            return Ok(None);
        };
        let name = self.element_access(path, &selection, &leaf, false)?;
        Ok(Some(element_leaf_value(name, leaf.ty)))
    }

    /// The record element leaf named by `node`; `None` for a sub-record, a
    /// selection inside a packed leaf, or anything that is not an element
    /// member.
    fn element_leaf(&self, node: NodeId) -> Result<Option<(ElementSelection, NativeLeaf)>, String> {
        let Some((selection, path)) = self.element_member_path(node) else {
            return Ok(None);
        };
        let (_, _, leaves) = self.element_leaves(selection.container, selection.depth())?;
        if let Some(leaf) = leaves
            .containers
            .iter()
            .find(|leaf| path.starts_with(&leaf.path))
        {
            // A staged member is an ordinary container for the statement.
            let staged = self
                .element_member_parts(node)
                .is_some_and(|(element, _, _)| {
                    self.staged_element_members
                        .contains_key(&(element, aggregate_path_suffix(&leaf.path)))
                });
            if staged {
                return Ok(None);
            }
            return Err(unstaged_member_error(&leaf.path));
        }
        if let Some(leaf) = fixed_item_leaf(&leaves.fixed, &path) {
            return Ok(Some((selection, leaf)));
        }
        if leaves
            .fixed
            .iter()
            .any(|leaf| leaf.path.starts_with(&path) || path.starts_with(&leaf.path))
        {
            return Ok(None);
        }
        let leaves = leaves.scalars;
        if let Some(leaf) = leaves.iter().find(|leaf| leaf.path == path) {
            return Ok(Some((selection, leaf.clone())));
        }
        // A select inside a packed leaf, or a byte of a string leaf
        // (`container_string_byte`).
        if leaves.iter().any(|leaf| {
            leaf.path.starts_with(&path)
                || (path.starts_with(&leaf.path)
                    && matches!(leaf.ty, IrClassFieldType::Packed { .. }))
                || (path.len() == leaf.path.len() + 1
                    && path.starts_with(&leaf.path)
                    && leaf.ty == IrClassFieldType::String)
        }) {
            return Ok(None);
        }
        Err(format!(
            "container element selection `{}` does not name a member",
            aggregate_path_suffix(&path)
        ))
    }

    /// Kind of the element leaf named by `node`, for classification.
    pub(in crate::sim::codegen) fn element_leaf_kind(
        &self,
        node: NodeId,
    ) -> Option<IrClassFieldType> {
        self.element_leaf(node)
            .ok()
            .flatten()
            .map(|(_, leaf)| leaf.ty)
    }

    /// The element and leaf a nonblocking write of `node` stores to: the
    /// leaf itself or the packed leaf a select chain is inside; `None` for a
    /// whole sub-record or member array.
    pub(in crate::sim::codegen) fn element_nba_leaf(
        &self,
        node: NodeId,
    ) -> Result<Option<(ElementSelection, NativeLeaf)>, String> {
        if let Some((_, selection, leaf, _)) = self.element_leaf_select(node)? {
            return Ok(Some((selection, leaf)));
        }
        // A whole container member takes the sub-record path.
        if self.element_container_member(node) {
            return Ok(None);
        }
        if let Some(found) = self.element_leaf(node)? {
            return Ok(Some(found));
        }
        match self.kind(node) {
            NodeKind::Expr(
                ExprKind::BitSelect { base, .. }
                | ExprKind::PartSelect { base, .. }
                | ExprKind::IndexedPartSelect { base, .. },
            ) => self.element_nba_leaf(*base),
            NodeKind::Expr(ExprKind::ArraySelect { base, .. })
                if self.db.array_select_path(node).is_none() =>
            {
                self.element_nba_leaf(*base)
            }
            _ => Ok(None),
        }
    }

    /// Whether `node` names a whole container member of a record element.
    fn element_container_member(&self, node: NodeId) -> bool {
        self.element_member_path(node)
            .is_some_and(|(selection, member)| {
                self.element_leaves(selection.container, selection.depth())
                    .is_ok_and(|(_, _, leaves)| {
                        leaves.containers.iter().any(|leaf| leaf.path == member)
                    })
            })
    }

    /// The selection, member path and scalar and container leaves of a whole
    /// sub-record, member array or container member of a record element.
    #[allow(clippy::type_complexity)]
    pub(in crate::sim::codegen) fn element_member_leaves(
        &self,
        path: &str,
        node: NodeId,
    ) -> Result<
        (
            ElementSelection,
            Vec<AggregatePathPart>,
            Vec<NativeLeaf>,
            Vec<NativeContainerLeaf>,
        ),
        String,
    > {
        let not_supported = || {
            format!(
                "a nonblocking assignment to this selection of a record element in `{path}` is not supported; assign its members or the whole element"
            )
        };
        let (selection, prefix) = self.element_member_path(node).ok_or_else(not_supported)?;
        let (_, _, leaves) = self.element_leaves(selection.container, selection.depth())?;
        let mut scalars = leaves
            .scalars
            .into_iter()
            .filter(|leaf| leaf.path.starts_with(&prefix))
            .collect::<Vec<_>>();
        for fixed in &leaves.fixed {
            if fixed.path.starts_with(&prefix) || prefix.starts_with(&fixed.path) {
                scalars.extend(
                    fixed_leaf_items(fixed)?
                        .into_iter()
                        .filter(|leaf| leaf.path.starts_with(&prefix)),
                );
            }
        }
        let containers = leaves
            .containers
            .into_iter()
            .filter(|leaf| leaf.path.starts_with(&prefix))
            .collect::<Vec<_>>();
        if scalars.is_empty() && containers.is_empty() {
            return Err(not_supported());
        }
        Ok((selection, prefix, scalars, containers))
    }

    /// A native temporary of the element type and the descriptor of the
    /// member at `prefix`.
    pub(in crate::sim::codegen) fn element_nba_temporary(
        &mut self,
        selection: ElementSelection,
        source: NodeId,
        prefix: &[AggregatePathPart],
    ) -> Result<(usize, TypeDescriptor), String> {
        let temporary = self.element_temporary(selection.container, selection.depth(), source)?;
        let layout = self.native_layout_of_value(temporary)?;
        let descriptor = Self::descriptor_at_path(&layout.descriptor, prefix)
            .ok_or("record element member has no type")?;
        Ok((temporary, descriptor))
    }

    /// A read access to `leaf` that shares a member NBA's captured `slot`.
    pub(in crate::sim::codegen) fn element_nba_access(
        &mut self,
        path: &str,
        selection: &ElementSelection,
        slot: &IrValueSlot,
        leaf: &NativeLeaf,
    ) -> Result<String, String> {
        self.element_nba_target = Some(slot.clone());
        let name = self.element_access(path, selection, leaf, false);
        self.element_nba_target = None;
        name
    }

    /// The element slot of a member NBA with its run-time indices captured
    /// once, in locals declared by `statements`: the locator and the typed
    /// access share them.
    pub(in crate::sim::codegen) fn element_nba_slot(
        &mut self,
        path: &str,
        selection: &ElementSelection,
        statements: &mut Vec<IrStmt>,
    ) -> Result<IrValueSlot, String> {
        let mut slot = self.lower_element_slot(path, selection)?;
        let IrValueSlot::Element { indices, .. } = &mut slot else {
            unreachable!("element selections lower to element slots");
        };
        for index in indices.iter_mut() {
            if matches!(index.kind(), IrExprKind::Const(_)) {
                continue;
            }
            let name = format!("_llg_nba_index_{}", self.native_copy_sequence);
            self.native_copy_sequence += 1;
            let (width, signed) = (index.width, index.signed);
            statements.push(IrStmt::DeclLocal {
                name: name.clone(),
                width,
                signed,
                two_state: false,
                init: Some(Box::new(index.clone())),
            });
            *index = IrExpr::new(IrExprKind::LocalRead(name), width, signed, None);
        }
        Ok(slot)
    }

    /// Whether `node` names a whole packed leaf of a container record
    /// element.
    pub(in crate::sim::codegen) fn element_packed_leaf(&self, node: NodeId) -> bool {
        self.names_element_member(node)
            && matches!(
                self.element_leaf_kind(node),
                Some(IrClassFieldType::Packed { .. })
            )
    }

    /// `recs[i].a[1][k]`: the frontend flattens a bit of a packed element
    /// of a member array into one select. Returns the array node, the
    /// packed leaf and the indices that select inside it.
    #[allow(clippy::type_complexity)]
    fn element_leaf_select(
        &self,
        node: NodeId,
    ) -> Result<Option<(NodeId, ElementSelection, NativeLeaf, Vec<NodeId>)>, String> {
        let NodeKind::Expr(ExprKind::ArraySelect { base, indices }) = self.kind(node) else {
            return Ok(None);
        };
        let (selection, mut path, indices) = match self.db.array_select_path(node) {
            // The owner is the record element or an element of a member
            // array of it (`q[0].e[1].a[2][0]`).
            Some((owner, members)) => {
                let (selection, mut path) = match self.record_element_of(owner) {
                    Some(selection) => (selection, Vec::new()),
                    None => match self.element_member_parts(owner) {
                        Some((_, selection, path)) => (selection, path),
                        None => return Ok(None),
                    },
                };
                path.extend(members.iter().cloned().map(AggregatePathPart::Member));
                (selection, path, indices.clone())
            }
            // A flattened select below a fixed-array element
            // (`qf[1][2][4]` of `logic [7:0] qf[$][3]`).
            None => match self.element_cell_select(node) {
                Some((_, selection, trailing)) => (selection, Vec::new(), trailing),
                None => return Ok(None),
            },
        };
        let (_, _, leaves) = self.element_leaves(selection.container, selection.depth())?;
        for position in 0..=indices.len() {
            if let Some(leaf) = leaves.scalars.iter().find(|leaf| leaf.path == path) {
                let trailing = indices[position..].to_vec();
                return Ok((!trailing.is_empty()
                    && matches!(leaf.ty, IrClassFieldType::Packed { .. }))
                .then(|| (*base, selection, leaf.clone(), trailing)));
            }
            let Some(index) = indices
                .get(position)
                .and_then(|index| self.eval_bound_i128(*index).ok())
                .and_then(|index| i32::try_from(index).ok())
            else {
                return Ok(None);
            };
            path.push(AggregatePathPart::Index(index));
        }
        Ok(None)
    }

    /// Packed steps of the selects inside a leaf named by
    /// [`Self::element_leaf_select`], with the leaf's access and width.
    pub(in crate::sim::codegen) fn element_leaf_select_steps(
        &mut self,
        path: &str,
        node: NodeId,
        write: bool,
    ) -> Result<
        Option<(
            String,
            IrClassFieldType,
            Vec<crate::sim::ir::IrPackedSelect>,
        )>,
        String,
    > {
        let Some((array, selection, leaf, trailing)) = self.element_leaf_select(node)? else {
            return Ok(None);
        };
        let IrClassFieldType::Packed { width, .. } = leaf.ty else {
            return Ok(None);
        };
        let name = self.element_access(path, &selection, &leaf, write)?;
        let mut width = width;
        let steps = self.packed_steps_of_elements(path, array, trailing, &mut width)?;
        Ok(Some((name, leaf.ty, steps)))
    }

    /// A fresh access to the element leaf named by `node`. A `write` access
    /// creates a missing associative entry and publishes the store.
    pub(in crate::sim::codegen) fn element_leaf_symbol(
        &mut self,
        path: &str,
        node: NodeId,
        write: bool,
    ) -> Result<Option<(String, IrClassFieldType)>, String> {
        let Some((selection, leaf)) = self.element_leaf(node)? else {
            return Ok(None);
        };
        let name = self.element_access(path, &selection, &leaf, write)?;
        Ok(Some((name, leaf.ty)))
    }

    /// Every scalar leaf of the sub-record or member array that `node`
    /// selects with constant indices inside a record element of container
    /// storage (`q[i].e`, `a["k"].r.e[1]`), read in place in declaration
    /// order with paths relative to `node`. `None` for other operands, an
    /// operand with side effects (each read evaluates the element locator)
    /// and a selection holding a container or a member array the element
    /// keeps in one item.
    pub(in crate::sim::codegen) fn element_member_leaf_reads(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<LeafReads>, String> {
        if !self.side_effect_free(node) {
            return Ok(None);
        }
        let Some((_, selection, prefix, _)) = self.element_subrecord(node) else {
            return self.element_member_run_leaf_reads(path, node);
        };
        let (_, _, leaves) = self.element_leaves(selection.container, selection.depth())?;
        let overlaps =
            |leaf: &[AggregatePathPart]| leaf.starts_with(&prefix) || prefix.starts_with(leaf);
        if leaves.fixed.iter().any(|leaf| overlaps(&leaf.path))
            || leaves.containers.iter().any(|leaf| overlaps(&leaf.path))
        {
            return Ok(None);
        }
        let mut reads = Vec::new();
        for leaf in leaves.scalars {
            if !leaf.path.starts_with(&prefix) {
                continue;
            }
            let name = self.element_access(path, &selection, &leaf, false)?;
            reads.push((
                leaf.path[prefix.len()..].to_vec(),
                element_leaf_value(name, leaf.ty),
            ));
        }
        Ok((!reads.is_empty()).then_some(reads))
    }

    /// The packed image of a record of integral members that `node` selects
    /// whole below a record or unpacked-array element of container storage
    /// (`qa[0][1]`, `qa[0][i]` of `ii_t qa[$][2]`): its leaves read in place,
    /// joined in the record's packed layout, so it reads, compares and
    /// assigns as one integral value. `None` for other operands.
    pub(in crate::sim::codegen) fn element_cell_image(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        let Some(descriptor) = self.query_descriptor(node).cloned() else {
            return Ok(None);
        };
        if !matches!(descriptor.shape, TypeShape::Aggregate(_))
            || Self::fixed_descriptor_width(&descriptor).is_none()
        {
            return Ok(None);
        }
        let Some(reads) = self.element_member_leaf_reads(path, node)? else {
            return Ok(None);
        };
        Ok(Self::record_image_of_reads(&descriptor, reads))
    }

    /// The packed image of the record of integral members that element
    /// `index` of container `container` holds (`d[k]` of `p_t d[]`), read in
    /// place as [`Self::element_cell_image`] reads a cell. `None` when the
    /// element is no such record.
    pub(in crate::sim::codegen) fn container_element_image(
        &mut self,
        path: &str,
        container: usize,
        index: IrExpr,
    ) -> Result<Option<IrExpr>, String> {
        let selection = ElementSelection {
            container,
            selector: ElementSelector::Indices(Vec::new()),
        };
        // The accesses take the lowered index, as a queued write's do.
        let outer = self.element_nba_target.replace(IrValueSlot::Element {
            indices: vec![index],
            key: None,
        });
        let image = self.selection_image(path, &selection, 1);
        self.element_nba_target = outer;
        image
    }

    /// [`Self::container_element_image`] of the record element that `node`
    /// selects (`d[k]`, `q[i][j]`), for an operand without side effects.
    pub(in crate::sim::codegen) fn record_element_image(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        if !self.side_effect_free(node) {
            return Ok(None);
        }
        let Some(selection) = self.record_element_of(node) else {
            return Ok(None);
        };
        self.selection_image(path, &selection, selection.depth())
    }

    /// The packed image of the record element `selection` names at nesting
    /// `depth` of its container.
    fn selection_image(
        &mut self,
        path: &str,
        selection: &ElementSelection,
        depth: usize,
    ) -> Result<Option<IrExpr>, String> {
        let Ok((_, descriptor, leaves)) = self.element_leaves(selection.container, depth) else {
            return Ok(None);
        };
        if !matches!(descriptor.shape, TypeShape::Aggregate(_))
            || Self::fixed_descriptor_width(&descriptor).is_none()
            || leaves.scalars.is_empty()
            || !leaves.fixed.is_empty()
            || !leaves.containers.is_empty()
        {
            return Ok(None);
        }
        let mut reads = Vec::with_capacity(leaves.scalars.len());
        for leaf in &leaves.scalars {
            let name = self.element_access(path, selection, leaf, false)?;
            reads.push((leaf.path.clone(), element_leaf_value(name, leaf.ty)));
        }
        Ok(Self::record_image_of_reads(&descriptor, reads))
    }

    /// The leaves of a record of type `descriptor` joined in its packed
    /// layout; `None` unless they are integral and tile it exactly once.
    fn record_image_of_reads(descriptor: &TypeDescriptor, reads: LeafReads) -> Option<IrExpr> {
        let width = Self::fixed_descriptor_width(descriptor)?;
        let mut pieces = Vec::with_capacity(reads.len());
        for (leaf, value) in reads {
            let LeafValue::Packed(value) = value else {
                return None;
            };
            let (member, lsb) = Self::fixed_descriptor_path(descriptor, &leaf)?;
            let member_width = Self::fixed_descriptor_width(&member)?;
            pieces.push((lsb, IrExpr::convert_to(value, member_width, false)));
        }
        // The leaves tile the packed value exactly once (no union overlay).
        pieces.sort_by_key(|piece| std::cmp::Reverse(piece.0));
        let mut top = width;
        for (lsb, piece) in &pieces {
            if lsb.checked_add(piece.width) != Some(top) {
                return None;
            }
            top = *lsb;
        }
        if top != 0 {
            return None;
        }
        Some(IrExpr::new(
            IrExprKind::Concat {
                parts: pieces.into_iter().map(|(_, piece)| piece).collect(),
            },
            width,
            false,
            None,
        ))
    }

    /// [`Self::element_member_leaf_reads`] for a selection with a run-time
    /// index below the element (`q[i].e[k]`): every leaf is read through the
    /// selection's locator, which finds the selected cell at each read.
    fn element_member_run_leaf_reads(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<LeafReads>, String> {
        let Some((SelectRoot::Element(_), steps)) = self.selected_steps(node) else {
            return Ok(None);
        };
        if !steps.iter().any(|step| matches!(step, SelectStep::Run(_))) {
            return Ok(None);
        }
        let Some(descriptor) = self.query_descriptor(node).cloned() else {
            return Ok(None);
        };
        let element = lower_container_element(&descriptor)?;
        let mut leaves = NativeLeaves::default();
        collect_native_leaves(
            &descriptor,
            &element,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut leaves,
        )?;
        if !leaves.fixed.is_empty() || !leaves.containers.is_empty() || leaves.scalars.is_empty() {
            return Ok(None);
        }
        let (receiver, items) = self.element_member_run_locator(path, node, false)?;
        let mut reads = Vec::with_capacity(leaves.scalars.len());
        for leaf in leaves.scalars {
            let name = format!("_llg_access_{}", self.model.native_accesses.len());
            self.model
                .native_accesses
                .push(crate::sim::ir::IrNativeAccess {
                    name: name.clone(),
                    receiver: receiver.clone(),
                    kind: IrNativeAccessKind::ElementItem { ty: leaf.ty },
                    site: None,
                    item_path: [items.as_slice(), leaf.items.as_slice()].concat(),
                    function: self.cur_fn_ir,
                });
            reads.push((leaf.path, element_leaf_value(name, leaf.ty)));
        }
        Ok(Some(reads))
    }

    /// Every leaf of the whole record element named by `node`, read in
    /// declaration order with paths relative to the element; `None` when
    /// `node` is not a whole record element of container storage. Each read
    /// re-evaluates the element locator, so it must be free of side effects.
    pub(super) fn container_record_leaf_reads(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<LeafReads>, String> {
        let Some(selection) = self.record_element_of(node) else {
            return Ok(None);
        };
        if !self.side_effect_free(node) {
            return Err(format!(
                "a container record element compared in `{path}` must be selected without side effects"
            ));
        }
        let (_, _, leaves) = self.element_leaves(selection.container, selection.depth())?;
        if !leaves.fixed.is_empty() {
            return Ok(None);
        }
        if let Some(leaf) = leaves.containers.first() {
            return Err(format!(
                "a container record element with queue or dynamic-array member `{}` cannot be read member by member in `{path}`",
                aggregate_path_suffix(&leaf.path)
            ));
        }
        let leaves = leaves.scalars;
        let mut reads = Vec::with_capacity(leaves.len());
        for leaf in leaves {
            let name = self.element_access(path, &selection, &leaf, false)?;
            reads.push((leaf.path, element_leaf_value(name, leaf.ty)));
        }
        Ok(Some(reads))
    }

    /// Every leaf of a whole record element with queue or dynamic-array
    /// members, read from a copy that `setup` makes in a lexical temporary
    /// (its container members become the temporary's companions); `None`
    /// for other operands.
    pub(super) fn container_record_staged_reads(
        &mut self,
        path: &str,
        node: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<LeafReads>, String> {
        let Some(selection) = self.record_element_of(node) else {
            return Ok(None);
        };
        let (_, _, leaves) = self.element_leaves(selection.container, selection.depth())?;
        if leaves.containers.is_empty() && leaves.fixed.is_empty() {
            return Ok(None);
        }
        // The copy evaluates the element's locator once.
        let (temporary, copy) = self
            .element_copy(path, node)?
            .ok_or("container record element has no element copy")?;
        setup.extend(copy);
        let target = NativeEndpoint::Value {
            value: temporary,
            prefix: Vec::new(),
        };
        let mut reads = Vec::new();
        for (leaf_path, leaf) in self.endpoint_leaves(&target)? {
            reads.push((leaf_path, self.endpoint_leaf_read(&leaf)?));
        }
        Ok(Some(reads))
    }

    /// The element and queue or dynamic-array member path that `node` names:
    /// the member itself (`q[i].m`, a method receiver or whole operand) or a
    /// select of it (`q[i].m[j]`, whose frontend base is the member's
    /// declaration and whose select path names the element).
    fn element_member_container_parts(
        &self,
        node: NodeId,
    ) -> Option<(NodeId, Vec<AggregatePathPart>)> {
        let select = matches!(
            self.kind(node),
            NodeKind::Expr(ExprKind::ArraySelect { .. })
        )
        .then(|| self.db.array_select_path(node))
        .flatten();
        let (element, path) = match select {
            Some((owner, members)) => (
                owner,
                members
                    .iter()
                    .cloned()
                    .map(AggregatePathPart::Member)
                    .collect(),
            ),
            None => {
                let (element, _, path) = self.element_member_parts(node)?;
                (element, path)
            }
        };
        let selection = self.record_element_of(element)?;
        let (_, _, leaves) = self
            .element_leaves(selection.container, selection.depth())
            .ok()?;
        if leaves.containers.iter().any(|leaf| leaf.path == path) {
            return Some((element, path));
        }
        // A cell of a member array of containers (`r[0].q[1]` of a member
        // `int q[2][$]`) is named whole with its constant indices.
        let (cell, _, path) = self.element_member_parts(node)?;
        (cell == element && leaves.containers.iter().any(|leaf| leaf.path == path))
            .then_some((element, path))
    }

    /// Whether `node` names a queue or dynamic-array member of a container
    /// element (`q[i].m`, `af[k][1]` of `af[int][2][$]`), or a select of one.
    pub(in crate::sim::codegen) fn is_element_member_container(&self, node: NodeId) -> bool {
        self.element_member_container_parts(node).is_some()
            || self.element_member_run_select(node).is_some()
    }

    /// The diagnostic for a queue or dynamic-array member of a container
    /// record element (or a method call on one) used where no statement
    /// staged it.
    pub(in crate::sim::codegen) fn unstaged_element_member(&self, node: NodeId) -> Option<String> {
        let node = match self.kind(node) {
            NodeKind::MethodCall {
                receiver: Some(receiver),
                ..
            } => *receiver,
            _ => node,
        };
        self.element_member_container_parts(node)
            .map(|(_, path)| path)
            .or_else(|| {
                self.element_member_run_select(node)
                    .map(|(_, path, ..)| path)
            })
            .map(|path| unstaged_member_error(&path))
    }

    /// The staged container of the element member that `node` names.
    pub(in crate::sim::codegen) fn staged_element_member(&self, node: NodeId) -> Option<usize> {
        if self.staged_element_members.is_empty() {
            return None;
        }
        if let Some(staged) = self
            .staged_element_members
            .get(&(node, RUN_TIME_MEMBER.to_owned()))
        {
            return Some(*staged);
        }
        let (element, _, path) = self.element_member_parts(node)?;
        self.staged_element_members
            .get(&(element, aggregate_path_suffix(&path)))
            .copied()
    }

    /// The staged container of member `members` of element `owner`, for a
    /// select whose frontend base is the member's declaration.
    pub(in crate::sim::codegen) fn staged_owner_member(
        &self,
        owner: NodeId,
        members: &[String],
    ) -> Option<usize> {
        if self.staged_element_members.is_empty() {
            return None;
        }
        let path = members
            .iter()
            .cloned()
            .map(AggregatePathPart::Member)
            .collect::<Vec<_>>();
        self.staged_element_members
            .get(&(owner, aggregate_path_suffix(&path)))
            .copied()
    }

    /// Collect the element member containers below `node`; `mutated` marks
    /// a write position (an assignment target or an increment operand).
    fn collect_staged_members(
        &self,
        node: NodeId,
        mutated: bool,
        out: &mut Vec<StagedMember>,
        nested: &mut Vec<(NodeId, ElementSelection, bool)>,
    ) {
        // An array nested in a member-array cell of a native value has no
        // companion container; its run-time indices are read before it is
        // bound.
        if let Some(slot) = self.value_slot_member(node) {
            match out
                .iter_mut()
                .find(|member| member.slot && member.node == node)
            {
                Some(member) => member.mutated |= mutated,
                None => out.push(StagedMember {
                    element: node,
                    path: Vec::new(),
                    mutated,
                    node,
                    run_time: false,
                    slot: true,
                }),
            }
            for index in slot.indices {
                self.collect_staged_members(index, false, out, nested);
            }
            return;
        }
        // A queue or dynamic array nested in an element of a string-keyed
        // array has no other access form; it is staged wherever it is named.
        if let Some(selection) = self.nested_element_selection(node) {
            if let ElementSelector::Key(key) = selection.selector {
                nested.push((node, selection, mutated));
                self.collect_staged_members(key, false, out, nested);
                return;
            }
            // An associative array has no direct element path either.
            if self.selects_associative(&selection) {
                if let ElementSelector::Indices(indices) = &selection.selector {
                    for index in self.selection_index_reads(indices) {
                        self.collect_staged_members(index, false, out, nested);
                    }
                }
                nested.push((node, selection, mutated));
                return;
            }
        }
        // `afq[k][i]`: a run-time index selects the member; the element's
        // selector and the indices are read before it is bound.
        if let Some((element, path, indices, _)) = self.element_member_run_select(node) {
            if let Some(member) = out
                .iter_mut()
                .find(|member| member.run_time && member.node == node)
            {
                member.mutated |= mutated;
            } else {
                out.push(StagedMember {
                    element,
                    path,
                    mutated,
                    node,
                    run_time: true,
                    slot: false,
                });
            }
            if let Some(selection) = self.record_element_of(element) {
                if let ElementSelector::Indices(selectors) = &selection.selector {
                    for index in self.selection_index_reads(selectors) {
                        self.collect_staged_members(index, false, out, nested);
                    }
                }
            }
            for index in indices {
                self.collect_staged_members(index, false, out, nested);
            }
            return;
        }
        if let Some((element, path)) = self.element_member_container_parts(node) {
            if let Some(member) = out
                .iter_mut()
                .find(|member| !member.run_time && member.element == element && member.path == path)
            {
                member.mutated |= mutated;
            } else {
                out.push(StagedMember {
                    element,
                    path,
                    mutated,
                    node,
                    run_time: false,
                    slot: false,
                });
            }
            // A select's indices are read before the member is written.
            if matches!(
                self.kind(node),
                NodeKind::Expr(ExprKind::ArraySelect { .. })
            ) {
                let NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) = self.kind(node) else {
                    unreachable!("checked above");
                };
                for index in indices.clone() {
                    self.collect_staged_members(index, false, out, nested);
                }
            }
            return;
        }
        let children = self.node(node).children.clone();
        match self.kind(node) {
            // The target's base chain is written; its indices are read.
            NodeKind::Expr(
                ExprKind::ArraySelect { base, .. }
                | ExprKind::BitSelect { base, .. }
                | ExprKind::PartSelect { base, .. }
                | ExprKind::IndexedPartSelect { base, .. },
            ) if mutated => {
                let base = *base;
                let indices = match self.kind(node) {
                    NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) => indices.clone(),
                    _ => Vec::new(),
                };
                for child in children {
                    // A flattened select keeps its outer select as a child.
                    let chain = !indices.contains(&child)
                        && matches!(
                            self.kind(child),
                            NodeKind::Expr(
                                ExprKind::ArraySelect { .. }
                                    | ExprKind::BitSelect { .. }
                                    | ExprKind::HierPath { .. }
                            )
                        );
                    self.collect_staged_members(child, child == base || chain, out, nested);
                }
            }
            // A slice of a queue nested in an element (`qq[0][1:2]`) reads
            // the queue through its alias.
            NodeKind::Expr(ExprKind::PartSelect { base, .. }) => {
                let base = *base;
                for child in children {
                    if child != base || !self.stage_whole_read(child, out, nested) {
                        self.collect_staged_members(child, false, out, nested);
                    }
                }
            }
            // A member of an element of the staged container (`a[1].q[0].s`).
            NodeKind::Expr(ExprKind::HierPath { .. }) if mutated => {
                for child in children {
                    self.collect_staged_members(child, true, out, nested);
                }
            }
            NodeKind::MethodCall {
                name,
                receiver: Some(receiver),
                ..
            } => {
                let changes = MUTATING_CONTAINER_METHODS.contains(&name.as_str());
                let receiver = *receiver;
                // A nested element's `size()` has a direct query; any other
                // method runs on its alias (SV 7.5.1, 7.10.2, 7.12).
                let staged_receiver = (name != "size")
                    .then(|| self.nested_element_selection(receiver))
                    .flatten();
                // A nested element pushed or inserted whole is read once.
                let pushes = matches!(name.as_str(), "push_back" | "push_front" | "insert");
                for child in children {
                    if pushes && child != receiver && self.stage_whole_read(child, out, nested) {
                        continue;
                    }
                    if child == receiver {
                        if let Some(selection) = &staged_receiver {
                            if let ElementSelector::Indices(indices) = &selection.selector {
                                for index in self.selection_index_reads(indices) {
                                    self.collect_staged_members(index, false, out, nested);
                                }
                                nested.push((receiver, selection.clone(), changes));
                                continue;
                            }
                        }
                    }
                    self.collect_staged_members(child, child == receiver && changes, out, nested);
                }
            }
            // A selector that calls a function in a lazy operand must not run
            // when the operand is skipped: the operand stages it.
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::LogicalAnd | Operation::LogicalOr | Operation::Conditional,
                operands,
                ..
            }) => {
                let lazy = operands.get(1..).unwrap_or_default().to_vec();
                for child in children {
                    if !lazy.contains(&child) {
                        self.collect_staged_members(child, false, out, nested);
                        continue;
                    }
                    // What an operand does not name the operands in it do not.
                    let outer = self.no_called_selectors.get();
                    if !outer && self.names_called_selector(child) {
                        self.deferred_selectors.set(true);
                        continue;
                    }
                    self.no_called_selectors.set(true);
                    self.collect_staged_members(child, false, out, nested);
                    self.no_called_selectors.set(outer);
                }
            }
            // A member passed to an output, inout or ref formal is written
            // after the call. A nested element passed whole to an
            // input formal is read once.
            NodeKind::FuncCall { callee, .. } => {
                let directions: Vec<DbDirection> = callee
                    .map(|callee| {
                        self.node(callee)
                            .children
                            .iter()
                            .filter_map(|formal| match self.kind(*formal) {
                                NodeKind::FuncArg { direction, .. } => Some(*direction),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let positional = directions.len() == children.len();
                for (position, child) in children.into_iter().enumerate() {
                    let direction = positional.then(|| directions[position]);
                    if direction == Some(DbDirection::Input)
                        && self.stage_whole_read(child, out, nested)
                    {
                        continue;
                    }
                    // A nested element passed whole to an output or inout
                    // formal: the call copies the alias in and out. A `ref`
                    // formal binds the alias (a live one for a task, see
                    // `stage_nested_elements`); a form the call cannot take
                    // rejects where the call is lowered.
                    let by_reference = direction == Some(DbDirection::Ref);
                    if matches!(direction, Some(DbDirection::Output | DbDirection::Inout))
                        || by_reference
                    {
                        // The frontend wraps the actual in an assignment.
                        let actual = match self.kind(child) {
                            NodeKind::Expr(ExprKind::Operation {
                                op: Operation::Assignment,
                                operands,
                                ..
                            }) => operands.first().copied().unwrap_or(child),
                            _ => child,
                        };
                        if let Some(selection) = self.nested_element_selection(actual) {
                            if let ElementSelector::Indices(indices) = &selection.selector {
                                for index in self.selection_index_reads(indices) {
                                    self.collect_staged_members(index, false, out, nested);
                                }
                                nested.push((actual, selection, true));
                                continue;
                            }
                        }
                        // The copies bind the levels themselves.
                        if !by_reference && self.copied_out_nested_element(actual) {
                            if let NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) =
                                self.kind(actual)
                            {
                                for index in indices.clone() {
                                    self.collect_staged_members(index, false, out, nested);
                                }
                            }
                            continue;
                        }
                    }
                    // An input actual is only read: the callee may change
                    // the array through another name.
                    let changes = direction != Some(DbDirection::Input);
                    self.collect_staged_members(child, changes, out, nested);
                }
            }
            NodeKind::Expr(ExprKind::Operation {
                op:
                    Operation::Assignment
                    | Operation::PostIncrement
                    | Operation::PreIncrement
                    | Operation::PostDecrement
                    | Operation::PreDecrement,
                ..
            }) => {
                for (position, child) in children.into_iter().enumerate() {
                    self.collect_staged_members(child, position == 0, out, nested);
                }
            }
            // A nested element compared whole (SV 7.6, 11.4.5) or named as
            // an item of an unpacked array concatenation (SV 10.10) is read
            // through its alias.
            NodeKind::Expr(ExprKind::Operation {
                op:
                    Operation::Equal
                    | Operation::NotEqual
                    | Operation::CaseEqual
                    | Operation::CaseNotEqual
                    | Operation::Concat,
                ..
            }) => {
                for child in children {
                    if !self.stage_whole_read(child, out, nested) {
                        self.collect_staged_members(child, false, out, nested);
                    }
                }
            }
            // A nested element printed whole (`%p`), also into a string, is
            // read through its alias; a report formatted after its statement
            // (`$strobe`, `$monitor`) binds it where it prints.
            NodeKind::SysCall { name }
                if crate::sim::codegen::lowering::statements::immediate_display_task(name)
                    || crate::sim::codegen::lowering::statements::deferred_display_task(name)
                    || crate::sim::codegen::lowering::statements::string_format_task(name) =>
            {
                for child in children {
                    if !self.stage_whole_read(child, out, nested) {
                        self.collect_staged_members(child, false, out, nested);
                    }
                }
            }
            _ => {
                for child in children {
                    self.collect_staged_members(child, false, out, nested);
                }
            }
        }
    }

    /// Stage the queue and dynamic-array members of container record
    /// elements that statement `h` names (`q[i].m.push_back(x)`,
    /// `x = q[i].m[j]`, `q[i].m = v`) in lexical containers: each is an
    /// alias of the member's own storage, bound before the statement, so
    /// container operations work on it unchanged, and a member the statement
    /// can change publishes to its container after it. Returns the
    /// statements to run before and after `h`; the caller ends the staging
    /// with `end_element_member_staging`.
    pub(in crate::sim::codegen) fn stage_element_members(
        &mut self,
        path: &str,
        h: NodeId,
    ) -> Result<(Vec<IrStmt>, Vec<IrStmt>), String> {
        let mut members = Vec::new();
        let mut nested = Vec::new();
        self.collect_statement_members(h, &mut members, &mut nested);
        if matches!(
            self.kind(h),
            NodeKind::Stmt(StmtKind::Assign {
                blocking: false,
                ..
            })
        ) && (members.iter().any(|member| member.mutated)
            || nested.iter().any(|(_, _, mutated)| *mutated))
        {
            return Err(format!(
                "nonblocking assignment to a queue or dynamic-array member of a container record element in `{path}` is not supported"
            ));
        }
        self.build_staging(path, members, nested, Some(h), StageRoot::Statement(h))
    }

    /// Collect what statement `h` stages.
    fn collect_statement_members(
        &self,
        h: NodeId,
        members: &mut Vec<StagedMember>,
        nested: &mut Vec<(NodeId, ElementSelection, bool)>,
    ) {
        match self.kind(h) {
            NodeKind::Stmt(StmtKind::Assign { blocking, .. }) => {
                let blocking = *blocking;
                let children = self.node(h).children.clone();
                for (position, child) in children.into_iter().enumerate() {
                    // A hoisted value already ran with its own staging.
                    if position == 1 && self.hoisted_source == Some(child) {
                        continue;
                    }
                    // A nonblocking write of a whole member is queued from
                    // the source, without an alias of the target.
                    if position == 0 && !blocking && self.element_container_member(child) {
                        continue;
                    }
                    // A nested element assigned whole (`row = qq[i]`) is read
                    // from its alias.
                    if position == 1 && self.stage_whole_read(child, members, nested) {
                        continue;
                    }
                    self.collect_staged_members(child, position == 0, members, nested);
                }
            }
            _ => self.collect_staged_members(h, false, members, nested),
        }
    }

    /// Bind the nested elements reached through a bound array
    /// (`a3["a"]["b"][1]`, `aq["k"][2].push_back(x)`): each level only
    /// resolves once the level above it has its alias.
    fn stage_below_aliases(
        &mut self,
        path: &str,
        before: &mut Vec<IrStmt>,
        after: &mut Vec<IrStmt>,
        root: StageRoot,
    ) -> Result<(), String> {
        loop {
            if self.staged_nested_elements.is_empty() && self.staged_element_members.is_empty() {
                return Ok(());
            }
            let (mut members, mut nested) = (Vec::new(), Vec::new());
            match root {
                StageRoot::Statement(h) => {
                    self.collect_statement_members(h, &mut members, &mut nested);
                }
                StageRoot::Expression(node) => {
                    self.collect_staged_members(node, false, &mut members, &mut nested)
                }
                StageRoot::Initializer(node) => {
                    if !self.stage_whole_read(node, &mut members, &mut nested) {
                        self.collect_staged_members(node, false, &mut members, &mut nested);
                    }
                }
                StageRoot::Target(node) => {
                    self.collect_staged_members(node, true, &mut members, &mut nested)
                }
            }
            nested.retain(|(node, _, _)| self.staged_nested_element(*node).is_none());
            members.retain(|member| !self.member_staged(member));
            if nested.is_empty() && members.is_empty() {
                return Ok(());
            }
            // Members and nested elements of an alias bind where the alias
            // does: before the statement, or where its use starts.
            let (inner_before, inner_after) =
                self.build_element_staging(path, members, nested, None)?;
            before.extend(inner_before);
            after.extend(inner_after);
        }
    }

    /// Whether `member` is bound already.
    fn member_staged(&self, member: &StagedMember) -> bool {
        if member.slot {
            return self.staged_nested_elements.contains_key(&member.node);
        }
        let key = match member.run_time {
            true => (member.node, RUN_TIME_MEMBER.to_owned()),
            false => (member.element, aggregate_path_suffix(&member.path)),
        };
        self.staged_element_members.contains_key(&key)
    }

    /// Stage the members and nested elements a container initializer reads;
    /// nothing is published. The caller ends the staging with
    /// `end_element_member_staging`.
    pub(in crate::sim::codegen) fn stage_initializer(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Vec<IrStmt>, String> {
        let (mut members, mut nested) = (Vec::new(), Vec::new());
        if !self.stage_whole_read(node, &mut members, &mut nested) {
            self.collect_staged_members(node, false, &mut members, &mut nested);
        }
        let (mut before, mut after) = self.build_element_staging(path, members, nested, None)?;
        self.stage_below_aliases(path, &mut before, &mut after, StageRoot::Initializer(node))?;
        debug_assert!(after.is_empty(), "an initializer writes back nothing");
        Ok(before)
    }

    /// Stage the nested element that alternative `arm` of a conditional
    /// operator of container type names whole (`c ? qq[5] : t`), bound where
    /// the alternative is assigned: a skipped alternative is not evaluated
    /// (SV 11.4.11), so it neither locates the element nor calls a selector.
    /// `None` when `arm` names none or its statement bound it already. The
    /// caller lowers `arm` and then ends the staging with
    /// `end_element_member_staging`.
    pub(in crate::sim::codegen) fn stage_conditional_arm(
        &mut self,
        path: &str,
        arm: NodeId,
    ) -> Result<Option<Vec<IrStmt>>, String> {
        if !self.element_staging_possible {
            return Ok(None);
        }
        let (mut members, mut nested) = (Vec::new(), Vec::new());
        if !self.stage_whole_read(arm, &mut members, &mut nested) {
            return Ok(None);
        }
        nested.retain(|(node, _, _)| self.staged_nested_element(*node).is_none());
        if nested.is_empty() {
            return Ok(None);
        }
        let (mut before, mut after) =
            self.stage_in_place(path, members, nested, StageRoot::Initializer(arm))?;
        debug_assert!(after.is_empty(), "an alternative read writes back nothing");
        before.append(&mut after);
        Ok(Some(before))
    }

    /// Bind the arrays nested in container elements that the output or
    /// inout actual `actual` crosses ([`Self::copied_out_nested_element`]),
    /// where its copy-out stores the formal (`write`: a missing associative
    /// entry is created, as by an assignment) or where an inout's copy-in
    /// reads it, so each locates the element when it runs (SV 13.5.2,
    /// decision EO-D3). Returns the bindings and the statements publishing
    /// a write, or `None` when `actual` crosses no level a staging binds.
    /// The caller lowers the element and then ends the staging with
    /// `end_element_member_staging`.
    pub(in crate::sim::codegen) fn stage_copied_element(
        &mut self,
        path: &str,
        actual: NodeId,
        write: bool,
    ) -> Result<Option<StagingStatements>, String> {
        if !self.element_staging_possible {
            return Ok(None);
        }
        let (mut members, mut nested) = (Vec::new(), Vec::new());
        self.collect_staged_members(actual, write, &mut members, &mut nested);
        nested.retain(|(node, _, _)| self.staged_nested_element(*node).is_none());
        if nested.is_empty() {
            return Ok(None);
        }
        let root = match write {
            true => StageRoot::Target(actual),
            false => StageRoot::Expression(actual),
        };
        self.stage_in_place(path, members, nested, root).map(Some)
    }

    /// Bind `members` and `nested`, which `root` names, at one place of
    /// its lowering, nothing placed elsewhere. Inside a statement's staging
    /// the members are the statement's, which collects the selectors of
    /// `root` too, and only the nested elements bound here end with this
    /// staging.
    fn stage_in_place(
        &mut self,
        path: &str,
        mut members: Vec<StagedMember>,
        nested: Vec<(NodeId, ElementSelection, bool)>,
        root: StageRoot,
    ) -> Result<StagingStatements, String> {
        let inner =
            !self.staged_element_members.is_empty() || !self.staged_nested_elements.is_empty();
        if inner {
            members.clear();
        }
        let outer: HashSet<NodeId> = self.staged_nested_elements.keys().copied().collect();
        let staged = self.build_staging(path, members, nested, None, root)?;
        if inner {
            let added = self
                .staged_nested_elements
                .keys()
                .copied()
                .filter(|node| !outer.contains(node))
                .collect();
            self.inner_stagings.push(added);
        }
        Ok(staged)
    }

    /// Whether the declaration initializer `initializer` reads an element of
    /// a nested container (`nas["x"][1]`) or a container member of an element,
    /// which must be staged around it (see [`Self::stage_initializer`]),
    /// outside any other staging.
    pub(in crate::sim::codegen) fn initializer_stages(&self, initializer: NodeId) -> bool {
        if !self.element_staging_possible
            || !self.staged_element_members.is_empty()
            || !self.staged_nested_elements.is_empty()
        {
            return false;
        }
        let (mut members, mut nested) = (Vec::new(), Vec::new());
        if !self.stage_whole_read(initializer, &mut members, &mut nested) {
            self.collect_staged_members(initializer, false, &mut members, &mut nested);
        }
        !members.is_empty() || !nested.is_empty()
    }

    /// Whether `declaration` is an unpacked record or union whose initializer
    /// is a whole nested container element ([`Self::initializer_stages`]).
    pub(in crate::sim::codegen) fn record_initializer_stages(
        &self,
        declaration: NodeId,
        initializer: NodeId,
    ) -> bool {
        matches!(
            self.query_descriptor(declaration).map(|descriptor| &descriptor.shape),
            Some(TypeShape::Aggregate(layout))
                if matches!(layout.kind, AggregateKind::UnpackedStruct | AggregateKind::UnpackedUnion)
        ) && self.initializer_stages(initializer)
    }

    /// The statements `lower` gives for a record declaration initializer
    /// `initializer`, with the nested container elements and element members
    /// it reads staged around them as an assignment statement stages its
    /// source (`rec_t z = nas["x"][1];`). Without anything to stage, or inside
    /// another staging, the statements are `lower`'s alone.
    pub(in crate::sim::codegen) fn lower_staged_record_initializer(
        &mut self,
        path: &str,
        initializer: NodeId,
        lower: impl FnOnce(&mut Self) -> Result<Vec<IrStmt>, String>,
    ) -> Result<Vec<IrStmt>, String> {
        if !self.initializer_stages(initializer) {
            return lower(self);
        }
        let lowered = self
            .stage_initializer(path, initializer)
            .and_then(|before| Ok((before, lower(self)?)));
        self.end_element_member_staging();
        let (mut before, body) = lowered?;
        if before.is_empty() {
            return Ok(body);
        }
        before.extend(body);
        Ok(vec![IrStmt::Block(before)])
    }

    /// Stage the queue and dynamic-array members of container record
    /// elements (and queues or dynamic arrays nested in container elements)
    /// that the expression `node` reads: a condition, loop bound,
    /// declaration initializer or the value of a timed assignment. Each is
    /// bound before every evaluation and, when the expression changes it,
    /// published after it. Returns those statements, or `None` when
    /// `node` names none. The caller lowers `node` and then ends the staging
    /// with `end_element_member_staging`.
    pub(in crate::sim::codegen) fn stage_expression_members(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<StagingStatements>, String> {
        if !self.element_staging_possible {
            return Ok(None);
        }
        // Inside a staged statement only a selector it left to its lazy
        // operand is staged here.
        let inner =
            !self.staged_element_members.is_empty() || !self.staged_nested_elements.is_empty();
        if inner && !self.deferred_selectors.get() {
            return Ok(None);
        }
        let (mut members, mut nested) = (Vec::new(), Vec::new());
        self.collect_staged_members(node, false, &mut members, &mut nested);
        if inner {
            members.clear();
            nested.retain(|(element, _, _)| {
                self.staged_nested_element(*element).is_none() && !self.side_effect_free(*element)
            });
        }
        if members.is_empty() && nested.is_empty() {
            return Ok(None);
        }
        // A skipped operand must not locate its element as a write target
        // (that would create a missing associative entry), locate a missing
        // array or call a selector: each operand stages its own.
        if (members.iter().any(|member| member.mutated)
            || nested.iter().any(|(element, selection, mutated)| {
                *mutated || self.selects_associative(selection) || !self.side_effect_free(*element)
            }))
            && self.lazily_evaluated_operands(node)
        {
            return Ok(None);
        }
        let outer: std::collections::HashSet<NodeId> =
            self.staged_nested_elements.keys().copied().collect();
        let root = (!inner).then_some(node);
        let (before, after) =
            self.build_staging(path, members, nested, root, StageRoot::Expression(node))?;
        if inner {
            let added = self
                .staged_nested_elements
                .keys()
                .copied()
                .filter(|node| !outer.contains(node))
                .collect();
            self.inner_stagings.push(added);
        }
        Ok(Some((before, after)))
    }

    /// The node a read of the member that `node` names starts at, when an
    /// effect of statement `h` precedes that read: the outermost select,
    /// method call, query, equality or cast of a streaming concatenation of
    /// the member, as the uses of class properties through computed handles
    /// are placed (decision EO-D4), or the member itself read whole in place
    /// by a lowering that binds it there ([`Self::binds_whole_member_read`]).
    fn member_use_start(&self, h: NodeId, node: NodeId) -> Option<NodeId> {
        let path_of = |use_node: NodeId| {
            let mut current = use_node;
            loop {
                if current == node {
                    return Some(node);
                }
                current = match self.kind(current) {
                    // A select of a member names the member's declaration
                    // as its base and holds the path as its first operand.
                    NodeKind::Expr(
                        ExprKind::ArraySelect { base, .. }
                        | ExprKind::BitSelect { base, .. }
                        | ExprKind::PartSelect { base, .. }
                        | ExprKind::IndexedPartSelect { base, .. },
                    ) if !matches!(self.kind(*base), NodeKind::Expr(_)) => {
                        *self.node(current).children.first()?
                    }
                    NodeKind::Expr(
                        ExprKind::ArraySelect { base, .. }
                        | ExprKind::BitSelect { base, .. }
                        | ExprKind::PartSelect { base, .. }
                        | ExprKind::IndexedPartSelect { base, .. },
                    ) => *base,
                    NodeKind::SysCall { name }
                        if crate::sim::codegen::lowering::collection::data_query(name) =>
                    {
                        *self.node(current).children.first()?
                    }
                    NodeKind::MethodCall {
                        receiver: Some(receiver),
                        ..
                    } => *receiver,
                    // An equality of the member read whole starts where
                    // the equality is lowered as a packed value.
                    NodeKind::Expr(ExprKind::Operation {
                        op:
                            Operation::Equal
                            | Operation::NotEqual
                            | Operation::CaseEqual
                            | Operation::CaseNotEqual,
                        ..
                    }) => self
                        .node(current)
                        .children
                        .iter()
                        .map(|operand| self.p30_unwrap_cast(*operand))
                        .find(|operand| *operand == node)?,
                    // A streaming concatenation of the member read whole
                    // starts at the cast that converts it to a packed value.
                    NodeKind::Expr(ExprKind::Cast { operand, .. })
                        if matches!(
                            self.kind(self.p30_unwrap_cast(*operand)),
                            NodeKind::Expr(ExprKind::Streaming { .. })
                        ) =>
                    {
                        self.p30_unwrap_cast(*operand)
                    }
                    NodeKind::Expr(ExprKind::Streaming { streams, .. }) => streams
                        .iter()
                        .map(|stream| self.p30_unwrap_cast(stream.value))
                        .find(|operand| *operand == node)?,
                    _ => return None,
                };
            }
        };
        self.uses_after_effects_with(h, &[node], &path_of, false)
            .into_iter()
            .map(|(_, start)| start)
            .find(|start| {
                *start != h
                    && ((*start == node && self.binds_whole_member_read(h, node))
                        || ((self.lowers_packed_value(*start)
                            || self.lowers_string_select(*start))
                            && (*start != node
                                || matches!(
                                    self.kind(*start),
                                    NodeKind::FuncCall { .. }
                                        | NodeKind::MethodCall { .. }
                                        | NodeKind::Expr(ExprKind::ArraySelect { .. })
                                ))))
            })
    }

    /// Whether the member `node` names, read whole in place by statement `h`, is
    /// lowered where its read starts: by a lowering that runs the bindings placed
    /// there (a container concatenation or conditional, a `%p` argument, a container
    /// formal's input actual), after the actuals before it (EO-D3).
    fn binds_whole_member_read(&self, h: NodeId, node: NodeId) -> bool {
        let Some(parent) = self.node(node).parent else {
            return false;
        };
        match self.kind(parent) {
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::Concat,
                ..
            }) => {
                self.assigned_to_resizable(h, parent)
                    && self.unpacked_concat_items(parent).is_some_and(|items| {
                        items.iter().any(|item| item.node == node && item.array)
                    })
            }
            // An alternative of a conditional operator, nested or not,
            // assigned to a queue or dynamic array (`ContainerConditional`).
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::Conditional,
                ..
            }) => {
                let mut top = parent;
                let mut arm = node;
                loop {
                    if self.node(top).children.first() == Some(&arm) {
                        return false;
                    }
                    match self.node(top).parent {
                        Some(next) if self.is_conditional(next) => {
                            arm = top;
                            top = next;
                        }
                        _ => break,
                    }
                }
                self.assigned_to_resizable(h, top)
            }
            NodeKind::SysCall { name } => {
                matches!(
                    name.as_str(),
                    "$display"
                        | "$displayb"
                        | "$displayh"
                        | "$displayo"
                        | "$write"
                        | "$writeb"
                        | "$writeh"
                        | "$writeo"
                        | "$sformatf"
                )
            }
            NodeKind::FuncCall { .. } | NodeKind::MethodCall { .. } => {
                self.call_argument_nodes(parent).contains(&node)
                    && matches!(
                        self.query_descriptor(node)
                            .map(|descriptor| &descriptor.shape),
                        Some(TypeShape::Container { .. })
                    )
            }
            _ => false,
        }
    }

    /// Whether statement `h` assigns `rhs` (through casts) to a queue or
    /// dynamic array that is no fixed-array view.
    fn assigned_to_resizable(&self, h: NodeId, rhs: NodeId) -> bool {
        matches!(self.kind(h), NodeKind::Stmt(StmtKind::Assign { .. }))
            && self
                .node(h)
                .children
                .get(1)
                .is_some_and(|source| self.p30_unwrap_cast(*source) == rhs)
            && self
                .node(h)
                .children
                .first()
                .and_then(|lhs| self.container_of(*lhs))
                .is_some_and(|target| {
                    !self.is_fixed_view(target.ir)
                        && !matches!(
                            self.model.containers[target.ir].kind,
                            IrContainerKind::Associative { .. }
                        )
                })
    }

    /// Whether `node` is lowered as a packed or real value, the lowering
    /// that runs the bindings placed at it (`lower_expr`).
    fn lowers_packed_value(&self, node: NodeId) -> bool {
        matches!(
            self.query_descriptor(node)
                .map(|descriptor| &descriptor.shape),
            Some(TypeShape::PackedAtom { .. } | TypeShape::Real { .. })
        )
    }

    /// Whether `start` is an element select of a member that is lowered as
    /// a string value, the lowering that runs the bindings placed at it
    /// (`lower_string`).
    fn lowers_string_select(&self, start: NodeId) -> bool {
        matches!(
            self.kind(start),
            NodeKind::Expr(ExprKind::ArraySelect { .. })
        ) && self
            .query_descriptor(start)
            .is_some_and(|descriptor| descriptor.shape == TypeShape::String)
    }

    /// Drop the member bindings placed at start nodes (`member_use_start`)
    /// that their lowering did not run, noting the located error the
    /// statement reports (`take_unplaced_member`): that use has no value
    /// form taking a placed binding.
    fn end_placed_members(&mut self) {
        self.repeated_member_bindings.clear();
        self.placed_aliases.clear();
        let nested = std::mem::take(&mut self.placed_nested_starts);
        for start in std::mem::take(&mut self.placed_member_starts) {
            if self.placed_interface_bindings.remove(&start).is_some()
                && self.unplaced_member.is_none()
            {
                let error = if nested.contains(&start) {
                    "an array nested in a container element that a call or assignment operator \
                     of the statement precedes is not supported in this operand; assign it to a \
                     variable first"
                } else {
                    "a queue or dynamic-array member of a record element of a queue or dynamic \
                     array that a call or assignment operator of the statement precedes is \
                     not supported in this operand; assign the member to a variable first"
                };
                self.unplaced_member = Some(self.locate_error(start, error.to_owned()));
            }
        }
    }

    /// The error [`Self::end_placed_members`] noted since the last call.
    pub(in crate::sim::codegen) fn take_unplaced_member(&mut self) -> Option<String> {
        self.unplaced_member.take()
    }

    /// End a staging that only tested whether an operand stages (nothing
    /// was lowered under it).
    pub(in crate::sim::codegen) fn discard_element_member_staging(&mut self) {
        self.end_element_member_staging();
        self.unplaced_member = None;
    }

    /// [`Self::build_element_staging`] and [`Self::stage_below_aliases`];
    /// a failure drops the bindings it placed.
    fn build_staging(
        &mut self,
        path: &str,
        members: Vec<StagedMember>,
        nested: Vec<(NodeId, ElementSelection, bool)>,
        h: Option<NodeId>,
        root: StageRoot,
    ) -> Result<(Vec<IrStmt>, Vec<IrStmt>), String> {
        let staged = self
            .build_element_staging(path, members, nested, h)
            .and_then(|(mut before, mut after)| {
                self.stage_below_aliases(path, &mut before, &mut after, root)?;
                Ok((before, after))
            });
        if staged.is_err() {
            self.end_placed_members();
            self.unplaced_member = None;
        }
        staged
    }

    fn lazily_evaluated_operands(&self, node: NodeId) -> bool {
        matches!(
            self.kind(node),
            NodeKind::Expr(ExprKind::Operation {
                op: Operation::LogicalAnd | Operation::LogicalOr | Operation::Conditional,
                ..
            })
        )
    }

    /// The statements binding `members` and `nested` and the ones publishing
    /// the changed ones. A member that `h` (a statement, or an expression
    /// staged outside one) only reads, and that an effect of `h` precedes in
    /// evaluation order, is bound where its use starts instead, so its
    /// element's selectors are evaluated after that effect (decision EO-D4);
    /// so is a nested element ([`Self::nested_element_starts`]). A member or
    /// nested element of an alias bound where its use starts is bound there
    /// too, after the alias.
    fn build_element_staging(
        &mut self,
        path: &str,
        members: Vec<StagedMember>,
        nested: Vec<(NodeId, ElementSelection, bool)>,
        h: Option<NodeId>,
    ) -> Result<(Vec<IrStmt>, Vec<IrStmt>), String> {
        let (mut before, mut after) = (Vec::new(), Vec::new());
        let h = h.filter(|h| self.has_evaluation_effect(*h));
        for member in members {
            if member.slot {
                self.stage_slot_member(path, &member, h, &mut before, &mut after)?;
                continue;
            }
            let selection = self
                .record_element_of(member.element)
                .ok_or("staged element member has no element")?;
            let inherited = self.placed_aliases.get(&selection.container).copied();
            let start = inherited.or_else(|| {
                h.filter(|_| !member.mutated)
                    .and_then(|h| self.member_use_start(h, member.node))
            });
            let (_, record, leaves) =
                self.element_leaves(selection.container, selection.depth())?;
            let leaf = leaves
                .containers
                .into_iter()
                .find(|leaf| leaf.path == member.path);
            // A member nested in a member-array slot has no leaf of its own.
            let (element, kind, items) = match leaf {
                Some(leaf) => (leaf.element, leaf.kind, leaf.items),
                None => {
                    let nested = member
                        .run_time
                        .then(|| self.element_member_run_select(member.node))
                        .flatten()
                        .map(|(.., nested)| nested);
                    let Some(IrContainerElement::Container { element, .. }) = &nested else {
                        return Err("staged element member has no container".to_owned());
                    };
                    let kind = nested
                        .as_ref()
                        .and_then(IrContainerElement::nested_kind)
                        .ok_or("staged element member has no container")?;
                    ((**element).clone(), kind, Vec::new())
                }
            };
            let typed = Self::descriptor_at_path(&record, &member.path);
            let ir = self.model.containers.len();
            self.model.containers.push(IrContainer {
                c_name: format!("S_llg_container_{ir}"),
                element,
                kind,
                initial_size: None,
                activation: true,
                class_field: None,
                receiver: None,
            });
            if let Some(typed) = typed {
                self.staged_container_types.insert(ir, typed);
            }
            let key = match member.run_time {
                true => (member.node, RUN_TIME_MEMBER.to_owned()),
                false => (member.element, aggregate_path_suffix(&member.path)),
            };
            self.staged_element_members.insert(key, ir);
            let locator = |this: &mut Self, write: bool| -> Result<IrValueItemRoot, String> {
                let IrValueSlot::Element { indices, key } =
                    this.lower_element_slot(path, &selection)?
                else {
                    unreachable!("element selections lower to element slots");
                };
                Ok(IrValueItemRoot::Element(IrChandleExpr::ContainerElement {
                    container: selection.container,
                    indices,
                    key: key.map(Box::new),
                    write,
                }))
            };
            // The member is used in place: the element is located once. A
            // task's `ref` formal binds it live, as a nested element.
            let live = member.mutated && self.task_ref_actual(member.node);
            let (root, items) = match member.run_time {
                true => {
                    let (locator, items) =
                        self.element_member_run_locator(path, member.node, member.mutated)?;
                    (IrValueItemRoot::Element(locator), items)
                }
                false => (locator(self, member.mutated)?, items),
            };
            let bind = IrStmt::Container(Box::new(IrContainerStmt::BindElement {
                root,
                items,
                container: ir,
                live,
            }));
            match start {
                Some(start) => self.place_binding(start, ir, bind),
                None => before.push(bind),
            }
            if member.mutated {
                self.publish_after(selection.container, &mut after);
            }
        }
        self.stage_nested_elements(path, nested, h, &mut before, &mut after)?;
        Ok((before, after))
    }

    /// Bind an alias of the array `member` names in a member-array cell of a
    /// native value, in place: the cell is located once, as an element
    /// member's element is. A change through the alias is a store into the
    /// value, which publishes after the statement as a leaf store does.
    fn stage_slot_member(
        &mut self,
        path: &str,
        member: &StagedMember,
        h: Option<NodeId>,
        before: &mut Vec<IrStmt>,
        after: &mut Vec<IrStmt>,
    ) -> Result<(), String> {
        let slot = self
            .value_slot_member(member.node)
            .ok_or("staged slot member names no nested array")?;
        let (IrContainerElement::Container { element, .. }, Some(kind)) =
            (&slot.nested, slot.nested.nested_kind())
        else {
            return Err("staged slot member names no nested array".to_owned());
        };
        let start = h
            .filter(|_| !member.mutated)
            .and_then(|h| self.member_use_start(h, member.node));
        let ir = self.model.containers.len();
        self.model.containers.push(IrContainer {
            c_name: format!("S_llg_container_{ir}"),
            element: (**element).clone(),
            kind,
            initial_size: None,
            activation: true,
            class_field: None,
            receiver: None,
        });
        if let Some(typed) = self.query_descriptor(member.node).cloned() {
            self.staged_container_types.insert(ir, typed);
        }
        self.staged_nested_elements.insert(member.node, ir);
        let (locator, items) = self.value_slot_locator(path, &slot)?;
        let bind = IrStmt::Container(Box::new(IrContainerStmt::BindElement {
            root: IrValueItemRoot::Element(locator),
            items,
            container: ir,
            live: false,
        }));
        match start {
            Some(start) => self.place_binding(start, ir, bind),
            None => before.push(bind),
        }
        if member.mutated {
            after.push(IrStmt::Container(Box::new(IrContainerStmt::TouchValue {
                value: slot.value,
                container: ir,
            })));
        }
        Ok(())
    }

    /// Bind alias `ir` with `bind` where the use starting at `start` is
    /// lowered.
    fn place_binding(&mut self, start: NodeId, ir: usize, bind: IrStmt) {
        self.placed_interface_bindings
            .entry(start)
            .or_default()
            .push(bind);
        self.placed_member_starts.push(start);
        self.placed_aliases.insert(ir, start);
    }

    /// Publish a change made through an alias of an element of `container`
    /// after the statement. An alias bound where its use starts may be out of
    /// scope there; a non-live alias has no waiters of its own, and the
    /// container it was bound from publishes the change.
    fn publish_after(&self, container: usize, after: &mut Vec<IrStmt>) {
        if !self.placed_aliases.contains_key(&container) {
            after.push(IrStmt::Container(Box::new(IrContainerStmt::TouchContents(
                container,
            ))));
        }
    }

    /// Bind the queues, dynamic and associative arrays nested in container elements
    /// that a statement names whole to lexical aliases, as `stage_element_members`
    /// does for record members. Each element is located once, so its selector may have
    /// side effects. A changed element publishes to its container after the statement;
    /// a missing associative entry is created as a write target (SV 7.8.6), and an
    /// invalid index binds an empty array that is dropped (SV 7.4.6, 7.10.1).
    fn stage_nested_elements(
        &mut self,
        path: &str,
        nested: Vec<(NodeId, ElementSelection, bool)>,
        h: Option<NodeId>,
        before: &mut Vec<IrStmt>,
        after: &mut Vec<IrStmt>,
    ) -> Result<(), String> {
        let starts = match h {
            Some(h) => self.nested_element_starts(path, h, &nested)?,
            None => HashMap::new(),
        };
        let mut groups: Vec<StagedNested> = Vec::new();
        for (node, selection, mutated) in nested {
            // A use bound where it starts has an alias of its own.
            let start = self
                .placed_aliases
                .get(&selection.container)
                .or_else(|| starts.get(&node))
                .copied();
            if let Some(group) = groups.iter_mut().find(|group| {
                start.is_none()
                    && group.start.is_none()
                    && self.same_element_selection(&group.selection, &selection)
            }) {
                group.nodes.push(node);
                group.mutated |= mutated;
                continue;
            }
            groups.push(StagedNested {
                nodes: vec![node],
                selection,
                mutated,
                start,
            });
        }
        for group in groups {
            let selection = &group.selection;
            let depth = selection.depth();
            let nested = self.container_element_type(selection.container, depth);
            let Some((IrContainerElement::Container { element, .. }, kind)) = nested
                .as_ref()
                .and_then(|nested| Some((nested.clone(), nested.nested_kind()?)))
            else {
                return Err(format!(
                    "nested container element in `{path}` does not select a nested container"
                ));
            };
            // The nested type gives the element type of record operations
            // on the alias.
            let descriptor = self
                .container_element_descriptor(selection.container, depth)
                .or_else(|| self.query_descriptor(group.nodes[0]).cloned());
            let ir = self.model.containers.len();
            self.model.containers.push(IrContainer {
                c_name: format!("S_llg_container_{ir}"),
                element: *element,
                kind,
                initial_size: None,
                activation: true,
                class_field: None,
                receiver: None,
            });
            if let Some(descriptor) = descriptor {
                self.staged_container_types.insert(ir, descriptor);
            }
            for node in &group.nodes {
                self.staged_nested_elements.insert(*node, ir);
            }
            let locator = |this: &mut Self, write: bool| -> Result<IrValueItemRoot, String> {
                let IrValueSlot::Element { indices, key } =
                    this.lower_element_slot(path, selection)?
                else {
                    unreachable!("element selections lower to element slots");
                };
                Ok(IrValueItemRoot::Element(IrChandleExpr::ContainerElement {
                    container: selection.container,
                    indices,
                    key: key.map(Box::new),
                    write,
                }))
            };
            // A queue, dynamic or associative array a task's `ref` formal
            // takes is changed while the task can suspend: its changes reach
            // the container's waiters as they happen, not only after the
            // statement.
            let live = group.mutated && group.nodes.iter().any(|node| self.task_ref_actual(*node));
            // The array is used in place: a copy would cost its size at
            // every statement and lose a change made through another name.
            let bind = IrStmt::Container(Box::new(IrContainerStmt::BindElement {
                root: locator(self, group.mutated)?,
                items: Vec::new(),
                container: ir,
                live,
            }));
            match group.start {
                Some(start) => {
                    self.placed_nested_starts.insert(start);
                    self.place_binding(start, ir, bind);
                }
                None => before.push(bind),
            }
            if group.mutated {
                self.publish_after(selection.container, after);
            }
        }
        Ok(())
    }

    /// Where the nested elements `nested` that `h` (a statement, or an
    /// expression staged outside one) names are bound when an effect of `h`
    /// precedes their use in evaluation order (decision EO-D4): at the node
    /// their use starts at, so their selectors are evaluated after that
    /// effect; or, for a use that is `h` itself or its assignment target,
    /// after the nested assignments `h` runs first (EO-D1), which the
    /// statement's lowering runs. A use whose lowering binds nothing there
    /// rejects with its location. Uses no effect precedes are bound before
    /// `h` (absent from the map).
    fn nested_element_starts(
        &self,
        path: &str,
        h: NodeId,
        nested: &[(NodeId, ElementSelection, bool)],
    ) -> Result<HashMap<NodeId, NodeId>, String> {
        let mut uses: Vec<NodeId> = Vec::new();
        let mut nodes_of: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for (node, selection, _) in nested {
            if self.placed_aliases.contains_key(&selection.container) {
                continue;
            }
            let start = self.nested_use_start(*node);
            let nodes = nodes_of.entry(start).or_default();
            if nodes.is_empty() {
                uses.push(start);
            }
            nodes.push(*node);
        }
        let mut starts = HashMap::new();
        if uses.is_empty() {
            return Ok(starts);
        }
        let named: HashSet<NodeId> = uses.iter().copied().collect();
        let placed = self.uses_after_effects_with(
            h,
            &uses,
            &|node| named.contains(&node).then_some(node),
            false,
        );
        let target = match self.kind(h) {
            NodeKind::Stmt(StmtKind::Assign { .. }) => self.node(h).children.first().copied(),
            _ => None,
        };
        for (use_start, _) in placed {
            let start = if use_start == h || Some(use_start) == target {
                h
            } else if self.lowers_packed_value(use_start)
                || self.lowers_string_select(use_start)
                || self.binds_whole_member_read(h, use_start)
            {
                use_start
            } else {
                return Err(self.locate_error(
                    use_start,
                    format!(
                        "an array nested in a container element that a call or assignment \
                         operator of the statement precedes is not supported in this operand \
                         in `{path}`; assign it to a variable first"
                    ),
                ));
            };
            for node in nodes_of.get(&use_start).into_iter().flatten() {
                starts.insert(*node, start);
            }
        }
        Ok(starts)
    }

    /// The outermost node of the use that reads the nested element `node`:
    /// the selects and member selects whose base it is, the method call
    /// whose receiver it is, a query of it, an increment or decrement of it,
    /// and an equality that compares it whole.
    fn nested_use_start(&self, node: NodeId) -> NodeId {
        let mut current = node;
        while let Some(parent) = self.node(current).parent {
            if !self.continues_nested_use(parent, current) {
                break;
            }
            current = parent;
        }
        current
    }

    /// Whether evaluating `parent` continues the use of its operand `child`
    /// ([`Self::nested_use_start`]).
    fn continues_nested_use(&self, parent: NodeId, child: NodeId) -> bool {
        match self.kind(parent) {
            NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) => !indices.contains(&child),
            NodeKind::Expr(
                ExprKind::BitSelect { base, .. }
                | ExprKind::PartSelect { base, .. }
                | ExprKind::IndexedPartSelect { base, .. },
            ) => *base == child,
            NodeKind::Expr(ExprKind::HierPath { refs, .. }) => {
                refs.first().copied().flatten() == Some(child)
            }
            NodeKind::MethodCall {
                receiver: Some(receiver),
                ..
            } => *receiver == child,
            NodeKind::SysCall { name }
                if crate::sim::codegen::lowering::collection::data_query(name) =>
            {
                self.node(parent).children.first() == Some(&child)
            }
            NodeKind::Expr(ExprKind::Operation {
                op:
                    Operation::PostIncrement
                    | Operation::PreIncrement
                    | Operation::PostDecrement
                    | Operation::PreDecrement,
                operands,
                ..
            }) => operands.first() == Some(&child),
            // A whole array compared by an equality is read where the
            // equality starts, unless an operand before it has an effect.
            NodeKind::Expr(ExprKind::Cast { operand, .. }) => {
                *operand == child
                    && self
                        .node(parent)
                        .parent
                        .is_some_and(|equality| self.compares_whole(equality, parent))
            }
            NodeKind::Expr(ExprKind::Operation { .. }) => self.compares_whole(parent, child),
            _ => false,
        }
    }

    /// Whether equality `node` compares its operand `operand` (through
    /// conversions) as a whole array, and no operand before it has an
    /// effect.
    fn compares_whole(&self, node: NodeId, operand: NodeId) -> bool {
        let NodeKind::Expr(ExprKind::Operation {
            op:
                Operation::Equal | Operation::NotEqual | Operation::CaseEqual | Operation::CaseNotEqual,
            operands,
            ..
        }) = self.kind(node)
        else {
            return false;
        };
        operands.contains(&operand)
            && matches!(
                self.query_descriptor(self.p30_unwrap_cast(operand))
                    .map(|descriptor| &descriptor.shape),
                Some(TypeShape::Container { .. })
            )
            && operands
                .iter()
                .take_while(|before| **before != operand)
                .all(|before| !self.contains_evaluation_effect(*before))
    }

    /// Whether `actual` is the actual of a `ref` formal of a task call (the
    /// frontend may wrap it in an assignment).
    pub(super) fn task_ref_actual(&self, actual: NodeId) -> bool {
        let mut argument = actual;
        let mut call = self.node(actual).parent;
        if let Some(parent) = call.filter(|parent| {
            matches!(
                self.kind(*parent),
                NodeKind::Expr(ExprKind::Operation {
                    op: Operation::Assignment,
                    ..
                })
            )
        }) {
            argument = parent;
            call = self.node(parent).parent;
        }
        let Some(call) = call else {
            return false;
        };
        let NodeKind::FuncCall {
            callee: Some(callee),
            is_task: true,
            ..
        } = self.kind(call)
        else {
            return false;
        };
        let Some(position) = self
            .call_argument_nodes(call)
            .iter()
            .position(|node| *node == argument)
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

    /// Stage `node` when it reads a queue or dynamic array nested in an
    /// element of integral-indexed container storage whole; string-keyed
    /// elements are staged wherever they are named.
    fn stage_whole_read(
        &self,
        node: NodeId,
        out: &mut Vec<StagedMember>,
        nested: &mut Vec<(NodeId, ElementSelection, bool)>,
    ) -> bool {
        let node = self.p30_unwrap_cast(node);
        let Some(selection) = self.nested_element_selection(node) else {
            return false;
        };
        let ElementSelector::Indices(indices) = &selection.selector else {
            return false;
        };
        for index in self.selection_index_reads(indices) {
            self.collect_staged_members(index, false, out, nested);
        }
        nested.push((node, selection, false));
        true
    }

    /// Whether the flattened select `node` keeps, as its outer select, a
    /// nested element of a string-keyed array (`sqq["a"]` of `sqq["a"][1]`).
    pub(in crate::sim::codegen) fn selects_below_string_element(&self, node: NodeId) -> bool {
        let NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) = self.kind(node) else {
            return false;
        };
        self.node(node)
            .children
            .iter()
            .filter(|child| !indices.contains(child))
            .any(|child| {
                matches!(
                    self.nested_element_selection(*child),
                    Some(ElementSelection {
                        selector: ElementSelector::Key(_),
                        ..
                    })
                )
            })
    }

    /// Whether the flattened select `node` sits below a container level
    /// that only a staging binds: a nested element or a container member of
    /// an element in the chain of outer selects it keeps (`v[5][1]` of
    /// `v[5][1][0]` on `int v[int][2][$][int]`).
    pub(in crate::sim::codegen) fn selects_below_staged_level(&self, node: NodeId) -> bool {
        let NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) = self.kind(node) else {
            return false;
        };
        self.node(node)
            .children
            .iter()
            .filter(|child| indices.last() != Some(*child))
            .filter(|child| {
                matches!(
                    self.kind(**child),
                    NodeKind::Expr(ExprKind::ArraySelect { .. })
                )
            })
            .any(|child| {
                self.is_nested_element(*child)
                    || self.is_element_member_container(*child)
                    || self.selects_below_staged_level(*child)
            })
    }

    /// Whether `node` is a packed, real or string element below an array
    /// nested in a container element (`aq[k][2][0]`, `dq[k][0]`,
    /// `sk["a"][0]`). As an output or inout actual it is located where it
    /// is copied out and, for an inout, where it is copied in, each binding
    /// the levels it crosses there ([`Self::stage_copied_element`]); its
    /// statement reads only its indices.
    pub(in crate::sim::codegen) fn copied_out_nested_element(&self, node: NodeId) -> bool {
        matches!(
            self.query_descriptor(node)
                .map(|descriptor| &descriptor.shape),
            Some(TypeShape::PackedAtom { .. } | TypeShape::Real { .. } | TypeShape::String)
        ) && self.below_nested_element(node)
    }

    /// Whether the chain of outer selects that the flattened select `node`
    /// keeps holds a nested container element.
    fn below_nested_element(&self, node: NodeId) -> bool {
        let NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) = self.kind(node) else {
            return false;
        };
        self.node(node)
            .children
            .iter()
            .filter(|child| indices.last() != Some(*child))
            .filter(|child| {
                matches!(
                    self.kind(**child),
                    NodeKind::Expr(ExprKind::ArraySelect { .. })
                )
            })
            .any(|child| self.is_nested_element(*child) || self.below_nested_element(*child))
    }

    /// Whether `node` names a nested container element whole.
    pub(in crate::sim::codegen) fn is_nested_element(&self, node: NodeId) -> bool {
        self.nested_element_selection(node).is_some()
    }

    /// Whether `node` holds a nested array selected by a call.
    fn names_called_selector(&self, node: NodeId) -> bool {
        crate::work::count(crate::work::Work::SelectorNodes, 1);
        (self.nested_element_selection(node).is_some() && !self.side_effect_free(node))
            || self
                .node(node)
                .children
                .iter()
                .any(|child| self.names_called_selector(*child))
    }

    /// Evaluate the value of a plain blocking write through a nested associative
    /// array before the array is bound, so that a call in the value that
    /// deletes the element is seen (the write then creates it again). Returns
    /// the statements to run first and registers the value; the caller ends
    /// it with `end_hoisted_source`.
    pub(in crate::sim::codegen) fn hoist_assignment_source(
        &mut self,
        path: &str,
        h: NodeId,
    ) -> Result<Vec<IrStmt>, String> {
        let NodeKind::Stmt(StmtKind::Assign {
            blocking: true,
            op: Operation::Assignment,
            delay: None,
        }) = self.kind(h)
        else {
            return Ok(Vec::new());
        };
        let [lhs, rhs] = self.node(h).children.as_slice() else {
            return Ok(Vec::new());
        };
        let (lhs, rhs) = (*lhs, *rhs);
        if self.side_effect_free(rhs) {
            return Ok(Vec::new());
        }
        let (mut members, mut nested) = (Vec::new(), Vec::new());
        self.collect_staged_members(lhs, true, &mut members, &mut nested);
        // An element, bit or part target in a staged member is located
        // after a value with an effect (decisions EO-D4, VM-D1), so the
        // value runs before the member is staged.
        let late_member = !members.is_empty()
            && matches!(
                self.kind(lhs),
                NodeKind::Expr(
                    ExprKind::ArraySelect { .. }
                        | ExprKind::BitSelect { .. }
                        | ExprKind::PartSelect { .. }
                        | ExprKind::IndexedPartSelect { .. }
                )
            )
            && self.contains_evaluation_effect(rhs);
        if nested.is_empty() && !late_member {
            return Ok(Vec::new());
        }
        let name = format!("_llg_rhs{}", rhs.0);
        let mut statements = Vec::new();
        let value = match self
            .query_descriptor(lhs)
            .map(|descriptor| &descriptor.shape)
        {
            // A string member keeps the element it was bound to when its
            // value is a conditional, a conversion or a system call.
            Some(TypeShape::String) if self.string_member_binds_first(lhs, rhs) => {
                return Ok(Vec::new());
            }
            Some(TypeShape::String) => {
                statements.push(IrStmt::DeclString {
                    name: name.clone(),
                    init: Some(self.lower_string(path, rhs)?),
                });
                HoistedValue::String(name)
            }
            Some(TypeShape::Opaque { .. }) => {
                let value = self.lower_chandle(path, rhs)?;
                statements.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
                    name.clone(),
                    Some(value),
                ))));
                HoistedValue::Handle(name)
            }
            // Only a whole element takes the value; a sub-record is written
            // through the element's bound copy.
            Some(TypeShape::Aggregate(_))
                if self
                    .selection_record_depth(&nested)
                    .is_some_and(|(container, depth)| {
                        matches!(self.kind(lhs), NodeKind::Expr(ExprKind::ArraySelect { .. }))
                            && self
                                .container_element_descriptor(container, depth)
                                .zip(self.query_descriptor(lhs))
                                .is_some_and(|(element, target)| element.id == target.id)
                    }) =>
            {
                let Some((container, depth)) = self.selection_record_depth(&nested) else {
                    return Ok(Vec::new());
                };
                let temporary = self.element_temporary(container, depth, rhs)?;
                statements.extend(self.record_value_into(path, temporary, rhs)?);
                HoistedValue::Record(temporary)
            }
            Some(TypeShape::Aggregate(_)) if self.selection_holds_packed(&nested) => {
                let value = self.lower_expr(path, rhs)?;
                let (width, signed) = (value.width, value.signed);
                statements.push(IrStmt::DeclLocal {
                    name: name.clone(),
                    width,
                    signed,
                    two_state: false,
                    init: Some(Box::new(value)),
                });
                HoistedValue::Packed(name, width, signed)
            }
            Some(TypeShape::Aggregate(_) | TypeShape::FixedArray { .. }) => {
                return Ok(Vec::new());
            }
            Some(TypeShape::Container { .. }) | None => return Ok(Vec::new()),
            // A packed or real member keeps the element it was bound to,
            // except a real value an implicit conversion made.
            Some(shape)
                if matches!(
                    self.kind(lhs),
                    NodeKind::Expr(ExprKind::MemberSelect { .. } | ExprKind::HierPath { .. })
                ) && !(matches!(shape, TypeShape::Real { .. })
                    && self.db.is_implicit_conversion(rhs)) =>
            {
                return Ok(Vec::new());
            }
            Some(_) => {
                let value = self.lower_expr(path, rhs)?;
                let (width, signed) = (value.width, value.signed);
                statements.push(IrStmt::DeclLocal {
                    name: name.clone(),
                    width,
                    signed,
                    two_state: false,
                    init: Some(Box::new(value)),
                });
                HoistedValue::Packed(name, width, signed)
            }
        };
        self.hoisted_values.insert(rhs, value.clone());
        self.hoisted_values.insert(self.p30_unwrap_cast(rhs), value);
        self.hoisted_source = Some(rhs);
        Ok(statements)
    }

    fn string_member_binds_first(&self, lhs: NodeId, rhs: NodeId) -> bool {
        let member = matches!(
            self.kind(lhs),
            NodeKind::Expr(ExprKind::MemberSelect { .. } | ExprKind::HierPath { .. })
        );
        let mut source = rhs;
        while let NodeKind::Expr(ExprKind::Cast { operand, .. }) = self.kind(source) {
            if !self.db.is_implicit_conversion(source) {
                return member;
            }
            source = *operand;
        }
        member
            && matches!(
                self.kind(source),
                NodeKind::SysCall { .. }
                    | NodeKind::Expr(
                        ExprKind::Conditional { .. }
                            | ExprKind::Operation {
                                op: Operation::Conditional,
                                ..
                            }
                    )
            )
    }

    /// Container and depth of the record element reached through the first
    /// of `nested`, when it holds records.
    fn selection_record_depth(
        &self,
        nested: &[(NodeId, ElementSelection, bool)],
    ) -> Option<(usize, usize)> {
        let (_, selection, _) = nested.first()?;
        let mut depth = selection.depth();
        while matches!(
            self.container_element_type(selection.container, depth),
            Some(IrContainerElement::Container { .. })
        ) {
            depth += 1;
        }
        self.element_leaves(selection.container, depth)
            .is_ok()
            .then_some((selection.container, depth))
    }

    /// Whether the first of `nested` holds packed elements.
    fn selection_holds_packed(&self, nested: &[(NodeId, ElementSelection, bool)]) -> bool {
        let Some((_, selection, _)) = nested.first() else {
            return false;
        };
        let mut depth = selection.depth();
        while matches!(
            self.container_element_type(selection.container, depth),
            Some(IrContainerElement::Container { .. })
        ) {
            depth += 1;
        }
        matches!(
            self.container_element_type(selection.container, depth),
            Some(IrContainerElement::Packed { .. })
        )
    }

    /// Declare record `temporary` and build `rhs` into it, with the staging
    /// the value needs for itself.
    fn record_value_into(
        &mut self,
        path: &str,
        temporary: usize,
        rhs: NodeId,
    ) -> Result<Vec<IrStmt>, String> {
        let descriptor = self.native_layout_of_value(temporary)?.descriptor.clone();
        let endpoint = NativeEndpoint::Value {
            value: temporary,
            prefix: Vec::new(),
        };
        let staged = self.stage_expression_members(path, rhs)?;
        let fill = self.native_assign_into(path, &endpoint, &descriptor, rhs, false);
        let (before, after) = match staged {
            Some(statements) => {
                self.end_element_member_staging();
                statements
            }
            None => Default::default(),
        };
        let mut statements = vec![IrStmt::NativeValueDeclare(temporary)];
        statements.extend(before);
        statements.push(fill?);
        statements.extend(after);
        statements.extend(self.companions_to_element_items(temporary)?);
        Ok(statements)
    }

    /// The hoisted value of `node`, if any.
    pub(in crate::sim::codegen) fn hoisted_value(&self, node: NodeId) -> Option<&HoistedValue> {
        if self.hoisted_values.is_empty() {
            return None;
        }
        self.hoisted_values.get(&node)
    }

    /// Forget the value `hoist_assignment_source` registered.
    pub(in crate::sim::codegen) fn end_hoisted_source(&mut self) {
        if let Some(rhs) = self.hoisted_source.take() {
            let inner = self.p30_unwrap_cast(rhs);
            for node in [rhs, inner] {
                self.hoisted_values.remove(&node);
            }
        }
    }

    /// Whether `selection` names an associative array, which has no element
    /// path of its own: every use binds it.
    fn selects_associative(&self, selection: &ElementSelection) -> bool {
        matches!(
            self.container_element_type(selection.container, selection.depth()),
            Some(IrContainerElement::Container { key: Some(_), .. })
        )
    }

    /// A queue, dynamic or associative array nested in an element of
    /// container storage (`qq[i]`, `qd[i][j]`, `sq[k]`), named whole.
    /// The index expressions a selection reads. The logical index of an
    /// element of a multidimensional fixed view is its select, whose own
    /// indices are read.
    fn selection_index_reads(&self, indices: &[NodeId]) -> Vec<NodeId> {
        let mut reads = Vec::with_capacity(indices.len());
        for &index in indices {
            match self.kind(index) {
                NodeKind::Expr(ExprKind::ArraySelect { indices, .. })
                    if self.multidimensional_element(index).is_some() =>
                {
                    reads.extend(indices.iter().copied())
                }
                _ => reads.push(index),
            }
        }
        reads
    }

    fn nested_element_selection(&self, node: NodeId) -> Option<ElementSelection> {
        if self.model.containers.is_empty() {
            return None;
        }
        let nested = |element: Option<IrContainerElement>| {
            matches!(element, Some(IrContainerElement::Container { .. }))
        };
        // `a3["a"]["b"]`: a key of a bound nested array.
        if let Some((staged, tail)) = self.select_below_staged_element(node) {
            if let (
                [key],
                IrContainerKind::Associative {
                    key: IrAssocKey::String,
                },
            ) = (tail.as_slice(), &self.model.containers[staged].kind)
            {
                return nested(Some(self.model.containers[staged].element.clone())).then_some(
                    ElementSelection {
                        container: staged,
                        selector: ElementSelector::Key(*key),
                    },
                );
            }
        }
        // `sq[k][i]` selects inside the element; its child `sq[k]` names it.
        let inside = matches!(
            self.kind(node),
            NodeKind::Expr(ExprKind::ArraySelect { indices, .. }) if indices.len() > 1
        );
        if let Some((container, key)) = self.associative_string_element(node).filter(|_| !inside) {
            return nested(Some(self.model.containers[container].element.clone())).then_some(
                ElementSelection {
                    container,
                    selector: ElementSelector::Key(key),
                },
            );
        }
        let (container, indices) = self.container_element_path(node)?;
        nested(self.container_element_type(container, indices.len())).then_some(ElementSelection {
            container,
            selector: ElementSelector::Indices(indices),
        })
    }

    /// Whether two selections name one element whenever they are evaluated
    /// together: the same container and, level by level, the same variable
    /// or equal constants.
    fn same_element_selection(&self, a: &ElementSelection, b: &ElementSelection) -> bool {
        let same = |x: NodeId, y: NodeId| {
            x == y
                || match (self.kind(x), self.kind(y)) {
                    (
                        NodeKind::Expr(ExprKind::Ref { target: Some(left) }),
                        NodeKind::Expr(ExprKind::Ref {
                            target: Some(right),
                        }),
                    ) => left == right,
                    (
                        NodeKind::Expr(ExprKind::Constant { value: left, .. }),
                        NodeKind::Expr(ExprKind::Constant { value: right, .. }),
                    ) => left == right,
                    _ => false,
                }
        };
        a.container == b.container
            && match (&a.selector, &b.selector) {
                (ElementSelector::Key(x), ElementSelector::Key(y)) => same(*x, *y),
                (ElementSelector::Indices(x), ElementSelector::Indices(y)) => {
                    x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(*x, *y))
                }
                _ => false,
            }
    }

    /// The lexical alias of the nested element `node` names.
    pub(in crate::sim::codegen) fn staged_nested_element(&self, node: NodeId) -> Option<usize> {
        if self.staged_nested_elements.is_empty() {
            return None;
        }
        self.staged_nested_elements.get(&node).copied()
    }

    /// End the staging that `stage_element_members` opened.
    pub(in crate::sim::codegen) fn end_element_member_staging(&mut self) {
        if let Some(added) = self.inner_stagings.pop() {
            for node in added {
                self.staged_nested_elements.remove(&node);
            }
            return;
        }
        self.deferred_selectors.set(false);
        self.staged_element_members.clear();
        self.staged_nested_elements.clear();
        self.end_placed_members();
    }

    /// A fresh access to one leaf of a selected record element.
    fn element_access(
        &mut self,
        path: &str,
        selection: &ElementSelection,
        leaf: &NativeLeaf,
        write: bool,
    ) -> Result<String, String> {
        let IrValueSlot::Element { indices, key } = self.lower_element_slot(path, selection)?
        else {
            unreachable!("element selections lower to element slots");
        };
        // The access of a queued write only types it: nothing changes yet.
        let write = write && self.element_nba_target.is_none();
        let name = format!("_llg_access_{}", self.model.native_accesses.len());
        self.model
            .native_accesses
            .push(crate::sim::ir::IrNativeAccess {
                name: name.clone(),
                receiver: IrChandleExpr::ContainerElement {
                    container: selection.container,
                    indices,
                    key: key.map(Box::new),
                    write,
                },
                kind: IrNativeAccessKind::ElementItem { ty: leaf.ty },
                site: None,
                item_path: leaf.items.clone(),
                function: self.cur_fn_ir,
            });
        Ok(name)
    }

    /// The index selectors, outermost first, of the record element of
    /// container storage whose packed or real member `lhs` names whole
    /// (`rq[k].v`, not an element of a member array): the selectors a
    /// whole-member target evaluates.
    pub(in crate::sim::codegen) fn member_target_selectors(
        &self,
        lhs: NodeId,
    ) -> Option<Vec<NodeId>> {
        let (selection, path) = self.element_member_path(lhs)?;
        let ElementSelector::Indices(indices) = &selection.selector else {
            return None;
        };
        let (_, _, leaves) = self
            .element_leaves(selection.container, selection.depth())
            .ok()?;
        leaves
            .scalars
            .iter()
            .any(|leaf| leaf.path == path)
            .then(|| indices.clone())
    }

    /// Typed read of the element leaf named by `node`.
    pub(in crate::sim::codegen) fn element_leaf_read(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        let Some((name, ty)) = self.element_leaf_symbol(path, node, false)? else {
            return Ok(None);
        };
        Ok(match ty {
            IrClassFieldType::Packed { width, signed, .. } => Some(IrExpr::new(
                IrExprKind::LocalRead(name),
                width,
                signed,
                None,
            )),
            IrClassFieldType::Real { .. } => {
                Some(IrExpr::new(IrExprKind::LocalRead(name), 0, false, None))
            }
            _ => None,
        })
    }

    /// Packed or real target of the element leaf named by `node`.
    pub(in crate::sim::codegen) fn element_leaf_target(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrLhs>, String> {
        let symbol = match self.element_leaf_symbol(path, node, true)? {
            Some(symbol) => Some(symbol),
            None => self.native_member_select_target(path, node)?,
        };
        let Some((name, ty)) = symbol else {
            return Ok(None);
        };
        let (width, signed, two_state, shortreal) = match ty {
            IrClassFieldType::Packed {
                width,
                signed,
                two_state,
            } => (width, signed, two_state, false),
            IrClassFieldType::Real { shortreal } => (0, false, false, shortreal),
            _ => return Ok(None),
        };
        Ok(Some(IrLhs::WholeRef {
            addr: format!("&{name}"),
            width,
            signed,
            two_state,
            shortreal,
        }))
    }
}
