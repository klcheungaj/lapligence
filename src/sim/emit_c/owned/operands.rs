//! Call-scoped packed borrows. Retained expression results remain owners.
use super::*;

pub(super) fn stable_expression(expr: &IrExpr) -> bool {
    stable_tree(expr, 0)
}

/// Whether `expr` only reads and combines values, with conditional operators
/// nested at most `conditionals` deep. Such a tree has no effect, so it may
/// be rendered again, and each rendering is as large as the tree: a
/// conditional in a selector counts as a level too.
pub(super) fn stable_tree(expr: &IrExpr, conditionals: u32) -> bool {
    match &expr.kind {
        IrExprKind::Const(_)
        | IrExprKind::Fill(_)
        | IrExprKind::SigRead(_)
        | IrExprKind::LocalRead(_)
        | IrExprKind::FormalRead(_) => true,
        IrExprKind::Bin { a, b, .. } | IrExprKind::RealBin { a, b, .. } => {
            stable_tree(a, conditionals) && stable_tree(b, conditionals)
        }
        IrExprKind::Un { a, .. }
        | IrExprKind::RealUn { a, .. }
        | IrExprKind::Convert { a }
        | IrExprKind::Resize { a }
        | IrExprKind::CastToPacked { a }
        | IrExprKind::CastToReal { a, .. }
        | IrExprKind::ToTwoState { a }
        | IrExprKind::PartSel { base: a, .. } => stable_tree(a, conditionals),
        IrExprKind::BitSel { base, idx } => {
            stable_tree(base, conditionals) && stable_tree(idx, conditionals)
        }
        IrExprKind::IdxPartSel { base, base_idx, .. } => {
            stable_tree(base, conditionals) && stable_tree(base_idx, conditionals)
        }
        IrExprKind::Mux { sel, a, b }
        | IrExprKind::ArrayMux { sel, a, b, .. }
        | IrExprKind::StructMux { sel, a, b, .. } => {
            conditionals.checked_sub(1).is_some_and(|inner| {
                stable_tree(sel, inner) && stable_tree(a, inner) && stable_tree(b, inner)
            })
        }
        _ => false,
    }
}

impl Frame<'_, '_> {
    pub(super) fn reserve_reused(&self, value: &Value, width: u32, signed: bool) -> Value {
        Value {
            code: value.code.clone(),
            width,
            signed,
            fill: None,
            slot: value.slot,
            borrowed_address: None,
            truth: false,
            two_state: false,
            shaped: false,
        }
    }

    fn borrow(code: String, width: u32, signed: bool) -> Value {
        Value {
            borrowed_address: Some(format!("&{code}")),
            code,
            width,
            signed,
            fill: None,
            slot: None,
            truth: false,
            two_state: false,
            shaped: true,
        }
    }

    /// A borrow of the packed storage at `address` of `binding`'s type.
    pub(super) fn borrow_at(binding: &Binding, address: String) -> Value {
        Value {
            code: format!("*({address})"),
            width: binding.width,
            signed: binding.signed,
            fill: None,
            slot: None,
            borrowed_address: Some(address),
            truth: false,
            two_state: false,
            shaped: true,
        }
    }

    /// A borrow for a routine that reads `binding` (`Frame::local_read_address`).
    fn borrow_binding(&mut self, binding: &Binding) -> Value {
        let address = self.local_read_address(&binding.address, binding.width);
        Self::borrow_at(binding, address)
    }

    pub(super) fn own(&mut self, value: Value) -> Value {
        if value.width == 0 || value.slot.is_some() {
            return value;
        }
        let address = value.address();
        let mut owned = self.value(format!("sv4_clone({address})"), value.width, value.signed);
        owned.fill = value.fill;
        owned
    }

