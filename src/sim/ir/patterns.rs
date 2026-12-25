//! Assignment-pattern formatting of typed values (`%p`/`%0p`, SV 21.2.1.7).
//!
//! A pattern argument names its value's storage and a display type from
//! [`super::IrModel::pattern_types`]. The runtime walks the storage with the
//! emitted type tables; the value is only read and the result is an owned
//! string. Class handles are walked through their dynamic class layout in
//! [`super::IrModel::pattern_classes`].
use super::*;

/// One member of a structure, union or class display type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrPatternMember {
    pub(in crate::sim) name: String,
    /// Index into [`super::IrModel::pattern_types`].
    pub(in crate::sim) ty: usize,
}

/// One enumeration member: its name and exact four-state value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrPatternEnumMember {
    pub(in crate::sim) name: String,
    pub(in crate::sim) bits: Vec<u64>,
    pub(in crate::sim) x: Vec<u64>,
    pub(in crate::sim) z: Vec<u64>,
}

/// Where one array pattern is followed by a space after a closing brace
/// ([`IrPatternType::spacing`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrPatternSpacing {
    /// After the array wherever it is printed.
    pub(in crate::sim) close: bool,
    /// After the array where it is an element or a member, not the printed
    /// value itself nor a member of a record that is itself a member
    /// ([`IrPatternPlace::InnerMember`]).
    pub(in crate::sim) nested: bool,
    /// After each row of an inner dimension of a fixed array.
    pub(in crate::sim) rows: bool,
    /// A fixed array of records whose members are all
    /// [`IrPatternType::bit_like`]: in the pattern of a bit-like value
    /// ([`IrPattern::bits`]) after each innermost row, the array itself
    /// when it has one dimension; in any other pattern only after the
    /// array where it is an element of a queue, dynamic or associative
    /// array.
    pub(in crate::sim) records: bool,
}

/// Display type of one value. `width` is the packed or flattened width of a
/// value that may be stored as packed bits (zero when it never is).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrPatternType {
    Packed {
        width: u32,
        signed: bool,
        enum_members: Vec<IrPatternEnumMember>,
    },
    PackedStruct {
        width: u32,
        members: Vec<IrPatternMember>,
    },
    Real {
        shortreal: bool,
        width: u32,
    },
    String,
    /// Fixed unpacked array; `bounds` are the declared (left, right) ranges,
    /// outermost first.
    FixedArray {
        width: u32,
        bounds: Vec<(i32, i32)>,
        element: usize,
    },
    Struct {
        width: u32,
        members: Vec<IrPatternMember>,
    },
    Union {
        width: u32,
        members: Vec<IrPatternMember>,
    },
    Queue {
        element: usize,
    },
    Dynamic {
        element: usize,
    },
    Associative {
        element: usize,
        /// Whether the keys are chandles, which print as chandle values do.
        chandle_key: bool,
    },
    Class,
    Chandle,
    Event,
    VirtualInterface,
    Process,
}

impl IrPatternType {
    /// Packed or flattened width of a value of this type.
    pub(in crate::sim) fn width(&self) -> u32 {
        match self {
            Self::Packed { width, .. }
            | Self::PackedStruct { width, .. }
            | Self::Real { width, .. }
            | Self::FixedArray { width, .. }
            | Self::Struct { width, .. }
            | Self::Union { width, .. } => *width,
            _ => 0,
        }
    }

    /// Where the full (`%p`) pattern of a non-empty value of this array type
    /// is followed by one space after a closing brace, as the
    /// industry-standard formatter prints it (the clause leaves white space
    /// to the implementation, decision S24-D2). An associative array always
    /// has it; a queue or dynamic array has it unless its elements are
    /// unpacked arrays; a fixed array (all its unpacked dimensions together)
    /// has it when its element is [`Self::plain_fixed_element`] other than
    /// a record, by [`IrPatternSpacing::records`] when its element is such
    /// a record, and only where it is an element or a member of a record
    /// that is not itself a member ([`IrPatternPlace`]) when its element is
    /// a container or another record; the rows of its inner dimensions have
    /// it when its element is a container. Other types never do.
    pub(in crate::sim) fn spacing(&self, types: &[IrPatternType]) -> IrPatternSpacing {
        let at = |index: usize| types.get(index);
        let close = IrPatternSpacing {
            close: true,
            ..IrPatternSpacing::default()
        };
        match self {
            Self::Associative { .. } => close,
            Self::Queue { element } | Self::Dynamic { element }
                if at(*element).is_some_and(|element| !element.is_unpacked_array()) =>
            {
                close
            }
            Self::FixedArray { element, .. } => match at(*element) {
                Some(element @ (Self::Struct { .. } | Self::Union { .. }))
                    if element.plain_fixed_element(types) =>
                {
                    IrPatternSpacing {
                        records: true,
                        ..IrPatternSpacing::default()
                    }
                }
                Some(element) if element.plain_fixed_element(types) => close,
                Some(Self::Queue { .. } | Self::Dynamic { .. } | Self::Associative { .. }) => {
                    IrPatternSpacing {
                        nested: true,
                        rows: true,
                        ..IrPatternSpacing::default()
                    }
                }
                Some(Self::Struct { .. } | Self::Union { .. }) => IrPatternSpacing {
                    nested: true,
                    ..IrPatternSpacing::default()
                },
                _ => IrPatternSpacing::default(),
            },
            _ => IrPatternSpacing::default(),
        }
    }

