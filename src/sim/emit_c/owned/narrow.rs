//! Native evaluation of narrow packed expression trees.
//!
//! A *narrow tree* is a maximal subtree of pure operators whose operands and
//! results are 1 to 64 bits wide. It is rendered twice, behind one test: with no X or
//! Z in any leaf, its value is one C expression on the leaves' value words
//! (`rt/value/narrow.h`); otherwise its exact branch runs. That branch computes the
//! value from both planes of the leaves when every operator and leaf has an in-line
//! form ([`xforms`]), and otherwise is the exact four-state rendering (this module
//! off). The exact routines define each operation; an operator that yields X for known
//! operands (a run-time select out of range) adds its condition to the test. Leaves are
//! constants, storage read in place, or other pure operands evaluated into temporaries
//! first, which both branches read; such a leaf is taken only where the exact path
//! evaluates it unconditionally, so no diagnostic moves. An operand that calls is a
//! leaf only where both renderings evaluate it before anything else
//! ([`Position::first`]); any other node with an operand that can call, mutate or
//! suspend is never part of a tree, so evaluation order is unchanged. A native node's
//! shape must equal the IR's. Storage, locals, formals,
//! cells, constants and net aliases' visible cells keep their type's width and sign
//! (`rt/value/class.h`), and so does a temporary both of whose renderings put that
//! shape (`Value::shaped`), so the test reads only their unknown plane (`LLG_NV_B`);
//! any other temporary holds its exact routine's shape, so its test also compares
//! that with the planned one (`LLG_NV_TB`). A store that takes a narrow value by its
//! words is called from both branches.

use super::wide::{wide_width, Wide};
use super::*;

mod xforms;
#[cfg(test)]
pub(crate) use xforms::audit;

/// Most operator nodes of one native expression. A tree is one C expression,
/// so this bounds the expression a C compiler parses and optimizes at once;
/// a larger tree has its largest operand subtrees evaluated separately, as
/// trees of their own. Not derived from any design.
pub(super) const NARROW_TREE_MAX_NODES: usize = 96;

/// Deepest nesting of parentheses in one native expression, counted with the
/// upper bounds below for what each macro of `rt/value/narrow.h` puts around
/// an operand. C11 5.2.4.1 guarantees 63 levels in a full expression (Clang
/// stops at 256); an operand that would nest deeper is evaluated separately.
const NARROW_TREE_MAX_PARENS: u32 = 60;
/// Parentheses around a leaf read, an operand of an ordinary operator macro,
/// the left operand of an arithmetic right shift (a shift of a sign
/// extension), a sign-extended operand and a truncated one.
const LEAF_PARENS: u32 = 3;
const OPERATOR_PARENS: u32 = 4;
const ARITHMETIC_SHIFT_PARENS: u32 = 9;
const EXTENSION_PARENS: u32 = 5;
const TRUNCATION_PARENS: u32 = 2;
/// Parentheses around the selector of a conditional (`LLG_NV_MUX` names it
/// twice, each inside a truth test).
const SELECTOR_PARENS: u32 = 6;

/// Operator levels planned below a tree's root. The nesting bound cuts a
/// tree long before; deeper operands are evaluated separately, so planning
/// recurses a bounded number of native frames whatever the expression.
pub(super) const NARROW_PLAN_MAX_DEPTH: u32 = 24;
/// Levels [`pure`] descends before it gives up.
const PURE_MAX_DEPTH: u32 = 512;

/// Where an operand stands in the tree being planned.
#[derive(Clone, Copy)]
pub(super) struct Position {
    /// The exact path evaluates the operand only on some paths (an
    /// alternative of a conditional, the right side of `&&`, `||`, `->`).
    pub(super) lazy: bool,
    /// Operator levels below the root.
    pub(super) depth: u32,
    /// Both renderings evaluate the operand before any other part of the
    /// tree (the root, then the first operand of a unary or binary
    /// operator or a conversion), where the tree stands for an expression
    /// evaluated in place ([`Position::FIRST`]).
    pub(super) first: bool,
}

impl Position {
    pub(super) const ROOT: Self = Self {
        lazy: false,
        depth: 0,
        first: false,
    };
    /// The root of a tree that is evaluated where the exact path evaluates
    /// its expression: a value, a condition or a consumer's operand, not a
    /// store whose target is found first.
    const FIRST: Self = Self {
        first: true,
        ..Self::ROOT
    };
    pub(super) fn below(self) -> Self {
        Self {
            depth: self.depth + 1,
            ..self
        }
    }
    pub(super) fn lazily(self) -> Self {
        Self { lazy: true, ..self }
    }
    /// An operand that either rendering may evaluate after another part of
    /// the tree.
    pub(super) fn later(self) -> Self {
        Self {
            first: false,
            ..self
        }
    }
}

/// Widest operand and result of a native operator: one word of the value
/// planes.
const NARROW_MAX_BITS: u32 = u64::BITS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pub(super) width: u32,
    pub(super) signed: bool,
}

impl Shape {
    pub(super) fn new(width: u32, signed: bool) -> Self {
        Self { width, signed }
    }
    fn bit() -> Self {
        Self::new(1, false)
    }
    pub(super) fn of(expr: &IrExpr) -> Self {
        Self::new(expr.width, expr.signed)
    }
    fn narrow(self) -> bool {
        (1..=NARROW_MAX_BITS).contains(&self.width)
    }
}

/// One operand of a native operator.
pub(super) enum Plan<'e> {
    /// A constant without X or Z; `fill` marks an unsized fill literal, which
    /// a conversion expands to its target width.
    Const {
        value: u64,
        shape: Shape,
        fill: Option<u8>,
    },
    /// Storage or a general leaf, read through its descriptor.
    Leaf { expr: &'e IrExpr, shape: Shape },
    /// A native operator.
    Node {
        op: Op<'e>,
        shape: Shape,
        nodes: usize,
        /// Upper bound of the parentheses nested in its rendering.
        parens: u32,
        expr: &'e IrExpr,
    },
}

/// The source of a select: a native operand, or a descriptor of any width.
pub(super) enum Base<'e> {
    Narrow(Box<Plan<'e>>),
    /// `known`: a constant without X or Z, which needs no test.
    Wide {
        expr: &'e IrExpr,
        width: u32,
        known: bool,
    },
}

