//! In-line exact forms of narrow trees.
//!
//! The exact branch of a narrow tree runs when a leaf holds X or Z. When every
//! operator and leaf of the tree has a form, that branch computes the tree from
//! both planes of its leaves (`LLG_NX_*` in `rt/value/narrow.h`) instead of
//! calling the exact routines: each operator node writes its result's A and B
//! words into two scratch words of its own (`llg_class_words`, as wide trees
//! do), so no C local is added and every operand a form names more than once is
//! a word read; the root's words go to the store's words entry, to the
//! condition, or into the tree's temporary. Most forms read an operand's
//! may-be-one and known-one words ([`Planes::may`], [`Planes::ones`]), shorter
//! for an operand known to hold no Z, and a node's second word often reuses
//! its first ([`Node`]). Each form yields what the compact backend's routine
//! yields for operands of the planned shapes, and the routines stay the
//! definition
//! (`tests/runtime_value_storage/narrow_differential_probe.c`). The choice is
//! static per tree: an operator or a leaf without a form keeps the tree's exact
//! calls, and so does the legacy backend, a development reference.

use super::*;

/// Operator levels of a tree the forms follow: a plan is at most
/// [`NARROW_PLAN_MAX_DEPTH`] levels below its root, plus a store's conversion
/// and a two-state conversion above it.
const XFORM_MAX_DEPTH: u32 = NARROW_PLAN_MAX_DEPTH + 2;

/// The A and B words of a value of the tree, as C expressions.
struct Planes {
    a: String,
    b: String,
    /// The value holds no Z bit: a literal, a two-state leaf, an operator's
    /// result, or made of those by selects, shifts, joins and conversions.
    no_z: bool,
}

impl Planes {
    fn known(a: String) -> Self {
        Self {
            a,
            b: "0ULL".to_owned(),
            no_z: true,
        }
    }
    /// Both planes through `plane`, which moves bits or makes them X.
    fn map(&self, plane: impl Fn(&str) -> String) -> Self {
        Self {
            a: plane(&self.a),
            b: plane(&self.b),
            no_z: self.no_z,
        }
    }
    fn resized(&self, from: Shape, to: Shape, sign: bool) -> Self {
        self.map(|plane| resized(plane, from, to, sign))
    }
    /// The bits that may be 1 (`narrow.h`, M word).
    fn may(&self) -> String {
        if self.no_z || self.b == "0ULL" {
            self.a.clone()
        } else {
            format!("LLG_NX_M({}, {})", self.a, self.b)
        }
    }
    /// The bits known to be 1 (`narrow.h`, K word).
    fn ones(&self) -> String {
        if self.b == "0ULL" {
            self.a.clone()
        } else if self.no_z {
            format!("LLG_NX_KNZ({}, {})", self.a, self.b)
        } else {
            format!("LLG_NX_K({}, {})", self.a, self.b)
        }
    }
    /// X and Z bits become 0.
    fn two_state(&self) -> Self {
        Self::known(self.ones())
    }
}

/// An operator node's two words as statements: the first from the
/// operands, the second from them and the first word's name.
struct Node {
    first: String,
    second: Box<dyn FnOnce(&str) -> String>,
    /// The first word is the B word.
    b_first: bool,
    no_z: bool,
}

impl From<Planes> for Node {
    fn from(planes: Planes) -> Self {
        let b = planes.b;
        Self {
            first: planes.a,
            second: Box::new(move |_| b),
            b_first: false,
            no_z: planes.no_z,
        }
    }
}

/// An operator's result (no Z) whose B word is computed from its A word.
fn a_then(a: String, b: impl FnOnce(&str) -> String + 'static) -> Node {
    Node {
        first: a,
        second: Box::new(b),
        b_first: false,
        no_z: true,
    }
}

/// An operator's result (no Z) whose A word is computed from its B word.
fn b_then(b: String, a: impl FnOnce(&str) -> String + 'static) -> Node {
    Node {
        first: b,
        second: Box::new(a),
        b_first: true,
        no_z: true,
    }
}

/// The in-line exact rendering of one tree: the statements that fill the
/// scratch words, then the root's planes.
pub(super) struct XForm {
    lines: Vec<String>,
    root: Planes,
}

impl Frame<'_, '_> {
    /// Whether this model takes the in-line forms: the compact backend only;
    /// the legacy one, a development reference, keeps the routines.
    pub(in crate::sim::emit_c::owned) fn inline_forms(&self) -> bool {
        self.ctx.value_backend == crate::sim::value_backend::ValueBackend::Compact
    }

