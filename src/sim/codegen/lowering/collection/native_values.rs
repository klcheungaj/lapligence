//! Descriptor-backed native aggregate subroutine storage (SIM-003).
//!
//! An unpacked record without a packed payload (it has string, chandle or
//! real leaves, or is wider than packed transport) is one runtime value with
//! its own recursive descriptor when it is a subroutine formal, result or
//! local. Module records keep their declaration-owned leaf storage; values
//! cross between the two representations leaf by leaf, never through packed
//! vectors or `IrFixedValue`. A fixed record that is one packed value (a
//! procedural-block local) exchanges each leaf with its bits of that value.
use super::super::expressions::AggregateSelection;
use super::aggregates::NATIVE_TAG_MEMBER;
use super::*;
use crate::sim::ir::{
    is_class_handle_kind, native_item_count, validate_native_type, IrNativeAccessKind,
    IrNativeLeafExpr, IrNativeLeafValue, IrNativeValue, IrObjectQuery,
};
use crate::sim::ir::{
    IrElementRefKind, IrElementRoot, IrElementStep, IrFixedValue, IrRefCompanion, IrValueItemRoot,
};

mod conditionals;
mod elements;
pub(in crate::sim::codegen) use elements::HoistedValue;
mod member_select;
mod messages;
mod nba;
mod record_refs;
mod slots;
pub(in crate::sim::codegen::lowering) use member_select::{
    member_select_statement, RecordRefPin, RecordRefSelect,
};
pub(in crate::sim::codegen::lowering) use record_refs::RecordRefDispatch;
mod tagged;
pub(in crate::sim::codegen) use tagged::{
    is_native_tag_path, native_tagged_equality, NativeTaggedRoot,
};

/// Largest number of leaves of one native record. Leaf-wise transfers to and
/// from flattened module storage emit one operation per leaf, so larger
/// records are rejected rather than expanded.
pub(in super::super) const NATIVE_VALUE_MAX_LEAVES: usize = 4096;

/// A native-result call: call node, callee name, resolved callee and function.
type NativeResultCallee = (NodeId, String, Option<NodeId>, NodeId);

/// One side of a leaf-wise native transfer.
#[derive(Clone)]
pub(in super::super) enum NativeEndpoint {
    /// Descriptor-backed value with an item-path prefix.
    Value {
        value: usize,
        prefix: Vec<AggregatePathPart>,
    },
    /// Declaration-owned module record leaves below a path prefix.
    Module(Box<AggregateSelection>),
}

/// Scalar leaf values of an input operand and the source storage of its
/// container members, in companion order.
type NativeInputLeaves = (Vec<IrNativeLeafValue>, Vec<usize>);
/// Every leaf value of a record operand with its path, in declaration order.
pub(in super::super) type LeafReads = Vec<(Vec<AggregatePathPart>, LeafValue)>;

/// One captured leaf value of a transfer.
#[derive(Clone)]
pub(in super::super) enum LeafValue {
    Packed(IrExpr),
    Real(IrExpr),
    String(IrStringExpr),
    Chandle(IrChandleExpr),
    /// A fixed member array in the slot of a native value.
    Slot(usize, NativeFixedLeaf),
    /// A queue, dynamic or associative member's own storage (SIM-007),
    /// read in place: transfers copy it after every scalar leaf is captured.
    Container(usize),
    /// A queue, dynamic or associative member of a cell of a member array
    /// that a native value holds in its slot: an array nested in that slot,
    /// read in place as [`Self::Container`] is.
    Nested(usize, NativeContainerLeaf),
}

/// Diagnostic for a container member where only scalar leaves can travel.
const CONTAINER_LEAF_UNSUPPORTED: &str =
    "a record with a queue, dynamic or associative member is not supported in this context";

impl LeafValue {
    fn into_leaf_expr(self) -> Result<IrNativeLeafExpr, String> {
        Ok(match self {
            LeafValue::Packed(value) => IrNativeLeafExpr::Packed(value),
            LeafValue::Real(value) => IrNativeLeafExpr::Real(value),
            LeafValue::String(value) => IrNativeLeafExpr::String(value),
            LeafValue::Chandle(value) => IrNativeLeafExpr::Chandle(value),
            LeafValue::Container(_) | LeafValue::Slot(..) | LeafValue::Nested(..) => {
                return Err(CONTAINER_LEAF_UNSUPPORTED.to_owned())
            }
        })
    }
}

/// Evaluate `value` once into the local `name` and return its read.
fn capture_leaf(value: LeafValue, name: String, captures: &mut Vec<IrStmt>) -> LeafValue {
    match value {
        LeafValue::Container(container) => LeafValue::Container(container),
        LeafValue::Slot(value, items) => LeafValue::Slot(value, items),
        LeafValue::Nested(value, leaf) => LeafValue::Nested(value, leaf),
        LeafValue::String(value) => {
            captures.push(IrStmt::DeclString {
                name: name.clone(),
                init: Some(value),
            });
            LeafValue::String(IrStringExpr::LocalRead(name))
        }
        LeafValue::Chandle(value) => {
            captures.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
                name.clone(),
                Some(value),
            ))));
            LeafValue::Chandle(IrChandleExpr::LocalRead(name))
        }
        LeafValue::Packed(value) | LeafValue::Real(value) => {
            let (width, signed) = (value.width, value.signed);
            captures.push(IrStmt::DeclLocal {
                name: name.clone(),
                width,
                signed,
                two_state: false,
                init: Some(Box::new(value)),
            });
            let read = IrExpr::new(IrExprKind::LocalRead(name), width, signed, None);
            if width == 0 {
                LeafValue::Real(read)
            } else {
                LeafValue::Packed(read)
            }
        }
    }
}

pub(super) fn leaf_ty(element: &IrContainerElement) -> Result<IrClassFieldType, String> {
    match element {
        IrContainerElement::Packed {
            width,
            signed,
            two_state,
        } => Ok(IrClassFieldType::Packed {
            width: *width,
            signed: *signed,
            two_state: *two_state,
        }),
        IrContainerElement::Real { shortreal } => Ok(IrClassFieldType::Real {
            shortreal: *shortreal,
        }),
        IrContainerElement::String => Ok(IrClassFieldType::String),
        IrContainerElement::Chandle => Ok(IrClassFieldType::Chandle),
        IrContainerElement::Opaque { kind, .. } if is_class_handle_kind(kind) => {
            Ok(IrClassFieldType::Chandle)
        }
        _ => Err("native record leaf has no scalar representation".to_owned()),
    }
}

/// Scalar leaves and container members of one native layout.
#[derive(Default)]
pub(super) struct NativeLeaves {
    pub(super) scalars: Vec<NativeLeaf>,
    pub(super) containers: Vec<NativeContainerLeaf>,
    pub(super) fixed: Vec<NativeFixedLeaf>,
    /// The record has the column form: its packed member arrays are columns,
    /// which a transfer pairs with their items.
    pub(super) columns: bool,
    /// A column-form record whose member arrays, one leaf per cell, would
    /// exceed [`NATIVE_VALUE_MAX_LEAVES`]: each member array of at least
    /// `LLG_RECORD_COLUMN_MIN_CELLS` cells moves as one instead.
    whole_members: bool,
}

/// Whether the cells of `element`, through any fixed dimensions, are
/// structures or unions.
fn holds_record(element: &IrContainerElement) -> bool {
    match element {
        IrContainerElement::Aggregate { .. } | IrContainerElement::Union { .. } => true,
        IrContainerElement::FixedArray { element, .. } => holds_record(element),
        _ => false,
    }
}

/// The leaves `other` of a whole array beside the cell leaves `reads` of a
/// one-dimensional array, keyed as `reads` are: equal paths, or one cell
/// each, which pair left to right (SV 7.6) when their indices differ.
fn paired_cells(reads: &LeafReads, other: LeafReads) -> Option<LeafReads> {
    if other.len() != reads.len() {
        return None;
    }
    if other.iter().zip(reads).all(|((a, _), (b, _))| a == b) {
        return Some(other);
    }
    let cell = |path: &[AggregatePathPart]| matches!(path, [AggregatePathPart::Index(_)]);
    if !reads.iter().all(|(path, _)| cell(path)) || !other.iter().all(|(path, _)| cell(path)) {
        return None;
    }
    Some(
        reads
            .iter()
            .zip(other)
            .map(|((path, _), (_, value))| (path.clone(), value))
            .collect(),
    )
}

/// The scalar leaves of a column-form value whose member arrays up to the
/// dense limit have one leaf per cell (a larger one moves as one).
fn column_cell_leaves(element: &IrContainerElement) -> u64 {
    match element {
        IrContainerElement::Aggregate { members, .. } => {
            members.iter().fold(0u64, |total, member| {
                total.saturating_add(column_cell_leaves(&member.element))
            })
        }
        IrContainerElement::FixedArray { element: item, .. } => match native_item_count(element) {
            Some(count) if !crate::sim::ir::fixed_cells_count(count) => {
                count.saturating_mul(column_cell_leaves(item))
            }
            _ => 0,
        },
        IrContainerElement::Container { .. } => 0,
        _ => 1,
    }
}

/// Whether `count` cells of `item`, each with one leaf per scalar as the
/// cells of a whole value that is a fixed array have, pass the leaf limit.
/// A cell that does not collect is left to the per-cell layout to report.
fn cells_pass_leaf_limit(
    descriptor: &TypeDescriptor,
    item: &IrContainerElement,
    count: u64,
    columns: bool,
    whole_members: bool,
) -> bool {
    let mut cell = NativeLeaves {
        columns,
        whole_members,
        ..NativeLeaves::default()
    };
    // Below an index, as each cell of the array is collected.
    let mut path = vec![AggregatePathPart::Index(0)];
    collect_native_leaves(descriptor, item, &mut path, &mut vec![0], &mut cell).is_ok_and(|()| {
        count.saturating_mul(cell.scalars.len() as u64) > NATIVE_VALUE_MAX_LEAVES as u64
    })
}

fn collect_native_leaves(
    descriptor: &TypeDescriptor,
    element: &IrContainerElement,
    path: &mut Vec<AggregatePathPart>,
    items: &mut Vec<u32>,
    output: &mut NativeLeaves,
) -> Result<(), String> {
    let leaves = &mut output.scalars;
    match (element, &descriptor.shape) {
        (IrContainerElement::Aggregate { members, .. }, TypeShape::Aggregate(layout)) => {
            // Only a whole value or container element is a native tagged
            // union (`collect_native_root_leaves`); a member access below a
            // nested one would have no tag check.
            if layout.kind == AggregateKind::TaggedUnion {
                return Err(format!(
                    "tagged union member `{}` with string, real or handle members nested in a record or array is not supported",
                    aggregate_path_suffix(path)
                ));
            }
            if members.len() != layout.members.len() {
                return Err("native record layout disagrees with its descriptor".to_owned());
            }
            for (index, (member, item)) in layout.members.iter().zip(members).enumerate() {
                if member.initializer.is_some() {
                    return Err(format!(
                        "member default of `{}` in native subroutine storage is not supported",
                        member.name
                    ));
                }
                path.push(AggregatePathPart::Member(member.name.clone()));
                items.push(u32::try_from(index).map_err(|_| "native record is too wide")?);
                collect_native_leaves(&member.descriptor, &item.element, path, items, output)?;
                items.pop();
                path.pop();
            }
            Ok(())
        }
        // A member array of the minimum size that a record keeps in a
        // container moves as one; so does every such member array of a
        // record of the column form whose cells, one leaf each, would exceed
        // the leaf limit, and a whole value that is an array whose cells
        // would.
        (
            IrContainerElement::FixedArray {
                dimensions,
                element: item,
            },
            TypeShape::FixedArray {
                element: item_descriptor,
                ..
            },
        ) if native_item_count(element).is_some_and(|count| {
            (!path.is_empty()
                && count >= crate::sim::ir::LLG_RECORD_COLUMN_MIN_CELLS
                && (output.whole_members
                    || (!output.columns && !super::record_columns::member_column(descriptor))))
                || crate::sim::ir::fixed_cells_count(count)
                || (path.is_empty()
                    && cells_pass_leaf_limit(
                        item_descriptor,
                        item,
                        count,
                        output.columns,
                        output.whole_members,
                    ))
        }) =>
        {
            output.fixed.push(NativeFixedLeaf {
                path: path.clone(),
                items: items.clone(),
                element: item.as_ref().clone(),
                descriptor: descriptor.clone(),
                dimensions: dimensions.clone(),
            });
            Ok(())
        }
        (
            IrContainerElement::FixedArray {
                dimensions,
                element: item,
            },
            TypeShape::FixedArray {
                element: item_descriptor,
                ..
            },
        ) => {
            let count = native_item_count(element).ok_or("native fixed array is too large")?;
            if count > NATIVE_VALUE_MAX_LEAVES as u64 {
                return Err(format!(
                    "native record array member has {count} elements; at most {NATIVE_VALUE_MAX_LEAVES} leaves are supported"
                ));
            }
            for flat in 0..count {
                // Left dimensions vary slowest; each index is the declared one.
                let mut remainder = flat;
                let mut indices = vec![0i32; dimensions.len()];
                for (slot, (left, right)) in dimensions.iter().enumerate().rev() {
                    let extent = i64::from(*left).abs_diff(i64::from(*right)) + 1;
                    let offset = i64::try_from(remainder % extent).map_err(|_| "index")?;
                    remainder /= extent;
                    let declared = if left <= right {
                        i64::from(*left) + offset
                    } else {
                        i64::from(*left) - offset
                    };
                    indices[slot] = i32::try_from(declared).map_err(|_| "native index overflow")?;
                }
                let depth = path.len();
                path.extend(indices.into_iter().map(AggregatePathPart::Index));
                items.push(u32::try_from(flat).map_err(|_| "native array is too large")?);
                collect_native_leaves(item_descriptor, item, path, items, output)?;
                items.pop();
                path.truncate(depth);
            }
            Ok(())
        }
        (
            IrContainerElement::Container { .. },
            TypeShape::Container {
                element: item,
                array,
                ..
            },
        ) => {
            let name = path
                .iter()
                .map(|part| match part {
                    AggregatePathPart::Member(name) => format!(".{name}"),
                    AggregatePathPart::Index(index) => format!("[{index}]"),
                })
                .collect::<String>();
            output.containers.push(NativeContainerLeaf {
                path: path.clone(),
                items: items.clone(),
                element: lower_container_element(item)?,
                kind: super::aggregates::ir_container_kind(array, &name, &descriptor.name)?,
            });
            Ok(())
        }
        (leaf, _) => {
            leaves.push(NativeLeaf {
                path: path.clone(),
                items: items.clone(),
                ty: leaf_ty(leaf)?,
            });
            if leaves.len() > NATIVE_VALUE_MAX_LEAVES {
                return Err(format!(
                    "native record has more than {NATIVE_VALUE_MAX_LEAVES} leaves"
                ));
            }
            Ok(())
        }
    }
}

/// The native value type of a tagged union with string, real, handle or
/// container members: a record of its tag (four-state, so an unassigned
/// union has no active member) and each non-void member's own storage, the
/// same leaves as module storage (`collect_native_tagged_union`).
pub(super) fn native_tagged_element(
    descriptor: &TypeDescriptor,
    layout: &AggregateLayout,
) -> Result<IrContainerElement, String> {
    let tag_bits = layout.tag_bits().ok_or("tagged union has no members")?;
    let mut members = Vec::new();
    if tag_bits > 0 {
        members.push(IrContainerMember {
            name: NATIVE_TAG_MEMBER.to_owned(),
            element: Box::new(IrContainerElement::Packed {
                width: tag_bits,
                signed: false,
                two_state: false,
            }),
        });
    }
    for member in layout
        .members
        .iter()
        .filter(|member| !is_void_member(member))
    {
        members.push(IrContainerMember {
            name: member.name.clone(),
            element: Box::new(lower_container_element(&member.descriptor)?),
        });
    }
    Ok(IrContainerElement::Aggregate {
        type_id: descriptor.id.0,
        members,
    })
}

fn is_void_member(member: &AggregateMember) -> bool {
    matches!(&member.descriptor.shape, TypeShape::Opaque { kind } if kind == "Void")
}

/// Leaves of a whole native value: a tagged union's tag and members by name
/// (void members have no storage), or a record's members recursively.
pub(super) fn collect_native_root_leaves(
    descriptor: &TypeDescriptor,
    element: &IrContainerElement,
    output: &mut NativeLeaves,
) -> Result<(), String> {
    output.whole_members =
        output.columns && column_cell_leaves(element) > NATIVE_VALUE_MAX_LEAVES as u64;
    let (TypeShape::Aggregate(layout), IrContainerElement::Aggregate { members, .. }) =
        (&descriptor.shape, element)
    else {
        return collect_native_leaves(
            descriptor,
            element,
            &mut Vec::new(),
            &mut Vec::new(),
            output,
        );
    };
    if layout.kind != AggregateKind::TaggedUnion {
        return collect_native_leaves(
            descriptor,
            element,
            &mut Vec::new(),
            &mut Vec::new(),
            output,
        );
    }
    let tag_bits = layout.tag_bits().ok_or("tagged union has no members")?;
    let mut items = members.iter();
    let mut position = 0u32;
    if tag_bits > 0 {
        items.next();
        output.scalars.push(NativeLeaf {
            path: vec![AggregatePathPart::Member(NATIVE_TAG_MEMBER.to_owned())],
            items: vec![0],
            ty: IrClassFieldType::Packed {
                width: tag_bits,
                signed: false,
                two_state: false,
            },
        });
        position = 1;
    }
    for (member, item) in layout
        .members
        .iter()
        .filter(|member| !is_void_member(member))
        .zip(items)
    {
        collect_native_leaves(
            &member.descriptor,
            &item.element,
            &mut vec![AggregatePathPart::Member(member.name.clone())],
            &mut vec![position],
            output,
        )?;
        position += 1;
    }
    Ok(())
}

/// Whether a record reaches a built-in mailbox handle, which keeps its own
/// object kind rather than a plain identity leaf. A semaphore handle is an
/// identity leaf (SIM-016) and a process member is a plain handle leaf
/// holding pinned identities (SIM-015).
fn has_builtin_class_leaf(descriptor: &TypeDescriptor) -> bool {
    match &descriptor.shape {
        TypeShape::Opaque { kind } => kind == "Class" && descriptor.name.as_str() == "mailbox",
        TypeShape::Aggregate(layout) => layout
            .members
            .iter()
            .any(|member| has_builtin_class_leaf(&member.descriptor)),
        TypeShape::FixedArray { element, .. } | TypeShape::Container { element, .. } => {
            has_builtin_class_leaf(element)
        }
        _ => false,
    }
}