    pub(super) fn constant(&mut self, constant: &IrConst, borrow: bool) -> Value {
        if let (Some(pool), Some((period, count))) =
            (self.ctx.constants, periodic_constant(constant))
        {
            // One period and a startup-time replication instead of a limb
            // table spelling every repetition. The period is interned first,
            // so it is initialized before the constant that copies it.
            let period_width = period.width;
            let base = pool.intern(emit_const(&period), period_width, false);
            let code = pool.intern(
                format!("sv4_repeat({base}, {count}ULL)"),
                constant.width,
                false,
            );
            let value = Self::borrow(code, constant.width, false);
            return if borrow { value } else { self.own(value) };
        }
        // A known one-limb constant that is not a model constant is stored
        // into its temporary in place: no call constructs it.
        let pooled = self.ctx.constants.is_some() && borrow && !self.instance_payloads;
        let known = narrow::known_constant(constant);
        let mut value = match (pooled, known) {
            (false, Some(word)) => {
                let value = self.reserve(constant.width, constant.signed);
                self.line(format!(
                    "llg_nv_put(&{}, {word}ULL, {}, {});",
                    value.code,
                    constant.width,
                    u8::from(constant.signed)
                ));
                value
            }
            _ => self.constant_value(
                emit_const(constant),
                constant.width,
                constant.signed,
                borrow,
            ),
        };
        // A known value is its own two-state conversion.
        value.two_state = known.is_some();
        value
    }

    pub(super) fn constant_value(
        &mut self,
        constructor: String,
        width: u32,
        signed: bool,
        borrow: bool,
    ) -> Value {
        // A borrowed constant of any width is a model constant: nothing
        // constructs it where it is used. An owned one-limb constant is
        // constructed in its owner directly, and so is a borrowed one in a
        // body whose literals are its instance's payloads.
        if width > u64::BITS || (borrow && width != 0 && !self.instance_payloads) {
            if let Some(pool) = self.ctx.constants {
                let code = pool.intern(constructor, width, signed);
                let value = Self::borrow(code, width, signed);
                return if borrow { value } else { self.own(value) };
            }
        }
        self.value(constructor, width, signed)
    }

    /// A packed literal or fill, which evaluates without effects and so may
    /// be constructed wherever its value is consumed.
    pub(super) fn is_packed_constant(expr: &IrExpr) -> bool {
        expr.width != 0
            && match &expr.kind {
                IrExprKind::Const(constant) => constant.real.is_none() && constant.width != 0,
                IrExprKind::Fill(_) => true,
                _ => false,
            }
    }

    /// Construct the packed constant `expr` (see [`Self::is_packed_constant`])
    /// in the initialized owner at `destination`, an address expression.
    /// Through 64 bits the constructor writes the destination directly; a
    /// pooled wide constant is cloned into it. Either way no temporary is
    /// built, moved and destroyed.
    pub(super) fn constant_into(&mut self, destination: &str, expr: &IrExpr) -> Result<(), String> {
        let value = match &expr.kind {
            IrExprKind::Const(constant) if constant.width <= u64::BITS => {
                self.assign(destination, &emit_const(constant));
                return Ok(());
            }
            IrExprKind::Const(constant) => self.constant(constant, true),
            IrExprKind::Fill(fill) => self.packed_fill(*fill, expr.width, expr.signed, true),
            _ => return Err("constant_into takes a packed constant".to_owned()),
        };
        if value.slot.is_some() {
            self.line(format!("sv4_move({destination}, &{});", value.code));
            self.discard(value);
        } else {
            self.assign(destination, &format!("sv4_clone({})", value.address()));
        }
        Ok(())
    }

    pub(super) fn packed_fill(
        &mut self,
        fill: u8,
        width: u32,
        signed: bool,
        borrow: bool,
    ) -> Value {
        if self.ctx.constants.is_none() {
            return self.value(
                format!("sv4_fill({fill}, {width}, {})", u8::from(signed)),
                width,
                signed,
            );
        }
        let count = width.div_ceil(64) as usize;
        let mut words = vec![u64::MAX; count];
        if let Some(top) = words.last_mut() {
            if !width.is_multiple_of(64) {
                *top >>= 64 - width % 64;
            }
        }
        let zero = vec![0; count];
        let constant = IrConst {
            bits: if fill == 1 {
                words.clone()
            } else {
                zero.clone()
            },
            x: if fill == 2 {
                words.clone()
            } else {
                zero.clone()
            },
            z: if fill == 3 { words } else { zero },
            width,
            signed,
            real: None,
            fill: None,
        };
        self.constant(&constant, borrow)
    }

    /// The image pointer through which this frame reads packed signal
    /// `index`, when it reads the signal's sampled value (recorded).
    pub(super) fn sampled_image(&self, index: usize) -> Option<String> {
        if self.sampled_reads && self.ctx.model.reads_current_value(index) {
            self.ctx.sampled_reads.input_opaque();
        }
        let sampled = self.sampled_reads
            && !self.ctx.model.reads_current_value(index)
            && self.ctx.model.signal(index).ty.width() != 0;
        sampled.then(|| self.ctx.sampled_reads.image(index))
    }