    /// The C condition that the case item `item` matches `selector` by
    /// `kind` (12.5, 12.5.1): both planes compared in line, the item's as
    /// literals. `None` unless the selector is a `shaped` value of at most 64
    /// bits and the item a constant of its width; the routine compares any
    /// other.
    pub(in crate::sim::emit_c::owned) fn case_item_form(
        &self,
        kind: IrCaseKind,
        selector: &Value,
        item: &IrExpr,
    ) -> Option<String> {
        let compare = match kind {
            IrCaseKind::Exact => "LLG_NX_SAME",
            IrCaseKind::Casez => "LLG_NX_CASEZ",
            IrCaseKind::Casex => "LLG_NX_CASEX",
            IrCaseKind::Inside | IrCaseKind::Real => return None,
        };
        let IrExprKind::Const(constant) = &item.kind else {
            return None;
        };
        if !self.inline_forms()
            || !selector.shaped
            || selector.fill.is_some()
            || !(1..=u64::BITS).contains(&selector.width)
            || item.fill.is_some()
            || constant.width != selector.width
        {
            return None;
        }
        let (a, b) = constant_planes(constant)?;
        let leaf = format!(
            "{}, {}, {}",
            selector.address(),
            selector.width,
            u8::from(selector.signed)
        );
        Some(format!(
            "{compare}(LLG_NV_A({leaf}), LLG_NV_B({leaf}), {a}ULL, {b}ULL)"
        ))
    }

    /// `value`, of at most 64 bits, converted to two states in line (X and Z
    /// bits become 0, 6.11.2): the planes of its descriptor, which must have
    /// the shape `width`, `signed`, put back as its K word and no unknown
    /// bit, into its own temporary or, for a borrow, a new one. `Err(value)`
    /// untouched on the legacy backend and for a fill or a wider value.
    pub(in crate::sim::emit_c::owned) fn two_state_form(
        &mut self,
        value: Value,
        width: u32,
        signed: bool,
    ) -> Result<Value, Value> {
        if !self.inline_forms() || value.fill.is_some() || !(1..=u64::BITS).contains(&width) {
            return Err(value);
        }
        let leaf = format!("{}, {width}, {}", value.address(), u8::from(signed));
        let ones = format!("LLG_NX_K(LLG_NV_A({leaf}), LLG_NV_B({leaf}))");
        let (mut result, source) = if value.slot.is_some() {
            (value, None)
        } else {
            (self.reserve(width, signed), Some(value))
        };
        self.line(format!(
            "llg_nv_put4(&{}, {ones}, 0ULL, {width}, {});",
            result.code,
            u8::from(signed)
        ));
        if let Some(source) = source {
            self.discard(source);
        }
        result.width = width;
        result.signed = signed;
        result.two_state = true;
        result.shaped = true;
        result.truth = false;
        Ok(result)
    }

    /// Put `left op right` (`&&`, `||`, `->`) into the fresh one-bit
    /// `result` in line from both planes of the operands (11.4.7): `false`,
    /// with nothing emitted, unless both are narrow `shaped` values on the
    /// compact backend. The short circuit evaluates `right` only when `left`
    /// does not decide the result, and calls this after it: the planes are
    /// combined in two class scratch words and put at once, as a tree's root.
    pub(in crate::sim::emit_c::owned) fn logical_form(
        &mut self,
        op: IrBinOp,
        left: &Value,
        right: &Value,
        result: &Value,
    ) -> bool {
        let planes = |value: &Value| {
            let narrow = (1..=u64::BITS).contains(&value.width);
            (value.shaped && value.fill.is_none() && narrow).then(|| {
                let leaf = format!(
                    "{}, {}, {}",
                    value.address(),
                    value.width,
                    u8::from(value.signed)
                );
                let a = format!("LLG_NV_A({leaf})");
                // A two-state value holds no X or Z.
                if value.two_state {
                    Planes::known(a)
                } else {
                    Planes {
                        a,
                        b: format!("LLG_NV_B({leaf})"),
                        no_z: false,
                    }
                }
            })
        };
        if !self.inline_forms()
            || !matches!(op, IrBinOp::LogAnd | IrBinOp::LogOr | IrBinOp::LogImpl)
        {
            return false;
        }
        let (Some(x), Some(y)) = (planes(left), planes(right)) else {
            return false;
        };
        let shape = |value: &Value| Shape::new(value.width, value.signed);
        let Some(Node {
            first,
            second,
            b_first,
            ..
        }) = xform_binary(
            op,
            (&x, shape(left)),
            (&y, shape(right)),
            None,
            Shape::bit(),
        )
        else {
            return false;
        };
        let (one, other) = ("llg_class_words[0]", "llg_class_words[1]");
        self.line(format!("{one} = {first};"));
        self.line(format!("{other} = {};", second(one)));
        let (a, b) = if b_first { (other, one) } else { (one, other) };
        self.line(format!("llg_nv_put4(&{}, {a}, {b}, 1, 0);", result.code));
        true
    }