impl Codegen<'_> {
    /// The native value type of a declaration, or `None` when the existing
    /// packed, fixed-array or leaf storage represents it.
    /// Whether `node` is a non-static class property.
    fn instance_property(&self, node: NodeId) -> bool {
        self.node(node)
            .parent()
            .is_some_and(|parent| matches!(self.kind(parent), NodeKind::ClassDef))
            && self.db.variable_lifetime(node) != VariableLifetime::Static
    }

    pub(in super::super) fn native_value_type(&self, node: NodeId) -> Option<IrContainerElement> {
        let descriptor = self.query_descriptor(node)?;
        let TypeShape::Aggregate(layout) = &descriptor.shape else {
            return None;
        };
        // A tagged union without a packed payload (SIM-007); wider fixed
        // unions use column layout.
        if layout.kind == AggregateKind::TaggedUnion {
            if Self::fixed_descriptor_width_bits(descriptor).is_some()
                || has_builtin_class_leaf(descriptor)
            {
                return None;
            }
            let element = native_tagged_element(descriptor, layout).ok()?;
            validate_native_type(&element, format_args!("native")).ok()?;
            return Some(element);
        }
        // Records whose leaves are all integral are fixed values; beyond
        // packed capacity they use column layout (RTL-101), not native
        // storage. So do records with a member array above the dense
        // threshold, whose real, string and chandle members travel in a
        // native value of their own (RTL-101b). An instance property has no
        // column storage: each object holds one native value of any record.
        if layout.kind != AggregateKind::UnpackedStruct
            || Self::fixed_descriptor_width_bits(descriptor).is_some()
            || (self.record_column_layout(descriptor)
                && !self.instance_property(node)
                && !self.record_ref_natives.contains(&node))
        {
            return None;
        }
        if has_builtin_class_leaf(descriptor) {
            return None;
        }
        let element = lower_container_element(descriptor).ok()?;
        validate_native_type(&element, format_args!("native")).ok()?;
        Some(element)
    }

    /// The model's index of native type `element`, added on first use.
    pub(in crate::sim::codegen) fn native_type_index(
        &mut self,
        element: IrContainerElement,
    ) -> usize {
        match self
            .model
            .native_types
            .iter()
            .position(|existing| *existing == element)
        {
            Some(ty) => ty,
            None => {
                self.model.native_types.push(element);
                self.model.native_types.len() - 1
            }
        }
    }

    /// Intern the type and leaf layout of a native declaration.
    pub(in super::super) fn native_layout(
        &mut self,
        node: NodeId,
    ) -> Result<Option<NativeLayout>, String> {
        if let Some(layout) = self.native_layouts.get(&node) {
            return Ok(Some(layout.clone()));
        }
        let Some(element) = self.native_value_type(node) else {
            return Ok(None);
        };
        let descriptor = self
            .query_descriptor(node)
            .cloned()
            .ok_or("native declaration has no type descriptor")?;
        let mut leaves = NativeLeaves {
            columns: self.record_column_layout(&descriptor),
            ..NativeLeaves::default()
        };
        collect_native_root_leaves(&descriptor, &element, &mut leaves)
            .map_err(|error| format!("{error} (`{}`)", self.node(node).name))?;
        // An array nested in a cell of a member array held in one item is
        // used through an alias a staging binds (`value_slot_member`).
        self.element_staging_possible |= leaves
            .fixed
            .iter()
            .any(|leaf| super::aggregates::element_nests_container(&leaf.element));
        let ty = self.native_type_index(element);
        let layout = NativeLayout {
            ty,
            descriptor,
            leaves: leaves.scalars,
            containers: leaves.containers,
            fixed: leaves.fixed,
        };
        self.native_layouts.insert(node, layout.clone());
        Ok(Some(layout))
    }

    /// Storage for one native declaration of one instance. Automatic storage
    /// is a lexical activation; static storage persists for the model.
    pub(in super::super) fn native_storage_for(
        &mut self,
        inst: NodeId,
        node: NodeId,
        automatic: bool,
    ) -> Result<Option<usize>, String> {
        if let Some(value) = self.native_storage.get(&(inst, node)) {
            return Ok(Some(*value));
        }
        let Some(layout) = self.native_layout(node)? else {
            return Ok(None);
        };
        let companions = self.native_companions(&layout, automatic);
        let index = self.model.native_values.len();
        self.model.native_values.push(IrNativeValue {
            c_name: format!("S_llg_native_{index}"),
            ty: layout.ty,
            activation: automatic,
            companions,
            class_field: None,
            receiver: None,
            marker: false,
            ref_rooted: false,
        });
        self.native_storage.insert((inst, node), index);
        Ok(Some(index))
    }

    /// One companion container per container member of `layout`, with the
    /// value's lifetime: activation storage, or model storage for a static
    /// subroutine value.
    pub(super) fn native_companions(
        &mut self,
        layout: &NativeLayout,
        activation: bool,
    ) -> Vec<usize> {
        layout
            .containers
            .iter()
            .map(|leaf| self.native_companion_container(leaf, activation))
            .collect()
    }

    /// A container of the type of container member `leaf`.
    fn native_companion_container(
        &mut self,
        leaf: &NativeContainerLeaf,
        activation: bool,
    ) -> usize {
        let ir = self.model.containers.len();
        self.model.containers.push(crate::sim::ir::IrContainer {
            c_name: format!("S_llg_container_{ir}"),
            element: leaf.element.clone(),
            kind: leaf.kind.clone(),
            initial_size: None,
            activation,
            class_field: None,
            receiver: None,
        });
        ir
    }

    /// A lexical container holding the items of `leaf` for one transfer. The
    /// caller declares it.
    pub(super) fn fixed_leaf_temporary(&mut self, leaf: &NativeFixedLeaf) -> usize {
        let ir = self.model.containers.len();
        self.model.containers.push(crate::sim::ir::IrContainer {
            c_name: format!("S_llg_container_{ir}"),
            element: leaf.element.clone(),
            kind: IrContainerKind::Dynamic,
            initial_size: super::fixed_values::fixed_array_cell_count(&leaf.dimensions).ok(),
            activation: true,
            class_field: None,
            receiver: None,
        });
        match leaf.dimensions.as_slice() {
            [range] => {
                self.fixed_view_ranges.insert(ir, *range);
            }
            dimensions => {
                self.fixed_view_dims.insert(ir, dimensions.to_vec());
            }
        }
        if matches!(leaf.element, IrContainerElement::Aggregate { .. }) {
            self.staged_container_types
                .insert(ir, leaf.descriptor.clone());
        }
        ir
    }

    /// The companion container of member `path` of native value `value`.
    pub(in super::super) fn native_companion(
        &self,
        value: usize,
        path: &[AggregatePathPart],
    ) -> Option<usize> {
        let layout = self.native_layout_of_value(value).ok()?;
        let position = layout
            .containers
            .iter()
            .position(|leaf| leaf.path == path)?;
        self.model.native_values[value]
            .companions
            .get(position)
            .copied()
    }

    /// A fresh lexical value of the same type as `node`, for caller-side
    /// transfers. The caller declares it with `NativeValueDeclare`.
    pub(in super::super) fn native_temporary(&mut self, node: NodeId) -> Result<usize, String> {
        if self.native_layout(node)?.is_none() {
            if let Some(value) = self.integral_record_temporary(node)? {
                return Ok(value);
            }
        }
        let layout = self.native_layout(node)?.ok_or_else(|| {
            self.locate_error(
                node,
                format!(
                    "a whole record with a member array selected at a run-time index is not supported below {} cells",
                    crate::sim::ir::LLG_RECORD_COLUMN_MIN_CELLS
                ),
            )
        })?;
        let companions = self.native_companions(&layout, true);
        let index = self.model.native_values.len();
        self.model.native_values.push(IrNativeValue {
            c_name: format!("S_llg_native_{index}"),
            ty: layout.ty,
            activation: true,
            companions,
            class_field: None,
            receiver: None,
            marker: false,
            ref_rooted: false,
        });
        self.native_value_layouts.insert(index, node);
        self.native_temporaries.insert(index);
        Ok(index)
    }

    /// A fresh lexical value with the type and layout of native value `like`.
    pub(in super::super) fn native_temporary_like(&mut self, like: usize) -> Result<usize, String> {
        let node = *self
            .native_value_layouts
            .get(&like)
            .ok_or("native value has no declaration layout")?;
        self.native_temporary(node)
    }

    /// The first activation native value or container of the enclosing
    /// subroutine that a fork branch references; branch processes cannot
    /// address it.
    pub(in super::super) fn native_activation_capture(&self, branch: NodeId) -> Option<String> {
        let mut pending = vec![branch];
        while let Some(node) = pending.pop() {
            let targets: Vec<NodeId> = match self.kind(node) {
                NodeKind::Expr(ExprKind::Ref {
                    target: Some(target),
                }) => vec![*target],
                NodeKind::Expr(ExprKind::HierPath { refs, .. }) => {
                    refs.iter().flatten().copied().collect()
                }
                _ => Vec::new(),
            };
            for target in targets {
                let activation = (self
                    .native_roots
                    .get(&target)
                    .is_some_and(|value| self.model.native_values[*value].activation)
                    || self
                        .container_globals
                        .get(&target)
                        .is_some_and(|container| self.model.containers[container.ir].activation))
                    // Shared activation records and containers live in a
                    // fork frame.
                    && !self.shared_locals.contains(&target)
                    // Automatic column records have no fork frame form.
                    || self.activation_records.contains_key(&target)
                        && self.db.variable_lifetime(target) == VariableLifetime::Automatic;
                // A block record of each activation whose declaration
                // statement is in the branch is the branch's own (the
                // frontend hangs its `Var` on an outer block).
                let own = self.node_is_within(target, branch)
                    || self
                        .block_activation_locals
                        .get(&target)
                        .is_some_and(|statement| self.node_is_within(*statement, branch));
                if activation && !self.is_ref_formal(target) && !own {
                    return Some(self.node(target).name.clone());
                }
            }
            pending.extend(self.node(node).children.iter().copied());
        }
        None
    }

    /// Whether a function result uses descriptor-backed native storage.
    pub(in super::super) fn native_return(&self, function: NodeId) -> bool {
        matches!(self.kind(function), NodeKind::FuncTask { ret: Some(_), .. })
            && self.native_value_type(function).is_some()
    }

    fn native_function_nodes(&self, function: NodeId, output: &mut Vec<NodeId>) {
        output.extend(
            self.func_formals(function)
                .into_iter()
                .map(|(formal, _)| formal),
        );
        if self.native_return(function) {
            output.push(function);
        }
        if let Some(body) = self.func_body(function) {
            self.native_body_locals(body, output);
        }
    }

    fn native_body_locals(&self, node: NodeId, output: &mut Vec<NodeId>) {
        if matches!(self.kind(node), NodeKind::Var { .. }) && self.native_value_type(node).is_some()
        {
            if !self.is_body_local(node) {
                return;
            }
            output.push(node);
            return;
        }
        for child in &self.node(node).children {
            self.native_body_locals(*child, output);
        }
    }

    /// Allocate native storage for the formals, result and locals of one
    /// subroutine instance. Static subroutines keep persistent storage.
    pub(in super::super) fn prepare_native_function(
        &mut self,
        inst: NodeId,
        function: NodeId,
        automatic: bool,
    ) -> Result<(), String> {
        let mut nodes = Vec::new();
        self.native_function_nodes(function, &mut nodes);
        for node in nodes {
            let lifetime = match self.kind(node) {
                // A `ref` formal aliases the caller's native value, so it is
                // bound to activation storage (SIM-008).
                NodeKind::FuncArg { direction, .. } => automatic || *direction == DbDirection::Ref,
                NodeKind::FuncTask { .. } => automatic,
                _ => self.db.variable_lifetime(node) == VariableLifetime::Automatic,
            };
            if let Some(value) = self.native_storage_for(inst, node, lifetime)? {
                self.native_value_layouts.insert(value, node);
            }
        }
        Ok(())
    }

    /// Bind the native declarations of the subroutine instance being lowered.
    pub(in super::super) fn bind_native_function(&mut self, inst: NodeId, function: NodeId) {
        let mut nodes = Vec::new();
        self.native_function_nodes(function, &mut nodes);
        self.native_roots = nodes
            .into_iter()
            .filter_map(|node| {
                self.native_storage
                    .get(&(inst, node))
                    .map(|value| (node, *value))
            })
            .collect();
        // Block records of each activation stay named for the process
        // bodies lowered after this subroutine.
        self.native_roots.extend(
            self.block_activation_records
                .unordered()
                .map(|(node, value)| (*node, *value)),
        );
        // A method names the native record properties of its class and its
        // bases through `this` (SIM-011).
        if let Some(class) = self.class_method_owner(function) {
            let mut layers = Vec::new();
            let mut current = self.class_nodes.get(&class).copied();
            while let Some(index) = current {
                layers.push(index);
                current = self.model.classes.get(index).and_then(|class| class.base);
            }
            let properties = self
                .class_native_fields
                .iter()
                .filter(|(_, value)| {
                    self.model.native_values[**value]
                        .class_field
                        .is_some_and(|(owner, _)| layers.contains(&owner))
                })
                .map(|(node, value)| (*node, *value))
                .collect::<Vec<_>>();
            self.native_roots.extend(properties);
        }
    }

    /// Give every native value a wait observes its marker flag: the
    /// model-lifetime values read walks named, and every record property a
    /// wait names through a [`IrNativeAccessKind::ClassRecord`] access, in
    /// each class that shares the property (a derived layout starts with its
    /// base's fields, so the property keeps its index down the family and a
    /// store through a handle of any of those classes may be the observed
    /// one).
    pub(in super::super) fn mark_observed_records(&self, model: &mut crate::sim::ir::IrModel) {
        for value in self.native_value_markers.borrow().iter() {
            if let Some(value) = model.native_values.get_mut(*value) {
                value.marker = true;
            }
        }
        let mut observed = HashSet::new();
        for access in &model.native_accesses {
            let IrNativeAccessKind::ClassRecord { class, field } = access.kind else {
                continue;
            };
            // The class furthest up that declares the property.
            let mut root = class;
            for _ in 0..model.classes.len() {
                match model.classes.get(root).and_then(|class| class.base) {
                    Some(base) if model.classes[base].fields.len() > field => root = base,
                    _ => break,
                }
            }
            observed.insert((root, field));
        }
        if observed.is_empty() {
            return;
        }
        for value in &mut model.native_values {
            let Some((class, field)) = value.class_field else {
                continue;
            };
            let mut current = Some(class);
            for _ in 0..=model.classes.len() {
                let Some(ancestor) = current else {
                    break;
                };
                if observed.contains(&(ancestor, field)) {
                    value.marker = true;
                    break;
                }
                current = model.classes.get(ancestor).and_then(|class| class.base);
            }
        }
    }

    /// Give [`crate::sim::ir::IrNativeValue::ref_rooted`] to every
    /// activation record whose members a call binds to `ref` formals, and to
    /// every record passed whole to a `ref` formal whose values are such
    /// records, until no more change. A formal's values are matched by its
    /// declaration, across instances.
    pub(in super::super) fn mark_ref_rooted_records(&self, model: &mut crate::sim::ir::IrModel) {
        let mut rooted = self.ref_rooted_values.clone();
        let mut nodes = rooted
            .iter()
            .filter_map(|value| self.native_value_layouts.get(value).copied())
            .collect::<HashSet<_>>();
        let mut changed = true;
        while changed {
            changed = false;
            for (value, formal) in &self.whole_ref_actuals {
                if nodes.contains(formal) && rooted.insert(*value) {
                    if let Some(node) = self.native_value_layouts.get(value) {
                        nodes.insert(*node);
                    }
                    changed = true;
                }
            }
        }
        for value in rooted {
            if let Some(value) = model.native_values.get_mut(value) {
                value.ref_rooted = true;
            }
        }
    }

    /// Callee storage of a native formal or result in one instance.
    pub(in super::super) fn native_formal_storage(
        &self,
        inst: NodeId,
        node: NodeId,
    ) -> Option<usize> {
        self.native_storage.get(&(inst, node)).copied()
    }

    /// Whether `node` declares a native formal, result or local.
    pub(in super::super) fn is_native_declaration(&self, node: NodeId) -> bool {
        self.native_layouts.contains_key(&node)
    }

    fn native_layout_of_value(&self, value: usize) -> Result<&NativeLayout, String> {
        self.native_value_layouts
            .get(&value)
            .and_then(|node| self.native_layouts.get(node))
            .ok_or_else(|| "native value has no layout".to_owned())
    }

    /// The path child of select `select` that names a class record
    /// property (`this.r.q` of `this.r.q[k]`, `h.r.q` of `h.r.q[k]`): the
    /// frontend's owner of the selected member is a method's `this`, or the
    /// child is aliased through an explicit handle (SIM-011).
    pub(in super::super) fn property_member_path(
        &self,
        select: NodeId,
        owner: NodeId,
    ) -> Option<NodeId> {
        let this = self.node(owner).name == "this";
        self.select_path_child(select, |child| {
            matches!(self.kind(child), NodeKind::Expr(ExprKind::HierPath { .. }))
                && (this || self.receiver_native_values.contains_key(&child))
        })
    }

    /// Resolve an expression rooted at a bound native declaration to its
    /// value and constant member/index path. `Err` marks a selection rooted
    /// at a native value that has no constant path.
    pub(in super::super) fn native_path_of(
        &self,
        node: NodeId,
    ) -> Result<Option<(usize, Vec<AggregatePathPart>)>, String> {
        match self.kind(node) {
            // A record property of a computed handle (`get().r`), or a member
            // of one, through its alias.
            NodeKind::Expr(ExprKind::MemberSelect { .. })
                if !self.receiver_native_values.is_empty() =>
            {
                let mut members = Vec::new();
                let mut current = node;
                while !self.receiver_native_values.contains_key(&current) {
                    let NodeKind::Expr(ExprKind::MemberSelect { base, member }) =
                        self.kind(current)
                    else {
                        return Ok(None);
                    };
                    members.push(AggregatePathPart::Member(member.clone()));
                    current = *base;
                }
                members.reverse();
                Ok(Some((self.receiver_native_values[&current], members)))
            }
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) => Ok(self
                .native_roots
                .get(target)
                .map(|value| (*value, Vec::new()))),
            NodeKind::Var { .. } | NodeKind::FuncArg { .. } | NodeKind::FuncTask { .. } => Ok(self
                .native_roots
                .get(&node)
                .map(|value| (*value, Vec::new()))),
            NodeKind::Expr(ExprKind::HierPath { parts, refs }) => {
                // A native record class property selected through an explicit
                // handle (SIM-011).
                if let Some(alias) = self.receiver_native_values.get(&node) {
                    let field = self
                        .native_value_layouts
                        .get(alias)
                        .copied()
                        .and_then(|field| refs.iter().rposition(|target| *target == Some(field)))
                        .ok_or("class record property alias lost its declaration")?;
                    return Ok(Some((
                        *alias,
                        parts
                            .iter()
                            .skip(field + 1)
                            .cloned()
                            .map(AggregatePathPart::Member)
                            .collect(),
                    )));
                }
                // A member of a constant element of a nested record array
                // (`r.e[1].h`).
                if let Some(Some(first)) = refs.first() {
                    if matches!(
                        self.kind(*first),
                        NodeKind::Expr(ExprKind::ArraySelect { .. })
                    ) {
                        if let Ok(Some((value, mut path))) = self.native_path_of(*first) {
                            path.extend(
                                parts
                                    .iter()
                                    .skip(1)
                                    .filter(|part| !part.is_empty())
                                    .cloned()
                                    .map(AggregatePathPart::Member),
                            );
                            return Ok(Some((value, path)));
                        }
                    }
                }
                let Some((index, value)) = refs.iter().enumerate().find_map(|(index, target)| {
                    target.and_then(|target| self.native_roots.get(&target).map(|v| (index, *v)))
                }) else {
                    return Ok(None);
                };
                Ok(Some((
                    value,
                    parts
                        .iter()
                        .skip(index + 1)
                        .cloned()
                        .map(AggregatePathPart::Member)
                        .collect(),
                )))
            }
            NodeKind::Expr(ExprKind::ArraySelect { base, indices }) => {
                // The frontend can name a record member array by a detached
                // array node; the captured select path then gives its owner.
                // The path child of a select names an explicit handle.
                let aliased = self.select_path_child(node, |child| {
                    self.receiver_native_values.contains_key(&child)
                });
                let rooted = match self.db.array_select_path(node) {
                    Some(_) if aliased.is_some() => aliased
                        .map(|child| self.native_path_of(child))
                        .transpose()?
                        .flatten(),
                    Some((owner, members)) => {
                        let members = members.iter().cloned().map(AggregatePathPart::Member);
                        match self.native_roots.get(&owner) {
                            Some(value) => Some((*value, members.collect::<Vec<_>>())),
                            // The owner is an element select when records
                            // nest (`r.e[1].a[1]`).
                            None if matches!(
                                self.kind(owner),
                                NodeKind::Expr(ExprKind::ArraySelect { .. })
                            ) =>
                            {
                                self.native_path_of(owner).ok().flatten().map(
                                    |(value, mut path)| {
                                        path.extend(members);
                                        (value, path)
                                    },
                                )
                            }
                            None => match self.property_member_path(node, owner) {
                                Some(child) => self.native_path_of(child)?,
                                None => None,
                            },
                        }
                    }
                    None => self.native_path_of(*base)?,
                };
                let Some((value, mut path)) = rooted else {
                    return Ok(None);
                };
                // An element of a container member selects the container.
                if self.native_companion(value, &path).is_some() {
                    return Ok(None);
                }
                // A run-time index inside a packed leaf (`s.pa[k]`) is a
                // packed select of that leaf, which its projection lowers.
                if indices
                    .iter()
                    .any(|index| self.eval_bound_i128(*index).is_err())
                    && self.native_packed_path(value, &path)?
                {
                    return Ok(None);
                }
                for index in indices {
                    let index = self
                        .eval_bound_i128(*index)
                        .ok()
                        .and_then(|index| i32::try_from(index).ok())
                        .ok_or_else(|| {
                            self.locate_error(
                                *index,
                                "runtime index into a native record array member is not supported",
                            )
                        })?;
                    path.push(AggregatePathPart::Index(index));
                }
                Ok(Some((value, path)))
            }
            _ => Ok(None),
        }
    }

    /// Whether `path` below native value `value` names a packed leaf or a
    /// selection inside one, also a packed item of a member array the value
    /// holds in one slot.
    fn native_packed_path(&self, value: usize, path: &[AggregatePathPart]) -> Result<bool, String> {
        let layout = self.native_layout_of_value(value)?;
        let packed = |ty: IrClassFieldType| matches!(ty, IrClassFieldType::Packed { .. });
        Ok(layout
            .leaves
            .iter()
            .any(|leaf| path.starts_with(&leaf.path) && packed(leaf.ty))
            || (1..=path.len()).any(|end| {
                fixed_item_leaf(&layout.fixed, &path[..end]).is_some_and(|leaf| packed(leaf.ty))
            }))
    }

    /// The leaf selected by a native-rooted expression, if it is one leaf.
    pub(in super::super) fn native_leaf_of(
        &self,
        node: NodeId,
    ) -> Result<Option<(usize, NativeLeaf)>, String> {
        // Real, string and chandle members of a column-layout record value
        // are items of the record's native value.
        if let Some(leaf) = self.record_native_leaf(node) {
            return Ok(Some(leaf));
        }
        // Most nodes select nothing of a native value, which is the cheaper
        // question.
        let path = self.native_path_of(node);
        if matches!(path, Ok(None)) {
            return Ok(None);
        }
        // A cell selected at run time is no single leaf; the member select
        // locates it.
        if self.selects_at_run_time(node) {
            return Ok(None);
        }
        let Some((value, path)) = path? else {
            return Ok(None);
        };
        let layout = self.native_layout_of_value(value)?;
        if let Some(leaf) = layout.leaves.iter().find(|leaf| leaf.path == path) {
            return Ok(Some((value, leaf.clone())));
        }
        if let Some(leaf) = fixed_item_leaf(&layout.fixed, &path) {
            return Ok(Some((value, leaf)));
        }
        if layout
            .fixed
            .iter()
            .any(|leaf| leaf.path.starts_with(&path) || path.starts_with(&leaf.path))
        {
            return Ok(None);
        }
        if layout.leaves.iter().any(|leaf| {
            leaf.path.starts_with(&path)
                || (path.starts_with(&leaf.path)
                    && matches!(leaf.ty, IrClassFieldType::Packed { .. }))
        }) {
            // A sub-record, or a selection inside a packed leaf that the
            // fixed projections lower.
            return Ok(None);
        }
        Err(format!(
            "native record selection `{}` does not name a member",
            aggregate_path_suffix(&path)
        ))
    }

    /// The packed leaf whose path is a prefix of a native selection, with the
    /// remaining member/index path and the leaf type descriptor.
    #[allow(clippy::type_complexity)]
    pub(in super::super) fn native_packed_leaf_prefix(
        &self,
        node: NodeId,
    ) -> Result<Option<(usize, NativeLeaf, Vec<AggregatePathPart>, TypeDescriptor)>, String> {
        let Some((value, path)) = self.native_path_of(node)? else {
            return Ok(None);
        };
        let layout = self.native_layout_of_value(value)?;
        // A packed member of a cell of a member array held in one slot is an
        // item of that slot (`s.big[3].v[0]`), named by its longest prefix.
        let slot_item = || {
            (1..=path.len()).rev().find_map(|end| {
                fixed_item_leaf(&layout.fixed, &path[..end])
                    .filter(|leaf| matches!(leaf.ty, IrClassFieldType::Packed { .. }))
            })
        };
        let Some(leaf) = layout
            .leaves
            .iter()
            .find(|leaf| {
                path.starts_with(&leaf.path) && matches!(leaf.ty, IrClassFieldType::Packed { .. })
            })
            .cloned()
            .or_else(slot_item)
        else {
            return Ok(None);
        };
        let descriptor = Self::descriptor_at_path(&layout.descriptor, &leaf.path)
            .ok_or("native packed leaf has no type")?;
        Ok(Some((
            value,
            leaf.clone(),
            path[leaf.path.len()..].to_vec(),
            descriptor,
        )))
    }

    pub(in super::super) fn native_leaf_target_of(
        &mut self,
        value: usize,
        leaf: &NativeLeaf,
    ) -> IrLhs {
        self.native_leaf_lhs(value, leaf)
    }

    /// Read of the handle leaf at `path` below native value `value`.
    pub(in super::super) fn native_handle_leaf(
        &mut self,
        value: usize,
        path: &[AggregatePathPart],
    ) -> Result<Option<IrChandleExpr>, String> {
        let Some(leaf) = self
            .native_layout_of_value(value)?
            .leaves
            .iter()
            .find(|leaf| leaf.path == path && leaf.ty == IrClassFieldType::Chandle)
            .cloned()
        else {
            return Ok(None);
        };
        Ok(Some(IrChandleExpr::LocalRead(
            self.native_leaf_symbol(value, &leaf),
        )))
    }

    /// Model-level access name of one native leaf, shared by all uses.
    pub(in super::super) fn native_leaf_symbol(
        &mut self,
        value: usize,
        leaf: &NativeLeaf,
    ) -> String {
        if let Some(name) = self.native_leaf_symbols.get(&(value, leaf.items.clone())) {
            return name.clone();
        }
        let name = format!("_llg_access_{}", self.model.native_accesses.len());
        self.model
            .native_accesses
            .push(crate::sim::ir::IrNativeAccess {
                name: name.clone(),
                receiver: IrChandleExpr::Null,
                kind: IrNativeAccessKind::ValueItem { value, ty: leaf.ty },
                site: None,
                item_path: leaf.items.clone(),
                function: None,
            });
        self.native_leaf_symbols
            .insert((value, leaf.items.clone()), name.clone());
        name
    }

    fn native_leaf_read(&mut self, value: usize, leaf: &NativeLeaf) -> LeafValue {
        let name = self.native_leaf_symbol(value, leaf);
        match leaf.ty {
            IrClassFieldType::Packed { width, signed, .. } => LeafValue::Packed(IrExpr::new(
                IrExprKind::LocalRead(name),
                width,
                signed,
                None,
            )),
            IrClassFieldType::Real { .. } => {
                LeafValue::Real(IrExpr::new(IrExprKind::LocalRead(name), 0, false, None))
            }
            IrClassFieldType::String => LeafValue::String(IrStringExpr::LocalRead(name)),
            IrClassFieldType::Chandle => LeafValue::Chandle(IrChandleExpr::LocalRead(name)),
        }
    }

    fn native_leaf_lhs(&mut self, value: usize, leaf: &NativeLeaf) -> IrLhs {
        let name = self.native_leaf_symbol(value, leaf);
        let (width, signed, two_state, shortreal) = match leaf.ty {
            IrClassFieldType::Packed {
                width,
                signed,
                two_state,
            } => (width, signed, two_state, false),
            IrClassFieldType::Real { shortreal } => (0, false, false, shortreal),
            _ => (0, false, false, false),
        };
        IrLhs::WholeRef {
            addr: format!("&{name}"),
            width,
            signed,
            two_state,
            shortreal,
        }
    }

    /// Packed or real read of a native leaf; `None` for other expressions.
    pub(in super::super) fn native_leaf_expr(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        let Some((value, leaf)) = self.native_leaf_of(node)? else {
            return self.element_leaf_read(path, node);
        };
        Ok(match self.native_leaf_read(value, &leaf) {
            LeafValue::Packed(value) | LeafValue::Real(value) => Some(value),
            _ => None,
        })
    }

    /// Packed or real target of a native leaf; `None` for other lvalues.
    pub(in super::super) fn native_leaf_target(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrLhs>, String> {
        let Some((value, leaf)) = self.native_leaf_of(node)? else {
            return self.element_leaf_target(path, node);
        };
        Ok(matches!(
            leaf.ty,
            IrClassFieldType::Packed { .. } | IrClassFieldType::Real { .. }
        )
        .then(|| self.native_leaf_lhs(value, &leaf)))
    }

    /// Access name of a native string or chandle leaf, for reads and writes.
    pub(in super::super) fn native_object_leaf(
        &mut self,
        path: &str,
        node: NodeId,
        string: bool,
    ) -> Result<Option<String>, String> {
        let Some((value, leaf)) = self.native_leaf_of(node)? else {
            // Reads of element strings and handles resolve earlier (see
            // `lower_string`/`lower_chandle`); this path names write targets.
            let wanted = if string {
                IrClassFieldType::String
            } else {
                IrClassFieldType::Chandle
            };
            if self.element_leaf_kind(node) != Some(wanted) {
                return Ok(None);
            }
            return Ok(self
                .element_leaf_symbol(path, node, true)?
                .map(|(name, _)| name));
        };
        let matches = if string {
            leaf.ty == IrClassFieldType::String
        } else {
            leaf.ty == IrClassFieldType::Chandle
        };
        Ok(matches.then(|| self.native_leaf_symbol(value, &leaf)))
    }

    /// Kind test used by expression classification (no IR is created).
    pub(in super::super) fn native_leaf_kind(&self, node: NodeId) -> Option<IrClassFieldType> {
        self.native_leaf_of(node)
            .ok()
            .flatten()
            .map(|(_, leaf)| leaf.ty)
            .or_else(|| self.element_leaf_kind(node))
    }

    /// Whether an lvalue writes native subroutine storage.
    pub(in super::super) fn native_target(&self, node: NodeId) -> bool {
        matches!(self.native_path_of(node), Ok(Some(_)) | Err(_))
    }

    /// Whether an lvalue is a record (or record selection) with string or
    /// chandle leaves: a native root or a module record whose leaves are
    /// separate model objects rather than one packed signal.
    pub(in super::super) fn native_record_target(&self, node: NodeId) -> bool {
        if matches!(self.native_path_of(node), Ok(Some(_))) {
            return true;
        }
        self.resolve_unpacked_aggregate(node)
            .is_some_and(|selection| {
                selection
                    .storage
                    .leaves
                    .iter()
                    .any(|leaf| leaf.path.starts_with(&selection.prefix) && leaf.object.is_some())
            })
    }

    // ── Whole-value transfers ───────────────────────────────────────────

    /// A whole native value or native/module record selection.
    pub(in super::super) fn native_endpoint(
        &self,
        node: NodeId,
    ) -> Result<Option<(NativeEndpoint, TypeDescriptor)>, String> {
        if let Some((value, prefix)) = self.native_path_of(node)? {
            let layout = self.native_layout_of_value(value)?;
            // Only selections above the leaves are record values; a packed
            // struct or packed array member is one scalar leaf.
            let below =
                |path: &[AggregatePathPart]| path.len() > prefix.len() && path.starts_with(&prefix);
            let above = layout.leaves.iter().any(|leaf| below(&leaf.path))
                || layout.fixed.iter().any(|leaf| below(&leaf.path))
                || layout.containers.iter().any(|leaf| below(&leaf.path));
            let inside_fixed = layout
                .fixed
                .iter()
                .any(|leaf| prefix.len() > leaf.path.len() && prefix.starts_with(&leaf.path));
            if (!above && !inside_fixed) || self.selects_slot_array(value, &prefix) {
                return Ok(None);
            }
            // A select inside a scalar item of such a slot (`s.big[3].pa[1]`).
            if !above
                && (1..prefix.len())
                    .any(|end| fixed_item_leaf(&layout.fixed, &prefix[..end]).is_some())
            {
                return Ok(None);
            }
            let descriptor = Self::descriptor_at_path(&layout.descriptor, &prefix)
                .ok_or("native record selection has no type")?;
            // A scalar inside a member array the record holds in its own slot
            // is one item leaf (`fixed_item_leaf`), not a record value.
            let scalar = match &descriptor.shape {
                TypeShape::Aggregate(aggregate) => matches!(
                    aggregate.kind,
                    AggregateKind::PackedStruct | AggregateKind::PackedUnion
                ),
                TypeShape::PackedAtom { .. }
                | TypeShape::Real { .. }
                | TypeShape::String
                | TypeShape::Opaque { .. } => true,
                TypeShape::FixedArray { .. } | TypeShape::Container { .. } => false,
            };
            if !above && scalar {
                return Ok(None);
            }
            return Ok(Some((NativeEndpoint::Value { value, prefix }, descriptor)));
        }
        Ok(self.resolve_unpacked_aggregate(node).map(|selection| {
            let descriptor = selection.descriptor.clone();
            (NativeEndpoint::Module(Box::new(selection)), descriptor)
        }))
    }

    fn endpoint_leaves(
        &self,
        endpoint: &NativeEndpoint,
    ) -> Result<Vec<(Vec<AggregatePathPart>, NativeEndpointLeaf)>, String> {
        match endpoint {
            // Scalar leaves, then container members, each in declaration
            // order, so both representations pair leaves alike.
            NativeEndpoint::Value { value, prefix } => {
                let layout = self.native_layout_of_value(*value)?;
                let mut leaves = layout
                    .leaves
                    .iter()
                    .filter(|leaf| leaf.path.starts_with(prefix))
                    .map(|leaf| {
                        (
                            leaf.path[prefix.len()..].to_vec(),
                            NativeEndpointLeaf::Value(*value, leaf.clone()),
                        )
                    })
                    .collect::<Vec<_>>();
                for (leaf, companion) in layout
                    .containers
                    .iter()
                    .zip(&self.model.native_values[*value].companions)
                {
                    if leaf.path.starts_with(prefix) {
                        leaves.push((
                            leaf.path[prefix.len()..].to_vec(),
                            NativeEndpointLeaf::Container(*companion),
                        ));
                    }
                }
                for leaf in &layout.fixed {
                    if leaf.path.starts_with(prefix) {
                        leaves.push((
                            leaf.path[prefix.len()..].to_vec(),
                            NativeEndpointLeaf::Slot(*value, Box::new(leaf.clone())),
                        ));
                    } else if prefix.starts_with(&leaf.path) {
                        // A sub-record inside one item of the array: its
                        // scalar items, then the arrays nested in it.
                        let (mut scalars, mut nested) = (Vec::new(), Vec::new());
                        match fixed_item_at(leaf, prefix) {
                            Some((items, element)) => fixed_item_leaves(
                                prefix.clone(),
                                items,
                                element,
                                &mut scalars,
                                Some(&mut nested),
                            )?,
                            // A row of a multidimensional array is a run of
                            // items, not one.
                            None => {
                                fixed_item_leaves(
                                    leaf.path.clone(),
                                    leaf.items.clone(),
                                    &IrContainerElement::FixedArray {
                                        dimensions: leaf.dimensions.clone(),
                                        element: Box::new(leaf.element.clone()),
                                    },
                                    &mut scalars,
                                    Some(&mut nested),
                                )?;
                                scalars.retain(|item| item.path.starts_with(prefix));
                                nested.retain(|item| item.path.starts_with(prefix));
                            }
                        }
                        leaves.extend(scalars.into_iter().map(|item| {
                            (
                                item.path[prefix.len()..].to_vec(),
                                NativeEndpointLeaf::Value(*value, item),
                            )
                        }));
                        leaves.extend(nested.into_iter().map(|item| {
                            (
                                item.path[prefix.len()..].to_vec(),
                                NativeEndpointLeaf::Nested(*value, Box::new(item)),
                            )
                        }));
                    }
                }
                Ok(leaves)
            }
            NativeEndpoint::Module(selection) => {
                let selected = selection
                    .storage
                    .leaves
                    .iter()
                    .filter(|leaf| leaf.path.starts_with(&selection.prefix));
                let (containers, scalars): (Vec<_>, Vec<_>) =
                    selected.partition(|leaf| leaf.container.is_some());
                Ok(scalars
                    .into_iter()
                    .map(|leaf| {
                        (
                            leaf.path[selection.prefix.len()..].to_vec(),
                            NativeEndpointLeaf::Module(Box::new(leaf.clone())),
                        )
                    })
                    .chain(containers.into_iter().filter_map(|leaf| {
                        leaf.container.as_ref().map(|container| {
                            (
                                leaf.path[selection.prefix.len()..].to_vec(),
                                NativeEndpointLeaf::Container(container.ir),
                            )
                        })
                    }))
                    .collect())
            }
        }
    }

    fn endpoint_leaf_read(&mut self, leaf: &NativeEndpointLeaf) -> Result<LeafValue, String> {
        match leaf {
            NativeEndpointLeaf::Value(value, leaf) => Ok(self.native_leaf_read(*value, leaf)),
            NativeEndpointLeaf::Container(container) => Ok(LeafValue::Container(*container)),
            NativeEndpointLeaf::Slot(value, leaf) => Ok(LeafValue::Slot(*value, (**leaf).clone())),
            NativeEndpointLeaf::Nested(value, leaf) => {
                Ok(LeafValue::Nested(*value, (**leaf).clone()))
            }
            NativeEndpointLeaf::Column(_) => Err(CONTAINER_LEAF_UNSUPPORTED.to_owned()),
            NativeEndpointLeaf::Cell(array) => Ok(LeafValue::Packed(
                self.record_column_read(&RecordColumn::Cell(*array))?,
            )),
            NativeEndpointLeaf::Module(leaf) => {
                if let Some(object) = leaf.object {
                    let object = self.reference_object(object);
                    return Ok(match self.model.objects[object].ty {
                        IrObjectType::String => LeafValue::String(IrStringExpr::Read(object)),
                        IrObjectType::Chandle | IrObjectType::Semaphore => {
                            LeafValue::Chandle(IrChandleExpr::Read(object))
                        }
                        IrObjectType::Process => {
                            return Err("process record members cannot be copied".to_owned())
                        }
                    });
                }
                if let Some(image) = self.column_leaf_image(leaf) {
                    return Ok(LeafValue::Packed(image));
                }
                let value = self.aggregate_leaf_read(leaf)?;
                Ok(if value.is_real() {
                    LeafValue::Real(value)
                } else {
                    LeafValue::Packed(value)
                })
            }
        }
    }

    /// Write one captured leaf. A nonblocking write queues the leaf; only
    /// module record leaves (persistent model storage) are nonblocking
    /// targets, because a native root's leaves move when the root is
    /// replaced.
    fn endpoint_leaf_write(
        &mut self,
        path: &str,
        leaf: &NativeEndpointLeaf,
        value: LeafValue,
        nba: bool,
    ) -> Result<IrStmt, String> {
        match (&value, leaf) {
            (LeafValue::Packed(_) | LeafValue::Real(_), NativeEndpointLeaf::Cell(array)) => {
                let lhs = self.record_column_lhs(&RecordColumn::Cell(*array))?;
                let (LeafValue::Packed(value) | LeafValue::Real(value)) = value else {
                    return Err(CONTAINER_LEAF_UNSUPPORTED.to_owned());
                };
                return Ok(IrStmt::Assign {
                    rhs: apply_lhs_assignment_context(&self.model, &lhs, value),
                    lhs,
                    nba,
                });
            }
            (LeafValue::Slot(source, slot), NativeEndpointLeaf::Container(target)) if !nba => {
                return Ok(IrStmt::Container(Box::new(
                    IrContainerStmt::ValueItemToContainer {
                        root: IrValueItemRoot::Value(*source),
                        items: slot.items.clone(),
                        container: *target,
                    },
                )));
            }
            (LeafValue::Container(source), NativeEndpointLeaf::Slot(target, slot)) if nba => {
                // The member array is an item of the value tree: the copy is
                // taken now and finds the item again when it commits.
                self.require_persistent_native(path, *target)?;
                return Ok(IrStmt::Block(vec![
                    IrStmt::Container(Box::new(IrContainerStmt::NbaLocate {
                        root: IrValueItemRoot::Value(*target),
                        items: slot.items.clone(),
                        selects: Vec::new(),
                    })),
                    IrStmt::Container(Box::new(IrContainerStmt::ContainerNonblocking {
                        target: None,
                        src: *source,
                        delay: None,
                    })),
                    IrStmt::Container(Box::new(IrContainerStmt::NbaLocateEnd)),
                ]));
            }
            (LeafValue::Container(source), NativeEndpointLeaf::Slot(target, slot)) => {
                return Ok(IrStmt::Container(Box::new(
                    IrContainerStmt::ContainerToValueItem {
                        container: *source,
                        root: IrValueItemRoot::Value(*target),
                        items: slot.items.clone(),
                    },
                )));
            }
            (LeafValue::Slot(source, slot), target @ NativeEndpointLeaf::Slot(..))
            | (LeafValue::Slot(source, slot), target @ NativeEndpointLeaf::Container(_)) => {
                // Through a temporary: a nonblocking container write takes its
                // value now, and two slots have no direct copy.
                let temporary = self.fixed_leaf_temporary(slot);
                let mut block = vec![
                    IrStmt::Container(Box::new(IrContainerStmt::Declare(temporary))),
                    IrStmt::Container(Box::new(IrContainerStmt::ValueItemToContainer {
                        root: IrValueItemRoot::Value(*source),
                        items: slot.items.clone(),
                        container: temporary,
                    })),
                ];
                block.push(self.endpoint_leaf_write(
                    path,
                    target,
                    LeafValue::Container(temporary),
                    nba,
                )?);
                return Ok(IrStmt::Block(block));
            }
            (_, NativeEndpointLeaf::Slot(..)) | (LeafValue::Slot(..), _) => {
                return Err(format!(
                    "native record transfer pairs a member array with a scalar leaf in `{path}`"
                ));
            }
            (LeafValue::Nested(source, nested), NativeEndpointLeaf::Container(target)) if !nba => {
                return Ok(IrStmt::Container(Box::new(
                    IrContainerStmt::ValueItemToContainer {
                        root: IrValueItemRoot::Value(*source),
                        items: nested.items.clone(),
                        container: *target,
                    },
                )));
            }
            (LeafValue::Container(source), NativeEndpointLeaf::Nested(target, nested)) if nba => {
                // As for a member array in the slot: the copy is taken now
                // and finds the nested array again when it commits.
                self.require_persistent_native(path, *target)?;
                return Ok(IrStmt::Block(vec![
                    IrStmt::Container(Box::new(IrContainerStmt::NbaLocate {
                        root: IrValueItemRoot::Value(*target),
                        items: nested.items.clone(),
                        selects: Vec::new(),
                    })),
                    IrStmt::Container(Box::new(IrContainerStmt::ContainerNonblocking {
                        target: None,
                        src: *source,
                        delay: None,
                    })),
                    IrStmt::Container(Box::new(IrContainerStmt::NbaLocateEnd)),
                ]));
            }
            (LeafValue::Container(source), NativeEndpointLeaf::Nested(target, nested)) => {
                return Ok(IrStmt::Container(Box::new(
                    IrContainerStmt::ContainerToValueItem {
                        container: *source,
                        root: IrValueItemRoot::Value(*target),
                        items: nested.items.clone(),
                    },
                )));
            }
            (LeafValue::Nested(source, nested), target @ NativeEndpointLeaf::Nested(..))
            | (LeafValue::Nested(source, nested), target @ NativeEndpointLeaf::Container(_)) => {
                let temporary = self.native_companion_container(nested, true);
                let mut block = vec![
                    IrStmt::Container(Box::new(IrContainerStmt::Declare(temporary))),
                    IrStmt::Container(Box::new(IrContainerStmt::ValueItemToContainer {
                        root: IrValueItemRoot::Value(*source),
                        items: nested.items.clone(),
                        container: temporary,
                    })),
                ];
                block.push(self.endpoint_leaf_write(
                    path,
                    target,
                    LeafValue::Container(temporary),
                    nba,
                )?);
                return Ok(IrStmt::Block(block));
            }
            (_, NativeEndpointLeaf::Nested(..)) | (LeafValue::Nested(..), _) => {
                return Err(format!(
                    "native record transfer pairs a container member with a scalar leaf in `{path}`"
                ));
            }
            _ => {}
        }
        if let LeafValue::Container(source) = value {
            let NativeEndpointLeaf::Container(target) = leaf else {
                return Err(format!(
                    "native record transfer pairs a container member with a scalar leaf in `{path}`"
                ));
            };
            if nba {
                if !self.model.containers[*target].is_global_storage() {
                    return Err(format!(
                        "nonblocking assignment to a container member of an automatic record in `{path}` is illegal (SV 6.21, 10.4.2)"
                    ));
                }
                return Ok(IrStmt::Container(Box::new(
                    IrContainerStmt::ContainerNonblocking {
                        target: Some(*target),
                        src: source,
                        delay: None,
                    },
                )));
            }
            return Ok(IrStmt::Container(Box::new(IrContainerStmt::Copy {
                dst: *target,
                src: source,
            })));
        }
        if matches!(leaf, NativeEndpointLeaf::Container(_)) {
            return Err(format!(
                "native record transfer pairs a container member with a scalar leaf in `{path}`"
            ));
        }
        if nba {
            let leaf = match leaf {
                NativeEndpointLeaf::Module(leaf) => leaf,
                NativeEndpointLeaf::Value(native, leaf) => {
                    return self.native_leaf_nba(path, *native, leaf, value)
                }
                NativeEndpointLeaf::Container(_)
                | NativeEndpointLeaf::Slot(..)
                | NativeEndpointLeaf::Nested(..)
                | NativeEndpointLeaf::Column(_)
                | NativeEndpointLeaf::Cell(_) => return Err(CONTAINER_LEAF_UNSUPPORTED.to_owned()),
            };
            return match value {
                LeafValue::Container(_) | LeafValue::Slot(..) | LeafValue::Nested(..) => {
                    Err(CONTAINER_LEAF_UNSUPPORTED.to_owned())
                }
                LeafValue::String(value) => self.object_leaf_nba(
                    path,
                    self.reference_object(leaf.object.ok_or("string leaf has no storage")?),
                    NativeNbaValue::String(value),
                ),
                LeafValue::Chandle(value) => self.object_leaf_nba(
                    path,
                    self.reference_object(leaf.object.ok_or("chandle leaf has no storage")?),
                    NativeNbaValue::Chandle(value),
                ),
                LeafValue::Packed(value) | LeafValue::Real(value) => {
                    let lhs = self.aggregate_leaf_lhs(leaf)?;
                    Ok(IrStmt::Assign {
                        rhs: apply_lhs_assignment_context(&self.model, &lhs, value),
                        lhs,
                        nba: true,
                    })
                }
            };
        }
        match (leaf, value) {
            (
                NativeEndpointLeaf::Container(_)
                | NativeEndpointLeaf::Slot(..)
                | NativeEndpointLeaf::Nested(..)
                | NativeEndpointLeaf::Column(_)
                | NativeEndpointLeaf::Cell(_),
                _,
            )
            | (_, LeafValue::Container(_) | LeafValue::Slot(..) | LeafValue::Nested(..)) => {
                Err(CONTAINER_LEAF_UNSUPPORTED.to_owned())
            }
            (NativeEndpointLeaf::Value(native, leaf), LeafValue::String(value)) => {
                let name = self.native_leaf_symbol(*native, leaf);
                Ok(IrStmt::Object(Box::new(IrObjectStmt::StringAssignLocal(
                    name, value,
                ))))
            }
            (NativeEndpointLeaf::Value(native, leaf), LeafValue::Chandle(value)) => {
                let name = self.native_leaf_symbol(*native, leaf);
                Ok(IrStmt::Object(Box::new(IrObjectStmt::ChandleAssignLocal(
                    name, value,
                ))))
            }
            (
                NativeEndpointLeaf::Value(native, leaf),
                LeafValue::Packed(value) | LeafValue::Real(value),
            ) => {
                let lhs = self.native_leaf_lhs(*native, leaf);
                Ok(IrStmt::Assign {
                    rhs: apply_lhs_assignment_context(&self.model, &lhs, value),
                    lhs,
                    nba: false,
                })
            }
            (NativeEndpointLeaf::Module(leaf), LeafValue::String(value)) => {
                let object =
                    self.reference_object(leaf.object.ok_or("string leaf has no storage")?);
                Ok(IrStmt::Object(Box::new(IrObjectStmt::StringAssign(
                    object, value,
                ))))
            }
            (NativeEndpointLeaf::Module(leaf), LeafValue::Chandle(value)) => {
                let object =
                    self.reference_object(leaf.object.ok_or("chandle leaf has no storage")?);
                Ok(IrStmt::Object(Box::new(IrObjectStmt::ChandleAssign(
                    object, value,
                ))))
            }
            (
                NativeEndpointLeaf::Module(leaf),
                LeafValue::Packed(value) | LeafValue::Real(value),
            ) => {
                let lhs = self.aggregate_leaf_lhs(leaf)?;
                Ok(IrStmt::Assign {
                    rhs: apply_lhs_assignment_context(&self.model, &lhs, value),
                    lhs,
                    nba: false,
                })
            }
        }
    }

    /// Copy `source` into `target` leaf by leaf. Every source leaf is
    /// captured before the first write, so overlapping selections copy the
    /// original value.
    pub(in super::super) fn native_transfer(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        source: &NativeEndpoint,
        nba: bool,
    ) -> Result<IrStmt, String> {
        if let (
            NativeEndpoint::Value {
                value: dst,
                prefix: dst_prefix,
            },
            NativeEndpoint::Value {
                value: src,
                prefix: src_prefix,
            },
        ) = (target, source)
        {
            if !nba
                && dst_prefix.is_empty()
                && src_prefix.is_empty()
                && self.model.native_values[*dst].ty == self.model.native_values[*src].ty
            {
                return Ok(IrStmt::NativeValueCopy {
                    dst: *dst,
                    src: *src,
                });
            }
        }
        if let Some(statement) = self.record_cell_endpoint_transfer(path, target, source, nba)? {
            return Ok(statement);
        }
        let targets = self.endpoint_leaves(target)?;
        let sources = self.endpoint_leaves(source)?;
        let descriptor = self.endpoint_descriptor(target)?;
        self.native_leaf_transfer(path, &descriptor, targets, sources, nba)
    }

    /// Copy between `other` and a selection that names one record cell of a
    /// member column, which has no leaf of its own: each leaf of `other`
    /// takes or gives its bits of the cell.
    fn record_cell_endpoint_transfer(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        source: &NativeEndpoint,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        let (selection, column, other, write) =
            if let Some((selection, column)) = record_cell_selection(target) {
                (selection, column, source, true)
            } else if let Some((selection, column)) = record_cell_selection(source) {
                (selection, column, target, false)
            } else {
                return Ok(None);
            };
        let Some(array) = column.array.as_ref().map(|array| array.ir) else {
            return Ok(None);
        };
        let array = self.reference_array(array);
        let root = self
            .query_descriptor(selection.root)
            .ok_or("record selection has no type")?;
        let Some(cell) = record_cell_of(root, &column.path, &selection.prefix) else {
            return Ok(None);
        };
        let within = selection.prefix[column.path.len()..].to_vec();
        let mut leaves = Vec::new();
        for (relative, leaf) in self.endpoint_leaves(other)? {
            match leaf {
                NativeEndpointLeaf::Slot(value, fixed) => {
                    let base = fixed.path.len() - relative.len();
                    leaves.extend(fixed_leaf_items(&fixed)?.into_iter().map(|item| {
                        (
                            item.path[base..].to_vec(),
                            NativeEndpointLeaf::Value(value, item),
                        )
                    }));
                }
                leaf => leaves.push((relative, leaf)),
            }
        }
        if leaves.is_empty() {
            return Err(format!(
                "native record transfer in `{path}` moves one record cell into another"
            ));
        }
        let mut statements = Vec::with_capacity(leaves.len());
        for (relative, leaf) in &leaves {
            let mut position = within.clone();
            position.extend_from_slice(relative);
            statements.push(self.record_cell_transfer(
                path,
                array,
                &cell,
                &position,
                leaf,
                (write, nba),
            )?);
        }
        Ok(Some(IrStmt::Block(statements)))
    }

    /// The record type at `endpoint`.
    fn endpoint_descriptor(&self, endpoint: &NativeEndpoint) -> Result<TypeDescriptor, String> {
        match endpoint {
            NativeEndpoint::Value { value, prefix } => {
                let layout = self.native_layout_of_value(*value)?;
                Self::descriptor_at_path(&layout.descriptor, prefix)
                    .ok_or_else(|| "native record selection has no type".to_owned())
            }
            NativeEndpoint::Module(selection) => Ok(selection.descriptor.clone()),
        }
    }

    /// Copy the columns of record `value`, the result of a call, into
    /// `target`.
    fn record_value_transfer(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        value: &RecordValue,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let targets = self.endpoint_leaves(target)?;
        let sources = record_value_leaves(value, &targets);
        self.native_leaf_transfer(path, &value.descriptor, targets, sources, nba)
    }

    /// Copy `source`, a native or module record endpoint, into the columns
    /// of record `value`.
    pub(super) fn endpoint_to_record_value(
        &mut self,
        path: &str,
        value: &RecordValue,
        source: &NativeEndpoint,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let sources = self.endpoint_leaves(source)?;
        let targets = record_value_leaves(value, &sources);
        self.native_leaf_transfer(path, &value.descriptor, targets, sources, nba)
    }

    /// Copy paired leaf lists, `sources` read whole before the first write.
    fn native_leaf_transfer(
        &mut self,
        path: &str,
        descriptor: &TypeDescriptor,
        mut targets: NativeLeafPairs,
        mut sources: NativeLeafPairs,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let columns =
            self.native_column_transfers(path, descriptor, &mut targets, &mut sources, nba)?;
        pair_leaves_by_path(&targets, &mut sources);
        if targets.len() != sources.len()
            || (targets.is_empty() && columns.is_empty())
            || targets
                .iter()
                .zip(&sources)
                .any(|((left, _), (right, _))| left != right)
        {
            return Err(format!(
                "native record transfer has incompatible leaf layouts in `{path}`"
            ));
        }
        let mut captures = Vec::with_capacity(sources.len());
        let mut writes = Vec::with_capacity(targets.len());
        for (position, ((_, target), (_, source))) in targets.iter().zip(&sources).enumerate() {
            let value = self.endpoint_leaf_read(source)?;
            let name = format!("_llg_native_copy_{}_{position}", self.native_copy_sequence);
            let captured = capture_leaf(value, name, &mut captures);
            writes.push(self.endpoint_leaf_write(path, target, captured, nba)?);
        }
        self.native_copy_sequence += 1;
        captures.extend(columns);
        captures.extend(writes);
        Ok(IrStmt::Block(captures))
    }

    /// Move one leaf inside a packed record cell of column `array`: `relative`
    /// names the cell and the leaf below the column, and `direction` holds
    /// whether the column is written and whether the write queues.
    fn record_cell_transfer(
        &mut self,
        path: &str,
        array: usize,
        cell: &RecordCell,
        relative: &[AggregatePathPart],
        leaf: &NativeEndpointLeaf,
        direction: (bool, bool),
    ) -> Result<IrStmt, String> {
        let (write, nba) = direction;
        let unsupported = || format!("native record transfer in `{path}` splits a record cell");
        let (indices, below) = relative
            .split_at_checked(cell.dimensions)
            .ok_or_else(unsupported)?;
        let indices = indices
            .iter()
            .map(|part| match part {
                AggregatePathPart::Index(index) => Ok(lhs_integer_expr(i128::from(*index))),
                AggregatePathPart::Member(_) => Err(unsupported()),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let (item, lsb) =
            Self::fixed_descriptor_path(&cell.element, below).ok_or_else(unsupported)?;
        let width = Self::fixed_descriptor_width(&item).ok_or_else(unsupported)?;
        let (left, right) = (i64::from(lsb) + i64::from(width) - 1, i64::from(lsb));
        let elem_sel = IrElemSel::Part(left, right);
        if !write {
            let value = IrExpr::new(
                IrExprKind::ArrayRead {
                    arr: array,
                    indices,
                    elem_sel,
                },
                width,
                false,
                None,
            );
            return self.endpoint_leaf_write(path, leaf, LeafValue::Packed(value), nba);
        }
        let LeafValue::Packed(value) = self.endpoint_leaf_read(leaf)? else {
            return Err(unsupported());
        };
        let lhs = self.reference_lhs(IrLhs::ArrayElem {
            arr: array,
            indices,
            elem_sel,
        })?;
        Ok(IrStmt::Assign {
            rhs: apply_lhs_assignment_context(&self.model, &lhs, value),
            lhs,
            nba,
        })
    }

    /// Take each record column out of a transfer's leaf lists, with the
    /// items it pairs with on the other side, as one whole-column copy: a
    /// native value keeps a member array as one fixed-array item.
    fn native_column_transfers(
        &mut self,
        path: &str,
        descriptor: &TypeDescriptor,
        targets: &mut NativeLeafPairs,
        sources: &mut NativeLeafPairs,
        nba: bool,
    ) -> Result<Vec<IrStmt>, String> {
        let mut statements = Vec::new();
        for write in [true, false] {
            let (columns, items) = if write {
                (&mut *targets, &mut *sources)
            } else {
                (&mut *sources, &mut *targets)
            };
            let mut position = 0;
            while position < columns.len() {
                let (member, leaf) = &columns[position];
                let Some((array, cells)) = column_leaf_array(leaf).filter(|(_, cells)| {
                    // A selection of part of a member column moves by cell.
                    member.len() >= *cells
                }) else {
                    position += 1;
                    continue;
                };
                // The cell leaves of a member column stand for the column.
                let member = member[..member.len() - cells].to_vec();
                let array = self.reference_array(array);
                let real = self.model.array(array).real;
                let selected = items
                    .iter()
                    .position(|(path, _)| path.starts_with(&member))
                    .ok_or_else(|| {
                        format!("native record transfer in `{path}` has no column source")
                    })?;
                if let Some(cell) = record_cell_of(descriptor, &member, &items[selected].0) {
                    let moved = items
                        .iter()
                        .filter(|(leaf, _)| leaf.starts_with(&member))
                        .cloned()
                        .collect::<Vec<_>>();
                    let member_len = member.len();
                    for (leaf, item) in &moved {
                        let statement = self.record_cell_transfer(
                            path,
                            array,
                            &cell,
                            &leaf[member_len..],
                            item,
                            (write, nba),
                        )?;
                        statements.push(statement);
                    }
                    columns.retain(|(path, _)| !path.starts_with(&member));
                    items.retain(|(path, _)| !path.starts_with(&member));
                    continue;
                }
                let slot = match &items[selected].1 {
                    NativeEndpointLeaf::Value(value, leaf) => {
                        Some((*value, leaf.items[..leaf.items.len() - 1].to_vec()))
                    }
                    NativeEndpointLeaf::Slot(value, leaf) => Some((*value, leaf.items.clone())),
                    _ => None,
                };
                let statement = match slot {
                    Some((value, items)) => {
                        let root = IrValueItemRoot::Value(value);
                        if write && real {
                            IrStmt::Container(Box::new(IrContainerStmt::RealColumnAssign {
                                array,
                                source: None,
                                root: Some(root),
                                items,
                                nba,
                            }))
                        } else if write {
                            IrStmt::FixedValueAssign {
                                dst: self.record_column_view(array),
                                src: Box::new(IrFixedValue::ValueItems { root, items, array }),
                                nba,
                            }
                        } else {
                            IrStmt::Container(Box::new(IrContainerStmt::FixedToValueItem {
                                array,
                                origin: 0,
                                root,
                                items,
                            }))
                        }
                    }
                    None => {
                        let other = &items[selected].1;
                        let (other, _) = column_leaf_array(other).ok_or_else(|| {
                            format!("native record transfer in `{path}` splits a column")
                        })?;
                        let other = self.reference_array(other);
                        let (dst, src) = if write {
                            (array, other)
                        } else {
                            (other, array)
                        };
                        if real {
                            IrStmt::Container(Box::new(IrContainerStmt::RealColumnAssign {
                                array: dst,
                                source: Some(src),
                                root: None,
                                items: Vec::new(),
                                nba,
                            }))
                        } else {
                            IrStmt::FixedValueAssign {
                                dst: self.record_column_view(dst),
                                src: Box::new(IrFixedValue::Array(self.record_column_view(src))),
                                nba,
                            }
                        }
                    }
                };
                statements.push(statement);
                columns.retain(|(path, _)| !path.starts_with(&member));
                items.retain(|(path, _)| !path.starts_with(&member));
            }
        }
        Ok(statements)
    }
}

/// The cells of a member column that holds a record per cell, when the leaves
/// of the other side of a transfer sit inside the records: `member` is the
/// column and `leaf` the first such leaf.
fn record_cell_of(
    descriptor: &TypeDescriptor,
    member: &[AggregatePathPart],
    leaf: &[AggregatePathPart],
) -> Option<RecordCell> {
    let at = Codegen::descriptor_at_path(descriptor, member)?;
    let TypeShape::FixedArray {
        dimensions,
        element,
    } = at.shape
    else {
        return None;
    };
    (matches!(element.shape, TypeShape::Aggregate(_)) && leaf.len() > member.len()).then(|| {
        RecordCell {
            dimensions: dimensions.len(),
            element: (*element).clone(),
        }
    })
}

/// The selection and the column of `endpoint` when it names something inside
/// one cell of a member column.
fn record_cell_selection(
    endpoint: &NativeEndpoint,
) -> Option<(&AggregateSelection, &AggregateMemberInfo)> {
    let NativeEndpoint::Module(selection) = endpoint else {
        return None;
    };
    let column = selection.storage.leaves.iter().find(|leaf| {
        leaf.array.is_some()
            && leaf.path.len() < selection.prefix.len()
            && selection.prefix.starts_with(&leaf.path)
    })?;
    Some((selection, column))
}

/// The shape of a member column holding a packed record per cell.
struct RecordCell {
    dimensions: usize,
    element: TypeDescriptor,
}

/// The item a constant `path` names inside a fixed member array that moves as
/// one container: the array has no leaf per cell, but its slot holds them.
pub(super) fn fixed_item_leaf(
    fixed: &[NativeFixedLeaf],
    path: &[AggregatePathPart],
) -> Option<NativeLeaf> {
    let leaf = fixed
        .iter()
        .find(|leaf| path.len() > leaf.path.len() && path.starts_with(&leaf.path))?;
    let (items, element) = fixed_item_at(leaf, path)?;
    Some(NativeLeaf {
        path: path.to_vec(),
        items,
        ty: leaf_ty(element).ok()?,
    })
}

/// The item path and type of what a constant `path`, below `leaf`'s own,
/// names inside fixed member array `leaf`.
fn fixed_item_at<'a>(
    leaf: &'a NativeFixedLeaf,
    path: &[AggregatePathPart],
) -> Option<(Vec<u32>, &'a IrContainerElement)> {
    let mut items = leaf.items.clone();
    let mut rest = path.get(leaf.path.len()..)?;
    let subscript = |rest: &mut &[AggregatePathPart], dimensions: &[(i32, i32)]| {
        let (indices, tail) = rest.split_at_checked(dimensions.len())?;
        let indices = indices
            .iter()
            .map(|part| match part {
                AggregatePathPart::Index(index) => Some(*index),
                AggregatePathPart::Member(_) => None,
            })
            .collect::<Option<Vec<_>>>()?;
        *rest = tail;
        member_select::constant_position(&indices, dimensions)
    };
    items.push(subscript(&mut rest, &leaf.dimensions)?);
    let mut element = &leaf.element;
    loop {
        match (element, rest.first()) {
            (_, None) => return Some((items, element)),
            (
                IrContainerElement::Aggregate { members, .. },
                Some(AggregatePathPart::Member(name)),
            ) => {
                let position = members.iter().position(|member| member.name == *name)?;
                items.push(u32::try_from(position).ok()?);
                element = &members[position].element;
                rest = &rest[1..];
            }
            (
                IrContainerElement::FixedArray {
                    dimensions,
                    element: inner,
                },
                Some(_),
            ) => {
                items.push(subscript(&mut rest, dimensions)?);
                element = inner;
            }
            _ => return None,
        }
    }
}

/// One leaf per scalar item of `element` at `items`, named below `path`, and
/// one per array nested there when `nested` takes them.
fn fixed_item_leaves(
    path: Vec<AggregatePathPart>,
    items: Vec<u32>,
    element: &IrContainerElement,
    leaves: &mut Vec<NativeLeaf>,
    mut nested: Option<&mut Vec<NativeContainerLeaf>>,
) -> Result<(), String> {
    match element {
        IrContainerElement::Aggregate { members, .. } => {
            for (position, member) in members.iter().enumerate() {
                let mut member_path = path.clone();
                member_path.push(AggregatePathPart::Member(member.name.clone()));
                let mut member_items = items.clone();
                member_items
                    .push(u32::try_from(position).map_err(|_| "native record is too wide")?);
                fixed_item_leaves(
                    member_path,
                    member_items,
                    &member.element,
                    leaves,
                    nested.as_deref_mut(),
                )?;
            }
            Ok(())
        }
        IrContainerElement::FixedArray {
            dimensions,
            element,
        } => {
            for (position, coordinates) in
                port_array_index_vectors(dimensions).into_iter().enumerate()
            {
                let mut cell_path = path.clone();
                cell_path.extend(coordinates.into_iter().map(AggregatePathPart::Index));
                let mut cell_items = items.clone();
                cell_items.push(u32::try_from(position).map_err(|_| "native record is too wide")?);
                fixed_item_leaves(
                    cell_path,
                    cell_items,
                    element,
                    leaves,
                    nested.as_deref_mut(),
                )?;
            }
            Ok(())
        }
        IrContainerElement::Container { element: item, .. } => {
            let (Some(nested), Some(kind)) = (nested, element.nested_kind()) else {
                return Err(CONTAINER_LEAF_UNSUPPORTED.to_owned());
            };
            nested.push(NativeContainerLeaf {
                path,
                items,
                element: item.as_ref().clone(),
                kind,
            });
            Ok(())
        }
        leaf => {
            leaves.push(NativeLeaf {
                path,
                items,
                ty: leaf_ty(leaf)?,
            });
            Ok(())
        }
    }
}

/// The scalar items of a fixed member array, named from the record root.
pub(super) fn fixed_leaf_items(leaf: &NativeFixedLeaf) -> Result<Vec<NativeLeaf>, String> {
    let mut leaves = Vec::new();
    fixed_item_leaves(
        leaf.path.clone(),
        leaf.items.clone(),
        &IrContainerElement::FixedArray {
            dimensions: leaf.dimensions.clone(),
            element: Box::new(leaf.element.clone()),
        },
        &mut leaves,
        None,
    )?;
    Ok(leaves)
}

impl Codegen<'_> {
    /// Capture one source expression as a typed leaf value.
    fn native_leaf_source(
        &mut self,
        path: &str,
        ty: IrClassFieldType,
        node: NodeId,
    ) -> Result<LeafValue, String> {
        Ok(match ty {
            IrClassFieldType::String => LeafValue::String(self.lower_string(path, node)?),
            IrClassFieldType::Chandle => LeafValue::Chandle(self.lower_chandle(path, node)?),
            // The leaf write applies the assignment conversion.
            IrClassFieldType::Real { .. } | IrClassFieldType::Packed { .. } => {
                let value = self.lower_expr(path, node)?;
                if value.is_real() {
                    LeafValue::Real(value)
                } else {
                    LeafValue::Packed(value)
                }
            }
        })
    }

    /// Assign a pattern to a native value: every leaf value is evaluated and
    /// captured before the first write.
    fn native_pattern_into(
        &mut self,
        path: &str,
        value: usize,
        prefix: &[AggregatePathPart],
        descriptor: &TypeDescriptor,
        rhs: NodeId,
    ) -> Result<Option<IrStmt>, String> {
        let pattern = self.unwrap_assignment_pattern_cast(rhs);
        if self.assignment_pattern_operands(path, pattern)?.is_none() {
            return Ok(None);
        }
        let mut values = Vec::new();
        let layout = self.native_layout_of_value(value)?;
        let stops = layout
            .containers
            .iter()
            .map(|leaf| leaf.path.clone())
            .chain(layout.fixed.iter().map(|leaf| leaf.path.clone()))
            .collect();
        let fixed = layout.fixed.clone();
        self.pattern_stops = stops;
        let flattened =
            self.aggregate_descriptor_pattern_values(path, rhs, descriptor, prefix, &mut values);
        self.pattern_stops.clear();
        flattened?;
        let leaves = self.native_layout_of_value(value)?.leaves.clone();
        // Container members are written in place, after every scalar source
        // is captured; a pattern must not read another container member it
        // also writes (SV 10.9 reads every source before writing).
        let written: Vec<usize> = values
            .iter()
            .filter_map(|(member_path, _)| self.native_companion(value, member_path))
            .collect();
        let mut captures = Vec::new();
        let mut writes = Vec::new();
        for (position, (member_path, node)) in values.into_iter().enumerate() {
            if let Some(container) = self.native_companion(value, &member_path) {
                if let Some(source) = self.container_of(node) {
                    if source.ir != container && written.contains(&source.ir) {
                        return Err(format!(
                            "assignment pattern in `{path}` reads container member storage it also writes"
                        ));
                    }
                }
                writes.push(self.lower_container_into(path, node, container, node)?);
                continue;
            }
            if let Some(slot) = fixed.iter().find(|leaf| leaf.path == member_path) {
                let temporary = self.fixed_leaf_temporary(slot);
                writes.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                    temporary,
                ))));
                writes.push(self.lower_container_into(path, node, temporary, node)?);
                writes.push(IrStmt::Container(Box::new(
                    IrContainerStmt::ContainerToValueItem {
                        container: temporary,
                        root: IrValueItemRoot::Value(value),
                        items: slot.items.clone(),
                    },
                )));
                continue;
            }
            let leaf = leaves
                .iter()
                .find(|leaf| leaf.path == member_path)
                .cloned()
                .or_else(|| fixed_item_leaf(&fixed, &member_path));
            let Some(leaf) = leaf else {
                // A whole nested record or subarray value.
                let (source, _) = self.native_endpoint(node)?.ok_or_else(|| {
                    format!(
                        "native record pattern member `{}` in `{path}` has no record value",
                        aggregate_path_suffix(&member_path)
                    )
                })?;
                let target = NativeEndpoint::Value {
                    value,
                    prefix: member_path,
                };
                writes.push(self.native_transfer(path, &target, &source, false)?);
                continue;
            };
            let source = self.native_leaf_source(path, leaf.ty, node)?;
            let name = format!(
                "_llg_native_pattern_{}_{position}",
                self.native_copy_sequence
            );
            let captured = match source {
                LeafValue::Container(_) | LeafValue::Slot(..) | LeafValue::Nested(..) => {
                    return Err(CONTAINER_LEAF_UNSUPPORTED.to_owned())
                }
                LeafValue::String(source) => {
                    captures.push(IrStmt::DeclString {
                        name: name.clone(),
                        init: Some(source),
                    });
                    LeafValue::String(IrStringExpr::LocalRead(name))
                }
                LeafValue::Chandle(source) => {
                    captures.push(IrStmt::Object(Box::new(IrObjectStmt::ChandleDeclareLocal(
                        name.clone(),
                        Some(source),
                    ))));
                    LeafValue::Chandle(IrChandleExpr::LocalRead(name))
                }
                LeafValue::Packed(source) | LeafValue::Real(source) => {
                    let (width, signed) = (source.width, source.signed);
                    captures.push(IrStmt::DeclLocal {
                        name: name.clone(),
                        width,
                        signed,
                        two_state: false,
                        init: Some(Box::new(source)),
                    });
                    let read = IrExpr::new(IrExprKind::LocalRead(name), width, signed, None);
                    if width == 0 {
                        LeafValue::Real(read)
                    } else {
                        LeafValue::Packed(read)
                    }
                }
            };
            writes.push(self.endpoint_leaf_write(
                path,
                &NativeEndpointLeaf::Value(value, leaf.clone()),
                captured,
                false,
            )?);
        }
        self.native_copy_sequence += 1;
        captures.extend(writes);
        Ok(Some(IrStmt::Block(captures)))
    }

    /// The native-result function a (possibly cast) call node invokes.
    fn native_result_callee(&self, rhs: NodeId) -> Result<Option<NativeResultCallee>, String> {
        let call = self.p30_unwrap_cast(rhs);
        let (name, callee) = match self.kind(call) {
            NodeKind::FuncCall { name, callee, .. } | NodeKind::MethodCall { name, callee, .. } => {
                (name.clone(), *callee)
            }
            _ => return Ok(None),
        };
        let function = match self.kind(call) {
            NodeKind::FuncCall { .. } => {
                self.resolve_callee_env(self.inst, &name, false, callee)?.0
            }
            _ => match callee {
                Some(function) => function,
                None => return Ok(None),
            },
        };
        Ok(self
            .native_return(function)
            .then_some((call, name, callee, function)))
    }

    /// A lexical temporary that statements fill with the record value of
    /// `node` when it is not record storage: a native-result call, a
    /// conditional or a container element; `None` for other operands.
    pub(in super::super) fn native_value_of(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<(usize, Vec<IrStmt>)>, String> {
        let temporary = match self.native_result_callee(node)? {
            Some((_, _, _, function)) => self.native_temporary(function)?,
            None => match self.native_temporary(node) {
                Ok(temporary) => temporary,
                Err(_) => return Ok(None),
            },
        };
        let descriptor = self.native_layout_of_value(temporary)?.descriptor.clone();
        let target = NativeEndpoint::Value {
            value: temporary,
            prefix: Vec::new(),
        };
        let fill = self.native_assign_into(path, &target, &descriptor, node, false)?;
        Ok(Some((
            temporary,
            vec![IrStmt::NativeValueDeclare(temporary), fill],
        )))
    }

    /// A member of a call returning a native record (`f(x).m`, `f(x).s.m`):
    /// the statements that run the call once into a lexical temporary, and
    /// the selected scalar leaf read from it; `None` for other operands.
    fn native_call_select(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<(Vec<IrStmt>, LeafValue)>, String> {
        let mut members = Vec::new();
        let mut current = node;
        while let NodeKind::Expr(ExprKind::MemberSelect { base, member }) = self.kind(current) {
            members.push(AggregatePathPart::Member(member.clone()));
            current = *base;
        }
        members.reverse();
        if !members.is_empty() {
            if let Some(selected) = self.column_call_select(path, current, &members)? {
                return Ok(Some(selected));
            }
        }
        // A record popped from a queue (`q.pop_front().m`) is removed once
        // into the temporary, like a call result (SIM-019).
        if members.is_empty()
            || !(self.native_call_node(current) || self.is_container_record(current))
        {
            return Ok(None);
        }
        let Some((temporary, statements)) = self.native_value_of(path, current)? else {
            return Ok(None);
        };
        let leaf = self
            .native_layout_of_value(temporary)?
            .leaves
            .iter()
            .find(|leaf| leaf.path == members)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "selection `{}` of a native record call result in `{path}` must name a scalar member",
                    aggregate_path_suffix(&members)
                )
            })?;
        let value = self.endpoint_leaf_read(&NativeEndpointLeaf::Value(temporary, leaf))?;
        Ok(Some((statements, value)))
    }

    /// A scalar member of a call returning a column-layout record: the call
    /// runs once into a lexical temporary whose column holds the member.
    fn column_call_select(
        &mut self,
        path: &str,
        call: NodeId,
        members: &[AggregatePathPart],
    ) -> Result<Option<(Vec<IrStmt>, LeafValue)>, String> {
        let Some(function) = self.record_call_function(call)? else {
            return Ok(None);
        };
        let mut statements = Vec::new();
        let temporary = self.record_call_result_value(path, function, call, &mut statements)?;
        let column = temporary
            .columns
            .iter()
            .find(|(column, _)| column == members)
            .map(|(_, column)| column.clone());
        let value = match column {
            Some(RecordColumn::Native(value, leaf)) => {
                self.endpoint_leaf_read(&NativeEndpointLeaf::Value(value, *leaf))?
            }
            Some(RecordColumn::Cell(array)) => {
                let array = self.reference_array(array);
                let info = &self.model.arrays[array];
                let (width, signed) = (info.elem_width, info.signed);
                LeafValue::Packed(IrExpr::new(
                    IrExprKind::ArrayRead {
                        arr: array,
                        indices: vec![lhs_integer_expr(0)],
                        elem_sel: IrElemSel::Whole,
                    },
                    width,
                    signed,
                    None,
                ))
            }
            _ => {
                return Err(format!(
                    "selection `{}` of a record call result in `{path}` must name a scalar member",
                    aggregate_path_suffix(members)
                ))
            }
        };
        Ok(Some((statements, value)))
    }

    /// A packed or real member of a native-record call result (`f(x).n`):
    /// the call runs once into a temporary owned by the expression's value
    /// scope.
    pub(in super::super) fn lower_native_call_select(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        let Some((statements, value)) = self.native_call_select(path, node)? else {
            return Ok(None);
        };
        let value = match value {
            LeafValue::Packed(value) | LeafValue::Real(value) => value,
            _ => {
                return Err(format!(
                    "string or handle member of a native record call result in `{path}` is not a packed or real value"
                ))
            }
        };
        let (width, signed) = (value.width, value.signed);
        Ok(Some(IrExpr::new(
            IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
                statements,
                value,
            })),
            width,
            signed,
            None,
        )))
    }

    /// A string member of a native-record call result (`f(x).s`): a known
    /// predicate whose setup runs the call selects the member read.
    pub(in super::super) fn lower_native_call_string_select(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrStringExpr>, String> {
        let Some((statements, value)) = self.native_call_select(path, node)? else {
            return Ok(None);
        };
        let LeafValue::String(value) = value else {
            return Err(format!(
                "member of a native record call result in `{path}` is not a string"
            ));
        };
        Ok(Some(IrStringExpr::Conditional {
            predicate: Box::new(IrExpr::new(
                IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
                    statements,
                    value: const_bits_expr(1, true),
                })),
                1,
                false,
                None,
            )),
            then: Box::new(value),
            otherwise: Box::new(IrStringExpr::Literal(Vec::new())),
        }))
    }

    /// The typed statement call of a native-result function writing its
    /// result into `result` through the trailing output operand.
    fn native_result_call(
        &mut self,
        path: &str,
        call: NodeId,
        name: &str,
        callee: Option<NodeId>,
        result: usize,
    ) -> Result<IrCall, String> {
        let expression = self.lower_func_call_expr(path, call, name, callee)?;
        let IrExprKind::CallFn(expression) = expression.kind else {
            return Err("native result call did not lower to a typed call".into());
        };
        let mut args = expression.args;
        let outputs = self.model.funcs[expression.f]
            .formals
            .iter()
            .filter(|formal| formal.is_address())
            .count();
        args.insert(outputs - 1, IrCallArg::NativeValue(result));
        let mut lowered = IrCall::new(expression.f, args, expression.depth, Vec::new(), Vec::new());
        lowered.vpi_call = expression.vpi_call;
        lowered.receiver = expression.receiver;
        lowered.virtual_dispatch = expression.virtual_dispatch;
        lowered.virtual_call = expression.virtual_call;
        // `h.get()`: the handle is the receiver; a call in a method has it.
        if matches!(self.kind(call), NodeKind::MethodCall { .. }) && self.is_class_method_call(call)
        {
            lowered.receiver = self.class_method_receiver(path, call)?;
            lowered.virtual_dispatch = self.class_method_virtual_dispatch(call);
        }
        Ok(lowered)
    }

    /// Store a call to a native-result function into `target`. A whole
    /// native value of the result type receives the result directly.
    fn native_call_into(
        &mut self,
        path: &str,
        rhs: NodeId,
        target: &NativeEndpoint,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        let Some((call, name, callee, function)) = self.native_result_callee(rhs)? else {
            return Ok(None);
        };
        let mut statements = Vec::new();
        let result_type = self
            .native_layout(function)?
            .ok_or("native result has no layout")?
            .ty;
        let direct = match target {
            NativeEndpoint::Value { value, prefix }
                if !nba
                    && prefix.is_empty()
                    && self.model.native_values[*value].ty == result_type =>
            {
                Some(*value)
            }
            _ => None,
        };
        let result = match direct {
            Some(value) => value,
            None => {
                let temporary = self.native_temporary(function)?;
                statements.push(IrStmt::NativeValueDeclare(temporary));
                temporary
            }
        };
        let saved = self.native_call_prelude.replace((Vec::new(), Vec::new()));
        let lowered = self.native_result_call(path, call, &name, callee, result);
        let (prelude, epilogue) =
            std::mem::replace(&mut self.native_call_prelude, saved).unwrap_or_default();
        let lowered = lowered?;
        statements.extend(prelude);
        statements.push(IrStmt::Call(Box::new(lowered)));
        statements.extend(epilogue);
        if direct.is_none() {
            statements.push(self.native_transfer(
                path,
                target,
                &NativeEndpoint::Value {
                    value: result,
                    prefix: Vec::new(),
                },
                nba,
            )?);
        }
        Ok(Some(IrStmt::Block(statements)))
    }

    /// An input operand evaluated by a native-result call at the operand
    /// itself, valid in any expression context.
    fn native_call_operand(
        &mut self,
        path: &str,
        layout: &NativeLayout,
        actual: NodeId,
    ) -> Result<Option<IrCallArg>, String> {
        let Some((call, name, callee, function)) = self.native_result_callee(actual)? else {
            return Ok(None);
        };
        let result = self.native_temporary(function)?;
        if self.model.native_values[result].ty != layout.ty {
            return Err(format!(
                "native record argument in `{path}` has a different record type"
            ));
        }
        let saved = self.native_call_prelude.take();
        let lowered = self.native_result_call(path, call, &name, callee, result);
        self.native_call_prelude = saved;
        Ok(Some(IrCallArg::NativeCall {
            value: result,
            call: Box::new(lowered?),
        }))
    }

    /// Assign any legal source to a native or module record endpoint.
    pub(in super::super) fn native_assign_into(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        descriptor: &TypeDescriptor,
        rhs: NodeId,
        nba: bool,
    ) -> Result<IrStmt, String> {
        if let Some(statement) = self.native_call_into(path, rhs, target, nba)? {
            return Ok(statement);
        }
        // `tagged m value` into a whole tagged union value (SIM-007).
        let root = match target {
            NativeEndpoint::Value { value, prefix } if prefix.is_empty() => {
                Some(NativeTaggedRoot::Value(*value))
            }
            NativeEndpoint::Module(selection) if selection.prefix.is_empty() => {
                Some(NativeTaggedRoot::Module(selection.root))
            }
            _ => None,
        };
        if let Some(root) = root {
            if let Some(statement) = self.lower_native_tagged_construct(path, root, rhs, nba)? {
                return Ok(statement);
            }
        }
        if let (false, NativeEndpoint::Value { value, prefix }) = (nba, target) {
            if let Some(statement) =
                self.native_pattern_into(path, *value, prefix, descriptor, rhs)?
            {
                return Ok(statement);
            }
        }
        // A queued pattern is built at issue in a temporary of the target's
        // type, whose leaves then queue one by one.
        if let (true, NativeEndpoint::Value { value, prefix }) = (nba, target) {
            let pattern = self.unwrap_assignment_pattern_cast(rhs);
            if self.assignment_pattern_operands(path, pattern)?.is_some() {
                let temporary = self.native_temporary_like(*value)?;
                let Some(fill) =
                    self.native_pattern_into(path, temporary, prefix, descriptor, rhs)?
                else {
                    return Err(format!(
                        "native record assignment in `{path}` has no record source"
                    ));
                };
                let source = NativeEndpoint::Value {
                    value: temporary,
                    prefix: prefix.clone(),
                };
                return Ok(IrStmt::Block(vec![
                    IrStmt::NativeValueDeclare(temporary),
                    fill,
                    self.native_transfer(path, target, &source, true)?,
                ]));
            }
        }
        let source = self.p30_unwrap_cast(rhs);
        if self.native_record_conditional(source) {
            return self.native_conditional_into(path, target, descriptor, source, nba);
        }
        // An element source is copied at issue; a nonblocking target then
        // queues every leaf (SV 10.4.2).
        if let Some(statement) = self.container_record_into(path, target, source, nba)? {
            return Ok(statement);
        }
        if let Some(select) = self.native_record_select(path, source)? {
            return self.native_record_select_into(path, &select, target, source, nba);
        }
        if let Some((source, _)) = self.native_endpoint(source)? {
            return self.native_transfer(path, target, &source, nba);
        }
        // An automatic record of the column form has no endpoint of its own.
        if let Some(value) = self.column_record_storage(source) {
            return self.record_value_transfer(path, target, &value, nba);
        }
        // A column-layout result arrives in columns, whatever its width.
        if let Some(function) = self.record_call_function(source)? {
            let mut statements = Vec::new();
            let value = self.record_call_result_value(path, function, source, &mut statements)?;
            statements.push(self.record_value_transfer(path, target, &value, nba)?);
            return Ok(IrStmt::Block(statements));
        }
        // A fixed record is one packed value where it is not leaf storage
        // (a procedural-block local, a packed function result); each leaf
        // takes its bits of that value.
        if let Some(statement) =
            self.native_fixed_source_into(path, target, descriptor, source, nba)?
        {
            return Ok(statement);
        }
        // A whole unpacked-array value of integral or real cells from a
        // fixed-array variable (`q.push_back(row)`).
        if let (false, NativeEndpoint::Value { value, prefix }) = (nba, target) {
            if prefix.is_empty() {
                if let Some(statement) = self.native_row_from_array(path, *value, source)? {
                    return Ok(statement);
                }
            }
        }
        if let Some(reads) = self.parameter_record_reads(source)? {
            return self.leaf_reads_into(path, target, reads, nba);
        }
        // A fixed-array row from an unpacked array concatenation, a queue or
        // a dynamic array, through a lexical array.
        if let (false, NativeEndpoint::Value { value, prefix }) = (nba, target) {
            if prefix.is_empty() {
                if let Some(statement) = self.native_row_from_value(path, *value, source)? {
                    return Ok(statement);
                }
            }
        }
        // A record member of a record call result (`f().r`) comes from the
        // temporary that holds the result.
        if let Some((call, members)) = self.native_call_member(source) {
            if let Some((temporary, mut statements)) = self.native_value_of(path, call)? {
                let from = NativeEndpoint::Value {
                    value: temporary,
                    prefix: members,
                };
                statements.push(self.native_transfer(path, target, &from, nba)?);
                return Ok(IrStmt::Block(statements));
            }
        }
        Err(format!(
            "native record assignment in `{path}` has no record source"
        ))
    }

    /// The call under a member selection of its record result, and the
    /// selected path.
    fn native_call_member(&self, node: NodeId) -> Option<(NodeId, Vec<AggregatePathPart>)> {
        let mut members = Vec::new();
        let mut current = node;
        while let NodeKind::Expr(ExprKind::MemberSelect { base, member }) = self.kind(current) {
            members.push(AggregatePathPart::Member(member.clone()));
            current = *base;
        }
        members.reverse();
        (!members.is_empty() && self.native_call_node(current)).then_some((current, members))
    }

    /// Write native value `value` to `destination`, a fixed record held as
    /// one packed value (a procedural-block local): its leaves are
    /// concatenated in the record's packed layout (the first member most
    /// significant, SV 7.2). `None` when `destination` is not such a value or
    /// a leaf is not integral.
    pub(in super::super) fn native_fixed_destination(
        &mut self,
        path: &str,
        destination: NodeId,
        descriptor: &TypeDescriptor,
        value: usize,
    ) -> Result<Option<IrStmt>, String> {
        // Records only: a whole unpacked-array message stays an explicit
        // rejection (SIM-017).
        if !matches!(descriptor.shape, TypeShape::Aggregate(_)) {
            return Ok(None);
        }
        let Some(width) = Self::fixed_descriptor_width(descriptor) else {
            return Ok(None);
        };
        // A whole variable: a selector would be evaluated after the
        // operation instead of being frozen before it.
        if !matches!(
            self.kind(destination),
            NodeKind::Expr(ExprKind::Ref { .. }) | NodeKind::Var { .. }
        ) || self.fixed_value_width(destination) != Some(width)
        {
            return Ok(None);
        }
        let layout = self.native_layout_of_value(value)?.clone();
        if !layout.containers.is_empty()
            || (layout.leaves.is_empty() && layout.fixed.is_empty())
            || layout
                .fixed
                .iter()
                .any(|leaf| leaf.element.packed().is_none())
        {
            return Ok(None);
        }
        let mut setup = Vec::new();
        let mut pieces = Vec::with_capacity(layout.leaves.len() + layout.fixed.len());
        for leaf in &layout.fixed {
            let Some((member, lsb)) = Self::fixed_descriptor_path(descriptor, &leaf.path) else {
                return Ok(None);
            };
            let Some(member_width) = Self::fixed_descriptor_width(&member) else {
                return Ok(None);
            };
            pieces.push((
                lsb,
                self.fixed_leaf_image(value, leaf, member_width, &mut setup),
            ));
        }
        for leaf in &layout.leaves {
            let Some((member, lsb)) = Self::fixed_descriptor_path(descriptor, &leaf.path) else {
                return Ok(None);
            };
            let Some(member_width) = Self::fixed_descriptor_width(&member) else {
                return Ok(None);
            };
            let LeafValue::Packed(read) = self.native_leaf_read(value, leaf) else {
                return Ok(None);
            };
            pieces.push((lsb, IrExpr::convert_to(read, member_width, false)));
        }
        // The leaves tile the packed value exactly once (no union overlay).
        pieces.sort_by_key(|piece| std::cmp::Reverse(piece.0));
        let mut top = width;
        for (lsb, piece) in &pieces {
            if lsb.checked_add(piece.width) != Some(top) {
                return Ok(None);
            }
            top = *lsb;
        }
        if top != 0 {
            return Ok(None);
        }
        let packed = IrExpr::new(
            IrExprKind::Concat {
                parts: pieces.into_iter().map(|(_, piece)| piece).collect(),
            },
            width,
            false,
            None,
        );
        let analyzed = self.analyze_lhs(path, destination)?;
        let lhs = self.lhs_to_ir(analyzed)?;
        let rhs = apply_lhs_assignment_context(&self.model, &lhs, packed);
        let write = IrStmt::Assign {
            lhs,
            rhs,
            nba: false,
        };
        if setup.is_empty() {
            return Ok(Some(write));
        }
        setup.push(write);
        Ok(Some(IrStmt::Block(setup)))
    }

    /// The packed image of fixed member array `leaf` of native value
    /// `value`, `width` bits with the leftmost cell most significant (SV
    /// 7.2): the item is copied into a lexical array in `setup` and
    /// streamed from it, in one runtime copy whatever its extent.
    fn fixed_leaf_image(
        &mut self,
        value: usize,
        leaf: &NativeFixedLeaf,
        width: u32,
        setup: &mut Vec<IrStmt>,
    ) -> IrExpr {
        let temporary = self.fixed_leaf_temporary(leaf);
        setup.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
            temporary,
        ))));
        setup.push(IrStmt::Container(Box::new(
            IrContainerStmt::ValueItemToContainer {
                root: IrValueItemRoot::Value(value),
                items: leaf.items.clone(),
                container: temporary,
            },
        )));
        let stream = IrExpr::new(
            IrExprKind::Container(Box::new(IrContainerExpr::Stream {
                container: temporary,
                slice: 1,
                direction: IrStreamDirection::LeftToRight,
                selector: None,
            })),
            LLG_MAX_WIDTH,
            false,
            None,
        );
        IrExpr::new(
            IrExprKind::StreamToFixed {
                a: Box::new(stream),
                exact: true,
            },
            width,
            false,
            None,
        )
    }

    /// Assign a fixed record source held as one packed value to the leaves
    /// of `target`, whose type `descriptor` gives the bits of each leaf in
    /// that value (the first member most significant, SV 7.2). `None` when
    /// the source is not such a value or a leaf is not integral.
    fn native_fixed_source_into(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        descriptor: &TypeDescriptor,
        source: NodeId,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        // Records only: a whole unpacked-array message stays an explicit
        // rejection (SIM-017).
        if !matches!(descriptor.shape, TypeShape::Aggregate(_)) {
            return Ok(None);
        }
        let Some(width) = Self::fixed_descriptor_width(descriptor) else {
            return Ok(None);
        };
        let leaves = self.endpoint_leaves(target)?;
        let mut slices = Vec::with_capacity(leaves.len());
        for (relative, leaf) in &leaves {
            let packed = match leaf {
                NativeEndpointLeaf::Slot(_, slot) => slot.element.packed().is_some(),
                leaf => matches!(
                    self.endpoint_leaf_type(leaf),
                    Ok(IrClassFieldType::Packed { .. })
                ),
            };
            if !packed {
                return Ok(None);
            }
            let Some((member, lsb)) = Self::fixed_descriptor_path(descriptor, relative) else {
                return Ok(None);
            };
            let Some(member_width) = Self::fixed_descriptor_width(&member) else {
                return Ok(None);
            };
            slices.push((lsb, member_width));
        }
        if leaves.is_empty() || self.fixed_value_width(source) != Some(width) {
            return Ok(None);
        }
        let value = self.lower_expr(path, source)?;
        if value.is_real() || value.width != width {
            return Ok(None);
        }
        // One capture, so the source is evaluated once before any leaf is
        // written.
        let name = format!("_llg_native_fixed_{}", self.native_copy_sequence);
        self.native_copy_sequence += 1;
        let captured = IrExpr::new(
            IrExprKind::LocalRead(name.clone()),
            value.width,
            value.signed,
            None,
        );
        let mut statements = vec![IrStmt::DeclLocal {
            name,
            width: value.width,
            signed: value.signed,
            init: Some(Box::new(value)),
            two_state: false,
        }];
        for ((_, leaf), (lsb, member_width)) in leaves.iter().zip(slices) {
            let bits = IrExpr::new(
                IrExprKind::PartSel {
                    base: Box::new(captured.clone()),
                    left: i64::from(lsb) + i64::from(member_width) - 1,
                    right: i64::from(lsb),
                },
                member_width,
                false,
                None,
            );
            let value = match leaf {
                // A member array moves as one: its bits fill a lexical array
                // of its shape, leftmost cell first.
                NativeEndpointLeaf::Slot(_, slot) => {
                    let temporary = self.fixed_leaf_temporary(slot);
                    statements.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                        temporary,
                    ))));
                    statements.push(IrStmt::Container(Box::new(IrContainerStmt::StreamAssign {
                        container: temporary,
                        source: bits,
                        slice: 1,
                        direction: IrStreamDirection::LeftToRight,
                        selector: None,
                    })));
                    LeafValue::Container(temporary)
                }
                _ => LeafValue::Packed(bits),
            };
            statements.push(self.endpoint_leaf_write(path, leaf, value, nba)?);
        }
        Ok(Some(IrStmt::Block(statements)))
    }

    /// Whether `node` is a call whose result is a native record.
    pub(in super::super) fn native_call_node(&self, node: NodeId) -> bool {
        let call = self.p30_unwrap_cast(node);
        match self.kind(call) {
            NodeKind::FuncCall { name, callee, .. } => self
                .resolve_callee_env(self.inst, name, false, *callee)
                .is_ok_and(|(function, _)| self.native_return(function)),
            NodeKind::MethodCall { callee, .. } => {
                callee.is_some_and(|function| self.native_return(function))
            }
            _ => false,
        }
    }

    /// Lower a record assignment that reads or writes native subroutine
    /// storage or a native-result call; other record assignments keep their
    /// leaf lowering.
    pub(in super::super) fn lower_native_value_assignment(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
        op: Operation,
    ) -> Result<Option<IrStmt>, String> {
        self.lower_native_value_assignment_unlocated(path, lhs, rhs, nba, op)
            .map_err(|error| self.locate_error(lhs, error))
    }

    /// [`Self::lower_native_value_assignment`] before its failure is located.
    fn lower_native_value_assignment_unlocated(
        &mut self,
        path: &str,
        lhs: NodeId,
        rhs: NodeId,
        nba: bool,
        op: Operation,
    ) -> Result<Option<IrStmt>, String> {
        if op == Operation::Assignment {
            if let Some(statement) = self.element_subrecord_assignment(path, lhs, rhs, nba)? {
                return Ok(Some(statement));
            }
            if let Some(select) = self.native_record_select(path, lhs)? {
                return self
                    .native_record_select_write(path, &select, lhs, rhs, nba)
                    .map(Some);
            }
            let source = self.p30_unwrap_cast(rhs);
            if let Some(select) = self.native_record_select(path, source)? {
                let Some((target, _)) = self.native_endpoint(lhs)? else {
                    // A record of integral members held as one packed value
                    // takes the selected element's leaves.
                    let mut statements = Vec::new();
                    let value =
                        self.native_record_select_value(path, &select, source, &mut statements)?;
                    if let Some(write) = self.native_into_fixed(path, lhs, &value, nba)? {
                        statements.push(write);
                        return Ok(Some(IrStmt::Block(statements)));
                    }
                    return Err(format!(
                        "a run-time selected record in `{path}` needs a native record target"
                    ));
                };
                return self
                    .native_record_select_into(path, &select, &target, source, nba)
                    .map(Some);
            }
        }
        if let Some(statement) = self.lower_native_slot_assignment(path, lhs, rhs, nba, op)? {
            return Ok(Some(statement));
        }
        let lhs_native = self.native_path_of(lhs)?.is_some();
        let rhs_native = self
            .native_path_of(self.p30_unwrap_cast(rhs))
            .ok()
            .flatten()
            .is_some()
            || self.native_call_node(rhs)
            || self.native_record_conditional(self.p30_unwrap_cast(rhs))
            || self.is_container_record(rhs)
            || self
                .parameter_record_reads(self.p30_unwrap_cast(rhs))?
                .is_some();
        if !lhs_native && !rhs_native {
            return Ok(None);
        }
        let Some((target, descriptor)) = self.native_endpoint(lhs)? else {
            // A record element or pop into a fixed record held as one packed
            // value (a procedural-block local).
            if op == Operation::Assignment {
                if let Some((source, _)) = self.native_endpoint(self.p30_unwrap_cast(rhs))? {
                    if let Some(write) = self.native_into_fixed(path, lhs, &source, nba)? {
                        return Ok(Some(write));
                    }
                }
                return self.container_record_to_fixed(path, lhs, rhs, nba);
            }
            return Ok(None);
        };
        // Static roots queue located writes; automatic roots are illegal.
        if nba
            && lhs_native
            && (self.subroutine_auto_target(lhs) || !self.persistent_native_target(lhs))
        {
            return Err(format!(
                "nonblocking assignment to an automatic native record in `{path}` is illegal (SV 6.21, 10.4.2)"
            ));
        }
        if op != Operation::Assignment {
            return Err(format!(
                "compound assignment of a native record value in `{path}` is not supported"
            ));
        }
        self.native_assign_into(path, &target, &descriptor, rhs, nba)
            .map(Some)
    }

    /// Store record `source` of native storage into `destination`, a whole
    /// record variable of integral members held as one packed value; `None`
    /// for other destinations. A selection below a native value is copied
    /// into a temporary of its type first.
    fn native_into_fixed(
        &mut self,
        path: &str,
        destination: NodeId,
        source: &NativeEndpoint,
        nba: bool,
    ) -> Result<Option<IrStmt>, String> {
        let Some(descriptor) = self.query_descriptor(destination).cloned() else {
            return Ok(None);
        };
        if Self::fixed_descriptor_width(&descriptor).is_none()
            || self.fixed_value_width(destination) != Self::fixed_descriptor_width(&descriptor)
        {
            return Ok(None);
        }
        let mut statements = Vec::new();
        let value = match source {
            NativeEndpoint::Value { value, prefix } if prefix.is_empty() => *value,
            _ => {
                let Some(value) = self.integral_record_temporary(destination)? else {
                    return Ok(None);
                };
                let target = NativeEndpoint::Value {
                    value,
                    prefix: Vec::new(),
                };
                statements.push(IrStmt::NativeValueDeclare(value));
                statements.push(self.native_transfer(path, &target, source, false)?);
                value
            }
        };
        let Some(mut write) =
            self.native_fixed_destination(path, destination, &descriptor, value)?
        else {
            return Ok(None);
        };
        if let IrStmt::Assign { nba: write_nba, .. } = &mut write {
            *write_nba = nba;
        }
        statements.push(write);
        Ok(Some(IrStmt::Block(statements)))
    }

    /// A native `ref` formal aliases a whole subroutine record, or binds a
    /// module, static or process-block record or a constant selection of one
    /// (`record_refs`); other actuals have no storage it can name.
    fn native_ref_actual_error(&self, path: &str, formal: NodeId) -> String {
        format!(
            "ref actual of native record formal `{}` in `{path}` must be a whole subroutine record, or a module, static or procedural-block record or a constant member/index selection of one, of the same type (SIM-008)",
            self.node(formal).name
        )
    }

    /// Operand of a native `ref` formal whose actual is no whole native value
    /// of its type: a bound record, or storage reached through a reference.
    /// An element's container members live in nested slots, so the call
    /// builds the companions its formal addresses (`IrRefCompanion`).
    pub(in super::super) fn native_ref_operand(
        &mut self,
        path: &str,
        formal: NodeId,
        layout: &NativeLayout,
        actual: NodeId,
    ) -> Result<IrCallArg, String> {
        if self
            .record_ref_binding(formal, actual)
            .is_some_and(|binding| !binding.cell)
        {
            return Ok(IrCallArg::NativeRefBound);
        }
        if let Some(RecordRefPin::Default(value)) =
            self.record_ref_pins.get(&self.p30_unwrap_cast(actual))
        {
            return Ok(IrCallArg::NativeValue(*value));
        }
        let const_ref = matches!(
            self.kind(formal),
            NodeKind::FuncArg {
                const_ref: true,
                ..
            }
        );
        match self.member_ref(path, actual, IrElementRefKind::Record, const_ref)? {
            Some(IrCallArg::ElementRef(mut reference)) if !layout.containers.is_empty() => {
                reference.companions = match reference.root {
                    IrElementRoot::Element { .. } => self
                        .native_companions(layout, true)
                        .into_iter()
                        .zip(&layout.containers)
                        .map(|(container, leaf)| IrRefCompanion::Mirror {
                            container,
                            items: leaf.items.clone(),
                        })
                        .collect(),
                    // A subroutine record's members live in its companions,
                    // not in nested slots: the formal takes those.
                    IrElementRoot::Value(value) => {
                        match self.root_companions(value, &reference.steps, layout) {
                            Some(companions) => companions,
                            None => return Err(self.native_ref_actual_error(path, formal)),
                        }
                    }
                    IrElementRoot::Leaves { .. } => {
                        return Err(self.native_ref_actual_error(path, formal))
                    }
                };
                Ok(IrCallArg::ElementRef(reference))
            }
            Some(argument) => Ok(argument),
            None if self.leaf_record_element_at_run_time(path, actual) => {
                Err(self.locate_error(
                    actual,
                    format!(
                        "run-time selected record element as the `ref` actual of native record formal `{}` of a function called outside an assignment without timing control, a `return` or a system-task statement (a condition or a loop header) is not supported; assign the call's result in a statement first (SIM-008) in `{}`",
                        self.node(formal).name,
                        self.source_path(path)
                    ),
                ))
            }
            None => Err(self.native_ref_actual_error(path, formal)),
        }
    }

    /// The companions of `value`, a subroutine record, that a `ref` formal
    /// of `layout` bound below it through `steps` takes, one per container
    /// member of the formal: each candidate whose item path continues the
    /// steps, keyed by its positions at the run-time steps. Below a member
    /// array the value holds in its own slot (`NativeFixedLeaf`, at the
    /// column size) the member is a nested slot, which a call-owned
    /// container mirrors as for a container element. `None` when a member
    /// is in neither.
    fn root_companions(
        &mut self,
        value: usize,
        steps: &[IrElementStep],
        layout: &NativeLayout,
    ) -> Option<Vec<IrRefCompanion>> {
        let parent_layout = self.native_layout_of_value(value).ok()?;
        let parent = parent_layout.containers.clone();
        let nested = parent_layout.fixed.iter().any(|leaf| {
            leaf.items.len() < steps.len()
                && steps.iter().zip(&leaf.items).all(|(step, item)| {
                    matches!(step, IrElementStep::Item(position) if position == item)
                })
        });
        if nested {
            return Some(
                self.native_companions(layout, true)
                    .into_iter()
                    .zip(&layout.containers)
                    .map(|(container, leaf)| IrRefCompanion::Mirror {
                        container,
                        items: leaf.items.clone(),
                    })
                    .collect(),
            );
        }
        let companions = self.model.native_values[value].companions.clone();
        let runs = steps
            .iter()
            .any(|step| matches!(step, IrElementStep::Position(_)));
        let mut bound = Vec::with_capacity(layout.containers.len());
        for leaf in &layout.containers {
            let mut choices = Vec::new();
            for (candidate, container) in parent.iter().zip(&companions) {
                let Some((head, tail)) = candidate.items.split_at_checked(steps.len()) else {
                    continue;
                };
                if tail != leaf.items.as_slice() {
                    continue;
                }
                let mut positions = Vec::new();
                let selected = steps.iter().zip(head).all(|(step, item)| match step {
                    IrElementStep::Item(position) => position == item,
                    IrElementStep::Position(_) => {
                        positions.push(*item);
                        true
                    }
                });
                if selected {
                    choices.push((positions, *container));
                }
            }
            if choices.is_empty() || (!runs && choices.len() != 1) {
                return None;
            }
            let unselected = runs.then(|| self.native_companion_container(leaf, true));
            bound.push(IrRefCompanion::Root {
                choices,
                unselected,
            });
        }
        Some(bound)
    }

    /// Caller operand of a native formal. A whole native value of the formal
    /// type passes directly (the callee receives its own copy); any other
    /// actual uses a lexical temporary filled before the call and, for
    /// outputs and inouts, copied back after it.
    pub(in super::super) fn native_call_argument(
        &mut self,
        path: &str,
        formal: NodeId,
        actual: NodeId,
        before: &mut Vec<IrStmt>,
        after: &mut Vec<IrStmt>,
    ) -> Result<IrCallArg, String> {
        let actual = self.overload_operand(actual);
        if let NodeKind::Expr(ExprKind::Operation {
            op: Operation::OverloadUpdate | Operation::OverloadPostUpdate,
            operands,
            ..
        }) = self.kind(self.p30_unwrap_cast(actual))
        {
            if let Some(&target) = operands.first() {
                self.check_overloaded_update_target(path, target)?;
            }
        }
        let layout = self
            .native_layout(formal)?
            .ok_or("native formal has no layout")?;
        let direction = match self.kind(formal) {
            NodeKind::FuncArg { direction, .. } => *direction,
            _ => return Err("native formal is not a subroutine argument".to_owned()),
        };
        let source = self.p30_unwrap_cast(actual);
        // A `ref` to a run-time selection has no constant path but a place.
        let rooted = self.native_path_of(source);
        if rooted.is_err() && direction != DbDirection::Ref {
            rooted.clone()?;
        }
        if let Ok(Some((value, prefix))) = rooted {
            if prefix.is_empty() && self.model.native_values[value].ty == layout.ty {
                if direction == DbDirection::Ref {
                    self.whole_ref_actuals.push((value, formal));
                }
                return Ok(IrCallArg::NativeValue(value));
            }
        }
        if direction == DbDirection::Ref {
            return self.native_ref_operand(path, formal, &layout, actual);
        }
        if direction == DbDirection::Input {
            if let Some(argument) = self.native_call_operand(path, &layout, actual)? {
                return Ok(argument);
            }
            if let Some((leaves, containers)) = self.native_input_leaves(path, &layout, actual)? {
                return Ok(IrCallArg::NativeLeaves {
                    ty: layout.ty,
                    leaves,
                    containers,
                });
            }
        }
        let temporary = self.native_temporary(formal)?;
        let endpoint = NativeEndpoint::Value {
            value: temporary,
            prefix: Vec::new(),
        };
        before.push(IrStmt::NativeValueDeclare(temporary));
        if matches!(direction, DbDirection::Input | DbDirection::Inout) {
            before.push(self.native_assign_into(
                path,
                &endpoint,
                &layout.descriptor,
                actual,
                false,
            )?);
        }
        if matches!(direction, DbDirection::Output | DbDirection::Inout) {
            if let Some(writeback) =
                self.container_record_writeback(path, actual, temporary, before)?
            {
                after.push(writeback);
                return Ok(IrCallArg::NativeValue(temporary));
            }
            let (target, _) = self.native_endpoint(actual)?.ok_or_else(|| {
                format!(
                    "output actual of native record formal `{}` in `{path}` is not a record variable",
                    self.node(formal).name
                )
            })?;
            after.push(self.native_transfer(path, &target, &endpoint, false)?);
        }
        Ok(IrCallArg::NativeValue(temporary))
    }

    /// Leaf values of an input actual that is a record selection or an
    /// assignment pattern, evaluated by the callee-value construction at the
    /// call itself. `None` for sources that need statement temporaries.
    fn native_input_leaves(
        &mut self,
        path: &str,
        layout: &NativeLayout,
        actual: NodeId,
    ) -> Result<Option<NativeInputLeaves>, String> {
        // A fixed member array moves as one item: only a temporary carries it.
        if !layout.fixed.is_empty() {
            return Ok(None);
        }
        let mut leaves = Vec::new();
        let mut containers = Vec::new();
        if let NodeKind::Expr(ExprKind::TaggedUnion { member, value }) =
            self.kind(self.p30_unwrap_cast(actual))
        {
            let (member, value) = (member.clone(), *value);
            return self.native_tagged_input_leaves(path, layout, &member, value);
        }
        let pattern = self.unwrap_assignment_pattern_cast(actual);
        if self.assignment_pattern_operands(path, pattern)?.is_some() {
            // Pattern container members are built in a statement temporary.
            if !layout.containers.is_empty() || !layout.fixed.is_empty() {
                return Ok(None);
            }
            let mut values = Vec::new();
            self.aggregate_descriptor_pattern_values(
                path,
                actual,
                &layout.descriptor,
                &[],
                &mut values,
            )?;
            if !self.native_pattern_leaf_values(
                path,
                layout,
                values,
                &mut leaves,
                &mut containers,
            )? {
                return Ok(None);
            }
            return Ok(Some((leaves, containers)));
        }
        if self.native_call_node(actual) {
            return Ok(None);
        }
        // A whole record element of a container is read in place, leaf by
        // leaf; its nested containers live inside the element value, so
        // only a statement temporary can carry them.
        if layout.containers.is_empty()
            && layout.fixed.is_empty()
            && self.is_container_record(actual)
        {
            let Some(reads) = self.container_record_leaf_reads(path, actual)? else {
                return Ok(None);
            };
            if reads.len() != layout.leaves.len()
                || reads
                    .iter()
                    .zip(&layout.leaves)
                    .any(|((relative, _), target)| *relative != target.path)
            {
                return Err(format!(
                    "native record argument has an incompatible leaf layout in `{path}`"
                ));
            }
            for ((_, value), target) in reads.into_iter().zip(&layout.leaves) {
                leaves.push(IrNativeLeafValue {
                    items: target.items.clone(),
                    value: value.into_leaf_expr()?,
                });
            }
            return Ok(Some((leaves, containers)));
        }
        let Some((source, _)) = self.native_endpoint(self.p30_unwrap_cast(actual))? else {
            return Ok(None);
        };
        self.native_endpoint_leaves(path, layout, &[], &source, &mut leaves, &mut containers)?;
        Ok(Some((leaves, containers)))
    }

    /// Leaf values for `(member path, source node)` pairs of a pattern or a
    /// tagged construction; `false` when a source needs a statement
    /// temporary.
    fn native_pattern_leaf_values(
        &mut self,
        path: &str,
        layout: &NativeLayout,
        values: Vec<(Vec<AggregatePathPart>, NodeId)>,
        leaves: &mut Vec<IrNativeLeafValue>,
        containers: &mut Vec<usize>,
    ) -> Result<bool, String> {
        for (member_path, node) in values {
            if let Some(leaf) = layout.leaves.iter().find(|leaf| leaf.path == member_path) {
                let value = self.native_leaf_source(path, leaf.ty, node)?;
                leaves.push(IrNativeLeafValue {
                    items: leaf.items.clone(),
                    value: value.into_leaf_expr()?,
                });
                continue;
            }
            let Some((source, _)) = self.native_endpoint(self.p30_unwrap_cast(node))? else {
                return Ok(false);
            };
            self.native_endpoint_leaves(path, layout, &member_path, &source, leaves, containers)?;
        }
        Ok(true)
    }

    /// Leaf values of `tagged member value` for a tagged union formal: the
    /// tag names `member` and the member's leaves take the value.
    fn native_tagged_input_leaves(
        &mut self,
        path: &str,
        layout: &NativeLayout,
        member: &str,
        value: Option<NodeId>,
    ) -> Result<Option<NativeInputLeaves>, String> {
        let TypeShape::Aggregate(union) = &layout.descriptor.shape else {
            return Ok(None);
        };
        if union.kind != AggregateKind::TaggedUnion {
            return Ok(None);
        }
        let index = union
            .members
            .iter()
            .position(|candidate| candidate.name == member)
            .ok_or_else(|| format!("tagged union has no member `{member}` in `{path}`"))?;
        let descriptor = union.members[index].descriptor.clone();
        let tag_bits = union
            .tag_bits()
            .ok_or_else(|| format!("tagged union in `{path}` has no tag"))?;
        let mut leaves = Vec::new();
        let mut containers = Vec::new();
        if let Some(tag) = layout
            .leaves
            .iter()
            .find(|leaf| leaf.path == [AggregatePathPart::Member(NATIVE_TAG_MEMBER.to_owned())])
        {
            let constant = IrConst::packed(
                vec![u64::try_from(index).map_err(|_| "tagged member index overflows")?],
                vec![0],
                vec![0],
                tag_bits,
                false,
                None,
            )
            .map_err(|error| error.to_string())?;
            leaves.push(IrNativeLeafValue {
                items: tag.items.clone(),
                value: IrNativeLeafExpr::Packed(IrExpr::new(
                    IrExprKind::Const(constant),
                    tag_bits,
                    false,
                    None,
                )),
            });
        }
        if let Some(value) = value {
            let prefix = vec![AggregatePathPart::Member(member.to_owned())];
            let mut values = Vec::new();
            let pattern = self.unwrap_assignment_pattern_cast(value);
            if layout.leaves.iter().any(|leaf| leaf.path == prefix)
                || self.assignment_pattern_operands(path, pattern)?.is_none()
            {
                values.push((prefix, value));
            } else if layout.containers.is_empty() && layout.fixed.is_empty() {
                self.aggregate_descriptor_pattern_values(
                    path,
                    value,
                    &descriptor,
                    &prefix,
                    &mut values,
                )?;
            } else {
                return Ok(None);
            }
            if !self.native_pattern_leaf_values(
                path,
                layout,
                values,
                &mut leaves,
                &mut containers,
            )? {
                return Ok(None);
            }
        }
        Ok(Some((leaves, containers)))
    }

    /// Append reads of every leaf of `source` as values for the leaves of
    /// `layout` below `prefix`, matched by relative member/index path, and
    /// the source storage of its container members to `containers`.
    fn native_endpoint_leaves(
        &mut self,
        path: &str,
        layout: &NativeLayout,
        prefix: &[AggregatePathPart],
        source: &NativeEndpoint,
        leaves: &mut Vec<IrNativeLeafValue>,
        containers: &mut Vec<usize>,
    ) -> Result<(), String> {
        let (source_containers, sources): (Vec<_>, Vec<_>) = self
            .endpoint_leaves(source)?
            .into_iter()
            .partition(|(_, leaf)| matches!(leaf, NativeEndpointLeaf::Container(_)));
        let targets: Vec<_> = layout
            .leaves
            .iter()
            .filter(|leaf| leaf.path.starts_with(prefix))
            .collect();
        let target_containers: Vec<_> = layout
            .containers
            .iter()
            .filter(|leaf| leaf.path.starts_with(prefix))
            .collect();
        if targets.len() != sources.len()
            || target_containers.len() != source_containers.len()
            || targets
                .iter()
                .zip(&sources)
                .any(|(target, (relative, _))| target.path[prefix.len()..] != relative[..])
            || target_containers
                .iter()
                .zip(&source_containers)
                .any(|(target, (relative, _))| target.path[prefix.len()..] != relative[..])
        {
            return Err(format!(
                "native record argument has an incompatible leaf layout in `{path}`"
            ));
        }
        for (target, (_, source)) in targets.into_iter().zip(sources) {
            let value = self.endpoint_leaf_read(&source)?;
            leaves.push(IrNativeLeafValue {
                items: target.items.clone(),
                value: value.into_leaf_expr()?,
            });
        }
        containers.extend(
            source_containers
                .into_iter()
                .filter_map(|(_, leaf)| match leaf {
                    NativeEndpointLeaf::Container(container) => Some(container),
                    _ => None,
                }),
        );
        Ok(())
    }

    /// Every leaf of a record operand in declaration order: a native value,
    /// a module native record or a whole record element of a container.
    pub(in super::super) fn record_leaf_reads(
        &mut self,
        path: &str,
        node: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<LeafReads>, String> {
        self.record_leaf_reads_of(path, node, Some(setup))
    }

    /// Like [`Self::record_leaf_reads`] for an expression with no statement
    /// to set up in: a fixed member array reads item by item.
    pub(in super::super) fn record_leaf_reads_in_place(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<LeafReads>, String> {
        self.record_leaf_reads_of(path, node, None)
    }

    fn record_leaf_reads_of(
        &mut self,
        path: &str,
        node: NodeId,
        mut setup: Option<&mut Vec<IrStmt>>,
    ) -> Result<Option<LeafReads>, String> {
        let mut staged = Vec::new();
        if let Some(read) = self.container_record_staged_reads(path, node, &mut staged)? {
            let Some(setup) = setup else {
                return Ok(staged.is_empty().then_some(read));
            };
            setup.append(&mut staged);
            let mut reads = Vec::with_capacity(read.len());
            for (leaf_path, value) in read {
                self.settled_leaf_read(leaf_path, value, Some(&mut *setup), &mut reads)?;
            }
            return Ok(Some(reads));
        }
        if let Some(reads) = self.container_record_leaf_reads(path, node)? {
            return Ok(Some(reads));
        }
        // A record element selected at run time (`o.m[1].a[k]`) is copied
        // into a temporary first, as an assignment from it is.
        let selected = match setup.as_deref_mut() {
            Some(setup) => match self.native_record_select(path, node)? {
                Some(select) => Some(self.native_record_select_value(path, &select, node, setup)?),
                None => None,
            },
            // Without a statement to copy it in first, such an element has
            // no leaves to read in place.
            None if self.native_record_select(path, node)?.is_some() => return Ok(None),
            None => None,
        };
        let endpoint = match selected {
            Some(endpoint) => endpoint,
            None => match self.native_endpoint(node)? {
                Some((endpoint, _)) => endpoint,
                None => return self.parameter_leaf_reads(node),
            },
        };
        let in_place = setup.is_none();
        // Neither has an array nested in a cell of a member array held in
        // one slot.
        if in_place
            && self.endpoint_leaves(&endpoint)?.iter().any(|(_, leaf)| {
                matches!(leaf, NativeEndpointLeaf::Slot(_, slot)
                    if super::aggregates::element_nests_container(&slot.element))
            })
        {
            return Ok(None);
        }
        let reads = self.endpoint_leaf_reads(&endpoint, setup)?;
        // An array nested in a member-array cell has no storage of its own to
        // read in place; it is read from a copy made before the expression.
        if in_place
            && reads
                .iter()
                .any(|(_, read)| matches!(read, LeafValue::Nested(..)))
        {
            return Ok(None);
        }
        Ok(Some(reads))
    }

    /// The leaves of comparison operand `node`: a record operand as
    /// [`Self::record_leaf_reads`] reads it, or a whole member array of
    /// records that native storage holds in one slot (`whole_slot_record_array`).
    fn compared_leaf_reads(
        &mut self,
        path: &str,
        node: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<LeafReads>, String> {
        match self.whole_slot_record_array(node)? {
            Some(endpoint) => self.endpoint_leaf_reads(&endpoint, Some(setup)).map(Some),
            None => self.record_leaf_reads(path, node, setup),
        }
    }

    /// A whole member array of records that native value storage holds in
    /// its own slot (`s.big` of `e_t big[20]`): no record value
    /// (`native_endpoint`), but one fixed leaf of the slot. Slots of other
    /// elements compare through their own lowering.
    fn whole_slot_record_array(&self, node: NodeId) -> Result<Option<NativeEndpoint>, String> {
        // A whole member array has a constant path; a run-time selection
        // reads through `record_leaf_reads`.
        let Ok(Some((value, prefix))) = self.native_path_of(node) else {
            return Ok(None);
        };
        let layout = self.native_layout_of_value(value)?;
        // A member array of strings or handles is no record either; it is
        // read the same way.
        let slot_cells = |element: &IrContainerElement| {
            holds_record(element) || element.is_string() || element.is_handle()
        };
        Ok(layout
            .fixed
            .iter()
            .any(|leaf| leaf.path == prefix && slot_cells(&leaf.element))
            .then_some(NativeEndpoint::Value { value, prefix }))
    }

    /// The leaves of fixed-array variable `row` compared with the whole
    /// element `element` names, read from a copy of `row` of the element's
    /// type made in `setup`.
    fn row_element_reads(
        &mut self,
        path: &str,
        element: NodeId,
        row: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<LeafReads>, String> {
        let Some(value) = self.row_as_element_value(path, element, row, setup)? else {
            return Ok(None);
        };
        let endpoint = NativeEndpoint::Value {
            value,
            prefix: Vec::new(),
        };
        self.endpoint_leaf_reads(&endpoint, Some(setup)).map(Some)
    }

    /// The leaves of `node`, a record of integral members held as one packed
    /// value, beside a record of native storage: its value fills a
    /// temporary in `setup`. `None` for other operands.
    fn integral_record_reads(
        &mut self,
        path: &str,
        node: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<LeafReads>, String> {
        if self.native_path_of(node).ok().flatten().is_some()
            || self.native_record_select(path, node)?.is_some()
        {
            return Ok(None);
        }
        let Some(descriptor) = self.query_descriptor(node).cloned() else {
            return Ok(None);
        };
        if self.fixed_value_width(node) != Self::fixed_descriptor_width(&descriptor) {
            return Ok(None);
        }
        let Some(value) = self.integral_record_temporary(node)? else {
            return Ok(None);
        };
        let endpoint = NativeEndpoint::Value {
            value,
            prefix: Vec::new(),
        };
        setup.push(IrStmt::NativeValueDeclare(value));
        setup.push(self.native_assign_into(path, &endpoint, &descriptor, node, false)?);
        self.endpoint_leaf_reads(&endpoint, Some(setup)).map(Some)
    }

    /// The leaves of `other`, a whole fixed-array variable (`iarr` beside
    /// `s.ib`, `h.ca` beside `s.ib`), read from a copy of it made in `setup`
    /// when they pair with `reads`, the leaves of a member array of native
    /// storage. `None` for other operands.
    fn array_variable_reads(
        &mut self,
        path: &str,
        reads: &LeafReads,
        other: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<LeafReads>, String> {
        let other = self.p30_unwrap_cast(other);
        let Some((copy, statements)) = self.fixed_variable_value(path, other)? else {
            return self.packed_array_reads(path, reads, other, setup);
        };
        let endpoint = NativeEndpoint::Value {
            value: copy,
            prefix: Vec::new(),
        };
        let mut staged = statements;
        let read = self.endpoint_leaf_reads(&endpoint, Some(&mut staged))?;
        let Some(read) = paired_cells(reads, read) else {
            return Ok(None);
        };
        setup.append(&mut staged);
        Ok(Some(read))
    }

    /// The leaves of `other`, an unpacked array of integral cells held as
    /// one packed value (an automatic array of a subroutine), as the bits
    /// of its value that each packed leaf of `reads` names; the value is
    /// captured once in `setup`. `None` for other operands.
    fn packed_array_reads(
        &mut self,
        path: &str,
        reads: &LeafReads,
        other: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<LeafReads>, String> {
        let Some(descriptor) = self.query_descriptor(other).cloned() else {
            return Ok(None);
        };
        let Some(width) = Self::fixed_descriptor_width(&descriptor) else {
            return Ok(None);
        };
        let TypeShape::FixedArray { dimensions, .. } = &descriptor.shape else {
            return Ok(None);
        };
        let [(left, right)] = dimensions[..] else {
            return Ok(None);
        };
        if self.fixed_value_width(other) != Some(width)
            || reads.len() as u64 != u64::from(left.abs_diff(right)) + 1
        {
            return Ok(None);
        }
        let step = if right >= left { 1 } else { -1 };
        let mut slices = Vec::with_capacity(reads.len());
        for ((leaf_path, read), position) in reads.iter().zip(0i64..) {
            let (LeafValue::Packed(read), [AggregatePathPart::Index(_)]) = (read, &leaf_path[..])
            else {
                return Ok(None);
            };
            // Cells pair left to right (SV 7.6), whatever their indices.
            let Ok(declared) = i32::try_from(i64::from(left) + step * position) else {
                return Ok(None);
            };
            let cell = [AggregatePathPart::Index(declared)];
            let Some((member, lsb)) = Self::fixed_descriptor_path(&descriptor, &cell) else {
                return Ok(None);
            };
            if Self::fixed_descriptor_width(&member) != Some(read.width) {
                return Ok(None);
            }
            slices.push((leaf_path.clone(), lsb, read.width));
        }
        let value = self.lower_expr(path, other)?;
        if value.is_real() || value.width != width {
            return Ok(None);
        }
        let name = format!("_llg_native_fixed_{}", self.native_copy_sequence);
        self.native_copy_sequence += 1;
        let captured = IrExpr::new(
            IrExprKind::LocalRead(name.clone()),
            value.width,
            value.signed,
            None,
        );
        setup.push(IrStmt::DeclLocal {
            name,
            width: value.width,
            signed: value.signed,
            init: Some(Box::new(value)),
            two_state: false,
        });
        Ok(Some(
            slices
                .into_iter()
                .map(|(leaf_path, lsb, member_width)| {
                    let bits = IrExpr::new(
                        IrExprKind::PartSel {
                            base: Box::new(captured.clone()),
                            left: i64::from(lsb) + i64::from(member_width) - 1,
                            right: i64::from(lsb),
                        },
                        member_width,
                        false,
                        None,
                    );
                    (leaf_path, LeafValue::Packed(bits))
                })
                .collect(),
        ))
    }

    /// Every leaf of `endpoint` read in declaration order; a fixed member
    /// array settles as [`Self::settled_leaf_read`] says.
    fn endpoint_leaf_reads(
        &mut self,
        endpoint: &NativeEndpoint,
        mut setup: Option<&mut Vec<IrStmt>>,
    ) -> Result<LeafReads, String> {
        let mut reads = Vec::new();
        for (leaf_path, leaf) in self.endpoint_leaves(endpoint)? {
            let read = self.endpoint_leaf_read(&leaf)?;
            self.settled_leaf_read(leaf_path, read, setup.as_deref_mut(), &mut reads)?;
        }
        Ok(reads)
    }

    /// Write leaf values that read no storage to a native or module record.
    fn leaf_reads_into(
        &mut self,
        path: &str,
        target: &NativeEndpoint,
        reads: LeafReads,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let targets = self.endpoint_leaves(target)?;
        if targets.len() != reads.len()
            || targets
                .iter()
                .zip(&reads)
                .any(|((left, _), (right, _))| left != right)
        {
            return Err(format!(
                "native record transfer has incompatible leaf layouts in `{path}`"
            ));
        }
        let writes = targets
            .iter()
            .zip(reads)
            .map(|((_, leaf), (_, value))| self.endpoint_leaf_write(path, leaf, value, nba))
            .collect::<Result<_, _>>()?;
        Ok(IrStmt::Block(writes))
    }

    /// Add one leaf read to `reads`; a fixed member array has no value of its
    /// own, so it reads as one container, or item by item with no statement
    /// to set up in.
    fn settled_leaf_read(
        &mut self,
        leaf_path: Vec<AggregatePathPart>,
        read: LeafValue,
        setup: Option<&mut Vec<IrStmt>>,
        reads: &mut LeafReads,
    ) -> Result<(), String> {
        let read = match (read, setup) {
            (LeafValue::Slot(value, slot), None) => {
                for item in fixed_leaf_items(&slot)? {
                    let below = leaf_path
                        .iter()
                        .cloned()
                        .chain(item.path[slot.path.len()..].iter().cloned())
                        .collect();
                    reads.push((below, self.native_leaf_read(value, &item)));
                }
                return Ok(());
            }
            (LeafValue::Slot(value, slot), Some(setup)) => {
                let temporary = self.fixed_leaf_temporary(&slot);
                setup.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                    temporary,
                ))));
                setup.push(IrStmt::Container(Box::new(
                    IrContainerStmt::ValueItemToContainer {
                        root: IrValueItemRoot::Value(value),
                        items: slot.items,
                        container: temporary,
                    },
                )));
                LeafValue::Container(temporary)
            }
            (LeafValue::Nested(value, nested), Some(setup)) => {
                let temporary = self.native_companion_container(&nested, true);
                setup.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                    temporary,
                ))));
                setup.push(IrStmt::Container(Box::new(
                    IrContainerStmt::ValueItemToContainer {
                        root: IrValueItemRoot::Value(value),
                        items: nested.items,
                        container: temporary,
                    },
                )));
                LeafValue::Container(temporary)
            }
            (read, _) => read,
        };
        reads.push((leaf_path, read));
        Ok(())
    }

    /// Whether comparison operand `node` names native storage. A cell
    /// selected at run time (`r.arr[k]`) is a scalar the expression lowering
    /// reads; only an aggregate needs a constant path.
    fn native_record_operand(&self, node: NodeId) -> Result<bool, String> {
        match self.native_path_of(node) {
            Ok(rooted) => Ok(rooted.is_some()),
            Err(_)
                if !self.query_descriptor(node).is_some_and(|descriptor| {
                    matches!(
                        descriptor.shape,
                        TypeShape::Aggregate(_) | TypeShape::FixedArray { .. }
                    )
                }) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    /// Member-wise `==`/`!=`/`===`/`!==` when either record operand is
    /// native subroutine storage. Packed leaves keep four-state comparison,
    /// reals compare numerically, strings by contents and chandles by
    /// identity; the conjunction propagates unknown packed results.
    pub(in super::super) fn lower_native_comparison(
        &mut self,
        path: &str,
        op: Operation,
        operands: &[NodeId],
    ) -> Result<Option<IrExpr>, String> {
        if !matches!(
            op,
            Operation::Equal | Operation::NotEqual | Operation::CaseEqual | Operation::CaseNotEqual
        ) {
            return Ok(None);
        }
        let [left, right] = operands else {
            return Ok(None);
        };
        let (left, right) = (self.p30_unwrap_cast(*left), self.p30_unwrap_cast(*right));
        let (left_node, right_node) = (left, right);
        // A record element selected at run time compares through a copy.
        let element = self.is_container_record(left)
            || self.is_container_record(right)
            || self.native_record_select(path, left)?.is_some()
            || self.native_record_select(path, right)?.is_some();
        if !element
            && !self.native_record_operand(left)?
            && !self.native_record_operand(right)?
            && self.parameter_record_reads(left)?.is_none()
            && self.parameter_record_reads(right)?.is_none()
        {
            return Ok(None);
        }
        let mut setup = Vec::new();
        let reads = (
            self.compared_leaf_reads(path, left, &mut setup)?,
            self.compared_leaf_reads(path, right, &mut setup)?,
        );
        let one_sided = match &reads {
            (Some(reads), None) | (None, Some(reads)) => Some(reads.clone()),
            _ => None,
        };
        let left_read = reads.0.is_some();
        let paired = match reads {
            (Some(left), Some(right)) => Some((left, right)),
            // Scalar members of native values compare as scalars.
            (None, None) if !element => return Ok(None),
            // A fixed-array variable beside a whole fixed-array element
            // compares as a value of the element's type.
            (Some(reads), None) if element => self
                .row_element_reads(path, left, right, &mut setup)?
                .map(|row| (reads, row)),
            (None, Some(reads)) if element => self
                .row_element_reads(path, right, left, &mut setup)?
                .map(|row| (row, reads)),
            (Some(reads), None) => self
                .array_beside_slot(path, &reads, left, right, &mut setup)?
                .map(|array| (reads, array)),
            (None, Some(reads)) => self
                .array_beside_slot(path, &reads, right, left, &mut setup)?
                .map(|array| (array, reads)),
            _ => None,
        };
        // A record held as one packed value beside a record of native
        // storage compares leaf by leaf through a copy, unless it is a
        // container element's image, which compares as one value.
        let paired = match (paired, one_sided) {
            (Some(paired), _) => Some(paired),
            (None, Some(reads)) => {
                if let Some(result) =
                    self.record_image_comparison(path, op, left_node, right_node)?
                {
                    return Ok(Some(result));
                }
                let other = if left_read { right } else { left };
                let read = match self.integral_record_reads(path, other, &mut setup)? {
                    Some(read) => Some(read),
                    None => self.array_variable_reads(path, &reads, other, &mut setup)?,
                };
                read.map(|other| {
                    if left_read {
                        (reads, other)
                    } else {
                        (other, reads)
                    }
                })
            }
            (None, None) => None,
        };
        let Some((left, right)) = paired else {
            if let Some(result) = self.record_image_comparison(path, op, left_node, right_node)? {
                return Ok(Some(result));
            }
            return Err(format!(
                "native record comparison in `{path}` needs record variables on both sides"
            ));
        };
        if left.len() != right.len()
            || left.is_empty()
            || left.iter().zip(&right).any(|((a, _), (b, _))| a != b)
        {
            return Err(format!(
                "native record comparison in `{path}` has incompatible leaf layouts"
            ));
        }
        let case = matches!(op, Operation::CaseEqual | Operation::CaseNotEqual);
        let tagged = self
            .native_tagged_root(left_node)
            .or_else(|| self.native_tagged_root(right_node))
            .and_then(|root| self.native_tagged_layout(root));
        let mut tags = None;
        let mut equalities = Vec::with_capacity(left.len());
        for ((leaf_path, left), (_, right)) in left.into_iter().zip(right) {
            if tagged.is_some() && is_native_tag_path(&leaf_path) {
                let (LeafValue::Packed(left), LeafValue::Packed(right)) = (left, right) else {
                    return Err("tagged union tag is not a packed leaf".to_owned());
                };
                tags = Some((left, right));
                continue;
            }
            equalities.push((
                leaf_path,
                self.leaf_value_equality(path, left, right, case)?,
            ));
        }
        let equality = match &tagged {
            Some(layout) => native_tagged_equality(layout, case, equalities, tags)?,
            None => balanced_log_and(equalities.into_iter().map(|(_, equal)| equal).collect())
                .ok_or("native record comparison has no leaves")?,
        };
        let result = if matches!(op, Operation::NotEqual | Operation::CaseNotEqual) {
            IrExpr::new(
                IrExprKind::Un {
                    op: IrUnOp::LogNot,
                    a: Box::new(equality),
                },
                1,
                false,
                None,
            )
        } else {
            equality
        };
        // Staged element copies run inside the expression's value scope.
        Ok(Some(if setup.is_empty() {
            result
        } else {
            IrExpr::new(
                IrExprKind::Sequence(Box::new(crate::sim::ir::IrSequenceExpr {
                    statements: setup,
                    value: result,
                })),
                1,
                false,
                None,
            )
        }))
    }

    /// An array variable `other` beside whole slot member array `slot` read
    /// as `reads`: a fixed view, a queue or a dynamic array as itself
    /// ([`Self::whole_array_beside`]), a fixed array of packed record images
    /// copied in `setup` into a container of the slot's type.
    fn array_beside_slot(
        &mut self,
        path: &str,
        reads: &LeafReads,
        slot: NodeId,
        other: NodeId,
        setup: &mut Vec<IrStmt>,
    ) -> Result<Option<LeafReads>, String> {
        if let Some(array) = self.whole_array_beside(reads, other) {
            return Ok(Some(array));
        }
        let [(leaf_path, LeafValue::Container(_))] = reads.as_slice() else {
            return Ok(None);
        };
        let Some(NativeEndpoint::Value { value, prefix }) = self.whole_slot_record_array(slot)?
        else {
            return Ok(None);
        };
        let Some(leaf) = self
            .native_layout_of_value(value)?
            .fixed
            .iter()
            .find(|leaf| leaf.path == prefix)
            .cloned()
        else {
            return Ok(None);
        };
        if !leaf_path.is_empty() || leaf.dimensions.len() != 1 {
            return Ok(None);
        }
        let other = self.p30_unwrap_cast(other);
        let Some((copy, total, statements)) =
            self.fixed_array_value(path, other, &leaf.element, other)?
        else {
            return Ok(None);
        };
        if super::fixed_values::fixed_array_cell_count(&leaf.dimensions)? != total {
            return Ok(None);
        }
        let container = self.fixed_leaf_temporary(&leaf);
        setup.extend(statements);
        setup.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
            container,
        ))));
        setup.push(IrStmt::Container(Box::new(
            IrContainerStmt::ValueItemToContainer {
                root: IrValueItemRoot::Value(copy),
                items: Vec::new(),
                container,
            },
        )));
        Ok(Some(vec![(Vec::new(), LeafValue::Container(container))]))
    }

    /// The read of whole array variable `other` (a fixed view, a queue or a
    /// dynamic array) beside `reads`, a whole member array read as one
    /// container (`s.big == arr`), when the two compare element by element.
    fn whole_array_beside(&self, reads: &LeafReads, other: NodeId) -> Option<LeafReads> {
        let [(leaf_path, LeafValue::Container(array))] = reads.as_slice() else {
            return None;
        };
        let other = self.container_of(self.p30_unwrap_cast(other))?.ir;
        (leaf_path.is_empty()
            && self.model.containers[*array].comparable_with(&self.model.containers[other]))
        .then(|| vec![(Vec::new(), LeafValue::Container(other))])
    }

    /// A record element of integral members of container storage beside a
    /// record held as one packed image (`arr[k] == d[k]` of `p_t arr[3],
    /// d[]`): equality of integral members is the equality of their
    /// concatenation (SV 11.4.5), so the element compares as its image.
    /// `None` for other operands.
    fn record_image_comparison(
        &mut self,
        path: &str,
        op: Operation,
        left: NodeId,
        right: NodeId,
    ) -> Result<Option<IrExpr>, String> {
        let (element, other) = match (
            self.is_container_record(left),
            self.is_container_record(right),
        ) {
            (true, false) => (left, right),
            (false, true) => (right, left),
            _ => return Ok(None),
        };
        let Some(width) = self.query_descriptor(other).and_then(|descriptor| {
            matches!(descriptor.shape, TypeShape::Aggregate(_))
                .then(|| Self::fixed_descriptor_width(descriptor))
                .flatten()
        }) else {
            return Ok(None);
        };
        let Some(image) = self.record_element_image(path, element)? else {
            return Ok(None);
        };
        if image.width != width {
            return Ok(None);
        }
        let value = self.lower_expr(path, other)?;
        if value.width != width || value.is_real() {
            return Ok(None);
        }
        let op = match op {
            Operation::Equal => IrBinOp::Eq,
            Operation::NotEqual => IrBinOp::Neq,
            Operation::CaseEqual => IrBinOp::CaseEq,
            Operation::CaseNotEqual => IrBinOp::CaseNeq,
            _ => return Ok(None),
        };
        let (a, b) = if element == left {
            (image, value)
        } else {
            (value, image)
        };
        Ok(Some(IrExpr::new(
            IrExprKind::Bin {
                op,
                a: Box::new(a),
                b: Box::new(b),
            },
            1,
            false,
            None,
        )))
    }

    /// One-bit equality of two scalar record leaves (SV 11.4.5): strings
    /// compare their bytes, chandles their pointers, packed and real leaves
    /// their values.
    pub(in super::super) fn native_leaf_equality(
        &mut self,
        path: &str,
        left: &NativeEndpointLeaf,
        right: &NativeEndpointLeaf,
        case: bool,
    ) -> Result<IrExpr, String> {
        let (left, right) = (
            self.endpoint_leaf_read(left)?,
            self.endpoint_leaf_read(right)?,
        );
        self.leaf_value_equality(path, left, right, case)
    }

    fn leaf_value_equality(
        &mut self,
        path: &str,
        left: LeafValue,
        right: LeafValue,
        case: bool,
    ) -> Result<IrExpr, String> {
        Ok(match (left, right) {
            (LeafValue::Container(a), LeafValue::Container(b)) => {
                // SV 7.2.2, 7.10: members compare element-wise.
                IrExpr::new(
                    IrExprKind::Container(Box::new(IrContainerExpr::Equal {
                        left: a,
                        right: b,
                        case,
                        negate: false,
                    })),
                    1,
                    false,
                    None,
                )
            }
            (LeafValue::Container(_), _) | (_, LeafValue::Container(_)) => {
                return Err(format!(
                "native record comparison in `{path}` pairs a container member with a scalar leaf"
            ))
            }
            (LeafValue::String(a), LeafValue::String(b)) => {
                let compare = IrExpr::new(
                    IrExprKind::ObjectQuery(Box::new(IrObjectQuery::StringCompare(a, b, false))),
                    32,
                    true,
                    None,
                );
                let zero = IrExpr::new(
                    IrExprKind::Const(
                        IrConst::packed(vec![0], vec![], vec![], 32, true, None)
                            .map_err(|error| error.to_string())?,
                    ),
                    32,
                    true,
                    None,
                );
                cmp_expr_ir(IrBinOp::Eq, compare, zero)
            }
            (LeafValue::Chandle(a), LeafValue::Chandle(b)) => IrExpr::new(
                IrExprKind::ObjectQuery(Box::new(IrObjectQuery::ChandleEq(a, b))),
                1,
                false,
                None,
            ),
            (
                LeafValue::Packed(a) | LeafValue::Real(a),
                LeafValue::Packed(b) | LeafValue::Real(b),
            ) => {
                if case && !a.is_real() && !b.is_real() {
                    cmp_expr_ir(IrBinOp::CaseEq, a, b)
                } else if case {
                    real_leaf_case_cmp_ir(IrBinOp::CaseEq, a, b, path)?
                } else {
                    common_cmp_expr_ir(IrBinOp::Eq, a, b, path)?
                }
            }
            _ => {
                return Err(format!(
                    "native record comparison in `{path}` has mismatched member kinds"
                ))
            }
        })
    }

    /// The value of one scalar record leaf as a native leaf initializer.
    pub(in super::super) fn native_leaf_value(
        &mut self,
        leaf: &NativeEndpointLeaf,
    ) -> Result<IrNativeLeafExpr, String> {
        self.endpoint_leaf_read(leaf)?.into_leaf_expr()
    }

    /// Copy one scalar record leaf into another.
    pub(in super::super) fn native_leaf_copy(
        &mut self,
        path: &str,
        target: &NativeEndpointLeaf,
        source: &NativeEndpointLeaf,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let value = self.endpoint_leaf_read(source)?;
        self.endpoint_leaf_write(path, target, value, nba)
    }

    /// Assign the value of expression `node` to one scalar record leaf.
    pub(in super::super) fn native_leaf_assign(
        &mut self,
        path: &str,
        target: &NativeEndpointLeaf,
        node: NodeId,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let ty = self.endpoint_leaf_type(target)?;
        let value = self.native_leaf_source(path, ty, node)?;
        self.endpoint_leaf_write(path, target, value, nba)
    }

    /// Give one scalar record leaf its type's default-uninitialized value:
    /// an empty string, a null chandle, 0.0, or X (zero when two-state).
    pub(in super::super) fn native_leaf_reset(
        &mut self,
        path: &str,
        target: &NativeEndpointLeaf,
        nba: bool,
    ) -> Result<IrStmt, String> {
        let value = match self.endpoint_leaf_type(target)? {
            IrClassFieldType::String => LeafValue::String(IrStringExpr::Literal(Vec::new())),
            IrClassFieldType::Chandle => LeafValue::Chandle(IrChandleExpr::Null),
            IrClassFieldType::Real { .. } => LeafValue::Real(IrExpr::new(
                IrExprKind::Const(IrConst::real(0.0)),
                0,
                false,
                None,
            )),
            // The default is an unsigned constant; the store keeps the
            // leaf's own signedness.
            IrClassFieldType::Packed {
                width, two_state, ..
            } => LeafValue::Packed(IrExpr::new(
                IrExprKind::Const(IrConst::integral_default(width, two_state)),
                width,
                false,
                None,
            )),
        };
        self.endpoint_leaf_write(path, target, value, nba)
    }

    fn endpoint_leaf_type(&self, leaf: &NativeEndpointLeaf) -> Result<IrClassFieldType, String> {
        match leaf {
            NativeEndpointLeaf::Value(_, leaf) => Ok(leaf.ty),
            NativeEndpointLeaf::Container(_)
            | NativeEndpointLeaf::Slot(..)
            | NativeEndpointLeaf::Nested(..)
            | NativeEndpointLeaf::Column(_)
            | NativeEndpointLeaf::Cell(_) => Err(CONTAINER_LEAF_UNSUPPORTED.to_owned()),
            NativeEndpointLeaf::Module(leaf) => {
                if let Some(object) = leaf.object {
                    return match self.model.objects[self.reference_object(object)].ty {
                        IrObjectType::String => Ok(IrClassFieldType::String),
                        IrObjectType::Chandle => Ok(IrClassFieldType::Chandle),
                        _ => Err("record member object is not a string or chandle".to_owned()),
                    };
                }
                if let Some(cell) = &leaf.array {
                    return Ok(if cell.real {
                        IrClassFieldType::Real {
                            shortreal: cell.shortreal,
                        }
                    } else {
                        IrClassFieldType::Packed {
                            width: cell.elem_width,
                            signed: cell.signed,
                            two_state: self.model.arrays[self.reference_array(cell.ir)].two_state,
                        }
                    });
                }
                let signal = leaf
                    .signal
                    .as_ref()
                    .ok_or("record member leaf has no scalar storage")?;
                Ok(if signal.real {
                    IrClassFieldType::Real {
                        shortreal: signal.shortreal,
                    }
                } else {
                    IrClassFieldType::Packed {
                        width: signal.width,
                        signed: signal.signed,
                        two_state: signal.two_state,
                    }
                })
            }
        }
    }

    /// Native operand of an expression call. Statement-level callers open a
    /// prelude for temporaries; elsewhere only native values pass directly.
    pub(in super::super) fn native_expression_argument(
        &mut self,
        path: &str,
        formal: NodeId,
        actual: NodeId,
    ) -> Result<IrCallArg, String> {
        let Some((mut before, mut after)) = self.native_call_prelude.take() else {
            let layout = self
                .native_layout(formal)?
                .ok_or("native formal has no layout")?;
            let direction = match self.kind(formal) {
                NodeKind::FuncArg { direction, .. } => *direction,
                _ => return Err("native formal is not a subroutine argument".to_owned()),
            };
            let rooted = self.native_path_of(self.p30_unwrap_cast(actual));
            if rooted.is_err() && direction != DbDirection::Ref {
                rooted.clone()?;
            }
            if let Ok(Some((value, prefix))) = rooted {
                if prefix.is_empty() && self.model.native_values[value].ty == layout.ty {
                    return Ok(IrCallArg::NativeValue(value));
                }
            }
            if direction == DbDirection::Ref {
                return self.native_ref_operand(path, formal, &layout, actual);
            }
            if matches!(
                self.kind(formal),
                NodeKind::FuncArg {
                    direction: DbDirection::Input,
                    ..
                }
            ) {
                if let Some(argument) = self.native_call_operand(path, &layout, actual)? {
                    return Ok(argument);
                }
                if let Some((leaves, containers)) =
                    self.native_input_leaves(path, &layout, actual)?
                {
                    return Ok(IrCallArg::NativeLeaves {
                        ty: layout.ty,
                        leaves,
                        containers,
                    });
                }
                // Inside an assignment or system-task statement, an input
                // free of side effects (such as a container element with a
                // queue member) may be built in a temporary just before the
                // statement, as container actuals are.
                if self.container_call_prelude.is_some()
                    && !self.deferred_display_args
                    && self.side_effect_free(actual)
                {
                    let temporary = self.native_temporary(formal)?;
                    let target = NativeEndpoint::Value {
                        value: temporary,
                        prefix: Vec::new(),
                    };
                    let build =
                        self.native_assign_into(path, &target, &layout.descriptor, actual, false)?;
                    let prelude = self
                        .container_call_prelude
                        .as_mut()
                        .ok_or("container call prelude closed while lowering its operand")?;
                    prelude.push(IrStmt::NativeValueDeclare(temporary));
                    prelude.push(build);
                    return Ok(IrCallArg::NativeValue(temporary));
                }
            }
            return Err(format!(
                "native record argument for `{}` in `{path}` must be a subroutine record variable unless the call is a whole statement or assignment",
                self.node(formal).name
            ));
        };
        let argument = self.native_call_argument(path, formal, actual, &mut before, &mut after);
        self.native_call_prelude = Some((before, after));
        argument
    }
}

