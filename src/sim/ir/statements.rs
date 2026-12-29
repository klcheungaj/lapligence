//! Statements.

use super::*;

/// Case statement matching behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrCaseKind {
    Exact,
    Casex,
    Casez,
    /// Real-valued ordinary `case`, used only for qualified cases after the
    /// selector has been captured in a local double.
    Real,
    /// Packed `case inside` groups whose expressions are already lowered to
    /// one membership predicate per group.
    Inside,
}

/// Operation on the jump state `name`: an unsigned integer that only decides
/// which forward jump a body takes. It holds no value of the design, exists
/// in no scope and is a plain C integer, so it costs neither an allocation
/// nor a four-state operation. Names are unique per body, and the
/// declaration precedes every other use in every path.
#[derive(Debug, Clone, PartialEq)]
pub struct IrJumpState {
    pub(in crate::sim) name: String,
    pub(in crate::sim) operation: IrJumpStateOp,
}

#[derive(Debug, Clone, PartialEq)]
pub enum IrJumpStateOp {
    /// Declare the state, 0.
    Declare,
    Set(u32),
    /// Jump to [`IrStmt::Label`] `label` when the state is in
    /// `first..=last`.
    GotoIf {
        first: u32,
        last: u32,
        label: String,
    },
}

/// Runtime diagnostic qualifier attached to an `if` or `case` statement.
///
/// The source origin is kept with the check so optimized IR cannot lose the
/// source identity needed by a generated warning. `None` is the ordinary
/// branch-selection path and emits no diagnostic call.
#[derive(Clone, Debug, PartialEq)]
pub enum IrUniquePriorityCheck {
    None,
    Unique(crate::sim::semantic::Origin),
    Unique0(crate::sim::semantic::Origin),
    Priority(crate::sim::semantic::Origin),
}

impl IrUniquePriorityCheck {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    pub fn is_priority(&self) -> bool {
        matches!(self, Self::Priority(_))
    }

    pub fn kind_code(&self) -> Option<i32> {
        match self {
            Self::None => None,
            Self::Unique(_) => Some(1),
            Self::Unique0(_) => Some(2),
            Self::Priority(_) => Some(3),
        }
    }

    pub fn origin(&self) -> Option<&crate::sim::semantic::Origin> {
        match self {
            Self::None => None,
            Self::Unique(origin) | Self::Unique0(origin) | Self::Priority(origin) => Some(origin),
        }
    }

    /// `file:line:col` of the checked statement: the location field of its
    /// run-time warnings. `None` for a synthetic origin, which has no source
    /// position; its warnings then carry no location.
    pub fn source_location(&self) -> Option<String> {
        match self.origin()? {
            crate::sim::semantic::Origin::Source {
                path, line, column, ..
            } => Some(format!("{path}:{line}:{column}")),
            crate::sim::semantic::Origin::Synthetic { .. } => None,
        }
    }
}

impl IrCaseKind {
    /// The runtime comparison this kind compiles to.
    pub fn cmp_fn(self) -> &'static str {
        match self {
            IrCaseKind::Exact => "sv4_case_eq",
            IrCaseKind::Casex => "sv4_casex_eq",
            IrCaseKind::Casez => "sv4_casez_eq",
            IrCaseKind::Real => "sv4_case_eq",
            IrCaseKind::Inside => "sv4_case_eq",
        }
    }
}

/// One case item; empty `exprs` marks the default arm (emitted as `else`,
/// wherever it appears in item order).
#[derive(Clone, Debug, PartialEq)]
pub struct IrCaseItem {
    pub(in crate::sim) exprs: Vec<IrExpr>,
    pub(in crate::sim) body: Vec<IrStmt>,
}

impl IrCaseItem {
    pub fn new(exprs: Vec<IrExpr>, body: Vec<IrStmt>) -> Self {
        Self { exprs, body }
    }

    pub fn expressions(&self) -> &[IrExpr] {
        &self.exprs
    }
    pub fn body(&self) -> &[IrStmt] {
        &self.body
    }
}

/// Default radix used for unformatted integral display arguments.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrDisplayRadix {
    Decimal,
    Binary,
    Octal,
    Hex,
}

/// Radix used by a memory file task.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrMemoryRadix {
    Binary,
    Hex,
}

/// Edition-specific default addressing for a memory file task.
///
/// Verilog-2001 walks an omitted range in declaration order. SystemVerilog
/// 2009 walks an omitted range from the lowest declared address to the
/// highest, including when only the start address is supplied. Explicit
/// start and finish expressions retain their source order in either edition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrMemoryAddressingPolicy {
    Verilog2001,
    SystemVerilog2009,
}

/// A fixed unpacked memory view captured at the system-task call site: `origin` and
/// `strides` address the flat storage, `dims` the unpacked dimensions left after higher
/// selectors and an optional slice of the lowest specified one. The runtime uses the
/// first remaining dimension for file addresses and walks the lower ones row-major.
/// Selectors are kept as owned expressions, so a generated model never retains a
/// frontend expression.
#[derive(Clone, Debug, PartialEq)]
pub struct IrMemoryView {
    pub array: usize,
    pub origin: u64,
    /// Runtime selectors for already specified higher dimensions. Their
    /// expressions are evaluated once before the memory operation, and each
    /// selector's bounds and physical flat-array stride are retained here.
    pub selectors: Vec<IrMemorySelector>,
    /// True when the first retained dimension is a selected slice of the
    /// corresponding source-array dimension.
    pub sliced: bool,
    pub dims: Vec<(i32, i32)>,
    pub strides: Vec<u64>,
    pub total: u64,
}

/// One runtime selection of a memory view: an index of a higher dimension,
/// or the variable position or a bound of the view's slice (see
/// [`IrMemorySelectorKind`]).
#[derive(Clone, Debug, PartialEq)]
pub struct IrMemorySelector {
    pub dimension: usize,
    pub left: i32,
    pub right: i32,
    pub stride: u64,
    pub value: IrExpr,
    pub kind: IrMemorySelectorKind,
}