    /// The in-line exact rendering of `plan`, already rendered natively into
    /// `tree` (whose leaves it reads), or `None` when an operator or a leaf
    /// has no form.
    pub(super) fn narrow_xform(&self, plan: &Plan<'_>, tree: &mut Tree) -> Option<XForm> {
        if !self.inline_forms() {
            return None;
        }
        let mut lines = Vec::new();
        let root = self.xform_operand(plan, tree, &mut lines, 0)?;
        Some(XForm { lines, root })
    }

    /// A leaf's address and whether it is a two-state cell; `None` for a
    /// temporary.
    fn xform_leaf(expr: &IrExpr, tree: &Tree) -> Option<(String, bool)> {
        let key = key(expr);
        tree.xleaves
            .iter()
            .find(|leaf| leaf.key == key)
            .filter(|leaf| !leaf.temporary)
            .map(|leaf| (leaf.address.clone(), leaf.two_state))
    }

    fn xform_operand(
        &self,
        plan: &Plan<'_>,
        tree: &mut Tree,
        lines: &mut Vec<String>,
        depth: u32,
    ) -> Option<Planes> {
        if depth > XFORM_MAX_DEPTH {
            return None;
        }
        let (op, shape, expr) = match plan {
            Plan::Const { value, .. } => return Some(Planes::known(format!("{value}ULL"))),
            Plan::Leaf { expr, shape } => {
                let (address, two_state) = Self::xform_leaf(expr, tree)?;
                let arguments = format!("{address}, {}, {}", shape.width, u8::from(shape.signed));
                let a = format!("LLG_NV_A({arguments})");
                return Some(if two_state {
                    Planes::known(a)
                } else {
                    Planes {
                        a,
                        b: format!("LLG_NV_B({arguments})"),
                        no_z: false,
                    }
                });
            }
            Plan::Node {
                op, shape, expr, ..
            } => (op, *shape, *expr),
        };
        macro_rules! operand {
            ($plan:expr) => {
                self.xform_operand($plan, tree, lines, depth + 1)?
            };
        }
        let node: Node = match op {
            Op::WideCompare(..) | Op::WideReduce(..) => return None,
            Op::Bit { base, index } => {
                let index_shape = index.shape();
                let index = operand!(index);
                let base_width = base_width(base);
                let at = indexed(&index.a, index_shape);
                // The bit is X when the index is unknown or outside the base.
                let [ok, low] = Self::xform_words(tree, lines, |[ok, low]| {
                    [
                        format!(
                            "{ok} = (uint64_t)(({}) == 0) & LLG_NV_BELOW({at}, {base_width});",
                            index.b
                        ),
                        format!("{low} = ({at}) & (UINT64_C(0) - {ok});"),
                    ]
                })?;
                let base = self.xform_base(base, Some(&low), tree, lines, depth)?;
                base.map(|plane| format!("LLG_NX_BIT({plane}, {ok})"))
                    .into()
            }
            Op::Indexed {
                base: base @ Base::Narrow(_),
                index,
                negative,
            } => {
                let w = shape.width;
                let index_shape = index.shape();
                let index = operand!(index);
                let base_width = base_width(base);
                let at = indexed(&index.a, index_shape);
                // An index is valid when it is known, an unsigned one fits
                // a signed 64-bit word, and a descending select's is not
                // negative; bits outside the base are X.
                let mut valid = format!("(uint64_t)(({}) == 0)", index.b);
                if (!index_shape.signed && index_shape.width == u64::BITS)
                    || (index_shape.signed && *negative)
                {
                    valid = format!("{valid} & ((({at}) >> 63) ^ UINT64_C(1))");
                }
                let low = if *negative {
                    format!("(({at}) - {}u)", w - 1)
                } else {
                    format!("({at})")
                };
                let [low, inside] = Self::xform_words(tree, lines, |[word, inside]| {
                    [
                        format!("{word} = {low};"),
                        format!(
                            "{inside} = LLG_NX_WINDOW_IN({word}, {valid} & LLG_NV_BELOW({word} + {}u, {}u), {base_width}, {w});",
                            w - 1,
                            base_width + w - 1
                        ),
                    ]
                })?;
                let base = self.xform_base(base, None, tree, lines, depth)?;
                base.map(|plane| format!("LLG_NX_WINDOW({plane}, {low}, {inside}, {w})"))
                    .into()
            }
            Op::Indexed { .. } => return None,
            Op::Unary(op, a) => {
                let aw = a.shape().width;
                let a = operand!(a);
                xform_unary(*op, &a, shape.width, aw)
            }
            Op::Binary(op, x, y) => {
                let (sx, sy) = (x.shape(), y.shape());
                let count = match y.as_ref() {
                    Plan::Const { value, .. } => Some(*value),
                    _ => None,
                };
                let x = operand!(x);
                let y = operand!(y);
                xform_binary(*op, (&x, sx), (&y, sy), count, shape)?
            }
            Op::Mux(sel, x, y) => {
                // The routine resizes the chosen alternative to the common
                // shape of both, which must be the node's.
                let (sx, sy) = (x.shape(), y.shape());
                if Shape::new(sx.width.max(sy.width), sx.signed && sy.signed) != shape {
                    return None;
                }
                let sel = operand!(sel);
                let mut arms = Vec::with_capacity(2);
                for arm in [x, y] {
                    arms.push(match arm.as_ref() {
                        Plan::Const {
                            fill: Some(fill), ..
                        } => Planes::known(format!(
                            "{}ULL",
                            if *fill == 1 { mask(shape.width) } else { 0 }
                        )),
                        arm => {
                            let from = arm.shape();
                            operand!(arm).resized(from, shape, shape.signed)
                        }
                    });
                }
                let selector = Self::xform_words(tree, lines, |[one, unknown]| {
                    [
                        format!("{one} = LLG_NX_SEL1({});", sel.ones()),
                        format!("{unknown} = LLG_NX_SELX({one}, {});", sel.may()),
                    ]
                })?;
                let [one, unknown] = &selector;
                let (aa, ab, ba, bb) = (&arms[0].a, &arms[0].b, &arms[1].a, &arms[1].b);
                let arguments = format!("{one}, {unknown}, {aa}, {ab}, {ba}, {bb}");
                Planes {
                    a: format!("LLG_NX_MUX_A({arguments})"),
                    b: format!("LLG_NX_MUX_B({arguments})"),
                    no_z: arms[0].no_z && arms[1].no_z,
                }
                .into()
            }
            Op::Concat(parts) | Op::Replicate(_, parts) => {
                let mut pieces = Vec::with_capacity(parts.len());
                for part in parts {
                    let part_width = part.shape().width;
                    pieces.push((operand!(part), part_width));
                }
                // Joined as a balanced tree, as the native rendering joins
                // them: a long concatenation nests by its logarithm.
                while pieces.len() > 1 {
                    let mut next = Vec::with_capacity(pieces.len().div_ceil(2));
                    let mut pairs = pieces.into_iter();
                    while let Some((high, high_width)) = pairs.next() {
                        next.push(match pairs.next() {
                            Some((low, low_width)) => (
                                Planes {
                                    a: format!("LLG_NV_CONCAT({}, {}, {low_width})", high.a, low.a),
                                    b: format!("LLG_NV_CONCAT({}, {}, {low_width})", high.b, low.b),
                                    no_z: high.no_z && low.no_z,
                                },
                                high_width + low_width,
                            ),
                            None => (high, high_width),
                        });
                    }
                    pieces = next;
                }
                let (mut planes, width) = pieces.pop()?;
                if let Op::Replicate(count, _) = op {
                    let multiplier =
                        (0..*count).fold(0u64, |sum, copy| sum | 1u64 << (copy * u64::from(width)));
                    planes = planes.map(|plane| format!("LLG_NV_REPEAT({plane}, {multiplier}ULL)"));
                }
                planes.into()
            }
            Op::Part { base, low, index } => {
                let w = shape.width;
                // Spelled as the native rendering spells it.
                let low = if *index {
                    format!("{low}ULL")
                } else {
                    low.to_string()
                };
                match base {
                    Base::Narrow(base) => operand!(base)
                        .map(|plane| format!("LLG_NV_PART({plane}, {low}, {w})"))
                        .into(),
                    Base::Wide {
                        expr: base,
                        width,
                        known,
                    } => {
                        // A temporary may not have the planned width, which
                        // the slice of its words assumes.
                        let (address, _) = Self::xform_leaf(base, tree)?;
                        let a = format!("LLG_NV_SLICE_A({address}, {width}, {low}, {w})");
                        if *known {
                            Planes::known(a).into()
                        } else {
                            Planes {
                                a,
                                b: format!("LLG_NV_SLICE_B({address}, {width}, {low}, {w})"),
                                no_z: false,
                            }
                            .into()
                        }
                    }
                }
            }
            Op::Convert { a, sign, two_state } => {
                if matches!(expr.kind, IrExprKind::BitStreamCast { .. }) {
                    return None;
                }
                let from = a.shape();
                let planes = operand!(a);
                if *two_state {
                    planes.two_state().into()
                } else {
                    let resized = planes.resized(from, shape, *sign);
                    // A zero extension keeps the operand's words.
                    if resized.a == planes.a && resized.b == planes.b {
                        return Some(planes);
                    }
                    resized.into()
                }
            }
        };
        let Node {
            first,
            second,
            b_first,
            no_z,
        } = node;
        let [a, b] = Self::xform_words(tree, lines, |[a, b]| {
            let (one, other) = if b_first { (b, a) } else { (a, b) };
            [
                format!("{one} = {first};"),
                format!("{other} = {};", second(one)),
            ]
        })?;
        Some(Planes { a, b, no_z })
    }

