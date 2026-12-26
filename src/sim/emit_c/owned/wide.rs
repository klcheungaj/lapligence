//! Native evaluation of wide packed expression trees.
//!
//! A *wide tree* is a subtree of pure operators whose results are 65 to
//! [`CLASS_WIDE_MAX_BITS`] bits wide (a wide class, `rt/value/class.h`). Its
//! known branch computes every operator on the A words of its leaves with the
//! word kernels of `rt/value/words.h`, each a statement of its own
//! (`Tree::steps`) writing its result into words of its own in the scratch
//! `llg_class_words`; the tree's value is the address of its result words, an
//! expression without a call. No descriptor is built and nothing is
//! allocated. It runs behind the test of its narrow trees: no leaf
//! holds X or Z (its B plane is absent); otherwise the exact routines run, as
//! for narrow trees. Wide trees are the operands of narrow operators that
//! compare or reduce wide values (`narrow.rs`) and the values of whole stores
//! that take a wide value by its words (`stores.rs`, `assign_wide`). Leaves
//! are storage, locals and formals read in place (their static shape, as for
//! narrow leaves), known constants, narrow operands rendered by the narrow
//! trees, and other pure operands evaluated into temporaries first.

use super::narrow::{Plan, Position, Shape, Tree};
use super::value_class::{CLASS_NARROW_MAX_BITS, CLASS_WIDE_MAX_BITS};
use super::*;

/// Most scratch words one tree's operators use (`LLG_CLASS_TREE_WORDS` in
/// `rt/value/class.h`): it bounds the static scratch, not any design. A tree
/// that needs more is not lowered.
pub(super) const WIDE_TREE_MAX_WORDS: u32 = 256;

/// Deepest nesting of parentheses in one wide operand's C expression. A
/// narrow tree takes it as an operand of its own (`narrow.rs` bounds that
/// nesting at `NARROW_TREE_MAX_PARENS`), so a wide operand leaves room for
/// the narrow operators around it; a deeper operand is not lowered.
const WIDE_TREE_MAX_PARENS: u32 = 40;
/// Deepest narrow operand of a wide operator: a deeper one is evaluated
/// separately, as a tree of its own.
const WIDE_NARROW_MAX_PARENS: u32 = 24;
/// Parentheses around a leaf read (`LLG_WV_A`), around the operands of a
/// kernel call, and around a selection's or a concatenation's operands.
const WIDE_LEAF_PARENS: u32 = 4;
const WIDE_CALL_PARENS: u32 = 1;
const WIDE_GROUP_PARENS: u32 = 2;

/// An operand of a wide operator.
pub(super) enum Wide<'e> {
    /// Storage, a local or a formal read in place, a known constant, or a
    /// pure operand evaluated into a temporary before the tree's test.
    Leaf {
        expr: &'e IrExpr,
        shape: Shape,
        known: bool,
    },
    /// A narrow operand, extended to `shape` (`sign`: by its top bit).
    Narrow {
        plan: Box<Plan<'e>>,
        shape: Shape,
        sign: bool,
    },
    Node {
        op: WideOp<'e>,
        shape: Shape,
        /// Scratch words of this operator and of every operator below it.
        words: u32,
        /// Upper bound of the parentheses nested in its rendering.
        parens: u32,
    },
}

