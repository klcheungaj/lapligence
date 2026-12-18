//! Lexical fixed-array folds; values are exact-width owners in the caller frame.

use super::*;

/// How a `with` map reads its cell: `None` when it may have an effect
/// (a call), otherwise whether it reads the index. A pure map gives one
/// value for every cell of a run of equal cells unless it reads the index.
fn pure_map(map: &IrExpr, index_name: &str) -> Option<bool> {
    let all = |parts: &[&IrExpr]| {
        parts.iter().try_fold(false, |reads, part| {
            pure_map(part, index_name).map(|index| reads || index)
        })
    };
    match &map.kind {
        IrExprKind::LocalRead(name) => Some(name == index_name),
        IrExprKind::Const(_)
        | IrExprKind::SigRead(_)
        | IrExprKind::FormalRead(_)
        | IrExprKind::Fill(_) => Some(false),
        IrExprKind::Bin { a, b, .. } => all(&[a, b]),
        IrExprKind::Un { a, .. }
        | IrExprKind::CastToPacked { a }
        | IrExprKind::Resize { a }
        | IrExprKind::Convert { a }
        | IrExprKind::ToTwoState { a }
        | IrExprKind::PartSel { base: a, .. } => all(&[a]),
        IrExprKind::Mux { sel, a, b } => all(&[sel, a, b]),
        IrExprKind::BitSel { base, idx } => all(&[base, idx]),
        IrExprKind::IdxPartSel {
            base,
            base_idx,
            width_expr,
            ..
        } => all(&[base, base_idx, width_expr]),
        IrExprKind::Concat { parts } | IrExprKind::Replicate { parts, .. } => {
            all(&parts.iter().collect::<Vec<_>>())
        }
        IrExprKind::SysFunc(function) => match function.as_ref() {
            crate::sim::ir::IrSysFunc::BitQuery { arg, .. } => all(&[arg]),
            _ => None,
        },
        _ => None,
    }
}

impl Frame<'_, '_> {
    pub(super) fn fixed_array_reduce(
        &mut self,
        reduction: &IrFixedArrayReduction,
        expr: &IrExpr,
    ) -> Result<Value, String> {
        let storage = match &reduction.source {
            IrFixedArrayReductionSource::Array(array) => Some(*array),
            IrFixedArrayReductionSource::Cells(cells) => Some(cells.array),
            IrFixedArrayReductionSource::Value(_) => None,
        };
        // A sampled read takes each cell's Preponed value, and a map with an
        // effect may write the array, so both stay a walk of every cell.
        if storage.is_some_and(|array| self.ctx.model.array(array).sparse()) && !self.sampled_reads
        {
            if let Some(reads_index) = pure_map(&reduction.value, &reduction.index_name) {
                return self.fixed_array_reduce_runs(reduction, expr, reads_index);
            }
        }
        let source = match &reduction.source {
            IrFixedArrayReductionSource::Value(value) => Some(self.expression(value)?),
            IrFixedArrayReductionSource::Array(_) | IrFixedArrayReductionSource::Cells(_) => None,
        };
        let cells = match &reduction.source {
            IrFixedArrayReductionSource::Cells(cells) => Some(self.fixed_cells_view(cells)?),
            _ => None,
        };
        let result = self.reserve(expr.width, expr.signed);
        let (ordinal, ordinal_declaration) = self.loop_variable("uint64_t", "reduction_ordinal");
        let count = reduction
            .element_count()
            .ok_or_else(|| "fixed-array reduction element count overflows".to_owned())?;
        self.line(format!(
            "for ({ordinal_declaration} = 0; {ordinal} < {count}ULL; ++{ordinal}) {{"
        ));
        let item = match (&reduction.source, &source) {
            (IrFixedArrayReductionSource::Array(array), None) => {
                // A sampled read takes the Preponed cell: the image of a
                // static dense array, a descriptor's saved cell.
                let address = self.fixed_cell_address(*array, &ordinal, false)?;
                self.value(
                    format!("sv4_clone({address})"),
                    reduction.element_width,
                    reduction.element_signed,
                )
            }
            (IrFixedArrayReductionSource::Cells(storage), None) => {
                let view = cells
                    .as_ref()
                    .ok_or_else(|| "fixed-array reduction view was not captured".to_owned())?;
                let linear = format!("({} + {ordinal})", view.base);
                let valid = view.valid.clone();
                self.fixed_cell_read(storage.array, &valid, &linear)?
            }
            (IrFixedArrayReductionSource::Value(_), Some(source)) => {
                let width = reduction.element_width;
                self.value(
                    format!(
                        "sv4_part_select({}, (int64_t)(({count}ULL - {ordinal}) * {width}ULL - 1ULL), (int64_t)(({count}ULL - {ordinal} - 1ULL) * {width}ULL))",
                        source.code,
                    ),
                    width,
                    false,
                )
            }
            _ => return Err("fixed-array reduction source ownership mismatch".to_owned()),
        };
        let item = self.convert(
            item,
            reduction.element_width,
            reduction.element_signed,
            reduction.element_two_state,
            false,
        );
        let direction = if reduction.left <= reduction.right {
            "+"
        } else {
            "-"
        };
        let index = self.value(
            format!(
                "sv4_from_u64((uint64_t)({}LL {direction} (int64_t){ordinal}), 32, 1)",
                reduction.left,
            ),
            32,
            true,
        );
        self.bindings.push();
        for (name, value, two_state) in [
            (&reduction.item_name, &item, reduction.element_two_state),
            (&reduction.index_name, &index, true),
        ] {
            self.bindings.insert(
                name,
                Binding {
                    address: format!("&{}", value.code),
                    width: value.width,
                    signed: value.signed,
                    two_state,
                    shortreal: false,
                    automatic: true,
                },
            );
        }
        let mapped = self.expression(&reduction.value);
        self.bindings.pop();
        let mapped = mapped?;
        let mapped = self.convert(mapped, expr.width, expr.signed, false, false);
        // Seeding with an arithmetic identity would turn a singleton Z into X.
        self.line(format!("if ({ordinal} == 0) {{"));
        self.line(format!("sv4_assign(&{}, {});", result.code, mapped.code));
        self.line("} else {");
        let operation = match reduction.operation {
            IrContainerReduction::Sum => "sv4_add",
            IrContainerReduction::Product => "sv4_mul",
            IrContainerReduction::BitAnd => "sv4_and",
            IrContainerReduction::BitOr => "sv4_or",
            IrContainerReduction::BitXor => "sv4_xor",
        };
        self.assign(
            &format!("&{}", result.code),
            &format!("{operation}({}, {})", result.code, mapped.code),
        );
        self.line("}");
        self.discard(mapped);
        self.discard(index);
        self.discard(item);
        self.line("}");
        if let Some(source) = source {
            self.discard(source);
        }
        Ok(result)
    }