    /// The planes of a select's base: a narrow base's whole words, shifted
    /// down to bit `bit` when one is given; of a wide base, the words of the
    /// bit `bit`, an index the caller keeps inside the base.
    fn xform_base(
        &self,
        base: &Base<'_>,
        bit: Option<&str>,
        tree: &mut Tree,
        lines: &mut Vec<String>,
        depth: u32,
    ) -> Option<Planes> {
        match (base, bit) {
            (Base::Narrow(plan), bit) => {
                let planes = self.xform_operand(plan, tree, lines, depth + 1)?;
                Some(match bit {
                    Some(bit) => planes.map(|plane| format!("(({plane}) >> ({bit}))")),
                    None => planes,
                })
            }
            (Base::Wide { expr, width, known }, Some(bit)) => {
                let (address, _) = Self::xform_leaf(expr, tree)?;
                if *known {
                    return Some(Planes::known(format!(
                        "LLG_NV_SLICE_A({address}, {width}, {bit}, 1)"
                    )));
                }
                // The unknown slice is a call: a statement of its own, so no
                // value is live across it.
                let [a, b] = Self::xform_words(tree, lines, |[a, b]| {
                    [
                        format!("{a} = LLG_NV_SLICE_A({address}, {width}, {bit}, 1);"),
                        format!("{b} = LLG_NV_SLICE_B({address}, {width}, {bit}, 1);"),
                    ]
                })?;
                Some(Planes { a, b, no_z: false })
            }
            (Base::Wide { .. }, None) => None,
        }
    }