/// What a [`IrMemorySelector`] value selects. Slice selectors follow every
/// index selector and select the view's first dimension, whose bounds in
/// `dims` are then the constant-position placeholder of the same extent; the
/// emitter replaces them with the runtime bounds (decisions S27-D19/D20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrMemorySelectorKind {
    /// One index of higher dimension `dimension`, inside `left`..`right`.
    Index,
    /// The variable position of an indexed slice `[value +: width]` or
    /// `[value -: width]` (`descending`) of `dimension` (IEEE 1800-2009
    /// 7.4.6). A fixed dimension keeps its declared bounds in `left` and
    /// `right`; a dynamic array or queue checks the slice against its
    /// current size when the task runs.
    SliceBase { width: u32, descending: bool },
    /// The left bound of a queue range slice `[value:right]` whose bounds
    /// need not be constant (7.10.1); the next selector is its right bound.
    SliceLeft,
    /// The right bound of that queue range slice.
    SliceRight,
    /// The element of a dynamic array or queue whose elements are fixed
    /// arrays (`da[k]`): the first selector of an `IrMemoryStorage::Container`
    /// task whose `root_dims` are the element's dimensions. An unknown or
    /// missing element is an error when the task runs. Its `dimension`,
    /// `left`, `right` and `stride` are unused (zero, zero, zero, one).
    Row,
}

impl IrMemorySelector {
    /// Whether this selector positions the view's slice rather than
    /// selecting an index or a container element.
    pub fn is_slice(&self) -> bool {
        matches!(
            self.kind,
            IrMemorySelectorKind::SliceBase { .. }
                | IrMemorySelectorKind::SliceLeft
                | IrMemorySelectorKind::SliceRight
        )
    }

    /// Whether this selector indexes a higher dimension of a fixed view.
    pub fn is_index(&self) -> bool {
        matches!(self.kind, IrMemorySelectorKind::Index)
    }
}

/// Storage a [`IrMemoryAccess`] addresses, cell by cell in declaration order.
#[derive(Clone, Debug, PartialEq)]
pub enum IrMemoryStorage {
    /// The packed image of a fixed array that has no model array storage (a
    /// static or automatic subroutine or block local, `ref` formal or
    /// structure member). Cell 0 occupies the most significant bits, the
    /// flattened fixed-value order.
    Image(IrMemoryImage),
    /// A container of packed elements, written in place through its element
    /// stores: a fixed-size class property (its declaration order is the
    /// container index), or a dynamic array or queue, whose current size
    /// gives the addresses `[0:size-1]` and is never changed (IEEE 1800-2009
    /// 21.4.1).
    Container(usize),
}

/// The root of an image-represented memory task, evaluated exactly once.
#[derive(Clone, Debug, PartialEq)]
pub enum IrMemoryImage {
    /// A load's root as a packed lvalue. The emitter resolves it once, so its
    /// selectors run once for both the read and the store. A whole packed
    /// variable or local, or a constant member of one, is loaded in place and
    /// each changed word is published as it is stored; any other lvalue is
    /// copied into a lexical image and stored back with one blocking
    /// assignment. Either way a load that stops early keeps the words it
    /// already placed.
    Target(IrLhs),
    /// A dump's root as a packed value, evaluated once and only read.
    Value(IrExpr),
}

/// A `$readmem*`/`$writemem*` task over storage other than model array
/// cells (see [`IrMemoryStorage`]).
///
/// `origin`, `selectors`, `sliced`, `dims`, `strides` and `total` describe
/// the selected view of `root_dims` exactly as the same fields of
/// [`IrMemoryView`] do. A dynamic array or queue has empty `root_dims` and
/// `dims`, no selectors and zero `origin` and `total`: its one dimension is
/// only known when the task runs.
#[derive(Clone, Debug, PartialEq)]
pub struct IrMemoryAccess {
    pub write: bool,
    pub path: IrStringExpr,
    /// As [`IrStmt::Memory`] `text`.
    pub text: Option<IrStringExpr>,
    pub storage: IrMemoryStorage,
    pub root_dims: Vec<(i32, i32)>,
    pub element_width: u32,
    pub signed: bool,
    pub two_state: bool,
    pub origin: u64,
    pub selectors: Vec<IrMemorySelector>,
    pub sliced: bool,
    pub dims: Vec<(i32, i32)>,
    pub strides: Vec<u64>,
    pub total: u64,
    pub radix: IrMemoryRadix,
    pub addressing: IrMemoryAddressingPolicy,
    pub start: Option<IrExpr>,
    pub finish: Option<IrExpr>,
}

impl IrMemoryAccess {
    /// Number of cells in a statically sized root; `None` on overflow or for
    /// a runtime-sized container.
    pub fn cells(&self) -> Option<u64> {
        if self.root_dims.is_empty() {
            return None;
        }
        self.root_dims
            .iter()
            .try_fold(1u64, |total, (left, right)| {
                total.checked_mul((i64::from(*left) - i64::from(*right)).unsigned_abs() + 1)
            })
    }

    /// The selectors of the view inside `root_dims`: every selector but a
    /// leading container [`IrMemorySelectorKind::Row`].
    pub fn view_selectors(&self) -> &[IrMemorySelector] {
        match self.selectors.split_first() {
            Some((first, rest)) if first.kind == IrMemorySelectorKind::Row => rest,
            _ => &self.selectors,
        }
    }

    /// The image target of a load, which the task writes.
    pub fn image_target(&self) -> Option<&IrLhs> {
        match &self.storage {
            IrMemoryStorage::Image(IrMemoryImage::Target(lhs)) => Some(lhs),
            _ => None,
        }
    }

    pub(in crate::sim) fn image_target_mut(&mut self) -> Option<&mut IrLhs> {
        match &mut self.storage {
            IrMemoryStorage::Image(IrMemoryImage::Target(lhs)) => Some(lhs),
            _ => None,
        }
    }

    /// Visit every expression the statement evaluates, in evaluation order,
    /// except those inside a load's image target (see [`Self::image_target`]),
    /// whose selectors callers visit as an lvalue.
    pub(in crate::sim) fn expressions(&self, visit: &mut impl FnMut(&IrExpr)) {
        if let IrMemoryStorage::Image(IrMemoryImage::Value(value)) = &self.storage {
            visit(value);
        }
        self.path.expressions(visit);
        for selector in &self.selectors {
            visit(&selector.value);
        }
        for bound in [&self.start, &self.finish].into_iter().flatten() {
            visit(bound);
        }
        if let Some(text) = &self.text {
            text.expressions(visit);
        }
    }

    pub(in crate::sim) fn expressions_mut(&mut self, visit: &mut impl FnMut(&mut IrExpr)) {
        if let IrMemoryStorage::Image(IrMemoryImage::Value(value)) = &mut self.storage {
            visit(value);
        }
        self.path.expressions_mut(visit);
        for selector in &mut self.selectors {
            visit(&mut selector.value);
        }
        for bound in [&mut self.start, &mut self.finish].into_iter().flatten() {
            visit(bound);
        }
        if let Some(text) = &mut self.text {
            text.expressions_mut(visit);
        }
    }
}

