//! Dynamically sized unpacked container storage and operations.

use super::{IrChandleExpr, IrDelay, IrExpr, IrObjectType, IrStringExpr, IrValidationError};

/// Owned value shape used by a resizable container.
///
/// Packed values intentionally remain a distinct, inline `sv4_t` fast path.
/// Every other shape is described recursively so the C runtime can perform
/// clone, default, move, equality, and drop without borrowing frontend data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrContainerElement {
    Packed {
        width: u32,
        signed: bool,
        two_state: bool,
    },
    Real {
        shortreal: bool,
    },
    String,
    Chandle,
    Event,
    Aggregate {
        type_id: u64,
        members: Vec<IrContainerMember>,
    },
    /// Fixed untagged overlay. Members share one payload sized to the largest.
    Union {
        type_id: u64,
        members: Vec<IrContainerMember>,
    },
    FixedArray {
        dimensions: Vec<(i32, i32)>,
        element: Box<IrContainerElement>,
    },
    Container {
        type_id: u64,
        kind: Box<str>,
        /// The index type of a nested associative array.
        key: Option<IrAssocKey>,
        /// The bound of a nested queue: its maximum element count, as
        /// `IrContainerKind::Queue` has it.
        maximum_elements: Option<std::num::NonZeroU64>,
        element: Box<IrContainerElement>,
    },
    Opaque {
        type_id: u64,
        kind: String,
    },
}

/// `IrContainerElement::Container` kind of a nested queue; any other kind
/// without a key is a dynamic array.
pub const NESTED_QUEUE_KIND: &str = "Queue";

/// `IrContainerElement::Opaque` kind of a built-in `process` class handle.
pub const PROCESS_ELEMENT_KIND: &str = "Process";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrContainerMember {
    pub name: String,
    pub element: Box<IrContainerElement>,
}

impl IrContainerElement {
    /// Whether values of this shape can be streamed (SV 6.24.3): integral
    /// and string leaves, structs and fixed arrays of them, and dynamic
    /// arrays or queues of them. Associative arrays nested in a value,
    /// unions, reals and handles cannot.
    pub fn is_bit_stream(&self) -> bool {
        match self {
            Self::Packed { .. } | Self::String => true,
            Self::Aggregate { members, .. } => {
                members.iter().all(|member| member.element.is_bit_stream())
            }
            Self::FixedArray { element, .. } => element.is_bit_stream(),
            Self::Container { key, element, .. } => key.is_none() && element.is_bit_stream(),
            Self::Real { .. }
            | Self::Chandle
            | Self::Event
            | Self::Union { .. }
            | Self::Opaque { .. } => false,
        }
    }

    /// Exact payload width for fixed integral shapes, checked before frame allocation.
    pub fn fixed_packed_width(&self) -> Option<u32> {
        match self {
            Self::Packed { width, .. } => Some(*width),
            Self::Aggregate { members, .. } => members.iter().try_fold(0u32, |sum, member| {
                sum.checked_add(member.element.fixed_packed_width()?)
            }),
            Self::Union { members, .. } => members.iter().try_fold(0u32, |largest, member| {
                Some(largest.max(member.element.fixed_packed_width()?))
            }),
            Self::FixedArray {
                dimensions,
                element,
            } => {
                dimensions
                    .iter()
                    .try_fold(element.fixed_packed_width()?, |width, (left, right)| {
                        let count = i64::from(*left)
                            .abs_diff(i64::from(*right))
                            .checked_add(1)?;
                        u32::try_from(u64::from(width).checked_mul(count)?).ok()
                    })
            }
            _ => None,
        }
    }

    pub fn packed(&self) -> Option<(u32, bool, bool)> {
        match self {
            Self::Packed {
                width,
                signed,
                two_state,
            } => Some((*width, *signed, *two_state)),
            _ => None,
        }
    }

    pub fn width(&self) -> u32 {
        self.packed().map(|(width, _, _)| width).unwrap_or(0)
    }

    pub fn signed(&self) -> bool {
        self.packed().map(|(_, signed, _)| signed).unwrap_or(false)
    }

    pub fn two_state(&self) -> bool {
        self.packed()
            .map(|(_, _, two_state)| two_state)
            .unwrap_or(false)
    }

    /// The kind of a lexical container holding the storage of a nested
    /// container of this type: what `IrContainerStmt::BindElement` aliases.
    pub fn nested_kind(&self) -> Option<IrContainerKind> {
        let Self::Container {
            kind,
            key,
            maximum_elements,
            ..
        } = self
        else {
            return None;
        };
        Some(match key {
            Some(key) => IrContainerKind::Associative { key: key.clone() },
            None if **kind == *NESTED_QUEUE_KIND => IrContainerKind::Queue {
                maximum_elements: maximum_elements.map(std::num::NonZeroU64::get),
            },
            None => IrContainerKind::Dynamic,
        })
    }

    pub fn is_packed(&self) -> bool {
        matches!(self, Self::Packed { .. })
    }

    pub fn is_real(&self) -> bool {
        matches!(self, Self::Real { .. })
    }

    pub fn is_string(&self) -> bool {
        matches!(self, Self::String)
    }

    pub fn is_chandle(&self) -> bool {
        matches!(self, Self::Chandle)
    }

    pub fn is_event(&self) -> bool {
        matches!(self, Self::Event)
    }

    /// Handles lowered as ordinary chandle-typed expressions: chandles and
    /// class-like object handles (class, semaphore, mailbox, virtual
    /// interface). Events keep their own handle lowering.
    pub fn is_object_handle(&self) -> bool {
        match self {
            Self::Chandle => true,
            Self::Opaque { kind, .. } => kind != PROCESS_ELEMENT_KIND,
            _ => false,
        }
    }

    /// `process` handles: identities that keep a reference count.
    pub fn is_process(&self) -> bool {
        matches!(self, Self::Opaque { kind, .. } if kind == PROCESS_ELEMENT_KIND)
    }

    /// Elements stored as one pointer-sized identity: borrowed chandles,
    /// event synchronization objects and class-like object handles. Copies
    /// share the referenced object (SV 6.17, 8.4); none is deep-copied.
    pub fn is_handle(&self) -> bool {
        matches!(self, Self::Chandle | Self::Event | Self::Opaque { .. })
    }

    /// Whether a whole-container or range copy may take `source`'s elements:
    /// compatible elements, or class handles of different classes. Codegen
    /// emits the latter only for an array of derived-class handles assigned
    /// to an array of base-class handles, which the frontend checked
    /// (decision UVB-D1); a class handle is the object's identity whatever
    /// the class of the variable holding it, so the copy keeps each handle.
    pub fn copies_from(&self, source: &Self) -> bool {
        let class_handle =
            |element: &Self| matches!(element, Self::Opaque { kind, .. } if kind == "Class");
        self.compatible_with(source) || (class_handle(self) && class_handle(source))
    }

    /// Type equivalence of element types (SV 6.22.2): a nested queue,
    /// dynamic or associative array is equivalent to one of the same kind and
    /// index type with an equivalent element, wherever either type is
    /// declared and whatever a queue's bound (e); a fixed array to one of
    /// equal size in each dimension with an equivalent element (d); records,
    /// unions and handles only to their own type (a, b); packed values by
    /// width, signedness and state (c).
    pub fn equivalent_to(&self, other: &Self) -> bool {
        self.equivalent_with(other, false)
    }

    /// [`Self::equivalent_to`] with equal bounds of nested queues: the two
    /// share one runtime storage layout.
    pub fn same_storage_as(&self, other: &Self) -> bool {
        self.equivalent_with(other, true)
    }

    fn equivalent_with(&self, other: &Self, bounds: bool) -> bool {
        match (self, other) {
            (
                Self::FixedArray {
                    dimensions: left_dims,
                    element: left,
                },
                Self::FixedArray {
                    dimensions: right_dims,
                    element: right,
                },
            ) => {
                let size = |(msb, lsb): &(i32, i32)| msb.abs_diff(*lsb);
                left_dims.len() == right_dims.len()
                    && left_dims.iter().map(size).eq(right_dims.iter().map(size))
                    && left.equivalent_with(right, bounds)
            }
            (
                Self::Container {
                    kind: left_kind,
                    key: left_key,
                    maximum_elements: left_maximum,
                    element: left,
                    ..
                },
                Self::Container {
                    kind: right_kind,
                    key: right_key,
                    maximum_elements: right_maximum,
                    element: right,
                    ..
                },
            ) => {
                left_kind == right_kind
                    && left_key == right_key
                    && (!bounds || left_maximum == right_maximum)
                    && left.equivalent_with(right, bounds)
            }
            _ => self == other,
        }
    }