    /// A fixed-array element whose array pattern ends with a space: a
    /// non-enum packed value, a real, a string or a chandle, or an unpacked
    /// structure or union whose members are all [`Self::bit_like`]. Enums,
    /// events, class and interface handles, containers and records holding a
    /// string, an event, a handle or a container are not.
    pub(in crate::sim) fn plain_fixed_element(&self, types: &[IrPatternType]) -> bool {
        match self {
            Self::Packed { enum_members, .. } => enum_members.is_empty(),
            Self::PackedStruct { .. } | Self::Real { .. } | Self::String | Self::Chandle => true,
            Self::Struct { members, .. } | Self::Union { members, .. } => {
                Self::members_bit_like(members, types)
            }
            _ => false,
        }
    }

    /// A record member kept as plain bits: packed values (enums included),
    /// reals, chandles, and records or fixed arrays of those.
    pub(in crate::sim) fn bit_like(&self, types: &[IrPatternType]) -> bool {
        match self {
            Self::Packed { .. } | Self::PackedStruct { .. } | Self::Real { .. } | Self::Chandle => {
                true
            }
            Self::Struct { members, .. } | Self::Union { members, .. } => {
                Self::members_bit_like(members, types)
            }
            Self::FixedArray { element, .. } => types
                .get(*element)
                .is_some_and(|element| element.bit_like(types)),
            _ => false,
        }
    }

    fn members_bit_like(members: &[IrPatternMember], types: &[IrPatternType]) -> bool {
        members.iter().all(|member| {
            types
                .get(member.ty)
                .is_some_and(|member| member.bit_like(types))
        })
    }

    /// Whether a value of this [`Self::bit_like`] type holds a fixed array
    /// spaced by [`IrPatternSpacing::records`]. Bit-like types hold no
    /// class or container, so the walk ends.
    pub(in crate::sim) fn holds_record_array(&self, types: &[IrPatternType]) -> bool {
        self.spacing(types).records
            || self.children().into_iter().any(|child| {
                types
                    .get(child)
                    .is_some_and(|child| child.holds_record_array(types))
            })
    }

    fn is_unpacked_array(&self) -> bool {
        matches!(
            self,
            Self::FixedArray { .. }
                | Self::Queue { .. }
                | Self::Dynamic { .. }
                | Self::Associative { .. }
        )
    }

    fn children(&self) -> Vec<usize> {
        match self {
            Self::PackedStruct { members, .. }
            | Self::Struct { members, .. }
            | Self::Union { members, .. } => members.iter().map(|member| member.ty).collect(),
            Self::FixedArray { element, .. }
            | Self::Queue { element }
            | Self::Dynamic { element }
            | Self::Associative { element, .. } => vec![*element],
            _ => Vec::new(),
        }
    }
}

/// Storage of one class property, matching its object field slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrPatternStorage {
    Packed,
    Real,
    String,
    Handle,
    /// An owned descriptor-backed native record value.
    Value,
    /// An owned container; packed or value elements per its element type.
    PackedContainer,
    ValueContainer,
}

/// One property of a class display layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrPatternField {
    pub(in crate::sim) name: String,
    pub(in crate::sim) ty: usize,
    pub(in crate::sim) storage: IrPatternStorage,
    /// A record value's companion containers (SIM-011): the hidden fields
    /// that follow it, which hold its queue, dynamic and associative
    /// members in the order the walk reaches their slots.
    pub(in crate::sim) companions: usize,
}

/// Display layout of one class: every property in object field order (base
/// class properties first).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrPatternClass {
    pub(in crate::sim) fields: Vec<IrPatternField>,
}

/// The storage a pattern argument reads.
#[derive(Clone, Debug, PartialEq)]
pub enum IrPatternSource {
    /// A packed scalar or an aggregate in its packed transport, evaluated
    /// once.
    Packed(IrExpr),
    /// A class, chandle or virtual-interface handle.
    Handle(IrChandleExpr),
    /// A whole container, read in place (index into
    /// [`super::IrModel::containers`]).
    Container(usize),
    /// The cells of a whole descriptor array or of one of its rows, read in
    /// place: a value wider than a packed transport can hold. The type is a
    /// fixed array of exactly those cells.
    Cells(IrFixedArrayCells),
}