/// File-control tasks that do not produce a packed value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrFileOp {
    Close,
    Flush,
    Rewind,
}

impl IrDisplayRadix {
    /// Return the format conversion used by this radix.
    pub const fn specifier(self) -> char {
        match self {
            Self::Decimal => 'd',
            Self::Binary => 'b',
            Self::Octal => 'o',
            Self::Hex => 'h',
        }
    }
}

/// Resolved identity of a named procedural activation. Declaration and
/// elaborated-instance identities are kept separate so equal source names in
/// different instances cannot alias at runtime.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct IrActivationTarget {
    pub(super) declaration: u32,
    pub(super) instance: u32,
}

/// When a clocking input is copied into its sampled storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrClockingSampleMode {
    /// Use the value captured by the scheduler in the current preponed region.
    OneStep,
    /// Copy from the live source in the current observed region.
    Observed,
    /// Copy the sampled history entry from the requested number of ticks ago.
    History(u64),
}

impl IrActivationTarget {
    /// Construct a target from owned semantic identities.
    pub const fn new(declaration: u32, instance: u32) -> Self {
        Self {
            declaration,
            instance,
        }
    }

    /// Resolved declaration identity.
    pub const fn declaration(self) -> u32 {
        self.declaration
    }

    /// Elaborated instance identity.
    pub const fn instance(self) -> u32 {
        self.instance
    }
}