pub(super) enum Op<'e> {
    Unary(IrUnOp, Box<Plan<'e>>),
    /// A comparison of wide operands, extended to their common shape
    /// (`wide.rs`).
    WideCompare(IrBinOp, Box<Wide<'e>>, Box<Wide<'e>>),
    /// A reduction or logical negation of a wide operand.
    WideReduce(IrUnOp, Box<Wide<'e>>),
    Binary(IrBinOp, Box<Plan<'e>>, Box<Plan<'e>>),
    Mux(Box<Plan<'e>>, Box<Plan<'e>>, Box<Plan<'e>>),
    Concat(Vec<Plan<'e>>),
    Replicate(u64, Vec<Plan<'e>>),
    /// Bits `low .. low + width - 1` of the base, `width` from the node.
    /// `index`: the low bit is a constant index's value, which the exact
    /// path spells as a literal, not a part select's bound.
    Part {
        base: Base<'e>,
        low: u32,
        index: bool,
    },
    /// The bit a run-time index selects.
    Bit {
        base: Base<'e>,
        index: Box<Plan<'e>>,
    },
    /// `[index +: width]` or `[index -: width]` with a run-time index.
    Indexed {
        base: Base<'e>,
        index: Box<Plan<'e>>,
        negative: bool,
    },
    /// A width change to the node's shape, extending by `sign`.
    Convert {
        a: Box<Plan<'e>>,
        sign: bool,
        /// X and Z become 0 (`IrExprKind::ToTwoState`); nothing for known
        /// operands.
        two_state: bool,
    },
}

impl<'e> Base<'e> {
    fn narrow_mut(&mut self) -> Option<&mut Plan<'e>> {
        match self {
            Base::Narrow(plan) => Some(plan.as_mut()),
            Base::Wide { .. } => None,
        }
    }
    fn holds_mux(&self) -> bool {
        match self {
            Base::Narrow(plan) => plan.holds_mux(),
            Base::Wide { .. } => false,
        }
    }
}

impl<'e> Plan<'e> {
    pub(super) fn shape(&self) -> Shape {
        match self {
            Plan::Const { shape, .. } | Plan::Leaf { shape, .. } | Plan::Node { shape, .. } => {
                *shape
            }
        }
    }
    pub(super) fn nodes(&self) -> usize {
        match self {
            Plan::Node { nodes, .. } => *nodes,
            _ => 0,
        }
    }
    /// Evaluate this native operand separately and read its temporary.
    pub(super) fn cut(&mut self) {
        if let Plan::Node { expr, shape, .. } = self {
            *self = Plan::Leaf {
                expr,
                shape: *shape,
            };
        }
    }
    /// Whether a native conditional is part of this operand's expression
    /// (a wide operator's is a statement of its own).
    fn holds_mux(&self) -> bool {
        let Plan::Node { op, .. } = self else {
            return false;
        };
        match op {
            Op::Mux(..) => true,
            Op::WideCompare(..) | Op::WideReduce(..) => false,
            Op::Unary(_, a) | Op::Convert { a, .. } => a.holds_mux(),
            Op::Binary(_, a, b) => a.holds_mux() || b.holds_mux(),
            Op::Concat(parts) | Op::Replicate(_, parts) => parts.iter().any(Plan::holds_mux),
            Op::Part { base, .. } => base.holds_mux(),
            Op::Bit { base, index } | Op::Indexed { base, index, .. } => {
                base.holds_mux() || index.holds_mux()
            }
        }
    }
    pub(super) fn parens(&self) -> u32 {
        match self {
            Plan::Const { .. } => 0,
            Plan::Leaf { .. } => LEAF_PARENS,
            Plan::Node { parens, .. } => *parens,
        }
    }
    fn node(op: Op<'e>, shape: Shape, expr: &'e IrExpr, operands: usize) -> Self {
        Plan::Node {
            op,
            shape,
            nodes: operands + 1,
            parens: 0,
            expr,
        }
    }
}

/// A general leaf evaluated before the tree's test; the exact branch reads
/// the same temporary instead of evaluating the operand again.
pub(super) struct NarrowLeaf {
    /// Address of the leaf's IR node, its identity while the tree renders.
    key: usize,
    code: String,
    width: u32,
    signed: bool,
}

/// A leaf as the native rendering read it: its descriptor address, whether
/// it is a temporary (whose shape only its exact routine defines), and
/// whether it is a two-state cell or holds no X or Z (no unknown plane to
/// read).
struct XLeaf {
    key: usize,
    address: String,
    temporary: bool,
    two_state: bool,
}

/// A consumer of a narrow value by its words (`rt/value/class.h`): the C
/// statement `prefix` A-word `, ` B-word `suffix`, for a value of the
/// consumer's static shape; and the same consumer's descriptor entry, the
/// statement `descriptor.0` address `descriptor.1`, which the exact branch
/// of a narrow tree calls with its result (one call, not a second in-line
/// copy of the word entry).
#[derive(Clone)]
pub(super) struct WordsConsumer {
    prefix: String,
    suffix: String,
    descriptor: DescriptorEntry,
}

/// How a [`WordsConsumer`] takes a value that is a descriptor.
#[derive(Clone)]
enum DescriptorEntry {
    /// An entry of its own, around the descriptor's address.
    Call(String, String),
    /// The words entry, with the words of a descriptor of the consumer's
    /// static shape read in place.
    Words(String),
}

impl WordsConsumer {
    pub(super) fn new(prefix: String, suffix: String, descriptor: (String, String)) -> Self {
        Self {
            prefix,
            suffix,
            descriptor: DescriptorEntry::Call(descriptor.0, descriptor.1),
        }
    }
    /// A consumer without a descriptor entry: a descriptor's value, which has
    /// the shape `width`, `signed`, is handed over by its words.
    pub(super) fn words_only(prefix: String, suffix: String, width: u32, signed: bool) -> Self {
        Self {
            prefix,
            suffix,
            descriptor: DescriptorEntry::Words(format!("{width}, {}", u8::from(signed))),
        }
    }
    pub(super) fn call(&self, a: &str, b: &str) -> String {
        format!("{}{a}, {b}{}", self.prefix, self.suffix)
    }
    /// Whether a native word is computed in a statement of its own before
    /// the call: the part stores' entries take the target and its low bit
    /// before the words, which an unoptimized Clang build would otherwise
    /// keep in a stack slot of their own at every site while a tree of words
    /// is computed.
    fn stages_native(&self) -> bool {
        matches!(self.descriptor, DescriptorEntry::Words(_))
    }
    pub(super) fn descriptor_call(&self, address: &str) -> String {
        match &self.descriptor {
            DescriptorEntry::Call(prefix, suffix) => format!("{prefix}{address}{suffix}"),
            DescriptorEntry::Words(shape) => self.call(
                &format!("LLG_NV_A({address}, {shape})"),
                &format!("LLG_NV_B({address}, {shape})"),
            ),
        }
    }
}

/// What rendering one tree collected.
#[derive(Default)]
pub(super) struct Tree {
    /// Unknown-plane reads of the leaves without a call, each once.
    unknown: Vec<String>,
    /// Unknown tests of wide leaves that call a routine (a slice of the
    /// plane, or the whole value of a select at a run-time index), each once.
    calls: Vec<String>,
    /// Conditions under which every native operator is defined.
    defined: Vec<String>,
    /// Temporaries of general leaves, released after the tree.
    pub(super) owned: Vec<Value>,
    leaves: Vec<NarrowLeaf>,
    /// Scratch words the tree's wide operators took (`wide.rs`).
    scratch: u32,
    /// Every leaf the native rendering read, for the in-line exact forms
    /// (`xforms.rs`).
    xleaves: Vec<XLeaf>,
    /// Leaves whose temporaries hold their planned shape and no X or Z
    /// (`Value::shaped` and `Value::two_state`): no unknown plane to read.
    known: Vec<usize>,
    /// The leaf with effects evaluated before the tree renders
    /// ([`Frame::narrow_render_tree`]), and its address, until the rendering
    /// reads it.
    first: Option<(usize, Option<(String, bool)>)>,
    /// C lines the known branch runs before it reads the native expression:
    /// each wide operator, comparison and reduction is a statement of its
    /// own over constants and loads that writes its scratch words, so no
    /// value is live across a call (an unoptimized build gives each such
    /// value a stack slot of its own, per site).
    pub(super) steps: Vec<String>,
}

impl Tree {
    /// Words of their own for one wide operator's result, in the scratch
    /// of wide trees; `None` past its end.
    pub(super) fn scratch(&mut self, words: u32) -> Option<String> {
        let start = self.scratch;
        let end = start.checked_add(words)?;
        if end > super::wide::WIDE_TREE_MAX_WORDS {
            return None;
        }
        self.scratch = end;
        Some(format!("(llg_class_words + {start})"))
    }
    /// One scratch word of its own, as an lvalue.
    pub(super) fn scratch_word(&mut self) -> Option<String> {
        let start = self.scratch;
        self.scratch(1)?;
        Some(format!("llg_class_words[{start}]"))
    }
    pub(super) fn step(&mut self, line: impl Into<String>) {
        self.steps.push(line.into());
    }
    pub(super) fn unknown(&mut self, term: String) {
        if !self.unknown.contains(&term) {
            self.unknown.push(term);
        }
    }
    pub(super) fn unknown_call(&mut self, term: String) {
        if !self.calls.contains(&term) {
            self.calls.push(term);
        }
    }
    /// The C condition of the `if` whose branch is the exact one, if any leaf
    /// can be unknown or any operator undefined: the plain words ORed, each
    /// test that calls, then the definedness of the operators. Each is an
    /// `LLG_NV_EXACT` of its own, so no partial result is live across a call
    /// or a branch (an unoptimized build gives each such value a stack slot
    /// of its own, per site); the definedness reads index words only once
    /// their leaves are known to have the planned shape.
    pub(super) fn exact_test(&self) -> Option<String> {
        let mut tests = Vec::new();
        if !self.unknown.is_empty() {
            tests.push(format!("LLG_NV_EXACT(({}) != 0)", self.unknown.join(" | ")));
        }
        tests.extend(
            self.calls
                .iter()
                .map(|term| format!("LLG_NV_EXACT({term} != 0)")),
        );
        if !self.defined.is_empty() {
            tests.push(format!("LLG_NV_EXACT(!({}))", self.defined.join(" & ")));
        }
        (!tests.is_empty()).then(|| tests.join(" || "))
    }
}

fn key(expr: &IrExpr) -> usize {
    std::ptr::from_ref(expr) as usize
}

fn mask(width: u32) -> u64 {
    u64::MAX >> (u64::BITS - width)
}

/// A constant's value word when it is packed, narrow and has no X or Z.
pub(super) fn known_constant(constant: &IrConst) -> Option<u64> {
    if constant.real.is_some() || !(1..=NARROW_MAX_BITS).contains(&constant.width) {
        return None;
    }
    let word = |plane: &[u64]| plane.first().copied().unwrap_or(0) & mask(constant.width);
    (word(&constant.x) | word(&constant.z) == 0).then(|| word(&constant.bits))
}

/// The A and B words (`rt/value/narrow.h`) of a packed narrow constant, X
/// and Z bits included; `None` for a real, a fill or a wider constant.
pub(super) fn constant_planes(constant: &IrConst) -> Option<(u64, u64)> {
    if constant.real.is_some()
        || constant.fill.is_some()
        || !(1..=NARROW_MAX_BITS).contains(&constant.width)
    {
        return None;
    }
    let word = |plane: &[u64]| plane.first().copied().unwrap_or(0) & mask(constant.width);
    let (bits, x, z) = (word(&constant.bits), word(&constant.x), word(&constant.z));
    Some(((bits & !(x | z)) | x, x | z))
}

/// The word a variable of `width` (1 to 64) bits holds once initialized
/// from `init`, when `init` is a known constant: a literal without X or Z,
/// cast to the variable as a store casts it (extension by the literal's own
/// sign; a known value is its own two-state form), or an unsized `'0`/`'1`.
pub(super) fn known_initial(init: &IrExpr, width: u32) -> Option<u64> {
    if !(1..=NARROW_MAX_BITS).contains(&width) {
        return None;
    }
    let init = match &init.kind {
        IrExprKind::ToTwoState { a } => a,
        _ => init,
    };
    let fill = match &init.kind {
        IrExprKind::Fill(fill) => Some(*fill),
        IrExprKind::Const(constant) => init.fill.or(constant.fill),
        _ => return None,
    };
    if let Some(fill) = fill {
        return match fill {
            0 => Some(0),
            1 => Some(mask(width)),
            _ => None,
        };
    }
    let IrExprKind::Const(constant) = &init.kind else {
        return None;
    };
    let word = known_constant(constant)?;
    if init.width != constant.width || init.signed != constant.signed {
        return None;
    }
    let from = constant.width;
    let negative = constant.signed && word >> (from - 1) & 1 == 1;
    Some(if width > from && negative {
        (word | !mask(from)) & mask(width)
    } else {
        word & mask(width)
    })
}

/// Whether `expr` only reads storage and combines values: evaluating it has
/// no effect, so it may be evaluated before the operands around it.
pub(super) fn pure(expr: &IrExpr, depth: u32) -> bool {
    // Deeper than any expression worth a temporary of its own: the bound
    // keeps this walk off the native stack's end.
    if depth > PURE_MAX_DEPTH {
        return false;
    }
    let pure = |expr: &IrExpr| pure(expr, depth + 1);
    match &expr.kind {
        IrExprKind::Const(_)
        | IrExprKind::Fill(_)
        | IrExprKind::SigRead(_)
        | IrExprKind::LocalRead(_)
        | IrExprKind::FormalRead(_) => true,
        IrExprKind::Bin {
            op: IrBinOp::IndexEq | IrBinOp::IndexLt,
            ..
        } => false,
        IrExprKind::Bin { a, b, .. } => pure(a) && pure(b),
        IrExprKind::Un { a, .. }
        | IrExprKind::Convert { a }
        | IrExprKind::Resize { a }
        | IrExprKind::CastToPacked { a }
        | IrExprKind::ToTwoState { a }
        | IrExprKind::PartSel { base: a, .. } => pure(a),
        IrExprKind::BitSel { base, idx } => pure(base) && pure(idx),
        IrExprKind::IdxPartSel { base, base_idx, .. } => pure(base) && pure(base_idx),
        IrExprKind::Mux { sel, a, b } => pure(sel) && pure(a) && pure(b),
        IrExprKind::Concat { parts } | IrExprKind::Replicate { parts, .. } => {
            parts.iter().all(pure)
        }
        IrExprKind::ArrayRead { indices, .. } => indices.iter().all(pure),
        _ => false,
    }
}

/// Whether `expr` is an operand with effects that may stand as a tree's
/// first leaf ([`Position::first`]): a function call, a system function or a
/// container method, each evaluated by itself into its temporary, with
/// nothing that suspends.
fn first_leaf(expr: &IrExpr) -> bool {
    matches!(
        expr.kind,
        IrExprKind::CallFn(_) | IrExprKind::SysFunc(_) | IrExprKind::Container(_)
    )
}

/// The leaf with effects a tree evaluates before anything else, if any: the
/// end of the chain of first operands ([`Position::first`]).
fn first_effect_leaf<'e>(plan: &Plan<'e>) -> Option<(&'e IrExpr, Shape)> {
    let mut plan = plan;
    loop {
        plan = match plan {
            Plan::Leaf { expr, shape } => return first_leaf(expr).then_some((*expr, *shape)),
            Plan::Node {
                op: Op::Unary(_, a) | Op::Binary(_, a, _) | Op::Convert { a, .. },
                ..
            } => a,
            _ => return None,
        };
    }
}

impl<'m> Frame<'_, 'm> {
    /// Whether `expr` is storage this frame reads in place, with nothing to
    /// evaluate, and the shape of that storage.
    pub(super) fn narrow_plain_leaf(&self, expr: &IrExpr) -> Option<Shape> {
        if expr.width == 0 {
            return None;
        }
        match &expr.kind {
            // A net alias is read in its visible cell (`Frame::operand`).
            IrExprKind::SigRead(_) if self.callback_signal_overrides.is_empty() => {
                Some(Shape::of(expr))
            }
            IrExprKind::LocalRead(name)
                if !self.item_callback && self.ctx.model.native_access(name).is_none() =>
            {
                let binding = self.lookup(name)?;
                Some(Shape::new(binding.width, binding.signed))
            }
            IrExprKind::FormalRead(index) => {
                let binding = match self.formal_overrides.last() {
                    Some(bindings) => bindings.get(*index).cloned(),
                    None => {
                        let formal = self.formal_function()?.formals.get(*index)?;
                        (!formal.is_address())
                            .then(|| self.lookup(&format!("a{index}")))
                            .flatten()
                    }
                }?;
                Some(Shape::new(binding.width, binding.signed))
            }
            _ => None,
        }
    }

    /// `expr` as a leaf: plain storage anywhere, or a general leaf where it
    /// is evaluated unconditionally (not `at.lazy`): pure, or an operand
    /// with effects that both renderings evaluate first (`at.first`), so
    /// the order of every effect and read is the exact path's. `wide` admits
    /// a descriptor of any width, the base of a select.
    fn narrow_leaf<'e>(&self, expr: &'e IrExpr, at: Position, wide: bool) -> Option<Plan<'e>> {
        let shape = match self.narrow_plain_leaf(expr) {
            Some(shape) => shape,
            None if !at.lazy && pure(expr, 0) => Shape::of(expr),
            None if !at.lazy && at.first && at.depth > 0 && first_leaf(expr) => Shape::of(expr),
            None => return None,
        };
        // An unknown constant makes the tree's test constant: such a tree
        // is not lowered.
        let constant = matches!(expr.kind, IrExprKind::Const(_) | IrExprKind::Fill(_));
        (!constant && shape.width != 0 && (wide || shape.narrow()))
            .then_some(Plan::Leaf { expr, shape })
    }

    /// `expr` as an operand of a tree: a native operator when it and its
    /// operands qualify, otherwise a leaf. `at.lazy` marks an operand the exact
    /// path evaluates only on some paths.
    pub(super) fn narrow_plan<'e>(&self, expr: &'e IrExpr, at: Position) -> Option<Plan<'e>> {
        if at.depth >= NARROW_PLAN_MAX_DEPTH {
            return self.narrow_leaf(expr, at, false);
        }
        if let Some(plan) = self.narrow_native(expr, at) {
            // The derived shape is what the exact routines produce; the
            // exact path's static decisions use the IR's.
            if !matches!(plan, Plan::Node { .. }) || plan.shape() == Shape::of(expr) {
                return Some(plan);
            }
        }
        self.narrow_leaf(expr, at, false)
    }

    /// The base of a select: narrow operands as usual, wider ones as a
    /// descriptor leaf.
    fn narrow_base<'e>(&self, base: &'e IrExpr, at: Position) -> Option<(Base<'e>, u32, usize)> {
        let at = at.later();
        if base.width > NARROW_MAX_BITS {
            // A table read by a run-time index: a pooled constant.
            if let IrExprKind::Const(constant) = &base.kind {
                let known = constant.real.is_none()
                    && constant.fill.is_none()
                    && constant.x.iter().chain(&constant.z).all(|word| *word == 0);
                return known.then_some((
                    Base::Wide {
                        expr: base,
                        width: constant.width,
                        known: true,
                    },
                    constant.width,
                    0,
                ));
            }
            let Plan::Leaf { expr, shape } = self.narrow_leaf(base, at, true)? else {
                return None;
            };
            return Some((
                Base::Wide {
                    expr,
                    width: shape.width,
                    known: false,
                },
                shape.width,
                0,
            ));
        }
        let plan = self.narrow_plan(base, at)?;
        let (width, nodes) = (plan.shape().width, plan.nodes());
        Some((Base::Narrow(Box::new(plan)), width, nodes))
    }

    fn narrow_native<'e>(&self, expr: &'e IrExpr, at: Position) -> Option<Plan<'e>> {
        let own = Shape::of(expr);
        let at = at.below();
        // Only a literal carries a fill the exact path expands.
        if expr.fill.is_some() && !matches!(expr.kind, IrExprKind::Const(_) | IrExprKind::Fill(_)) {
            return None;
        }
        let plan = match &expr.kind {
            IrExprKind::Const(constant) => Plan::Const {
                value: known_constant(constant)?,
                shape: Shape::new(constant.width, constant.signed),
                fill: constant.fill,
            },
            IrExprKind::Fill(fill @ (0 | 1)) if own.narrow() => Plan::Const {
                value: if *fill == 1 { mask(own.width) } else { 0 },
                shape: own,
                fill: Some(*fill),
            },
            // A reduction of a wide operand reads its words (`wide.rs`).
            IrExprKind::Un { op, a } if a.width > NARROW_MAX_BITS => {
                if !matches!(
                    op,
                    IrUnOp::LogNot
                        | IrUnOp::RedOr
                        | IrUnOp::RedNor
                        | IrUnOp::RedAnd
                        | IrUnOp::RedNand
                        | IrUnOp::RedXor
                        | IrUnOp::RedXNor
                ) {
                    return None;
                }
                let a = self.wide_plan(a, at.later())?;
                let nodes = a.nodes();
                Plan::node(Op::WideReduce(*op, Box::new(a)), Shape::bit(), expr, nodes)
            }
            IrExprKind::Un { op, a } => {
                let a = self.narrow_plan(a, at)?;
                let shape = match op {
                    IrUnOp::Neg | IrUnOp::BitNeg => a.shape(),
                    _ => Shape::bit(),
                };
                let nodes = a.nodes();
                Plan::node(Op::Unary(*op, Box::new(a)), shape, expr, nodes)
            }
            IrExprKind::Bin { op, a, b } => self.narrow_binary(*op, a, b, expr, at)?,
            IrExprKind::Mux { sel, a, b } if own.narrow() => {
                let at = at.later();
                let mut sel = self.narrow_plan(sel, at)?;
                // `LLG_NV_MUX` names its selector twice: one that holds a
                // conditional is evaluated separately, so the text of nested
                // conditionals stays linear.
                if sel.holds_mux() {
                    sel.cut();
                }
                let a = self.narrow_plan(a, at.lazily())?;
                let b = self.narrow_plan(b, at.lazily())?;
                let nodes = sel.nodes() + a.nodes() + b.nodes();
                Plan::node(
                    Op::Mux(Box::new(sel), Box::new(a), Box::new(b)),
                    own,
                    expr,
                    nodes,
                )
            }
            IrExprKind::Concat { parts } => {
                let (parts, width, nodes) = self.narrow_parts(parts, at.later())?;
                Plan::node(Op::Concat(parts), Shape::new(width, false), expr, nodes)
            }
            IrExprKind::Replicate { count, parts } => {
                let (parts, width, nodes) = self.narrow_parts(parts, at.later())?;
                let total = u64::from(width).checked_mul(*count)?;
                if *count == 0 || total > u64::from(NARROW_MAX_BITS) {
                    return None;
                }
                let shape = Shape::new(u32::try_from(total).ok()?, false);
                Plan::node(Op::Replicate(*count, parts), shape, expr, nodes)
            }
            IrExprKind::PartSel { base, left, right } => {
                let (base, width, nodes) = self.narrow_base(base, at)?;
                // Ascending bounds reverse the bits and a bound outside the
                // base selects X: both stay exact.
                if *right < 0 || left < right || *left >= i64::from(width) {
                    return None;
                }
                // A select is unsigned unless the lowering typed it signed,
                // which the exact path applies to the descriptor.
                let shape = Shape::new(u32::try_from(left - right + 1).ok()?, own.signed);
                let low = u32::try_from(*right).ok()?;
                let index = false;
                Plan::node(Op::Part { base, low, index }, shape, expr, nodes)
            }
            IrExprKind::BitSel { base, idx } => {
                let (base, width, nodes) = self.narrow_base(base, at)?;
                let bit = Shape::new(1, own.signed);
                let mut index = self.narrow_plan(idx, at.later())?;
                if let Plan::Const { value, shape, .. } = index {
                    let negative = shape.signed && value >> (shape.width - 1) != 0;
                    if negative || value >= u64::from(width) {
                        return None;
                    }
                    let low = u32::try_from(value).ok()?;
                    let index = true;
                    Plan::node(Op::Part { base, low, index }, bit, expr, nodes)
                } else {
                    index.cut();
                    Plan::node(
                        Op::Bit {
                            base,
                            index: Box::new(index),
                        },
                        bit,
                        expr,
                        nodes,
                    )
                }
            }
            IrExprKind::IdxPartSel {
                base,
                base_idx,
                neg,
                ..
            } if own.narrow() => {
                let (base, width, nodes) = self.narrow_base(base, at)?;
                if own.width > width {
                    return None;
                }
                let mut index = self.narrow_plan(base_idx, at.later())?;
                let shape = Shape::new(own.width, own.signed);
                if let Plan::Const {
                    value,
                    shape: index_shape,
                    ..
                } = index
                {
                    let negative = index_shape.signed && value >> (index_shape.width - 1) != 0;
                    let offset = if *neg { u64::from(own.width) - 1 } else { 0 };
                    let low = value.checked_sub(offset)?;
                    if negative || low > u64::from(width - own.width) {
                        return None;
                    }
                    let low = u32::try_from(low).ok()?;
                    let index = true;
                    Plan::node(Op::Part { base, low, index }, shape, expr, nodes)
                } else {
                    index.cut();
                    Plan::node(
                        Op::Indexed {
                            base,
                            index: Box::new(index),
                            negative: *neg,
                        },
                        shape,
                        expr,
                        nodes,
                    )
                }
            }
            // `convert` expands a fill literal to the target and otherwise
            // casts, extending by the source's sign.
            IrExprKind::Convert { a } | IrExprKind::BitStreamCast { a, .. } if own.narrow() => {
                let a = self.narrow_plan(a, at)?;
                if let Plan::Const {
                    fill: Some(fill), ..
                } = a
                {
                    Plan::Const {
                        value: if fill == 1 { mask(own.width) } else { 0 },
                        shape: own,
                        fill: None,
                    }
                } else {
                    let (sign, nodes) = (a.shape().signed, a.nodes());
                    Plan::node(
                        Op::Convert {
                            a: Box::new(a),
                            sign,
                            two_state: false,
                        },
                        own,
                        expr,
                        nodes,
                    )
                }
            }
            // A resize extends by the target's sign.
            IrExprKind::Resize { a } | IrExprKind::CastToPacked { a } if own.narrow() => {
                let a = self.narrow_plan(a, at)?;
                let nodes = a.nodes();
                Plan::node(
                    Op::Convert {
                        a: Box::new(a),
                        sign: own.signed,
                        two_state: false,
                    },
                    own,
                    expr,
                    nodes,
                )
            }
            // Known operands have nothing to convert.
            IrExprKind::ToTwoState { a } => {
                let a = self.narrow_plan(a, at)?;
                let (shape, nodes) = (a.shape(), a.nodes());
                Plan::node(
                    Op::Convert {
                        a: Box::new(a),
                        sign: false,
                        two_state: true,
                    },
                    shape,
                    expr,
                    nodes,
                )
            }
            _ => return None,
        };
        if !plan.shape().narrow() {
            return None;
        }
        Some(self.narrow_bounded(plan))
    }

    fn narrow_parts<'e>(
        &self,
        parts: &'e [IrExpr],
        at: Position,
    ) -> Option<(Vec<Plan<'e>>, u32, usize)> {
        let mut plans = Vec::with_capacity(parts.len());
        let (mut width, mut nodes) = (0u32, 0usize);
        for part in parts {
            let plan = self.narrow_plan(part, at)?;
            width = width.checked_add(plan.shape().width)?;
            nodes += plan.nodes();
            plans.push(plan);
        }
        (!plans.is_empty() && width <= NARROW_MAX_BITS).then_some((plans, width, nodes))
    }

    fn narrow_binary<'e>(
        &self,
        op: IrBinOp,
        left: &'e IrExpr,
        right: &'e IrExpr,
        expr: &'e IrExpr,
        at: Position,
    ) -> Option<Plan<'e>> {
        let short_circuit = matches!(op, IrBinOp::LogAnd | IrBinOp::LogOr | IrBinOp::LogImpl);
        if matches!(op, IrBinOp::Pow | IrBinOp::IndexEq | IrBinOp::IndexLt) {
            return None;
        }
        if left.width > NARROW_MAX_BITS || right.width > NARROW_MAX_BITS {
            // A comparison of wide operands reads their words (`wide.rs`).
            if !matches!(
                op,
                IrBinOp::Eq
                    | IrBinOp::Neq
                    | IrBinOp::CaseEq
                    | IrBinOp::CaseNeq
                    | IrBinOp::WildEq
                    | IrBinOp::WildNeq
                    | IrBinOp::Lt
                    | IrBinOp::Le
                    | IrBinOp::Gt
                    | IrBinOp::Ge
            ) {
                return None;
            }
            let common = Shape::new(left.width.max(right.width), left.signed && right.signed);
            if !wide_width(common.width) {
                return None;
            }
            let at = at.later();
            let a = self.wide_operand(left, common, common.signed, at)?;
            let b = self.wide_operand(right, common, common.signed, at)?;
            let nodes = a.nodes() + b.nodes();
            return Some(Plan::node(
                Op::WideCompare(op, Box::new(a), Box::new(b)),
                Shape::bit(),
                expr,
                nodes,
            ));
        }
        let a = self.narrow_plan(left, at)?;
        let at = at.later();
        let mut b = self.narrow_plan(right, if short_circuit { at.lazily() } else { at })?;
        let (sa, sb) = (a.shape(), b.shape());
        let common = Shape::new(sa.width.max(sb.width), sa.signed && sb.signed);
        let shape = match op {
            IrBinOp::Add
            | IrBinOp::Sub
            | IrBinOp::Mul
            | IrBinOp::BitAnd
            | IrBinOp::BitOr
            | IrBinOp::BitXor
            | IrBinOp::BitXNor => common,
            IrBinOp::Div | IrBinOp::Mod => {
                // Only the total case: unsigned, by a nonzero constant.
                let Plan::Const { value, .. } = b else {
                    return None;
                };
                if common.signed || value == 0 {
                    return None;
                }
                common
            }
            IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ashl | IrBinOp::Ashr => {
                // A run-time count is named more than once.
                b.cut();
                sa
            }
            _ => Shape::bit(),
        };
        let nodes = a.nodes() + b.nodes();
        Some(Plan::node(
            Op::Binary(op, Box::new(a), Box::new(b)),
            shape,
            expr,
            nodes,
        ))
    }

    /// Cut native operands of `plan` until it has at most
    /// [`NARROW_TREE_MAX_NODES`] operators (the largest operand first) and
    /// nests at most [`NARROW_TREE_MAX_PARENS`] parentheses (the deepest).
    fn narrow_bounded<'e>(&self, mut plan: Plan<'e>) -> Plan<'e> {
        let Plan::Node {
            op,
            shape,
            nodes,
            parens,
            ..
        } = &mut plan
        else {
            return plan;
        };
        let wide = match op {
            Op::WideCompare(_, a, b) => OPERATOR_PARENS + a.parens().max(b.parens()),
            Op::WideReduce(_, a) => OPERATOR_PARENS + a.parens(),
            _ => 0,
        };
        loop {
            let mut operands = operands_mut(op, *shape);
            let deepest = operands
                .iter()
                .map(|(operand, edge)| operand.parens() + edge)
                .max()
                .unwrap_or(0)
                .max(wide);
            let cut = if *nodes > NARROW_TREE_MAX_NODES {
                operands
                    .iter_mut()
                    .max_by_key(|(operand, _)| operand.nodes())
            } else if deepest > NARROW_TREE_MAX_PARENS {
                operands
                    .iter_mut()
                    .max_by_key(|(operand, edge)| operand.parens() + *edge)
            } else {
                *parens = deepest;
                break;
            };
            match cut {
                Some((operand, _)) if operand.nodes() != 0 => {
                    *nodes -= operand.nodes();
                    operand.cut();
                }
                // Only leaves are left: nothing more to cut.
                _ => {
                    *parens = deepest;
                    break;
                }
            }
        }
        plan
    }

    /// The leaf read while the exact branch of its tree renders: a borrow of
    /// the temporary the tree's test already read.
    pub(super) fn narrow_leaf_value(&self, expr: &IrExpr) -> Option<Value> {
        if self.narrow_leaves.is_empty() {
            return None;
        }
        let key = key(expr);
        let leaf = self.narrow_leaves.iter().find(|leaf| leaf.key == key)?;
        Some(Value {
            borrowed_address: Some(format!("&{}", leaf.code)),
            code: leaf.code.clone(),
            width: leaf.width,
            signed: leaf.signed,
            fill: None,
            slot: None,
            truth: false,
            two_state: false,
            shaped: false,
        })
    }

    /// The tree rooted at `expr`, when it is one worth both renderings: a
    /// native operator at the root.
    fn narrow_root<'e>(&self, expr: &'e IrExpr) -> Option<Plan<'e>> {
        if self.narrow_exact != 0 || expr.width == 0 || expr.width > NARROW_MAX_BITS {
            return None;
        }
        // Cheap refusals first: this runs for every expression node.
        if matches!(
            expr.kind,
            IrExprKind::Const(_)
                | IrExprKind::Fill(_)
                | IrExprKind::SigRead(_)
                | IrExprKind::LocalRead(_)
                | IrExprKind::FormalRead(_)
                | IrExprKind::CallFn(_)
                | IrExprKind::SysFunc(_)
                | IrExprKind::ArrayRead { .. }
        ) {
            return None;
        }
        match self.narrow_native(expr, Position::FIRST)? {
            plan @ Plan::Node { .. } if plan.shape() == Shape::of(expr) => Some(plan),
            _ => None,
        }
    }

    /// Evaluate the narrow tree rooted at `expr` into an owned temporary, or
    /// return `None` when `expr` is not such a tree.
    pub(super) fn narrow_expression(&mut self, expr: &IrExpr) -> Result<Option<Value>, String> {
        let Some(plan) = self.narrow_root(expr) else {
            return Ok(None);
        };
        let mut value = self.narrow_value(expr, &plan, None)?;
        // Both renderings of a two-state conversion hold no X or Z.
        value.two_state = matches!(
            plan,
            Plan::Node {
                op: Op::Convert {
                    two_state: true,
                    ..
                },
                ..
            }
        );
        Ok(Some(value))
    }

    /// Evaluate `plan`, the tree of `expr` (with a store's conversion when
    /// `converted`), into an owned temporary.
    fn narrow_value(
        &mut self,
        expr: &IrExpr,
        plan: &Plan<'_>,
        converted: Option<(Shape, bool)>,
    ) -> Result<Value, String> {
        let mut tree = Tree::default();
        let native = self.narrow_render_tree(plan, &mut tree)?;
        self.narrow_rendered_value(expr, plan, tree, native, converted)
    }

    /// [`Self::narrow_value`] of a tree of `shape` already rendered into
    /// `tree` and `native`.
    fn narrow_rendered_value(
        &mut self,
        expr: &IrExpr,
        plan: &Plan<'_>,
        mut tree: Tree,
        native: Option<String>,
        converted: Option<(Shape, bool)>,
    ) -> Result<Value, String> {
        let shape = plan.shape();
        let condition = tree.exact_test();
        let mut value = match (&native, &condition) {
            (Some(_), Some(condition)) => {
                self.line(format!("if ({condition}) {{"));
                let value = match self.narrow_xform(plan, &mut tree) {
                    Some(xform) => self.xform_value(expr, xform, shape, &mut tree, converted)?,
                    None => self.narrow_exact_value(expr, &mut tree, converted)?,
                };
                self.line("} else {");
                value
            }
            // A leaf did not have the shape planned for it: only the exact
            // routines read shapes from the descriptors.
            (None, _) => self.narrow_exact_value(expr, &mut tree, converted)?,
            (Some(_), None) => self.reserve(shape.width, shape.signed),
        };
        // The native rendering puts the planned shape, which an exact one
        // that is `shaped` has (`Frame::xform_value`); a routine's result has
        // its own.
        if native.is_some() && condition.is_none() {
            value.shaped = true;
        }
        if let Some(native) = native {
            if value.width != shape.width || value.signed != shape.signed {
                return Err(format!(
                    "native expression shape {}/{} differs from the exact result {}/{}",
                    shape.width, shape.signed, value.width, value.signed
                ));
            }
            self.tree_steps(&mut tree);
            self.line(format!(
                "llg_nv_put(&{}, {native}, {}, {});",
                value.code,
                shape.width,
                u8::from(shape.signed)
            ));
            if condition.is_some() {
                self.line("}");
            }
        }
        for leaf in tree.owned {
            self.discard(leaf);
        }
        Ok(value)
    }

    /// The truth of the narrow tree `expr` as a C `int` (known and nonzero),
    /// or `None` when `expr` is not such a tree. A condition needs no
    /// descriptor: the native branch tests the value word and only the exact
    /// branch builds a value.
    pub(super) fn narrow_condition(&mut self, expr: &IrExpr) -> Result<Option<String>, String> {
        let Some(plan) = self.narrow_root(expr) else {
            return Ok(None);
        };
        let mut tree = Tree::default();
        let native = self.narrow_render_tree(&plan, &mut tree)?;
        let condition = tree.exact_test();
        let result = self.pooled_scalar(Pooled::I32, "0".to_owned());
        match (&native, &condition) {
            (Some(_), Some(condition)) => {
                self.line(format!("if ({condition}) {{"));
            }
            (None, _) => {}
            (Some(native), None) => {
                self.tree_steps(&mut tree);
                self.line(format!("{result} = ({native}) != 0;"));
            }
        }
        let xform = match (&native, &condition) {
            (Some(_), Some(_)) => self.narrow_xform(&plan, &mut tree),
            _ => None,
        };
        if let Some(xform) = xform {
            let truth = self.xform_truth(expr, xform, plan.shape(), &mut tree)?;
            self.line(format!("{result} = {truth};"));
        } else if native.is_none() || condition.is_some() {
            let value = self.narrow_exact_value(expr, &mut tree, None)?;
            self.line(format!("{result} = {};", value.truth()));
            self.discard(value);
        }
        if let (Some(native), Some(_)) = (&native, &condition) {
            self.line("} else {");
            self.tree_steps(&mut tree);
            self.line(format!("{result} = ({native}) != 0;"));
            self.line("}");
        }
        for leaf in tree.owned {
            self.discard(leaf);
        }
        Ok(Some(result))
    }

    /// The value of `expr` converted for a whole packed target of the given
    /// shape, when the conversion and the value together are a narrow tree:
    /// the cast by the source's sign and, for a two-state target, the
    /// conversion of X and Z to 0 (nothing for known operands) join the
    /// native expression; the exact branch converts as a store does. `None`
    /// when there is nothing to join (a constant, a wide or impure value, or
    /// a value that already has the target's shape).
    pub(super) fn narrow_assigned(
        &mut self,
        expr: &IrExpr,
        width: u32,
        signed: bool,
        two_state: bool,
    ) -> Result<Option<Value>, String> {
        let target = Shape::new(width, signed);
        if self.narrow_exact != 0 || !target.narrow() || !Shape::of(expr).narrow() {
            return Ok(None);
        }
        let Some(plan) = self.narrow_plan(expr, Position::ROOT) else {
            return Ok(None);
        };
        let source = plan.shape();
        if matches!(plan, Plan::Const { .. }) || (source == target && !two_state) {
            return Ok(None);
        }
        let plan = if source == target {
            plan
        } else {
            let nodes = plan.nodes();
            self.narrow_bounded(Plan::node(
                Op::Convert {
                    a: Box::new(plan),
                    sign: source.signed,
                    two_state: false,
                },
                target,
                expr,
                nodes,
            ))
        };
        let mut value = self.narrow_value(expr, &plan, Some((target, two_state)))?;
        value.two_state = two_state;
        Ok(Some(value))
    }

    /// Hand `expr`, converted for a whole packed target of the given shape as
    /// a store converts it, to `consumer`, when the value and the conversion
    /// are a narrow tree: each branch of the tree calls the consumer, the
    /// native one by words with the native expression and no unknown bits,
    /// the exact one by its descriptor entry with the exact result, so no
    /// temporary holds the value on the native path. `Ok(false)`: not such a
    /// tree (a constant, or a leaf with the target's shape and nothing to
    /// convert, which the caller reads in place).
    pub(super) fn narrow_consume_assigned(
        &mut self,
        expr: &IrExpr,
        width: u32,
        signed: bool,
        two_state: bool,
        consumer: &WordsConsumer,
    ) -> Result<bool, String> {
        let target = Shape::new(width, signed);
        let Some(plan) = self.narrow_assigned_plan(expr, target, two_state) else {
            return Ok(false);
        };
        self.narrow_consume(expr, &plan, Some((target, two_state)), consumer)?;
        Ok(true)
    }

    /// Hand `expr`, converted for a target of the given shape as
    /// [`Self::narrow_consume_assigned`] takes it, to `consumer` by one call:
    /// by its words when the tree's native rendering needs no test (no leaf
    /// can hold X or Z and every operator is defined), otherwise by the
    /// descriptor entry with the tree's value, which both renderings write,
    /// so a store site holds one form of the consumer, not both.
    /// `Ok(false)`: not such a tree, and nothing was emitted.
    /// The native word `native` as `consumer` takes it (see
    /// [`WordsConsumer::stages_native`]).
    fn consumed_native(&mut self, consumer: &WordsConsumer, native: &str) -> String {
        if consumer.stages_native() && !native.ends_with("ULL") {
            self.pooled_scalar(Pooled::U64, native.to_owned())
        } else {
            native.to_owned()
        }
    }

    pub(super) fn narrow_consume_assigned_once(
        &mut self,
        expr: &IrExpr,
        width: u32,
        signed: bool,
        two_state: bool,
        consumer: &WordsConsumer,
    ) -> Result<bool, String> {
        let target = Shape::new(width, signed);
        let Some(plan) = self.narrow_assigned_plan(expr, target, two_state) else {
            return Ok(false);
        };
        let mut tree = Tree::default();
        let native = self.narrow_render_tree(&plan, &mut tree)?;
        if let (Some(native), None) = (&native, tree.exact_test()) {
            self.tree_steps(&mut tree);
            let native = self.consumed_native(consumer, native);
            self.line(consumer.call(&native, "0ULL"));
            for leaf in tree.owned {
                self.discard(leaf);
            }
            return Ok(true);
        }
        let value =
            self.narrow_rendered_value(expr, &plan, tree, native, Some((target, two_state)))?;
        self.line(consumer.descriptor_call(&value.address()));
        self.discard(value);
        Ok(true)
    }

    /// The tree of `expr` converted for a whole packed `target` (and to two
    /// states for a `two_state` one) as a store converts it, when the value
    /// and the conversion are a narrow tree; `None` for a constant, or a leaf
    /// with the target's shape and nothing to convert, which the caller reads
    /// in place.
    fn narrow_assigned_plan<'e>(
        &self,
        expr: &'e IrExpr,
        target: Shape,
        two_state: bool,
    ) -> Option<Plan<'e>> {
        if self.narrow_exact != 0 || !target.narrow() || !Shape::of(expr).narrow() {
            return None;
        }
        let plan = self.narrow_plan(expr, Position::ROOT)?;
        let source = plan.shape();
        if matches!(plan, Plan::Const { .. })
            || (matches!(plan, Plan::Leaf { .. }) && source == target && !two_state)
        {
            return None;
        }
        Some(if source == target {
            plan
        } else {
            let nodes = plan.nodes();
            self.narrow_bounded(Plan::node(
                Op::Convert {
                    a: Box::new(plan),
                    sign: source.signed,
                    two_state: false,
                },
                target,
                expr,
                nodes,
            ))
        })
    }

    /// Whether [`Self::narrow_consume_assigned`] takes `expr` for a target of
    /// the given shape, decided without rendering anything.
    pub(super) fn narrow_assignable(
        &self,
        expr: &IrExpr,
        width: u32,
        signed: bool,
        two_state: bool,
    ) -> bool {
        let target = Shape::new(width, signed);
        if self.narrow_exact != 0 || !target.narrow() || !Shape::of(expr).narrow() {
            return false;
        }
        match self.narrow_plan(expr, Position::ROOT) {
            None | Some(Plan::Const { .. }) => false,
            Some(plan @ Plan::Leaf { .. }) => plan.shape() != target || two_state,
            Some(Plan::Node { .. }) => true,
        }
    }

    /// Hand the narrow tree rooted at `expr`, of its own shape, to `consumer`
    /// by its words, as [`Self::narrow_consume_assigned`] does; `Ok(false)`
    /// when `expr` is not such a tree.
    pub(super) fn narrow_consume_expression(
        &mut self,
        expr: &IrExpr,
        consumer: &WordsConsumer,
    ) -> Result<bool, String> {
        let Some(plan) = self.narrow_root(expr) else {
            return Ok(false);
        };
        self.narrow_consume(expr, &plan, None, consumer)?;
        Ok(true)
    }

    fn narrow_consume(
        &mut self,
        expr: &IrExpr,
        plan: &Plan<'_>,
        converted: Option<(Shape, bool)>,
        consumer: &WordsConsumer,
    ) -> Result<(), String> {
        let mut tree = Tree::default();
        let native = self.narrow_render_tree(plan, &mut tree)?;
        let shape = plan.shape();
        let condition = tree.exact_test();
        let xform = match (&native, &condition) {
            (Some(_), Some(_)) => self.narrow_xform(plan, &mut tree),
            _ => None,
        };
        if let (Some(xform), Some(condition)) = (xform, &condition) {
            self.line(format!("if ({condition}) {{"));
            let (a, b) = self.xform_planes(expr, xform, shape, &mut tree, converted)?;
            self.line(consumer.call(&a, &b));
            self.line("} else {");
        } else if native.is_none() || condition.is_some() {
            if let (Some(_), Some(condition)) = (&native, &condition) {
                self.line(format!("if ({condition}) {{"));
            }
            let value = self.narrow_exact_value(expr, &mut tree, converted)?;
            if value.width != shape.width || value.signed != shape.signed {
                return Err(format!(
                    "native expression shape {}/{} differs from the exact result {}/{}",
                    shape.width, shape.signed, value.width, value.signed
                ));
            }
            self.line(consumer.descriptor_call(&value.address()));
            self.discard(value);
            if native.is_some() {
                self.line("} else {");
            }
        }
        if let Some(native) = &native {
            self.tree_steps(&mut tree);
            let native = self.consumed_native(consumer, native);
            self.line(consumer.call(&native, "0ULL"));
            if condition.is_some() {
                self.line("}");
            }
        }
        for leaf in tree.owned {
            self.discard(leaf);
        }
        Ok(())
    }

    /// Emit the steps of `tree`'s known branch (`Tree::steps`).
    pub(super) fn tree_steps(&mut self, tree: &mut Tree) {
        for step in std::mem::take(&mut tree.steps) {
            self.line(step);
        }
    }

    /// Render `expr` with the exact routines into an owned temporary, reading
    /// the tree's general leaves from their temporaries. `converted`: the
    /// target shape and two-state conversion of a store.
    pub(super) fn narrow_exact_value(
        &mut self,
        expr: &IrExpr,
        tree: &mut Tree,
        converted: Option<(Shape, bool)>,
    ) -> Result<Value, String> {
        let outer = std::mem::replace(&mut self.narrow_leaves, std::mem::take(&mut tree.leaves));
        self.narrow_exact += 1;
        let value = match converted {
            None => self.expression(expr),
            Some((shape, two_state)) => self
                .operand(expr)
                .map(|value| self.convert(value, shape.width, shape.signed, two_state, false)),
        };
        self.narrow_exact -= 1;
        tree.leaves = std::mem::replace(&mut self.narrow_leaves, outer);
        let value = value?;
        Ok(self.own(value))
    }

    /// Evaluate the leaf `expr` and return its descriptor address and whether
    /// it is a temporary (an exact routine's result, whose shape is the
    /// routine's), or `None` when its value does not have the planned shape.
    pub(super) fn narrow_leaf_address(
        &mut self,
        expr: &IrExpr,
        shape: Shape,
        tree: &mut Tree,
    ) -> Result<Option<(String, bool)>, String> {
        // A leaf that is itself a tree is evaluated natively. A word cell is
        // read by its words in place (`Frame::word_cell`); the exact branch
        // reads it again as an operand.
        let value = self.word_operand(expr)?;
        let planned =
            value.width == shape.width && value.signed == shape.signed && value.fill.is_none();
        let address = value.address();
        let temporary = value.slot.is_some() && value.borrowed_address.is_none() && !value.shaped;
        if planned && value.shaped && value.two_state {
            tree.known.push(key(expr));
        }
        // A borrowed element read is no plain leaf: the exact branch reads
        // its cell through the same pointer instead of indexing again.
        if value.slot.is_some() || self.narrow_plain_leaf(expr).is_none() {
            tree.leaves.push(NarrowLeaf {
                key: key(expr),
                code: value.code.clone(),
                width: value.width,
                signed: value.signed,
            });
        }
        if value.slot.is_some() {
            tree.owned.push(value);
        } else {
            self.discard(value);
        }
        Ok(planned.then_some((address, temporary)))
    }

    /// The value word of a select's base from bit `low` on, `count` bits:
    /// the caller masks a narrow base's word.
    fn narrow_base_word(
        &mut self,
        base: &Base<'_>,
        low: &str,
        count: u32,
        constant_low: bool,
        tree: &mut Tree,
    ) -> Result<Option<String>, String> {
        match base {
            Base::Narrow(plan) => {
                let Some(code) = self.narrow_render(plan, tree)? else {
                    return Ok(None);
                };
                Ok(Some(format!("LLG_NV_PART({code}, {low}, {count})")))
            }
            Base::Wide { expr, width, known } => {
                let shape = match &expr.kind {
                    IrExprKind::Const(constant) => Shape::new(constant.width, constant.signed),
                    _ => self.narrow_plain_leaf(expr).unwrap_or(Shape::of(expr)),
                };
                let Some((address, temporary)) = self.narrow_leaf_address(expr, shape, tree)?
                else {
                    return Ok(None);
                };
                tree.xleaves.push(XLeaf {
                    key: key(expr),
                    address: address.clone(),
                    temporary,
                    two_state: false,
                });
                if *known {
                } else if constant_low {
                    tree.unknown_call(format!(
                        "LLG_NV_SLICE_B({address}, {width}, {low}, {count})"
                    ));
                } else {
                    // The slice is known only once the index is: test the
                    // whole value instead.
                    tree.unknown_call(format!("llg_nv_any_b({address}, {width})"));
                }
                Ok(Some(format!(
                    "LLG_NV_SLICE_A({address}, {width}, {low}, {count})"
                )))
            }
        }
    }

    /// [`Self::narrow_render`] of a whole tree. A leaf with effects that the
    /// tree evaluates first is evaluated before the rendering descends to it,
    /// so a chain of such leaves (a call's argument that calls) nests no
    /// rendering frames: an unoptimized build gives each a large stack frame.
    fn narrow_render_tree(
        &mut self,
        plan: &Plan<'_>,
        tree: &mut Tree,
    ) -> Result<Option<String>, String> {
        if let Some((expr, shape)) = first_effect_leaf(plan) {
            let found = self.narrow_leaf_address(expr, shape, tree)?;
            tree.first = Some((key(expr), found));
        }
        self.narrow_render(plan, tree)
    }

    /// Render `plan` as a C expression on value words, evaluating its
    /// general leaves first. `None`: a leaf's shape is not the planned one.
    pub(super) fn narrow_render(
        &mut self,
        plan: &Plan<'_>,
        tree: &mut Tree,
    ) -> Result<Option<String>, String> {
        self.check_stack()?;
        let (op, shape) = match plan {
            Plan::Const { value, .. } => return Ok(Some(format!("{value}ULL"))),
            Plan::Leaf { expr, shape } => {
                let found = match tree.first.take() {
                    Some((first, found)) if first == key(expr) => found,
                    other => {
                        tree.first = other;
                        self.narrow_leaf_address(expr, *shape, tree)?
                    }
                };
                let Some((address, temporary)) = found else {
                    return Ok(None);
                };
                let arguments = format!("{address}, {}, {}", shape.width, u8::from(shape.signed));
                let two_state =
                    self.two_state_cells.contains(&address) || tree.known.contains(&key(expr));
                tree.xleaves.push(XLeaf {
                    key: key(expr),
                    address: address.clone(),
                    temporary,
                    two_state,
                });
                if temporary {
                    tree.unknown(format!("LLG_NV_TB({arguments})"));
                } else if !two_state {
                    tree.unknown(format!("LLG_NV_B({arguments})"));
                }
                return Ok(Some(format!("LLG_NV_A({arguments})")));
            }
            Plan::Node { op, shape, .. } => (op, *shape),
        };
        let w = shape.width;
        macro_rules! operand {
            ($plan:expr) => {
                match self.narrow_render($plan, tree)? {
                    Some(code) => code,
                    None => return Ok(None),
                }
            };
        }
        let code = match op {
            Op::WideCompare(op, a, b) => {
                let shape = a.shape();
                let n = super::wide::words_of(shape.width);
                let w = shape.width;
                let (Some(a), Some(b)) = (self.wide_render(a, tree)?, self.wide_render(b, tree)?)
                else {
                    return Ok(None);
                };
                let Some(word) = tree.scratch_word() else {
                    return Ok(None);
                };
                let order = |relation: &str| {
                    if shape.signed {
                        format!(
                            "((uint64_t)(llg_cw_signed_order({a}, {b}, {n}u, {w}u) {relation} 0))"
                        )
                    } else {
                        format!("((uint64_t)(llg_cw_order({a}, {b}, {n}u) {relation} 0))")
                    }
                };
                let value = match op {
                    IrBinOp::Eq | IrBinOp::CaseEq | IrBinOp::WildEq => {
                        format!("((uint64_t)llg_cw_same({a}, {b}, {n}u))")
                    }
                    IrBinOp::Neq | IrBinOp::CaseNeq | IrBinOp::WildNeq => {
                        format!("((uint64_t)!llg_cw_same({a}, {b}, {n}u))")
                    }
                    IrBinOp::Lt => order("<"),
                    IrBinOp::Le => order("<="),
                    IrBinOp::Gt => order(">"),
                    IrBinOp::Ge => order(">="),
                    _ => return Err("a comparison outside the wide set was planned".to_owned()),
                };
                tree.step(format!("{word} = {value};"));
                word
            }
            Op::WideReduce(op, a) => {
                let shape = a.shape();
                let n = super::wide::words_of(shape.width);
                let w = shape.width;
                let Some(a) = self.wide_render(a, tree)? else {
                    return Ok(None);
                };
                let Some(word) = tree.scratch_word() else {
                    return Ok(None);
                };
                let value = match op {
                    IrUnOp::RedOr => format!("((uint64_t)llg_cw_any({a}, {n}u))"),
                    IrUnOp::LogNot | IrUnOp::RedNor => {
                        format!("((uint64_t)!llg_cw_any({a}, {n}u))")
                    }
                    IrUnOp::RedAnd => format!("((uint64_t)llg_cw_all({a}, {n}u, {w}u))"),
                    IrUnOp::RedNand => format!("((uint64_t)!llg_cw_all({a}, {n}u, {w}u))"),
                    IrUnOp::RedXor => format!("((uint64_t)llg_cw_parity({a}, {n}u))"),
                    IrUnOp::RedXNor => format!("((uint64_t)!llg_cw_parity({a}, {n}u))"),
                    IrUnOp::Neg | IrUnOp::BitNeg => {
                        return Err("a wide operator was planned as narrow".to_owned())
                    }
                };
                tree.step(format!("{word} = {value};"));
                word
            }
            Op::Unary(op, a) => {
                let aw = a.shape().width;
                let a = operand!(a);
                match op {
                    IrUnOp::Neg => format!("LLG_NV_NEG({a}, {w})"),
                    IrUnOp::BitNeg => format!("LLG_NV_NOT({a}, {w})"),
                    IrUnOp::LogNot | IrUnOp::RedNor => format!("LLG_NV_LNOT({a})"),
                    IrUnOp::RedOr => format!("LLG_NV_BOOL({a})"),
                    IrUnOp::RedAnd => format!("LLG_NV_RAND({a}, {aw})"),
                    IrUnOp::RedNand => format!("LLG_NV_RNAND({a}, {aw})"),
                    IrUnOp::RedXor => format!("LLG_NV_RXOR({a})"),
                    IrUnOp::RedXNor => format!("LLG_NV_RXNOR({a})"),
                }
            }
            Op::Binary(op, a, b) => {
                let (sa, sb) = (a.shape(), b.shape());
                let common = Shape::new(sa.width.max(sb.width), sa.signed && sb.signed);
                // A constant shift count folds; the left operand is still
                // rendered, for its leaves.
                let count = match (op, b.as_ref()) {
                    (
                        IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ashl | IrBinOp::Ashr,
                        Plan::Const { value, .. },
                    ) => Some(*value),
                    _ => None,
                };
                let a = operand!(a);
                let b = operand!(b);
                let extended = |code: &str, from: Shape| {
                    if common.signed && from.width < common.width {
                        format!("LLG_NV_SXT({code}, {}, {})", from.width, common.width)
                    } else {
                        code.to_owned()
                    }
                };
                let (xa, xb) = (extended(&a, sa), extended(&b, sb));
                let cw = common.width;
                let ordered = |unsigned: &str, signed: &str| {
                    if common.signed {
                        format!("LLG_NV_{signed}({xa}, {xb}, {cw})")
                    } else {
                        format!("LLG_NV_{unsigned}({xa}, {xb})")
                    }
                };
                match op {
                    IrBinOp::Add => format!("LLG_NV_ADD({xa}, {xb}, {cw})"),
                    IrBinOp::Sub => format!("LLG_NV_SUB({xa}, {xb}, {cw})"),
                    IrBinOp::Mul => format!("LLG_NV_MUL({xa}, {xb}, {cw})"),
                    IrBinOp::Div => format!("LLG_NV_DIV({xa}, {xb})"),
                    IrBinOp::Mod => format!("LLG_NV_MOD({xa}, {xb})"),
                    IrBinOp::BitAnd => format!("LLG_NV_AND({xa}, {xb})"),
                    IrBinOp::BitOr => format!("LLG_NV_OR({xa}, {xb})"),
                    IrBinOp::BitXor => format!("LLG_NV_XOR({xa}, {xb})"),
                    IrBinOp::BitXNor => format!("LLG_NV_XNOR({xa}, {xb}, {cw})"),
                    IrBinOp::Eq | IrBinOp::CaseEq | IrBinOp::WildEq => {
                        format!("LLG_NV_EQ({xa}, {xb})")
                    }
                    IrBinOp::Neq | IrBinOp::CaseNeq | IrBinOp::WildNeq => {
                        format!("LLG_NV_NE({xa}, {xb})")
                    }
                    IrBinOp::Lt => ordered("LT", "SLT"),
                    IrBinOp::Le => ordered("LE", "SLE"),
                    IrBinOp::Gt => ordered("GT", "SGT"),
                    IrBinOp::Ge => ordered("GE", "SGE"),
                    IrBinOp::LogAnd => format!("LLG_NV_LAND({a}, {b})"),
                    IrBinOp::LogOr => format!("LLG_NV_LOR({a}, {b})"),
                    IrBinOp::LogImpl => format!("LLG_NV_LIMPL({a}, {b})"),
                    IrBinOp::LogEquiv => format!("LLG_NV_LEQV({a}, {b})"),
                    IrBinOp::Shl | IrBinOp::Ashl => match count {
                        Some(count) if count >= u64::from(w) => "0ULL".to_owned(),
                        Some(count) => format!("LLG_NV_SHL({a}, {count}ULL, {w})"),
                        None => format!("LLG_NV_SHLV({a}, {b}, {w})"),
                    },
                    IrBinOp::Ashr if sa.signed => match count {
                        Some(count) => format!("LLG_NV_ASHR({a}, {}ULL, {w})", count.min(63)),
                        None => format!("LLG_NV_ASHRV({a}, {b}, {w})"),
                    },
                    IrBinOp::Shr | IrBinOp::Ashr => match count {
                        Some(count) if count >= u64::from(w) => "0ULL".to_owned(),
                        Some(count) => format!("LLG_NV_SHR({a}, {count}ULL)"),
                        None => format!("LLG_NV_SHRV({a}, {b}, {w})"),
                    },
                    IrBinOp::Pow | IrBinOp::IndexEq | IrBinOp::IndexLt => {
                        return Err("an operator outside the narrow set was planned".to_owned())
                    }
                }
            }
            Op::Mux(sel, a, b) => {
                let sel = operand!(sel);
                // An alternative takes the conditional's type by the type's
                // sign; a fill literal fills it.
                let mut arms = Vec::with_capacity(2);
                for arm in [a, b] {
                    arms.push(match arm.as_ref() {
                        Plan::Const {
                            fill: Some(fill), ..
                        } => format!("{}ULL", if *fill == 1 { mask(w) } else { 0 }),
                        arm => {
                            let from = arm.shape();
                            let code = operand!(arm);
                            resized(&code, from, shape, shape.signed)
                        }
                    });
                }
                format!("LLG_NV_MUX({sel}, {}, {})", arms[0], arms[1])
            }
            Op::Concat(parts) | Op::Replicate(_, parts) => {
                // Operands in order, then joined as a balanced tree: a long
                // concatenation nests by the logarithm of its length.
                let mut pieces = Vec::with_capacity(parts.len());
                for part in parts {
                    let part_width = part.shape().width;
                    pieces.push((operand!(part), part_width));
                }
                while pieces.len() > 1 {
                    pieces = pieces
                        .chunks(2)
                        .map(|pair| match pair {
                            [(high, high_width), (low, low_width)] => (
                                format!("LLG_NV_CONCAT({high}, {low}, {low_width})"),
                                high_width + low_width,
                            ),
                            _ => pair[0].clone(),
                        })
                        .collect();
                }
                let (mut code, width) = pieces.pop().unwrap_or_default();
                if let Op::Replicate(count, _) = op {
                    let multiplier =
                        (0..*count).fold(0u64, |sum, copy| sum | 1u64 << (copy * u64::from(width)));
                    code = format!("LLG_NV_REPEAT({code}, {multiplier}ULL)");
                }
                code
            }
            Op::Part { base, low, index } => {
                // Spelled as the exact path spells it, a select's bound or
                // a literal's value: shared bodies then take both from one
                // field of their record.
                let low = if *index {
                    format!("{low}ULL")
                } else {
                    low.to_string()
                };
                match self.narrow_base_word(base, &low, w, true, tree)? {
                    Some(code) => code,
                    None => return Ok(None),
                }
            }
            Op::Bit { base, index } | Op::Indexed { base, index, .. } => {
                let index_shape = index.shape();
                let index = operand!(index);
                // A signed index is compared as its two's complement value,
                // so a negative one is out of range.
                let index = if index_shape.signed {
                    format!("LLG_NV_SEXT({index}, {})", index_shape.width)
                } else {
                    index
                };
                let base_width = match base {
                    Base::Narrow(plan) => plan.shape().width,
                    Base::Wide { width, .. } => *width,
                };
                let low = match op {
                    Op::Indexed { negative: true, .. } => format!("({index} - {}u)", w - 1),
                    _ => index,
                };
                tree.defined
                    .push(format!("LLG_NV_BELOW({low}, {})", base_width - w + 1));
                match self.narrow_base_word(base, &low, w, false, tree)? {
                    Some(code) => code,
                    None => return Ok(None),
                }
            }
            Op::Convert { a, sign, .. } => {
                let from = a.shape();
                let a = operand!(a);
                resized(&a, from, shape, *sign)
            }
        };
        Ok(Some(code))
    }
}

