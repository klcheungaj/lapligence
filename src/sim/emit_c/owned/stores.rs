//! Captured lvalues and ordered, borrowing runtime writes.

use super::narrow::WordsConsumer;
use super::value_class::ValueClass;
use super::*;

/// Plain groups are driven only by blocking assignments of continuous
/// drivers (`codegen::lowering::plain_groups`): a group any other write
/// reaches keeps its driver slots.
const PLAIN_NET_NONBLOCKING: &str = "a nonblocking write into a plain net group";

/// The bits of a plain net's part `[left:right]`, whose bounds descend (a
/// lowering keeps an ascending part select of a vector out of the IR).
fn net_part_count(left: i64, right: i64) -> Result<u32, String> {
    left.checked_sub(right)
        .and_then(|span| u32::try_from(span).ok())
        .and_then(|span| span.checked_add(1))
        .ok_or_else(|| "a plain net part has ascending bounds".to_owned())
}

/// The value of a select's index that is a known, non-negative constant.
fn known_index(expr: &IrExpr) -> Option<i64> {
    match &expr.kind {
        IrExprKind::Const(constant)
            if expr.width == constant.width && expr.signed == constant.signed =>
        {
            narrow::known_constant(constant)
                .filter(|value| !constant.signed || value >> (constant.width - 1) & 1 == 0)
                .and_then(|value| i64::try_from(value).ok())
        }
        _ => None,
    }
}

/// The low bit of a store at `low` where it is a known constant.
fn known_store_low(low: &StoreLow<'_>) -> Option<i64> {
    match low {
        StoreLow::Known(low) => Some(*low),
        StoreLow::Bit(index) => known_index(index),
        StoreLow::Part { index, back } => known_index(index).map(|index| index - i64::from(*back)),
    }
}

/// A C literal of `value` as `int64_t`.
fn int64_literal(value: i64) -> String {
    if value == i64::MIN {
        "INT64_MIN".to_owned()
    } else {
        format!("{value}LL")
    }
}

/// The start and width of a one-step packed select, the only chain a store
/// by words takes.
fn chain_low(steps: &[IrPackedSelect]) -> Option<(StoreLow<'_>, u32)> {
    match steps {
        [step] => Some((
            StoreLow::Part {
                index: &step.base,
                back: 0,
            },
            step.width,
        )),
        _ => None,
    }
}

/// The start and width of an array cell's select that a store by words
/// takes: not a whole cell, a part whose bits reverse or a longer chain.
fn element_low(selection: &IrElemSel) -> Result<Option<(StoreLow<'_>, u32)>, String> {
    Ok(match selection {
        IrElemSel::Bit(index) => Some((StoreLow::Bit(index), 1)),
        IrElemSel::Part(left, right) if left >= right => {
            Some((StoreLow::Known(*right), net_part_count(*left, *right)?))
        }
        IrElemSel::Indexed {
            base,
            width,
            negative,
        } => Some((
            StoreLow::Part {
                index: base,
                back: if *negative {
                    width.saturating_sub(1)
                } else {
                    0
                },
            },
            *width,
        )),
        IrElemSel::PackedChain(steps) => chain_low(steps),
        IrElemSel::Part(..) | IrElemSel::Whole => None,
    })
}

pub(super) enum Selection {
    Bit(String),
    Part(i64, i64),
    Indexed(Value, u32, bool),
    PackedChain(String, u32),
}

