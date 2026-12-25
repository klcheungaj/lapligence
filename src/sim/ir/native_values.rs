//! Descriptor-backed native aggregate storage (SIM-003).
//!
//! Unpacked records and fixed arrays whose leaves include strings, chandles
//! or reals have no packed payload. Subroutine formals, results and locals of
//! such types hold one runtime `llg_value_t` described by a recursive type
//! from [`super::IrModel::native_types`]; leaves are addressed by item paths
//! through [`super::IrNativeAccessKind::ValueItem`]. These values are never
//! routed through `IrFixedValue`, whose element domain stays integral.
use super::*;

/// Deepest native type accepted, matching the runtime `LLG_VALUE_DESC_MAX_DEPTH`.
pub(in crate::sim) const LLG_MAX_NATIVE_TYPE_DEPTH: usize = 64;

/// Largest item count of one native aggregate or dense fixed-array level.
/// Item paths use `u32` indices and each item is one runtime `llg_value_t`.
pub(in crate::sim) const LLG_MAX_NATIVE_TYPE_ITEMS: u64 = 1 << 24;

/// Largest item count of one fixed-array level that stores its items on use
/// ([`fixed_cells`]): item paths use `u32` indices, and only the items
/// written have storage.
pub(in crate::sim) const LLG_MAX_NATIVE_CELLS_ITEMS: u64 = 1 << 32;

/// One descriptor-backed native value slot.
#[derive(Clone, Debug, PartialEq)]
pub struct IrNativeValue {
    /// Global name of persistent storage; diagnostic only for activations.
    pub(in crate::sim) c_name: String,
    /// Index into [`super::IrModel::native_types`].
    pub(in crate::sim) ty: usize,
    /// Lexical activation storage created by [`super::IrStmt::NativeValueDeclare`]
    /// or bound to a subroutine formal; otherwise model-lifetime storage.
    pub(in crate::sim) activation: bool,
    /// Companion containers of the queue, dynamic and associative members,
    /// in declaration order (SIM-007). Indices into
    /// [`super::IrModel::containers`] with this value's lifetime: the
    /// descriptor keeps a null container slot for each such member, and
    /// declarations, formals, calls and whole-value copies carry these
    /// containers with the value.
    pub(in crate::sim) companions: Vec<usize>,
    /// Instance property storage of class `.0`, field `.1` (SIM-011): one
    /// value per object, reached through the enclosing method's `this` or
    /// through `receiver`.
    pub(in crate::sim) class_field: Option<(usize, usize)>,
    /// The property selected through an explicit handle, re-read at each use
    /// (a plain handle read, as for [`super::IrContainer::receiver`]).
    pub(in crate::sim) receiver: Option<IrChandleExpr>,
    /// Some wait, event control, report or sensitivity in the model reads
    /// this model-lifetime value ([`super::IrDependency::NativeValue`]): the
    /// model keeps one contents marker beside it, which every store into the
    /// value toggles. A class record property publishes on its object's
    /// marker instead ([`super::IrNativeAccessKind::ClassRecord`]).
    pub(in crate::sim) marker: bool,
    /// A call binds a member of this subroutine record to a `ref` formal
    /// through a retained reference ([`super::IrElementRoot::Value`]), here
    /// or after the record passes whole to a `ref` formal: nothing else
    /// follows the record, so every store into it tells those references
    /// (`llg_native_ref_value_stored`), whose readers re-read their member.
    pub(in crate::sim) ref_rooted: bool,
}

impl IrNativeValue {
    pub fn c_name(&self) -> &str {
        &self.c_name
    }
    pub fn ty(&self) -> usize {
        self.ty
    }
    pub fn is_activation(&self) -> bool {
        self.activation
    }
}

const SHARED_NATIVE_CAPTURE_PREFIX: &str = "_llg_shared_native_";

/// Capture name of shared activation native value `index` (SIM-010).
pub(in crate::sim) fn shared_native_capture_name(index: usize) -> String {
    format!("{SHARED_NATIVE_CAPTURE_PREFIX}{index}")
}