    /// Assignment compatibility for container element values. Integral
    /// packed values use the normal assignment conversion at the runtime;
    /// nominal recursive values retain their frontend type identity.
    pub fn compatible_with(&self, source: &Self) -> bool {
        match (self, source) {
            (Self::Packed { .. }, Self::Packed { .. })
            | (Self::Real { .. }, Self::Real { .. })
            | (Self::String, Self::String)
            | (Self::Chandle, Self::Chandle)
            | (Self::Event, Self::Event) => true,
            (Self::Aggregate { type_id: dst, .. }, Self::Aggregate { type_id: src, .. })
            | (Self::Union { type_id: dst, .. }, Self::Union { type_id: src, .. }) => dst == src,
            (
                Self::FixedArray {
                    dimensions: dst_dims,
                    element: dst,
                },
                Self::FixedArray {
                    dimensions: src_dims,
                    element: src,
                },
            ) => dst_dims == src_dims && dst.compatible_with(src),
            (
                Self::Container {
                    type_id: dst_id,
                    kind: dst_kind,
                    key: dst_key,
                    element: dst,
                    ..
                },
                Self::Container {
                    type_id: src_id,
                    kind: src_kind,
                    key: src_key,
                    element: src,
                    ..
                },
            ) => {
                (dst_id == src_id || (dst_kind == src_kind && dst.compatible_with(src)))
                    && dst_key == src_key
                    && dst.compatible_with(src)
            }
            (
                Self::Opaque {
                    type_id: dst_id,
                    kind: dst_kind,
                },
                Self::Opaque {
                    type_id: src_id,
                    kind: src_kind,
                },
            ) => dst_id == src_id && dst_kind == src_kind,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrAssocKey {
    Wildcard,
    Integral {
        width: u32,
        signed: bool,
        two_state: bool,
    },
    String,
    /// A class handle (7.8.3) or a chandle (6.14). Selecting with one uses
    /// the integral forms: the key value is the handle as an unsigned 64-bit
    /// two-state value
    /// ([`IrObjectQuery::ClassKey`](super::IrObjectQuery::ClassKey)). The
    /// runtime orders class handles (`object`) by the creation serial of each
    /// object and chandles, whose order the LRM leaves open, by value.
    Handle {
        object: bool,
    },
}

/// Width of the packed form of a handle key.
pub const CLASS_KEY_WIDTH: u32 = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrContainerKind {
    Dynamic,
    Queue { maximum_elements: Option<u64> },
    Associative { key: IrAssocKey },
}

#[derive(Clone, Debug, PartialEq)]
pub struct IrContainer {
    pub c_name: String,
    pub element: IrContainerElement,
    pub kind: IrContainerKind,
    /// Fixed-size views (currently virtual-interface arrays) use the generic
    /// container runtime so their handle elements can be selected uniformly.
    /// The main initializer allocates this many null/default elements before
    /// any process can assign or read one.
    pub initial_size: Option<u64>,
    /// Per-activation subroutine storage: a formal, result, automatic local
    /// or call temporary. It is created by [`IrContainerStmt::Declare`] (or
    /// bound to a container formal), owned by the enclosing lexical value
    /// scope and has no model-global declaration or change dependencies.
    pub activation: bool,
    /// Instance property storage of class `.0`, field `.1`: one container
    /// per object, reached through the receiver of the enclosing method.
    pub class_field: Option<(usize, usize)>,
    /// The property's container selected through an explicit handle
    /// (`h.q`, SIM-011): an alias of the object's storage, evaluated at each
    /// use, instead of the enclosing method's `this`. Only side-effect-free
    /// handle reads (see [`IrChandleExpr::is_plain_receiver`]) qualify.
    pub receiver: Option<IrChandleExpr>,
}

impl IrContainer {
    /// Whether this container is one model-global variable with change
    /// dependencies (neither activation nor per-object storage).
    pub fn is_global_storage(&self) -> bool {
        !self.activation && self.class_field.is_none()
    }

    /// Whether `other` is the same container kind (queue bounds aside) with
    /// the same associative key.
    fn same_kind(&self, other: &Self) -> bool {
        match (&self.kind, &other.kind) {
            (IrContainerKind::Dynamic, IrContainerKind::Dynamic)
            | (IrContainerKind::Queue { .. }, IrContainerKind::Queue { .. }) => true,
            (
                IrContainerKind::Associative { key: left },
                IrContainerKind::Associative { key: right },
            ) => left == right,
            _ => false,
        }
    }

    /// Whether `other` uses the same runtime storage type: the same container
    /// kind (queue bounds aside), associative key and an element of the same
    /// storage ([`IrContainerElement::same_storage_as`]).
    pub fn same_storage_type(&self, other: &Self) -> bool {
        self.same_kind(other) && self.element.same_storage_as(&other.element)
    }

    /// Whether `other` has an equivalent type (SV 6.22.2), apart from the
    /// bound of a queue ([`IrContainerElement::equivalent_to`]).
    pub fn equivalent_type(&self, other: &Self) -> bool {
        self.same_kind(other) && self.element.equivalent_to(&other.element)
    }

    /// Whether `==` compares the two whole containers (SV 7.6, 11.4.5).
    pub(in crate::sim) fn comparable_with(&self, other: &Self) -> bool {
        self.same_kind(other)
            && self.element.is_packed() == other.element.is_packed()
            && self.element.compatible_with(&other.element)
    }
}

/// One bound of a queue slice. `$` is kept distinct from an ordinary
/// expression because it denotes the current queue end at evaluation time.
#[derive(Clone, Debug, PartialEq)]
pub enum IrQueueBound {
    Value(IrExpr),
    Unbounded,
}

/// A queue-valued source used by whole-queue assignment. Sources remain views
/// until emission so overlapping slices are materialized by the runtime before
/// replacing the destination.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum IrQueueSource {
    Whole(usize),
    Slice {
        container: usize,
        left: IrQueueBound,
        right: IrQueueBound,
    },
}

/// A runtime selector attached to a streaming concatenation operand.  The
/// selector expressions are evaluated by the generated expression/call site
/// exactly once; the runtime then derives the requested logical index range.
#[derive(Clone, Debug, PartialEq)]
pub enum IrStreamSelector {
    /// A single unpacked-array element (`with [index]`).
    Index(IrExpr),
    /// An explicit unpacked-array range (`with [left:right]`).
    Range { left: IrExpr, right: IrExpr },
    /// An indexed range (`with [base +: width]` / `with [base -: width]`).
    Indexed {
        base: IrExpr,
        width: IrExpr,
        negative: bool,
    },
}

/// One operand of a runtime-sized bit stream, in stream order (SV 11.4.14.1).
#[derive(Clone, Debug, PartialEq)]
pub enum IrStreamSegment {
    /// A packed value; a runtime-sized stream value carries its own width.
    Packed(IrExpr),
    /// The packed elements of a dynamic array or queue in index order, or of
    /// a `with` selection whose indices past the end stream the element
    /// default (SV 11.4.14.4); or an associative array's values in index
    /// order (no selector).
    Container {
        container: usize,
        selector: Option<IrStreamSelector>,
    },
    /// The bytes of a string, index 0 leftmost (SV 6.24.3).
    String(IrStringExpr),
    /// Every element of a packed-element fixed unpacked model array, in
    /// declaration (storage) order: the order of a one-index `foreach`.
    FixedArray(usize),
    /// A nested streaming concatenation.
    Nested(Box<IrBitStream>),
}

/// A runtime-sized bit stream (SV 6.24.3, 11.4.14) that is never limited by
/// the packed value width: the segments are concatenated, reordered by the
/// pack operator (`slice`, `direction`), and, for a whole unpack into one
/// resizable destination, by the target operator (`unpack`), which reorders
/// the consumed source exactly as a pack would (SV 11.4.14.3).
#[derive(Clone, Debug, PartialEq)]
pub struct IrBitStream {
    pub segments: Vec<IrStreamSegment>,
    pub slice: u32,
    pub direction: super::IrStreamDirection,
    pub unpack: Option<(u32, super::IrStreamDirection)>,
}

impl IrBitStream {
    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        string_return: Option<bool>,
    ) -> Result<(), IrValidationError> {
        if self.slice == 0 || self.unpack.is_some_and(|(slice, _)| slice == 0) {
            return Err(IrValidationError::new(
                "container",
                "bit stream slice size must be positive",
            ));
        }
        for segment in &self.segments {
            match segment {
                IrStreamSegment::Packed(value) => {
                    if value.is_real() || value.fill.is_some() {
                        return Err(IrValidationError::new(
                            "container",
                            "bit stream packed segment must be integral",
                        ));
                    }
                }
                IrStreamSegment::Container {
                    container,
                    selector,
                } => {
                    let container = container_kind(model, *container, None)?;
                    let associative = matches!(container.kind, IrContainerKind::Associative { .. });
                    let element = container.element.is_packed()
                        || (!associative && container.element.is_bit_stream());
                    if !element || (associative && selector.is_some()) {
                        return Err(IrValidationError::new(
                            "container",
                            "bit stream container segment requires packed elements",
                        ));
                    }
                    if let Some(selector) = selector {
                        validate_stream_selector(selector)?;
                    }
                }
                IrStreamSegment::String(value) => value.validate(model, string_return)?,
                IrStreamSegment::FixedArray(array) => {
                    if model
                        .arrays
                        .get(*array)
                        .is_none_or(|array| array.real || array.elem_width == 0)
                    {
                        return Err(IrValidationError::new(
                            "container",
                            "bit stream fixed-array segment requires packed elements",
                        ));
                    }
                }
                IrStreamSegment::Nested(stream) => {
                    if stream.unpack.is_some() {
                        return Err(IrValidationError::new(
                            "container",
                            "nested bit stream cannot unpack",
                        ));
                    }
                    stream.validate(model, string_return)?;
                }
            }
        }
        Ok(())
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        for segment in &self.segments {
            match segment {
                IrStreamSegment::Packed(value) => visit(value),
                IrStreamSegment::Container {
                    selector: Some(selector),
                    ..
                } => stream_selector_expressions(selector, visit),
                IrStreamSegment::Container { selector: None, .. } => {}
                IrStreamSegment::String(value) => value.expressions(visit),
                IrStreamSegment::FixedArray(_) => {}
                IrStreamSegment::Nested(stream) => stream.expressions(visit),
            }
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        for segment in &mut self.segments {
            match segment {
                IrStreamSegment::Packed(value) => visit(value),
                IrStreamSegment::Container {
                    selector: Some(selector),
                    ..
                } => stream_selector_expressions_mut(selector, visit),
                IrStreamSegment::Container { selector: None, .. } => {}
                IrStreamSegment::String(value) => value.expressions_mut(visit),
                IrStreamSegment::FixedArray(_) => {}
                IrStreamSegment::Nested(stream) => stream.expressions_mut(visit),
            }
        }
    }
}

/// Container expressions return packed element values or packed method status.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum IrContainerExpr {
    /// Stream packed elements from a dynamic array or queue in logical index
    /// order.  A runtime selector is optional; the resulting packed width is
    /// dynamic and is represented by the enclosing expression's capacity
    /// width.
    Stream {
        container: usize,
        slice: u32,
        direction: super::IrStreamDirection,
        selector: Option<IrStreamSelector>,
    },
    /// A runtime-sized bit stream materialized as one packed value whose
    /// runtime width is its length; the expression records `LLG_MAX_WIDTH`.
    BitStream(Box<IrBitStream>),
    Size(usize),
    Reduce {
        container: usize,
        operation: IrContainerReduction,
    },
    /// Reduction over the value produced by a typed iterator expression.
    /// `result_*` is the self-determined type of that expression, which may
    /// differ from the source element width.
    ReduceWith {
        container: usize,
        operation: IrContainerReduction,
        callback: String,
        result_width: u32,
        result_signed: bool,
        result_two_state: bool,
    },
    Get {
        container: usize,
        index: Box<IrExpr>,
    },
    /// Real-valued element read from a generic dynamic array.
    GetReal {
        container: usize,
        index: Box<IrExpr>,
    },
    GetNested {
        container: usize,
        indices: Vec<IrExpr>,
    },
    GetNestedReal {
        container: usize,
        indices: Vec<IrExpr>,
    },
    /// `size()` of a nested container element selected by integral
    /// indices; a missing element has size 0.
    NestedSize {
        container: usize,
        indices: Vec<IrExpr>,
    },
    /// `size()` of the container nested in the element of string key `key`;
    /// a missing element has size 0.
    NestedSizeString {
        container: usize,
        key: IrStringExpr,
    },
    GetString {
        container: usize,
        key: IrStringExpr,
    },
    GetStringReal {
        container: usize,
        key: IrStringExpr,
    },
    Exists {
        container: usize,
        key: Box<IrExpr>,
    },
    ExistsString {
        container: usize,
        key: IrStringExpr,
    },
    AssocTraverse {
        container: usize,
        direction: IrAssocTraversal,
        /// Complete C `sv4_t*` address, like [`super::IrLhs::WholeRef`].
        key_address: String,
        key_signal: Option<usize>,
        key_width: u32,
        key_signed: bool,
        key_two_state: bool,
    },
    AssocTraverseString {
        container: usize,
        direction: IrAssocTraversal,
        key_object: usize,
    },
    /// String-key traversal using an automatic native-string local rather
    /// than model-global object storage.
    AssocTraverseStringLocal {
        container: usize,
        direction: IrAssocTraversal,
        key_name: String,
    },
    QueueFront(usize),
    QueueBack(usize),
    QueuePopFront(usize),
    QueuePopBack(usize),
    /// Whole-array `==`/`!=` (or, with `case`, `===`/`!==`) of two dynamic
    /// arrays or two queues of one element type, including fixed-array
    /// views (SV 7.6, 11.4.5). Elements compare in index order; different
    /// sizes are unequal; the result is one unsigned bit.
    Equal {
        left: usize,
        right: usize,
        case: bool,
        negate: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrAssocTraversal {
    First,
    Last,
    Next,
    Prev,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrContainerReduction {
    Sum,
    Product,
    BitAnd,
    BitOr,
    BitXor,
}

/// Array manipulation methods whose packed-element runtime implementation is
/// shared by dynamic arrays, queues, and supported associative arrays. Methods
/// returning a queue are represented by [`IrContainerStmt::MethodAssign`];
/// in-place methods use [`IrContainerStmt::Method`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrContainerMethod {
    Find,
    FindIndex,
    FindFirst,
    FindFirstIndex,
    FindLast,
    FindLastIndex,
    Min,
    Max,
    Unique,
    UniqueIndex,
    Sort,
    RSort,
    Reverse,
    Shuffle,
}

/// The capture name that stands for shared activation container `index`
/// (a `StorageKind::Container` capture reads it as a `LocalRead`).
pub(in crate::sim) fn shared_container_capture_name(index: usize) -> String {
    format!("_llg_shared_container_{index}")
}

/// The name under which a caller-scope feed's capture names activation
/// fixed array `index` ([`super::StorageKind::Array`]).
pub(in crate::sim) fn fixed_array_capture_name(index: usize) -> String {
    format!("{FIXED_ARRAY_CAPTURE_PREFIX}{index}")
}

const FIXED_ARRAY_CAPTURE_PREFIX: &str = "_llg_array_";

/// The fixed array index that capture name `name` names, the inverse of
/// [`fixed_array_capture_name`].
pub(in crate::sim) fn fixed_array_capture_index(name: &str) -> Option<usize> {
    let index = name
        .strip_prefix(FIXED_ARRAY_CAPTURE_PREFIX)?
        .parse()
        .ok()?;
    (fixed_array_capture_name(index) == name).then_some(index)
}

#[derive(Clone, Debug, PartialEq)]
pub enum IrContainerStmt {
    /// Create one empty activation container ([`IrContainer::activation`])
    /// owned by the enclosing lexical value scope.
    Declare(usize),
    /// Like [`IrContainerStmt::Declare`], but the container lives in a shared
    /// reference-counted activation frame that fork branches alias
    /// (SIM-010), so it lives until the declaring scope and every branch
    /// using it are done.
    SharedDeclare(usize),
    /// Unstream a packed value into a packed-element dynamic array or queue.
    /// Selector expressions are retained so the runtime can resize the target
    /// and update the requested logical elements after evaluating them once.
    StreamAssign {
        container: usize,
        source: IrExpr,
        slice: u32,
        direction: super::IrStreamDirection,
        selector: Option<IrStreamSelector>,
    },
    /// Replace a packed-element dynamic array or queue with the elements of
    /// a runtime-sized bit stream. `exact` (a bit-stream cast) requires whole
    /// elements; otherwise, an assignment or a whole unpack, the stream is
    /// left-aligned and the last element zero-filled (SV 6.24.3, 11.4.14,
    /// 11.4.14.4).
    BitStreamAssign {
        container: usize,
        stream: IrBitStream,
        exact: bool,
    },
    DynamicNew {
        container: usize,
        size: IrExpr,
        initializer: Option<usize>,
    },
    Copy {
        dst: usize,
        src: usize,
    },
    /// Nonblocking write to persistent descriptor-backed array storage: the
    /// whole of `src` (`dst_start` absent), or `count` source elements from
    /// `src_start` written from storage position `dst_start`. Source
    /// elements, the destination position and the delay are captured at
    /// issue; the write commits in the NBA region `delay` ticks later
    /// (now when absent, SV 10.4.2).
    Nonblocking {
        target: usize,
        dst_start: Option<IrExpr>,
        src: usize,
        src_start: IrExpr,
        count: u64,
        delay: Option<IrDelay>,
    },
    /// Nonblocking replacement of a whole container with a copy of `src`
    /// taken at issue: of persistent `target`, or of the item an enclosing
    /// [`Self::NbaLocate`] names when `target` is absent (SV 10.4.2).
    ContainerNonblocking {
        target: Option<usize>,
        src: usize,
        delay: Option<IrDelay>,
    },
    /// Until [`Self::NbaHoldClose`], nonblocking writes build their updates
    /// at issue, with their values and selectors, into the
    /// [`IrChandleExpr::NbaHold`] `.0` instead of queueing them.
    NbaHoldOpen(IrChandleExpr),
    NbaHoldClose,
    /// Until [`Self::NbaBindClose`], the updates nonblocking writes queue in
    /// this time slot end with the issuing process (decision S09-D8).
    NbaBindOpen,
    NbaBindClose,
    /// Queue the updates of hold `held`, `delay` ticks later than they were
    /// issued, and end the hold (SV 9.4.5, 10.4.2).
    NbaHoldRelease {
        held: IrChandleExpr,
        delay: Option<IrDelay>,
    },
    /// The next nonblocking write, up to [`Self::NbaLocateEnd`], targets item
    /// `items` of `root`: the element position is fixed here and the item is
    /// found again at commit, so a whole-value write in between cannot leave
    /// the write behind. The write itself names a read access to that item,
    /// which only gives it a type. `selects` compute the items a run-time
    /// index fixes at issue; one out of range or unknown writes nothing.
    NbaLocate {
        root: IrValueItemRoot,
        items: Vec<u32>,
        selects: Vec<IrItemSelect>,
    },
    NbaLocateEnd,
    /// Ambiguous-predicate conditional merge of two containers of `dst`'s
    /// kind and element type into `dst` (SV 11.4.11): elements merge leaf by
    /// leaf; known-equal leaves survive, others take their
    /// default-uninitialized value. Dynamic arrays and queues merge position
    /// by position to the larger size and associative arrays to the union of
    /// their keys; an element only one operand has merges with the element
    /// default.
    Merge {
        dst: usize,
        left: usize,
        right: usize,
    },
    /// Copy `count` elements between fixed-array views of record, string or
    /// handle elements, or of packed cells (rows of a multidimensional class
    /// property): a slice read (`dst_start` zero) or a slice write.
    /// Starts are signed storage positions evaluated once; out-of-range
    /// source elements read their default and out-of-range destinations
    /// are not written (SV 7.4.6). Sources are snapshotted before writes.
    CopyRange {
        dst: usize,
        dst_start: IrExpr,
        src: usize,
        src_start: IrExpr,
        count: u64,
    },
    /// Assign a queue-valued locator/min/max/unique method result. The source
    /// is evaluated before replacing the destination, so aliasing a
    /// destination with its receiver remains well-defined.
    MethodAssign {
        dst: usize,
        src: usize,
        method: IrContainerMethod,
        callback: Option<String>,
    },
    /// Replace queue `dst` with the elements of `src` (or, with `keys`, their
    /// indices: positions of a dynamic array or queue, keys of an associative
    /// array) at the ordinal positions held in the packed queue `positions`,
    /// in that order (SIM-019). The positions were recorded by a generated
    /// loop that evaluated the method's `with` expression once per element;
    /// positions the receiver no longer holds are skipped.
    Gather {
        dst: usize,
        src: usize,
        positions: usize,
        keys: bool,
    },
    /// Replace the packed position queue `positions` with the ascending
    /// positions of the first element of each distinct key in the parallel
    /// key queue `keys` (packed, real or string), for `unique`.
    UniquePositions {
        positions: usize,
        keys: usize,
    },
    /// Stable sort (or, `descending`, rsort) of a dynamic array or queue by
    /// the parallel key queue `keys` (packed, real or string), computed in
    /// index order before the call (SV 7.12.2).
    SortByKeys {
        container: usize,
        keys: usize,
        descending: bool,
    },
    /// Mutate a dynamic array or queue in place (sort/rsort/reverse/shuffle).
    Method {
        container: usize,
        method: IrContainerMethod,
        callback: Option<String>,
    },
    AssignValues {
        container: usize,
        values: Vec<IrExpr>,
    },
    /// Write `values` to the packed dynamic array `container` at the
    /// consecutive storage positions from `start` (a row of a
    /// multidimensional class property written from a fixed-array value).
    /// `start` is evaluated once; an X/Z or negative start writes nothing,
    /// as do positions past the end (SV 7.4.6). Every value is evaluated
    /// before the first write.
    SetRange {
        container: usize,
        start: IrExpr,
        values: Vec<IrExpr>,
    },
    QueueAssign {
        container: usize,
        sources: Vec<IrQueueSource>,
    },
    AssignRealValues {
        container: usize,
        values: Vec<IrExpr>,
    },
    AssignStringValues {
        container: usize,
        values: Vec<IrStringExpr>,
    },
    AssignChandleValues {
        container: usize,
        values: Vec<IrChandleExpr>,
    },
    Delete(usize),
    Set {
        container: usize,
        index: IrExpr,
        value: IrExpr,
    },
    SetReal {
        container: usize,
        index: IrExpr,
        value: IrExpr,
    },
    SetStringValue {
        container: usize,
        index: IrExpr,
        value: IrStringExpr,
    },
    SetChandleValue {
        container: usize,
        index: IrExpr,
        value: IrChandleExpr,
    },
    SetNested {
        container: usize,
        indices: Vec<IrExpr>,
        value: IrExpr,
    },
    SetNestedReal {
        container: usize,
        indices: Vec<IrExpr>,
        value: IrExpr,
    },
    SetNestedString {
        container: usize,
        indices: Vec<IrExpr>,
        value: IrStringExpr,
    },
    SetNestedChandle {
        container: usize,
        indices: Vec<IrExpr>,
        value: IrChandleExpr,
    },
    /// Make the nested element at `indices` exist: a missing associative
    /// entry is created and a position one past the end of a level appends
    /// an element with its initial value. Lowering emits it only after a
    /// bounds check of every level (a checked `$cast`, decision S11-D5).
    ExtendNested {
        container: usize,
        indices: Vec<IrExpr>,
    },
    SetContainer {
        container: usize,
        indices: Vec<IrExpr>,
        source: usize,
    },
    /// Set the value returned for a missing associative-array key without
    /// creating an entry.  The default is separate from the array's entries,
    /// so `exists`/`num` remain unchanged.
    SetDefault {
        container: usize,
        value: IrExpr,
    },
    SetDefaultString {
        container: usize,
        value: IrStringExpr,
    },
    SetDefaultChandle {
        container: usize,
        value: IrChandleExpr,
    },
    /// Restore the element-type default used for missing associative keys.
    ResetDefault(usize),
    /// Give associative array `dst` the default of `src` (set or not)
    /// without touching either's entries.
    CopyDefault {
        dst: usize,
        src: usize,
    },
    SetString {
        container: usize,
        key: IrStringExpr,
        value: IrExpr,
    },
    SetStringReal {
        container: usize,
        key: IrStringExpr,
        value: IrExpr,
    },
    SetStringString {
        container: usize,
        key: IrStringExpr,
        value: IrStringExpr,
    },
    SetStringChandle {
        container: usize,
        key: IrStringExpr,
        value: IrChandleExpr,
    },
    QueuePushFront {
        container: usize,
        value: IrExpr,
    },
    QueuePushBack {
        container: usize,
        value: IrExpr,
    },
    QueuePushFrontString {
        container: usize,
        value: IrStringExpr,
    },
    QueuePushBackString {
        container: usize,
        value: IrStringExpr,
    },
    QueuePushFrontChandle {
        container: usize,
        value: IrChandleExpr,
    },
    QueuePushBackChandle {
        container: usize,
        value: IrChandleExpr,
    },
    QueuePushFrontContainer {
        container: usize,
        source: usize,
    },
    QueuePushBackContainer {
        container: usize,
        source: usize,
    },
    QueueInsert {
        container: usize,
        index: IrExpr,
        value: IrExpr,
    },
    QueueInsertString {
        container: usize,
        index: IrExpr,
        value: IrStringExpr,
    },
    QueueInsertChandle {
        container: usize,
        index: IrExpr,
        value: IrChandleExpr,
    },
    QueueInsertContainer {
        container: usize,
        index: IrExpr,
        source: usize,
    },
    DeleteIndex {
        container: usize,
        index: IrExpr,
    },
    DeleteString {
        container: usize,
        key: IrStringExpr,
    },
    /// Copy a whole record/fixed-array element from a native value root of
    /// the element's type into `slot` (SV 7.5-7.10 value semantics; the root
    /// stays unchanged). Reachable slots: an element, push or insert.
    SetValue {
        container: usize,
        slot: IrValueSlot,
        value: usize,
    },
    /// Write the leaves of one record element of a dynamic array in place
    /// from sources of the element's type: only a leaf that differs changes,
    /// and the element publishes once when any did. Items name every leaf.
    SetElementItems {
        container: usize,
        slot: IrValueSlot,
        items: Vec<IrElementItem>,
    },
    /// Copy an element (or the Table 7-1 default for a missing one) into a
    /// native value root; pop slots also remove it.
    GetValue {
        container: usize,
        slot: IrValueSlot,
        value: usize,
    },
    /// Replace `container` with the queue, dynamic-array or associative
    /// member at item path `items` of the native value `root` (SIM-007). A
    /// record element of container storage keeps such a member as a nested
    /// array in its value; a native record keeps it in a companion container, so a
    /// whole-element read moves it into the temporary's companion. The root
    /// is never a container element: a statement naming a member of an
    /// element binds it in place (`BindElement`).
    ValueItemToContainer {
        root: IrValueItemRoot,
        items: Vec<u32>,
        container: usize,
    },
    /// Store the cells of descriptor or real `array` from storage position
    /// `origin` (a row or slice; 0 for the whole array) in the fixed-array
    /// item at `items` of `root`, one per item cell, element for element;
    /// the source never grows code.
    FixedToValueItem {
        array: usize,
        origin: u64,
        root: IrValueItemRoot,
        items: Vec<u32>,
    },
    /// Assign every cell of real `array`, in one statement for any size: from
    /// another real column, or from the fixed-array item at `items` of `root`.
    RealColumnAssign {
        array: usize,
        source: Option<usize>,
        root: Option<IrValueItemRoot>,
        items: Vec<u32>,
        nba: bool,
    },
    /// Replace the queue, dynamic-array or associative member slot at
    /// `items` of the native value `root` with a deep copy of `container`, before a
    /// whole-element write stores that value (SIM-007). The root is never a
    /// container element.
    ContainerToValueItem {
        container: usize,
        root: IrValueItemRoot,
        items: Vec<u32>,
    },
    /// Declare lexical `container` as an alias of the queue or array nested in the element
    /// `root` locates (or the member at item path `items`): no copy, and changes apply in
    /// place. The alias pins the array, so it stays valid if the element is deleted or
    /// replaced while the statement runs; a read locator of a missing element binds an
    /// empty array. A `live` alias (an array an element of container storage holds whole or
    /// as a member, bound to a task's `ref` formal) also forwards its changes to the waiters
    /// of that container while bound, since the task may suspend.
    BindElement {
        root: IrValueItemRoot,
        items: Vec<u32>,
        container: usize,
        live: bool,
    },
    /// Publish a change of `container` made through an alias of one of its
    /// nested elements.
    TouchContents(usize),
    /// Publish a change of native value `value` made through `container`, an
    /// alias of an array nested in one of its items (a queue member of a
    /// cell of a member array the value holds in one item): the store is the
    /// value's, as a store into one of its leaves is, and the mirrors of the
    /// array (`IrRefCompanion::Mirror`) copy it again.
    TouchValue {
        value: usize,
        container: usize,
    },
}

/// A position of an item path that run-time indices select in a fixed array.
#[derive(Clone, Debug, PartialEq)]
pub struct IrItemSelect {
    /// Position in the item path.
    pub(in crate::sim) slot: usize,
    /// One index per dimension of the array.
    pub(in crate::sim) indices: Vec<IrExpr>,
    pub(in crate::sim) dimensions: Vec<(i32, i32)>,
}

/// The value whose item a record container member transfer addresses.
#[derive(Clone, Debug, PartialEq)]
pub enum IrValueItemRoot {
    /// A native value root.
    Value(usize),
    /// A record element of container storage, located by an
    /// [`super::IrChandleExpr::ContainerElement`] evaluated at the transfer;
    /// a write locator publishes the container change afterwards.
    Element(super::IrChandleExpr),
    /// The default element value of associative container `0`, which a
    /// missing key reads once a pattern's `default:` set it (SV 7.9.11). It
    /// is set when located, so a nested element alias
    /// ([`IrContainerStmt::BindElement`]) builds it in place; no other
    /// statement takes it.
    AssocDefault(usize),
}

impl IrValueItemRoot {
    /// Check that `items` names a fixed array of `total` items.
    pub(in crate::sim) fn fixed_item(
        &self,
        model: &super::CheckedModel<'_>,
        items: &[u32],
        total: u64,
        string_return: Option<bool>,
    ) -> Result<(), IrValidationError> {
        if self.fixed_item_cells(model, items, string_return)? == total {
            return Ok(());
        }
        Err(IrValidationError::new(
            "container value",
            "native item path does not name a fixed array of this size",
        ))
    }

    /// The cell count of the fixed array that `items` names.
    pub(in crate::sim) fn fixed_item_cells(
        &self,
        model: &super::CheckedModel<'_>,
        items: &[u32],
        string_return: Option<bool>,
    ) -> Result<u64, IrValidationError> {
        let mut item = Some(self.element(model, string_return)?);
        for step in items {
            item = match item {
                Some(IrContainerElement::Aggregate { members, .. }) => members
                    .get(*step as usize)
                    .map(|member| member.element.as_ref()),
                Some(IrContainerElement::FixedArray { element, .. }) => Some(element.as_ref()),
                _ => None,
            };
        }
        match item {
            Some(IrContainerElement::FixedArray { dimensions, .. }) => Ok(dimensions
                .iter()
                .map(|(left, right)| i64::from(*left).abs_diff(i64::from(*right)) + 1)
                .product::<u64>()),
            _ => Err(IrValidationError::new(
                "container value",
                "native item path does not name a fixed array of this size",
            )),
        }
    }

    /// The record type of the root value.
    fn element<'a>(
        &self,
        model: &'a super::CheckedModel<'_>,
        string_return: Option<bool>,
    ) -> Result<&'a IrContainerElement, IrValidationError> {
        match self {
            Self::Value(value) => {
                let root = model.native_values.get(*value).ok_or_else(|| {
                    IrValidationError::new("container value", "native value is out of bounds")
                })?;
                model.native_types.get(root.ty).ok_or_else(|| {
                    IrValidationError::new("container value", "native type is out of bounds")
                })
            }
            Self::Element(super::IrChandleExpr::ContainerElement {
                container,
                indices,
                key,
                ..
            }) => {
                let storage = model.container(*container).ok_or_else(|| {
                    IrValidationError::new("container element", "container index is out of bounds")
                })?;
                IrValueSlot::Element {
                    indices: indices.clone(),
                    key: key.as_deref().cloned(),
                }
                .located_element(storage, string_return, model)
            }
            Self::Element(_) => Err(IrValidationError::new(
                "container value",
                "record member transfer root must locate a container element",
            )),
            Self::AssocDefault(_) => Err(IrValidationError::new(
                "container value",
                "an associative default is located only by a nested element alias",
            )),
        }
    }

    /// The element type a nested element alias binds at this root: an
    /// associative container's default as well as the roots of
    /// [`Self::element`].
    fn bound_element<'a>(
        &self,
        model: &'a super::CheckedModel<'_>,
        string_return: Option<bool>,
    ) -> Result<&'a IrContainerElement, IrValidationError> {
        // A member of a fixed-array cell a run-time index selects, or of a
        // native value.
        if let Self::Element(
            locator @ (super::IrChandleExpr::ItemElement { .. }
            | super::IrChandleExpr::NativeRoot(_)),
        ) = self
        {
            return locator.located_value(model);
        }
        let Self::AssocDefault(container) = self else {
            return self.element(model, string_return);
        };
        let storage = model.container(*container).ok_or_else(|| {
            IrValidationError::new("container element", "container index is out of bounds")
        })?;
        if !matches!(storage.kind, IrContainerKind::Associative { .. }) {
            return Err(IrValidationError::new(
                "container value",
                "only an associative array has a default element",
            ));
        }
        Ok(&storage.element)
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        if let Self::Element(element) = self {
            element.expressions(visit);
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        if let Self::Element(element) = self {
            element.expressions_mut(visit);
        }
    }
}