    /// Two scratch words of their own, filled by the statements `fill`
    /// returns for them.
    fn xform_words(
        tree: &mut Tree,
        lines: &mut Vec<String>,
        fill: impl FnOnce([&str; 2]) -> [String; 2],
    ) -> Option<[String; 2]> {
        let words = [tree.scratch_word()?, tree.scratch_word()?];
        lines.extend(fill([&words[0], &words[1]]));
        Some(words)
    }

    /// Emit `xform`'s statements and return its root's planes, converted to
    /// two states for a two-state store (`converted`).
    #[cfg_attr(not(test), allow(unused_variables))]
    pub(super) fn xform_planes(
        &mut self,
        expr: &IrExpr,
        xform: XForm,
        shape: Shape,
        tree: &mut Tree,
        converted: Option<(Shape, bool)>,
    ) -> Result<(String, String), String> {
        for line in xform.lines {
            self.line(line);
        }
        let planes = match converted {
            Some((_, true)) => xform.root.two_state(),
            _ => xform.root,
        };
        #[cfg(test)]
        if audit::on() {
            return self.xform_audited(expr, planes, shape, tree, converted);
        }
        Ok((planes.a, planes.b))
    }

    /// The truth of `xform`'s root, a condition's value.
    pub(super) fn xform_truth(
        &mut self,
        expr: &IrExpr,
        xform: XForm,
        shape: Shape,
        tree: &mut Tree,
    ) -> Result<String, String> {
        let no_z = xform.root.no_z;
        let (a, b) = self.xform_planes(expr, xform, shape, tree, None)?;
        Ok(format!("LLG_NX_TRUE({})", Planes { a, b, no_z }.ones()))
    }

