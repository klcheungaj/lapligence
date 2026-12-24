//! Fixed value activations keep declaration-order payloads and typed projections.
use super::*;

#[cfg(test)]
mod tests;

/// Compute a flattened width without applying the packed-value capacity.
///
/// Fixed-array reductions can consume a model array cell by cell, so their
/// complete payload is not necessarily a valid `sv4_t`. Other fixed-value
/// contexts still use [`fixed_width`] and therefore retain the packed-value
/// limit.
pub(super) fn fixed_width_bits(descriptor: &TypeDescriptor) -> Option<u64> {
    image_width_bits(descriptor, None)
}

/// [`fixed_width_bits`] with the width that a real leaf takes, if any.
fn image_width_bits(descriptor: &TypeDescriptor, real_width: Option<u64>) -> Option<u64> {
    match &descriptor.shape {
        TypeShape::PackedAtom { .. } => descriptor.info.width.map(u64::from),
        TypeShape::Opaque { kind } if kind == "Void" => Some(0),
        TypeShape::Real { .. } => real_width,
        TypeShape::Aggregate(layout) => {
            let mut widths = layout
                .members
                .iter()
                .map(|member| image_width_bits(&member.descriptor, real_width));
            if matches!(
                layout.kind,
                AggregateKind::PackedUnion | AggregateKind::UnpackedUnion
            ) {
                widths.try_fold(0, |largest, width| Some(largest.max(width?)))
            } else if layout.kind == AggregateKind::TaggedUnion {
                let payload = widths.try_fold(0, |largest, width| Some(largest.max(width?)))?;
                payload.checked_add(u64::from(layout.tag_bits()?))
            } else if matches!(
                layout.kind,
                AggregateKind::PackedStruct | AggregateKind::UnpackedStruct
            ) {
                widths.try_fold(0u64, |sum, width| sum.checked_add(width?))
            } else {
                None
            }
        }
        TypeShape::FixedArray {
            dimensions,
            element,
        } => dimensions.iter().try_fold(
            image_width_bits(element, real_width)?,
            |width, (left, right)| {
                let count = i64::from(*left)
                    .abs_diff(i64::from(*right))
                    .checked_add(1)?;
                width.checked_mul(count)
            },
        ),
        _ => None,
    }
}

pub(super) fn fixed_width(descriptor: &TypeDescriptor) -> Option<u32> {
    image_width(descriptor, None)
}

/// [`fixed_width`] with the width that a real leaf takes, if any.
pub(in super::super) fn image_width(
    descriptor: &TypeDescriptor,
    real_width: Option<u64>,
) -> Option<u32> {
    let width = image_width_bits(descriptor, real_width)?;
    (width != 0 && width <= u64::from(LLG_MAX_WIDTH))
        .then(|| u32::try_from(width).ok())
        .flatten()
}

pub(super) fn fixed_value_capacity_error(context: &str, width: u64) -> String {
    format!(
        "{context} fixed value payload is {width} bits; packed value capacity is {LLG_MAX_WIDTH} bits (the runtime limit is exclusive)"
    )
}

/// Cells of a fixed array whose storage is allocated whole
/// ([`crate::sim::ir::LLG_MAX_EAGER_ARRAY_CELLS`]).
pub(super) fn fixed_array_cell_count(dims: &[(i32, i32)]) -> Result<u64, String> {
    bounded_cell_count(
        dims,
        crate::sim::ir::LLG_MAX_EAGER_ARRAY_CELLS,
        "of an array allocated whole when the model starts (LLG_MAX_EAGER_ARRAY_CELLS)",
    )
}

/// Cells of a fixed array whose cells are stored on use: an integral array
/// above [`crate::sim::ir::LLG_DENSE_FIXED_ARRAY_CELLS`], or an array of
/// value elements (strings, handles, records, containers) above the
/// runtime's dense limit ([`crate::sim::ir::LLG_MAX_FIXED_ARRAY_CELLS`]).
pub(super) fn lazy_array_cell_count(dims: &[(i32, i32)]) -> Result<u64, String> {
    bounded_cell_count(
        dims,
        crate::sim::ir::LLG_MAX_FIXED_ARRAY_CELLS,
        "(LLG_MAX_FIXED_ARRAY_CELLS)",
    )
}