/// One leaf of `IrContainerStmt::SetElementItems`.
#[derive(Clone, Debug, PartialEq)]
pub struct IrElementItem {
    /// Item positions from the element down to the leaf.
    pub path: Vec<u32>,
    pub value: IrElementItemValue,
}

/// The source of one written leaf, of the leaf's own type.
#[derive(Clone, Debug, PartialEq)]
pub enum IrElementItemValue {
    Packed(IrExpr),
    Real(IrExpr),
    String(IrStringExpr),
    Chandle(IrChandleExpr),
}

/// Where a whole-element value transfer reads or writes.
#[derive(Clone, Debug, PartialEq)]
pub enum IrValueSlot {
    /// One element: integral indices through nested containers, or a key of
    /// a string-indexed associative array.
    Element {
        indices: Vec<IrExpr>,
        key: Option<IrStringExpr>,
    },
    PushFront,
    PushBack,
    Insert(IrExpr),
    PopFront,
    PopBack,
}

impl IrValueSlot {
    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::Element { indices, key } => {
                indices.iter().for_each(&mut *visit);
                if let Some(key) = key {
                    key.expressions(visit);
                }
            }
            Self::Insert(index) => visit(index),
            Self::PushFront | Self::PushBack | Self::PopFront | Self::PopBack => {}
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::Element { indices, key } => {
                indices.iter_mut().for_each(&mut *visit);
                if let Some(key) = key {
                    key.expressions_mut(visit);
                }
            }
            Self::Insert(index) => visit(index),
            Self::PushFront | Self::PushBack | Self::PopFront | Self::PopBack => {}
        }
    }

    /// Validate the slot against `container` for a write (`SetValue`) or a
    /// read (`GetValue`), returning the element shape it transfers.
    pub(in crate::sim) fn element<'a>(
        &self,
        container: &'a IrContainer,
        write: bool,
        string_return: Option<bool>,
        model: &super::CheckedModel<'_>,
    ) -> Result<&'a IrContainerElement, IrValidationError> {
        let element = self.slot_element(container, write, string_return, model)?;
        if !matches!(
            element,
            IrContainerElement::Aggregate { .. } | IrContainerElement::FixedArray { .. }
        ) {
            return Err(IrValidationError::new(
                "container value",
                "whole-value transfers apply to record and fixed-array elements",
            ));
        }
        Ok(element)
    }

    /// Validate an element slot that an element locator addresses: a record
    /// or fixed-array element, or a queue or dynamic array nested in an
    /// element, which a statement stages whole (`qq[i].push_back(x)`).
    pub(in crate::sim) fn located_element<'a>(
        &self,
        container: &'a IrContainer,
        string_return: Option<bool>,
        model: &super::CheckedModel<'_>,
    ) -> Result<&'a IrContainerElement, IrValidationError> {
        let element = self.located_shape(container)?;
        self.validate_key(string_return, model)?;
        Ok(element)
    }

    /// The element shape of an element locator, for a type lookup. Its key is
    /// not validated: the locator is validated on its own, in the context of
    /// its call.
    pub(in crate::sim) fn located_shape<'a>(
        &self,
        container: &'a IrContainer,
    ) -> Result<&'a IrContainerElement, IrValidationError> {
        let element = self.slot_shape(container, true)?;
        match element {
            IrContainerElement::Aggregate { .. } | IrContainerElement::FixedArray { .. } => {
                Ok(element)
            }
            // An event element's handle slot binds a `ref` event formal.
            IrContainerElement::Container { .. } | IrContainerElement::Event => Ok(element),
            _ => Err(IrValidationError::new(
                "container value",
                "element locators apply to record, fixed-array, nested container and event \
                 elements",
            )),
        }
    }

    fn slot_element<'a>(
        &self,
        container: &'a IrContainer,
        write: bool,
        string_return: Option<bool>,
        model: &super::CheckedModel<'_>,
    ) -> Result<&'a IrContainerElement, IrValidationError> {
        let element = self.slot_shape(container, write)?;
        self.validate_key(string_return, model)?;
        Ok(element)
    }

    fn validate_key(
        &self,
        string_return: Option<bool>,
        model: &super::CheckedModel<'_>,
    ) -> Result<(), IrValidationError> {
        match self {
            Self::Element { key: Some(key), .. } => key.validate(model, string_return),
            _ => Ok(()),
        }
    }

    fn slot_shape<'a>(
        &self,
        container: &'a IrContainer,
        write: bool,
    ) -> Result<&'a IrContainerElement, IrValidationError> {
        let queue = matches!(container.kind, IrContainerKind::Queue { .. });
        let string_keyed = matches!(
            container.kind,
            IrContainerKind::Associative {
                key: IrAssocKey::String
            }
        );
        let depth = match self {
            Self::Element { indices, key } => {
                if key.is_some() {
                    if !string_keyed || !indices.is_empty() {
                        return Err(IrValidationError::new(
                            "container value",
                            "a string key selects one element of a string-keyed array",
                        ));
                    }
                    1
                } else {
                    if string_keyed || indices.is_empty() || indices.iter().any(IrExpr::is_real) {
                        return Err(IrValidationError::new(
                            "container value",
                            "element indices must be integral and match the key kind",
                        ));
                    }
                    indices.len()
                }
            }
            Self::PushFront | Self::PushBack | Self::Insert(_) if write && queue => {
                if matches!(self, Self::Insert(index) if index.is_real()) {
                    return Err(IrValidationError::new(
                        "container value",
                        "queue insert index must be integral",
                    ));
                }
                1
            }
            Self::PopFront | Self::PopBack if !write && queue => 1,
            _ => {
                return Err(IrValidationError::new(
                    "container value",
                    "queue slot is not valid for this transfer direction or container",
                ))
            }
        };
        nested_element(container, depth).ok_or_else(|| {
            IrValidationError::new("container value", "slot crosses a non-container element")
        })
    }
}