/// The native value index that capture name `name` names, the inverse of
/// [`shared_native_capture_name`].
pub(in crate::sim) fn shared_native_capture_index(name: &str) -> Option<usize> {
    let index = name
        .strip_prefix(SHARED_NATIVE_CAPTURE_PREFIX)?
        .parse()
        .ok()?;
    (shared_native_capture_name(index) == name).then_some(index)
}

/// One scalar leaf value of a native record built at a call boundary.
#[derive(Clone, Debug, PartialEq)]
pub enum IrNativeLeafExpr {
    Packed(IrExpr),
    Real(IrExpr),
    String(IrStringExpr),
    Chandle(IrChandleExpr),
}

/// A leaf value and the item path it initializes.
#[derive(Clone, Debug, PartialEq)]
pub struct IrNativeLeafValue {
    pub(in crate::sim) items: Vec<u32>,
    pub(in crate::sim) value: IrNativeLeafExpr,
}

impl IrNativeLeafValue {
    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match &self.value {
            IrNativeLeafExpr::Packed(value) | IrNativeLeafExpr::Real(value) => visit(value),
            IrNativeLeafExpr::String(value) => value.expressions(visit),
            IrNativeLeafExpr::Chandle(value) => value.expressions(visit),
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match &mut self.value {
            IrNativeLeafExpr::Packed(value) | IrNativeLeafExpr::Real(value) => visit(value),
            IrNativeLeafExpr::String(value) => value.expressions_mut(visit),
            IrNativeLeafExpr::Chandle(value) => value.expressions_mut(visit),
        }
    }
}

/// Whether an opaque element kind is a plain identity class handle: a
/// pointer copied by identity with no reference count (SV 8.4).
pub(in crate::sim) fn is_class_handle_kind(kind: &str) -> bool {
    kind == "Class"
}

/// Number of runtime items directly below one aggregate or fixed-array level.
pub(in crate::sim) fn native_item_count(element: &IrContainerElement) -> Option<u64> {
    match element {
        IrContainerElement::Aggregate { members, .. } => u64::try_from(members.len()).ok(),
        IrContainerElement::FixedArray { dimensions, .. } => {
            dimensions.iter().try_fold(1u64, |count, (left, right)| {
                count.checked_mul(
                    i64::from(*left)
                        .abs_diff(i64::from(*right))
                        .checked_add(1)?,
                )
            })
        }
        _ => None,
    }
}

/// Whether a fixed-array level of a value stores its elements on use
/// (`LLG_VALUE_FIXED_CELLS`, `rt/container/value_cells.c`): more than
/// [`super::LLG_DENSE_FIXED_ARRAY_CELLS`] elements. Smaller arrays keep one
/// dense items array (`LLG_VALUE_FIXED_ARRAY`).
pub(in crate::sim) fn fixed_cells(level: &IrContainerElement) -> bool {
    matches!(level, IrContainerElement::FixedArray { .. })
        && native_item_count(level).is_none_or(fixed_cells_count)
}

/// Whether a fixed array of `count` elements nested in a value stores them
/// on use ([`fixed_cells`]).
pub(in crate::sim) fn fixed_cells_count(count: u64) -> bool {
    count > super::LLG_DENSE_FIXED_ARRAY_CELLS
}

/// Resolve an item path to its leaf type, if every step is in range.
pub(in crate::sim) fn native_leaf_type<'a>(
    root: &'a IrContainerElement,
    path: &[u32],
) -> Option<&'a IrContainerElement> {
    path.iter().try_fold(root, |level, index| match level {
        IrContainerElement::Aggregate { members, .. } => members
            .get(usize::try_from(*index).ok()?)
            .map(|member| member.element.as_ref()),
        IrContainerElement::FixedArray { element, .. } => {
            (u64::from(*index) < native_item_count(level)?).then_some(element.as_ref())
        }
        _ => None,
    })
}