    /// [`Self::xform_planes`] into a temporary of `shape`, which both
    /// renderings of the tree fill with that shape.
    pub(super) fn xform_value(
        &mut self,
        expr: &IrExpr,
        xform: XForm,
        shape: Shape,
        tree: &mut Tree,
        converted: Option<(Shape, bool)>,
    ) -> Result<Value, String> {
        let (a, b) = self.xform_planes(expr, xform, shape, tree, converted)?;
        let mut value = self.reserve(shape.width, shape.signed);
        self.line(format!(
            "llg_nv_put4(&{}, {a}, {b}, {}, {});",
            value.code,
            shape.width,
            u8::from(shape.signed)
        ));
        value.shaped = true;
        Ok(value)
    }

    /// The root's `planes` also computed by the exact routines and compared
    /// (`audit::HELPER`): the planes are read back from a temporary the
    /// tree releases with its leaves.
    #[cfg(test)]
    fn xform_audited(
        &mut self,
        expr: &IrExpr,
        planes: Planes,
        shape: Shape,
        tree: &mut Tree,
        converted: Option<(Shape, bool)>,
    ) -> Result<(String, String), String> {
        let arguments = format!("{}, {}", shape.width, u8::from(shape.signed));
        let check = self.reserve(shape.width, shape.signed);
        self.line(format!(
            "llg_nv_put4(&{}, {}, {}, {arguments});",
            check.code, planes.a, planes.b
        ));
        let exact = self.narrow_exact_value(expr, tree, converted)?;
        self.line(format!(
            "llg_nx_audit(&{}, {}, __LINE__);",
            check.code,
            exact.address()
        ));
        self.discard(exact);
        let read = (
            format!("LLG_NV_A(&{}, {arguments})", check.code),
            format!("LLG_NV_B(&{}, {arguments})", check.code),
        );
        tree.owned.push(check);
        Ok(read)
    }
}

/// Width of a select's base.
fn base_width(base: &Base<'_>) -> u32 {
    match base {
        Base::Narrow(plan) => plan.shape().width,
        Base::Wide { width, .. } => *width,
    }
}

/// The index word `code` of `shape` as the 64-bit value the select reads:
/// a signed index is sign-extended, so a negative one is outside the base.
fn indexed(code: &str, shape: Shape) -> String {
    if shape.signed {
        format!("LLG_NV_SEXT({code}, {})", shape.width)
    } else {
        code.to_owned()
    }
}

/// A unary operator's result (`w` bits) on the operand `x` of `xw` bits.
fn xform_unary(op: IrUnOp, x: &Planes, w: u32, xw: u32) -> Node {
    let (a, b) = (x.a.clone(), x.b.clone());
    let (m, k) = (x.may(), x.ones());
    match op {
        IrUnOp::Neg => b_then(format!("LLG_NX_ARITH_B({b}, {w})"), move |x| {
            format!("(LLG_NV_NEG({a}, {w}) | {x})")
        }),
        IrUnOp::BitNeg => Planes {
            a: format!("LLG_NX_NOT_A({a}, {b}, {w})"),
            b,
            no_z: true,
        }
        .into(),
        IrUnOp::LogNot | IrUnOp::RedNor => a_then(format!("LLG_NX_LNOT_A({k})"), move |r| {
            format!("LLG_NX_AND_ANY({r}, {b})")
        }),
        IrUnOp::RedOr => Planes {
            a: format!("LLG_NX_ROR_A({m})"),
            b: format!("LLG_NX_LNOT_B({k}, {b})"),
            no_z: true,
        }
        .into(),
        IrUnOp::RedAnd => a_then(format!("LLG_NX_RAND_A({m}, {xw})"), move |r| {
            format!("LLG_NX_AND_ANY({r}, {b})")
        }),
        IrUnOp::RedNand => b_then(
            format!("LLG_NX_AND_ANY(LLG_NX_RAND_A({m}, {xw}), {b})"),
            move |x| format!("LLG_NX_RNAND_A({m}, {x}, {xw})"),
        ),
        IrUnOp::RedXor => b_then(format!("LLG_NX_ANY({b})"), move |x| {
            format!("({x} | LLG_NV_RXOR({a}))")
        }),
        IrUnOp::RedXNor => b_then(format!("LLG_NX_ANY({b})"), move |x| {
            format!("({x} | LLG_NV_RXNOR({a}))")
        }),
    }
}