fn bounded_cell_count(dims: &[(i32, i32)], limit: u64, bound: &str) -> Result<u64, String> {
    if dims.is_empty() {
        return Err("fixed-array storage has no dimensions".to_owned());
    }
    let mut total = 1u64;
    for (index, (left, right)) in dims.iter().copied().enumerate() {
        let extent = i64::from(left)
            .abs_diff(i64::from(right))
            .checked_add(1)
            .ok_or_else(|| format!("fixed-array dimension {index} extent overflows u64"))?;
        total = total.checked_mul(extent).ok_or_else(|| {
            format!("fixed-array dimension product overflows u64 at dimension {index}")
        })?;
    }
    if total > limit {
        return Err(format!(
            "fixed-array storage has {total} cells, above the limit of {limit} cells {bound}"
        ));
    }
    Ok(total)
}

pub(super) fn two_state(descriptor: &TypeDescriptor) -> bool {
    descriptor.two_state
}

/// The type of the elements of a fixed array's outermost dimension.
pub(in super::super) fn element_descriptor(descriptor: &TypeDescriptor) -> Option<TypeDescriptor> {
    let TypeShape::FixedArray {
        dimensions,
        element,
    } = &descriptor.shape
    else {
        return None;
    };
    Some(if dimensions.len() == 1 {
        element.as_ref().clone()
    } else {
        TypeDescriptor {
            shape: TypeShape::FixedArray {
                dimensions: dimensions[1..].to_vec(),
                element: element.clone(),
            },
            ..descriptor.clone()
        }
    })
}

pub(in super::super) fn fixed_path_descriptor(
    root: &TypeDescriptor,
    path: &[AggregatePathPart],
) -> Option<(TypeDescriptor, u32)> {
    image_path_descriptor(root, path, None)
}

/// [`fixed_path_descriptor`] with the width that a real leaf takes, if any.
pub(in super::super) fn image_path_descriptor(
    root: &TypeDescriptor,
    path: &[AggregatePathPart],
    real_width: Option<u64>,
) -> Option<(TypeDescriptor, u32)> {
    let mut descriptor = root.clone();
    let mut offset = 0u32;
    for part in path {
        match (part, &descriptor.shape) {
            (AggregatePathPart::Member(name), TypeShape::Aggregate(layout)) => {
                let index = layout
                    .members
                    .iter()
                    .position(|member| &member.name == name)?;
                let member = &layout.members[index];
                let displacement = if layout.kind == AggregateKind::UnpackedUnion
                    && matches!(&member.descriptor.shape, TypeShape::Aggregate(layout) if layout.kind == AggregateKind::UnpackedStruct)
                {
                    image_width(&descriptor, real_width)?
                        - image_width(&member.descriptor, real_width)?
                } else if matches!(
                    layout.kind,
                    AggregateKind::UnpackedUnion
                        | AggregateKind::PackedUnion
                        | AggregateKind::TaggedUnion
                ) {
                    0
                } else {
                    layout.members[index + 1..]
                        .iter()
                        .try_fold(0u32, |sum, member| {
                            sum.checked_add(image_width(&member.descriptor, real_width)?)
                        })?
                };
                offset = offset.checked_add(displacement)?;
                descriptor = member.descriptor.clone();
            }
            (AggregatePathPart::Index(index), TypeShape::FixedArray { dimensions, .. }) => {
                let (left, right) = *dimensions.first()?;
                if *index < left.min(right) || *index > left.max(right) {
                    return None;
                }
                let next = element_descriptor(&descriptor)?;
                let ordinal = u32::try_from(i64::from(*index).abs_diff(i64::from(right))).ok()?;
                offset =
                    offset.checked_add(ordinal.checked_mul(image_width(&next, real_width)?)?)?;
                descriptor = next;
            }
            _ => return None,
        }
    }
    Some((descriptor, offset))
}

pub(super) fn fixed_constant_slice(
    value: &IrConst,
    offset: u32,
    width: u32,
    signed: bool,
) -> IrConst {
    let mut bits = Vec::with_capacity(width as usize);
    for index in (offset..offset + width).rev() {
        let mask = 1u64 << (index % 64);
        let word = (index / 64) as usize;
        bits.push(if value.x[word] & mask != 0 {
            Bit::X
        } else if value.z[word] & mask != 0 {
            Bit::Z
        } else if value.bits[word] & mask != 0 {
            Bit::One
        } else {
            Bit::Zero
        });
    }
    val_to_const(&elab::Value::from_bits(bits, signed)).expect("checked fixed storage width")
}