pub(super) enum WideOp<'e> {
    /// `&`, `|`, `^`, `~^`, `+`, `-` on operands of the result's shape.
    Binary(IrBinOp, Box<Wide<'e>>, Box<Wide<'e>>),
    Not(Box<Wide<'e>>),
    /// A wide operand at another width, extended by `sign` or truncated.
    Convert {
        a: Box<Wide<'e>>,
        sign: bool,
    },
    /// Bits `low ..` of a wide base.
    Part {
        base: Box<Wide<'e>>,
        low: u32,
    },
    /// Parts from the most significant down.
    Concat(Vec<Wide<'e>>),
    /// A shift by a constant count below the width.
    Shift {
        op: IrBinOp,
        a: Box<Wide<'e>>,
        count: u32,
    },
    /// A narrow selector's choice between operands of the result's shape.
    Mux(Box<Plan<'e>>, Box<Wide<'e>>, Box<Wide<'e>>),
}

pub(super) fn words_of(width: u32) -> u32 {
    width.div_ceil(u64::BITS)
}

/// Whether `width` is that of a wide class.
pub(super) fn wide_width(width: u32) -> bool {
    width > CLASS_NARROW_MAX_BITS && width <= CLASS_WIDE_MAX_BITS
}

impl<'e> Wide<'e> {
    pub(super) fn shape(&self) -> Shape {
        match self {
            Wide::Leaf { shape, .. } | Wide::Narrow { shape, .. } | Wide::Node { shape, .. } => {
                *shape
            }
        }
    }
    fn words(&self) -> u32 {
        match self {
            Wide::Leaf { .. } => 0,
            // Extended into words of its own.
            Wide::Narrow { shape, .. } => words_of(shape.width),
            Wide::Node { words, .. } => *words,
        }
    }
    /// Upper bound of the parentheses its rendering nests.
    pub(super) fn parens(&self) -> u32 {
        match self {
            Wide::Leaf { .. } => WIDE_LEAF_PARENS,
            Wide::Narrow { plan, .. } => WIDE_CALL_PARENS + plan.parens(),
            Wide::Node { parens, .. } => *parens,
        }
    }
    /// Narrow operators below it: they count against the narrow tree's bound.
    pub(super) fn nodes(&self) -> usize {
        match self {
            Wide::Leaf { .. } => 0,
            Wide::Narrow { plan, .. } => plan.nodes(),
            Wide::Node { op, .. } => {
                1 + match op {
                    WideOp::Binary(_, a, b) => a.nodes() + b.nodes(),
                    WideOp::Not(a)
                    | WideOp::Convert { a, .. }
                    | WideOp::Part { base: a, .. }
                    | WideOp::Shift { a, .. } => a.nodes(),
                    WideOp::Concat(parts) => parts.iter().map(Wide::nodes).sum(),
                    WideOp::Mux(sel, a, b) => sel.nodes() + a.nodes() + b.nodes(),
                }
            }
        }
    }
    /// A narrow operand extended to `shape`; one nested too deeply is
    /// evaluated separately.
    fn narrow(mut plan: Plan<'e>, shape: Shape, sign: bool) -> Self {
        if plan.parens() > WIDE_NARROW_MAX_PARENS {
            plan.cut();
        }
        Wide::Narrow {
            plan: Box::new(plan),
            shape,
            sign,
        }
    }
    fn node(op: WideOp<'e>, shape: Shape) -> Option<Self> {
        let (below, own, group): (Vec<&Wide<'_>>, u32, u32) = match &op {
            WideOp::Binary(_, a, b) => (vec![a, b], words_of(shape.width), WIDE_CALL_PARENS),
            WideOp::Not(a)
            | WideOp::Convert { a, .. }
            | WideOp::Part { base: a, .. }
            | WideOp::Shift { a, .. } => (vec![a], words_of(shape.width), WIDE_CALL_PARENS),
            WideOp::Concat(parts) => (
                parts.iter().collect(),
                words_of(shape.width),
                WIDE_GROUP_PARENS,
            ),
            // A selection returns one operand's words.
            WideOp::Mux(_, a, b) => (vec![a, b], 0, WIDE_GROUP_PARENS),
        };
        // Scratch words of wide operators under narrow operands are taken
        // as the tree renders (`Tree::scratch`).
        let words = below
            .iter()
            .try_fold(own, |sum, operand| sum.checked_add(operand.words()))?;
        let mut parens = below
            .iter()
            .map(|operand| operand.parens())
            .max()
            .unwrap_or(0);
        if let WideOp::Mux(sel, ..) = &op {
            parens = parens.max(sel.parens());
        }
        let parens = parens + group;
        (words <= WIDE_TREE_MAX_WORDS && parens <= WIDE_TREE_MAX_PARENS).then_some(Wide::Node {
            op,
            shape,
            words,
            parens,
        })
    }
}

impl<'m> Frame<'_, 'm> {
    /// `expr` as a wide operand of its own shape: an operator when it and
    /// its operands qualify, otherwise a leaf. `None` when it is neither.
    pub(super) fn wide_plan<'e>(&self, expr: &'e IrExpr, at: Position) -> Option<Wide<'e>> {
        if !wide_width(expr.width) {
            return None;
        }
        if at.depth < super::narrow::NARROW_PLAN_MAX_DEPTH {
            if let Some(plan) = self.wide_native(expr, at.below()) {
                if plan.shape() == Shape::of(expr) {
                    return Some(plan);
                }
            }
        }
        self.wide_leaf(expr, at)
    }

    /// `expr` as a leaf: plain storage anywhere, a known constant, or a pure
    /// operand where it is evaluated unconditionally (not `at.lazy`).
    fn wide_leaf<'e>(&self, expr: &'e IrExpr, at: Position) -> Option<Wide<'e>> {
        if let IrExprKind::Const(constant) = &expr.kind {
            let known = constant.real.is_none()
                && constant.fill.is_none()
                && expr.fill.is_none()
                && constant.width == expr.width
                && constant.signed == expr.signed
                && constant.x.iter().chain(&constant.z).all(|word| *word == 0);
            return known.then_some(Wide::Leaf {
                expr,
                shape: Shape::of(expr),
                known: true,
            });
        }
        if matches!(expr.kind, IrExprKind::Fill(_)) || expr.fill.is_some() {
            return None;
        }
        let shape = match self.narrow_plain_leaf(expr) {
            Some(shape) => shape,
            None if !at.lazy && super::narrow::pure(expr, 0) => Shape::of(expr),
            None => return None,
        };
        wide_width(shape.width).then_some(Wide::Leaf {
            expr,
            shape,
            known: false,
        })
    }

    /// `expr` at `shape`, converted as a binary operator converts its
    /// operands (extended by `sign`), as a wide operand.
    pub(super) fn wide_operand<'e>(
        &self,
        expr: &'e IrExpr,
        shape: Shape,
        sign: bool,
        at: Position,
    ) -> Option<Wide<'e>> {
        if wide_width(expr.width) {
            let plan = self.wide_plan(expr, at)?;
            if plan.shape().width == shape.width {
                return Some(plan);
            }
            return Wide::node(
                WideOp::Convert {
                    a: Box::new(plan),
                    sign,
                },
                shape,
            );
        }
        if expr.width == 0 || expr.width > CLASS_NARROW_MAX_BITS || expr.fill.is_some() {
            return None;
        }
        let plan = self.narrow_plan(expr, at)?;
        if matches!(plan, Plan::Const { fill: Some(_), .. }) {
            return None;
        }
        Some(Wide::narrow(plan, shape, sign))
    }

    fn wide_native<'e>(&self, expr: &'e IrExpr, at: Position) -> Option<Wide<'e>> {
        let own = Shape::of(expr);
        if expr.fill.is_some() {
            return None;
        }
        match &expr.kind {
            IrExprKind::Bin { op, a, b } => {
                let common = Shape::new(a.width.max(b.width), a.signed && b.signed);
                match op {
                    IrBinOp::BitAnd
                    | IrBinOp::BitOr
                    | IrBinOp::BitXor
                    | IrBinOp::BitXNor
                    | IrBinOp::Add
                    | IrBinOp::Sub
                        if common == own =>
                    {
                        let a = self.wide_operand(a, own, own.signed, at)?;
                        let b = self.wide_operand(b, own, own.signed, at)?;
                        Wide::node(WideOp::Binary(*op, Box::new(a), Box::new(b)), own)
                    }
                    IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ashl | IrBinOp::Ashr
                        if a.width == own.width =>
                    {
                        let IrExprKind::Const(count) = &b.kind else {
                            return None;
                        };
                        let count = super::narrow::known_constant(count)?;
                        let negative = b.signed && b.width > 0 && count >> (b.width - 1) & 1 == 1;
                        if negative || count == 0 || count >= u64::from(own.width) {
                            return None;
                        }
                        let a = self.wide_plan(a, at)?;
                        Wide::node(
                            WideOp::Shift {
                                op: *op,
                                a: Box::new(a),
                                count: u32::try_from(count).ok()?,
                            },
                            own,
                        )
                    }
                    _ => None,
                }
            }
            IrExprKind::Un {
                op: IrUnOp::BitNeg,
                a,
            } if a.width == own.width => {
                let a = self.wide_plan(a, at)?;
                Wide::node(WideOp::Not(Box::new(a)), own)
            }
            IrExprKind::Mux { sel, a, b } => {
                let sel = self.narrow_plan(sel, at)?;
                let a = self.wide_operand(a, own, own.signed, at.lazily())?;
                let b = self.wide_operand(b, own, own.signed, at.lazily())?;
                Wide::node(WideOp::Mux(Box::new(sel), Box::new(a), Box::new(b)), own)
            }
            IrExprKind::Concat { parts } => {
                let mut plans = Vec::with_capacity(parts.len());
                let mut width = 0u32;
                for part in parts {
                    let shape = Shape::new(part.width, false);
                    width = width.checked_add(part.width)?;
                    plans.push(if wide_width(part.width) {
                        self.wide_plan(part, at)?
                    } else {
                        self.wide_operand(part, shape, false, at)?
                    });
                }
                (width == own.width && !own.signed)
                    .then(|| Wide::node(WideOp::Concat(plans), own))
                    .flatten()
            }
            IrExprKind::PartSel { base, left, right } if wide_width(base.width) => {
                // Ascending bounds and bounds outside the base stay exact.
                if *right < 0 || left < right || *left >= i64::from(base.width) {
                    return None;
                }
                if u32::try_from(left - right + 1).ok()? != own.width {
                    return None;
                }
                let base = self.wide_plan(base, at)?;
                Wide::node(
                    WideOp::Part {
                        base: Box::new(base),
                        low: u32::try_from(*right).ok()?,
                    },
                    own,
                )
            }
            // `convert` casts by the source's sign, a resize by the target's.
            IrExprKind::Convert { a } if a.fill.is_none() => {
                let sign = a.signed;
                self.wide_converted(a, own, sign, at)
            }
            IrExprKind::Resize { a } | IrExprKind::CastToPacked { a } if a.fill.is_none() => {
                self.wide_converted(a, own, own.signed, at)
            }
            // Known operands have nothing to convert.
            IrExprKind::ToTwoState { a } if a.width == own.width => {
                let plan = self.wide_plan(a, at)?;
                (plan.shape() == own).then_some(plan)
            }
            _ => None,
        }
    }

    /// `a` at the shape `to`, extended by `sign` or truncated.
    fn wide_converted<'e>(
        &self,
        a: &'e IrExpr,
        to: Shape,
        sign: bool,
        at: Position,
    ) -> Option<Wide<'e>> {
        if wide_width(a.width) {
            let plan = self.wide_plan(a, at)?;
            if plan.shape() == to {
                return Some(plan);
            }
            return Wide::node(
                WideOp::Convert {
                    a: Box::new(plan),
                    sign,
                },
                to,
            );
        }
        self.wide_operand(a, to, sign, at)
    }

    /// Render `plan` as a C expression of type `const uint64_t*` without a
    /// call, the A words of its known value, evaluating its general leaves
    /// first and adding the unknown tests of its leaves and its operators'
    /// statements (`Tree::steps`) to `tree`. `None`: a leaf's shape is not
    /// the planned one.
    pub(super) fn wide_render(
        &mut self,
        plan: &Wide<'_>,
        tree: &mut Tree,
    ) -> Result<Option<String>, String> {
        self.check_stack()?;
        macro_rules! operand {
            ($plan:expr) => {
                match self.wide_render($plan, tree)? {
                    Some(code) => code,
                    None => return Ok(None),
                }
            };
        }
        let (op, shape) = match plan {
            Wide::Leaf { expr, shape, known } => {
                let Some((address, temporary)) = self.narrow_leaf_address(expr, *shape, tree)?
                else {
                    return Ok(None);
                };
                let arguments = format!("{address}, {}, {}", shape.width, u8::from(shape.signed));
                // A known constant has no X or Z bit and its planned shape,
                // pooled or built into a temporary.
                if !*known {
                    if temporary {
                        tree.unknown(format!("LLG_WV_TU({arguments})"));
                    } else if !self.two_state_cells.contains(&address) {
                        tree.unknown(format!("LLG_WV_U({arguments})"));
                    }
                }
                return Ok(Some(format!("LLG_WV_A({arguments})")));
            }
            Wide::Narrow { plan, shape, sign } => {
                let from = plan.shape();
                let Some(word) = self.narrow_render(plan, tree)? else {
                    return Ok(None);
                };
                let Some(dst) = tree.scratch(words_of(shape.width)) else {
                    return Ok(None);
                };
                tree.step(format!(
                    "llg_cw_from_word({dst}, {}u, {}u, {word}, {}u, {});",
                    words_of(shape.width),
                    shape.width,
                    from.width,
                    u8::from(*sign)
                ));
                return Ok(Some(dst));
            }
            Wide::Node { op, shape, .. } => (op, *shape),
        };
        let (w, n) = (shape.width, words_of(shape.width));
        macro_rules! scratch {
            () => {
                match tree.scratch(n) {
                    Some(dst) => dst,
                    None => return Ok(None),
                }
            };
        }
        let code = match op {
            WideOp::Mux(sel, a, b) => {
                // Only the chosen operand's statements run; the choice is
                // its words' address, kept in a scratch word.
                let sel = match self.narrow_render(sel, tree)? {
                    Some(code) => code,
                    None => return Ok(None),
                };
                let Some(choice) = tree.scratch_word() else {
                    return Ok(None);
                };
                let outer = std::mem::take(&mut tree.steps);
                let a = operand!(a);
                let a_steps = std::mem::take(&mut tree.steps);
                let b = operand!(b);
                let b_steps = std::mem::replace(&mut tree.steps, outer);
                tree.step(format!("if (({sel}) != 0) {{"));
                tree.steps.extend(a_steps);
                tree.step(format!("{choice} = (uint64_t)(uintptr_t)({a});"));
                tree.step("} else {");
                tree.steps.extend(b_steps);
                tree.step(format!("{choice} = (uint64_t)(uintptr_t)({b});"));
                tree.step("}");
                return Ok(Some(format!("((const uint64_t*)(uintptr_t){choice})")));
            }
            WideOp::Binary(op, a, b) => {
                let a = operand!(a);
                let b = operand!(b);
                let dst = scratch!();
                let call = match op {
                    IrBinOp::BitAnd => format!("llg_cw_and({dst}, {a}, {b}, {n}u)"),
                    IrBinOp::BitOr => format!("llg_cw_or({dst}, {a}, {b}, {n}u)"),
                    IrBinOp::BitXor => format!("llg_cw_xor({dst}, {a}, {b}, {n}u)"),
                    IrBinOp::BitXNor => format!("llg_cw_xnor({dst}, {a}, {b}, {n}u, {w}u)"),
                    IrBinOp::Add => format!("llg_cw_add({dst}, {a}, {b}, {n}u, {w}u)"),
                    IrBinOp::Sub => format!("llg_cw_sub({dst}, {a}, {b}, {n}u, {w}u)"),
                    _ => return Err("an operator outside the wide set was planned".to_owned()),
                };
                (dst, call)
            }
            WideOp::Not(a) => {
                let a = operand!(a);
                let dst = scratch!();
                let call = format!("llg_cw_not({dst}, {a}, {n}u, {w}u)");
                (dst, call)
            }
            WideOp::Convert { a, sign } => {
                let from = a.shape();
                let a = operand!(a);
                let dst = scratch!();
                let call = format!(
                    "llg_cw_extend({dst}, {n}u, {w}u, {a}, {}u, {})",
                    from.width,
                    u8::from(*sign)
                );
                (dst, call)
            }
            WideOp::Part { base, low } => {
                let base = operand!(base);
                let dst = scratch!();
                let call = format!("llg_cw_extract({dst}, {n}u, {w}u, {base}, {low}u)");
                (dst, call)
            }
            WideOp::Shift { op, a, count } => {
                let signed = a.shape().signed;
                let a = operand!(a);
                let dst = scratch!();
                let call = match op {
                    IrBinOp::Shl | IrBinOp::Ashl => {
                        format!("llg_cw_shl({dst}, {a}, {n}u, {w}u, {count}u)")
                    }
                    IrBinOp::Ashr if signed => {
                        format!("llg_cw_shr({dst}, {a}, {n}u, {w}u, {count}u, 1)")
                    }
                    _ => format!("llg_cw_shr({dst}, {a}, {n}u, {w}u, {count}u, 0)"),
                };
                (dst, call)
            }
            WideOp::Concat(parts) => {
                // Parts in order, each placed below the previous one. A
                // narrow part is placed as its word, a select of a wide
                // base straight from the base; a narrow operand extended to
                // a wide part is extended into words of its own first.
                let dst = scratch!();
                tree.step(format!("llg_cw_zeroed({dst}, {n}u);"));
                let mut low = w;
                for part in parts {
                    let width = part.shape().width;
                    low -= width;
                    let piece = match part {
                        Wide::Narrow { plan, shape, .. } if plan.shape().width == shape.width => {
                            let Some(word) = self.narrow_render(plan, tree)? else {
                                return Ok(None);
                            };
                            format!("llg_cw_put_word({dst}, {low}u, {width}u, {word});")
                        }
                        Wide::Node {
                            op: WideOp::Part { base, low: from },
                            ..
                        } => {
                            let base = operand!(base);
                            format!("llg_cw_put_bits({dst}, {low}u, {base}, {from}u, {width}u);")
                        }
                        part => {
                            let piece = operand!(part);
                            format!("llg_cw_put_bits({dst}, {low}u, {piece}, 0u, {width}u);")
                        }
                    };
                    tree.step(piece);
                }
                return Ok(Some(dst));
            }
        };
        let (dst, call) = code;
        tree.step(format!("{call};"));
        Ok(Some(dst))
    }

    /// The value of `expr` converted for a whole packed target of `width`
    /// bits and sign `signed` as a store converts it (and to two states for
    /// a `two_state` target, which a known value already is), when that is a
    /// wide tree with an operator at its root: the view `llg_class_view`,
    /// bound on the known branch to the tree's words (`LLG_WV_BIND`) and on
    /// the exact branch to the exact result, which the second value owns
    /// and the caller discards after the store. The store reads the view
    /// before it runs anything else, as every runtime store does with its
    /// value. `None`: not such a tree.
    pub(super) fn wide_assigned(
        &mut self,
        expr: &IrExpr,
        width: u32,
        signed: bool,
        two_state: bool,
    ) -> Result<Option<(Value, Value)>, String> {
        let Some(plan) = self.wide_assignable_plan(expr, width, signed) else {
            return Ok(None);
        };
        let mut tree = Tree::default();
        let native = self.wide_render(&plan, &mut tree)?;
        let condition = tree.exact_test();
        let exact = if native.is_none() || condition.is_some() {
            if let (Some(_), Some(condition)) = (&native, &condition) {
                self.line(format!("if ({condition}) {{"));
            }
            let value = self.narrow_exact_value(
                expr,
                &mut tree,
                Some((Shape::new(width, signed), two_state)),
            )?;
            if value.width != width || value.signed != signed {
                return Err(format!(
                    "wide tree shape {width}/{signed} differs from the exact result {}/{}",
                    value.width, value.signed
                ));
            }
            self.line(format!("llg_class_view = {};", value.code));
            if native.is_some() {
                self.line("} else {");
            }
            value
        } else {
            self.reserve(width, signed)
        };
        if let Some(native) = &native {
            self.tree_steps(&mut tree);
            self.line(format!(
                "LLG_WV_BIND(&llg_class_view, &{}, {native}, {width}u, {});",
                exact.code,
                u8::from(signed)
            ));
            if condition.is_some() {
                self.line("}");
            }
        }
        for leaf in tree.owned {
            self.discard(leaf);
        }
        let view = Value {
            code: "llg_class_view".to_owned(),
            width,
            signed,
            fill: None,
            slot: None,
            borrowed_address: Some("&llg_class_view".to_owned()),
            truth: false,
            two_state,
            shaped: false,
        };
        Ok(Some((view, exact)))
    }

    /// The wide tree [`Self::wide_assigned`] renders for `expr` and
    /// a target of `width` bits and sign `signed`: an operator at its root,
    /// after the store's conversion.
    fn wide_assignable_plan<'e>(
        &self,
        expr: &'e IrExpr,
        width: u32,
        signed: bool,
    ) -> Option<Wide<'e>> {
        if self.narrow_exact != 0 || !wide_width(width) || expr.width == 0 {
            return None;
        }
        let target = Shape::new(width, signed);
        let plan = self.wide_converted(expr, target, expr.signed, Position::ROOT)?;
        match plan {
            Wide::Node { .. } if plan.shape() == target => Some(plan),
            _ => None,
        }
    }
}