/// One statement. Wait shapes carry their lowering-time read sets
/// (`sens`/`reads`); those lists are never recomputed afterwards.
///
/// Every statement slot and `Located` box is sized by the largest variant,
/// so rare or optional payloads larger than an ordinary assignment or `if`
/// are boxed.
#[derive(Clone, Debug, PartialEq)]
pub enum IrStmt {
    /// Source provenance for one operation, without an added lexical scope.
    /// Optimizers retain this wrapper when rewriting the enclosed operation.
    Located {
        origin: crate::sim::semantic::Origin,
        statement: Box<IrStmt>,
    },
    /// Task-position `$system`; an optional owned command is evaluated exactly
    /// once when the statement executes and its host status is discarded.
    /// `None` means the standard's omitted-argument `system(NULL)` query.
    System(Option<IrStringExpr>),
    /// A user-registered VPI system task. Arguments are evaluated in source
    /// order and exposed through the active `vpiSysTfCall` handle.
    VpiCall {
        site: usize,
        name: String,
        args: Vec<IrExpr>,
    },
    /// `process::self().srandom(seed)` (and equivalent object stream seed).
    RandomSeed {
        seed: IrExpr,
    },
    /// `process::self().set_randstate(state)` consumes an owned state string.
    RandomStateSet {
        state: IrStringExpr,
    },
    /// `$readmem*`/`$writemem*` against one fixed unpacked memory view.
    /// Bounds are evaluated at the call site; omitted bounds use `addressing`
    /// while the two presence flags remain distinct from an explicitly
    /// supplied value.
    Memory {
        write: bool,
        path: IrStringExpr,
        /// The words of a load that come from text in the design
        /// (`$sreadmemb/$sreadmemh`, IEEE 1800-2009 D.14) instead of a file,
        /// evaluated after the bounds; `path` is then only the label of its
        /// diagnostics. All-literal data is one [`IrStringExpr::Literal`].
        text: Option<IrStringExpr>,
        view: Box<IrMemoryView>,
        radix: IrMemoryRadix,
        addressing: IrMemoryAddressingPolicy,
        start: Option<Box<IrExpr>>,
        finish: Option<Box<IrExpr>>,
    },
    /// `$readmem*`/`$writemem*` against storage other than model array
    /// cells (see [`IrMemoryAccess`]).
    MemoryAccess(Box<IrMemoryAccess>),
    /// Non-flattened declaration-order copy of complete fixed integral arrays.
    /// The runtime snapshots the source before publishing destination cells.
    FixedArrayCopy {
        dst: usize,
        src: usize,
        nba: bool,
        slice: u32,
    },
    /// Create lexical non-flattened fixed storage with registered cleanup.
    FixedArrayDeclare(usize),
    /// Create activation fixed or real-array storage in a shared frame that
    /// detached fork branches alias; the frame is released with the
    /// declaring scope and every branch (SV 6.21, 9.3.2).
    FixedArraySharedDeclare(usize),
    /// Bind a view of an unpacked interface member through a virtual
    /// interface handle for the statements after it in its block.
    InterfaceBind(Box<super::IrInterfaceBinding>),
    /// Default-construct lexical native value storage with registered cleanup.
    NativeValueDeclare(usize),
    /// Default-construct an activation native value, and its companion
    /// containers, in a shared frame that fork branches alias (SIM-010);
    /// the frame is released with the declaring scope and every branch.
    NativeValueSharedDeclare(usize),
    /// Replace one native value with a deep copy of another of the same type.
    /// Strings and nested values copy independently; handles keep identity.
    NativeValueCopy {
        dst: usize,
        src: usize,
    },
    /// Descriptor evaluation precedes destination capture and atomic copy publication.
    FixedValueAssign {
        dst: IrMemoryView,
        src: Box<IrFixedValue>,
        nba: bool,
    },
    /// Reverse or sort stored fixed-array cells in place, without a packed
    /// receiver value.
    FixedArrayOrder(Box<IrFixedArrayOrder>),
    /// In-place ordering of real fixed-array cells.
    RealArrayOrder(Box<IrRealArrayOrder>),
    /// Evaluate one default-pattern value and replace the complete array.
    FixedArrayFill {
        array: usize,
        value: IrExpr,
        nba: bool,
    },
    Container(Box<IrContainerStmt>),
    /// A streaming assignment with one or more packed lvalues and at most one
    /// resizable packed-element target. The source is materialized before any
    /// destination writes, preserving overlap semantics. A nonblocking form
    /// evaluates the source and every selector at issue and queues each
    /// fixed destination write; it never has a resizable target.
    StreamAssign {
        source: IrExpr,
        slice: u32,
        direction: IrStreamDirection,
        targets: Vec<IrStreamTarget>,
        nba: bool,
    },
    Object(Box<IrObjectStmt>),
    /// A call evaluated in statement position for its effects only: a
    /// plusarg query (`$value$plusargs` still writes its destination), a
    /// void-cast system function or a constructor call. The value is
    /// discarded.
    PlusArg(IrExpr),
    /// Feed a randomize problem's solver session (IEEE 1800-2009 18).
    Randomize(Box<super::IrRandStmt>),
    /// Create, configure, sample or control a covergroup instance (IEEE
    /// 1800-2009 19).
    Coverage(Box<super::IrCoverageStmt>),
    /// IEEE stochastic analysis queue system task. This facility is kept
    /// separate from SystemVerilog queue containers and random streams.
    Stochastic(Box<IrStochasticStmt>),
    /// `{ stmts }` — a begin block.
    Block(Vec<IrStmt>),
    /// `sv4_t name = sv4_x(w, s);` (no init) or `sv4_t name = <init>;`
    /// (caller-side temps and inlined-task locals/input copies). Width zero
    /// denotes a real capture and requires a real initializer.
    DeclLocal {
        name: String,
        width: u32,
        signed: bool,
        init: Option<Box<IrExpr>>,
        two_state: bool,
    },
    /// Declare an automatic packed or real variable that `join_none` or
    /// `join_any` branches share with the declaring activation (SV 6.21,
    /// 9.3.2): its cell lives in a reference-counted activation frame that
    /// branches alias ([`StorageOwnership::Shared`]), so it lives until the
    /// declaring scope and every branch using it have finished.
    SharedLocal {
        name: String,
        width: u32,
        signed: bool,
        init: Option<Box<IrExpr>>,
        two_state: bool,
    },
    /// Declare an automatic native string slot at the source declaration.
    /// The optional initializer is an owned byte-string expression.
    DeclString {
        name: String,
        init: Option<IrStringExpr>,
    },
    /// An automatic string shared with fork branches: its value lives in a
    /// reference-counted activation frame, like [`IrStmt::SharedLocal`].
    /// When a wait can observe it (`observed`, see
    /// `Codegen::native_observed`) the frame also owns the string's change
    /// marker, which every changing store toggles.
    SharedString {
        name: String,
        init: Option<IrStringExpr>,
        observed: bool,
    },
    /// Capture an owned string value now and commit it to persistent storage
    /// in the NBA region `ticks` from now. Untimed `s <= v` uses zero ticks,
    /// so both forms share one pending-value record.
    DelayedStringAssign {
        target: String,
        rhs: IrStringExpr,
        ticks: IrDelay,
    },
    /// Capture a chandle value now and store it into persistent chandle
    /// storage in the NBA region `ticks` from now (zero for untimed `<=`).
    DelayedChandleAssign {
        target: String,
        rhs: IrChandleExpr,
        ticks: IrDelay,
    },
    /// Capture a nonblocking update now and commit in a future NBA region.
    DelayedAssign {
        lhs: IrLhs,
        rhs: IrExpr,
        ticks: IrDelay,
    },
    /// Set the propagation delays of net group `group` from runtime-valued
    /// net delay expressions (IEEE 1800-2009 28.16.1). Later value changes of
    /// the net use them; pending propagation events keep their times.
    SetNetDelay {
        group: usize,
        delay: Box<IrRuntimeTransitionDelay>,
    },
    /// Record which source bits of module path set `set` (an index of
    /// `IrModel::module_paths`) changed since its last record, with the
    /// current time. Its process wakes on every source change, so a source
    /// transition is timed even when no destination changes in that slot.
    ModulePathStamp {
        set: usize,
    },
    /// Set the conduction of switch `switch` (an index of
    /// `IrModel::switch_network`'s switches) from the one-bit `state`: 1
    /// conducts, 0 blocks, x or z is unknown (IEEE 1800-2009 28.8, 4.9.5).
    /// The lowering inverts a `tranif0` control into `state`.
    SwitchControl {
        switch: usize,
        state: IrExpr,
    },
    /// Run every timing check set (`IrModel::timing_checks`) whose terminals
    /// changed since its last step: detect the events, record their stamps,
    /// evaluate the checks at the current time, report violations and toggle
    /// the notifiers. The model's one timing process runs it whenever the
    /// runtime rings `IrModel::timing_doorbell`.
    TimingCheckStep,
    /// Advance sequential UDP instance state `state` (an index of
    /// `IrModel::udp_states`) from its scalar inputs, in port order. The
    /// state keeps the inputs it last saw; each input whose 0/1/X value
    /// (Z reads as X) differs is processed as one transition. The new output
    /// is read with [`IrExprKind::UdpState`].
    UdpStep {
        state: usize,
        inputs: Vec<IrExpr>,
    },
    /// Capture a continuous-driver value and replace its pending active-region update.
    InertialAssign {
        lhs: IrLhs,
        rhs: IrExpr,
        delay: IrInertialDelay,
    },
    /// A delayed enable gate's output: its strength0-only and strength1-only
    /// slots are one inertial driver, scheduled and published together with
    /// the delay of the combined output (0 falls, 1 rises, Z turns off, X, L
    /// and H take the smallest delay).
    InertialEnable(Box<IrInertialEnable>),
    /// Blocking (`nba == false`) or nonblocking assignment, including reals.
    Assign {
        lhs: IrLhs,
        rhs: IrExpr,
        nba: bool,
    },
    /// Rebind an event variable to another persistent synchronization object
    /// or to null. Existing waiters stay on the old object; only future
    /// trigger/wait operations observe the new handle.
    EventAssign {
        target: IrEventRef,
        source: Option<IrEventRef>,
    },
    /// Copy the current event object identity into activation-owned handle
    /// storage. Later reassignment of the caller's handle cannot retarget the
    /// suspended activation.
    EventCapture {
        name: String,
        source: IrEventRef,
    },
    /// Declare an automatic named event: activation-owned handle storage
    /// bound to a fresh synchronization object at each declaration entry,
    /// referenced as [`IrEventRef::Captured`] by `name`.
    EventDeclare {
        name: String,
    },
    If {
        cond: IrExpr,
        then_: Vec<IrStmt>,
        /// `None` when there is no else arm; `Some(vec![])` keeps an explicit
        /// (empty) else block, matching the source-level shape.
        els: Option<Vec<IrStmt>>,
        /// Optional SystemVerilog `unique` / `unique0` / `priority` check.
        check: IrUniquePriorityCheck,
    },
    While {
        cond: IrExpr,
        body: Vec<IrStmt>,
    },
    /// `repeat (count) body` — count is evaluated once at its full packed width.
    Repeat {
        count: IrExpr,
        body: Vec<IrStmt>,
    },
    For {
        init: Vec<IrStmt>,
        cond: IrExpr,
        incr: Vec<IrStmt>,
        body: Vec<IrStmt>,
    },
    Forever {
        body: Vec<IrStmt>,
    },
    Case {
        sel: IrExpr,
        kind: IrCaseKind,
        items: Vec<IrCaseItem>,
        /// Optional SystemVerilog `unique` / `unique0` / `priority` check.
        check: IrUniquePriorityCheck,
    },
    /// Suspend for a constant or runtime-valued delay.
    Delay {
        ticks: IrDelay,
    },
    /// Copy one clocking input into its owned sampled member. The source and
    /// sample are packed signal indices; skew timing is represented by mode.
    ClockingSample {
        source: usize,
        sample: usize,
        mode: IrClockingSampleMode,
    },
    /// Capture a clocking output/inout value now and commit it as an NBA after
    /// the resolved output skew. The target is the underlying signal lvalue;
    /// preserving it here keeps selector evaluation and collision ordering in
    /// the normal NBA machinery.
    ClockingDrive {
        lhs: IrLhs,
        rhs: IrExpr,
        ticks: IrDelay,
        /// The clocking event of the target clockvar. A synchronous drive
        /// issued off-event is held until the next matching event before its
        /// output skew is applied.
        specs: Vec<(IrWaitSrc, IrEdge)>,
        /// The `##n` of `cb.x <= ##n v`, evaluated when the drive issues. The
        /// drive matures `n` cycles of the target's own clocking event later
        /// (SV 14.16); the issuing process does not block.
        cycles: Option<Box<IrExpr>>,
    },
    /// Wait for a bounded number of resolved clocking events. A zero count
    /// waits for the current-slot event only when that event has not already
    /// occurred; the runtime owns that same-slot distinction.
    ClockingCycleWait {
        count: IrExpr,
        specs: Vec<(IrWaitSrc, IrEdge)>,
    },
    /// `@(posedge a or ev …)` — ONE atomic wait call; sources are
    /// [`IrWaitSrc`] entries (signal wait-address C names or named-event
    /// indices), edges per entry.
    WaitEvents {
        specs: Vec<(IrWaitSrc, IrEdge)>,
        /// The process evaluates the event expression itself: when an
        /// occurrence is withheld while it is suspended (SV 9.7), resume()
        /// wakes it with [`IrRuntimeQuery::WaitRefreshed`] set so it takes
        /// its armed values again.
        refresh: bool,
        /// Each `iff` qualifier is read at the write that produced the
        /// event rather than at the check that publishes it (AA-D6): the
        /// synthetic tick process of an event-list sampled-value clock.
        gate_at_write: bool,
    },
    /// `-> ev;` — trigger the named event immediately (index into
    /// [`IrModel::events`]); wakes ALL current waiters.
    EventTrigger {
        ev: IrEventRef,
    },
    /// Publish a named clocking-block event in Observed after its sample copies.
    ClockingEventTrigger {
        ev: IrEventRef,
    },
    /// Record one tick of an event-driven sampled-value clock (index into
    /// [`IrModel::sampled_clocks`]) in every history domain sampled on it.
    SampledClockTick {
        clock: usize,
    },
    /// One tick of a planned assertion clock (IEEE 1800-2009 16.14): pulse
    /// the hidden one-bit `signal` 0->1->0 so assertions clocked on its
    /// posedge observe the clocking event that woke the issuing process. A
    /// clock ticks at most once per time step (16.5), so later pulses in the
    /// same step are dropped.
    AssertionClockPulse {
        signal: usize,
    },
    /// `->> ev` — queue the named-event trigger in NBA without suspending
    /// the issuing process. An optional delay is evaluated at issue time.
    NonblockingEventTrigger {
        ev: IrEventRef,
        ticks: Option<IrDelay>,
    },
    /// `->> timing ev` where the timing control is an event or repeat event
    /// control.  The source descriptors are registered at issue time and the
    /// target is queued in NBA only after the control has matched.
    NonblockingEventTriggerWhen {
        ev: IrEventRef,
        specs: Vec<(IrWaitSrc, IrEdge)>,
        repeat: Option<IrExpr>,
    },
    /// Capture an assignment's RHS and destination selectors at issue time,
    /// then commit it as an independent NBA after an event/repeat control
    /// matches. The callback frame is owned by the runtime until match or
    /// scheduler teardown, so the issuing process may finish immediately;
    /// `bound` ends it with that process (decision S09-D8).
    NonblockingEventAssignWhen {
        lhs: IrLhs,
        rhs: Box<IrExpr>,
        specs: Vec<(IrWaitSrc, IrEdge)>,
        repeat: Option<Box<IrExpr>>,
        action: String,
        frame: FrameId,
        captures: Vec<IrCapture>,
        bound: bool,
    },
    /// Combinational-style suspension: ONE atomic `llg_wait_any` on the
    /// precomputed read set (an empty set waits indefinitely).
    WaitAny {
        sens: Vec<IrDependency>,
        /// See [`IrStmt::WaitEvents::refresh`].
        refresh: bool,
    },
    /// `wait (cond) body` — spin on the condition, suspending on changes of
    /// its precomputed read set, then run the body once.
    WaitCond {
        cond: IrExpr,
        sens: Vec<IrDependency>,
        body: Vec<IrStmt>,
    },
    /// `wait (event.triggered) body` — wait on persistent state without
    /// turning ordinary event waits into level waits.
    WaitEventTriggered {
        event: IrEventRef,
        body: Vec<IrStmt>,
    },
    /// `wait_order (...) action else failure` — one ordered monitor over
    /// canonical synchronization objects, with one-shot action selection.
    WaitOrder {
        events: Vec<IrEventRef>,
        success: Vec<IrStmt>,
        failure: Vec<IrStmt>,
    },
    /// `fork … join/join_any/join_none`.  Branch coroutine functions live on
    /// the enclosing process's `pre_fns`; each site records its branch
    /// functions' names and spawn labels in order.
    Fork {
        join_kind: IrJoinKind,
        branches: Vec<(String, String)>,
        /// Resolved target for a named fork scope, if any.
        target: Option<IrActivationTarget>,
    },
    /// `fork … join` with one owned activation frame per branch. Captures are
    /// evaluated at the fork site, before any child is scheduled.
    CapturedFork {
        join_kind: IrJoinKind,
        branches: Vec<IrCapturedBranch>,
        /// Resolved target for a named fork scope, if any.
        target: Option<IrActivationTarget>,
    },
    /// Register one named block/task activation while its body executes.
    /// `exit` is a unique C label emitted after the body so cancellation can
    /// leave the scope without running statements after the disabled boundary.
    ActivationScope {
        target: IrActivationTarget,
        exit: String,
        body: Vec<IrStmt>,
    },
    /// Disable every currently active invocation matching a resolved target.
    /// The runtime wakes suspended owners and the generated activation scopes
    /// unwind cooperatively through their exit labels.
    DisableTarget {
        target: IrActivationTarget,
    },
    /// Deferred assertion side of a `disable` (SV 16.4.4, 16.15.6.4),
    /// emitted before the matching `DisableTarget`: cancel the pending
    /// reports or procedural instances of the disabled deferred or
    /// procedural concurrent assertion (`assertion`, its identity) and, when
    /// the target is a procedure's outermost scope, flush the queues of the
    /// processes executing it.
    DeferredAssertionDisable {
        target: IrActivationTarget,
        flush_scope: bool,
        assertion: Option<u64>,
    },
    /// Reaching a procedural concurrent assertion (IEEE 1800-2009 16.15.6):
    /// queue one pending instance of the assertion whose
    /// [`super::IrAssertion::procedural`] index is `index` on the executing
    /// process. It begins no evaluation itself. `captures` are the values the
    /// instance saves (16.15.6.1), evaluated here in slot order and read
    /// through [`super::IrSampledFunc::Queued`]; empty for most assertions.
    QueueProceduralAssertion {
        index: u32,
        captures: Vec<IrExpr>,
    },
    /// `wait fork;`
    WaitFork,
    /// `disable fork;`
    DisableFork,
    /// `force lhs = value;` with a live RHS evaluator and explicit source
    /// dependencies. The evaluator is attached to the owning process's
    /// [`IrPreFn::ForceEval`] entries and is re-run by the runtime whenever a
    /// dependency changes.
    Force {
        lhs: IrLhs,
        value: Box<IrExpr>,
        eval: String,
        reads: Vec<usize>,
        /// Fixed-array element/contents dependencies. Their change markers
        /// re-run the evaluator exactly like `reads`.
        dependencies: Vec<IrDependency>,
    },
    /// `release lhs;`
    Release {
        lhs: IrLhs,
    },
    /// `$display`/`$write` — the format string is already parsed and escaped;
    /// `newline` distinguishes `$display` (true) from `$write` (false), and
    /// each argument bool flags a real-valued expression. `default_radix`
    /// records the family variant for unformatted integral arguments.
    Display {
        fmt: String,
        args: Vec<(IrExpr, bool)>,
        newline: bool,
        default_radix: IrDisplayRadix,
    },
    /// Typed `$display`/`$write`. Unlike the legacy `Display` form this keeps
    /// real and string values native until the shared runtime formatter.
    DisplayTyped {
        fmt: String,
        args: Vec<IrDisplayArg>,
        scope: String,
        newline: bool,
        default_radix: IrDisplayRadix,
        /// `None` targets stdout; `Some` is a descriptor/MCD expression.
        descriptor: Option<IrExpr>,
        /// Physical unit of packed/real display arguments in this owning
        /// scope. `%t` converts from this unit to the design-wide format.
        time_unit_fs: u64,
    },
    /// SystemVerilog runtime severity task (`$info`, `$warning`, `$error`, or
    /// `$fatal`). Arguments use the same typed formatter as display tasks and
    /// are evaluated once, in source order. `fatal_finish_number` is present
    /// only for `$fatal` and is validated to 0, 1, or 2 during lowering.
    Severity {
        level: IrSeverityLevel,
        fmt: String,
        args: Vec<IrDisplayArg>,
        /// HDL hierarchy used by `%m` in the message.
        scope: String,
        /// Source context shown in the runtime diagnostic prefix.
        location: String,
        fatal_finish_number: Option<u8>,
        /// A design task or a simulator-generated failure or warning; the
        /// latter two are scope-less at run time and carry a simulator id.
        origin: IrSeverityOrigin,
        /// `Fatal` only: the run ends without running its final procedures,
        /// for simulator-generated errors that stop a run at once.
        skip_finals: bool,
    },
    /// `$asserton`, `$assertoff`, `$assertkill`, or the bounded
    /// `$assertcontrol` form. Integral arguments are evaluated at the call
    /// site; scope names are owned source hierarchy strings captured by the
    /// frontend and never reconstructed from generated C identifiers.
    AssertionControl {
        kind: IrAssertionControlKind,
        args: Vec<IrExpr>,
        scopes: Vec<String>,
    },
    /// Procedural `expect` arms one registered property assertion and blocks
    /// the calling process until its first bounded pass/fail endpoint. The
    /// action block runs in the calling process after it resumes (16.18), so
    /// lowering follows this statement with branches on
    /// [`IrRuntimeQuery::ExpectOutcome`](crate::sim::ir::IrRuntimeQuery).
    /// `fail_action` records whether an `else` arm (possibly null) exists; it
    /// replaces the default failure report.
    Expect {
        identity: u64,
        fail_action: bool,
        /// Values of automatic variables and `const'` casts the property
        /// reads, saved when the statement executes (the one instance it
        /// starts, like a procedural assertion's queued values).
        captures: Vec<IrExpr>,
    },
    /// Immediate `assert`, `assume` or `cover`. The condition is evaluated
    /// once at this statement; omitted action arms remain `None` so codegen
    /// can supply the standard default failure behavior. `identity` is the
    /// owned semantic node identity reserved for future assertion APIs.
    ImmediateAssertion {
        kind: IrImmediateAssertionKind,
        condition: Box<IrExpr>,
        if_true: Option<Vec<IrStmt>>,
        if_false: Option<Vec<IrStmt>>,
        label: String,
        location: String,
        identity: u64,
        /// Hierarchy scope matched by assertion control tasks, present only
        /// when the design calls one (IEEE 1800-2009 20.11-20.12); without
        /// a control task the assertion is always checked and its actions
        /// always execute, so no runtime query is emitted.
        control_scope: Option<String>,
    },
    /// Deferred immediate `assert`, `assume` or `cover` (`assert #0`). The
    /// condition is sampled when this statement executes; the selected action
    /// is queued for the runtime's Reactive handoff. Action value arguments
    /// are captured in the referenced frame, while legal ref arguments retain
    /// their action-time descriptors.
    DeferredImmediateAssertion {
        kind: IrImmediateAssertionKind,
        condition: IrExpr,
        if_true: Option<Box<IrDeferredAction>>,
        if_false: Option<Box<IrDeferredAction>>,
        label: String,
        location: String,
        scope: String,
        identity: u64,
    },
    /// `$monitor`/`$strobe` — `eval` is the C name of the re-evaluation
    /// function attached to the owning process/function's `pre_fns`, and
    /// `n_args` its argument count. Monitor-only `reads` contains the stable
    /// storage dependencies that can trigger a report; display-only time
    /// queries are intentionally absent. `default_radix` records the family
    /// variant for unformatted integral arguments.
    MonitorSet {
        strobe: bool,
        fmt: String,
        eval: String,
        n_args: usize,
        reads: Vec<IrDependency>,
        /// An argument reads storage chosen through a class or
        /// virtual-interface handle (or a synchronization object), which no
        /// fixed `reads` entry can name: the monitor re-evaluates every slot.
        poll: bool,
        /// C name of the [`IrPreFn::MonitorReads`] that names the storage a
        /// handle selects: its property reads have no fixed address, so the
        /// runtime resolves them again after every evaluation.
        dynamic_reads: Option<(String, usize)>,
        /// The object a report issued in a class method reads through
        /// `this`. The runtime hands it to the evaluators as their context
        /// and keeps it reachable while the report is pending.
        receiver: Option<Box<IrChandleExpr>>,
        /// Arguments that only read `$time`, `$stime` or `$realtime`: they
        /// print but do not trigger a report (SV 21.2.3).
        time_args: Box<[u32]>,
        default_radix: IrDisplayRadix,
        /// HDL hierarchy used by `%m`; never a generated C identifier.
        scope: String,
        /// `None` targets stdout; `Some` is a descriptor/MCD expression.
        descriptor: Option<Box<IrExpr>>,
    },
    /// `$fclose`, `$fflush`, and `$rewind`; an omitted descriptor is accepted
    /// only by `$fflush` and means all open streams.
    FileControl {
        op: IrFileOp,
        descriptor: Option<Box<IrExpr>>,
    },
    /// `$monitoron` (true) / `$monitoroff` (false).
    MonitorEnable(bool),
    /// `$dumpfile("path")` — the literal HDL string, escaped by the backend.
    WaveFile(String),
    /// `$dumpfile(expression)` — a file name computed at run time.
    WaveFileValue(IrStringExpr),
    /// `$dumpvars(...)`; the depth and source-identity selection are captured
    /// before C emission so the runtime never has to infer HDL meaning from a
    /// generated identifier.
    WaveDumpVars(IrWaveDumpVars),
    /// `$dumpon`.
    WaveOn,
    /// `$dumpoff`.
    WaveOff,
    /// `$dumpall`.
    WaveDumpAll,
    /// `$dumpflush`.
    WaveFlush,
    /// `$dumplimit(expr)`; lowering guarantees a packed expression.
    WaveLimit(IrExpr),
    /// A `$dump*` task of a model generated without waveform dumping
    /// (`CodegenOptions::wave_tasks` off and no driver file, decision
    /// S47-D16): it dumps nothing, and the first one a run executes prints
    /// one SIM-024 note naming the task and how to enable dumping.
    WaveIgnored {
        /// The task name, such as `$dumpvars`.
        task: String,
        /// The message site (`finish_location` form).
        location: String,
    },
    /// `$finish`.
    Finish,
    /// `$finish` with its validated diagnostic level and source call site.
    FinishControl {
        verbosity: u8,
        location: String,
    },
    /// `$exit` cancels the current thread's originating program instance.
    /// Calls without a program-initial origin are ignored at runtime; the
    /// declaration scope of a called task is not the process origin.
    ProgramExit,
    /// `$stop` with its validated diagnostic level and source call site.
    /// Unlike [`Self::FinishControl`], this yields the issuing coroutine and
    /// leaves the scheduler state and pending work intact until the runtime
    /// stop policy resumes it.
    StopControl {
        verbosity: u8,
        location: String,
    },
    /// `$printtimescale` for the instance, package or `$unit` whose
    /// unit/precision and hierarchical label were resolved at lowering.
    PrintTimescale {
        unit_fs: u64,
        precision_fs: u64,
        label: String,
    },
    /// `$sdf_annotate`: apply SDF annotation `annotation`
    /// ([`super::IrModel::sdf_annotations`]), read when the model was
    /// generated (IEEE 1800-2009 32.9).
    SdfAnnotate {
        annotation: u32,
    },
    /// `$timeformat(units, precision, suffix, minimum_field_width)`.
    /// Arguments are evaluated at execution time in the owning process; the
    /// runtime stores the resulting design-wide formatting state.
    TimeFormat {
        units: Box<IrExpr>,
        precision: Box<IrExpr>,
        suffix: IrStringExpr,
        minimum_field_width: Box<IrExpr>,
    },
    /// Statement-position function/task call (delay-free callees).
    Call(Box<IrCall>),
    /// `return [value];` inside a C function/task body.  The backend applies
    /// the enclosing function's return conversion (fill/real/resize chain)
    /// and spells `_ret` for value returns.
    Return {
        value: Option<Box<IrExpr>>,
    },
    /// A jump target (loop `break`/`continue` and block exits).
    Label(String),
    /// Jump to a [`IrStmt::Label`] of the same body.
    Goto(String),
    /// A small integer that steers the jumps of one body.
    JumpState(Box<IrJumpState>),
    /// Placeholder (source-level `;` or an empty construct).
    Nop,
}