    /// A fold over the runs of equal cells of descriptor storage, which
    /// neither materializes nor visits unwritten cells one by one. A map
    /// that does not read the index is evaluated once per run, and a run of
    /// `n` cells folds `n` copies of its result; one that reads it is
    /// evaluated for each cell of the run.
    fn fixed_array_reduce_runs(
        &mut self,
        reduction: &IrFixedArrayReduction,
        expr: &IrExpr,
        reads_index: bool,
    ) -> Result<Value, String> {
        let count = reduction
            .element_count()
            .ok_or_else(|| "fixed-array reduction element count overflows".to_owned())?;
        let (array, first, invalid) = match &reduction.source {
            IrFixedArrayReductionSource::Array(array) => (*array, "0ULL".to_owned(), None),
            IrFixedArrayReductionSource::Cells(cells) => {
                let view = self.fixed_cells_view(cells)?;
                let info = self.ctx.model.array(cells.array);
                let default = info
                    .element_uninitialized
                    .as_ref()
                    .map(emit_const)
                    .unwrap_or_else(|| {
                        super::super::expressions::packed_default(
                            info.elem_width,
                            info.signed,
                            info.two_state,
                        )
                    });
                let (width, signed) = (info.elem_width, info.signed);
                let fallback = self.value(default, width, signed);
                (cells.array, view.base, Some((view.valid, fallback)))
            }
            IrFixedArrayReductionSource::Value(_) => {
                return Err("fixed-array reduction runs need descriptor storage".to_owned())
            }
        };
        let address = self.fixed_array_address(array)?;
        let result = self.reserve(expr.width, expr.signed);
        let runs = self.declare("llg_fixed_runs_t", "reduction_runs", "{0}".to_owned());
        let run_value = self.declare("const sv4_t*", "reduction_run", "NULL".to_owned());
        let run_count = self.declare("uint64_t", "reduction_run_count", "0".to_owned());
        let ordinal = self.declare("uint64_t", "reduction_ordinal", "0".to_owned());
        let invalid_value = match &invalid {
            Some((valid, fallback)) => format!("({valid}) ? NULL : &{}", fallback.code),
            None => "NULL".to_owned(),
        };
        self.line(format!(
            "llg_fixed_runs_begin(&{runs}, {address}, {first}, {count}ULL, {invalid_value});"
        ));
        self.line(format!(
            "while (llg_fixed_runs_next(&{runs}, &{run_value}, &{run_count})) {{"
        ));
        let item = self.value(
            format!("sv4_clone({run_value})"),
            reduction.element_width,
            reduction.element_signed,
        );
        let item = self.convert(
            item,
            reduction.element_width,
            reduction.element_signed,
            reduction.element_two_state,
            false,
        );
        let operation = match reduction.operation {
            IrContainerReduction::Sum => ("sv4_add", "LLG_CONTAINER_REDUCE_SUM"),
            IrContainerReduction::Product => ("sv4_mul", "LLG_CONTAINER_REDUCE_PRODUCT"),
            IrContainerReduction::BitAnd => ("sv4_and", "LLG_CONTAINER_REDUCE_AND"),
            IrContainerReduction::BitOr => ("sv4_or", "LLG_CONTAINER_REDUCE_OR"),
            IrContainerReduction::BitXor => ("sv4_xor", "LLG_CONTAINER_REDUCE_XOR"),
        };
        let cell = if reads_index {
            let (cell, declaration) = self.loop_variable("uint64_t", "reduction_cell");
            self.line(format!(
                "for ({declaration} = 0; {cell} < {run_count}; ++{cell}) {{"
            ));
            Some(cell)
        } else {
            None
        };
        let index = match &cell {
            Some(cell) => {
                let direction = if reduction.left <= reduction.right {
                    "+"
                } else {
                    "-"
                };
                Some(self.value(
                    format!(
                        "sv4_from_u64((uint64_t)({}LL {direction} (int64_t)({ordinal} + {cell})), 32, 1)",
                        reduction.left,
                    ),
                    32,
                    true,
                ))
            }
            None => None,
        };
        self.bindings.push();
        let bound = std::iter::once((&reduction.item_name, &item, reduction.element_two_state))
            .chain(
                index
                    .as_ref()
                    .map(|index| (&reduction.index_name, index, true)),
            )
            .collect::<Vec<_>>();
        for (name, value, two_state) in bound {
            self.bindings.insert(
                name,
                Binding {
                    address: format!("&{}", value.code),
                    width: value.width,
                    signed: value.signed,
                    two_state,
                    shortreal: false,
                    automatic: true,
                },
            );
        }
        let mapped = self.expression(&reduction.value);
        self.bindings.pop();
        let mapped = mapped?;
        let mapped = self.convert(mapped, expr.width, expr.signed, false, false);
        // `mapped` may borrow storage; the fold of a run is a fresh owner.
        let folded = match &cell {
            Some(_) => None,
            None => {
                let folded = self.reserve(expr.width, expr.signed);
                self.line(format!("if ({run_count} == 1) {{"));
                self.line(format!("sv4_assign(&{}, {});", folded.code, mapped.code));
                self.line("} else {");
                self.line(format!(
                    "llg_fold_repeat_to(&{}, {}, &{}, {run_count});",
                    folded.code, operation.1, mapped.code
                ));
                self.line("}");
                Some(folded)
            }
        };
        let step = folded.as_ref().unwrap_or(&mapped).code.clone();
        let position = match &cell {
            Some(cell) => format!("{ordinal} + {cell}"),
            None => ordinal.clone(),
        };
        // Seeding with an arithmetic identity would turn a singleton Z into X.
        self.line(format!("if ({position} == 0) {{"));
        self.line(format!("sv4_assign(&{}, {step});", result.code));
        self.line("} else {");
        self.assign(
            &format!("&{}", result.code),
            &format!("{}({}, {step})", operation.0, result.code),
        );
        self.line("}");
        if let Some(folded) = folded {
            self.discard(folded);
        }
        self.discard(mapped);
        if let Some(index) = index {
            self.discard(index);
        }
        if cell.is_some() {
            self.line("}");
        }
        self.discard(item);
        self.line(format!("{ordinal} += {run_count};"));
        self.line("}");
        self.line(format!("llg_fixed_runs_end(&{runs});"));
        if let Some((_, fallback)) = invalid {
            self.discard(fallback);
        }
        Ok(result)
    }
}