/// A binary operator's result (`shape`) on the operands `x`, `y` of their
/// shapes; `count`: a constant right operand. `None`: no form.
fn xform_binary(
    op: IrBinOp,
    (x, sx): (&Planes, Shape),
    (y, sy): (&Planes, Shape),
    count: Option<u64>,
    shape: Shape,
) -> Option<Node> {
    let common = Shape::new(sx.width.max(sy.width), sx.signed && sy.signed);
    let cw = common.width;
    let ex = x.resized(sx, common, common.signed);
    let ey = y.resized(sy, common, common.signed);
    let (xa, xb, ya, yb) = (ex.a.clone(), ex.b.clone(), ey.a.clone(), ey.b.clone());
    // Any unknown bit, of the operands as they are; the unknown bits of the
    // extended ones.
    let unknown = format!("LLG_NX_U({}, {})", x.b, y.b);
    let u = format!("LLG_NX_U({xb}, {yb})");
    let arith = |value: String| {
        b_then(format!("LLG_NX_ARITH_B({unknown}, {cw})"), move |x| {
            format!("({value} | {x})")
        })
    };
    let ordered = |unsigned: &str, signed: &str| {
        let value = if common.signed {
            format!("LLG_NV_{signed}({xa}, {ya}, {cw})")
        } else {
            format!("LLG_NV_{unsigned}({xa}, {ya})")
        };
        b_then(format!("LLG_NX_ANY({unknown})"), move |x| {
            format!("({value} | {x})")
        })
    };
    let equal = format!("LLG_NX_EQ_A({xa}, {ya}, {u})");
    Some(match op {
        IrBinOp::Add => arith(format!("LLG_NV_ADD({xa}, {ya}, {cw})")),
        IrBinOp::Sub => arith(format!("LLG_NV_SUB({xa}, {ya}, {cw})")),
        IrBinOp::Mul => arith(format!("LLG_NV_MUL({xa}, {ya}, {cw})")),
        IrBinOp::BitAnd => a_then(format!("({} & {})", ex.may(), ey.may()), move |r| {
            format!("LLG_NX_AND_B({r}, {xb}, {yb})")
        }),
        IrBinOp::BitOr => {
            let (kx, ky) = (ex.ones(), ey.ones());
            a_then(format!("({} | {})", ex.may(), ey.may()), move |r| {
                format!("LLG_NX_OR_B({r}, {kx}, {ky})")
            })
        }
        IrBinOp::BitXor => b_then(u, move |x| format!("LLG_NX_XOR_A({xa}, {ya}, {x})")),
        IrBinOp::BitXNor => b_then(u, move |x| format!("LLG_NX_XNOR_A({xa}, {ya}, {x}, {cw})")),
        IrBinOp::Eq => a_then(equal, move |r| format!("LLG_NX_AND_ANY({r}, {u})")),
        IrBinOp::Neq => a_then(format!("LLG_NX_NE_A({xa}, {ya}, {u})"), move |r| {
            format!("({r} & {equal})")
        }),
        IrBinOp::CaseEq => Planes::known(format!("LLG_NX_SAME({xa}, {xb}, {ya}, {yb})")).into(),
        IrBinOp::CaseNeq => Planes::known(format!(
            "(LLG_NX_SAME({xa}, {xb}, {ya}, {yb}) ^ UINT64_C(1))"
        ))
        .into(),
        IrBinOp::WildEq => a_then(equal, move |r| format!("LLG_NX_WEQ_B({r}, {xb}, {yb})")),
        IrBinOp::WildNeq => a_then(format!("LLG_NX_WNE_A({xa}, {xb}, {ya}, {yb})"), move |r| {
            format!("({r} & {equal})")
        }),
        IrBinOp::Lt => ordered("LT", "SLT"),
        IrBinOp::Le => ordered("LE", "SLE"),
        IrBinOp::Gt => ordered("GT", "SGT"),
        IrBinOp::Ge => ordered("GE", "SGE"),
        // The logical operators read their operands' truth, whatever their
        // widths.
        IrBinOp::LogAnd | IrBinOp::LogOr | IrBinOp::LogImpl | IrBinOp::LogEquiv => {
            let (mx, kx, my, ky) = (x.may(), x.ones(), y.may(), y.ones());
            match op {
                IrBinOp::LogAnd => a_then(format!("LLG_NX_LAND_A({mx}, {my})"), move |r| {
                    format!("LLG_NX_LAND_B({r}, {kx}, {ky})")
                }),
                IrBinOp::LogOr => a_then(format!("LLG_NX_LOR_A({mx}, {my})"), move |r| {
                    format!("LLG_NX_LOR_B({r}, {kx}, {ky})")
                }),
                IrBinOp::LogImpl => a_then(format!("LLG_NX_LIMPL_A({kx}, {my})"), move |r| {
                    format!("LLG_NX_LIMPL_B({r}, {mx}, {ky})")
                }),
                _ => b_then(format!("LLG_NX_LEQV_B({kx}, {mx}, {ky}, {my})"), move |x| {
                    format!("LLG_NX_LEQV_A({x}, {kx}, {ky})")
                }),
            }
        }
        IrBinOp::Shl | IrBinOp::Ashl | IrBinOp::Shr | IrBinOp::Ashr => {
            let w = shape.width;
            let Some(count) = count else {
                // Every bit is X when the count is unknown (11.4.10); the
                // count is a leaf (`narrow_binary` cuts it).
                let (c, unknown) = (&y.a, &y.b);
                let shift = match op {
                    IrBinOp::Ashr if sx.signed => "ASHRV",
                    IrBinOp::Shl | IrBinOp::Ashl => "SHLV",
                    _ => "SHRV",
                };
                return Some(
                    x.map(|plane| {
                        format!(
                            "(LLG_NV_{shift}({plane}, {c}, {w}) | LLG_NX_ARITH_B({unknown}, {w}))"
                        )
                    })
                    .into(),
                );
            };
            match op {
                IrBinOp::Ashr if sx.signed => {
                    let count = count.min(63);
                    x.map(|plane| format!("LLG_NV_ASHR({plane}, {count}ULL, {w})"))
                }
                _ if count >= u64::from(w) => Planes::known("0ULL".to_owned()),
                IrBinOp::Shl | IrBinOp::Ashl => {
                    x.map(|plane| format!("LLG_NV_SHL({plane}, {count}ULL, {w})"))
                }
                _ => x.map(|plane| format!("LLG_NV_SHR({plane}, {count}ULL)")),
            }
            .into()
        }
        // Only by a nonzero unsigned constant (`narrow_binary`).
        IrBinOp::Div => arith(format!("LLG_NV_DIV({xa}, {ya})")),
        IrBinOp::Mod => arith(format!("LLG_NV_MOD({xa}, {ya})")),
        IrBinOp::Pow | IrBinOp::IndexEq | IrBinOp::IndexLt => return None,
    })
}