/// IEEE 1364-2001 §17.6 / IEEE 1800-2009 §20.16 stochastic analysis queue
/// operations. Queue identifiers and job/information values remain packed
/// expressions; output arguments are ordinary integer LHS descriptors.
#[derive(Clone, Debug, PartialEq)]
pub enum IrStochasticStmt {
    Initialize {
        q_id: IrExpr,
        q_type: IrExpr,
        max_length: IrExpr,
        status: IrLhs,
    },
    Add {
        q_id: IrExpr,
        job_id: IrExpr,
        inform_id: IrExpr,
        status: IrLhs,
    },
    Remove {
        q_id: IrExpr,
        job_id: IrLhs,
        inform_id: IrLhs,
        status: IrLhs,
    },
    Exam {
        q_id: IrExpr,
        stat_code: IrExpr,
        stat_value: IrLhs,
        status: IrLhs,
    },
}

/// Owned selection metadata for one `$dumpvars` call.
///
/// Names use the same ASCII unit-separator hierarchy encoding as
/// [`IrSignal::hdl_name`] and [`IrArray::hdl_name`].  `depth == 0` means
/// unlimited depth; an empty name list therefore selects the complete design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrWaveDumpVars {
    pub(in crate::sim) depth: u32,
    pub(in crate::sim) names: Vec<String>,
}