    /// The binding of by-value formal `index` (or of its inline override).
    fn formal_binding(&self, index: usize) -> Option<Binding> {
        self.formal_overrides
            .last()
            .and_then(|bindings| bindings.get(index))
            .cloned()
            .or_else(|| {
                let formal = self.formal_function()?.formals.get(index)?;
                (!formal.is_address())
                    .then(|| self.lookup(&format!("a{index}")))
                    .flatten()
            })
    }

    /// The word cell (`Frame::word_cell`) a packed local or formal read
    /// names, found without emitting anything.
    pub(super) fn word_cell_read(&self, expr: &IrExpr) -> Option<Binding> {
        let binding = match &expr.kind {
            IrExprKind::LocalRead(name)
                if !self.item_callback && self.ctx.model.native_access(name).is_none() =>
            {
                self.bindings.get(name).cloned()
            }
            IrExprKind::FormalRead(index) => self.formal_binding(*index),
            _ => None,
        }?;
        self.word_cell(&binding.address, binding.width)
            .then_some(binding)
    }

    /// [`Self::operand`] for a consumer that reads only its words: a word
    /// cell (`Frame::word_cell_read`) in place, not through a copy.
    pub(super) fn word_operand(&mut self, expr: &IrExpr) -> Result<Value, String> {
        match self.word_cell_read(expr) {
            Some(binding) => Ok(Self::borrow_at(&binding, binding.address.clone())),
            None => self.operand(expr),
        }
    }

    /// The caller must consume the returned borrow before any later effect or yield.
    pub(super) fn operand(&mut self, expr: &IrExpr) -> Result<Value, String> {
        if let Some(leaf) = self.narrow_leaf_value(expr) {
            return Ok(leaf);
        }
        match &expr.kind {
            IrExprKind::Const(constant) => {
                let mut value = self.constant(constant, true);
                value.fill = constant.fill;
                Ok(value)
            }
            IrExprKind::Fill(fill) => {
                let mut value = self.packed_fill(*fill, expr.width, expr.signed, true);
                value.fill = Some(*fill);
                Ok(value)
            }
            IrExprKind::SigRead(index)
                if self.callback_signal_overrides.is_empty() && expr.width != 0 =>
            {
                if let Some(image) = self.sampled_image(*index) {
                    // The image changes only in the Preponed region.
                    return Ok(Value {
                        code: format!("(*{image})"),
                        width: expr.width,
                        signed: expr.signed,
                        fill: None,
                        slot: None,
                        borrowed_address: Some(image),
                        truth: false,
                        two_state: false,
                        shaped: true,
                    });
                }
                let signal = self.ctx.model.signal(*index);
                if signal.net_alias.is_empty() {
                    Ok(Self::borrow(signal.c_name.clone(), expr.width, expr.signed))
                } else {
                    // The alias's visible cell, which `llg_net_alias_read`
                    // clones: it keeps the signal's shape as storage does
                    // (`rt/scheduler/nets.c`, `llg_net_alias_refresh`).
                    Ok(Self::borrow(
                        format!("llg_net_alias_{index}.visible"),
                        expr.width,
                        expr.signed,
                    ))
                }
            }
            IrExprKind::LocalRead(name) if !self.item_callback && expr.width != 0 => {
                let binding = self.read_lookup(name)?;
                Ok(self.borrow_binding(&binding))
            }
            IrExprKind::FormalRead(index) if expr.width != 0 => match self.formal_binding(*index) {
                Some(binding) => Ok(self.borrow_binding(&binding)),
                None => self.expression(expr),
            },
            IrExprKind::Convert { a }
            | IrExprKind::Resize { a }
            | IrExprKind::CastToPacked { a }
                if expr.width != 0
                    && expr.width == a.width
                    && expr.signed == a.signed
                    && a.fill.is_none() =>
            {
                self.operand(a)
            }
            IrExprKind::ArrayRead {
                arr,
                indices,
                elem_sel: IrElemSel::Whole,
            } if expr.width != 0 => match self.borrowed_cell(*arr, indices)? {
                Some(value) => Ok(value),
                None => self.expression(expr),
            },
            _ => self.expression(expr),
        }
    }
}