pub(super) fn validate_stream_selector(
    selector: &IrStreamSelector,
) -> Result<(), IrValidationError> {
    match selector {
        IrStreamSelector::Index(index) => {
            if index.is_real() {
                return Err(IrValidationError::new(
                    "container.selector",
                    "streaming selector index must be integral",
                ));
            }
        }
        IrStreamSelector::Range { left, right } => {
            if left.is_real() || right.is_real() {
                return Err(IrValidationError::new(
                    "container.selector",
                    "streaming selector bounds must be integral",
                ));
            }
        }
        IrStreamSelector::Indexed { base, width, .. } => {
            if base.is_real() || width.is_real() {
                return Err(IrValidationError::new(
                    "container.selector",
                    "indexed streaming selector bounds must be integral",
                ));
            }
        }
    }
    Ok(())
}

fn stream_selector_expressions(selector: &IrStreamSelector, visit: &mut impl FnMut(&IrExpr)) {
    match selector {
        IrStreamSelector::Index(index) => visit(index),
        IrStreamSelector::Range { left, right } => {
            visit(left);
            visit(right);
        }
        IrStreamSelector::Indexed { base, width, .. } => {
            visit(base);
            visit(width);
        }
    }
}

fn stream_selector_expressions_mut(
    selector: &mut IrStreamSelector,
    visit: &mut impl FnMut(&mut IrExpr),
) {
    match selector {
        IrStreamSelector::Index(index) => visit(index),
        IrStreamSelector::Range { left, right } => {
            visit(left);
            visit(right);
        }
        IrStreamSelector::Indexed { base, width, .. } => {
            visit(base);
            visit(width);
        }
    }
}