impl IrWaveDumpVars {
    pub fn new(depth: u32, names: Vec<String>) -> Self {
        Self { depth, names }
    }

    pub fn depth(&self) -> u32 {
        self.depth
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }
}

/// The operands of [`IrStmt::InertialEnable`]; boxed because delayed enable
/// gates are rare and every statement pays for the largest variant.
#[derive(Clone, Debug, PartialEq)]
pub struct IrInertialEnable {
    pub(in crate::sim) zero_lhs: IrLhs,
    pub(in crate::sim) zero_rhs: IrExpr,
    pub(in crate::sim) one_lhs: IrLhs,
    pub(in crate::sim) one_rhs: IrExpr,
    pub(in crate::sim) delay: IrInertialDelay,
}

/// The scope kinds of a waveform name: one letter per scope component, in
/// `llg_wave_register_scoped_*` spelling (`m` module or generate scope, `b`
/// `begin` block, `k` `fork` block, `t` task, `f` function; `B` and `K` for
/// unnamed blocks, whose generated names the writer does not escape).
pub type IrWaveScopes = String;

/// Which storage an [`IrWaveVariable`] names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IrWaveStorage {
    /// A model signal that has no [`crate::sim::ir::IrSignal::hdl_name`].
    Signal(usize),
    /// A model event; its synchronization object marks the change.
    Event(usize),
}