/// Validate one native value type: an unpacked aggregate or fixed array whose
/// leaves are packed, real, string or chandle values, with nonempty levels,
/// representable nominal identities and bounded nesting and item counts.
pub(in crate::sim) fn validate_native_type(
    element: &IrContainerElement,
    path: IrPath<'_>,
) -> Result<(), IrValidationError> {
    // A whole queue or dynamic array is a native value only as a mailbox
    // message (SIM-017): a null slot plus one companion container.
    if !matches!(
        element,
        IrContainerElement::Aggregate { .. }
            | IrContainerElement::FixedArray { .. }
            | IrContainerElement::Container { .. }
    ) {
        return Err(IrValidationError::new(
            path,
            "native value type must be an unpacked aggregate, fixed array or resizable container",
        ));
    }
    validate_native_level(element, path, 0)
}

fn validate_native_level(
    element: &IrContainerElement,
    path: IrPath<'_>,
    depth: usize,
) -> Result<(), IrValidationError> {
    if depth >= LLG_MAX_NATIVE_TYPE_DEPTH {
        return Err(IrValidationError::new(
            path,
            format!("native value type nests deeper than {LLG_MAX_NATIVE_TYPE_DEPTH} levels"),
        ));
    }
    match element {
        IrContainerElement::Packed { width, .. } => {
            if *width == 0 || *width > crate::sim::emit_c::LLG_MAX_WIDTH {
                return Err(IrValidationError::new(
                    path,
                    "native packed leaf width is outside the packed value range",
                ));
            }
            Ok(())
        }
        IrContainerElement::Real { .. }
        | IrContainerElement::String
        | IrContainerElement::Chandle => Ok(()),
        // Class handles are identity leaves stored like chandles (SIM-007);
        // counted process handles have no plain-pointer leaf.
        IrContainerElement::Opaque { kind, .. } if is_class_handle_kind(kind) => Ok(()),
        IrContainerElement::Aggregate { type_id, members } => {
            if members.is_empty() {
                return Err(IrValidationError::new(
                    path,
                    "native aggregate has no members",
                ));
            }
            // The runtime reserves nominal identity zero; emission offsets by one.
            if type_id.checked_add(1).is_none() {
                return Err(IrValidationError::new(
                    path,
                    "native aggregate type identity is not representable",
                ));
            }
            if members.len() as u64 > LLG_MAX_NATIVE_TYPE_ITEMS {
                return Err(IrValidationError::new(
                    path,
                    "native aggregate has too many members",
                ));
            }
            for (index, member) in members.iter().enumerate() {
                validate_native_level(
                    &member.element,
                    format_args!("{path}.members[{index}]"),
                    depth + 1,
                )?;
            }
            Ok(())
        }
        IrContainerElement::FixedArray {
            dimensions,
            element: item,
        } => {
            if dimensions.is_empty() {
                return Err(IrValidationError::new(
                    path,
                    "native fixed array has no dimensions",
                ));
            }
            let count = native_item_count(element).ok_or_else(|| {
                IrValidationError::new(path, "native fixed-array item count overflows")
            })?;
            let limit = if fixed_cells_count(count) {
                LLG_MAX_NATIVE_CELLS_ITEMS
            } else {
                LLG_MAX_NATIVE_TYPE_ITEMS
            };
            if count > limit {
                return Err(IrValidationError::new(
                    path,
                    format!("native fixed array has {count} items; the limit is {limit}"),
                ));
            }
            validate_native_level(item, format_args!("{path}.element"), depth + 1)
        }
        // A queue, dynamic or associative member is a null slot; its
        // storage is a companion container of each value (SIM-007).
        IrContainerElement::Container { .. } => Ok(()),
        IrContainerElement::Union { .. }
        | IrContainerElement::Event
        | IrContainerElement::Opaque { .. } => Err(IrValidationError::new(
            path,
            "native value leaf kind has no descriptor-backed subroutine layout",
        )),
    }
}