impl IrContainerExpr {
    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        string_return: Option<bool>,
    ) -> Result<(), IrValidationError> {
        let (index, expected) = match self {
            Self::BitStream(stream) => {
                if stream.unpack.is_some() {
                    return Err(IrValidationError::new(
                        "container",
                        "a bit stream value cannot unpack",
                    ));
                }
                return stream.validate(model, string_return);
            }
            Self::Stream {
                container,
                slice,
                selector,
                ..
            } => {
                let container = container_kind(model, *container, None)?;
                if !matches!(
                    container.kind,
                    IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
                ) || !container.element.is_packed()
                {
                    return Err(IrValidationError::new(
                        "container",
                        "streaming expression requires a packed dynamic array or queue",
                    ));
                }
                if *slice == 0 {
                    return Err(IrValidationError::new(
                        "container",
                        "streaming expression slice size must be positive",
                    ));
                }
                if let Some(selector) = selector {
                    validate_stream_selector(selector)?;
                }
                return Ok(());
            }
            Self::Size(index) => (*index, None),
            Self::Reduce { container, .. } => (*container, None),
            Self::ReduceWith {
                container,
                callback,
                result_width,
                ..
            } => {
                let container = container_kind(model, *container, None)?;
                if !container.element.is_packed() || callback.is_empty() || *result_width == 0 {
                    return Err(IrValidationError::new(
                        "container",
                        "with-clause reduction requires packed source/result types and a callback",
                    ));
                }
                return Ok(());
            }
            Self::Get { container, index } => {
                let container = container_kind(model, *container, None)?;
                if index.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "container index must be integral",
                    ));
                }
                if !container.element.is_packed() {
                    return Err(IrValidationError::new(
                        "container",
                        "packed container read requires a packed element type",
                    ));
                }
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "string-keyed associative read requires a string expression",
                    ));
                }
                return Ok(());
            }
            Self::GetReal { container, index } => {
                let container = container_kind(model, *container, None)?;
                if index.is_real() || !container.element.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "real container read requires an integral index and real element type",
                    ));
                }
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "real string-keyed associative read requires a string key expression",
                    ));
                }
                return Ok(());
            }
            Self::GetNested { container, indices } => {
                let container = container_kind(model, *container, None)?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "nested packed read requires a dynamic array or queue",
                    ));
                }
                if indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !nested_packed_element(container, indices.len())
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nested packed read has an invalid index path or element type",
                    ));
                }
                return Ok(());
            }
            Self::NestedSize { container, indices } => {
                let container = container_kind(model, *container, None)?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) || indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !matches!(
                        nested_element(container, indices.len()),
                        Some(IrContainerElement::Container { .. })
                    )
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nested size requires integral indices selecting a container element",
                    ));
                }
                return Ok(());
            }
            Self::GetNestedReal { container, indices } => {
                let container = container_kind(model, *container, None)?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "nested real read requires a dynamic array or queue",
                    ));
                }
                if indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !nested_real_element(container, indices.len())
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nested real read has an invalid index path or element type",
                    ));
                }
                return Ok(());
            }
            Self::GetString { container, key } => {
                let container = string_container(model, *container)?;
                if !container.element.is_packed() {
                    return Err(IrValidationError::new(
                        "container",
                        "packed string-keyed associative read requires a packed element type",
                    ));
                }
                key.validate(model, string_return)?;
                return Ok(());
            }
            Self::GetStringReal { container, key } => {
                let container = string_container(model, *container)?;
                if !container.element.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "real string-keyed associative read requires a real element type",
                    ));
                }
                key.validate(model, string_return)?;
                return Ok(());
            }
            Self::Exists { container, .. } => {
                let container = container_kind(model, *container, Some("associative"))?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "string-keyed associative query requires a string expression",
                    ));
                }
                return Ok(());
            }
            Self::ExistsString { container, key } | Self::NestedSizeString { container, key } => {
                string_container(model, *container)?;
                key.validate(model, string_return)?;
                return Ok(());
            }
            Self::AssocTraverse {
                container,
                key_address,
                key_signal,
                key_width,
                key_signed,
                key_two_state,
                ..
            } => {
                let container = container_kind(model, *container, Some("associative"))?;
                if !matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::Integral { .. } | IrAssocKey::Handle { .. }
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "associative traversal requires a declared integral or class index type",
                    ));
                }
                if key_address.is_empty() {
                    return Err(IrValidationError::new(
                        "container",
                        "associative traversal key address is empty",
                    ));
                }
                let (width, signed, two_state) = match &container.kind {
                    IrContainerKind::Associative {
                        key:
                            IrAssocKey::Integral {
                                width,
                                signed,
                                two_state,
                            },
                    } => (*width, *signed, *two_state),
                    _ => (CLASS_KEY_WIDTH, false, true),
                };
                if (*key_width, *key_signed, *key_two_state) != (width, signed, two_state) {
                    return Err(IrValidationError::new(
                        "container",
                        "associative traversal key type does not match its index type",
                    ));
                }
                if let Some(signal) = key_signal {
                    let Some(signal) = model.signals.get(*signal) else {
                        return Err(IrValidationError::new(
                            "container",
                            "associative traversal key signal is out of bounds",
                        ));
                    };
                    if (signal.ty.width(), signal.ty.signed(), signal.ty.two_state())
                        != (*key_width, *key_signed, *key_two_state)
                    {
                        return Err(IrValidationError::new(
                            "container",
                            "associative traversal signal metadata is inconsistent",
                        ));
                    }
                }
                return Ok(());
            }
            Self::AssocTraverseString {
                container,
                key_object,
                ..
            } => {
                string_container(model, *container)?;
                if !matches!(model.objects.get(*key_object), Some(object) if object.ty == IrObjectType::String)
                {
                    return Err(IrValidationError::new(
                        "container",
                        "string associative traversal requires string variable storage",
                    ));
                }
                return Ok(());
            }
            Self::AssocTraverseStringLocal {
                container,
                key_name,
                ..
            } => {
                string_container(model, *container)?;
                if key_name.is_empty() {
                    return Err(IrValidationError::new(
                        "container",
                        "string associative traversal local name is empty",
                    ));
                }
                return Ok(());
            }
            Self::QueueFront(index)
            | Self::QueueBack(index)
            | Self::QueuePopFront(index)
            | Self::QueuePopBack(index) => (*index, Some("queue")),
            Self::Equal { left, right, .. } => {
                let left = container_kind(model, *left, None)?;
                let right = container_kind(model, *right, None)?;
                if !left.comparable_with(right) {
                    return Err(IrValidationError::new(
                        "container",
                        "container equality requires two containers of one kind, key and element type",
                    ));
                }
                return Ok(());
            }
        };
        container_kind(model, index, expected).map(|_| ())
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::Stream {
                selector: Some(selector),
                ..
            } => stream_selector_expressions(selector, visit),
            Self::Stream { selector: None, .. } => {}
            Self::BitStream(stream) => stream.expressions(visit),
            Self::Get { index, .. }
            | Self::GetReal { index, .. }
            | Self::Exists { key: index, .. } => visit(index),
            Self::GetNested { indices, .. }
            | Self::GetNestedReal { indices, .. }
            | Self::NestedSize { indices, .. } => indices.iter().for_each(visit),
            Self::GetString { key, .. }
            | Self::GetStringReal { key, .. }
            | Self::NestedSizeString { key, .. }
            | Self::ExistsString { key, .. } => key.expressions(visit),
            Self::Size(_)
            | Self::Reduce { .. }
            | Self::ReduceWith { .. }
            | Self::AssocTraverse { .. }
            | Self::AssocTraverseString { .. }
            | Self::AssocTraverseStringLocal { .. }
            | Self::QueueFront(_)
            | Self::QueueBack(_)
            | Self::QueuePopFront(_)
            | Self::QueuePopBack(_)
            | Self::Equal { .. } => {}
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::Stream {
                selector: Some(selector),
                ..
            } => stream_selector_expressions_mut(selector, visit),
            Self::Stream { selector: None, .. } => {}
            Self::BitStream(stream) => stream.expressions_mut(visit),
            Self::Get { index, .. }
            | Self::GetReal { index, .. }
            | Self::Exists { key: index, .. } => visit(index),
            Self::GetNested { indices, .. }
            | Self::GetNestedReal { indices, .. }
            | Self::NestedSize { indices, .. } => indices.iter_mut().for_each(visit),
            Self::GetString { key, .. }
            | Self::GetStringReal { key, .. }
            | Self::NestedSizeString { key, .. }
            | Self::ExistsString { key, .. } => key.expressions_mut(visit),
            Self::Size(_)
            | Self::Reduce { .. }
            | Self::ReduceWith { .. }
            | Self::AssocTraverse { .. }
            | Self::AssocTraverseString { .. }
            | Self::AssocTraverseStringLocal { .. }
            | Self::QueueFront(_)
            | Self::QueueBack(_)
            | Self::QueuePopFront(_)
            | Self::QueuePopBack(_)
            | Self::Equal { .. } => {}
        }
    }

    pub(in crate::sim) fn traversal_signal(&self) -> Option<usize> {
        match self {
            Self::AssocTraverse { key_signal, .. } => *key_signal,
            _ => None,
        }
    }
}