/// A variable the waveform dumps beside the signals named by `hdl_name`:
/// static block and subroutine storage and named events. A separate table
/// keeps these out of the VPI catalog and of diagnostics, which read
/// `hdl_name`, and costs nothing in a model without waveform dumping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrWaveVariable {
    pub(in crate::sim) storage: IrWaveStorage,
    /// Hierarchy name in the [`IrWaveDumpVars`] encoding.
    pub(in crate::sim) name: String,
    pub(in crate::sim) scopes: IrWaveScopes,
}

impl IrWaveVariable {
    pub fn new(storage: IrWaveStorage, name: String, scopes: IrWaveScopes) -> Self {
        Self {
            storage,
            name,
            scopes,
        }
    }

    pub fn storage(&self) -> IrWaveStorage {
        self.storage
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn scopes(&self) -> &str {
        &self.scopes
    }
}

impl IrStmt {
    /// Attach owned provenance without changing the operation's scope or effects.
    pub fn with_origin(self, origin: crate::sim::semantic::Origin) -> Self {
        Self::Located {
            origin,
            statement: Box::new(self),
        }
    }

    /// Whether this is a statement coverage hit: it only counts in model
    /// storage, so code shapes that look for one statement skip it.
    pub fn is_statement_hit(&self) -> bool {
        matches!(
            self.unlocated(),
            Self::Coverage(operation)
                if matches!(operation.as_ref(), super::IrCoverageStmt::StatementHit { .. })
        )
    }