/// Leaves of a transfer endpoint with their paths below it.
type NativeLeafPairs = Vec<(Vec<AggregatePathPart>, NativeEndpointLeaf)>;

/// The leaves of record `value`, each scalar at the position of its partner
/// in `partners`: scalars pair by position, and a value lists its columns in
/// declaration order where an endpoint lists its kinds of leaf in turn.
/// Put `sources` in the order of `targets` when both name the same leaves in
/// different orders: a module record keeps a member array of record cells
/// with container members among its containers, a native value after them
/// as the slot that holds it.
fn pair_leaves_by_path(targets: &NativeLeafPairs, sources: &mut NativeLeafPairs) {
    if targets.len() != sources.len()
        || targets
            .iter()
            .zip(sources.iter())
            .all(|((left, _), (right, _))| left == right)
    {
        return;
    }
    let mut positions = HashMap::with_capacity(sources.len());
    for (position, (leaf, _)) in sources.iter().enumerate() {
        if positions.insert(leaf.as_slice(), position).is_some() {
            return;
        }
    }
    let Some(order) = targets
        .iter()
        .map(|(leaf, _)| positions.get(leaf.as_slice()).copied())
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let mut taken = std::mem::take(sources)
        .into_iter()
        .map(Some)
        .collect::<Vec<_>>();
    *sources = order
        .into_iter()
        .filter_map(|position| taken[position].take())
        .collect();
}