impl IrContainerStmt {
    pub(in crate::sim) fn validate(
        &self,
        model: &super::CheckedModel<'_>,
        string_return: Option<bool>,
    ) -> Result<(), IrValidationError> {
        match self {
            Self::StreamAssign {
                container,
                source,
                slice,
                selector,
                ..
            } => {
                let container = container_kind(model, *container, None)?;
                if !matches!(
                    container.kind,
                    IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
                ) || !container.element.is_packed()
                {
                    return Err(IrValidationError::new(
                        "container",
                        "streaming assignment requires a packed dynamic array or queue",
                    ));
                }
                if *slice == 0 || source.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "streaming assignment requires a packed source and positive slice",
                    ));
                }
                if let Some(selector) = selector {
                    validate_stream_selector(selector)?;
                }
                Ok(())
            }
            Self::BitStreamAssign {
                container, stream, ..
            } => {
                let container = container_kind(model, *container, None)?;
                if !matches!(
                    container.kind,
                    IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
                ) || !container.element.is_packed()
                {
                    return Err(IrValidationError::new(
                        "container",
                        "bit stream assignment requires a packed dynamic array or queue",
                    ));
                }
                stream.validate(model, string_return)
            }
            Self::DynamicNew {
                container,
                size,
                initializer,
                ..
            } => {
                let target = container_kind(model, *container, Some("dynamic"))?;
                if size.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "dynamic-array size must be integral",
                    ));
                }
                if let Some(source) = initializer {
                    let source = container_kind(model, *source, Some("dynamic"))?;
                    if !target.element.compatible_with(&source.element) {
                        return Err(IrValidationError::new(
                            "container",
                            "dynamic-array initializer element type mismatch",
                        ));
                    }
                }
                Ok(())
            }
            Self::Copy { dst, src } => {
                let dst = container_kind(model, *dst, None)?;
                let src = container_kind(model, *src, None)?;
                // A dynamic array and a queue assign to each other (SV 7.6).
                let compatible_kind = matches!(
                    (&dst.kind, &src.kind),
                    (
                        IrContainerKind::Dynamic | IrContainerKind::Queue { .. },
                        IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
                    )
                ) || matches!(
                    (&dst.kind, &src.kind),
                    (
                        IrContainerKind::Associative { key: dst },
                        IrContainerKind::Associative { key: src }
                    ) if dst == src
                );
                if !dst.element.copies_from(&src.element) || !compatible_kind {
                    return Err(IrValidationError::new(
                        "container",
                        "container copy type mismatch",
                    ));
                }
                Ok(())
            }
            Self::Nonblocking {
                target,
                dst_start,
                src,
                src_start,
                count,
                ..
            } => {
                let target = container_kind(model, *target, None)?;
                let src = container_kind(model, *src, None)?;
                if !matches!(target.kind, IrContainerKind::Dynamic)
                    || !matches!(src.kind, IrContainerKind::Dynamic)
                    || target.element.is_packed()
                    || !target.is_global_storage()
                    || !target.element.compatible_with(&src.element)
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nonblocking array write requires persistent descriptor-backed dynamic storage and a source of its element type",
                    ));
                }
                if *count == 0
                    || src_start.is_real()
                    || dst_start.as_ref().is_some_and(IrExpr::is_real)
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nonblocking array write needs a positive count and integral positions",
                    ));
                }
                Ok(())
            }
            Self::Merge { dst, left, right } => {
                let dst = container_kind(model, *dst, None)?;
                for source in [left, right] {
                    let source = container_kind(model, *source, None)?;
                    let same_kind = match (&source.kind, &dst.kind) {
                        (IrContainerKind::Dynamic, IrContainerKind::Dynamic)
                        | (IrContainerKind::Queue { .. }, IrContainerKind::Queue { .. }) => true,
                        (
                            IrContainerKind::Associative { key: source },
                            IrContainerKind::Associative { key: target },
                        ) => source == target,
                        _ => false,
                    };
                    if !same_kind
                        || source.element.is_packed() != dst.element.is_packed()
                        || !source.element.compatible_with(&dst.element)
                    {
                        return Err(IrValidationError::new(
                            "container",
                            "container merge requires containers of one kind and element type",
                        ));
                    }
                }
                Ok(())
            }
            Self::NbaLocateEnd => Ok(()),
            Self::NbaHoldClose | Self::NbaBindOpen | Self::NbaBindClose => Ok(()),
            Self::NbaHoldOpen(held) | Self::NbaHoldRelease { held, .. } => {
                held.validate(model, &[], None)
            }
            Self::ContainerNonblocking { target, src, .. } => {
                let src = container_kind(model, *src, None)?;
                if let Some(target) = target {
                    let target = container_kind(model, *target, None)?;
                    if !target.is_global_storage()
                        || !target.element.compatible_with(&src.element)
                        || std::mem::discriminant(&target.kind) != std::mem::discriminant(&src.kind)
                    {
                        return Err(IrValidationError::new(
                            "container",
                            "nonblocking container write requires persistent storage and a source of its type",
                        ));
                    }
                }
                Ok(())
            }
            Self::NbaLocate {
                root,
                items,
                selects,
            } => {
                let mut item = Some(root.element(model, string_return)?);
                for (slot, step) in items.iter().enumerate() {
                    let selected = selects.iter().find(|select| select.slot == slot);
                    if let (Some(select), Some(array)) = (selected, item) {
                        if !matches!(
                            array,
                            IrContainerElement::FixedArray { dimensions, .. }
                                if *dimensions == select.dimensions
                                    && select.indices.len() == dimensions.len()
                        ) {
                            return Err(IrValidationError::new(
                                "container value",
                                "a run-time index must select a fixed array",
                            ));
                        }
                    }
                    item = match item {
                        Some(IrContainerElement::Aggregate { members, .. }) => members
                            .get(*step as usize)
                            .map(|member| member.element.as_ref()),
                        Some(IrContainerElement::FixedArray { element, .. }) => {
                            Some(element.as_ref())
                        }
                        _ => None,
                    };
                }
                if item.is_none() || items.is_empty() {
                    return Err(IrValidationError::new(
                        "container value",
                        "nonblocking item path does not name an item",
                    ));
                }
                Ok(())
            }
            Self::RealColumnAssign {
                array,
                source,
                root,
                items,
                ..
            } => {
                let storage = model.arrays.get(*array).filter(|storage| storage.real);
                let storage = storage.ok_or_else(|| {
                    IrValidationError::new("container value", "real column has no real array")
                })?;
                match (source, root) {
                    (Some(source), None)
                        if model
                            .arrays
                            .get(*source)
                            .is_some_and(|other| other.real && other.total == storage.total) =>
                    {
                        Ok(())
                    }
                    (None, Some(root)) => {
                        root.fixed_item(model, items, storage.total, string_return)
                    }
                    _ => Err(IrValidationError::new(
                        "container value",
                        "real column needs one source of its size",
                    )),
                }
            }
            Self::FixedToValueItem {
                array,
                origin,
                root,
                items,
            } => {
                let storage = model.arrays.get(*array).ok_or_else(|| {
                    IrValidationError::new("container value", "array index is out of bounds")
                })?;
                if storage.is_net() {
                    return Err(IrValidationError::new(
                        "container value",
                        "native fixed-array store needs variable storage",
                    ));
                }
                let cells = root.fixed_item_cells(model, items, string_return)?;
                if origin
                    .checked_add(cells)
                    .is_none_or(|end| end > storage.total)
                {
                    return Err(IrValidationError::new(
                        "container value",
                        "native fixed-array store reads past the end of its array",
                    ));
                }
                Ok(())
            }
            Self::ValueItemToContainer {
                root,
                items,
                container,
            }
            | Self::ContainerToValueItem {
                container,
                root,
                items,
            } => {
                let container = container_kind(model, *container, None)?;
                // An element's container is bound, never copied through.
                if !matches!(root, IrValueItemRoot::Value(_)) {
                    return Err(IrValidationError::new(
                        "container value",
                        "record container member transfer needs a native value, not a container element",
                    ));
                }
                let mut item = Some(root.element(model, string_return)?);
                for step in items {
                    item = match item {
                        Some(IrContainerElement::Aggregate { members, .. }) => members
                            .get(*step as usize)
                            .map(|member| member.element.as_ref()),
                        Some(IrContainerElement::FixedArray { element, .. }) => {
                            Some(element.as_ref())
                        }
                        _ => None,
                    };
                }
                match item {
                    // An empty path names a whole native value of container
                    // type, such as a mailbox message (SIM-017).
                    // A fixed member array moves as one container of its items.
                    Some(
                        IrContainerElement::Container {
                            element, key: None, ..
                        }
                        | IrContainerElement::FixedArray { element, .. },
                    ) if !matches!(container.kind, IrContainerKind::Associative { .. })
                        && element.compatible_with(&container.element)
                        && container.element.compatible_with(element) =>
                    {
                        Ok(())
                    }
                    // An associative member moves to an associative array of
                    // its index type (7.9.9).
                    Some(IrContainerElement::Container {
                        element,
                        key: Some(key),
                        ..
                    }) if matches!(&container.kind, IrContainerKind::Associative { key: kind } if kind == key)
                        && element.compatible_with(&container.element)
                        && container.element.compatible_with(element) =>
                    {
                        Ok(())
                    }
                    _ => Err(IrValidationError::new(
                        "container value",
                        "record container member transfer needs a container of the member's kind, index type and element type",
                    )),
                }
            }
            Self::BindElement {
                root,
                items,
                container,
                live,
            } => {
                let container = container_kind(model, *container, None)?;
                if !container.activation {
                    return Err(IrValidationError::new(
                        "container",
                        "only activation containers alias a nested element",
                    ));
                }
                if *live
                    && !matches!(root, IrValueItemRoot::Element(element)
                        if element.located_container().is_some())
                {
                    return Err(IrValidationError::new(
                        "container",
                        "a live alias binds a container an element of container storage holds",
                    ));
                }
                let mut item = Some(root.bound_element(model, string_return)?);
                for step in items {
                    item = match item {
                        Some(IrContainerElement::Aggregate { members, .. }) => members
                            .get(*step as usize)
                            .map(|member| member.element.as_ref()),
                        Some(IrContainerElement::FixedArray { element, .. }) => {
                            Some(element.as_ref())
                        }
                        _ => None,
                    };
                }
                // The alias is the element's own storage: its kind, bound
                // and element type are the element's.
                match item {
                    Some(nested @ IrContainerElement::Container { element, .. })
                        if nested.nested_kind().as_ref() == Some(&container.kind)
                            && element.compatible_with(&container.element)
                            && container.element.compatible_with(element)
                            && (!element.is_packed() || **element == container.element) =>
                    {
                        Ok(())
                    }
                    _ => Err(IrValidationError::new(
                        "container value",
                        "a nested element alias needs a container element of its own type",
                    )),
                }
            }
            Self::TouchContents(container) => container_kind(model, *container, None).map(|_| ()),
            Self::TouchValue { value, container } => {
                container_kind(model, *container, None)?;
                model.native_values.get(*value).map(|_| ()).ok_or_else(|| {
                    IrValidationError::new("container value", "native value is out of bounds")
                })
            }
            Self::CopyRange {
                dst,
                dst_start,
                src,
                src_start,
                count,
            } => {
                let dst = container_kind(model, *dst, None)?;
                let src = container_kind(model, *src, None)?;
                if !matches!(dst.kind, IrContainerKind::Dynamic)
                    || !matches!(src.kind, IrContainerKind::Dynamic)
                    || !dst.element.copies_from(&src.element)
                    || dst.element.is_packed() != src.element.is_packed()
                    || dst.element.width() != src.element.width()
                {
                    return Err(IrValidationError::new(
                        "container",
                        "container range copy requires two dynamic arrays of one element type",
                    ));
                }
                if *count == 0 || dst_start.is_real() || src_start.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "container range copy needs a positive count and integral starts",
                    ));
                }
                Ok(())
            }
            Self::MethodAssign {
                dst,
                src,
                method,
                callback,
            } => {
                let destination = container_kind(model, *dst, Some("queue"))?;
                let source = container_kind(model, *src, None)?;
                // Real sources (resizable, unkeyed except for find*) return
                // a real queue, or an integral queue for the *_index forms.
                let index_result = matches!(
                    method,
                    IrContainerMethod::FindIndex
                        | IrContainerMethod::FindFirstIndex
                        | IrContainerMethod::FindLastIndex
                        | IrContainerMethod::UniqueIndex
                );
                let real_source = source.element.is_real()
                    && matches!(
                        source.kind,
                        IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
                    )
                    && destination.element.is_packed() == index_result
                    && (index_result || destination.element == source.element)
                    && (callback.is_none()
                        || !matches!(
                            method,
                            IrContainerMethod::Min
                                | IrContainerMethod::Max
                                | IrContainerMethod::Unique
                                | IrContainerMethod::UniqueIndex
                        ));
                if !real_source
                    && (!matches!(
                        source.kind,
                        IrContainerKind::Dynamic
                            | IrContainerKind::Queue { .. }
                            | IrContainerKind::Associative { .. }
                    ) || !destination.element.is_packed()
                        || !source.element.is_packed())
                {
                    return Err(IrValidationError::new(
                        "container",
                        "array method result requires a packed source and queue destination",
                    ));
                }
                if !matches!(
                    method,
                    IrContainerMethod::Find
                        | IrContainerMethod::FindIndex
                        | IrContainerMethod::FindFirst
                        | IrContainerMethod::FindFirstIndex
                        | IrContainerMethod::FindLast
                        | IrContainerMethod::FindLastIndex
                        | IrContainerMethod::Min
                        | IrContainerMethod::Max
                        | IrContainerMethod::Unique
                        | IrContainerMethod::UniqueIndex
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "in-place array method cannot produce a queue result",
                    ));
                }
                if matches!(
                    method,
                    IrContainerMethod::Find
                        | IrContainerMethod::FindIndex
                        | IrContainerMethod::FindFirst
                        | IrContainerMethod::FindFirstIndex
                        | IrContainerMethod::FindLast
                        | IrContainerMethod::FindLastIndex
                ) && callback.is_none()
                {
                    return Err(IrValidationError::new(
                        "container",
                        "locator method requires a with-clause callback",
                    ));
                }
                if matches!(
                    source.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::Wildcard | IrAssocKey::String
                    }
                ) && matches!(
                    method,
                    IrContainerMethod::FindIndex
                        | IrContainerMethod::FindFirstIndex
                        | IrContainerMethod::FindLastIndex
                        | IrContainerMethod::UniqueIndex
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "packed associative index results require an integral key",
                    ));
                }
                if let Some(callback) = callback {
                    if callback.is_empty() {
                        return Err(IrValidationError::new(
                            "container",
                            "array method callback name is empty",
                        ));
                    }
                }
                Ok(())
            }
            Self::Gather {
                dst,
                src,
                positions,
                keys,
            } => {
                let destination = container_kind(model, *dst, Some("queue"))?;
                let source = container_kind(model, *src, None)?;
                method_positions(model, *positions)?;
                let valid = if *keys {
                    match &source.kind {
                        IrContainerKind::Dynamic | IrContainerKind::Queue { .. } => {
                            destination.element.is_packed()
                        }
                        IrContainerKind::Associative {
                            key: IrAssocKey::Integral { .. },
                        } => destination.element.is_packed(),
                        IrContainerKind::Associative {
                            key: IrAssocKey::String,
                        } => destination.element.is_string(),
                        IrContainerKind::Associative {
                            key: IrAssocKey::Wildcard | IrAssocKey::Handle { .. },
                        } => false,
                    }
                } else {
                    destination.element.is_packed() == source.element.is_packed()
                        && destination.element.compatible_with(&source.element)
                };
                if !valid {
                    return Err(IrValidationError::new(
                        "container",
                        "array-method gather requires a queue of the source element or index type",
                    ));
                }
                Ok(())
            }
            Self::UniquePositions { positions, keys } => {
                method_positions(model, *positions)?;
                method_keys(model, *keys)
            }
            Self::SortByKeys {
                container, keys, ..
            } => {
                let container = container_kind(model, *container, None)?;
                if !matches!(
                    container.kind,
                    IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "keyed ordering requires a dynamic array or queue",
                    ));
                }
                method_keys(model, *keys)
            }
            Self::Method {
                container,
                method,
                callback,
            } => {
                let container = container_kind(model, *container, None)?;
                if !matches!(
                    container.kind,
                    IrContainerKind::Dynamic | IrContainerKind::Queue { .. }
                ) || !(container.element.is_packed()
                    || (callback.is_none()
                        && (matches!(container.element, IrContainerElement::Real { .. })
                            || matches!(
                                method,
                                IrContainerMethod::Reverse | IrContainerMethod::Shuffle
                            ))))
                {
                    return Err(IrValidationError::new(
                        "container",
                        "in-place array method requires a packed dynamic array or queue",
                    ));
                }
                if !matches!(
                    method,
                    IrContainerMethod::Sort
                        | IrContainerMethod::RSort
                        | IrContainerMethod::Reverse
                        | IrContainerMethod::Shuffle
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "queue-valued array method cannot be used as an in-place method",
                    ));
                }
                if matches!(
                    method,
                    IrContainerMethod::Reverse | IrContainerMethod::Shuffle
                ) && callback.is_some()
                {
                    return Err(IrValidationError::new(
                        "container",
                        "reverse/shuffle do not accept a with-clause callback",
                    ));
                }
                if let Some(callback) = callback {
                    if callback.is_empty() {
                        return Err(IrValidationError::new(
                            "container",
                            "array method callback name is empty",
                        ));
                    }
                }
                Ok(())
            }
            Self::SetRange {
                container,
                start,
                values,
            } => {
                let container = container_kind(model, *container, None)?;
                if !matches!(container.kind, IrContainerKind::Dynamic)
                    || !container.element.is_packed()
                    || start.is_real()
                    || values.is_empty()
                    || values.iter().any(IrExpr::is_real)
                {
                    return Err(IrValidationError::new(
                        "container",
                        "range write requires a packed dynamic array, an integral start and integral values",
                    ));
                }
                Ok(())
            }
            Self::AssignValues { container, .. } => {
                let container = container_kind(model, *container, None)?;
                if matches!(container.kind, IrContainerKind::Associative { .. }) {
                    return Err(IrValidationError::new(
                        "container",
                        "positional assignment pattern requires a dynamic array or queue",
                    ));
                }
                Ok(())
            }
            Self::QueueAssign { container, sources } => {
                let destination = container_kind(model, *container, Some("queue"))?;
                if sources.is_empty() {
                    return Err(IrValidationError::new(
                        "container",
                        "queue assignment requires at least one source",
                    ));
                }
                for source in sources {
                    let (source_index, bounds) = match source {
                        IrQueueSource::Whole(source) => (*source, None),
                        IrQueueSource::Slice {
                            container,
                            left,
                            right,
                        } => (*container, Some((left, right))),
                    };
                    let source = container_kind(model, source_index, Some("queue"))?;
                    if !destination.element.copies_from(&source.element) {
                        return Err(IrValidationError::new(
                            "container",
                            "queue assignment source element type mismatch",
                        ));
                    }
                    if let Some((left, right)) = bounds {
                        for bound in [left, right] {
                            if let IrQueueBound::Value(value) = bound {
                                if value.is_real() {
                                    return Err(IrValidationError::new(
                                        "container",
                                        "queue slice bound must be integral",
                                    ));
                                }
                            }
                        }
                    }
                }
                Ok(())
            }
            Self::AssignRealValues { container, values } => {
                let container = container_kind(model, *container, None)?;
                if matches!(container.kind, IrContainerKind::Associative { .. }) {
                    return Err(IrValidationError::new(
                        "container",
                        "real value assignment requires a dynamic array or queue",
                    ));
                }
                if !container.element.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "real value assignment requires a real container element type",
                    ));
                }
                if values
                    .iter()
                    .any(|value| !value.is_real() && value.width() == 0)
                {
                    return Err(IrValidationError::new(
                        "container",
                        "real value assignment has an invalid expression",
                    ));
                }
                Ok(())
            }
            Self::AssignStringValues { container, values } => {
                let container = container_kind(model, *container, None)?;
                if matches!(container.kind, IrContainerKind::Associative { .. }) {
                    return Err(IrValidationError::new(
                        "container",
                        "string value assignment requires a dynamic array or queue",
                    ));
                }
                if !container.element.is_string() {
                    return Err(IrValidationError::new(
                        "container",
                        "string value assignment requires a string container element type",
                    ));
                }
                values
                    .iter()
                    .try_for_each(|value| value.validate(model, string_return))
            }
            Self::AssignChandleValues { container, .. } => {
                let container = container_kind(model, *container, None)?;
                if matches!(container.kind, IrContainerKind::Associative { .. }) {
                    return Err(IrValidationError::new(
                        "container",
                        "chandle value assignment requires a dynamic array or queue",
                    ));
                }
                if !container.element.is_handle() {
                    return Err(IrValidationError::new(
                        "container",
                        "chandle value assignment requires a chandle container element type",
                    ));
                }
                Ok(())
            }
            Self::Delete(index) => container_kind(model, *index, None).map(|_| ()),
            Self::Set {
                container, index, ..
            } => {
                let container = container_kind(model, *container, None)?;
                if index.is_real() || !container.element.is_packed() {
                    return Err(IrValidationError::new(
                        "container",
                        "packed container write requires an integral index and packed element type",
                    ));
                }
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "string-keyed associative write requires a string expression",
                    ));
                }
                Ok(())
            }
            Self::SetReal {
                container, index, ..
            } => {
                let container = container_kind(model, *container, None)?;
                if index.is_real() || !container.element.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "real container write requires an integral index and real element type",
                    ));
                }
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "real string-keyed associative write requires a string key expression",
                    ));
                }
                Ok(())
            }
            Self::SetStringValue {
                container,
                index,
                value,
            } => {
                let container = container_kind(model, *container, None)?;
                if index.is_real() || !container.element.is_string() {
                    return Err(IrValidationError::new(
                        "container",
                        "string container write requires an integral index and string element type",
                    ));
                }
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "string string-keyed associative write requires a string key expression",
                    ));
                }
                value.validate(model, string_return)
            }
            Self::SetChandleValue {
                container, index, ..
            } => {
                let container = container_kind(model, *container, None)?;
                if index.is_real() || !container.element.is_handle() {
                    return Err(IrValidationError::new(
                        "container",
                        "chandle container write requires an integral index and chandle element type",
                    ));
                }
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "chandle string-keyed associative write requires a string key expression",
                    ));
                }
                Ok(())
            }
            Self::SetNested {
                container, indices, ..
            } => {
                let container = container_kind(model, *container, None)?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "nested packed write requires a dynamic array or queue",
                    ));
                }
                if indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !nested_packed_element(container, indices.len())
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nested packed write has an invalid index path or element type",
                    ));
                }
                Ok(())
            }
            Self::SetNestedReal {
                container, indices, ..
            } => {
                let container = container_kind(model, *container, None)?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "nested real write requires a dynamic array or queue",
                    ));
                }
                if indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !nested_real_element(container, indices.len())
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nested real write has an invalid index path or element type",
                    ));
                }
                Ok(())
            }
            Self::SetNestedString {
                container,
                indices,
                value,
            } => {
                let container = container_kind(model, *container, None)?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "nested string write requires a dynamic array or queue",
                    ));
                }
                if indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !nested_string_element(container, indices.len())
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nested string write has an invalid index path or element type",
                    ));
                }
                value.validate(model, string_return)
            }
            Self::SetNestedChandle {
                container, indices, ..
            } => {
                let container = container_kind(model, *container, None)?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "nested chandle write requires a dynamic array or queue",
                    ));
                }
                if indices.is_empty()
                    || indices.iter().any(IrExpr::is_real)
                    || !nested_chandle_element(container, indices.len())
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nested chandle write has an invalid index path or element type",
                    ));
                }
                Ok(())
            }
            Self::ExtendNested { container, indices } => {
                let container = container_kind(model, *container, None)?;
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) || indices.len() < 2
                    || indices.iter().any(IrExpr::is_real)
                {
                    return Err(IrValidationError::new(
                        "container",
                        "nested element creation has an invalid index path",
                    ));
                }
                Ok(())
            }
            Self::SetContainer {
                container,
                indices,
                source,
            } => {
                let target = container_kind(model, *container, None)?;
                if matches!(
                    target.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "nested container write requires a dynamic array or queue",
                    ));
                }
                let source = container_kind(model, *source, Some("dynamic"))?;
                let target_element = nested_element(target, indices.len());
                let compatible = matches!(
                    target_element,
                    Some(IrContainerElement::Container { element, .. })
                        if element.compatible_with(&source.element)
                );
                if indices.is_empty() || indices.iter().any(IrExpr::is_real) || !compatible {
                    return Err(IrValidationError::new(
                        "container",
                        "nested container write has an incompatible source",
                    ));
                }
                Ok(())
            }
            Self::SetDefault { container, .. } => {
                let container = container_kind(model, *container, Some("associative"))?;
                if !matches!(container.kind, IrContainerKind::Associative { .. }) {
                    return Err(IrValidationError::new(
                        "container",
                        "associative default requires an associative array",
                    ));
                }
                Ok(())
            }
            Self::SetDefaultString { container, value } => {
                let container = container_kind(model, *container, Some("associative"))?;
                if !container.element.is_string() {
                    return Err(IrValidationError::new(
                        "container",
                        "string associative default requires a string element type",
                    ));
                }
                value.validate(model, string_return)
            }
            Self::SetDefaultChandle { container, .. } => {
                let container = container_kind(model, *container, Some("associative"))?;
                if !container.element.is_handle() {
                    return Err(IrValidationError::new(
                        "container",
                        "chandle associative default requires a chandle element type",
                    ));
                }
                Ok(())
            }
            Self::ResetDefault(container) => {
                container_kind(model, *container, Some("associative")).map(|_| ())
            }
            Self::CopyDefault { dst, src } => {
                let dst = container_kind(model, *dst, Some("associative"))?;
                let src = container_kind(model, *src, Some("associative"))?;
                if dst.kind != src.kind
                    || dst.element.is_packed() != src.element.is_packed()
                    || !dst.element.copies_from(&src.element)
                {
                    return Err(IrValidationError::new(
                        "container",
                        "associative default copy type mismatch",
                    ));
                }
                Ok(())
            }
            Self::Declare(container) | Self::SharedDeclare(container) => {
                if !container_kind(model, *container, None)?.activation {
                    return Err(IrValidationError::new(
                        "container",
                        "only activation containers have lexical declarations",
                    ));
                }
                Ok(())
            }
            Self::SetString { container, key, .. } => {
                let container = string_container(model, *container)?;
                if !container.element.is_packed() {
                    return Err(IrValidationError::new(
                        "container",
                        "packed string-keyed associative write requires a packed element type",
                    ));
                }
                key.validate(model, string_return)
            }
            Self::SetStringReal {
                container,
                key,
                value,
            } => {
                let container = string_container(model, *container)?;
                if !container.element.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "real string-keyed associative write requires a real element type",
                    ));
                }
                let _ = value;
                key.validate(model, string_return)
            }
            Self::SetStringString {
                container,
                key,
                value,
            } => {
                let container = string_container(model, *container)?;
                if !container.element.is_string() {
                    return Err(IrValidationError::new(
                        "container",
                        "string string-keyed associative write requires a string element type",
                    ));
                }
                key.validate(model, string_return)?;
                value.validate(model, string_return)
            }
            Self::SetStringChandle { container, key, .. } => {
                let container = string_container(model, *container)?;
                if !container.element.is_handle() {
                    return Err(IrValidationError::new(
                        "container",
                        "chandle string-keyed associative write requires a chandle element type",
                    ));
                }
                key.validate(model, string_return)
            }
            Self::DeleteIndex { container, .. } => {
                let container = container_kind(model, *container, None)?;
                if matches!(container.kind, IrContainerKind::Dynamic) {
                    return Err(IrValidationError::new(
                        "container",
                        "dynamic-array delete method does not take an index",
                    ));
                }
                if matches!(
                    container.kind,
                    IrContainerKind::Associative {
                        key: IrAssocKey::String
                    }
                ) {
                    return Err(IrValidationError::new(
                        "container",
                        "string-keyed associative delete requires a string expression",
                    ));
                }
                Ok(())
            }
            Self::DeleteString { container, key } => {
                string_container(model, *container)?;
                key.validate(model, string_return)
            }
            Self::SetElementItems {
                container,
                slot,
                items,
            } => {
                let container = container_kind(model, *container, None)?;
                if !matches!(container.kind, IrContainerKind::Dynamic)
                    || !matches!(slot, IrValueSlot::Element { key: None, .. })
                    || items.is_empty()
                {
                    return Err(IrValidationError::new(
                        "container value",
                        "in-place element items require an integral dynamic array element",
                    ));
                }
                slot.element(container, true, string_return, model)?;
                for item in items {
                    if let IrElementItemValue::String(value) = &item.value {
                        value.validate(model, string_return)?;
                    }
                }
                Ok(())
            }
            Self::SetValue {
                container,
                slot,
                value,
            }
            | Self::GetValue {
                container,
                slot,
                value,
            } => {
                let container = container_kind(model, *container, None)?;
                let element = slot.element(
                    container,
                    matches!(self, Self::SetValue { .. }),
                    string_return,
                    model,
                )?;
                let root = model.native_values.get(*value).ok_or_else(|| {
                    IrValidationError::new("container value", "native value is out of bounds")
                })?;
                if model.native_types.get(root.ty) != Some(element) {
                    return Err(IrValidationError::new(
                        "container value",
                        "native value type differs from the element type",
                    ));
                }
                Ok(())
            }
            Self::QueuePushFront { container, .. }
            | Self::QueuePushBack { container, .. }
            | Self::QueueInsert { container, .. } => {
                let container = container_kind(model, *container, Some("queue"))?;
                if !container.element.is_packed() && !container.element.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "packed or real queue operation requires a scalar element type",
                    ));
                }
                Ok(())
            }
            Self::QueuePushFrontString { container, value }
            | Self::QueuePushBackString { container, value } => {
                let container = container_kind(model, *container, Some("queue"))?;
                if !container.element.is_string() {
                    return Err(IrValidationError::new(
                        "container",
                        "string queue operation requires a string element type",
                    ));
                }
                value.validate(model, string_return)
            }
            Self::QueuePushFrontChandle { container, .. }
            | Self::QueuePushBackChandle { container, .. } => {
                let container = container_kind(model, *container, Some("queue"))?;
                if !container.element.is_handle() {
                    return Err(IrValidationError::new(
                        "container",
                        "chandle queue operation requires a chandle element type",
                    ));
                }
                Ok(())
            }
            Self::QueuePushFrontContainer { container, source }
            | Self::QueuePushBackContainer { container, source } => {
                let container = container_kind(model, *container, Some("queue"))?;
                nested_source(container, model, *source)
            }
            Self::QueueInsertString {
                container,
                index,
                value,
            } => {
                let container = container_kind(model, *container, Some("queue"))?;
                if !container.element.is_string() || index.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "string queue insertion requires an integral index and string element",
                    ));
                }
                value.validate(model, string_return)
            }
            Self::QueueInsertChandle {
                container, index, ..
            } => {
                let container = container_kind(model, *container, Some("queue"))?;
                if !container.element.is_handle() || index.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "chandle queue insertion requires an integral index and chandle element",
                    ));
                }
                Ok(())
            }
            Self::QueueInsertContainer {
                container,
                index,
                source,
            } => {
                let container = container_kind(model, *container, Some("queue"))?;
                if index.is_real() {
                    return Err(IrValidationError::new(
                        "container",
                        "recursive queue insertion has an invalid index",
                    ));
                }
                nested_source(container, model, *source)
            }
        }
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match self {
            Self::StreamAssign {
                source, selector, ..
            } => {
                visit(source);
                if let Some(selector) = selector {
                    stream_selector_expressions(selector, visit);
                }
            }
            Self::BitStreamAssign { stream, .. } => stream.expressions(visit),
            Self::DynamicNew { size, .. } => visit(size),
            Self::Set { index, value, .. }
            | Self::SetReal { index, value, .. }
            | Self::QueueInsert { index, value, .. } => {
                visit(index);
                visit(value);
            }
            Self::SetStringValue { index, value, .. } => {
                visit(index);
                value.expressions(visit);
            }
            Self::SetChandleValue { index, .. } => visit(index),
            Self::SetNested { indices, value, .. } | Self::SetNestedReal { indices, value, .. } => {
                indices.iter().for_each(&mut *visit);
                visit(value);
            }
            Self::SetNestedString { indices, value, .. } => {
                indices.iter().for_each(&mut *visit);
                value.expressions(visit);
            }
            Self::SetNestedChandle { indices, .. } => indices.iter().for_each(&mut *visit),
            Self::SetContainer { indices, .. } | Self::ExtendNested { indices, .. } => {
                indices.iter().for_each(&mut *visit)
            }
            Self::SetDefault { value, .. } => visit(value),
            Self::SetDefaultString { value, .. } => value.expressions(visit),
            Self::SetDefaultChandle { .. } => {}
            Self::SetString { key, value, .. } | Self::SetStringReal { key, value, .. } => {
                key.expressions(visit);
                visit(value);
            }
            Self::SetStringString { key, value, .. } => {
                key.expressions(visit);
                value.expressions(visit);
            }
            Self::SetStringChandle { key, .. } => key.expressions(visit),
            Self::QueuePushFront { value, .. } | Self::QueuePushBack { value, .. } => visit(value),
            Self::QueuePushFrontString { value, .. } | Self::QueuePushBackString { value, .. } => {
                value.expressions(visit)
            }
            Self::QueuePushFrontChandle { .. } | Self::QueuePushBackChandle { .. } => {}
            Self::QueuePushFrontContainer { .. } | Self::QueuePushBackContainer { .. } => {}
            Self::QueueInsertString { index, value, .. } => {
                visit(index);
                value.expressions(visit);
            }
            Self::QueueInsertChandle { index, .. } => visit(index),
            Self::QueueInsertContainer { index, .. } => visit(index),
            Self::DeleteIndex { index, .. } => visit(index),
            Self::DeleteString { key, .. } => key.expressions(visit),
            Self::SetValue { slot, .. } | Self::GetValue { slot, .. } => slot.expressions(visit),
            Self::SetElementItems { slot, items, .. } => {
                slot.expressions(visit);
                for item in items {
                    match &item.value {
                        IrElementItemValue::Packed(value) | IrElementItemValue::Real(value) => {
                            visit(value)
                        }
                        IrElementItemValue::String(value) => value.expressions(visit),
                        IrElementItemValue::Chandle(_) => {}
                    }
                }
            }
            Self::SetRange { start, values, .. } => {
                visit(start);
                values.iter().for_each(visit)
            }
            Self::AssignValues { values, .. } | Self::AssignRealValues { values, .. } => {
                values.iter().for_each(visit)
            }
            Self::QueueAssign { sources, .. } => {
                for source in sources {
                    if let IrQueueSource::Slice { left, right, .. } = source {
                        for bound in [left, right] {
                            if let IrQueueBound::Value(value) = bound {
                                visit(value);
                            }
                        }
                    }
                }
            }
            Self::AssignStringValues { values, .. } => {
                values.iter().for_each(|value| value.expressions(visit))
            }
            Self::AssignChandleValues { values, .. } => {
                values.iter().for_each(|value| value.expressions(visit))
            }
            Self::CopyRange {
                dst_start,
                src_start,
                ..
            } => {
                visit(dst_start);
                visit(src_start);
            }
            Self::ContainerNonblocking {
                delay: Some(IrDelay::Runtime { value, .. }),
                ..
            } => visit(value),
            Self::ContainerNonblocking { .. } => {}
            Self::NbaHoldRelease { held, delay } => {
                held.expressions(visit);
                if let Some(IrDelay::Runtime { value, .. }) = delay {
                    visit(value);
                }
            }
            Self::NbaHoldOpen(held) => held.expressions(visit),
            Self::NbaHoldClose | Self::NbaBindOpen | Self::NbaBindClose => {}
            Self::Nonblocking {
                dst_start,
                src_start,
                delay,
                ..
            } => {
                if let Some(dst_start) = dst_start {
                    visit(dst_start);
                }
                visit(src_start);
                if let Some(IrDelay::Runtime { value, .. }) = delay {
                    visit(value);
                }
            }
            Self::Copy { .. }
            | Self::Merge { .. }
            | Self::MethodAssign { .. }
            | Self::Gather { .. }
            | Self::UniquePositions { .. }
            | Self::SortByKeys { .. }
            | Self::Method { .. }
            | Self::Delete(_)
            | Self::ResetDefault(_)
            | Self::CopyDefault { .. }
            | Self::Declare(_)
            | Self::SharedDeclare(_)
            | Self::TouchContents(_)
            | Self::TouchValue { .. } => {}
            Self::NbaLocateEnd => {}
            Self::ValueItemToContainer { root, .. }
            | Self::ContainerToValueItem { root, .. }
            | Self::FixedToValueItem { root, .. }
            | Self::BindElement { root, .. } => root.expressions(visit),
            Self::RealColumnAssign { root, .. } => {
                if let Some(root) = root {
                    root.expressions(visit);
                }
            }
            Self::NbaLocate { root, selects, .. } => {
                root.expressions(visit);
                for select in selects {
                    select.indices.iter().for_each(&mut *visit);
                }
            }
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match self {
            Self::StreamAssign {
                source, selector, ..
            } => {
                visit(source);
                if let Some(selector) = selector {
                    stream_selector_expressions_mut(selector, visit);
                }
            }
            Self::BitStreamAssign { stream, .. } => stream.expressions_mut(visit),
            Self::DynamicNew { size, .. } => visit(size),
            Self::Set { index, value, .. }
            | Self::SetReal { index, value, .. }
            | Self::QueueInsert { index, value, .. } => {
                visit(index);
                visit(value);
            }
            Self::SetStringValue { index, value, .. } => {
                visit(index);
                value.expressions_mut(visit);
            }
            Self::SetChandleValue { index, .. } => visit(index),
            Self::SetNested { indices, value, .. } | Self::SetNestedReal { indices, value, .. } => {
                indices.iter_mut().for_each(&mut *visit);
                visit(value);
            }
            Self::SetNestedString { indices, value, .. } => {
                indices.iter_mut().for_each(&mut *visit);
                value.expressions_mut(visit);
            }
            Self::SetNestedChandle { indices, .. } => indices.iter_mut().for_each(&mut *visit),
            Self::SetContainer { indices, .. } | Self::ExtendNested { indices, .. } => {
                indices.iter_mut().for_each(&mut *visit)
            }
            Self::SetDefault { value, .. } => visit(value),
            Self::SetDefaultString { value, .. } => value.expressions_mut(visit),
            Self::SetDefaultChandle { .. } => {}
            Self::SetString { key, value, .. } | Self::SetStringReal { key, value, .. } => {
                key.expressions_mut(visit);
                visit(value);
            }
            Self::SetStringString { key, value, .. } => {
                key.expressions_mut(visit);
                value.expressions_mut(visit);
            }
            Self::SetStringChandle { key, .. } => key.expressions_mut(visit),
            Self::QueuePushFront { value, .. } | Self::QueuePushBack { value, .. } => visit(value),
            Self::QueuePushFrontString { value, .. } | Self::QueuePushBackString { value, .. } => {
                value.expressions_mut(visit)
            }
            Self::QueuePushFrontChandle { .. } | Self::QueuePushBackChandle { .. } => {}
            Self::QueuePushFrontContainer { .. } | Self::QueuePushBackContainer { .. } => {}
            Self::QueueInsertString { index, value, .. } => {
                visit(index);
                value.expressions_mut(visit);
            }
            Self::QueueInsertChandle { index, .. } => visit(index),
            Self::QueueInsertContainer { index, .. } => visit(index),
            Self::DeleteIndex { index, .. } => visit(index),
            Self::DeleteString { key, .. } => key.expressions_mut(visit),
            Self::SetValue { slot, .. } | Self::GetValue { slot, .. } => {
                slot.expressions_mut(visit)
            }
            Self::SetElementItems { slot, items, .. } => {
                slot.expressions_mut(visit);
                for item in items {
                    match &mut item.value {
                        IrElementItemValue::Packed(value) | IrElementItemValue::Real(value) => {
                            visit(value)
                        }
                        IrElementItemValue::String(value) => value.expressions_mut(visit),
                        IrElementItemValue::Chandle(_) => {}
                    }
                }
            }
            Self::SetRange { start, values, .. } => {
                visit(start);
                values.iter_mut().for_each(visit)
            }
            Self::AssignValues { values, .. } | Self::AssignRealValues { values, .. } => {
                values.iter_mut().for_each(visit)
            }
            Self::QueueAssign { sources, .. } => {
                for source in sources {
                    if let IrQueueSource::Slice { left, right, .. } = source {
                        for bound in [left, right] {
                            if let IrQueueBound::Value(value) = bound {
                                visit(value);
                            }
                        }
                    }
                }
            }
            Self::AssignStringValues { values, .. } => values
                .iter_mut()
                .for_each(|value| value.expressions_mut(visit)),
            Self::AssignChandleValues { values, .. } => values
                .iter_mut()
                .for_each(|value| value.expressions_mut(visit)),
            Self::CopyRange {
                dst_start,
                src_start,
                ..
            } => {
                visit(dst_start);
                visit(src_start);
            }
            Self::ContainerNonblocking {
                delay: Some(IrDelay::Runtime { value, .. }),
                ..
            } => visit(value),
            Self::ContainerNonblocking { .. } => {}
            Self::NbaHoldRelease { held, delay } => {
                held.expressions_mut(visit);
                if let Some(IrDelay::Runtime { value, .. }) = delay {
                    visit(value);
                }
            }
            Self::NbaHoldOpen(held) => held.expressions_mut(visit),
            Self::NbaHoldClose | Self::NbaBindOpen | Self::NbaBindClose => {}
            Self::Nonblocking {
                dst_start,
                src_start,
                delay,
                ..
            } => {
                if let Some(dst_start) = dst_start {
                    visit(dst_start);
                }
                visit(src_start);
                if let Some(IrDelay::Runtime { value, .. }) = delay {
                    visit(value);
                }
            }
            Self::Copy { .. }
            | Self::Merge { .. }
            | Self::MethodAssign { .. }
            | Self::Gather { .. }
            | Self::UniquePositions { .. }
            | Self::SortByKeys { .. }
            | Self::Method { .. }
            | Self::Delete(_)
            | Self::ResetDefault(_)
            | Self::CopyDefault { .. }
            | Self::Declare(_)
            | Self::SharedDeclare(_)
            | Self::TouchContents(_)
            | Self::TouchValue { .. } => {}
            Self::NbaLocateEnd => {}
            Self::ValueItemToContainer { root, .. }
            | Self::ContainerToValueItem { root, .. }
            | Self::FixedToValueItem { root, .. }
            | Self::BindElement { root, .. } => root.expressions_mut(visit),
            Self::RealColumnAssign { root, .. } => {
                if let Some(root) = root {
                    root.expressions_mut(visit);
                }
            }
            Self::NbaLocate { root, selects, .. } => {
                root.expressions_mut(visit);
                for select in selects {
                    select.indices.iter_mut().for_each(&mut *visit);
                }
            }
        }
    }
}