    /// Return the executable operation through any provenance wrappers.
    pub fn unlocated(&self) -> &Self {
        match self {
            Self::Located { statement, .. } => statement.unlocated(),
            statement => statement,
        }
    }

    pub(in crate::sim) fn unlocated_mut(&mut self) -> &mut Self {
        match self {
            Self::Located { statement, .. } => statement.unlocated_mut(),
            statement => statement,
        }
    }

    /// Return this operation's source provenance, if it was captured.
    pub fn origin(&self) -> Option<&crate::sim::semantic::Origin> {
        match self {
            Self::Located { origin, .. } => Some(origin),
            _ => None,
        }
    }

    /// Whether this statement waits for or schedules after a delay, constant
    /// or not: the statements [`Self::delay_expressions`] reads delays of.
    pub(in crate::sim) fn delayed(&self) -> bool {
        matches!(
            self.unlocated(),
            Self::Delay { .. }
                | Self::DelayedAssign { .. }
                | Self::ClockingDrive { .. }
                | Self::DelayedStringAssign { .. }
                | Self::DelayedChandleAssign { .. }
                | Self::NonblockingEventTrigger { ticks: Some(_), .. }
                | Self::InertialAssign { .. }
                | Self::InertialEnable(_)
                | Self::SetNetDelay { .. }
        )
    }

    /// Delay expressions this statement evaluates: a procedural or
    /// nonblocking delay, or the runtime-valued delays of an inertial driver.
    pub(in crate::sim) fn delay_expressions(&self) -> Vec<&IrExpr> {
        match self.unlocated() {
            Self::Delay { ticks }
            | Self::DelayedAssign { ticks, .. }
            | Self::ClockingDrive { ticks, .. }
            | Self::DelayedStringAssign { ticks, .. }
            | Self::DelayedChandleAssign { ticks, .. }
            | Self::NonblockingEventTrigger {
                ticks: Some(ticks), ..
            } => ticks.expression().into_iter().collect(),
            Self::InertialAssign { delay, .. } => delay.expressions(),
            Self::InertialEnable(enable) => enable.delay.expressions(),
            Self::SetNetDelay { delay, .. } => delay.expressions(),
            _ => Vec::new(),
        }
    }

    pub(in crate::sim) fn delay_expressions_mut(&mut self) -> Vec<&mut IrExpr> {
        match self.unlocated_mut() {
            Self::Delay { ticks }
            | Self::DelayedAssign { ticks, .. }
            | Self::ClockingDrive { ticks, .. }
            | Self::DelayedStringAssign { ticks, .. }
            | Self::DelayedChandleAssign { ticks, .. }
            | Self::NonblockingEventTrigger {
                ticks: Some(ticks), ..
            } => ticks.expression_mut().into_iter().collect(),
            Self::InertialAssign { delay, .. } => delay.expressions_mut(),
            Self::InertialEnable(enable) => enable.delay.expressions_mut(),
            Self::SetNetDelay { delay, .. } => delay.expressions_mut(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    /// Statement vectors and `Located` boxes are sized by the largest IR
    /// variant, and large designs hold many of them during lowering. Rare or
    /// optional payloads must stay boxed so ordinary statements stay small.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn ir_records_stay_compact() {
        assert!(std::mem::size_of::<IrExpr>() <= 104);
        assert!(std::mem::size_of::<IrLhs>() <= 64);
        assert!(std::mem::size_of::<IrStmt>() <= 224);
    }
}