/// The native operands of `op`, each with an upper bound of the parentheses
/// its rendering is nested in.
fn operands_mut<'a, 'e>(op: &'a mut Op<'e>, shape: Shape) -> Vec<(&'a mut Plan<'e>, u32)> {
    let resize = |from: Shape, to: Shape, sign: bool| match from.width.cmp(&to.width) {
        std::cmp::Ordering::Greater => TRUNCATION_PARENS,
        std::cmp::Ordering::Less if sign => EXTENSION_PARENS,
        _ => 0,
    };
    match op {
        // Wide operands bound their own nesting (`wide.rs`).
        Op::WideCompare(..) | Op::WideReduce(..) => Vec::new(),
        Op::Unary(_, a) => vec![(a.as_mut(), OPERATOR_PARENS)],
        Op::Convert { a, sign, .. } => {
            let edge = resize(a.shape(), shape, *sign);
            vec![(a.as_mut(), edge)]
        }
        Op::Binary(op, a, b) => {
            let (sa, sb) = (a.shape(), b.shape());
            let common = Shape::new(sa.width.max(sb.width), sa.signed && sb.signed);
            let shift = matches!(
                op,
                IrBinOp::Shl | IrBinOp::Shr | IrBinOp::Ashl | IrBinOp::Ashr
            );
            let edge = |from: Shape| {
                if shift {
                    ARITHMETIC_SHIFT_PARENS
                } else {
                    OPERATOR_PARENS + resize(from, common, common.signed)
                }
            };
            vec![(a.as_mut(), edge(sa)), (b.as_mut(), edge(sb))]
        }
        Op::Mux(sel, a, b) => {
            let (ea, eb) = (
                OPERATOR_PARENS + resize(a.shape(), shape, shape.signed),
                OPERATOR_PARENS + resize(b.shape(), shape, shape.signed),
            );
            vec![
                (sel.as_mut(), SELECTOR_PARENS),
                (a.as_mut(), ea),
                (b.as_mut(), eb),
            ]
        }
        Op::Concat(parts) | Op::Replicate(_, parts) => {
            // Rendered as a balanced tree of two-operand concatenations.
            let levels = usize::BITS - parts.len().saturating_sub(1).leading_zeros();
            let edge = OPERATOR_PARENS * (levels + 1);
            parts.iter_mut().map(|part| (part, edge)).collect()
        }
        Op::Part { base, .. } => base
            .narrow_mut()
            .map(|base| (base, OPERATOR_PARENS))
            .into_iter()
            .collect(),
        Op::Bit { base, index } | Op::Indexed { base, index, .. } => {
            let mut operands = vec![(index.as_mut(), ARITHMETIC_SHIFT_PARENS)];
            operands.extend(base.narrow_mut().map(|base| (base, OPERATOR_PARENS)));
            operands
        }
    }
}

/// `code` of shape `from` at the width of `to`, extended by `sign`.
fn resized(code: &str, from: Shape, to: Shape, sign: bool) -> String {
    match from.width.cmp(&to.width) {
        std::cmp::Ordering::Greater => format!("LLG_NV_TRUNC({code}, {})", to.width),
        std::cmp::Ordering::Less if sign => {
            format!("LLG_NV_SXT({code}, {}, {})", from.width, to.width)
        }
        _ => code.to_owned(),
    }
}