/// Where a store of at most 64 bits by words starts in its target
/// ([`Frame::store_low`]).
#[derive(Clone, Copy)]
enum StoreLow<'e> {
    /// A known bit: 0 for a whole store, a part's low bound.
    Known(i64),
    /// The bit `IrExpr` selects; an unknown or negative index selects none.
    Bit(&'e IrExpr),
    /// `back` bits below the bit `index` selects: an indexed part (`-:`
    /// reaches `width - 1` below) or a one-step packed select.
    Part { index: &'e IrExpr, back: u32 },
}

pub(super) struct Target {
    pub reference_scopes: Vec<String>,
    pub binding: Binding,
    pub valid: String,
    pub selection: Option<Selection>,
    pub width: u32,
    pub signed: bool,
    pub net: Option<(String, usize)>,
    /// `net` is a plain group (`IrNetGroup::plain`): its drivers store into
    /// its resolved value (`llg_net_store_bits`), so it has no driver slot.
    pub plain_net: bool,
    pub sequence_local: bool,
    pub reference: Option<String>,
    /// Active-tag checks a nonblocking tagged-member write repeats at commit.
    pub tagged_commit: Option<TaggedCommit>,
    /// The static nonblocking shadow of the variable or array cell
    /// ([`crate::sim::ir::IrModel::nba_shadows`],
    /// [`crate::sim::ir::IrModel::nba_element_shadows`]): its untimed
    /// nonblocking updates go there, and nothing else may write it.
    pub shadow: Option<ShadowTarget>,
}

/// Where a shadowed target's updates go.
pub(super) struct ShadowTarget {
    /// The address of the shadow.
    pub address: String,
    /// For a cell of an array, the cell, which its table entry takes as its
    /// target at the update.
    pub cell: Option<String>,
}

/// Issue-time receiver plans for each tagged-member guard of one lvalue.
/// SV 11.9 requires every member assignment to be consistent with the tag
/// current when it is performed; a member NBA is performed at commit, so the
/// scheduler re-checks these tags against the target's storage then.
pub(super) struct TaggedCommit {
    /// `(receiver plan local, tag width, member index, member name)`.
    pub checks: Vec<(String, u32, u32, String)>,
    pub location: String,
}

impl<'a, 'm> Frame<'a, 'm> {
    pub(super) fn new_fixed_array(&mut self, index: usize) -> Result<String, String> {
        self.new_fixed_array_total(index, self.ctx.model.array(index).total)
    }
    pub(super) fn new_fixed_array_total(
        &mut self,
        index: usize,
        total: u64,
    ) -> Result<String, String> {
        let pointer = self.scalar("llg_fixed_array_t*", "(llg_fixed_array_t*)llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_fixed_array_t), llg_fixed_array_destroy))".to_owned());
        self.init_fixed_array(index, &pointer, total);
        Ok(pointer)
    }

    /// Give the descriptor at `pointer` the `total` initial cells of array
    /// `index`.
    fn init_fixed_array(&mut self, index: usize, pointer: &str, total: u64) {
        let initial = super::super::constants::fixed_array_initial(self.ctx.model.array(index));
        self.line(format!(
            "llg_fixed_array_init({pointer}, {total}ULL, {initial}, NULL);"
        ));
        if let Some(cells) =
            super::super::constants::fixed_array_initial_cells(self.ctx.model.array(index), pointer)
        {
            self.line(cells);
        }
    }

    /// Activation array `index` in slot 0 of a frame of its own, which the
    /// declaring scope's value scope releases with its reference, and which
    /// every detached fork branch that names the array retains
    /// (`IrStmt::FixedArraySharedDeclare`): the branch may outlive the
    /// declaring activation (SV 6.21, 9.3.2). Frame objects start zeroed,
    /// and all-zero bits are +0.0 for real cells.
    pub(super) fn shared_fixed_array(&mut self, index: usize) -> Result<(), String> {
        let array = self.ctx.model.array(index);
        if !array.activation {
            return Err("only activation arrays are declared lexically".to_owned());
        }
        let (real, total) = (array.real, array.total);
        let owner = self.scalar(
            "llg_frame_t**",
            "(llg_frame_t**)llg_value_scope_object(llg_value_scope_begin_object(sizeof(llg_frame_t*), llg_owned_frame_drop))"
                .to_owned(),
        );
        self.line(format!("*{owner} = llg_frame_new(1ULL);"));
        let pointer = if real {
            self.scalar(
                "double*",
                format!("(double*)llg_frame_capture_object(*{owner}, 0u, sizeof(double) * {total}ULL, NULL)"),
            )
        } else {
            let pointer = self.scalar(
                "llg_fixed_array_t*",
                format!("(llg_fixed_array_t*)llg_frame_capture_object(*{owner}, 0u, sizeof(llg_fixed_array_t), llg_fixed_array_destroy)"),
            );
            self.init_fixed_array(index, &pointer, total);
            pointer
        };
        self.fixed_arrays.insert(index, pointer);
        self.shared_cells.insert(
            crate::sim::ir::fixed_array_capture_name(index),
            (format!("(*{owner})"), 0),
        );
        Ok(())
    }

    /// A fresh lexical `double` buffer, every cell +0.0, for a real
    /// activation array. Its value scope owns the cells, so suspension keeps
    /// them alive and lexical exit or cancellation releases them.
    pub(super) fn new_real_array(&mut self, index: usize) -> String {
        let total = self.ctx.model.array(index).total;
        let pointer = self.scalar(
            "double*",
            format!(
                "(double*)llg_value_scope_object(llg_value_scope_begin_object(sizeof(double) * {total}ULL, NULL))"
            ),
        );
        // Value-scope objects are zero-filled, and all-zero bits are +0.0.
        pointer
    }

    /// The `double*` base of whole real-array storage: a lexical buffer, a
    /// bound real-array formal or the model-global cells.
    pub(super) fn real_array_base(&self, index: usize) -> Result<String, String> {
        let array = self.ctx.model.array(index);
        if !array.real {
            return Err("real-array operand requires real storage".to_owned());
        }
        if array.activation || array.bound {
            self.fixed_array_address(index)
        } else {
            Ok(array.c_name.clone())
        }
    }

    /// Publish `count` cells into whole real-array storage. Every cell goes
    /// through the ordinary real store, so waiters, forces and monitors see
    /// copy-out exactly like element assignments.
    pub(super) fn publish_real_cells(&mut self, target: &str, source: &str, count: u64) {
        let (cell, declaration) = self.loop_variable("uint64_t", "real_cell");
        self.line(format!(
            "for ({declaration} = 0; {cell} < {count}ULL; ++{cell}) llg_ba_d(&({target})[{cell}], ({source})[{cell}]);"
        ));
    }

    /// The storage of array `index`: the descriptor address of descriptor
    /// storage, or the base pointer of real or dense cells of a lexical
    /// array or a bound view (`IrStmt::InterfaceBind`). A model array with
    /// dense cells is named by [`Self::cell_address`] and
    /// [`Self::dense_array_base`].
    pub(super) fn fixed_array_address(&self, index: usize) -> Result<String, String> {
        let array = self.ctx.model.array(index);
        if array.bound {
            self.use_interface_view(crate::sim::ir::IrInterfaceStorage::Array(index));
        }
        if array.activation || array.bound {
            self.fixed_arrays
                .get(&index)
                .cloned()
                .ok_or_else(|| "fixed array used before lexical declaration".to_owned())
        } else {
            Ok(format!("&{}", array.c_name))
        }
    }

    /// The address of linear cell `offset` of array `index`.
    pub(super) fn cell_address(&self, index: usize, offset: &str) -> Result<String, String> {
        let array = self.ctx.model.array(index);
        if !array.bound {
            return Ok(array.cell_address(offset));
        }
        let base = self.fixed_array_address(index)?;
        Ok(if array.sparse() {
            format!("llg_fixed_array_cell({base}, {offset})")
        } else {
            format!("&({base})[{offset}]")
        })
    }

    /// The first cell of dense (or real) array `index`, model storage or a
    /// bound view.
    pub(super) fn dense_array_base(&self, index: usize) -> Result<String, String> {
        let array = self.ctx.model.array(index);
        if array.bound || array.activation {
            self.fixed_array_address(index)
        } else {
            Ok(array.c_name.clone())
        }
    }

    fn index(&mut self, expr: &IrExpr) -> Result<String, String> {
        if ValueClass::of(expr.width, true).narrow() {
            let result = self.pooled_scalar(Pooled::U64, "0u".to_owned());
            self.consume_words(expr, |width, signed| {
                WordsConsumer::new(
                    format!("{result} = llg_nv_index("),
                    format!(", {width}, {});", u8::from(signed)),
                    (format!("{result} = sv4_to_index(*("), "));".to_owned()),
                )
            })?;
            return Ok(result);
        }
        let value = self.operand(expr)?;
        let result = self.pooled_scalar(Pooled::U64, format!("sv4_to_index({})", value.code));
        self.discard(value);
        Ok(result)
    }

    /// The validity of the run-time index `expr` of a dimension `left`,
    /// `right`, written into the new `int64_t` `number`: the index is known
    /// and inside the bounds. A narrow index is converted from its words.
    pub(super) fn dimension_index(
        &mut self,
        expr: &IrExpr,
        number: &str,
        left: i32,
        right: i32,
    ) -> Result<String, String> {
        let (low, high) = (left.min(right), left.max(right));
        let valid = self.index_i64(expr, number)?;
        // The bounds without a short-circuit operator: Clang at -O0 keeps a
        // value live across a branch in a stack slot of its own at every site.
        self.line(format!(
            "{valid} = ({valid} != 0) & ({number} >= {low}LL) & ({number} <= {high}LL);"
        ));
        Ok(valid)
    }

    /// Whether the run-time index `expr` is known and fits `int64_t`, as a
    /// pooled `int32_t`, its value written into the `int64_t` `number`
    /// (`sv4_to_index_i64`). A narrow index is converted from its words.
    fn index_i64(&mut self, expr: &IrExpr, number: &str) -> Result<String, String> {
        if ValueClass::of(expr.width, true).narrow() {
            let valid = self.pooled_scalar(Pooled::I32, "0".to_owned());
            self.consume_words(expr, |width, signed| {
                WordsConsumer::new(
                    format!("{valid} = llg_nv_index_i64("),
                    format!(", {width}, {}, &{number});", u8::from(signed)),
                    (
                        format!("{valid} = sv4_to_index_i64(*("),
                        format!("), &{number});"),
                    ),
                )
            })?;
            return Ok(valid);
        }
        // Consumed by the conversion, before the next index runs.
        let value = self.operand(expr)?;
        let valid = self.pooled_scalar(
            Pooled::I32,
            format!("sv4_to_index_i64({}, &{number})", value.code),
        );
        self.discard(value);
        Ok(valid)
    }

    /// Hand the narrow value of `expr` (1 to 64 bits) by its words to the
    /// consumer `consumer` makes for its shape: each branch of a narrow tree
    /// calls it, any other operand is read in place.
    pub(super) fn consume_words(
        &mut self,
        expr: &IrExpr,
        consumer: impl Fn(u32, bool) -> WordsConsumer,
    ) -> Result<(), String> {
        if self.narrow_consume_expression(expr, &consumer(expr.width, expr.signed))? {
            return Ok(());
        }
        let mut value = self.word_operand(expr)?;
        if value.fill.is_some() {
            // An unsized fill becomes a value of its own shape to be read.
            let (width, signed) = (value.width, value.signed);
            value = self.convert(value, width, signed, false, false);
        }
        if !ValueClass::of(value.width, true).narrow() {
            return Err(format!(
                "a narrow operand of {} bits has {} bits",
                expr.width, value.width
            ));
        }
        let (a, b) = self.value_words(&value, value.width, value.signed, value.two_state);
        self.line(consumer(value.width, value.signed).call(&a, &b));
        self.discard(value);
        Ok(())
    }

    /// The Preponed cell image a sampled read of a static dense array
    /// indexes instead of the live cells (`IrArray::sampled_image`), or
    /// `None` outside sampled reads. Descriptor arrays peek their own saved
    /// cells.
    pub(super) fn sampled_image_read(
        &self,
        array: usize,
        writable: bool,
    ) -> Result<Option<String>, String> {
        let info = self.ctx.model.array(array);
        if !self.sampled_reads || writable {
            return Ok(None);
        }
        if info.sparse() || info.activation {
            self.ctx.sampled_reads.input_opaque();
            return Ok(None);
        }
        if !info.sampled_image {
            return Err(format!(
                "array `{}` is read in a sampled context but keeps no sampled cell image",
                info.hdl_name
            ));
        }
        self.ctx.sampled_reads.input_array(array);
        Ok(Some(info.sampled_image_name()))
    }

    pub(super) fn array_cell(
        &mut self,
        array: usize,
        indices: &[IrExpr],
        writable: bool,
    ) -> Result<(Binding, String), String> {
        let array_index = array;
        let array = self.ctx.model.array(array);
        if indices.len() != array.dims.len() {
            return Err("array index rank mismatch".to_owned());
        }
        // A constant selection needs no run-time index: its cell and bounds
        // are known here.
        if !array.real {
            if let Some(offset) = self.constant_cell_offset(array_index, indices) {
                if writable && self.comb_output_array(array_index) {
                    // The cell's own address, a constant the member's
                    // description can name as an output.
                    let address = array.cell_address(&format!("{offset}ULL"));
                    if let Some(outputs) = self.comb_outputs.as_mut() {
                        outputs.cells.insert(address.clone());
                    }
                    return Ok((
                        Binding {
                            address,
                            width: array.elem_width,
                            signed: array.signed,
                            two_state: array.two_state,
                            shortreal: array.shortreal,
                            automatic: false,
                        },
                        "1".to_owned(),
                    ));
                }
                let address =
                    self.fixed_cell_address(array_index, &format!("{offset}ULL"), writable)?;
                let cell = if writable {
                    Pooled::Cell
                } else {
                    Pooled::ConstCell
                };
                let (_, pointer) = self.pooled_or_declared(cell, "scalar", address, false);
                return Ok((
                    Binding {
                        address: pointer,
                        width: array.elem_width,
                        signed: array.signed,
                        two_state: array.two_state,
                        shortreal: array.shortreal,
                        automatic: false,
                    },
                    "1".to_owned(),
                ));
            }
        }
        let image = self.sampled_image_read(array_index, writable)?;
        if array.real {
            if let Some(offset) = self.constant_cell_offset(array_index, indices) {
                let offset = format!("{offset}ULL");
                let address = if array.activation {
                    format!("&({})[{offset}]", self.fixed_array_address(array_index)?)
                } else if let Some(image) = &image {
                    format!("&{image}[{offset}]")
                } else {
                    self.cell_address(array_index, &offset)?
                };
                let cell = if image.is_some() {
                    Pooled::ConstRealCell
                } else {
                    Pooled::RealCell
                };
                let (_, pointer) = self.pooled_or_declared(cell, "scalar", address, false);
                return Ok((
                    Binding {
                        address: pointer,
                        width: 0,
                        signed: array.signed,
                        two_state: array.two_state,
                        shortreal: array.shortreal,
                        automatic: false,
                    },
                    "1".to_owned(),
                ));
            }
        }
        let mut conditions = Vec::new();
        let mut offsets = Vec::new();
        // Capture indices in source order. The cell's address is formed only
        // when every index is valid: not even an out-of-bounds C pointer.
        for (expr, (left, right)) in indices.iter().zip(&array.dims) {
            let number = self.pooled_scalar(Pooled::I64, "0".to_owned());
            let valid = self.dimension_index(expr, &number, *left, *right)?;
            let offset = if left >= right {
                format!("({left}LL - {number})")
            } else {
                format!("({number} - {left}LL)")
            };
            offsets.push((
                format!("(uint64_t){offset}"),
                (i64::from(*left) - i64::from(*right)).unsigned_abs() + 1,
            ));
            conditions.push(valid);
        }
        let mut linear = "0ULL".to_owned();
        for (offset, extent) in offsets {
            linear = format!("(({linear}) * {extent}ULL + {offset})");
        }
        // Each validity is 0 or 1 (`dimension_index`): `&` tests them all
        // without a branch per index.
        let valid = if conditions.is_empty() {
            "1".to_owned()
        } else {
            conditions.join(" & ")
        };
        let cell = if array.real && image.is_some() {
            Pooled::ConstRealCell
        } else if array.real {
            Pooled::RealCell
        } else if writable {
            Pooled::Cell
        } else {
            Pooled::ConstCell
        };
        let address = if array.real && array.activation {
            format!("&({})[{linear}]", self.fixed_array_address(array_index)?)
        } else if let Some(image) = &image {
            format!("&{image}[{linear}]")
        } else if array.sparse() {
            format!(
                "{}({}, {linear})",
                self.fixed_cell_accessor(writable),
                self.fixed_array_address(array_index)?
            )
        } else {
            self.cell_address(array_index, &linear)?
        };
        // A statement, not a conditional operator: Clang at -O0 keeps a
        // value live across a branch in a stack slot of its own at every site.
        let (_, pointer) = self.pooled_or_declared(cell, "scalar", "NULL".to_owned(), false);
        self.line(format!("if ({valid}) {pointer} = {address};"));
        Ok((
            Binding {
                address: pointer,
                width: if array.real { 0 } else { array.elem_width },
                signed: array.signed,
                two_state: array.two_state,
                shortreal: array.shortreal,
                automatic: false,
            },
            valid,
        ))
    }

    pub(super) fn selection(
        &mut self,
        selection: &IrElemSel,
        storage_width: u32,
    ) -> Result<Option<Selection>, String> {
        Ok(match selection {
            IrElemSel::PackedChain(steps) => {
                let width = steps
                    .last()
                    .ok_or_else(|| "empty packed selection chain".to_owned())?
                    .width;
                let plan = self.pooled_plan("sv4_select_plan_init_to", storage_width.to_string());
                for step in steps {
                    let base = self.selector(&step.base)?;
                    self.line(format!(
                        "sv4_select_plan_step_at(&{plan}, {}, {});",
                        base.address(),
                        step.width
                    ));
                    self.discard(base);
                }
                Some(Selection::PackedChain(plan, width))
            }
            IrElemSel::Whole => None,
            IrElemSel::Bit(index) => Some(Selection::Bit(self.index(index)?)),
            IrElemSel::Part(left, right) => Some(Selection::Part(*left, *right)),
            IrElemSel::Indexed {
                base,
                width,
                negative,
            } => Some(Selection::Indexed(self.selector(base)?, *width, *negative)),
        })
    }

    /// A select base kept until its store: an owner, or the borrowed model
    /// constant of a literal, which nothing can change meanwhile.
    fn selector(&mut self, base: &IrExpr) -> Result<Value, String> {
        if Self::is_packed_constant(base) {
            self.operand(base)
        } else {
            self.expression(base)
        }
    }

    /// Whether rendering `lhs` as a target only reads values: an element of
    /// a dense array whose indices and select have no effect. A right-hand
    /// side borrowed before it (`operand`) is then the value it read when the
    /// store consumes it. A sparse array's writable cell may be added to the
    /// array, which can move the array's other cells.
    pub(super) fn cell_target_reads_only(&self, lhs: &IrLhs) -> bool {
        let IrLhs::ArrayElem {
            arr,
            indices,
            elem_sel,
        } = lhs
        else {
            return false;
        };
        let mut stable =
            !self.ctx.model.array(*arr).sparse() && indices.iter().all(operands::stable_expression);
        elem_sel.expressions(&mut |expr| stable &= operands::stable_expression(expr));
        stable
    }

    pub(super) fn target(&mut self, lhs: &IrLhs) -> Result<Target, String> {
        let (binding, valid, selection, net) = match lhs {
            IrLhs::PackedSelect {
                target,
                steps,
                signed,
                two_state,
            } => {
                let mut target = self.target(target)?;
                if target.selection.is_some() || target.binding.width == 0 {
                    return Err("packed selection requires an unselected packed root".to_owned());
                }
                target.selection =
                    self.selection(&IrElemSel::PackedChain(steps.clone()), target.binding.width)?;
                target.width = steps
                    .last()
                    .ok_or_else(|| "empty packed activation selection".to_owned())?
                    .width;
                target.signed = *signed;
                target.binding.two_state |= *two_state;
                return Ok(target);
            }
            IrLhs::TaggedSelect {
                target,
                steps,
                signed,
                two_state,
                location,
            } => {
                let target = self.target(target)?;
                let target =
                    self.target_tagged_select(target, steps, *signed, *two_state, location)?;
                return Ok(target);
            }
            IrLhs::Whole(index)
            | IrLhs::Bit(index, ..)
            | IrLhs::Part(index, ..)
            | IrLhs::IdxPart(index, ..) => {
                let signal = self.ctx.model.signal(*index);
                if !signal.net_alias.is_empty() {
                    return Err(pending("true-net-alias writes"));
                }
                let net = signal
                    .net_driver
                    .map(|(group, slot)| (self.ctx.model.net_group(group).c_name.clone(), slot));
                let plain_net = signal
                    .net_driver
                    .is_some_and(|(group, _)| self.ctx.model.net_group(group).plain);
                let address = if let (Some((name, _)), true) = (&net, plain_net) {
                    format!("&{name}.resolved")
                } else if let Some((name, slot)) = &net {
                    format!("{name}.drivers[{slot}]")
                } else {
                    format!("&{}", signal.c_name)
                };
                let mut binding = if self.callback_results.last() == Some(&Some(*index)) {
                    self.lookup("_ret")
                        .ok_or("the private result cell is not declared")?
                } else {
                    Binding {
                        address,
                        width: signal.ty.width(),
                        signed: signal.ty.signed(),
                        two_state: signal.ty.two_state(),
                        shortreal: matches!(signal.ty, IrType::Real { shortreal: true }),
                        automatic: false,
                    }
                };
                let selection = match lhs {
                    IrLhs::Bit(_, index, two_state) => {
                        binding.two_state |= *two_state;
                        Some(Selection::Bit(self.index(index)?))
                    }
                    IrLhs::Part(_, left, right, two_state) => {
                        binding.two_state |= *two_state;
                        Some(Selection::Part(*left, *right))
                    }
                    IrLhs::IdxPart(_, base, _, width, negative, two_state) => {
                        binding.two_state |= *two_state;
                        Some(Selection::Indexed(self.selector(base)?, *width, *negative))
                    }
                    _ => None,
                };
                (binding, "1".to_owned(), selection, net)
            }
            IrLhs::WholeRef {
                addr,
                width,
                signed,
                two_state,
                shortreal,
            } => {
                let mut binding = self.address(addr)?;
                if binding.width != *width {
                    return Err("local target storage width mismatch".to_owned());
                }
                binding.signed = *signed;
                binding.two_state |= *two_state;
                binding.shortreal |= *shortreal;
                (binding, "1".to_owned(), None, None)
            }
            IrLhs::ArrayElem {
                arr,
                indices,
                elem_sel,
            } => {
                let (binding, valid) = self.array_cell(*arr, indices, true)?;
                let selection = self.selection(elem_sel, binding.width)?;
                // The table entry of the cell: the cell's offset in the array
                // indexes a table of every cell, the cell's constant entry one
                // of the cells with a writer of their own.
                if let Some(shadow) = self.ctx.model.nba_cell_shadow(*arr, indices) {
                    let table =
                        super::super::model::nba_shadow_name(&self.ctx.model.array(*arr).c_name);
                    let address = match shadow {
                        IrCellShadow::Offset => format!(
                            "&{table}[({}) - {}]",
                            binding.address,
                            self.dense_array_base(*arr)?
                        ),
                        IrCellShadow::Entry(entry) => format!("&{table}[{entry}ULL]"),
                    };
                    let mut target = self.target_with(binding, valid, selection, None, lhs);
                    target.shadow = Some(ShadowTarget {
                        address,
                        cell: Some(target.binding.address.clone()),
                    });
                    return Ok(target);
                }
                (binding, valid, selection, None)
            }
            IrLhs::Ref {
                addr,
                width,
                signed,
                two_state,
                const_ref,
                bit,
            } => {
                if *const_ref {
                    return Err("cannot write a const reference".to_owned());
                }
                let address = self.reference_address(addr)?;
                if *width == 0 {
                    // A real reference is the actual's `double` cell: the
                    // ordinary real store publishes and notifies through it.
                    if bit.is_some() {
                        return Err("a real reference has no bit selection".to_owned());
                    }
                    let shortreal = self.real_reference_is_short(addr)?;
                    return Ok(Target {
                        reference_scopes: Vec::new(),
                        binding: Binding {
                            address,
                            width: 0,
                            signed: false,
                            two_state: false,
                            shortreal,
                            automatic: false,
                        },
                        valid: "1".to_owned(),
                        width: 0,
                        signed: false,
                        selection: None,
                        net: None,
                        plain_net: false,
                        sequence_local: false,
                        reference: None,
                        tagged_commit: None,
                        shadow: None,
                    });
                }
                let selection = bit
                    .as_ref()
                    .map(|index| self.index(index).map(Selection::Bit))
                    .transpose()?;
                return Ok(Target {
                    reference_scopes: Vec::new(),
                    binding: Binding {
                        address: "NULL".to_owned(),
                        width: *width,
                        signed: *signed,
                        two_state: *two_state,
                        shortreal: false,
                        automatic: true,
                    },
                    valid: "1".to_owned(),
                    width: if selection.is_some() { 1 } else { *width },
                    signed: if selection.is_some() { false } else { *signed },
                    selection,
                    net: None,
                    plain_net: false,
                    sequence_local: false,
                    reference: Some(address),
                    tagged_commit: None,
                    shadow: None,
                });
            }
            IrLhs::Stream { width, .. } => {
                let read = IrExpr::new(IrExprKind::Fill(0), *width, false, Some(0));
                let mut scopes = Vec::new();
                let pointer = self.reference_argument_with_scopes(
                    lhs,
                    &read,
                    *width,
                    false,
                    false,
                    &mut scopes,
                )?;
                return Ok(Target {
                    reference_scopes: scopes,
                    binding: Binding {
                        address: "NULL".into(),
                        width: *width,
                        signed: false,
                        two_state: false,
                        shortreal: false,
                        automatic: false,
                    },
                    valid: "1".into(),
                    selection: None,
                    width: *width,
                    signed: false,
                    net: None,
                    plain_net: false,
                    sequence_local: false,
                    reference: Some(pointer),
                    tagged_commit: None,
                    shadow: None,
                });
            }
        };
        let mut target = self.target_with(binding, valid, selection, net, lhs);
        target.plain_net = match lhs {
            IrLhs::Whole(index)
            | IrLhs::Bit(index, ..)
            | IrLhs::Part(index, ..)
            | IrLhs::IdxPart(index, ..) => self
                .ctx
                .model
                .signal(*index)
                .net_driver
                .is_some_and(|(group, _)| self.ctx.model.net_group(group).plain),
            _ => false,
        };
        target.shadow = match lhs {
            IrLhs::Whole(index)
            | IrLhs::Bit(index, ..)
            | IrLhs::Part(index, ..)
            | IrLhs::IdxPart(index, ..)
                if self.ctx.model.nba_shadowed(*index)
                    && self.callback_results.last() != Some(&Some(*index)) =>
            {
                Some(ShadowTarget {
                    address: format!(
                        "&{}",
                        super::super::model::nba_shadow_name(&self.ctx.model.signal(*index).c_name)
                    ),
                    cell: None,
                })
            }
            _ => None,
        };
        Ok(target)
    }

    /// The target of a packed lvalue `lhs` with its storage, guard and
    /// selection found, and no shadow.
    fn target_with(
        &self,
        binding: Binding,
        valid: String,
        selection: Option<Selection>,
        net: Option<(String, usize)>,
        lhs: &IrLhs,
    ) -> Target {
        let (width, signed) = match &selection {
            None => (binding.width, binding.signed),
            Some(Selection::Bit(_)) => (1, false),
            Some(Selection::Part(left, right)) => ((left.abs_diff(*right) + 1) as u32, false),
            Some(Selection::Indexed(_, width, _)) | Some(Selection::PackedChain(_, width)) => {
                (*width, false)
            }
        };
        let sequence_local = matches!(lhs, IrLhs::WholeRef { addr, .. } if self.sequence_addresses.contains_key(addr));
        Target {
            reference_scopes: Vec::new(),
            binding,
            valid,
            selection,
            width,
            signed,
            net,
            plain_net: false,
            sequence_local,
            reference: None,
            tagged_commit: None,
            shadow: None,
        }
    }

    pub(super) fn release_target(&mut self, target: Target) {
        if let Some(Selection::Indexed(base, ..)) = target.selection {
            self.discard(base);
        }
        // Receiver plans are captured before the write kind is known; only a
        // queued write reads them, so mark them used for blocking writes.
        if let Some(tagged) = &target.tagged_commit {
            for (receiver, ..) in &tagged.checks {
                self.line(format!("(void){receiver};"));
            }
        }
        for scope in target.reference_scopes.into_iter().rev() {
            self.line(format!("llg_value_scope_end({scope});"));
        }
    }

    fn target_tagged_select(
        &mut self,
        mut target: Target,
        steps: &[IrTaggedSelectStep],
        signed: bool,
        two_state: bool,
        location: &str,
    ) -> Result<Target, String> {
        if steps.is_empty() || target.selection.is_some() || target.binding.width == 0 {
            return Err("tagged lvalue requires an unselected packed receiver".to_owned());
        }
        let root_width = target.binding.width;
        let plan = self.scalar(
            "sv4_select_plan_t",
            format!("sv4_select_plan_init({root_width})"),
        );
        let valid = self.scalar("int32_t", format!("({})", target.valid));
        let root_value = target.reference.as_ref().map_or_else(
            || format!("sv4_clone({})", target.binding.address),
            |reference| format!("llg_rt_ref_read({reference})"),
        );
        let mut current = self.value(
            format!(
                "({valid} ? {root_value} : sv4_x({root_width}, {}))",
                u8::from(target.binding.signed)
            ),
            root_width,
            target.binding.signed,
        );
        // Only direct packed storage can be a queued tagged-member target;
        // reference roots reject nonblocking writes before reaching commit.
        let commit_checks = target.reference.is_none() && target.net.is_none();
        let mut checks = Vec::new();
        for step in steps {
            let index = self.expression(&step.selection.base)?;
            if let (true, Some(guard)) = (commit_checks, &step.guard) {
                let receiver = self.scalar("sv4_select_plan_t", plan.clone());
                checks.push((
                    receiver,
                    guard.tag_width,
                    guard.member_index,
                    guard.member_name.clone(),
                ));
            }
            self.line(format!(
                "sv4_select_plan_step_at(&{plan}, {}, {});",
                index.address(),
                step.selection.width
            ));
            if let Some(guard) = &step.guard {
                if guard.tag_width == 0 || guard.tag_width > current.width {
                    return Err("tagged union guard width exceeds its receiver".to_owned());
                }
                let right = current.width - guard.tag_width;
                let left = current.width - 1;
                let tag = self.value(
                    format!("sv4_part_select({}, {left}LL, {right}LL)", current.code),
                    guard.tag_width,
                    false,
                );
                let matches = self.tagged_member_matches(tag, guard);
                self.line(format!("if ({valid} && !{matches}) {{"));
                self.report_tagged_access(&guard.member_name, location);
                self.line(format!("{valid} = 0;"));
                self.line("}");
            }
            let width = step.selection.width;
            let selected = self.value(format!("sv4_x({width}, 0)"), width, false);
            self.line(format!("if ({valid}) {{"));
            self.assign(
                &format!("&{}", selected.code),
                &format!(
                    "sv4_idx_part_select_value({}, {}, {width}, 0)",
                    current.code, index.code
                ),
            );
            self.line("}");
            self.discard(current);
            current = selected;
            if step.two_state {
                let code = format!("sv4_to_two_state({})", current.code);
                current = self.replace(current, code, width, false);
            }
            self.discard(index);
        }
        self.discard(current);
        let last = steps.last().expect("tagged selection steps are nonempty");
        target.selection = Some(Selection::PackedChain(plan, last.selection.width));
        target.width = last.selection.width;
        target.signed = signed;
        target.binding.two_state |= two_state;
        target.valid = valid;
        if !checks.is_empty() {
            target.tagged_commit = Some(TaggedCommit {
                checks,
                location: location.to_owned(),
            });
        }
        Ok(target)
    }

    fn select_code(&self, target: &Target, source: &str) -> String {
        match &target.selection {
            None => format!("sv4_clone(&({source}))"),
            Some(Selection::PackedChain(plan, _)) => {
                format!("sv4_select_plan_read({source}, &{plan})")
            }
            Some(Selection::Bit(index)) => format!("sv4_bit_select({source}, {index})"),
            Some(Selection::Part(left, right)) => {
                format!("sv4_part_select({source}, {left}LL, {right}LL)")
            }
            Some(Selection::Indexed(base, width, neg)) => format!(
                "sv4_idx_part_select_value({source}, {}, {width}, {})",
                base.code,
                u8::from(*neg)
            ),
        }
    }

    /// Read a target. A selection of a two-state target reads 0 at the
    /// positions it does not have (S07-D7).
    pub(super) fn read_target(&mut self, target: &Target) -> Value {
        let value = self.read_target_bits(target);
        let may_miss = match &target.selection {
            None => false,
            Some(Selection::Part(left, right)) => {
                left.min(right) < &0 || left.max(right) >= &i64::from(target.binding.width)
            }
            Some(Selection::Bit(_) | Selection::Indexed(..) | Selection::PackedChain(..)) => true,
        };
        if may_miss && target.binding.two_state {
            self.convert(value, target.width, target.signed, true, false)
        } else {
            value
        }
    }

    /// [`Self::read_target`] before a two-state selection gets its state
    /// domain: an X bit stands for each position the target does not have.
    fn read_target_bits(&mut self, target: &Target) -> Value {
        if let Some(reference) = &target.reference {
            let whole = self.value(
                format!("llg_rt_ref_read({reference})"),
                target.binding.width,
                target.binding.signed,
            );
            if target.selection.is_none() {
                return whole;
            }
            let code = self.select_code(target, &whole.code);
            let value = self.replace(whole, code, target.width, false);
            return self.convert(value, target.width, target.signed, false, false);
        }
        if matches!(target.selection, Some(Selection::PackedChain(..))) {
            // An invalid unpacked index supplies a default whole element.
            let whole = self.value(
                format!(
                    "({}) ? sv4_clone({}) : {}",
                    target.valid,
                    target.binding.address,
                    super::super::constants::packed_default(
                        target.binding.width,
                        target.binding.signed,
                        target.binding.two_state,
                    )
                ),
                target.binding.width,
                target.binding.signed,
            );
            let code = self.select_code(target, &whole.code);
            let value = self.replace(whole, code, target.width, false);
            return self.convert(value, target.width, target.signed, false, false);
        }
        if target.width == 0 {
            return self.real_cell_read(&target.valid, &target.binding.address);
        }
        if target.selection.is_none()
            && target.net.is_none()
            && !target.sequence_local
            && self.owns_nothing(target.width)
            && (target.binding.width, target.binding.signed) == (target.width, target.signed)
        {
            // The storage keeps its type's shape (`narrow.rs`): its words, or
            // the default's, are put into the temporary, which copies no
            // descriptor. A statement, not a conditional operator (see
            // `Frame::real_cell_read`).
            let mut value = self.reserve(target.width, target.signed);
            // Every path puts the target's shape: a narrow tree reads the
            // temporary as storage (`narrow.rs`).
            value.shaped = true;
            let put = self.put_words(&value, &target.binding.address);
            if target.valid == "1" {
                self.line(put);
            } else {
                let shape = format!("{}, {}", target.width, u8::from(target.signed));
                let default = if target.binding.two_state {
                    format!("llg_nv_put(&{}, 0ULL, {shape});", value.code)
                } else {
                    format!("llg_nv_put_x(&{}, {shape});", value.code)
                };
                self.line(format!("if ({}) {put} else {default}", target.valid));
            }
            return value;
        }
        let code = format!(
            "({}) ? {} : {}",
            target.valid,
            self.select_code(target, &format!("*({})", target.binding.address)),
            super::super::constants::packed_default(
                target.width,
                target.signed,
                target.binding.two_state
            )
        );
        self.value(code, target.width, target.signed)
    }

    pub(super) fn set_selected(&mut self, selection: &Selection, destination: &str, source: &str) {
        self.line(match selection {
            Selection::PackedChain(plan, _) => {
                format!("sv4_select_plan_set(&{destination}, &{plan}, {source});")
            }
            Selection::Bit(index) => {
                format!("sv4_bit_select_set(&{destination}, {index}, {source});")
            }
            Selection::Part(left, right) => {
                format!("sv4_part_select_set(&{destination}, {left}LL, {right}LL, {source});")
            }
            Selection::Indexed(base, width, neg) => format!(
                "sv4_idx_part_select_set_value(&{destination}, {}, {width}, {}, {source});",
                base.code,
                u8::from(*neg)
            ),
        });
    }

    /// The address of `selection`'s plan, which the selected stores take by
    /// pointer (a plan passed by value is a stack copy of its own at every
    /// call site of an unoptimized build), and whether it reverses.
    pub(super) fn selection_plan(
        &mut self,
        selection: &Selection,
        storage_width: u32,
    ) -> (String, bool) {
        let (constructor, arguments, reverse) = match selection {
            Selection::PackedChain(plan, _) => return (format!("&{plan}"), false),
            Selection::Bit(index) => (
                "sv4_select_plan_bit_to",
                format!("{storage_width}, {index}"),
                false,
            ),
            Selection::Part(left, right) => (
                "sv4_select_plan_part_to",
                format!("{storage_width}, {left}LL, {right}LL"),
                left < right,
            ),
            Selection::Indexed(base, width, negative) => (
                "sv4_select_plan_indexed_to",
                format!(
                    "{storage_width}, {}, {width}, {}",
                    base.address(),
                    u8::from(*negative)
                ),
                false,
            ),
        };
        let plan = self.pooled_plan(constructor, arguments);
        (format!("&{plan}"), reverse)
    }

    pub(super) fn store(
        &mut self,
        target: &Target,
        value: Value,
        nba: bool,
        ticks: &str,
    ) -> Result<(), String> {
        let cancellation_mark = self.cancellation_mark();
        let binding = &target.binding;
        if nba && target.plain_net {
            return Err(PLAIN_NET_NONBLOCKING.to_owned());
        }
        if nba && binding.width == 0 && binding.automatic {
            return Err(pending("queued writes to automatic real cells"));
        }
        // A read-only evaluator may only write its own automatic frame. These
        // writes are private calculations, so they copy directly instead of
        // passing through `llg_ba`, which notifies waiters and is suppressed in
        // read-only scheduling regions.
        if self.read_only_callback {
            if !binding.automatic
                || nba
                || target.reference.is_some()
                || target.net.is_some()
                || target.sequence_local
            {
                return Err(pending(
                    "side-effect-capable evaluator expressions: callback helper writes visible state",
                ));
            }
            let value = self.convert(
                value,
                target.width,
                target.signed,
                binding.two_state,
                binding.shortreal,
            );
            self.check_two_state_store(&binding.address, &value)?;
            let value = self.own(value);
            match (&target.selection, target.width) {
                (None, 0) => self.line(format!(
                    "if ({}) {{ *({}) = {}; }}",
                    target.valid, binding.address, value.code
                )),
                (None, _) => self.line(format!(
                    "if ({}) {{ sv4_move({}, &{}); }}",
                    target.valid, binding.address, value.code
                )),
                (Some(selection), _) => {
                    let updated = self.value(
                        format!("sv4_clone({})", binding.address),
                        binding.width,
                        binding.signed,
                    );
                    self.set_selected(selection, &updated.code, &value.code);
                    self.line(format!(
                        "if ({}) {{ sv4_move({}, &{}); }}",
                        target.valid, binding.address, updated.code
                    ));
                    self.discard(updated);
                }
            }
            self.discard(value);
            return Ok(());
        }
        // Lowering gives a variable or an array's cells a shadow only when
        // every write of them is such an update; a declaration initializer
        // runs before them.
        if target.shadow.is_some() {
            let update = nba
                && ticks == "0"
                && !self.updates.any()
                && target.tagged_commit.is_none()
                && target.net.is_none();
            if !update && !(!nba && self.static_initialization) {
                return Err(
                    "a variable or array with nonblocking shadows is written other than by an untimed nonblocking update"
                        .to_owned(),
                );
            }
        }
        let value = self.convert(
            value,
            target.width,
            target.signed,
            binding.two_state,
            binding.shortreal,
        );
        self.check_two_state_store(&binding.address, &value)?;
        self.line(format!("if ({}) {{", target.valid));
        if nba {
            self.open_updates();
        }
        if let Some(reference) = &target.reference {
            if nba && target.reference_scopes.is_empty() {
                return Err(pending("nonblocking writes through reference formals"));
            }
            if nba {
                let payload = self.value(
                    format!("sv4_zero({}, {})", binding.width, u8::from(binding.signed)),
                    binding.width,
                    binding.signed,
                );
                let mask = self.value(
                    format!("sv4_zero({}, 0)", binding.width),
                    binding.width,
                    false,
                );
                let ones = self.value(
                    format!("sv4_fill(1, {}, 0)", target.width),
                    target.width,
                    false,
                );
                if let Some(selection) = &target.selection {
                    self.set_selected(selection, &payload.code, &value.code);
                    self.set_selected(selection, &mask.code, &ones.code);
                } else {
                    self.line(format!("sv4_copy(&{}, &{});", payload.code, value.code));
                    self.line(format!("sv4_copy(&{}, &{});", mask.code, ones.code));
                }
                self.line(format!(
                    "llg_ref_nba_masked({reference}, {}, {}, {ticks});",
                    payload.code, mask.code
                ));
                self.discard(ones);
                self.discard(mask);
                self.discard(payload);
            } else {
                match &target.selection {
                    None => self.line(format!("llg_ref_write({reference}, {});", value.code)),
                    Some(Selection::Bit(index)) => {
                        // target() already captured the checked native index once.
                        self.line(format!(
                            "llg_ref_write_bit({reference}, {index}, {});",
                            value.code
                        ));
                    }
                    Some(selection) => {
                        let updated = self.value(
                            format!("llg_rt_ref_read({reference})"),
                            binding.width,
                            binding.signed,
                        );
                        self.set_selected(selection, &updated.code, &value.code);
                        let mask = self.value(
                            format!("sv4_zero({}, 0)", binding.width),
                            binding.width,
                            false,
                        );
                        let ones = self.value(
                            format!("sv4_fill(1, {}, 0)", target.width),
                            target.width,
                            false,
                        );
                        self.set_selected(selection, &mask.code, &ones.code);
                        self.line(format!(
                            "llg_ref_write_masked({reference}, {}, {});",
                            updated.code, mask.code
                        ));
                        self.discard(ones);
                        self.discard(mask);
                        self.discard(updated);
                    }
                }
            }
        } else if target.sequence_local {
            if nba {
                return Err("sequence locals cannot be nonblocking targets".to_owned());
            }
            if let Some(selection) = &target.selection {
                // A selected local (`v[3:0] = e`, 16.10) updates its bits of
                // the thread's current value.
                let updated = self.value(
                    format!("sv4_clone({})", binding.address),
                    binding.width,
                    binding.signed,
                );
                self.set_selected(selection, &updated.code, &value.code);
                self.line(format!(
                    "llg_sequence_local_write({}, {});",
                    binding.address, updated.code
                ));
                self.discard(updated);
            } else {
                self.line(format!(
                    "llg_sequence_local_write({}, {});",
                    binding.address, value.code
                ));
            }
        } else if target.width == 0 {
            let call = if nba {
                format!(
                    "llg_nba_d_after({}, {}, {ticks});",
                    binding.address, value.code
                )
            } else {
                format!("llg_ba_d({}, {});", binding.address, value.code)
            };
            self.line(call);
        } else if let Some(selection) = &target.selection {
            if let (true, Some(tagged), None) = (nba, &target.tagged_commit, &target.net) {
                let (plan, reverse) = self.selection_plan(selection, binding.width);
                let checks = tagged
                    .checks
                    .iter()
                    .map(|(receiver, tag_width, member_index, member_name)| {
                        format!(
                            "{{ .receiver_plan = {receiver}, .tag_width = {tag_width}, .member_index = {member_index}, .member_name = {} }}",
                            c_string_literal(member_name)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                self.line(format!(
                    "llg_nba_tagged_selected_after({}, {}, {plan}, {}, {ticks}, (const llg_ref_tag_check_t[]){{ {checks} }}, {}, {});",
                    binding.address,
                    value.code,
                    u8::from(reverse),
                    tagged.checks.len(),
                    c_string_literal(&tagged.location)
                ));
            } else if let (true, Some(shadow)) = (nba, &target.shadow) {
                let (plan, reverse) = self.selection_plan(selection, binding.width);
                let address = &shadow.address;
                self.line(match &shadow.cell {
                    None => format!(
                        "llg_nba_shadow_selected({address}, {}, {plan}, {});",
                        value.code,
                        u8::from(reverse)
                    ),
                    Some(cell) => format!(
                        "llg_nba_element_shadow_selected({address}, {cell}, {}, {plan}, {});",
                        value.code,
                        u8::from(reverse)
                    ),
                });
            } else if nba {
                let (plan, reverse) = self.selection_plan(selection, binding.width);
                self.line(if let Some((name, slot)) = &target.net {
                    format!(
                        "llg_nba_net_selected_after(&{name}, {slot}, {}, {plan}, {}, {ticks});",
                        value.code,
                        u8::from(reverse)
                    )
                } else {
                    format!(
                        "llg_nba_selected_after({}, {}, {plan}, {}, {ticks});",
                        binding.address,
                        value.code,
                        u8::from(reverse)
                    )
                });
            } else {
                if let (Some((name, _)), true) = (&target.net, target.plain_net) {
                    if let Selection::Part(left, right) = selection {
                        net_part_count(*left, *right)?;
                    }
                    let Some(low) = self.selection_low(selection) else {
                        return Err("a plain net group stored through a packed chain".to_owned());
                    };
                    let output = self.comb_net_output(name);
                    self.line(format!(
                        "llg_net_store_bits(&{name}, {low}, {}u, {}, {output});",
                        target.width,
                        value.address()
                    ));
                } else if let Some((name, slot)) = &target.net {
                    let (plan, reverse) = self.selection_plan(selection, binding.width);
                    self.line(format!(
                        "llg_net_write_selected(&{name}, {slot}, {}, {plan}, {});",
                        value.code,
                        u8::from(reverse)
                    ));
                } else if let Some(low) = (target.width <= u64::BITS)
                    .then(|| self.selection_low(selection))
                    .flatten()
                {
                    let (prefix, suffix) = self.bits_store(&binding.address, &low, target.width);
                    let (a, b) =
                        self.value_words(&value, target.width, target.signed, binding.two_state);
                    self.line(format!("{prefix}{a}, {b}{suffix}"));
                } else if binding.width > u64::BITS && !self.comb_output_target(&binding.address) {
                    // A wide target takes the selected bits in place, without
                    // a temporary of its whole value.
                    let (plan, reverse) = self.selection_plan(selection, binding.width);
                    let entry = if self.local_store(&binding.address) {
                        "llg_ba_local_selected"
                    } else {
                        "llg_ba_selected"
                    };
                    self.line(format!(
                        "{entry}({}, {}, {plan}, {});",
                        binding.address,
                        value.address(),
                        u8::from(reverse)
                    ));
                } else {
                    let updated = self.value(
                        format!("sv4_clone({})", binding.address),
                        binding.width,
                        binding.signed,
                    );
                    self.set_selected(selection, &updated.code, &value.code);
                    let store = self.blocking_store(binding, &updated.address());
                    self.line(store);
                    self.discard(updated);
                }
            }
        } else if let (Some((name, _)), true) = (&target.net, target.plain_net) {
            let output = self.comb_net_output(name);
            self.line(format!(
                "llg_net_store_bits(&{name}, 0LL, {}u, {}, {output});",
                target.width,
                value.address()
            ));
        } else if let Some(consumer) = self.words_consumer(target, nba) {
            let (a, b) = self.value_words(&value, target.width, target.signed, binding.two_state);
            self.line(consumer.call(&a, &b));
        } else {
            let store = match (&target.net, nba) {
                (Some((name, slot)), false) => {
                    format!("llg_net_write(&{name}, {slot}, {});", value.code)
                }
                (Some((name, slot)), true) => format!(
                    "llg_nba_net_after(&{name}, {slot}, {}, {ticks});",
                    value.code
                ),
                (None, false) => self.blocking_store(binding, &value.address()),
                (None, true) => match &target.shadow {
                    Some(ShadowTarget {
                        address,
                        cell: None,
                    }) => format!("llg_nba_shadow({address}, {});", value.address()),
                    Some(ShadowTarget {
                        address,
                        cell: Some(cell),
                    }) => format!(
                        "llg_nba_element_shadow({address}, {cell}, {});",
                        value.address()
                    ),
                    None => format!(
                        "llg_nba_after({}, {}, {ticks});",
                        binding.address, value.code
                    ),
                },
            };
            self.line(store);
        }
        if nba {
            self.close_updates();
        }
        self.line("}");
        self.discard(value);
        self.cancellation_check_covering(cancellation_mark)
    }

    /// The entry of a whole store into `target` that takes a narrow value by
    /// its words (`rt/value/class.h`): a nonblocking shadow's update, or a
    /// member's or an unobserved local's blocking store, the latter a store
    /// in line where `Frame::active_locals` holds (a plain net's store is
    /// `assign_net_bits`). `None` for every other store, which takes a
    /// descriptor: wider values, selections, references, publishing and
    /// queued writes.
    pub(super) fn words_consumer(&mut self, target: &Target, nba: bool) -> Option<WordsConsumer> {
        let binding = &target.binding;
        if self.read_only_callback
            || target.reference.is_some()
            || target.sequence_local
            || target.selection.is_some()
            || target.tagged_commit.is_some()
            || !ValueClass::of(target.width, !binding.two_state).narrow()
        {
            return None;
        }
        let shape = format!(", {}, {})", target.width, u8::from(target.signed));
        let (prefix, suffix, descriptor) = match (&target.net, nba, &target.shadow) {
            (None, false, None) => {
                let address = &binding.address;
                if let Some(output) = self.comb_output(address) {
                    (
                        format!("llg_comb_store_v({address}, "),
                        format!(", {output}u);"),
                        (
                            format!("llg_comb_store({address}, "),
                            format!(", {output}u);"),
                        ),
                    )
                } else if self.local_store(address) && self.active_locals {
                    return Some(WordsConsumer::words_only(
                        format!("llg_nv_store_words({address}, "),
                        format!(", {}, {});", target.width, u8::from(target.signed)),
                        target.width,
                        target.signed,
                    ));
                } else if self.local_store(address) {
                    (
                        format!("llg_ba_local_v({address}, "),
                        ");".to_owned(),
                        (format!("llg_ba_local({address}, "), ");".to_owned()),
                    )
                } else {
                    return None;
                }
            }
            (None, true, Some(ShadowTarget { address, cell })) => match cell {
                None => (
                    format!("llg_nba_shadow_v({address}, {}, ", binding.address),
                    format!("{shape};"),
                    (format!("llg_nba_shadow({address}, "), ");".to_owned()),
                ),
                Some(cell) => (
                    format!("llg_nba_element_shadow_v({address}, {cell}, "),
                    format!("{shape};"),
                    (
                        format!("llg_nba_element_shadow({address}, {cell}, "),
                        ");".to_owned(),
                    ),
                ),
            },
            _ => return None,
        };
        Some(WordsConsumer::new(prefix, suffix, descriptor))
    }

    /// The words of `value`, a packed value of the static shape `width`,
    /// `signed` (1 to 64 bits): read in place, as the value's storage keeps
    /// that shape. `known`: the value has no X or Z (a two-state value).
    pub(super) fn value_words(
        &self,
        value: &Value,
        width: u32,
        signed: bool,
        known: bool,
    ) -> (String, String) {
        let address = value.address();
        let arguments = format!("{address}, {width}, {}", u8::from(signed));
        let b = if known || self.two_state_cells.contains(&address) {
            "0ULL".to_owned()
        } else {
            format!("LLG_NV_B({arguments})")
        };
        (format!("LLG_NV_A({arguments})"), b)
    }

    /// An assignment whose store takes a narrow value by its words
    /// (`words_consumer`), when the value is a narrow tree or a known
    /// constant: the target is found first (a cell from pure indices, so
    /// nothing the value reads can change and no effect moves), then each
    /// branch of the tree hands its words to the store, so no temporary holds
    /// the value on its native path. `Ok(false)`: not such an assignment,
    /// and nothing was emitted.
    pub(super) fn assign_words(
        &mut self,
        lhs: &IrLhs,
        rhs: &IrExpr,
        nba: bool,
    ) -> Result<bool, String> {
        // A bracket of updates encloses only the call that queues them, never
        // the evaluation of its value (`updates`).
        if self.read_only_callback || (nba && self.updates.any()) {
            return Ok(false);
        }
        if self.assign_net_bits(lhs, rhs, nba)? || (!nba && self.assign_bits(lhs, rhs)?) {
            return Ok(true);
        }
        // A variable or a local's storage is found without emitting anything
        // (a native object's or a container's member is not: its address is
        // computed); a cell's indices are evaluated only once the assignment
        // is known to be one.
        let whole = match lhs {
            IrLhs::Whole(index) if self.callback_results.last() != Some(&Some(*index)) => {
                Some(self.target(lhs)?)
            }
            IrLhs::WholeRef {
                addr,
                shortreal: false,
                ..
            } if addr
                .strip_prefix('&')
                .is_some_and(|name| self.ctx.model.native_access(name).is_none()) =>
            {
                Some(self.target(lhs)?)
            }
            IrLhs::ArrayElem {
                arr,
                indices,
                elem_sel: IrElemSel::Whole,
            } if nba
                && self.ctx.model.nba_cell_shadow(*arr, indices).is_some()
                && !self.ctx.model.array(*arr).real
                && indices.iter().all(|index| narrow::pure(index, 0)) =>
            {
                None
            }
            _ => return Ok(false),
        };
        let (width, signed, two_state) = match (&whole, lhs) {
            (Some(target), _) => (target.width, target.signed, target.binding.two_state),
            (None, IrLhs::ArrayElem { arr, .. }) => {
                let array = self.ctx.model.array(*arr);
                (array.elem_width, array.signed, array.two_state)
            }
            _ => return Err("an assignment target lost its kind".to_owned()),
        };
        let constant = narrow::known_initial(rhs, width);
        let words = ValueClass::of(width, !two_state).narrow()
            && (constant.is_some() || self.narrow_assignable(rhs, width, signed, two_state));
        let target = match whole {
            Some(target) if words && self.words_consumer(&target, nba).is_some() => target,
            Some(target) => {
                self.release_target(target);
                return Ok(false);
            }
            None if words => self.target(lhs)?,
            None => return Ok(false),
        };
        let cancellation_mark = self.cancellation_mark();
        let consumer = self
            .words_consumer(&target, nba)
            .ok_or("a narrow cell store has no by-value entry")?;
        self.line(format!("if ({}) {{", target.valid));
        match constant {
            Some(word) => self.line(consumer.call(&format!("{word}ULL"), "0ULL")),
            None => {
                if !self.narrow_consume_assigned(rhs, width, signed, two_state, &consumer)? {
                    return Err("a narrow tree planned for a store did not render".to_owned());
                }
            }
        }
        self.line("}");
        self.release_target(target);
        self.cancellation_check_covering(cancellation_mark)?;
        Ok(true)
    }

    /// A driver's store into a plain net group (`IrNetGroup::plain`) of its
    /// whole net, a bit, a constant part or an indexed part, at the low bit
    /// of the select: a literal where the position is a known constant
    /// (`net_store_low`), so the store builds no select plan. Each store
    /// takes one form of the entry, by a static fact of its value:
    /// `llg_net_store_bits_v` with the words of a known constant or of a
    /// narrow tree that needs no test; otherwise `llg_net_store_bits` with a
    /// descriptor, which a narrow or wide tree writes from both its
    /// renderings and storage is read through in place. Bits of at most 64
    /// at a known position inside the net take `llg_net_store_in_v` and
    /// `llg_net_store_in` instead, which apply no window. A select's position
    /// is pure (plain groups are driven at constant positions), so evaluating
    /// it before the value moves no effect. `Ok(false)`: not such a store,
    /// and nothing was emitted; the general store takes it with the same
    /// entries.
    fn assign_net_bits(&mut self, lhs: &IrLhs, rhs: &IrExpr, nba: bool) -> Result<bool, String> {
        let (index, select_two_state) = match lhs {
            IrLhs::Whole(index) => (*index, false),
            IrLhs::Bit(index, idx, two_state) if narrow::pure(idx, 0) => (*index, *two_state),
            IrLhs::Part(index, .., two_state) => (*index, *two_state),
            IrLhs::IdxPart(index, base, .., two_state) if narrow::pure(base, 0) => {
                (*index, *two_state)
            }
            _ => return Ok(false),
        };
        if self.callback_results.last() == Some(&Some(index)) {
            return Ok(false);
        }
        let signal = self.ctx.model.signal(index);
        let Some((group, _)) = signal.net_driver else {
            return Ok(false);
        };
        let group = self.ctx.model.net_group(group);
        if !group.plain || !signal.net_alias.is_empty() {
            return Ok(false);
        }
        if nba {
            return Err(PLAIN_NET_NONBLOCKING.to_owned());
        }
        let name = group.c_name.clone();
        let width = signal.ty.width();
        let two_state = signal.ty.two_state() || select_two_state;
        let (count, signed) = match lhs {
            IrLhs::Whole(_) => (width, signal.ty.signed()),
            IrLhs::Bit(..) => (1, false),
            IrLhs::Part(_, left, right, _) => (net_part_count(*left, *right)?, false),
            IrLhs::IdxPart(.., count, _, _) => (*count, false),
            _ => return Err("a plain net store lost its target".to_owned()),
        };
        let cancellation_mark = self.cancellation_mark();
        let low = match lhs {
            IrLhs::Whole(_) => StoreLow::Known(0),
            IrLhs::Part(_, _, right, _) => StoreLow::Known(*right),
            IrLhs::Bit(_, idx, _) => StoreLow::Bit(idx),
            IrLhs::IdxPart(_, base, _, _, negative, _) => StoreLow::Part {
                index: base,
                back: if *negative { count - 1 } else { 0 },
            },
            _ => return Err("a plain net store lost its select".to_owned()),
        };
        let inside = count <= u64::BITS
            && known_store_low(&low).is_some_and(|low| {
                low >= 0
                    && low
                        .checked_add(i64::from(count))
                        .is_some_and(|end| end <= i64::from(group.width))
            });
        let entry = if inside {
            "llg_net_store_in"
        } else {
            "llg_net_store_bits"
        };
        let low = self.store_low(low)?;
        let output = self.comb_net_output(&name);
        let consumer = WordsConsumer::new(
            format!("{entry}_v(&{name}, {low}, {count}u, "),
            format!(", {output});"),
            (
                format!("{entry}(&{name}, {low}, {count}u, "),
                format!(", {output});"),
            ),
        );
        let mut exact = None;
        if ValueClass::of(count, !two_state).narrow() {
            if let Some(word) = narrow::known_initial(rhs, count) {
                self.line(consumer.call(&format!("{word}ULL"), "0ULL"));
            } else if !self
                .narrow_consume_assigned_once(rhs, count, signed, two_state, &consumer)?
            {
                let value = self.operand(rhs)?;
                let value = self.convert(value, count, signed, two_state, false);
                self.line(consumer.descriptor_call(&value.address()));
                self.discard(value);
            }
        } else if let Some((view, wide_exact)) =
            self.wide_assigned(rhs, count, signed, two_state)?
        {
            self.line(consumer.descriptor_call(&view.address()));
            exact = Some(wide_exact);
        } else {
            let value = self.operand(rhs)?;
            let value = self.convert(value, count, signed, two_state, false);
            self.line(consumer.descriptor_call(&value.address()));
            self.discard(value);
        }
        if let Some(exact) = exact {
            self.discard(exact);
        }
        self.cancellation_check_covering(cancellation_mark)?;
        Ok(true)
    }

    /// The `low` argument of a store by words that starts at `low`
    /// (`llg_ba_bits_v`, `llg_net_store_bits_v`): a literal where the
    /// position is a known constant, else the low bit computed from the
    /// index's words in line (`llg_nv_bit_low`, `llg_nv_part_low`, INT64_MIN
    /// for an unknown index), so no select plan is built. The entries apply
    /// the window rule of IEEE 1800-2009 11.5.1 to bits outside the target.
    fn store_low(&mut self, low: StoreLow<'_>) -> Result<String, String> {
        match low {
            StoreLow::Known(low) => Ok(int64_literal(low)),
            // A low bit that is the select's index is spelled as the index's
            // payload (`(int64_t)<i>ULL`): an instance body shares it as the
            // record field its other uses of the index read
            // (`model/sharing.rs`).
            StoreLow::Bit(index) | StoreLow::Part { index, back: 0 }
                if known_index(index).is_some() =>
            {
                Ok(format!("(int64_t){}ULL", known_index(index).unwrap_or(0)))
            }
            StoreLow::Part { index, back } if known_index(index).is_some() => Ok(int64_literal(
                known_index(index).unwrap_or(0) - i64::from(back),
            )),
            StoreLow::Bit(index) => {
                let index = self.index(index)?;
                Ok(self.pooled_scalar(Pooled::I64, format!("llg_nv_bit_low({index})")))
            }
            StoreLow::Part { index, back } => {
                let number = self.pooled_scalar(Pooled::I64, "0".to_owned());
                let known = self.index_i64(index, &number)?;
                Ok(self.part_low(&known, &number, back))
            }
        }
    }

    /// The low bit of a part `back` bits below the index `number`, known
    /// when `known`, into `number`: a statement of its own, so no value is
    /// live across the call in the store's arguments (Clang at -O0 gives
    /// each such value a stack slot of its own, per site).
    fn part_low(&mut self, known: &str, number: &str, back: u32) -> String {
        self.line(format!(
            "{number} = llg_nv_part_low({known}, {number}, {back}u);"
        ));
        number.to_owned()
    }

    /// [`Self::store_low`] of a select evaluated by [`Self::target`]; `None`
    /// for one the stores by words do not take (a part whose bits reverse,
    /// a packed chain, which has its plan already).
    fn selection_low(&mut self, selection: &Selection) -> Option<String> {
        match selection {
            Selection::Part(left, right) if left >= right => Some(int64_literal(*right)),
            Selection::Bit(index) => {
                Some(self.pooled_scalar(Pooled::I64, format!("llg_nv_bit_low({index})")))
            }
            Selection::Indexed(base, width, negative) => {
                let back = if *negative { width - 1 } else { 0 };
                let number = self.pooled_scalar(Pooled::I64, "0".to_owned());
                let known = if ValueClass::of(base.width, true).narrow() && base.fill.is_none() {
                    let (a, b) = self.value_words(base, base.width, base.signed, false);
                    format!(
                        "llg_nv_index_i64({a}, {b}, {}, {}, &{number})",
                        base.width,
                        u8::from(base.signed)
                    )
                } else {
                    format!("sv4_to_index_i64({}, &{number})", base.code)
                };
                let known = self.pooled_scalar(Pooled::I32, known);
                Some(self.part_low(&known, &number, back))
            }
            Selection::Part(..) | Selection::PackedChain(..) => None,
        }
    }

    /// The call around the words of a blocking store of `count` (1 to 64)
    /// bits from `low` into the packed storage at `address`, of any width:
    /// a combinational member's output, a proven frame cell or published
    /// storage, as [`Self::blocking_store`] picks them.
    fn bits_store(&mut self, address: &str, low: &str, count: u32) -> (String, String) {
        if let Some(output) = self.comb_output(address) {
            (
                format!("llg_comb_store_bits_v({address}, {low}, {count}u, "),
                format!(", {output}u);"),
            )
        } else if self.local_store(address) {
            (
                format!("llg_ba_local_bits_v({address}, {low}, {count}u, "),
                ");".to_owned(),
            )
        } else {
            (
                format!("llg_ba_bits_v({address}, {low}, {count}u, "),
                ");".to_owned(),
            )
        }
    }

    /// A blocking assignment of at most 64 bits into a bit, a part, an
    /// indexed part or a one-step packed select of a variable, a local or a
    /// cell of a packed array, of any width, by the words of the value
    /// ([`Self::bits_store`]), so no select plan and no temporary of the
    /// target is built. The value is evaluated before the target, as the
    /// general store does; a narrow tree with a pure target instead hands its
    /// words to the store from both its branches, which no evaluation order
    /// can tell apart. `Ok(false)`: not such an assignment, and nothing was
    /// emitted.
    fn assign_bits(&mut self, lhs: &IrLhs, rhs: &IrExpr) -> Result<bool, String> {
        let (root, (low, count), signed, select_two_state) = match lhs {
            IrLhs::Bit(index, idx, two_state) => (
                IrLhs::Whole(*index),
                (StoreLow::Bit(idx), 1),
                false,
                *two_state,
            ),
            IrLhs::Part(index, left, right, two_state) if left >= right => (
                IrLhs::Whole(*index),
                (StoreLow::Known(*right), net_part_count(*left, *right)?),
                false,
                *two_state,
            ),
            IrLhs::IdxPart(index, base, _, width, negative, two_state) => (
                IrLhs::Whole(*index),
                (
                    StoreLow::Part {
                        index: base,
                        back: if *negative {
                            width.saturating_sub(1)
                        } else {
                            0
                        },
                    },
                    *width,
                ),
                false,
                *two_state,
            ),
            IrLhs::PackedSelect {
                target,
                steps,
                signed,
                two_state,
            } if matches!(
                **target,
                IrLhs::Whole(_)
                    | IrLhs::WholeRef {
                        shortreal: false,
                        ..
                    }
            ) =>
            {
                let Some(select) = chain_low(steps) else {
                    return Ok(false);
                };
                ((**target).clone(), select, *signed, *two_state)
            }
            IrLhs::ArrayElem {
                arr,
                indices,
                elem_sel,
            } => {
                let Some(select) = element_low(elem_sel)? else {
                    return Ok(false);
                };
                let root = IrLhs::ArrayElem {
                    arr: *arr,
                    indices: indices.clone(),
                    elem_sel: IrElemSel::Whole,
                };
                (root, select, false, false)
            }
            _ => return Ok(false),
        };
        if !(1..=u64::BITS).contains(&count) {
            return Ok(false);
        }
        let pure_root = match &root {
            IrLhs::Whole(index) => {
                let signal = self.ctx.model.signal(*index);
                if self.callback_results.last() == Some(&Some(*index))
                    || signal.net_driver.is_some()
                    || !signal.net_alias.is_empty()
                    || self.ctx.model.nba_shadowed(*index)
                    || signal.ty.width() == 0
                {
                    return Ok(false);
                }
                true
            }
            IrLhs::WholeRef { addr, .. } => {
                if addr
                    .strip_prefix('&')
                    .is_none_or(|name| self.ctx.model.native_access(name).is_some())
                    || self.sequence_addresses.contains_key(addr)
                {
                    return Ok(false);
                }
                true
            }
            IrLhs::ArrayElem { arr, indices, .. } => {
                let array = self.ctx.model.array(*arr);
                if array.real
                    || array.elem_width == 0
                    || self.ctx.model.nba_cell_shadow(*arr, indices).is_some()
                {
                    return Ok(false);
                }
                indices.iter().all(|index| narrow::pure(index, 0))
            }
            _ => return Err("a selected store lost its root".to_owned()),
        };
        let pure = pure_root
            && match low {
                StoreLow::Known(_) => true,
                StoreLow::Bit(index) | StoreLow::Part { index, .. } => narrow::pure(index, 0),
            };
        let constant = narrow::known_initial(rhs, count);
        let cancellation_mark = self.cancellation_mark();
        let tree = pure
            && (constant.is_some() || {
                let two_state = select_two_state || self.root_two_state(&root);
                self.narrow_assignable(rhs, count, signed, two_state)
            });
        // The general store's order: the value, then the target.
        let value = if tree {
            None
        } else {
            Some(self.expression(rhs)?)
        };
        let target = self.target(&root)?;
        if target.reference.is_some() || target.net.is_some() || target.binding.width == 0 {
            return Err("a selected store's root is no packed storage".to_owned());
        }
        let address = target.binding.address.clone();
        let two_state = target.binding.two_state || select_two_state;
        let low = self.store_low(low)?;
        self.line(format!("if ({}) {{", target.valid));
        let (prefix, suffix) = self.bits_store(&address, &low, count);
        match value {
            None => {
                let consumer = WordsConsumer::words_only(prefix, suffix, count, signed);
                match constant {
                    Some(word) => self.line(consumer.call(&format!("{word}ULL"), "0ULL")),
                    None => {
                        if !self
                            .narrow_consume_assigned(rhs, count, signed, two_state, &consumer)?
                        {
                            return Err(
                                "a narrow tree planned for a store did not render".to_owned()
                            );
                        }
                    }
                }
            }
            Some(value) => {
                let value = self.convert(value, count, signed, two_state, false);
                self.check_two_state_store(&address, &value)?;
                let (a, b) = self.value_words(&value, count, signed, two_state);
                self.line(format!("{prefix}{a}, {b}{suffix}"));
                self.discard(value);
            }
        }
        self.line("}");
        self.release_target(target);
        self.cancellation_check_covering(cancellation_mark)?;
        Ok(true)
    }

    /// Whether the packed storage `root` (a whole variable, local or array
    /// cell) holds two states.
    fn root_two_state(&self, root: &IrLhs) -> bool {
        match root {
            IrLhs::Whole(index) => self.ctx.model.signal(*index).ty.two_state(),
            IrLhs::WholeRef {
                two_state, addr, ..
            } => {
                *two_state
                    || addr
                        .strip_prefix('&')
                        .and_then(|name| self.lookup(name))
                        .is_some_and(|binding| binding.two_state)
            }
            IrLhs::ArrayElem { arr, .. } => self.ctx.model.array(*arr).two_state,
            _ => false,
        }
    }

    /// The blocking whole write of the packed value at `value` into `binding`.
    /// A local in a proven frame cell (`frame_cells.rs`) has no waiter,
    /// reference, fork capture, monitor, force or foreign reader, so the
    /// runtime only stores it, or the body does in line where
    /// `Frame::active_locals` holds; a model with the VPI catalog exposes its
    /// automatics to the application and keeps the publishing write. A
    /// combinational member stores a packed signal through its output, which
    /// is only a store while nothing but members observes it.
    fn blocking_store(&mut self, binding: &Binding, value: &str) -> String {
        let target = &binding.address;
        if let Some(output) = self.comb_output(target) {
            return format!("llg_comb_store({target}, {value}, {output}u);");
        }
        if !self.local_store(target) {
            format!("llg_ba_from({target}, {value});")
        } else if !self.active_locals {
            format!("llg_ba_local({target}, {value});")
        } else if ValueClass::of(binding.width, !binding.two_state).narrow() {
            let shape = format!("{}, {}", binding.width, u8::from(binding.signed));
            format!(
                "llg_nv_store_words({target}, LLG_NV_A({value}, {shape}), LLG_NV_B({value}, {shape}), {shape});"
            )
        } else {
            format!("sv4_copy({target}, {value});")
        }
    }

    /// Whether a blocking store into `target`, no combinational output,
    /// only stores (`llg_ba_local`) instead of publishing.
    pub(super) fn local_store(&self, target: &str) -> bool {
        self.unobserved_cells.contains(target) && !self.ctx.model.vpi_catalog
    }

    /// Whether `target` is an output of a combinational member's function:
    /// the address of a model signal with packed storage of its own, or of a
    /// cell its function selects at a constant index
    /// ([`Self::comb_output_array`]).
    pub(super) fn comb_output_target(&self, target: &str) -> bool {
        let Some(outputs) = self.comb_outputs.as_ref() else {
            return false;
        };
        outputs.cells.contains(target)
            || target
                .strip_prefix('&')
                .and_then(|name| self.storage_names?.signal_named(name))
                .map(|index| self.ctx.model.signal(index))
                .is_some_and(|signal| {
                    signal.ty.width() != 0
                        && signal.net_driver.is_none()
                        && signal.net_alias.is_empty()
                })
    }

    /// Whether a combinational member's function stores the cells of
    /// `array` it selects at a constant index as its outputs: dense packed
    /// cells of model storage, which a net, a nonblocking shadow or a
    /// descriptor does not keep. Readers of such a cell wait on the cell, so
    /// its store marks only them.
    fn comb_output_array(&self, array: usize) -> bool {
        let info = self.ctx.model.array(array);
        self.comb_outputs.is_some()
            && info.is_model_storage()
            && !info.real
            && !info.sparse()
            && !info.is_net()
            && info.elem_width != 0
            && matches!(
                self.ctx.model.nba_element_shadows(array),
                crate::sim::ir::IrElementShadows::None
            )
    }

    /// How a store into plain group `net` names its writer
    /// (`llg_net_store_bits`): in a combinational member's function the output
    /// index of the group's resolved value, else `LLG_COMB_PUBLISH`.
    fn comb_net_output(&mut self, net: &str) -> String {
        let Some(outputs) = self.comb_outputs.as_mut() else {
            return "LLG_COMB_PUBLISH".to_owned();
        };
        format!("{}u", outputs.output(&format!("&{net}.resolved")))
    }

    /// The output index of `target` in a combinational member's function
    /// ([`Self::comb_output_target`]).
    fn comb_output(&mut self, target: &str) -> Option<usize> {
        if !self.comb_output_target(target) {
            return None;
        }
        Some(self.comb_outputs.as_mut()?.output(target))
    }

    /// The first output index of `count` cells from `first` of dense model
    /// array `array`, stored as one run in a combinational member's
    /// function; `None` when a cell is no output target or already an output.
    pub(super) fn comb_output_run(
        &mut self,
        array: usize,
        first: u64,
        count: u64,
    ) -> Option<usize> {
        let name = &self.ctx.model.array(array).c_name;
        let addresses = (first..first.checked_add(count)?)
            .map(|cell| format!("&{name}[{cell}]"))
            .collect::<Vec<_>>();
        if !addresses
            .iter()
            .all(|address| self.comb_output_target(address))
        {
            return None;
        }
        self.comb_outputs.as_mut()?.run(addresses)
    }

    /// A whole packed element read as a borrow (`operand`): the cell's
    /// address while every index is known and in range, else the address of
    /// a model constant holding the element's default (SV 7.4.6), so no
    /// temporary copies the element. `None` (read an owned copy) for a real
    /// array, or where the default would not be a model constant
    /// (`constant_value`).
    pub(super) fn borrowed_cell(
        &mut self,
        array: usize,
        indices: &[IrExpr],
    ) -> Result<Option<Value>, String> {
        let info = self.ctx.model.array(array);
        let (width, signed) = (info.elem_width, info.signed);
        if info.real
            || width == 0
            || self.ctx.constants.is_none()
            || (self.instance_payloads && width <= u64::BITS)
        {
            return Ok(None);
        }
        let default = info
            .element_uninitialized
            .as_ref()
            .map(emit_const)
            .unwrap_or_else(|| {
                super::super::constants::packed_default(width, signed, info.two_state)
            });
        let (binding, valid) = self.array_cell(array, indices, false)?;
        let address = if valid == "1" {
            binding.address
        } else {
            let default = self.constant_value(default, width, signed, true);
            self.pooled_or_declared(
                Pooled::ConstCell,
                "scalar",
                format!("({valid}) ? {} : {}", binding.address, default.address()),
                false,
            )
            .1
        };
        Ok(Some(Value {
            code: format!("(*{address})"),
            width,
            signed,
            fill: None,
            slot: None,
            borrowed_address: Some(address),
            truth: false,
            two_state: false,
            shaped: true,
        }))
    }

    pub(super) fn array_read(
        &mut self,
        array: usize,
        indices: &[IrExpr],
        selection: &IrElemSel,
        _expr: &IrExpr,
    ) -> Result<Value, String> {
        let (binding, valid) = self.array_cell(array, indices, false)?;
        let selection = self.selection(selection, binding.width)?;
        let (width, signed) = match &selection {
            None => (binding.width, binding.signed),
            Some(Selection::Bit(_)) => (1, false),
            Some(Selection::Part(left, right)) => ((left.abs_diff(*right) + 1) as u32, false),
            Some(Selection::Indexed(_, width, _)) | Some(Selection::PackedChain(_, width)) => {
                (*width, false)
            }
        };
        let uninitialized = self
            .ctx
            .model
            .array(array)
            .element_uninitialized
            .as_ref()
            .filter(|_| selection.is_none())
            .map(emit_const);
        let target = Target {
            binding,
            valid,
            selection,
            width,
            signed,
            net: None,
            plain_net: false,
            sequence_local: false,
            reference: None,
            reference_scopes: Vec::new(),
            tagged_commit: None,
            shadow: None,
        };
        let value = match uninitialized {
            // A whole aggregate element read through an invalid index keeps
            // the element type's per-member state defaults (SV 7.4.6).
            Some(default) => {
                let element = self.select_code(&target, &format!("*({})", target.binding.address));
                self.value(
                    format!("({}) ? {element} : {default}", target.valid),
                    width,
                    signed,
                )
            }
            None => self.read_target_bits(&target),
        };
        self.release_target(target);
        Ok(value)
    }

    pub(super) fn mutation(
        &mut self,
        mutation: &IrMutationExpr,
        expr: &IrExpr,
    ) -> Result<Value, String> {
        let touches = self.pending_touches.len();
        let target = self.target(&mutation.lhs)?;
        self.bindings.push();
        let current = if mutation.reads_current || mutation.post {
            let value = self.read_target(&target);
            let value = self.convert(
                value,
                mutation.current_width,
                mutation.current_signed,
                false,
                false,
            );
            self.bindings.insert(
                "_llg_mut_current",
                Binding {
                    address: format!("&{}", value.code),
                    width: value.width,
                    signed: value.signed,
                    two_state: false,
                    shortreal: false,
                    automatic: true,
                },
            );
            Some(value)
        } else {
            None
        };
        let value = self.expression(&mutation.value)?;
        let value = self.convert(
            value,
            target.width,
            target.signed,
            target.binding.two_state,
            target.binding.shortreal,
        );
        // A mutation's yielded value is a snapshot, not a borrow of the target.
        let result = if mutation.post {
            self.read_binding(
                &self
                    .lookup("_llg_mut_current")
                    .expect("post mutation snapshot"),
            )
        } else if value.width == 0 {
            self.value(value.code.clone(), 0, value.signed)
        } else {
            self.value(
                format!("sv4_clone(&{})", value.code),
                value.width,
                value.signed,
            )
        };
        self.store(&target, value, false, "0")?;
        self.publish_touches(touches);
        if let Some(current) = current {
            self.discard(current);
        }
        self.bindings.pop();
        self.release_target(target);
        Ok(self.convert(result, expr.width, expr.signed, false, false))
    }
}

/// The outputs of a combinational member's function, by output index, and
/// the runs of consecutive outputs that one cell-run store registered
/// together: consecutive cells of one array.
#[derive(Default)]
pub(in crate::sim::emit_c) struct CombOutputs {
    addresses: Vec<String>,
    index: HashMap<String, usize>,
    /// `(first output, count)`, ascending.
    runs: Vec<(usize, usize)>,
    /// The constant cell addresses the function stores into that may be
    /// outputs (`Frame::comb_output_array`); one becomes an output when a
    /// store names it.
    cells: HashSet<String>,
}

impl CombOutputs {
    /// The output index of `address`, registering it on first use.
    pub(super) fn output(&mut self, address: &str) -> usize {
        if let Some(index) = self.index.get(address) {
            return *index;
        }
        self.addresses.push(address.to_owned());
        self.index
            .insert(address.to_owned(), self.addresses.len() - 1);
        self.addresses.len() - 1
    }

    /// Register `addresses`, consecutive cells, as consecutive outputs and
    /// return the first index; `None` (registering nothing) when one of
    /// them is already an output.
    fn run(&mut self, addresses: Vec<String>) -> Option<usize> {
        if addresses
            .iter()
            .any(|address| self.index.contains_key(address))
        {
            return None;
        }
        let first = self.addresses.len();
        self.runs.push((first, addresses.len()));
        for address in addresses {
            self.output(&address);
        }
        Some(first)
    }

    /// The `outputs` argument of `llg_comb_describe` and, when a run was
    /// registered, the `counts` of `llg_comb_describe_runs`: one entry per
    /// run, its first cell, and one per other output.
    pub(super) fn describe_entries(&self) -> (Vec<&str>, Option<Vec<usize>>) {
        if self.runs.is_empty() {
            return (self.addresses.iter().map(String::as_str).collect(), None);
        }
        let (mut entries, mut counts) = (Vec::new(), Vec::new());
        let mut runs = self.runs.iter().peekable();
        let mut output = 0;
        while output < self.addresses.len() {
            let count = match runs.peek() {
                Some(&&(first, count)) if first == output => {
                    runs.next();
                    count
                }
                _ => 1,
            };
            entries.push(self.addresses[output].as_str());
            counts.push(count);
            output += count;
        }
        (entries, Some(counts))
    }
}