impl Codegen<'_> {
    pub(super) fn fixed_formal_shape(
        &self,
        node: NodeId,
    ) -> Result<Option<IrContainerElement>, String> {
        let Some(descriptor) = self.query_descriptor(node) else {
            return Ok(None);
        };
        if !matches!(
            descriptor.shape,
            TypeShape::FixedArray { .. } | TypeShape::Aggregate(_)
        ) {
            return Ok(None);
        }
        let Some(width) = fixed_width_bits(descriptor) else {
            return Ok(None);
        };
        if width > u64::from(LLG_MAX_WIDTH) {
            return Err(fixed_value_capacity_error("fixed formal shape", width));
        }
        lower_container_element(descriptor).map(Some)
    }

    pub(in super::super) fn fixed_descriptor_width(descriptor: &TypeDescriptor) -> Option<u32> {
        fixed_width(descriptor)
    }

    pub(in super::super) fn fixed_descriptor_width_bits(
        descriptor: &TypeDescriptor,
    ) -> Option<u64> {
        fixed_width_bits(descriptor)
    }

    pub(in super::super) fn fixed_descriptor_path(
        descriptor: &TypeDescriptor,
        path: &[AggregatePathPart],
    ) -> Option<(TypeDescriptor, u32)> {
        fixed_path_descriptor(descriptor, path)
    }

    pub(in super::super) fn fixed_descriptor_capacity_error(context: &str, width: u64) -> String {
        fixed_value_capacity_error(context, width)
    }

    pub(super) fn formal_value_width(&self, node: NodeId) -> Option<u32> {
        self.fixed_value_width(node)
            .or_else(|| self.packed_formal_width(node))
    }

    pub(in super::super) fn fixed_value_width(&self, node: NodeId) -> Option<u32> {
        fixed_width(self.query_descriptor(node)?)
    }

    pub(in super::super) fn fixed_storage_lhs(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrLhs>, String> {
        self.fixed_storage_lhs_unlocated(path, node)
            .map_err(|error| self.locate_error(node, error))
    }

    /// [`Self::fixed_storage_lhs`] before its failure is located.
    fn fixed_storage_lhs_unlocated(
        &mut self,
        path: &str,
        node: NodeId,
    ) -> Result<Option<IrLhs>, String> {
        if let Some(lhs) = self.fixed_activation_lhs(path, node)? {
            return Ok(Some(lhs));
        }
        if let Some(width) = self
            .query_descriptor(node)
            .and_then(fixed_width_bits)
            .filter(|width| *width > u64::from(LLG_MAX_WIDTH))
        {
            return Err(fixed_value_capacity_error(path, width));
        }
        let mut parts = Vec::new();
        if let Some(array) = self.array_of(node).cloned() {
            if array.real {
                return Ok(None);
            }
            for indices in port_array_index_vectors(&array.dims) {
                parts.push((
                    IrLhs::ArrayElem {
                        arr: self.reference_array(array.ir),
                        indices: indices
                            .into_iter()
                            .map(|index| lhs_integer_expr(i128::from(index)))
                            .collect(),
                        elem_sel: IrElemSel::Whole,
                    },
                    array.elem_width,
                ));
            }
        } else if let Some((_, aggregate)) = self.unpacked_aggregate_info(node) {
            for leaf in &aggregate.leaves {
                let Some(width) = leaf.member.ty.width.filter(|width| *width != 0) else {
                    return Ok(None);
                };
                if leaf.object.is_some() {
                    return Ok(None);
                }
                parts.push((self.aggregate_leaf_lhs(leaf)?, width));
            }
        } else {
            return Ok(None);
        }
        let width_bits = parts
            .iter()
            .try_fold(0u64, |sum, (_, width)| sum.checked_add(u64::from(*width)))
            .ok_or_else(|| format!("fixed value payload width overflows in `{path}`"))?;
        let width = u32::try_from(width_bits)
            .ok()
            .filter(|width| *width != 0 && *width <= LLG_MAX_WIDTH)
            .ok_or_else(|| fixed_value_capacity_error(path, width_bits))?;
        Ok(Some(IrLhs::Stream {
            parts,
            width,
            slice: 1,
            direction: IrStreamDirection::LeftToRight,
        }))
    }
}