/// The packed position queue of a generated array-method loop.
fn method_positions(
    model: &super::CheckedModel<'_>,
    index: usize,
) -> Result<(), IrValidationError> {
    let positions = container_kind(model, index, Some("queue"))?;
    if !positions.element.is_packed() {
        return Err(IrValidationError::new(
            "container",
            "array-method positions require a packed queue",
        ));
    }
    Ok(())
}

/// The per-element key queue of a generated array-method loop.
fn method_keys(model: &super::CheckedModel<'_>, index: usize) -> Result<(), IrValidationError> {
    let keys = container_kind(model, index, Some("queue"))?;
    if !(keys.element.is_packed() || keys.element.is_real() || keys.element.is_string()) {
        return Err(IrValidationError::new(
            "container",
            "array-method keys must be packed, real or string",
        ));
    }
    Ok(())
}

fn string_container<'a>(
    model: &'a super::CheckedModel<'_>,
    index: usize,
) -> Result<&'a IrContainer, IrValidationError> {
    let container = container_kind(model, index, Some("associative"))?;
    if !matches!(
        container.kind,
        IrContainerKind::Associative {
            key: IrAssocKey::String
        }
    ) {
        return Err(IrValidationError::new(
            "container",
            "operation requires a string-keyed associative array",
        ));
    }
    Ok(container)
}

