//! `%p`/`%0p` arguments (SV 21.2.1.7).
//!
//! A pattern argument keeps its value's own storage: a packed scalar or an
//! aggregate in its packed transport, a whole container, or a handle. A
//! record with string, real, handle or container leaves has no single
//! storage; its pattern is a format template whose holes are the record's
//! leaves, read through the ordinary record leaf reads. The display type of
//! each value is interned in `IrModel::pattern_types`, children first.
use super::*;
use crate::sim::codegen::lowering::collection::aggregate_path_suffix;
use crate::sim::codegen::lowering::collection::native_values::LeafValue;
use crate::sim::ir::{
    IrFixedArrayCells, IrPattern, IrPatternClass, IrPatternEnumMember, IrPatternField,
    IrPatternMember, IrPatternPlace, IrPatternSource, IrPatternStorage, IrPatternType,
};

impl Codegen<'_> {
    /// Lower the argument of a `%p`/`%0p` conversion. Strings, reals and
    /// plain packed values keep the scalar formatter; every other value is
    /// rendered by the pattern walker into conversion text.
    pub(in super::super) fn lower_pattern_arg(
        &mut self,
        path: &str,
        node: NodeId,
        abbreviated: bool,
    ) -> Result<IrDisplayArg, String> {
        let Some(descriptor) = self.query_descriptor(node).cloned() else {
            return self.lower_format_arg(path, node);
        };
        match &descriptor.shape {
            TypeShape::String | TypeShape::Real { .. } => return self.lower_format_arg(path, node),
            TypeShape::PackedAtom { .. } if self.enum_metadata_for_expr(node).is_none() => {
                return self.lower_format_arg(path, node)
            }
            _ => {}
        }
        let unsupported = |error: String| {
            format!(
                "%p of a value of type `{}` in `{path}` is not supported: {error}",
                descriptor.name
            )
        };
        if let TypeShape::Opaque { kind } = &descriptor.shape {
            if kind == "Event" {
                // An event is an identity with no printable state.
                return Ok(IrDisplayArg::Text(IrStringExpr::Literal(b"event".to_vec())));
            }
        }
        let ty = self
            .pattern_type_for_expr(node, &descriptor)
            .map_err(unsupported)?;
        let bits = self.pattern_bits(node, ty);
        let pattern = |source| {
            IrDisplayArg::Text(IrStringExpr::Pattern(Box::new(IrPattern {
                source,
                ty,
                abbreviated,
                place: IrPatternPlace::Value,
                bits,
            })))
        };
        match &descriptor.shape {
            TypeShape::Opaque { .. } => {
                let handle = self.lower_chandle(path, node).map_err(unsupported)?;
                return Ok(pattern(IrPatternSource::Handle(handle)));
            }
            TypeShape::Container { .. } => {
                let Some(container) = self.container_of(node) else {
                    return self
                        .container_value_pattern(path, node)
                        .map_err(&unsupported)?
                        .map(|(prelude, temporary)| {
                            let text = pattern(IrPatternSource::Container(temporary));
                            match (prelude.is_empty(), text) {
                                (false, IrDisplayArg::Text(text)) => {
                                    IrDisplayArg::Text(Self::string_after_statements(prelude, text))
                                }
                                (_, text) => text,
                            }
                        })
                        .ok_or_else(|| {
                            self.record_result_member_error(node, path)
                                .unwrap_or_else(|| {
                                    unsupported(
                                    "only a whole queue, dynamic or associative array, a queue \
                                     slice or a call result can be printed"
                                        .to_owned(),
                                )
                                })
                        });
                };
                // A member of a record element read after an effect of the
                // statement is bound where the argument is read (decision
                // EO-D4), and a computed handle that selects the array is
                // evaluated there.
                let mut bindings = self.take_placed_interface_bindings(node);
                if let Some(handles) = self.take_receiver_root(node) {
                    let mut statements = handles;
                    statements.extend(bindings.unwrap_or_default());
                    bindings = Some(statements);
                }
                let text = pattern(IrPatternSource::Container(container.ir));
                return Ok(match (bindings, text) {
                    (Some(bindings), IrDisplayArg::Text(text)) => {
                        IrDisplayArg::Text(Self::string_after_statements(bindings, text))
                    }
                    (_, text) => text,
                });
            }
            _ => {}
        }
        // A fixed array of native elements is container storage; a row or
        // slice of one is copied into a temporary before the statement, which
        // a report read again later (`$monitor`, `$strobe`) cannot use.
        if matches!(descriptor.shape, TypeShape::FixedArray { .. }) {
            if let Some(container) = self.container_of(node) {
                return Ok(pattern(IrPatternSource::Container(container.ir)));
            }
            // A member array a native value holds in one slot prints from
            // a copy made where the argument is read.
            if !self.deferred_display_args {
                if let Some((copy, statements)) = self.native_slot_copy(node)? {
                    let text = pattern(IrPatternSource::Container(copy));
                    return Ok(match text {
                        IrDisplayArg::Text(text) => {
                            IrDisplayArg::Text(Self::string_after_statements(statements, text))
                        }
                        text => text,
                    });
                }
            }
            if self.container_call_prelude.is_some()
                && !self.deferred_display_args
                && self.side_effect_free(node)
            {
                if let Some((view, _, count)) = self.fixed_view_slice(path, node)? {
                    let temporary = self.selection_temporary(view, node, count);
                    let build = self.lower_container_into(path, node, temporary, node)?;
                    let prelude = self
                        .container_call_prelude
                        .as_mut()
                        .ok_or("container call prelude closed while lowering its operand")?;
                    prelude.push(IrStmt::Container(Box::new(IrContainerStmt::Declare(
                        temporary,
                    ))));
                    prelude.push(build);
                    return Ok(pattern(IrPatternSource::Container(temporary)));
                }
            }
        }
        let width = self.model.pattern_types[ty].width();
        if let Some(image) = self
            .record_column_array(node)
            .map(|column| column.ir)
            .and_then(|column| self.column_image(column))
        {
            return Ok(pattern(IrPatternSource::Packed(image)));
        }
        if width != 0 {
            if let Ok(value) = self.lower_expr(path, node) {
                if !value.is_real() && value.width == width {
                    return Ok(pattern(IrPatternSource::Packed(value)));
                }
            }
        }
        if let Some(array) = self.whole_real_array(node) {
            return self
                .real_array_pattern(path, &array, abbreviated)
                .map_err(unsupported);
        }
        if let TypeShape::Aggregate(_) | TypeShape::FixedArray { .. } = &descriptor.shape {
            if let Some(reads) = self.record_leaf_reads_in_place(path, node)? {
                return self
                    .record_pattern(path, &descriptor, reads, (abbreviated, bits))
                    .map_err(unsupported);
            }
            if let Some(reads) = self.element_member_leaf_reads(path, node)? {
                return self
                    .record_pattern(path, &descriptor, reads, (abbreviated, bits))
                    .map_err(unsupported);
            }
            // A record element whose member array moves as one is copied
            // before the statement, as a fixed-array element is.
            if self.container_call_prelude.is_some()
                && !self.deferred_display_args
                && self.side_effect_free(node)
            {
                let mut setup = Vec::new();
                if let Some(reads) = self.record_leaf_reads(path, node, &mut setup)? {
                    self.container_call_prelude
                        .as_mut()
                        .ok_or("container call prelude closed while lowering its operand")?
                        .append(&mut setup);
                    return self
                        .record_pattern(path, &descriptor, reads, (abbreviated, bits))
                        .map_err(unsupported);
                }
            }
        }
        if let Some(cells) = self.pattern_cells(path, node, ty)? {
            return Ok(pattern(IrPatternSource::Cells(cells)));
        }
        if let Some(view) = self.element_pattern_view(path, node, &descriptor)? {
            return Ok(pattern(IrPatternSource::Container(view)));
        }
        Err(unsupported(
            "its storage cannot be read as one value here".to_owned(),
        ))
    }

    /// [`IrPattern::bits`] of the `%p` value `node` of display type `ty`:
    /// set where it decides a space, for a bit-like value holding a fixed
    /// array of bit-like records that is not an element of a queue,
    /// dynamic or associative array.
    fn pattern_bits(&self, node: NodeId, ty: usize) -> bool {
        let types = &self.model.pattern_types;
        types[ty].bit_like(types)
            && types[ty].holds_record_array(types)
            && !self.selects_container_element(node)
    }

    /// Whether `node` is an element of a queue, dynamic or associative
    /// array: its last index selects that array's element.
    fn selects_container_element(&self, node: NodeId) -> bool {
        let NodeKind::Expr(ExprKind::ArraySelect { base, indices }) =
            self.kind(self.p30_unwrap_cast(node))
        else {
            return false;
        };
        let Some(mut descriptor) = self.query_descriptor(*base) else {
            return false;
        };
        let mut container = false;
        let mut left = indices.len();
        while left > 0 {
            match &descriptor.shape {
                TypeShape::Container { element, .. } => {
                    container = true;
                    left -= 1;
                    descriptor = element;
                }
                TypeShape::FixedArray {
                    dimensions,
                    element,
                } => {
                    container = false;
                    left = left.saturating_sub(dimensions.len());
                    descriptor = element;
                }
                _ => return false,
            }
        }
        container
    }

    /// The temporary holding a queue, dynamic or associative array value
    /// that names no container (a queue slice, a call result, a conditional
    /// operator), and what
    /// builds it where the argument is read: nothing when a statement or a
    /// report evaluator builds it first, which a value without side effects
    /// allows. `None` for any other value.
    fn container_value_pattern(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<(Vec<IrStmt>, usize)>, String> {
        let source = self.p30_unwrap_cast(node);
        let temporary = match self.kind(source) {
            NodeKind::Expr(ExprKind::PartSelect { base, .. }) => {
                match self.container_of(self.p30_unwrap_cast(*base)) {
                    Some(base) => self.container_temporary_like(base.ir),
                    None => return Ok(None),
                }
            }
            NodeKind::FuncCall { .. } | NodeKind::MethodCall { .. } => {
                match self.call_result_temporary(source)? {
                    Some(temporary) => temporary,
                    None => return Ok(None),
                }
            }
            // The selected alternative, or both merged (SV 11.4.11), copied
            // as a conditional assignment copies it.
            _ if self.is_conditional(source) => match self.container_valued_temporary(node)? {
                Some(temporary) => temporary,
                None => return Ok(None),
            },
            _ => return Ok(None),
        };
        let build = vec![
            IrStmt::Container(Box::new(IrContainerStmt::Declare(temporary))),
            self.lower_container_into(path, node, temporary, node)?,
        ];
        let early = self.side_effect_free(node);
        if self.deferred_display_args {
            if !early {
                return Err(
                    "a `$strobe` or `$monitor` argument is read when the report prints; assign \
                     it to a variable first"
                        .to_owned(),
                );
            }
            self.deferred_prelude.extend(build);
            return Ok(Some((Vec::new(), temporary)));
        }
        if early {
            if let Some(prelude) = self.container_call_prelude.as_mut() {
                prelude.extend(build);
                return Ok(Some((Vec::new(), temporary)));
            }
        }
        Ok(Some((build, temporary)))
    }

    /// A whole descriptor array, or a row of one, too wide for its packed
    /// transport: printed from its cells in place.
    fn pattern_cells(
        &mut self,
        path: &str,
        node: NodeId,
        ty: usize,
    ) -> Result<Option<IrFixedArrayCells>, String> {
        let Some((_, cells)) = self.fixed_array_cells(path, node)? else {
            return Ok(None);
        };
        let array = &self.model.arrays[cells.array];
        let IrPatternType::FixedArray {
            bounds, element, ..
        } = &self.model.pattern_types[ty]
        else {
            return Ok(None);
        };
        let total = bounds.iter().try_fold(1u64, |total, (left, right)| {
            total.checked_mul(u64::from(left.abs_diff(*right)) + 1)
        });
        let fits = array.sparse()
            && total == cells.shape(&self.model).map(|shape| shape.cells)
            && self.model.pattern_types[*element].width() == array.elem_width;
        Ok(fits.then_some(cells))
    }

    /// A whole real fixed array, which keeps `double` cells.
    fn whole_real_array(&self, node: NodeId) -> Option<ArrayInfo> {
        let target = match self.kind(node) {
            NodeKind::Expr(ExprKind::Ref {
                target: Some(target),
            }) => *target,
            _ => node,
        };
        self.array_globals
            .get(&target)
            .filter(|array| array.real && self.model.arrays[array.ir].real)
            .cloned()
    }

    /// A real fixed array: a template with one `%p` hole per element, read
    /// by its declared indices.
    fn real_array_pattern(
        &mut self,
        path: &str,
        array: &ArrayInfo,
        abbreviated: bool,
    ) -> Result<IrDisplayArg, String> {
        let total = array.dims.iter().try_fold(1u64, |total, (left, right)| {
            total.checked_mul(u64::from(left.abs_diff(*right)) + 1)
        });
        if total.is_none_or(|total| total > PATTERN_TEMPLATE_ELEMENT_LIMIT) {
            return Err(format!(
                "a real array pattern prints at most {PATTERN_TEMPLATE_ELEMENT_LIMIT} elements"
            ));
        }
        let arr = self.reference_array(array.ir);
        let mut format = Vec::new();
        let mut args = Vec::new();
        let mut indices = Vec::new();
        real_array_template(
            arr,
            &array.dims,
            &mut indices,
            abbreviated,
            &mut format,
            &mut args,
        );
        // The space after a fixed array of reals (decision S24-D2).
        let real = IrPatternType::Real {
            shortreal: false,
            width: 64,
        };
        if !abbreviated && real.plain_fixed_element(&[]) {
            format.push(b' ');
        }
        Ok(IrDisplayArg::Text(IrStringExpr::Format {
            format: Box::new(IrStringExpr::Literal(format)),
            args,
            scope: self.display_path(path).to_owned(),
            run_time: None,
            time_unit_fs: 0,
        }))
    }

    /// A record with native leaves: a template with one `%p` hole per leaf.
    /// `(abbreviated, bits)`: the `%0p` form and [`IrPattern::bits`] of the
    /// record.
    fn record_pattern(
        &mut self,
        path: &str,
        descriptor: &TypeDescriptor,
        reads: Vec<(Vec<AggregatePathPart>, LeafValue)>,
        form: (bool, bool),
    ) -> Result<IrDisplayArg, String> {
        let mut leaves: HashMap<Vec<AggregatePathPart>, LeafValue> = reads.into_iter().collect();
        let mut format = Vec::new();
        let mut args = Vec::new();
        let mut leaf_path = Vec::new();
        self.record_template(
            descriptor,
            &mut leaf_path,
            &mut leaves,
            form,
            &mut format,
            &mut args,
        )?;
        Ok(IrDisplayArg::Text(IrStringExpr::Format {
            format: Box::new(IrStringExpr::Literal(format)),
            args,
            scope: self.display_path(path).to_owned(),
            run_time: None,
            time_unit_fs: 0,
        }))
    }

    fn record_template(
        &mut self,
        descriptor: &TypeDescriptor,
        path: &mut Vec<AggregatePathPart>,
        leaves: &mut HashMap<Vec<AggregatePathPart>, LeafValue>,
        (abbreviated, bits): (bool, bool),
        format: &mut Vec<u8>,
        args: &mut Vec<IrDisplayArg>,
    ) -> Result<(), String> {
        let separator: &[u8] = if abbreviated { b"," } else { b", " };
        // Below the printed value itself, a leaf is an element or a member.
        let place = pattern_place(path);
        if let Some(leaf) = leaves.remove(path.as_slice()) {
            let needs_type = self.pattern_needs_type(descriptor);
            // An integral member prints its decimal digits alone: only a
            // top-level `%p` argument takes the automatic `%d` field
            // (decision S24-D2).
            let plain_packed = matches!(leaf, LeafValue::Packed(_)) && !needs_type;
            format.extend_from_slice(if plain_packed {
                b"%0d"
            } else if abbreviated {
                b"%0p"
            } else {
                b"%p"
            });
            let typed = |codegen: &mut Self, source| -> Result<IrDisplayArg, String> {
                let ty = codegen.pattern_type(descriptor)?;
                Ok(IrDisplayArg::Text(IrStringExpr::Pattern(Box::new(
                    IrPattern {
                        source,
                        ty,
                        abbreviated,
                        place,
                        bits,
                    },
                ))))
            };
            args.push(match leaf {
                LeafValue::Packed(value) if needs_type => {
                    typed(self, IrPatternSource::Packed(value))?
                }
                LeafValue::Packed(value) => IrDisplayArg::Packed(value),
                LeafValue::Real(value) => IrDisplayArg::Real(value),
                LeafValue::String(value) => IrDisplayArg::String(value),
                LeafValue::Chandle(value) => {
                    if matches!(&descriptor.shape, TypeShape::Opaque { kind } if kind == "Event") {
                        IrDisplayArg::Text(IrStringExpr::Literal(b"event".to_vec()))
                    } else {
                        typed(self, IrPatternSource::Handle(value))?
                    }
                }
                LeafValue::Slot(..) => {
                    return Err("record pattern reads a fixed member array in place".to_owned())
                }
                LeafValue::Nested(..) => {
                    return Err(
                        "record pattern reads an array nested in a member array in place"
                            .to_owned(),
                    )
                }
                LeafValue::Container(container) => {
                    typed(self, IrPatternSource::Container(container))?
                }
            });
            return Ok(());
        }
        match &descriptor.shape {
            TypeShape::Aggregate(layout)
                if matches!(
                    layout.kind,
                    AggregateKind::UnpackedStruct | AggregateKind::UnpackedUnion
                ) =>
            {
                let union = layout.kind == AggregateKind::UnpackedUnion;
                format.extend_from_slice(b"'{");
                for (index, member) in layout.members.iter().enumerate() {
                    if union && index > 0 {
                        break;
                    }
                    if index > 0 {
                        format.extend_from_slice(separator);
                    }
                    if !abbreviated {
                        format.extend_from_slice(member.name.as_bytes());
                        format.push(b':');
                    }
                    path.push(AggregatePathPart::Member(member.name.clone()));
                    let result = self.record_template(
                        &member.descriptor,
                        path,
                        leaves,
                        (abbreviated, bits),
                        format,
                        args,
                    );
                    path.pop();
                    result?;
                }
                format.push(b'}');
                Ok(())
            }
            TypeShape::FixedArray {
                dimensions,
                element,
            } => {
                let ty = self.pattern_type(descriptor)?;
                let spacing = self.model.pattern_types[ty].spacing(&self.model.pattern_types);
                // A template array is never an element of a queue, dynamic
                // or associative array, so records space only innermost
                // rows of a bit-like value.
                let rows = match (abbreviated, spacing.rows, spacing.records && bits) {
                    (true, ..) => TemplateRows::None,
                    (false, true, _) => TemplateRows::Inner,
                    (false, false, true) => TemplateRows::Innermost,
                    (false, false, false) => TemplateRows::None,
                };
                self.record_array_template(
                    dimensions,
                    element,
                    path,
                    leaves,
                    (abbreviated, bits, rows, false),
                    format,
                    args,
                )?;
                let whole_row = rows == TemplateRows::Innermost && dimensions.len() == 1;
                if !abbreviated
                    && (spacing.close
                        || whole_row
                        || (place == IrPatternPlace::Nested && spacing.nested))
                {
                    format.push(b' ');
                }
                Ok(())
            }
            _ => Err(format!(
                "record leaf `{}` of type `{}` has no readable value",
                aggregate_path_suffix(path),
                descriptor.name
            )),
        }
    }

    /// The rows of `dimensions` of a member array; `(abbreviated, bits,
    /// rows, row)`: the `%0p` form, [`IrPattern::bits`], which inner rows
    /// are followed by a space ([`IrPatternType::spacing`]) and whether
    /// this is such a row.
    #[allow(clippy::too_many_arguments)]
    fn record_array_template(
        &mut self,
        dimensions: &[(i32, i32)],
        element: &TypeDescriptor,
        path: &mut Vec<AggregatePathPart>,
        leaves: &mut HashMap<Vec<AggregatePathPart>, LeafValue>,
        (abbreviated, bits, rows, row): (bool, bool, TemplateRows, bool),
        format: &mut Vec<u8>,
        args: &mut Vec<IrDisplayArg>,
    ) -> Result<(), String> {
        let Some(((left, right), inner)) = dimensions.split_first() else {
            return self.record_template(element, path, leaves, (abbreviated, bits), format, args);
        };
        format.extend_from_slice(b"'{");
        let step: i32 = if left <= right { 1 } else { -1 };
        let mut index = *left;
        let mut first = true;
        loop {
            if !first {
                format.extend_from_slice(if abbreviated { b"," } else { b", " });
            }
            first = false;
            path.push(AggregatePathPart::Index(index));
            let spaced = match rows {
                TemplateRows::None => false,
                TemplateRows::Inner => !inner.is_empty(),
                TemplateRows::Innermost => inner.len() == 1,
            };
            let result = self.record_array_template(
                inner,
                element,
                path,
                leaves,
                (abbreviated, bits, rows, spaced),
                format,
                args,
            );
            path.pop();
            result?;
            if index == *right {
                break;
            }
            index += step;
        }
        format.push(b'}');
        if row {
            format.push(b' ');
        }
        Ok(())
    }

    /// Whether a packed leaf needs the walker (enum names, packed or
    /// flattened members) rather than the scalar formatter.
    fn pattern_needs_type(&self, descriptor: &TypeDescriptor) -> bool {
        match &descriptor.shape {
            TypeShape::PackedAtom { .. } => self.db.enum_type_metadata(descriptor.id).is_some(),
            TypeShape::Real { .. } | TypeShape::String => false,
            _ => true,
        }
    }

    /// Display type of `node`, using the expression's enum metadata (which
    /// also covers built-in enumerations).
    fn pattern_type_for_expr(
        &mut self,
        node: NodeId,
        descriptor: &TypeDescriptor,
    ) -> Result<usize, String> {
        if let TypeShape::PackedAtom { .. } = descriptor.shape {
            if let Some(metadata) = self.enum_metadata_for_expr(node).cloned() {
                let ty = enum_pattern_type(descriptor, &metadata)?;
                return Ok(self.intern_pattern_type(ty));
            }
        }
        self.pattern_type(descriptor)
    }

    /// Intern the display type of `descriptor` and its children.
    pub(in super::super) fn pattern_type(
        &mut self,
        descriptor: &TypeDescriptor,
    ) -> Result<usize, String> {
        let flat = descriptor.info.width.unwrap_or(0);
        let members = |codegen: &mut Self, layout: &AggregateLayout| {
            layout
                .members
                .iter()
                .map(|member| {
                    Ok(IrPatternMember {
                        name: member.name.clone(),
                        ty: codegen.pattern_type(&member.descriptor)?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()
        };
        let ty = match &descriptor.shape {
            TypeShape::PackedAtom { .. } => match self.db.enum_type_metadata(descriptor.id) {
                Some(metadata) => enum_pattern_type(descriptor, &metadata.clone())?,
                None => IrPatternType::Packed {
                    width: flat,
                    signed: descriptor.info.signed,
                    enum_members: Vec::new(),
                },
            },
            TypeShape::Real { shortreal } => IrPatternType::Real {
                shortreal: *shortreal,
                width: if *shortreal { 32 } else { 64 },
            },
            TypeShape::String => IrPatternType::String,
            TypeShape::Aggregate(layout) => match layout.kind {
                AggregateKind::PackedStruct => IrPatternType::PackedStruct {
                    width: flat,
                    members: members(self, layout)?,
                },
                // A packed union prints its first member, which spans the
                // whole union (SV 21.2.1.7).
                AggregateKind::PackedUnion => match layout.members.first() {
                    Some(member) => return self.pattern_type(&member.descriptor),
                    None => IrPatternType::Packed {
                        width: flat,
                        signed: false,
                        enum_members: Vec::new(),
                    },
                },
                AggregateKind::UnpackedStruct => {
                    let members = members(self, layout)?;
                    let widths = self.member_widths(&members);
                    IrPatternType::Struct {
                        width: widths
                            .and_then(|widths| {
                                widths
                                    .iter()
                                    .try_fold(0u32, |sum, width| sum.checked_add(*width))
                            })
                            .unwrap_or(0),
                        members,
                    }
                }
                AggregateKind::UnpackedUnion => {
                    let members = members(self, layout)?;
                    let widths = self.member_widths(&members);
                    IrPatternType::Union {
                        width: widths
                            .and_then(|widths| widths.into_iter().max())
                            .unwrap_or(0),
                        members,
                    }
                }
                AggregateKind::TaggedUnion => {
                    return Err("tagged unions have no pattern form yet".to_owned())
                }
            },
            TypeShape::FixedArray {
                dimensions,
                element,
            } => {
                let element = self.pattern_type(element)?;
                // The packed transport of a fixed array is its elements'
                // transports, first element most significant.
                let element_width = u64::from(self.model.pattern_types[element].width());
                let width = dimensions
                    .iter()
                    .try_fold(element_width, |total, (left, right)| {
                        total.checked_mul(u64::from(left.abs_diff(*right)) + 1)
                    })
                    .and_then(|width| u32::try_from(width).ok())
                    .unwrap_or(0);
                IrPatternType::FixedArray {
                    width,
                    bounds: dimensions.clone(),
                    element,
                }
            }
            TypeShape::Container { element, array, .. } => {
                let element = self.pattern_type(element)?;
                match array {
                    ArrayKind::Queue { .. } => IrPatternType::Queue { element },
                    ArrayKind::Dynamic => IrPatternType::Dynamic { element },
                    ArrayKind::Associative(index) => {
                        // A class key prints as a handle does.
                        if matches!(index, crate::core::db::AssociativeIndex::Class) {
                            self.ensure_pattern_classes()?;
                        }
                        IrPatternType::Associative {
                            element,
                            chandle_key: matches!(
                                index,
                                crate::core::db::AssociativeIndex::Chandle
                            ),
                        }
                    }
                    ArrayKind::Static => {
                        return Err("static container metadata has no pattern form".to_owned())
                    }
                }
            }
            TypeShape::Opaque { kind } => match kind.as_str() {
                "Class" => match descriptor.name.as_str() {
                    "process" => IrPatternType::Process,
                    name if name == "semaphore" || name.starts_with("mailbox") => {
                        return Err(
                            "built-in semaphore and mailbox handles have no pattern form yet"
                                .to_owned(),
                        )
                    }
                    _ => {
                        self.ensure_pattern_classes()?;
                        IrPatternType::Class
                    }
                },
                "Chandle" => IrPatternType::Chandle,
                "Event" => IrPatternType::Event,
                "VirtualInterface" => IrPatternType::VirtualInterface,
                other => return Err(format!("{other} values have no pattern form")),
            },
        };
        Ok(self.intern_pattern_type(ty))
    }

    /// Packed transport widths of every member, if each has one.
    fn member_widths(&self, members: &[IrPatternMember]) -> Option<Vec<u32>> {
        members
            .iter()
            .map(|member| {
                let width = self.model.pattern_types[member.ty].width();
                (width != 0).then_some(width)
            })
            .collect()
    }

    pub(in super::super) fn intern_pattern_type(&mut self, ty: IrPatternType) -> usize {
        if let Some(index) = self
            .model
            .pattern_types
            .iter()
            .position(|known| *known == ty)
        {
            return index;
        }
        self.model.pattern_types.push(ty);
        self.model.pattern_types.len() - 1
    }

    /// Build the display layout of every class once, the first time a
    /// pattern can reach a class object. Class layouts are complete before
    /// any statement is lowered.
    fn ensure_pattern_classes(&mut self) -> Result<(), String> {
        if !self.model.pattern_classes.is_empty() || self.pattern_classes_started {
            return Ok(());
        }
        // Class properties may themselves be class handles; the flag stops
        // the recursion while the tables are built.
        self.pattern_classes_started = true;
        let mut classes = vec![None; self.model.classes.len()];
        let mut nodes: Vec<(NodeId, usize)> = self
            .class_nodes
            .unordered()
            .map(|(node, index)| (*node, *index))
            .collect();
        nodes.sort_by_key(|(_, index)| *index);
        // A covergroup's instance layout holds its coverage record and
        // arguments; no pattern reaches it (covergroup properties are hidden
        // below), so its display layout is all hidden.
        let mut covergroups = vec![false; classes.len()];
        nodes.retain(|(node, index)| {
            let covergroup = self.db.covergroup(*node).is_some();
            covergroups[*index] |= covergroup;
            !covergroup
        });
        let mut own: Vec<Vec<(usize, IrPatternField)>> = vec![Vec::new(); classes.len()];
        for (class, class_index) in nodes {
            for child in self.node(class).children.clone() {
                let Some(field) = self.class_field_index(child) else {
                    continue;
                };
                if field.0 != class_index {
                    continue;
                }
                let Some(descriptor) = self.db.type_descriptor(child).cloned() else {
                    return Err(format!(
                        "class property `{}` has no type metadata",
                        self.node(child).full_name
                    ));
                };
                let storage = self.class_field_storage(class_index, field.1, &descriptor);
                // An embedded covergroup's instance variable (19.4) has no
                // value form; it stays in the layout as a hidden (unnamed)
                // member, so the pattern leaves it out, as is
                // industry-standard behaviour.
                let hidden =
                    matches!(&descriptor.shape, TypeShape::Opaque { kind } if kind == "Covergroup");
                let ty = match &descriptor.shape {
                    // A semaphore or mailbox property prints as a handle.
                    TypeShape::Opaque { kind }
                        if kind == "Class"
                            && (descriptor.name == "semaphore"
                                || descriptor.name.starts_with("mailbox")) =>
                    {
                        self.intern_pattern_type(IrPatternType::Chandle)
                    }
                    _ if hidden => self.intern_pattern_type(IrPatternType::Chandle),
                    _ => self.pattern_type(&descriptor)?,
                };
                // A record's companion containers follow it as hidden
                // members, read where the walk reaches their slots.
                let companions = self
                    .class_native_fields
                    .get(&child)
                    .map_or(0, |value| self.model.native_values[*value].companions.len());
                own[class_index].push((
                    field.1,
                    IrPatternField {
                        name: if hidden {
                            String::new()
                        } else {
                            self.node(child).name.clone()
                        },
                        ty,
                        storage,
                        companions,
                    },
                ));
                for offset in 1..=companions {
                    let slot = field.1 + offset;
                    let ty = self.intern_pattern_type(IrPatternType::Chandle);
                    own[class_index].push((
                        slot,
                        IrPatternField {
                            name: String::new(),
                            ty,
                            storage: self.class_field_storage(class_index, slot, &descriptor),
                            companions: 0,
                        },
                    ));
                }
            }
        }
        // Hidden randomization mode bits (18.8, 18.9) and randc cycle
        // states (18.4.2) are not properties.
        if !(self.rand_mode_bits.is_empty()
            && self.constraint_mode_bits.is_empty()
            && self.randc_states.is_empty())
        {
            for (class_index, entries) in own.iter_mut().enumerate() {
                entries.extend(self.hidden_pattern_fields(class_index));
            }
        }
        for index in 0..classes.len() {
            if covergroups[index] {
                // Every member is hidden; the walker never reads them.
                let ty = self.intern_pattern_type(IrPatternType::Chandle);
                let hidden = IrPatternField {
                    name: String::new(),
                    ty,
                    storage: IrPatternStorage::Handle,
                    companions: 0,
                };
                classes[index] = Some(IrPatternClass {
                    fields: vec![hidden; self.model.classes[index].fields.len()],
                });
            } else {
                self.pattern_class_layout(index, &mut own, &mut classes)?;
            }
        }
        self.model.pattern_classes = classes
            .into_iter()
            .map(|class| class.unwrap_or(IrPatternClass { fields: Vec::new() }))
            .collect();
        Ok(())
    }

    fn pattern_class_layout(
        &self,
        index: usize,
        own: &mut [Vec<(usize, IrPatternField)>],
        classes: &mut [Option<IrPatternClass>],
    ) -> Result<(), String> {
        if classes[index].is_some() {
            return Ok(());
        }
        let mut fields = match self.model.classes[index].base {
            Some(base) => {
                self.pattern_class_layout(base, own, classes)?;
                classes[base]
                    .clone()
                    .map(|class| class.fields)
                    .unwrap_or_default()
            }
            None => Vec::new(),
        };
        let mut mine = std::mem::take(&mut own[index]);
        mine.sort_by_key(|(field, _)| *field);
        for (field, entry) in mine {
            if field != fields.len() {
                return Err(format!(
                    "class layout {index} has no display entry for field {}",
                    fields.len()
                ));
            }
            fields.push(entry);
        }
        if fields.len() != self.model.classes[index].fields.len() {
            return Err(format!(
                "class layout {index} has {} fields but {} display entries",
                self.model.classes[index].fields.len(),
                fields.len()
            ));
        }
        classes[index] = Some(IrPatternClass { fields });
        Ok(())
    }

    /// The (class, field) slot of an instance property declaration.
    fn class_field_index(&self, child: NodeId) -> Option<(usize, usize)> {
        if let Some(slot) = self.class_fields.get(&child) {
            return Some(*slot);
        }
        if let Some(value) = self.class_native_fields.get(&child) {
            return self.model.native_values[*value].class_field;
        }
        self.container_declaration(child)
            .and_then(|info| self.model.containers[info.ir].class_field)
    }

    fn class_field_storage(
        &self,
        class: usize,
        field: usize,
        descriptor: &TypeDescriptor,
    ) -> IrPatternStorage {
        let slot = &self.model.classes[class].fields[field];
        if let Some(container) = slot.container {
            return if matches!(
                self.model.containers[container].element,
                crate::sim::ir::IrContainerElement::Packed { .. }
            ) {
                IrPatternStorage::PackedContainer
            } else {
                IrPatternStorage::ValueContainer
            };
        }
        if slot.native_value.is_some() {
            return IrPatternStorage::Value;
        }
        match slot.ty {
            IrClassFieldType::Packed { .. } => IrPatternStorage::Packed,
            IrClassFieldType::Real { .. } => IrPatternStorage::Real,
            IrClassFieldType::String => IrPatternStorage::String,
            IrClassFieldType::Chandle => {
                let _ = descriptor;
                IrPatternStorage::Handle
            }
        }
    }
}

/// Which rows of a template's member array are followed by a space.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TemplateRows {
    None,
    /// Every row of an inner dimension ([`crate::sim::ir::IrPatternSpacing::rows`]).
    Inner,
    /// Every row of the innermost dimension
    /// ([`crate::sim::ir::IrPatternSpacing::records`] of a bit-like value).
    Innermost,
}

/// Largest fixed array printed through a per-element format template; such
/// arrays have no single storage the pattern walker can read.
const PATTERN_TEMPLATE_ELEMENT_LIMIT: u64 = 1 << 16;

/// Where the leaf or array at `path` of a record template sits in the
/// printed value.
fn pattern_place(path: &[AggregatePathPart]) -> IrPatternPlace {
    match path {
        [] => IrPatternPlace::Value,
        [.., AggregatePathPart::Member(_), AggregatePathPart::Member(_)] => {
            IrPatternPlace::InnerMember
        }
        _ => IrPatternPlace::Nested,
    }
}

fn real_array_template(
    arr: usize,
    dims: &[(i32, i32)],
    indices: &mut Vec<IrExpr>,
    abbreviated: bool,
    format: &mut Vec<u8>,
    args: &mut Vec<IrDisplayArg>,
) {
    let Some(((left, right), inner)) = dims.split_first() else {
        format.extend_from_slice(if abbreviated { b"%0p" } else { b"%p" });
        args.push(IrDisplayArg::Real(IrExpr::new(
            IrExprKind::ArrayRead {
                arr,
                indices: indices.clone(),
                elem_sel: IrElemSel::Whole,
            },
            0,
            false,
            None,
        )));
        return;
    };
    format.extend_from_slice(b"'{");
    let step: i64 = if left <= right { 1 } else { -1 };
    let mut index = i64::from(*left);
    loop {
        if index != i64::from(*left) {
            format.extend_from_slice(if abbreviated { b"," } else { b", " });
        }
        indices.push(crate::sim::codegen::lowering::containers::pattern_key_expr(
            i128::from(index),
            32,
            true,
            true,
        ));
        real_array_template(arr, inner, indices, abbreviated, format, args);
        indices.pop();
        if index == i64::from(*right) {
            break;
        }
        index += step;
    }
    format.push(b'}');
}

fn enum_pattern_type(
    descriptor: &TypeDescriptor,
    metadata: &crate::core::db::EnumTypeMetadata,
) -> Result<IrPatternType, String> {
    let mut enum_members = Vec::with_capacity(metadata.members.len());
    for member in &metadata.members {
        let Val::Bits(value) = &member.value else {
            return Err(format!(
                "enum member {} has a non-integral value",
                member.name
            ));
        };
        let value = val_to_const(value)?;
        if value.width != metadata.width {
            return Err(format!(
                "enum member {} value width does not match its enum type",
                member.name
            ));
        }
        // Every plane spans the value's limbs; the constant may elide
        // all-zero X/Z planes.
        let limbs = metadata.width.div_ceil(64) as usize;
        let plane = |words: &[u64]| {
            let mut words = words.to_vec();
            words.resize(limbs, 0);
            words
        };
        enum_members.push(IrPatternEnumMember {
            name: member.name.clone(),
            bits: plane(&value.bits),
            x: plane(&value.x),
            z: plane(&value.z),
        });
    }
    let _ = descriptor;
    Ok(IrPatternType::Packed {
        width: metadata.width,
        signed: metadata.signed,
        enum_members,
    })
}