/// Models whose in-line forms are checked against the exact routines, for
/// tests only: every form's root is also computed by the exact routines and
/// a mismatch stops the model.
#[cfg(test)]
pub(crate) mod audit {
    use std::cell::Cell;

    thread_local! {
        static AUDITED: Cell<bool> = const { Cell::new(false) };
    }

    /// Run `generate` with the audit on in this thread; the model it renders
    /// calls `llg_nx_audit`, which [`HELPER`] defines.
    pub(crate) fn audited<R>(generate: impl FnOnce() -> R) -> R {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                AUDITED.with(|audited| audited.set(false));
            }
        }
        AUDITED.with(|audited| audited.set(true));
        let _reset = Reset;
        generate()
    }

    pub(super) fn on() -> bool {
        AUDITED.with(Cell::get)
    }

    /// The definition of `llg_nx_audit` an audited `model.c` gets after its
    /// runtime include: it stops the model at the first form whose value or
    /// shape is not the exact routines'.
    pub(crate) const HELPER: &str = r#"#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
static void llg_nx_audit(const sv4_t* form, const sv4_t* exact, int32_t line) {
    if (llg_nv_same(form, exact) && llg_sv4_signed(*form) == llg_sv4_signed(*exact))
        return;
    fprintf(stderr, "llg xform audit mismatch at model line %" PRId32 "\n", line);
    abort();
}
"#;
}