/// A queue element built from `source`: a dynamic array, or an associative
/// array of the nested type.
fn nested_source(
    container: &IrContainer,
    model: &super::CheckedModel<'_>,
    source: usize,
) -> Result<(), IrValidationError> {
    let expected = match &container.element {
        IrContainerElement::Container { key: Some(_), .. } => "associative",
        _ => "dynamic",
    };
    let source = container_kind(model, source, Some(expected))?;
    let compatible = match &container.element {
        IrContainerElement::Container { key, element, .. } => {
            element.compatible_with(&source.element)
                && (key.is_none()
                    || matches!(
                        &source.kind,
                        IrContainerKind::Associative { key: source } if Some(source) == key.as_ref()
                    ))
        }
        _ => false,
    };
    if compatible {
        Ok(())
    } else {
        Err(IrValidationError::new(
            "container",
            "recursive queue operation has an incompatible source container",
        ))
    }
}

fn nested_element(container: &IrContainer, depth: usize) -> Option<&IrContainerElement> {
    let mut element = &container.element;
    for _ in 1..depth {
        let IrContainerElement::Container { element: next, .. } = element else {
            return None;
        };
        element = next;
    }
    Some(element)
}

fn nested_packed_element(container: &IrContainer, depth: usize) -> bool {
    nested_element(container, depth).is_some_and(IrContainerElement::is_packed)
}

fn nested_real_element(container: &IrContainer, depth: usize) -> bool {
    nested_element(container, depth).is_some_and(IrContainerElement::is_real)
}

pub(super) fn nested_string_element(container: &IrContainer, depth: usize) -> bool {
    nested_element(container, depth).is_some_and(IrContainerElement::is_string)
}

pub(super) fn nested_chandle_element(container: &IrContainer, depth: usize) -> bool {
    nested_element(container, depth).is_some_and(IrContainerElement::is_handle)
}

pub(super) fn container_kind<'a>(
    model: &'a super::CheckedModel<'_>,
    index: usize,
    expected: Option<&str>,
) -> Result<&'a IrContainer, IrValidationError> {
    let container = model.container(index).ok_or_else(|| {
        IrValidationError::new("container", format!("index {index} is out of bounds"))
    })?;
    let actual = match container.kind {
        IrContainerKind::Dynamic => "dynamic",
        IrContainerKind::Queue { .. } => "queue",
        IrContainerKind::Associative { .. } => "associative",
    };
    if let Some(expected) = expected.filter(|expected| *expected != actual) {
        return Err(IrValidationError::new(
            "container",
            format!("index {index} refers to {actual}, expected {expected}"),
        ));
    }
    Ok(container)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_array_capture_names_round_trip() {
        for index in [0, 7, 40_000] {
            assert_eq!(
                fixed_array_capture_index(&fixed_array_capture_name(index)),
                Some(index)
            );
        }
        for name in [
            "_llg_array_",
            "_llg_array_07",
            "_llg_array_+7",
            "_llg_arrays_7",
        ] {
            assert_eq!(fixed_array_capture_index(name), None, "{name}");
        }
    }

    fn int() -> IrContainerElement {
        IrContainerElement::Packed {
            width: 32,
            signed: true,
            two_state: true,
        }
    }

    fn queue_of(
        type_id: u64,
        maximum: Option<u64>,
        element: IrContainerElement,
    ) -> IrContainerElement {
        IrContainerElement::Container {
            type_id,
            kind: NESTED_QUEUE_KIND.into(),
            key: None,
            maximum_elements: maximum.and_then(std::num::NonZeroU64::new),
            element: Box::new(element),
        }
    }

    /// SV 6.22.2: nested containers declared apart are equivalent by
    /// structure; a nested queue bound only matters to the storage.
    #[test]
    fn element_equivalence_follows_6_22_2() {
        let a = queue_of(1, None, queue_of(2, None, int()));
        let b = queue_of(7, None, queue_of(8, None, int()));
        assert!(a.equivalent_to(&b) && a.same_storage_as(&b));
        let bounded = queue_of(7, Some(2), queue_of(8, None, int()));
        assert!(a.equivalent_to(&bounded) && !a.same_storage_as(&bounded));
        let unsigned = queue_of(
            7,
            None,
            queue_of(
                8,
                None,
                IrContainerElement::Packed {
                    width: 32,
                    signed: false,
                    two_state: true,
                },
            ),
        );
        assert!(!a.equivalent_to(&unsigned));
        let row = |dimensions| IrContainerElement::FixedArray {
            dimensions,
            element: Box::new(int()),
        };
        assert!(row(vec![(1, 2)]).equivalent_to(&row(vec![(0, 1)])));
        assert!(!row(vec![(1, 2)]).equivalent_to(&row(vec![(0, 2)])));
        let record = |type_id| IrContainerElement::Aggregate {
            type_id,
            members: Vec::new(),
        };
        assert!(!record(3).equivalent_to(&record(4)));
        assert!(record(3).equivalent_to(&record(3)));
    }
}