fn record_value_leaves(value: &RecordValue, partners: &NativeLeafPairs) -> NativeLeafPairs {
    let mut leaves = value
        .columns
        .iter()
        .map(|(member, column)| {
            let leaf = match column {
                RecordColumn::Array(array) => NativeEndpointLeaf::Column(*array),
                RecordColumn::Cell(array) => NativeEndpointLeaf::Cell(*array),
                RecordColumn::Leaf(leaf) => NativeEndpointLeaf::Module(leaf.clone()),
                RecordColumn::Native(value, leaf) => {
                    NativeEndpointLeaf::Value(*value, (**leaf).clone())
                }
            };
            (member.clone(), leaf)
        })
        .collect::<NativeLeafPairs>();
    leaves.sort_by_key(|(member, _)| {
        partners
            .iter()
            .position(|(partner, _)| partner == member)
            .unwrap_or(usize::MAX)
    });
    leaves
}

/// The descriptor column a module record leaf is, if it is one.
/// The column of a transfer leaf, and how many path steps below the member a
/// leaf of it sits: a member column of a record kept in leaves has a leaf per
/// cell.
fn column_leaf_array(leaf: &NativeEndpointLeaf) -> Option<(usize, usize)> {
    match leaf {
        NativeEndpointLeaf::Module(leaf) if !record_cell_leaf(leaf) => {
            leaf.array.as_ref().map(|array| (array.ir, 0))
        }
        NativeEndpointLeaf::Module(leaf) => {
            member_cell_column(leaf).map(|array| (array.ir, array.dims.len()))
        }
        NativeEndpointLeaf::Column(array) => Some((*array, 0)),
        _ => None,
    }
}

/// One leaf of a transfer endpoint.
#[derive(Clone)]
pub(in super::super) enum NativeEndpointLeaf {
    Value(usize, NativeLeaf),
    Module(Box<AggregateMemberInfo>),
    /// A container member's storage: a native value's companion or a
    /// module record member's own container (SIM-007).
    Container(usize),
    /// A fixed member array in the slot of a native value.
    Slot(usize, Box<NativeFixedLeaf>),
    /// A container member of a cell of a member array in the slot of a
    /// native value.
    Nested(usize, Box<NativeContainerLeaf>),
    /// A member array column of a record value.
    Column(usize),
    /// The one-cell column of a scalar member of a record value.
    Cell(usize),
}