/// `%p` text of one value.
#[derive(Clone, Debug, PartialEq)]
pub struct IrPattern {
    pub(in crate::sim) source: IrPatternSource,
    pub(in crate::sim) ty: usize,
    /// `%0p`: positional members and `,` separators.
    pub(in crate::sim) abbreviated: bool,
    /// Where the value sits in the pattern a template writes around it.
    pub(in crate::sim) place: IrPatternPlace,
    /// The printed value (the template's, for a value it writes around) is
    /// a [`IrPatternType::bit_like`] value that is not read as an element
    /// of a queue, dynamic or associative array: the industry-standard
    /// formatter spaces its fixed arrays of records otherwise
    /// ([`IrPatternSpacing::records`]).
    pub(in crate::sim) bits: bool,
}

/// Where a pattern's value sits in the printed value, which decides the
/// space after a fixed array of containers or records
/// ([`IrPatternSpacing::nested`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrPatternPlace {
    /// The printed value itself.
    Value,
    /// An element, or a member of the printed value or of an element.
    Nested,
    /// A member of a record that is itself a member of a record or object.
    InnerMember,
}

impl IrPattern {
    pub(in crate::sim) fn validate(
        &self,
        model: &CheckedModel<'_>,
        path: IrPath<'_>,
    ) -> Result<(), IrValidationError> {
        let Some(ty) = model.pattern_types.get(self.ty) else {
            return Err(IrValidationError::new(
                path,
                "pattern type index out of range",
            ));
        };
        match &self.source {
            IrPatternSource::Packed(value) => {
                if value.is_real() || value.width != ty.width() {
                    return Err(IrValidationError::new(
                        path,
                        "pattern packed source width differs from its type",
                    ));
                }
                Ok(())
            }
            // Handle reads are checked with their enclosing formals.
            IrPatternSource::Handle(_) => Ok(()),
            IrPatternSource::Container(index) => {
                if model.container(*index).is_none() {
                    return Err(IrValidationError::new(
                        path,
                        "pattern container out of range",
                    ));
                }
                Ok(())
            }
            IrPatternSource::Cells(cells) => {
                let shape = cells.shape(model);
                let array = model.arrays.get(cells.array);
                let matches = match (ty, shape, array) {
                    (
                        IrPatternType::FixedArray {
                            bounds, element, ..
                        },
                        Some(shape),
                        Some(array),
                    ) => {
                        let total = bounds.iter().try_fold(1u64, |total, (left, right)| {
                            total.checked_mul(u64::from(left.abs_diff(*right)) + 1)
                        });
                        array.sparse()
                            && total == Some(shape.cells)
                            && model
                                .pattern_types
                                .get(*element)
                                .is_some_and(|element| element.width() == array.elem_width)
                    }
                    _ => false,
                };
                if !matches {
                    return Err(IrValidationError::new(
                        path,
                        "pattern cells differ from their fixed-array type",
                    ));
                }
                Ok(())
            }
        }
    }

    /// Whether printing walks the contents of a class object, whose
    /// properties change without any named storage being written.
    pub(in crate::sim) fn reaches_class(&self, model: &IrModel) -> bool {
        let mut pending = vec![self.ty];
        let mut seen = vec![false; model.pattern_types.len()];
        while let Some(index) = pending.pop() {
            let Some(ty) = model.pattern_types.get(index) else {
                continue;
            };
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            if matches!(ty, IrPatternType::Class) {
                return true;
            }
            pending.extend(ty.children());
        }
        false
    }

    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        match &self.source {
            IrPatternSource::Packed(value) => visit(value),
            IrPatternSource::Handle(value) => value.expressions(visit),
            IrPatternSource::Container(_) => {}
            IrPatternSource::Cells(cells) => cells.expressions(visit),
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        match &mut self.source {
            IrPatternSource::Packed(value) => visit(value),
            IrPatternSource::Handle(value) => value.expressions_mut(visit),
            IrPatternSource::Container(_) => {}
            IrPatternSource::Cells(cells) => cells.expressions_mut(visit),
        }
    }
}

/// Check that every pattern type reference is in range and acyclic, and that
/// class layouts name existing types.
pub(in crate::sim) fn validate_pattern_tables(model: &IrModel) -> Result<(), IrValidationError> {
    for (index, ty) in model.pattern_types.iter().enumerate() {
        for child in ty.children() {
            // Types are interned children-first, so a reference always
            // points to an earlier entry and the tables cannot be cyclic.
            if child >= index {
                return Err(IrValidationError::new(
                    format_args!("pattern_types[{index}]"),
                    "pattern type refers to itself or a later type",
                ));
            }
        }
    }
    if !model.pattern_classes.is_empty() && model.pattern_classes.len() != model.classes.len() {
        return Err(IrValidationError::new(
            "pattern_classes",
            "class display layouts must cover every class",
        ));
    }
    for (index, class) in model.pattern_classes.iter().enumerate() {
        if class.fields.len() != model.classes[index].fields.len() {
            return Err(IrValidationError::new(
                format_args!("pattern_classes[{index}]"),
                "class display layout differs from the object layout",
            ));
        }
        if class
            .fields
            .iter()
            .any(|field| field.ty >= model.pattern_types.len())
        {
            return Err(IrValidationError::new(
                format_args!("pattern_classes[{index}]"),
                "class display field type out of range",
            ));
        }
    }
    Ok(())
}
